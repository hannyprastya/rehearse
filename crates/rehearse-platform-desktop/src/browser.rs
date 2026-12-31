//! The browser's outside driver: any web page, in any framework or none,
//! read and touched from outside it through the browser's DevTools protocol,
//! for an app with `driver: outside`.
//!
//! The elements are the page's own, mapped as every driver reports them:
//! `id` from `data-testid`, else the element's `id`; the role from ARIA, else
//! the element's own (a `button`, an `input`); the label its accessible name
//! (`aria-label`, its `<label>`, its words); the value a field's; the hint its
//! `placeholder`. Taps, keys and typing are the browser's own input events,
//! so a page's handlers see what a person's would. The screen has settled
//! when the DOM and the network have both been quiet a moment.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use rehearse_ports::{CHOOSER, Driver, DriverError, Opening, Shot};
use rehearse_protocol::{
    Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, LogLevel, NodeId, PROTOCOL, Point, Size, Tree,
};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::cdp::{Cdp, Where, value_of};
use crate::dialog::{self, Dialog};
use crate::lock;

/// How long the DOM and the network must be quiet for the page to have settled.
const QUIET: Duration = Duration::from_millis(300);
/// How long a request may go unheard of before it stops holding the page unsettled.
const SILENT: Duration = Duration::from_secs(1);

/// Notes when the page last changed; run in every document the page loads.
const WATCH_JS: &str = r#"(() => {
  // Where an element is on the page, in the top window's terms: a frame's elements
  // are offset by where the frame is, and each frame's border.
  window.__rehearseRect = el => {
    const r = el.getBoundingClientRect();
    let x = r.left, y = r.top, w = el.ownerDocument.defaultView;
    while (w && w.frameElement) {
      const f = w.frameElement, fr = f.getBoundingClientRect();
      x += fr.left + f.clientLeft;
      y += fr.top + f.clientTop;
      w = w.parent;
    }
    return { left: x, top: y, width: r.width, height: r.height, right: x + r.width, bottom: y + r.height };
  };
  if (window.__rehearseQuiet) return;
  let last = Date.now();
  const watch = () => new MutationObserver(() => { last = Date.now(); })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  watch();
  window.__rehearseQuiet = () => Date.now() - last;
})()"#;

/// The page's elements, in document order; the elements themselves are kept
/// in the page, by node, for the actions that follow. A function of the closed
/// shadow roots to read too, which the page's own scripts can't reach: the
/// driver finds them through the DevTools protocol and hands them in.
const TREE_FN: &str = r#"(...closed) => {
  const nodes = [], out = [];
  const closedOf = new Map(closed.map(r => [r.host, r]));
  const W = window.innerWidth, H = window.innerHeight;
  const rectOf = window.__rehearseRect;
  const ARIA = { button: 'button', link: 'link', checkbox: 'checkbox', radio: 'radio', switch: 'switch',
    slider: 'slider', textbox: 'textField', searchbox: 'textField', combobox: 'comboBox', listbox: 'list',
    list: 'list', listitem: 'listItem', option: 'listItem', tab: 'tab', menuitem: 'menuItem', heading: 'header',
    img: 'image', alert: 'text', status: 'text' };
  const clean = s => { const t = (s == null ? '' : String(s)).replace(/\s+/g, ' ').trim(); return t || undefined; };
  const roleOf = el => {
    const r = el.getAttribute('role');
    if (r) return ARIA[r] || null;
    const t = el.tagName;
    if (t === 'BUTTON' || t === 'SUMMARY') return 'button';
    if (t === 'A' && el.hasAttribute('href')) return 'link';
    if (t === 'INPUT') {
      const ty = (el.type || 'text').toLowerCase();
      if (['button', 'submit', 'reset', 'image'].includes(ty)) return 'button';
      if (ty === 'checkbox') return 'checkbox';
      if (ty === 'radio') return 'radio';
      if (ty === 'range') return 'slider';
      if (ty === 'hidden') return null;
      return 'textField';
    }
    if (t === 'TEXTAREA' || el.isContentEditable && el.hasAttribute('contenteditable')) return 'textField';
    if (t === 'SELECT') return 'comboBox';
    if (t === 'OPTION') return 'listItem';
    if (/^H[1-6]$/.test(t)) return 'header';
    if (t === 'IMG') return 'image';
    if (t === 'UL' || t === 'OL') return 'list';
    if (t === 'LI') return 'listItem';
    return null;
  };
  // An element's words as a person reads them: a line break around each block (a flex or grid
  // item is one), and a space beside a box set apart inline (a badge, a chip: an inline-block or
  // inline-flex, or one with a margin, padding or border at its side), where `innerText` puts nothing.
  const APART = ['marginLeft', 'marginRight', 'paddingLeft', 'paddingRight', 'borderLeftWidth', 'borderRightWidth'];
  const cased = (t, how) => how === 'uppercase' ? t.toUpperCase() : how === 'lowercase' ? t.toLowerCase()
    : how === 'capitalize' ? t.replace(/(^|\s)(\S)/g, (m, a, b) => a + b.toUpperCase()) : t;
  // What a closed <details> holds beside its summary: it has a size and a style, but isn't drawn.
  const folded = (el, c) => el.tagName === 'DETAILS' && !el.open && c !== el.querySelector(':scope > summary');
  const textOf = root => {
    let out = '';
    const walk = (n, s) => {
      if (s.contentVisibility === 'hidden') return;
      const items = /flex|grid/.test(s.display);
      for (const c of n.childNodes) {
        if (folded(n, c)) continue;
        if (c.nodeType === 3) { if (s.visibility !== 'hidden') out += cased(c.textContent, s.textTransform); continue; }
        if (c.nodeType !== 1) continue;
        if (c.tagName === 'BR') { out += '\n'; continue; }
        if (['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE'].includes(c.tagName)) continue;
        if (c.getAttribute('aria-hidden') === 'true') continue;
        const cs = c.ownerDocument.defaultView.getComputedStyle(c);
        if (cs.display === 'none') continue;
        if (cs.display === 'contents') { walk(c, Object.assign({}, cs, { display: s.display })); continue; }
        const inline = !items && cs.display.startsWith('inline');
        const apart = cs.display !== 'inline' || APART.some(k => parseFloat(cs[k]) > 0);
        const gap = !inline ? '\n' : apart ? ' ' : '';
        out += gap; walk(c, cs); out += gap;
      }
    };
    walk(root, root.ownerDocument.defaultView.getComputedStyle(root));
    return out;
  };
  const INLINE = ['B', 'I', 'EM', 'STRONG', 'SPAN', 'SMALL', 'CODE', 'BR', 'SUB', 'SUP', 'MARK', 'ABBR', 'TIME', 'Q', 'S', 'U'];
  const ownText = el => clean(Array.from(el.childNodes).filter(n => n.nodeType === 3 && !folded(el, n)).map(n => n.textContent).join(' '));
  // One line of text, with nothing in it, however deep, that is an element of its own.
  const inlineOnly = el => Array.from(el.children).every(c => INLINE.includes(c.tagName) && !roleOf(c)
    && !Array.from(c.querySelectorAll('*')).some(d => roleOf(d) && !d.closest('[aria-hidden=true]')));
  const nameOf = (el, role) => {
    let l = el.getAttribute('aria-label');
    const by = el.getAttribute('aria-labelledby');
    if (!l && by) l = by.split(/\s+/).map(id => { const x = el.ownerDocument.getElementById(id); return x ? textOf(x) : ''; }).join(' ');
    if (!l && el.labels && el.labels.length) l = Array.from(el.labels).map(textOf).join(' ');
    if (!l && el.tagName === 'IMG') l = el.alt;
    if (!l && el.tagName === 'INPUT' && ['button', 'submit', 'reset'].includes(el.type)) l = el.value;
    if (!l && !['textField', 'comboBox', 'list'].includes(role)) l = textOf(el);
    if (!l) l = el.getAttribute('title');
    return clean(l);
  };
  const TAPS = ['button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'menuItem', 'listItem', 'comboBox', 'textField'];
  const LEAVES = ['button', 'link', 'textField', 'comboBox', 'checkbox', 'radio', 'slider', 'image', 'switch'];
  // An element of a frame is one of the frame's document, not this one's: `instanceof` would
  // ask this window's `Element`, and its style is its own window's.
  const visit = (el, parent) => {
    if (!el || el.nodeType !== 1) return;
    if (['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD'].includes(el.tagName)) return;
    if (el.getAttribute('aria-hidden') === 'true') return;
    const s = el.ownerDocument.defaultView.getComputedStyle(el);
    if (s.display === 'none') return;
    let role = roleOf(el);
    const own = ownText(el);
    const whole = (role === null || role === 'header') && inlineOnly(el);
    const words = whole || role === 'header' ? clean(textOf(el)) : undefined;
    if (!role && (own || words)) role = 'text';
    let me = parent;
    if (role) {
      // An option is drawn by its list, not where it is: it is where its list is.
      const box = el.tagName === 'OPTION' && el.closest('select') || el;
      const r = rectOf(box);
      const field = role === 'textField' || role === 'comboBox';
      const file = el.tagName === 'INPUT' && el.type === 'file';
      const secret = el.tagName === 'INPUT' && el.type === 'password';
      // A list's value is the words of what is chosen, as a person reads it.
      // A control that only looks like a field (a button with role=combobox, as a Radix Select's)
      // has an empty `value` of a button's own: its value is the words it shows.
      const typed = ['INPUT', 'TEXTAREA'].includes(el.tagName);
      const shown = el.tagName === 'SELECT' ? (el.selectedOptions[0] || {}).text
        : file ? Array.from(el.files).map(f => f.name).join(', ') : typed ? el.value : textOf(el);
      const value = field ? (secret ? undefined : clean(shown))
        : role === 'slider' ? clean(el.value) : undefined;
      const tappable = TAPS.includes(role) || el.hasAttribute('onclick') || el.hasAttribute('tabindex');
      const actions = tappable ? ['tap', 'doubleTap', 'longPress'] : [];
      if (role === 'textField') actions.push(file ? 'chooseFile' : 'setText');
      if (el.scrollHeight > el.clientHeight + 1 && /(auto|scroll)/.test(s.overflowY)) actions.push('scroll');
      const ac = el.getAttribute('aria-checked'), as = el.getAttribute('aria-selected');
      nodes.push(el);
      const node = nodes.length;
      out.push({
        node, parent: parent || undefined,
        id: clean(el.getAttribute('data-testid')) || clean(el.id),
        role,
        label: role === 'text' ? (whole ? words : own) : role === 'header' ? words : nameOf(el, role),
        value,
        hint: clean(el.getAttribute('placeholder')),
        states: {
          enabled: !el.disabled && el.getAttribute('aria-disabled') !== 'true',
          checked: el.tagName === 'INPUT' && ['checkbox', 'radio'].includes(el.type) ? el.checked : ac != null ? ac === 'true' : undefined,
          focused: tappable ? el.ownerDocument.activeElement === el : undefined,
          selected: as != null ? as === 'true' : el.tagName === 'OPTION' ? el.selected : undefined,
          obscured: secret || undefined,
        },
        rect: { x: r.left, y: r.top, width: r.width, height: r.height },
        // `checkVisibility` knows what is left undrawn with its size kept: in a closed <details>, `content-visibility`.
        hidden: s.visibility === 'hidden' || s.opacity === '0' || !box.checkVisibility() || r.width <= 0 || r.height <= 0
          || r.bottom < 0 || r.right < 0 || r.top > H || r.left > W || undefined,
        actions,
      });
      me = node;
      // A list's options are its children, to be chosen by their words.
      if (el.tagName === 'SELECT') for (const o of el.options) visit(o, me);
      // A control's words are its own, and a whole line of text is one element.
      if (LEAVES.includes(role) || whole) return;
    }
    for (const c of el.children) visit(c, me);
    // Open shadow roots, however deep: each host's is visited as it is reached.
    const root = el.shadowRoot || closedOf.get(el);
    if (root) for (const c of root.children) visit(c, me);
    // A frame of the same site, read as part of the page. Another site's can't be reached from here.
    if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
      let inner = null;
      try { inner = el.contentDocument; } catch (e) { inner = null; }
      if (inner && inner.body) visit(inner.body, me);
    }
  };
  if (document.body) visit(document.body, null);
  window.__rehearseNodes = nodes;
  return out;
}"#;

/// The node ids of the closed shadow roots in a `DOM.getDocument` answer (pierced), at any depth.
fn closed_in(node: &Value, out: &mut Vec<i64>) {
    for root in node.get("shadowRoots").and_then(Value::as_array).into_iter().flatten() {
        if root.get("shadowRootType").and_then(Value::as_str) == Some("closed") {
            out.extend(root.get("nodeId").and_then(Value::as_i64));
        }
        closed_in(root, out);
    }
    for child in node.get("children").and_then(Value::as_array).into_iter().flatten() {
        closed_in(child, out);
    }
    if let Some(doc) = node.get("contentDocument") {
        closed_in(doc, out);
    }
}

/// The ids of the frames in a `Page.getFrameTree` answer whose origin is not the page's.
fn frames_in(tree: &Value, origin: &str, out: &mut Vec<String>) {
    for child in tree.get("childFrames").and_then(Value::as_array).into_iter().flatten() {
        let theirs = child.pointer("/frame/securityOrigin").and_then(Value::as_str).unwrap_or("");
        if theirs != origin {
            out.extend(child.pointer("/frame/id").and_then(Value::as_str).map(str::to_string));
        }
        frames_in(child, origin, out);
    }
}

/// The element a node names, brought into view: where its centre is on the
/// page (a frame's element included), or null when it has gone.
fn centre_js(node: u64) -> String {
    format!(
        "{WATCH_JS}; (() => {{ const el = (window.__rehearseNodes || [])[{i}]; if (!el || !el.isConnected) return null; \
         el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }}); const r = window.__rehearseRect(el); \
         return [r.left + r.width / 2, r.top + r.height / 2, ({COVERED_FN})(el)]; }})()",
        i = node.wrapping_sub(1)
    )
}

/// Brings the element a node names into view, as [`centre_js`] does: whether that moved it.
fn reveal_js(node: u64) -> String {
    format!(
        "{WATCH_JS}; (() => {{ const el = (window.__rehearseNodes || [])[{i}]; if (!el || !el.isConnected) return false; \
         const a = window.__rehearseRect(el); el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }}); \
         const b = window.__rehearseRect(el); return Math.abs(a.left - b.left) + Math.abs(a.top - b.top) >= 1; }})()",
        i = node.wrapping_sub(1)
    )
}

/// What covers an element's middle, so a click there would land on it instead (a toast, an
/// overlay), in a few words; null when the element itself, or what is inside it, is there.
const COVERED_FN: &str = r#"(el) => {
  const b = el.getBoundingClientRect();
  // Asked of the element's own root: inside a shadow root, the document would answer with its host.
  const root = el.getRootNode();
  const at = (root.elementFromPoint ? root : el.ownerDocument).elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
  if (!at) return null;
  // Up from what is there, through shadow roots: the element, or one inside it, is no cover.
  for (let n = at; n; n = n.parentNode || n.host) if (n === el) return null;
  // Nor is a label of the element, which passes the click on to it.
  if (at.closest && at.closest('label') && at.closest('label').control === el) return null;
  const words = (at.getAttribute('aria-label') || at.innerText || at.textContent || '').replace(/\s+/g, ' ').trim();
  const name = at.tagName.toLowerCase() + (at.id ? '#' + at.id : '');
  return words ? `${name} "${words.slice(0, 60)}"` : name;
}"#;

/// How long a tap waits for what covers its element to go (a toast fading, an overlay closing).
const UNCOVERED: Duration = Duration::from_secs(5);

/// How long a field set as its picker sets it may show its old value before the page counts as
/// having put it back: a page that controls its field draws the new one once its state has changed.
const REDRAWN: Duration = Duration::from_secs(2);

/// Has the page keep the file field whose chooser a script opens, until `LET_GO_JS`. A browser that shows the
/// chooser holds the field itself; with the chooser held back nothing may, and one that is not on the page is
/// thrown away before it can be asked for.
const KEEP_FIELD_JS: &str = r#"(() => {
  if (window.__rehearseLetGo) return;
  let field = null;
  const own = [[HTMLElement.prototype, 'click'], [HTMLInputElement.prototype, 'showPicker'],
    [EventTarget.prototype, 'dispatchEvent']].filter(([of, name]) => of[name]).map(([of, name]) => {
    const theirs = of[name];
    const ours = function (...a) {
      if (this instanceof HTMLInputElement && this.type === 'file') field = this;
      return theirs.apply(this, a);
    };
    of[name] = ours;
    return () => { if (of[name] === ours) of[name] = theirs; };
  });
  window.__rehearseLetGo = () => { own.forEach(back => back()); delete window.__rehearseLetGo; return field; };
})()"#;

/// The page's functions are its own again, and the field no longer kept.
const LET_GO_JS: &str = "void (window.__rehearseLetGo && window.__rehearseLetGo())";

/// Scrolls a page by most of what shows of it: the element given, else the nearest of its
/// containers that scrolls that way; with none, the page itself when it scrolls, else what scrolls
/// under the middle of the window, else the largest thing on the page that scrolls (a console
/// whose page stays still and whose content scrolls in a box of its own).
const SCROLL_FN: &str = r#"(start, dx, dy) => {
  const doc = document.scrollingElement || document.documentElement;
  const room = el => dy ? el.scrollHeight > el.clientHeight + 1 : el.scrollWidth > el.clientWidth + 1;
  const scrolls = el => {
    if (!el || el.nodeType !== 1 || el === doc || el === document.body) return false;
    const s = getComputedStyle(el);
    return /(auto|scroll|overlay)/.test(dy ? s.overflowY : s.overflowX) && room(el);
  };
  const up = el => {
    while (el && !scrolls(el)) el = el.parentElement || (el.getRootNode && el.getRootNode().host) || null;
    return el;
  };
  const middle = () => up(document.elementFromPoint(innerWidth / 2, innerHeight / 2));
  const largest = () => {
    let best = null, area = 0;
    for (const el of document.querySelectorAll('*')) {
      if (!scrolls(el)) continue;
      const r = el.getBoundingClientRect();
      const a = Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)) * Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0));
      if (a > area) { best = el; area = a; }
    }
    return best;
  };
  const t = up(start) || (room(doc) ? doc : middle() || largest()) || doc;
  t.scrollBy({ left: dx * t.clientWidth * 0.8, top: dy * t.clientHeight * 0.8, behavior: 'instant' });
  return true;
}"#;

/// When a node is one of a list's options: chooses it, as a person picking
/// it from the list would, and says so; else false. A list draws its options
/// itself (out of the page, and not at all in a headless browser), so a click
/// can't reach one.
fn choose_js(node: u64) -> String {
    format!(
        "(() => {{ const el = (window.__rehearseNodes || [])[{i}]; \
         if (!el || !el.isConnected || el.tagName !== 'OPTION') return false; \
         const list = el.closest('select'); if (!list || list.disabled || el.disabled) return false; \
         list.focus(); el.selected = true; \
         list.dispatchEvent(new Event('input', {{ bubbles: true }})); \
         list.dispatchEvent(new Event('change', {{ bubbles: true }})); return true; }})()",
        i = node.wrapping_sub(1)
    )
}

/// A key a flow names, as the browser's key event: its `key`, `code`, Windows
/// key code, and the text it types (none for a key that types none).
pub(crate) fn key_of(name: &str) -> Option<(String, String, u32, Option<String>)> {
    let lower = name.to_lowercase();
    let k = |key: &str, code: &str, vk: u32, text: Option<&str>| {
        Some((key.to_string(), code.to_string(), vk, text.map(str::to_string)))
    };
    match lower.as_str() {
        "enter" | "return" => k("Enter", "Enter", 13, Some("\r")),
        "tab" => k("Tab", "Tab", 9, None),
        "escape" | "esc" => k("Escape", "Escape", 27, None),
        "backspace" => k("Backspace", "Backspace", 8, None),
        "delete" | "del" => k("Delete", "Delete", 46, None),
        "space" => k(" ", "Space", 32, Some(" ")),
        "home" => k("Home", "Home", 36, None),
        "end" => k("End", "End", 35, None),
        "pageup" => k("PageUp", "PageUp", 33, None),
        "pagedown" => k("PageDown", "PageDown", 34, None),
        "up" => k("ArrowUp", "ArrowUp", 38, None),
        "down" => k("ArrowDown", "ArrowDown", 40, None),
        "left" => k("ArrowLeft", "ArrowLeft", 37, None),
        "right" => k("ArrowRight", "ArrowRight", 39, None),
        f if f.len() <= 3
            && f.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (1..=12).contains(&n)) =>
        {
            let n: u32 = f[1..].parse().ok()?;
            k(&format!("F{n}"), &format!("F{n}"), 111 + n, None)
        }
        c if c.chars().count() == 1 && c.chars().all(|c| c.is_ascii_alphanumeric()) => {
            let ch = c.chars().next()?;
            let code =
                if ch.is_ascii_digit() { format!("Digit{ch}") } else { format!("Key{}", ch.to_ascii_uppercase()) };
            k(c, &code, u32::from(ch.to_ascii_uppercase()), Some(c))
        }
        _ => None,
    }
}

/// A modifier's bit in the browser's key and mouse events.
fn modifier(name: &str) -> Option<u32> {
    match name.to_lowercase().as_str() {
        "alt" => Some(1),
        "ctrl" | "control" => Some(2),
        "meta" | "cmd" | "win" => Some(4),
        "shift" => Some(8),
        _ => None,
    }
}

#[derive(Debug)]
pub(crate) struct BrowserDriver {
    cdp: Arc<Cdp>,
    hello: Hello,
    events: broadcast::Sender<DriverEvent>,
    /// The page's requests under way, each with when it was last heard of; and
    /// when the network last did anything.
    network: Arc<Mutex<(HashMap<String, Instant>, Instant)>>,
    task: tokio::task::JoinHandle<()>,
    /// The screen's pixels to a page pixel: 1 as the page measures (CSS pixels);
    /// the device pixel ratio when its tree joins one an app's own driver gives in
    /// the screen's pixels (a Flutter page's platform views).
    scale: f64,
    /// The frames the last tree read apart from the page, by the frame part of their nodes.
    frames: Mutex<Vec<Frame>>,
    /// Where each such frame's scripts run, by its frame id: a session, or a world of ours.
    places: tokio::sync::Mutex<HashMap<String, Where>>,
    /// The dialog the page has open (`alert`, `confirm`, `prompt`), which holds up all its scripts.
    dialog: Arc<watch::Sender<Option<Dialog>>>,
    /// The page's last picture: what a picture taken while a dialog is open shows.
    last_shot: Mutex<Option<Vec<u8>>>,
    /// The same, drawn finer than the screen, when that is the later of the two.
    last_fine: Mutex<Option<Shot>>,
    /// The address the app was opened at: what a link is relative to before a page has loaded.
    home: Mutex<Option<String>>,
    /// The file chooser held back, until it is answered.
    chooser: Mutex<Option<Chooser>>,
}

/// A file chooser the page opened, which the browser did not show.
#[derive(Debug, Clone)]
struct Chooser {
    place: Where,
    /// Its file field, held for as long as the chooser is open; none for a page that asks for a file itself.
    field: Option<String>,
    /// It takes more than one file.
    several: bool,
}

/// A frame read apart from the page: of another origin, whose document the page's world
/// can't reach. Where its scripts run, and where it is on the page.
#[derive(Debug, Clone)]
struct Frame {
    /// Its id, to ask again where it is.
    id: String,
    place: Where,
    offset: (f64, f64),
}

/// A frame's nodes are its own numbers with the frame's (from 1) above them; the page's have none.
const FRAME_SHIFT: u32 = 32;

/// The object group the closed shadow roots handed to the tree are in, let go of after.
const GROUP: &str = "rehearse-tree";

impl Drop for BrowserDriver {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn failed(e: String) -> DriverError {
    if e.contains("closed its connection") {
        return DriverError::new(ErrorCode::NotConnected, e);
    }
    DriverError::new(ErrorCode::Internal, e)
}

/// What a page wrote to its console, from `Runtime.consoleAPICalled`.
fn console_words(p: &Value) -> String {
    let word = |v: &Value| match v.get("value") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => v.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
    };
    let args = p.get("args").and_then(Value::as_array);
    args.map(|a| a.iter().map(word).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// An error no one caught in a page, from `Runtime.exceptionThrown`.
fn uncaught(p: &Value) -> String {
    let d = p.get("exceptionDetails").cloned().unwrap_or_default();
    let words = d.pointer("/exception/description").or_else(|| d.get("text")).and_then(Value::as_str);
    words.unwrap_or("an uncaught error").to_string()
}

/// How far a page came, and all it wrote to its console, asked for the first time now: the browser
/// keeps what was said before anyone listened. For a page whose own driver never connected.
pub(crate) async fn how_far(cdp: &crate::cdp::Cdp) -> Vec<String> {
    let mut heard = cdp.events();
    let mut said = Vec::new();
    for method in ["Runtime.enable", "Log.enable"] {
        if let Err(e) = cdp.call_within(method, json!({}), Duration::from_secs(3)).await {
            // A page too busy to answer is the finding.
            return vec![format!("the page does not answer: {e}")];
        }
    }
    // What was kept is sent before each answer, and passed on by a task of its own.
    tokio::time::sleep(Duration::from_millis(100)).await;
    while let Ok((method, p)) = heard.try_recv() {
        match method.as_str() {
            "Runtime.consoleAPICalled" => said.push(format!("console: {}", console_words(&p))),
            "Runtime.exceptionThrown" => said.push(format!("uncaught: {}", uncaught(&p))),
            "Log.entryAdded" => {
                let of = |k: &str| p.pointer(&format!("/entry/{k}")).and_then(Value::as_str).unwrap_or_default();
                said.push(format!("browser: {} {}", of("text"), of("url")));
            }
            _ => {}
        }
    }
    let state = "(() => { const files = performance.getEntriesByType('resource'); const last = files.at(-1); \
                 return `the page ${location.origin}${location.pathname} is ${document.readyState}, open for \
                 ${Math.round(performance.now() / 1000)}s, with ${files.length} files loaded` + \
                 (last ? `, the last ${last.name.split(/[?#]/)[0]}` : ''); })()";
    let params = json!({ "expression": state, "returnByValue": true });
    said.push(match cdp.call_within("Runtime.evaluate", params, Duration::from_secs(3)).await {
        Ok(r) => r.pointer("/result/value").and_then(Value::as_str).unwrap_or("the page gave no state").to_string(),
        Err(e) => format!("the page does not answer: {e}"),
    });
    said
}

impl BrowserDriver {
    pub(crate) async fn new(cdp: Cdp) -> Result<Self, String> {
        let cdp = Arc::new(cdp);
        let (events, _) = broadcast::channel(256);
        let dialog = Arc::new(watch::Sender::new(None::<Dialog>));
        let network: Arc<Mutex<(HashMap<String, Instant>, Instant)>> =
            Arc::new(Mutex::new((HashMap::new(), Instant::now())));
        let mut heard = cdp.events();
        let task = {
            let (events, network, dialog) = (events.clone(), network.clone(), dialog.clone());
            tokio::spawn(async move {
                loop {
                    let (method, p) = match heard.recv().await {
                        Ok(e) => e,
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => return,
                    };
                    let id = || p.get("requestId").and_then(Value::as_str).unwrap_or_default().to_string();
                    match method.as_str() {
                        "Network.requestWillBeSent" | "Network.responseReceived" | "Network.dataReceived" => {
                            let mut n = lock(&network);
                            n.0.insert(id(), Instant::now());
                            n.1 = Instant::now();
                        }
                        "Network.loadingFinished" | "Network.loadingFailed" => {
                            let mut n = lock(&network);
                            n.0.remove(&id());
                            n.1 = Instant::now();
                        }
                        "Runtime.consoleAPICalled" => {
                            let level = match p.get("type").and_then(Value::as_str) {
                                Some("error") => LogLevel::Error,
                                Some("warning") => LogLevel::Warning,
                                Some("debug") => LogLevel::Debug,
                                _ => LogLevel::Info,
                            };
                            let _ = events.send(DriverEvent::Log { level, message: console_words(&p) });
                        }
                        "Runtime.exceptionThrown" => {
                            let _ = events.send(DriverEvent::Error { message: uncaught(&p), stack: None });
                        }
                        "Page.loadEventFired" | "Page.frameNavigated" => {
                            let _ = events.send(DriverEvent::Changed);
                        }
                        "Page.javascriptDialogOpening" => {
                            dialog.send_replace(Some(Dialog::opening(&p)));
                            let _ = events.send(DriverEvent::Changed);
                        }
                        "Page.javascriptDialogClosed" => {
                            dialog.send_replace(None);
                            let _ = events.send(DriverEvent::Changed);
                        }
                        _ => {}
                    }
                }
            })
        };
        for (method, params) in [
            ("Runtime.enable", json!({})),
            ("Network.enable", json!({})),
            ("Page.enable", json!({})),
            // The page counts as focused, as its clipboard asks, though another window may be in front.
            ("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })),
            ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": WATCH_JS })),
        ] {
            cdp.call(method, params).await?;
        }
        cdp.eval(WATCH_JS).await?;
        let size =
            cdp.eval("[window.innerWidth, window.innerHeight, window.devicePixelRatio, navigator.language]").await?;
        let num = |i: usize| size.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        let hello = Hello {
            driver: "browser".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocols: vec![PROTOCOL.into()],
            platform: "web".into(),
            locale: size.get(3).and_then(Value::as_str).map(str::to_string),
            screen: Size { width: num(0), height: num(1), scale: num(2).max(1.0) },
            abilities: vec![
                Ability::Tree,
                Ability::Act,
                Ability::Settle,
                Ability::Screenshot,
                Ability::Network,
                Ability::Logs,
            ],
            actions: [
                "tap",
                "doubleTap",
                "longPress",
                "setText",
                "chooseFile",
                "type",
                "erase",
                "scroll",
                "swipe",
                "key",
                "hideKeyboard",
                "setClipboard",
                "paste",
            ]
            .map(String::from)
            .to_vec(),
        };
        Ok(Self {
            cdp,
            hello,
            events,
            network,
            task,
            scale: 1.0,
            frames: Mutex::default(),
            places: tokio::sync::Mutex::default(),
            dialog,
            last_shot: Mutex::default(),
            last_fine: Mutex::default(),
            home: Mutex::default(),
            chooser: Mutex::default(),
        })
    }

    /// The same driver, its places in the screen's pixels (the page's times its
    /// device pixel ratio), as a Flutter app's own driver gives them: for its tree
    /// to join the app's, under the app's platform views.
    pub(crate) fn in_screen_pixels(mut self) -> Self {
        self.scale = self.hello.screen.scale.max(1.0);
        self
    }

    /// A point in the units this driver reports, as the page measures it.
    fn page_point(&self, p: Point) -> Point {
        Point { x: p.x / self.scale, y: p.y / self.scale }
    }

    /// Where a node's element is: where its frame's scripts run, where that frame is on the
    /// page, and the node's number there.
    fn place_of(&self, node: NodeId) -> Result<(Where, (f64, f64), u64), DriverError> {
        let frame = (node.0 >> FRAME_SHIFT) as usize;
        let own = node.0 & ((1 << FRAME_SHIFT) - 1);
        if frame == 0 {
            return Ok((Where::Page, (0.0, 0.0), own));
        }
        let frames = lock(&self.frames);
        let f = frames.get(frame - 1).ok_or_else(|| {
            DriverError::new(ErrorCode::StaleRef, "that element's frame is no longer on the page: the page changed")
        })?;
        Ok((f.place.clone(), f.offset, own))
    }

    async fn eval_at(&self, place: &Where, js: &str) -> Result<Value, DriverError> {
        self.unless_dialog(async { self.cdp.eval_where(place, js, false).await.map_err(failed) }).await
    }

    /// The dialog the page has open, if any.
    fn open_dialog(&self) -> Option<Dialog> {
        self.dialog.borrow().clone()
    }

    /// What a step on the page is told while a dialog holds it up.
    fn dialog_in_the_way(d: &Dialog) -> DriverError {
        DriverError::new(
            ErrorCode::Unsupported,
            format!(
                "{} is open, and the page does nothing until it is answered: tap its OK or Cancel \
                 (`tap: {{ id: dialog.ok }}`, `tap: {{ id: dialog.cancel }}`)",
                d.describe()
            ),
        )
    }

    /// Something done in the page, given up when the page opens a dialog meanwhile: the page
    /// would not answer until the dialog is.
    async fn unless_dialog<T>(
        &self,
        work: impl std::future::Future<Output = Result<T, DriverError>>,
    ) -> Result<T, DriverError> {
        let mut opened = self.dialog.subscribe();
        tokio::select! {
            biased;
            d = opened.wait_for(Option::is_some) => {
                let d = d.ok().and_then(|d| d.clone());
                Err(d.as_ref().map_or_else(|| failed("the page closed".into()), Self::dialog_in_the_way))
            }
            r = work => r,
        }
    }

    /// Answers the open dialog: OK (with what its field holds, for a prompt) or Cancel.
    async fn answer(&self, d: &Dialog, accept: bool) -> Result<(), DriverError> {
        let mut params = json!({ "accept": accept });
        if accept && d.kind == "prompt" {
            params["promptText"] = json!(d.text);
        }
        self.cdp.call("Page.handleJavaScriptDialog", params).await.map_err(failed)?;
        self.dialog.send_replace(None);
        Ok(())
    }

    /// A step while a dialog is open: its buttons and its field are the page's only elements.
    async fn act_on_dialog(&self, d: Dialog, action: Action) -> Result<(), DriverError> {
        let edit = |f: &dyn Fn(&mut String)| {
            self.dialog.send_modify(|o| {
                if let Some(o) = o {
                    f(&mut o.text);
                }
            })
        };
        match action {
            Action::Tap { node: Some(n), point: None } if n == dialog::OK => self.answer(&d, true).await,
            Action::Tap { node: Some(n), point: None } if n == dialog::CANCEL => self.answer(&d, false).await,
            Action::Tap { node: Some(n), point: None } if n == dialog::FIELD => Ok(()),
            Action::Key { key } if key.eq_ignore_ascii_case("enter") => self.answer(&d, true).await,
            Action::Key { key } if key.eq_ignore_ascii_case("escape") || key.eq_ignore_ascii_case("esc") => {
                self.answer(&d, d.kind == "alert").await
            }
            Action::SetText { node, text } if node == dialog::FIELD => {
                edit(&|t| *t = text.clone());
                Ok(())
            }
            Action::Type { text } if d.kind == "prompt" => {
                edit(&|t| t.push_str(&text));
                Ok(())
            }
            Action::Erase { count } if d.kind == "prompt" => {
                edit(&|t| {
                    for _ in 0..count.clamp(1, 500) {
                        t.pop();
                    }
                });
                Ok(())
            }
            Action::HideKeyboard => Ok(()),
            _ => Err(Self::dialog_in_the_way(&d)),
        }
    }

    /// The address the app was opened at.
    pub(crate) fn opened_at(&self, address: &str) {
        *lock(&self.home) = Some(address.to_string());
    }

    /// Waits, for `limit` at the most, until the browser shows the page it was started with. It starts on an
    /// empty one, and while it changes from the one to the other what it is asked waits for an answer.
    pub(crate) async fn page_shows(&self, limit: Duration) {
        let mut heard = self.cdp.events();
        let shows = async {
            loop {
                // The browser's own answer: it comes while the page has none.
                let tree = self.cdp.call("Page.getFrameTree", json!({})).await?;
                let at = tree.pointer("/frameTree/frame/url").and_then(Value::as_str).unwrap_or_default();
                if !matches!(at, "" | ":" | "about:blank") {
                    return Ok::<_, String>(());
                }
                loop {
                    match heard.recv().await {
                        Ok((method, _)) if method != "Page.frameNavigated" => {}
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => break,
                        Err(broadcast::error::RecvError::Closed) => return Ok(()),
                    }
                }
            }
        };
        // One that has not come is left to the steps, which say what is missing.
        let _ = tokio::time::timeout(limit, shows).await;
    }

    /// Goes to a link: an address, or one relative to the page's (`/orders/42`, `#settings`).
    pub(crate) async fn navigate(&self, link: &str) -> Result<(), String> {
        if let Some(d) = self.open_dialog() {
            return Err(format!("{} is open: answer it before going to a link", d.describe()));
        }
        // A link of no scheme of its own stays on the page's site: resolved as the browser
        // resolves it (`\host` and `/\host` name another host there), its origin must be the page's.
        let base = json!(lock(&self.home).clone().unwrap_or_default());
        let js = format!(
            "(() => {{ const base = /^https?:/.test(location.href) ? location.href : {base}; \
             const u = new URL({link}, base); \
             if (!URL.canParse({link}) && u.origin !== new URL(base).origin) return null; \
             return u.href; }})()",
            link = json!(link)
        );
        let url = self
            .cdp
            .eval(&js)
            .await?
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("`{link}` leads off the app's site: give the whole address"))?;
        // The page may ask before it is left ("leave this page?"), and the browser answers only once
        // that is: the link was followed as far as it goes, and the flow's next step gives the answer.
        // The answer is looked at first: a dialog of the page arrived at is not in the way.
        let mut opened = self.dialog.subscribe();
        let r = tokio::select! {
            biased;
            r = self.cdp.call("Page.navigate", json!({ "url": url })) => r?,
            Ok(_) = opened.wait_for(Option::is_some) => return Ok(()),
        };
        match r.get("errorText").and_then(Value::as_str) {
            Some(e) if !e.is_empty() => Err(format!("{url}: {e}")),
            _ => Ok(()),
        }
    }

    /// The page's closed shadow roots, as objects to hand the tree script: closed to the page's
    /// own scripts, not to the DevTools protocol. Looked for only where a custom element shows
    /// no open root, so a page with none costs one look.
    async fn closed_roots(&self) -> Vec<String> {
        const MAYBE: &str = "(() => { const any = r => [...r.querySelectorAll('*')].some(e => \
            (e.localName.includes('-') && !e.shadowRoot) || (e.shadowRoot && any(e.shadowRoot))); \
            return any(document); })()";
        if self.cdp.eval(MAYBE).await != Ok(Value::Bool(true)) {
            return Vec::new();
        }
        let Ok(doc) = self.cdp.call("DOM.getDocument", json!({ "depth": -1, "pierce": true })).await else {
            return Vec::new();
        };
        let mut ids = Vec::new();
        closed_in(&doc["root"], &mut ids);
        let mut out = Vec::new();
        for id in ids {
            if let Ok(r) = self.cdp.call("DOM.resolveNode", json!({ "nodeId": id, "objectGroup": GROUP })).await {
                out.extend(r.pointer("/object/objectId").and_then(Value::as_str).map(str::to_string));
            }
        }
        out
    }

    /// The page's own elements, its frames of the same origin and its closed shadow roots among them.
    async fn page_elements(&self) -> Result<Value, DriverError> {
        let closed = self.closed_roots().await;
        // The helpers first: a page loaded before they were set up has none.
        let Some(first) = closed.first() else {
            return self.cdp.eval(&format!("{WATCH_JS}; ({TREE_FN})()")).await.map_err(failed);
        };
        self.cdp.eval(WATCH_JS).await.map_err(failed)?;
        let args: Vec<Value> = closed.iter().map(|o| json!({ "objectId": o })).collect();
        let r = self
            .cdp
            .call(
                "Runtime.callFunctionOn",
                json!({ "functionDeclaration": TREE_FN, "objectId": first, "arguments": args, "returnByValue": true }),
            )
            .await;
        let _ = self.cdp.call("Runtime.releaseObjectGroup", json!({ "objectGroup": GROUP })).await;
        value_of(&r.map_err(failed)?).map_err(failed)
    }

    /// The page's frames of other origins, which its world can't read: a frame of another site
    /// is a target of its own, attached once; one of the same site gets a world of ours, made
    /// once. Each is placed where its element is on the page.
    async fn other_frames(&self) -> Vec<(String, Frame)> {
        let Ok(tree) = self.cdp.call("Page.getFrameTree", json!({})).await else { return Vec::new() };
        let origin = tree.pointer("/frameTree/frame/securityOrigin").and_then(Value::as_str).unwrap_or("").to_string();
        let mut ids: Vec<String> = Vec::new();
        frames_in(&tree["frameTree"], &origin, &mut ids);
        let targets: Vec<String> = match self.cdp.call_browser("Target.getTargets", json!({})).await {
            Ok(t) => t
                .get("targetInfos")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|t| t.get("type").and_then(Value::as_str) == Some("iframe"))
                .filter_map(|t| t.get("targetId").and_then(Value::as_str).map(str::to_string))
                .collect(),
            Err(_) => Vec::new(),
        };
        for t in &targets {
            if !ids.contains(t) {
                ids.push(t.clone());
            }
        }
        let mut out = Vec::new();
        let mut places = self.places.lock().await;
        places.retain(|id, _| ids.contains(id));
        for id in ids {
            // Where it is on the page: its element's box; a frame inside another site's has none here.
            let Some(offset) = self.frame_offset(&id).await else { continue };
            let place = match places.get(&id) {
                Some(p) => p.clone(),
                None => {
                    let made = if targets.contains(&id) {
                        let a =
                            self.cdp.call_browser("Target.attachToTarget", json!({ "targetId": id, "flatten": true }));
                        a.await
                            .ok()
                            .and_then(|a| a.get("sessionId").and_then(Value::as_str).map(|s| Where::Target(s.into())))
                    } else {
                        let w = self
                            .cdp
                            .call("Page.createIsolatedWorld", json!({ "frameId": id, "worldName": "rehearse" }));
                        w.await.ok().and_then(|w| w.get("executionContextId").and_then(Value::as_i64).map(Where::World))
                    };
                    let Some(p) = made else { continue };
                    places.insert(id.clone(), p.clone());
                    p
                }
            };
            out.push((id.clone(), Frame { id, place, offset }));
        }
        out
    }

    /// Where a frame is on the page now.
    async fn frame_offset(&self, id: &str) -> Option<(f64, f64)> {
        let owner = self.cdp.call("DOM.getFrameOwner", json!({ "frameId": id })).await.ok()?;
        let backend = owner.get("backendNodeId")?.clone();
        let boxed = self.cdp.call("DOM.getBoxModel", json!({ "backendNodeId": backend })).await.ok()?;
        let at = |i: usize| boxed.pointer(&format!("/model/content/{i}")).and_then(Value::as_f64);
        Some((at(0)?, at(1)?))
    }

    /// Where a node's frame is once it stays there: an element brought into view inside a frame
    /// moves the page around it too, and that page is another process's, a moment later. `None` for
    /// the page's own nodes, and for a frame that has gone.
    async fn frame_at_rest(&self, node: NodeId) -> Option<(f64, f64)> {
        let id = lock(&self.frames).get(((node.0 >> FRAME_SHIFT) as usize).checked_sub(1)?)?.id.clone();
        let until = Instant::now() + Duration::from_secs(1);
        let mut at = self.frame_offset(&id).await?;
        let mut same = 0;
        while same < 2 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(40)).await;
            let now = self.frame_offset(&id).await?;
            same = if now == at { same + 1 } else { 0 };
            at = now;
        }
        Some(at)
    }

    /// The page shown as in a window this size, whatever the window's own: a phone's, a tablet's.
    /// It lasts for the pages opened after it too.
    pub(crate) async fn resize(&self, width: u32, height: u32) -> Result<(), String> {
        let params = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
        self.cdp.call("Emulation.setDeviceMetricsOverride", params).await.map(|_| ())
    }

    async fn mouse(&self, kind: &str, p: Point, clicks: u32, modifiers: u32) -> Result<(), DriverError> {
        let button = if kind == "mouseMoved" { "none" } else { "left" };
        self.cdp
            .input(
                "Input.dispatchMouseEvent",
                json!({ "type": kind, "x": p.x, "y": p.y, "button": button, "clickCount": clicks, "modifiers": modifiers }),
            )
            .await
            .map_err(failed)
    }

    async fn click(&self, p: Point, clicks: u32) -> Result<(), DriverError> {
        self.mouse("mouseMoved", p, 0, 0).await?;
        for n in 1..=clicks {
            self.mouse("mousePressed", p, n, 0).await?;
            self.mouse("mouseReleased", p, n, 0).await?;
        }
        Ok(())
    }

    /// Where a node is now, brought into view; `stale_ref` once it has gone.
    /// Where a node is now, brought into view and not covered: a click at its middle lands on
    /// it, as a person's would, or the tap waits a moment for what covers it to go, then fails
    /// naming it, rather than click what is on top.
    async fn centre(&self, node: NodeId) -> Result<Point, DriverError> {
        let (place, offset, own) = self.place_of(node)?;
        let until = Instant::now() + UNCOVERED;
        loop {
            let v = self.eval_at(&place, &centre_js(own)).await?;
            let (Some(x), Some(y)) = (v.get(0).and_then(Value::as_f64), v.get(1).and_then(Value::as_f64)) else {
                return Err(DriverError::new(
                    ErrorCode::StaleRef,
                    "that element is no longer on the page: the page changed",
                ));
            };
            match v.get(2).and_then(Value::as_str) {
                None => {
                    let (dx, dy) = self.frame_at_rest(node).await.unwrap_or(offset);
                    return Ok(Point { x: x + dx, y: y + dy });
                }
                Some(cover) if Instant::now() >= until => {
                    return Err(DriverError::new(
                        ErrorCode::NoMatch,
                        format!(
                            "it is covered by {cover} at its middle, which would take the click: nothing was \
                             tapped. Close or wait for what covers it, or scroll it clear"
                        ),
                    ));
                }
                Some(_) => tokio::time::sleep(Duration::from_millis(150)).await,
            }
        }
    }

    async fn place(&self, node: Option<NodeId>, point: Option<Point>) -> Result<Point, DriverError> {
        match (node, point) {
            (_, Some(p)) => Ok(self.page_point(p)),
            (Some(n), None) => self.centre(n).await,
            (None, None) => Err(DriverError::new(ErrorCode::BadFlow, "a tap needs an element or a point")),
        }
    }

    /// Waits for a field that took `text` to show something other than what it `was`: a page that
    /// controls its field puts the old value back at once, and draws the new one a moment later.
    /// What else it shows is the page's to say (it caps it, formats it), as with what is typed.
    async fn redrawn(&self, place: &Where, el: &str, kind: &str, was: &str, text: &str) -> Result<(), DriverError> {
        let until = Instant::now() + REDRAWN;
        let shown = format!("(() => {{ const el = {el}; return el && el.isConnected ? el.value : null; }})()");
        if text == was {
            return Ok(());
        }
        loop {
            // Gone, or behind a dialog: the page heard the change, and went on from it.
            match self.eval_at(place, &shown).await {
                Ok(v) if v.as_str() == Some(was) => {}
                Err(e) if e.code == ErrorCode::NotConnected => return Err(e),
                _ => return Ok(()),
            }
            if Instant::now() >= until {
                return Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!(
                        "the {kind} field took `{text}`, and the page put \"{was}\" back: it still shows that after {}s",
                        REDRAWN.as_secs()
                    ),
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn key(&self, chord: &str) -> Result<(), DriverError> {
        let parts: Vec<&str> = chord.split('+').map(str::trim).collect();
        let (last, held) = parts.split_last().ok_or_else(|| DriverError::new(ErrorCode::BadFlow, "an empty key"))?;
        let mut modifiers = 0;
        for h in held {
            modifiers |= modifier(h).ok_or_else(|| {
                DriverError::new(
                    ErrorCode::Unsupported,
                    format!("`{h}` is not a key held in a chord: ctrl, shift, alt, meta"),
                )
            })?;
        }
        let (key, code, vk, text) = key_of(last).ok_or_else(|| {
            DriverError::new(
                ErrorCode::Unsupported,
                format!(
                    "`{last}` is not a key a page takes: enter, tab, escape, backspace, delete, space, home, end, \
                     pageUp, pageDown, up, down, left, right, f1 to f12, a letter or a digit, and chords such as ctrl+a"
                ),
            )
        })?;
        // With ctrl, alt or meta held, a letter is a shortcut, not typing.
        let text = if modifiers & 0b0111 != 0 { None } else { text };
        let mut down = json!({ "type": if text.is_some() { "keyDown" } else { "rawKeyDown" }, "key": key, "code": code,
            "windowsVirtualKeyCode": vk, "modifiers": modifiers });
        if let Some(t) = &text {
            down["text"] = json!(t);
        }
        self.cdp.input("Input.dispatchKeyEvent", down).await.map_err(failed)?;
        let up =
            json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "modifiers": modifiers });
        self.cdp.input("Input.dispatchKeyEvent", up).await.map_err(failed)
    }

    /// The chooser that opens within `wait` of what is done, if one does. The browser is told already to say
    /// that one opens rather than to open it.
    async fn chooser_opened(
        &self,
        place: &Where,
        wait: Duration,
        opening: impl Future<Output = Result<(), DriverError>>,
    ) -> Result<Option<Chooser>, DriverError> {
        let opens = self.cdp.next_event(place, "Page.fileChooserOpened");
        opening.await?;
        let mut dialog = self.dialog.subscribe();
        let said = tokio::select! {
            biased;
            said = opens => said.map_err(failed)?,
            // It asks something instead.
            _ = dialog.wait_for(Option::is_some) => return Ok(None),
            () = tokio::time::sleep(wait) => return Ok(None),
        };
        // The field is taken hold of, until its files are given: the page keeps it only until now.
        let field = match said.get("backendNodeId") {
            Some(node) => {
                let r = self.cdp.call_where(place, "DOM.resolveNode", json!({ "backendNodeId": node })).await;
                let r = r.map_err(failed)?;
                r.pointer("/object/objectId").and_then(Value::as_str).map(String::from)
            }
            None => None,
        };
        let several = said.get("mode").and_then(Value::as_str) == Some("selectMultiple");
        Ok(Some(Chooser { place: place.clone(), field, several }))
    }

    async fn insert(&self, text: &str) -> Result<(), DriverError> {
        self.cdp.call("Input.insertText", json!({ "text": text })).await.map(|_| ()).map_err(failed)
    }
}

#[async_trait]
impl Driver for BrowserDriver {
    fn hello(&self) -> &Hello {
        &self.hello
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        let read = |v: Value| -> Result<Vec<Element>, DriverError> {
            serde_json::from_value(v)
                .map_err(|e| DriverError::new(ErrorCode::Internal, format!("the page's elements: {e}")))
        };
        if let Some(d) = self.open_dialog() {
            let s = &self.hello.screen;
            return Ok(Tree { elements: d.elements(s.width, s.height, self.scale), settled: true, origin: None });
        }
        let mut elements = match self.unless_dialog(self.page_elements()).await {
            Ok(v) => read(v)?,
            // It opened while the page was read: the dialog is what shows.
            Err(e) => match self.open_dialog() {
                Some(_) => return Box::pin(self.tree()).await,
                None => return Err(e),
            },
        };
        // Each frame of another origin read where its scripts run, its nodes numbered apart and
        // placed where it is on the page. One that can't be read now (it is loading) is left out.
        let mut kept = Vec::new();
        for (id, frame) in self.other_frames().await {
            let script = format!("{WATCH_JS}; ({TREE_FN})()");
            let Ok(v) = self.cdp.eval_where(&frame.place, &script, false).await else {
                // A world dies with its frame's document: made again next time.
                self.places.lock().await.remove(&id);
                continue;
            };
            let Ok(mut theirs) = read(v) else { continue };
            let above = ((kept.len() + 1) as u64) << FRAME_SHIFT;
            for e in &mut theirs {
                e.node = NodeId(e.node.0 + above);
                e.parent = e.parent.map(|p| NodeId(p.0 + above));
                e.rect.x += frame.offset.0;
                e.rect.y += frame.offset.1;
            }
            elements.extend(theirs);
            kept.push(frame);
        }
        *lock(&self.frames) = kept;
        if self.scale != 1.0 {
            for e in &mut elements {
                let r = &mut e.rect;
                (r.x, r.y, r.width, r.height) =
                    (r.x * self.scale, r.y * self.scale, r.width * self.scale, r.height * self.scale);
            }
        }
        Ok(Tree { elements, settled: false, origin: None })
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        if let Some(d) = self.open_dialog() {
            return self.act_on_dialog(d, action).await;
        }
        let node = match &action {
            Action::Tap { node, .. }
            | Action::DoubleTap { node, .. }
            | Action::LongPress { node, .. }
            | Action::Scroll { node, .. } => *node,
            Action::SetText { node, .. } => Some(*node),
            _ => None,
        };
        if node.is_some_and(dialog::is_dialog_node) {
            return Err(DriverError::new(ErrorCode::StaleRef, "the dialog has been answered: it is no longer there"));
        }
        match action {
            Action::Tap { node, point } => {
                if let (Some(n), None) = (node, point) {
                    let (place, _, own) = self.place_of(n)?;
                    if self.eval_at(&place, &choose_js(own)).await? == Value::Bool(true) {
                        return Ok(());
                    }
                }
                let p = self.place(node, point).await?;
                self.click(p, 1).await
            }
            Action::DoubleTap { node, point } => {
                let p = self.place(node, point).await?;
                self.click(p, 2).await
            }
            Action::LongPress { node, point, duration_ms } => {
                let p = self.place(node, point).await?;
                self.mouse("mouseMoved", p, 0, 0).await?;
                self.mouse("mousePressed", p, 1, 0).await?;
                tokio::time::sleep(Duration::from_millis(duration_ms.unwrap_or(1000))).await;
                self.mouse("mouseReleased", p, 1, 0).await
            }
            // A finger's swipe, as on a phone: what is under it scrolls (a page, a list inside
            // it), and the page's touch and pointer handlers see it. A mouse dragged would
            // select the words it passes over instead.
            Action::Swipe { from, to, duration_ms, .. } => {
                let (from, to) = (self.page_point(from), self.page_point(to));
                let touch = |kind: &'static str, at: Option<Point>| {
                    let points: Vec<Value> = at.map(|p| json!({ "x": p.x, "y": p.y })).into_iter().collect();
                    self.cdp.input("Input.dispatchTouchEvent", json!({ "type": kind, "touchPoints": points }))
                };
                touch("touchStart", Some(from)).await.map_err(failed)?;
                let steps: u32 = 10;
                for i in 1..=steps {
                    let f = f64::from(i) / f64::from(steps);
                    let at = Point { x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f };
                    tokio::time::sleep(Duration::from_millis(duration_ms / u64::from(steps))).await;
                    touch("touchMove", Some(at)).await.map_err(failed)?;
                }
                touch("touchEnd", None).await.map_err(failed)
            }
            Action::SetText { node, text } => {
                // Focused and its whole content selected, so what is typed replaces it.
                let (place, _, own) = self.place_of(node)?;
                let el = format!("(window.__rehearseNodes || [])[{}]", own.wrapping_sub(1));
                let js = format!(
                    "(() => {{ const el = {el}; if (!el || !el.isConnected) return false; \
                     if (el.readOnly || el.getAttribute('aria-readonly') === 'true') return 'readOnly'; \
                     if (el.tagName === 'INPUT' && el.type === 'file') return 'file'; \
                     if (el.tagName === 'INPUT' && ['date', 'month', 'week', 'time', 'datetime-local'].includes(el.type)) \
                       return 'parts:' + el.type; \
                     el.scrollIntoView({{ block: 'center', behavior: 'instant' }}); el.focus(); \
                     if (typeof el.select === 'function') el.select(); else getSelection().selectAllChildren(el); \
                     return true; }})()"
                );
                match self.eval_at(&place, &js).await? {
                    Value::Bool(true) => {}
                    // A date, month, week or time field is drawn in parts that take no typed text: its value
                    // is set as its own picker sets it, and the page hears `input` and `change`.
                    Value::String(s) if s.starts_with("parts:") => {
                        let kind = s.trim_start_matches("parts:").to_string();
                        let set = format!(
                            "(() => {{ const el = {el}; if (!el) return null; el.focus(); \
                             const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; \
                             const was = el.value; setter.call(el, {text}); \
                             if (el.value !== {text}) {{ setter.call(el, was); return {{ was, refused: true }}; }} \
                             el.dispatchEvent(new Event('input', {{ bubbles: true }})); \
                             el.dispatchEvent(new Event('change', {{ bubbles: true }})); return {{ was }}; }})()",
                            text = json!(text)
                        );
                        let set = self.eval_at(&place, &set).await?;
                        let was = set.get("was").and_then(Value::as_str).unwrap_or_default();
                        if set.get("refused").is_none() {
                            return self.redrawn(&place, &el, &kind, was, &text).await;
                        }
                        let form = match kind.as_str() {
                            "date" => "2027-01-31",
                            "month" => "2027-01",
                            "week" => "2027-W05",
                            "time" => "09:30",
                            _ => "2027-01-31T09:30",
                        };
                        return Err(DriverError::new(
                            ErrorCode::Unsupported,
                            format!(
                                "a {kind} field takes its value as `{form}`, and `{text}` is not one: it keeps \
                                 \"{was}\""
                            ),
                        ));
                    }
                    Value::String(s) if s == "file" => {
                        return Err(DriverError::new(
                            ErrorCode::Unsupported,
                            "a file field takes no typing: `chooseFile: { id: …, file: … }` gives it a file of the \
                             workspace",
                        ));
                    }
                    Value::String(s) if s == "readOnly" => {
                        return Err(DriverError::new(
                            ErrorCode::Unsupported,
                            "that field is read-only: the page sets it some other way (a date field's calendar, \
                             a picker): tap it and choose, as a person would",
                        ));
                    }
                    _ => {
                        return Err(DriverError::new(
                            ErrorCode::StaleRef,
                            "that element is no longer on the page: the page changed",
                        ));
                    }
                }
                // What the page then does with it (caps it, formats it) is the app's to do, and a later
                // step's to check.
                if text.is_empty() { self.key("delete").await } else { self.insert(&text).await }
            }
            Action::Type { text } => self.insert(&text).await,
            Action::Erase { count } => {
                for _ in 0..count.clamp(1, 500) {
                    self.key("backspace").await?;
                }
                Ok(())
            }
            Action::Key { key } => self.key(&key).await,
            Action::Scroll { node, direction } => {
                let (dx, dy) = match direction {
                    Direction::Down => (0, 1),
                    Direction::Up => (0, -1),
                    Direction::Right => (1, 0),
                    Direction::Left => (-1, 0),
                };
                // The element, else the nearest of its containers that scrolls; else the page.
                // In the node's own frame: the page's, or one of another origin's.
                let (place, start) = match node {
                    Some(n) => {
                        let (place, _, own) = self.place_of(n)?;
                        (place, format!("(window.__rehearseNodes || [])[{}]", own.wrapping_sub(1)))
                    }
                    None => (Where::Page, "null".to_string()),
                };
                let js = format!("({SCROLL_FN})({start}, {dx}, {dy})");
                self.eval_at(&place, &js).await.map(|_| ())
            }
            // A page on a desktop has no on-screen keyboard: nothing to hide.
            Action::HideKeyboard => Ok(()),
            // The page's own clipboard, which its profile lets it read and write.
            Action::SetClipboard { text } => {
                let js = format!("navigator.clipboard.writeText({}).then(() => true)", json!(text));
                self.cdp.eval_as_person(&js).await.map(|_| ()).map_err(failed)
            }
            Action::Paste => {
                let text = self.cdp.eval_as_person("navigator.clipboard.readText()").await.map_err(failed)?;
                if text.as_str().is_none_or(str::is_empty) {
                    return Err(DriverError::new(ErrorCode::NoMatch, "the clipboard holds no text to paste"));
                }
                // Ctrl+V as the browser's own paste: the page sees its `paste` event, and the
                // focused field takes the text, as from a person's keyboard.
                let down = json!({ "type": "rawKeyDown", "key": "v", "code": "KeyV",
                    "windowsVirtualKeyCode": 86, "modifiers": 2, "commands": ["paste"] });
                self.cdp.input("Input.dispatchKeyEvent", down).await.map_err(failed)?;
                let up =
                    json!({ "type": "keyUp", "key": "v", "code": "KeyV", "windowsVirtualKeyCode": 86, "modifiers": 2 });
                self.cdp.input("Input.dispatchKeyEvent", up).await.map_err(failed)
            }
        }
    }

    async fn reveal(&self, node: NodeId) -> Result<bool, DriverError> {
        if self.open_dialog().is_some() || dialog::is_dialog_node(node) {
            return Ok(false);
        }
        let (place, _, own) = self.place_of(node)?;
        Ok(self.eval_at(&place, &reveal_js(own)).await? == Value::Bool(true))
    }

    async fn choose_files(&self, node: NodeId, files: &[PathBuf]) -> Result<(), DriverError> {
        if let Some(d) = self.open_dialog() {
            return Err(Self::dialog_in_the_way(&d));
        }
        if dialog::is_dialog_node(node) {
            return Err(DriverError::new(ErrorCode::StaleRef, "the dialog has been answered: it is no longer there"));
        }
        let tap = async {
            let at = self.centre(node).await?;
            self.click(at, 1).await
        };
        if !self.hold_chooser(Some(node), CHOOSER, Box::pin(tap)).await? {
            return Err(self.open_dialog().map_or_else(DriverError::no_chooser, |d| Self::dialog_in_the_way(&d)));
        }
        self.answer_chooser(files).await
    }

    async fn hold_chooser(
        &self,
        at: Option<NodeId>,
        wait: Duration,
        opening: Opening<'_>,
    ) -> Result<bool, DriverError> {
        let place = match (at, self.open_dialog()) {
            // A dialog's own buttons open none.
            (Some(_), Some(_)) => return opening.await.map(|()| false),
            (Some(n), None) if dialog::is_dialog_node(n) => return opening.await.map(|()| false),
            (Some(n), None) => self.place_of(n)?.0,
            (None, Some(d)) => return Err(Self::dialog_in_the_way(&d)),
            (None, None) => Where::Page,
        };
        let say =
            |on: bool| self.cdp.call_where(&place, "Page.setInterceptFileChooserDialog", json!({ "enabled": on }));
        if let Where::Target(_) = place {
            self.cdp.call_where(&place, "Page.enable", json!({})).await.map_err(failed)?;
        }
        // A frame read from a world of ours has its scripts in another, where nothing of ours can be put.
        let page_script = |js: &'static str| async {
            if !matches!(place, Where::World(_)) {
                let _ = self.cdp.eval_where(&place, js, false).await;
            }
        };
        say(true).await.map_err(failed)?;
        page_script(KEEP_FIELD_JS).await;
        let opened = if at.is_some() {
            self.chooser_opened(&place, wait, opening).await
        } else {
            // The app's own driver, inside the page, gives no answer once the page is held up by a dialog.
            self.chooser_opened(&place, wait, self.unless_dialog(opening)).await
        };
        // Put back either way. The page may be gone, or held up by a dialog: then no answer comes.
        let back = async { tokio::join!(say(false), page_script(LET_GO_JS)) };
        let _ = tokio::time::timeout(Duration::from_secs(1), back).await;
        let opened = opened?;
        let any = opened.is_some();
        *lock(&self.chooser) = opened;
        Ok(any)
    }

    async fn answer_chooser(&self, files: &[PathBuf]) -> Result<(), DriverError> {
        let unsupported = |why: String| Err(DriverError::new(ErrorCode::Unsupported, why));
        let Some(Chooser { place, field, several }) = lock(&self.chooser).clone() else {
            return unsupported("no file chooser is open".into());
        };
        let Some(field) = field else {
            return unsupported(
                "the chooser it opened is not a file field's (`<input type=\"file\">`), and can't be given files"
                    .into(),
            );
        };
        if files.len() > 1 && !several {
            return unsupported(format!("its field takes one file, and the step gives it {}", files.len()));
        }
        *lock(&self.chooser) = None;
        let (method, params) = if files.is_empty() {
            let cancel = "function () { this.dispatchEvent(new Event('cancel', { bubbles: true })); }";
            ("Runtime.callFunctionOn", json!({ "objectId": field, "functionDeclaration": cancel }))
        } else {
            ("DOM.setFileInputFiles", json!({ "files": files, "objectId": field }))
        };
        let mut opened = self.dialog.subscribe();
        let done = tokio::select! {
            biased;
            r = self.cdp.call_where(&place, method, params) => r.map(|_| ()).map_err(failed),
            // The page heard of its files, and asks something: the flow's next step answers.
            Ok(_) = opened.wait_for(Option::is_some) => return Ok(()),
        };
        // Let go of; one gone with its page is already.
        let _ = self.cdp.call_where(&place, "Runtime.releaseObject", json!({ "objectId": field })).await;
        done
    }

    async fn person_acts(&self) -> Result<(), DriverError> {
        // A page held up by a dialog runs nothing until the dialog is answered.
        if self.open_dialog().is_some() {
            return Ok(());
        }
        self.cdp.eval_as_person("0").await.map(|_| ()).map_err(failed)
    }

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        let deadline = Instant::now() + budget;
        loop {
            // A dialog holds the page still: nothing happens behind it until it is answered.
            if self.open_dialog().is_some() {
                return Ok(true);
            }
            let dom = self.eval_at(&Where::Page, "window.__rehearseQuiet ? window.__rehearseQuiet() : 1e9").await;
            let dom_quiet = dom.ok().and_then(|v| v.as_f64()).is_some_and(|ms| ms >= QUIET.as_millis() as f64);
            let net_quiet = {
                let n = lock(&self.network);
                // A request silent for a while is a long poll, or one whose end the browser never said: it doesn't count.
                n.0.values().all(|t| t.elapsed() >= SILENT) && n.1.elapsed() >= QUIET
            };
            if dom_quiet && net_quiet {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        // The browser draws nothing while a dialog is open: the page as it was last pictured.
        if self.open_dialog().is_some() {
            if let Some(shot) = lock(&self.last_shot).clone() {
                return Ok(shot);
            }
            return Err(DriverError::new(
                ErrorCode::Unsupported,
                "the page can't be pictured while its dialog is open",
            ));
        }
        // Asked while the page navigates, the old page never answers: the new one does, asked again.
        let mut shot = Err(String::new());
        for _ in 0..3 {
            shot = self
                .cdp
                .call_within("Page.captureScreenshot", json!({ "format": "png" }), Duration::from_millis(1200))
                .await;
            if shot.is_ok() {
                break;
            }
        }
        let shot = shot.map_err(failed)?;
        let data = shot.get("data").and_then(Value::as_str).unwrap_or_default();
        let png = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| DriverError::new(ErrorCode::Internal, format!("the page's picture: {e}")))?;
        *lock(&self.last_shot) = Some(png.clone());
        *lock(&self.last_fine) = None;
        Ok(png)
    }

    /// The page drawn again at a finer scale, not its picture enlarged.
    async fn screenshot_at(&self, scale: f64) -> Result<Shot, DriverError> {
        let plain = |png| Shot { png, scale: 1.0 };
        if scale <= 1.0 {
            return self.screenshot().await.map(plain);
        }
        if self.open_dialog().is_some() {
            // As it was last pictured, and as finely: what a guide covered in it is found in it again.
            let last = lock(&self.last_fine).clone();
            return match last {
                Some(shot) => Ok(shot),
                None => self.screenshot().await.map(plain),
            };
        }
        // The part of the page in view, in its own coordinates: a page may be scrolled.
        let view = "(v => [v.pageLeft, v.pageTop, v.width, v.height, devicePixelRatio])(window.visualViewport)";
        let view: Vec<f64> = serde_json::from_value(self.eval_at(&Where::Page, view).await?).unwrap_or_default();
        let &[x, y, width, height, ratio] = view.as_slice() else { return self.screenshot().await.map(plain) };
        let clip = json!({ "x": x, "y": y, "width": width, "height": height, "scale": scale });
        let shot = self
            .cdp
            .call_within("Page.captureScreenshot", json!({ "format": "png", "clip": clip }), Duration::from_secs(3))
            .await;
        let png = shot.ok().and_then(|s| {
            let data = s.get("data").and_then(Value::as_str)?;
            base64::engine::general_purpose::STANDARD.decode(data).ok()
        });
        // How much finer it came out is read from it: a browser may round, or not do it at all.
        let wide = png.as_ref().and_then(|p| Some(u32::from_be_bytes(p.get(16..20)?.try_into().ok()?)));
        match (png, wide) {
            (Some(png), Some(w)) if width * ratio > 0.0 => {
                let shot = Shot { png, scale: f64::from(w) / (width * ratio) };
                *lock(&self.last_fine) = Some(shot.clone());
                Ok(shot)
            }
            _ => self.screenshot().await.map(plain),
        }
    }

    /// The browser's own network emulation: every request of the page fails while offline.
    async fn set_network(&self, online: bool) -> Result<(), DriverError> {
        self.cdp
            .call(
                "Network.emulateNetworkConditions",
                json!({ "offline": !online, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1 }),
            )
            .await
            .map(|_| ())
            .map_err(failed)
    }

    async fn ping(&self) -> Result<(), DriverError> {
        // A page held up by its dialog is still there, waiting on an answer.
        if self.open_dialog().is_some() {
            return Ok(());
        }
        match self.eval_at(&Where::Page, "1").await {
            Err(_) if self.open_dialog().is_some() => Ok(()),
            r => r.map(|_| ()),
        }
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.events.subscribe()
    }

    fn is_connected(&self) -> bool {
        self.cdp.alive()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_as_the_browser_takes_them() {
        assert_eq!(key_of("enter").unwrap(), ("Enter".into(), "Enter".into(), 13, Some("\r".into())));
        assert_eq!(key_of("a").unwrap(), ("a".into(), "KeyA".into(), 65, Some("a".into())));
        assert_eq!(key_of("7").unwrap().1, "Digit7");
        assert_eq!(key_of("F5").unwrap(), ("F5".into(), "F5".into(), 116, None));
        assert!(key_of("lock").is_none());
        assert_eq!(modifier("ctrl"), Some(2));
        assert_eq!(modifier("x"), None);
    }

    /// A chooser's field that is not on the page is the browser's to throw away once the chooser is held
    /// back: here it is told to clean up before it is even asked for the field.
    #[tokio::test]
    #[ignore = "needs Chrome or Edge: cargo xtask driver"]
    async fn browser_a_field_that_is_not_on_the_page_is_there_for_its_files() {
        let Some(browser) = crate::web::find_browser() else {
            eprintln!("note: no Chrome, Edge or Chromium here, so a loose file field was not tried");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.csv");
        std::fs::write(&file, "x").unwrap();
        let args = [
            format!("--user-data-dir={}", dir.path().join("profile").display()),
            "--no-first-run".into(),
            "--headless=new".into(),
            "--app=data:text/html,<p>page".into(),
        ];
        let mut command = rehearse_process::command(&browser, &args, dir.path());
        let (mut child, devtools) = rehearse_process::spawn_browser(&mut command).unwrap();
        let cdp = Cdp::attach(devtools, Duration::from_secs(30)).await.unwrap();
        let page = BrowserDriver::new(cdp).await.unwrap();
        for way in ["i.click()", "i.showPicker()", "i.dispatchEvent(new MouseEvent('click'))"] {
            let opens = format!(
                "(() => {{ window.got = null; const i = document.createElement('input'); i.type = 'file'; \
                 i.onchange = () => {{ window.got = i.files.length }}; {way}; }})()"
            );
            let opening = async {
                page.cdp.eval_as_person(&opens).await.map_err(failed)?;
                page.cdp.call("HeapProfiler.collectGarbage", json!({})).await.map(|_| ()).map_err(failed)
            };
            let opened = page.hold_chooser(None, Duration::from_secs(1), Box::pin(opening)).await;
            assert_eq!(opened, Ok(true), "{way}");
            page.cdp.call("HeapProfiler.collectGarbage", json!({})).await.unwrap();
            page.answer_chooser(std::slice::from_ref(&file)).await.unwrap();
            assert_eq!(page.cdp.eval("window.got").await.unwrap(), json!(1), "{way}");
        }
        let own = "[HTMLElement.prototype.click, HTMLInputElement.prototype.showPicker, \
                   EventTarget.prototype.dispatchEvent].every(f => String(f).includes('[native code]'))";
        assert_eq!(page.cdp.eval(own).await.unwrap(), json!(true), "the page's own functions are its own again");
        child.kill().await.unwrap();
    }

    /// A server that never answers holds a launch up no longer than it is told to wait.
    #[tokio::test]
    #[ignore = "needs Chrome or Edge: cargo xtask driver"]
    async fn browser_a_page_that_never_comes_is_not_waited_for_without_end() {
        let Some(browser) = crate::web::find_browser() else {
            eprintln!("note: no Chrome, Edge or Chromium here, so a page that never comes was not tried");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let args = [
            format!("--user-data-dir={}", dir.path().join("profile").display()),
            "--no-first-run".into(),
            "--headless=new".into(),
            format!("--app=http://{}/", silent.local_addr().unwrap()),
        ];
        let mut command = rehearse_process::command(&browser, &args, dir.path());
        let (mut child, devtools) = rehearse_process::spawn_browser(&mut command).unwrap();
        let cdp = Cdp::attach(devtools, Duration::from_secs(30)).await.unwrap();
        let page = BrowserDriver::new(cdp).await.unwrap();
        let since = Instant::now();
        page.page_shows(Duration::from_millis(300)).await;
        let waited = since.elapsed();
        assert!(waited >= Duration::from_millis(300) && waited < Duration::from_secs(5), "{waited:?}");
        assert!(page.tree().await.unwrap().elements.is_empty());
        child.kill().await.unwrap();
    }

    #[test]
    fn a_node_names_its_element_by_its_place() {
        assert!(centre_js(3).contains("[2]"));
    }

    #[test]
    fn closed_shadow_roots_are_found_at_any_depth_and_in_frames() {
        let doc = json!({ "nodeId": 1, "children": [
            { "nodeId": 2, "shadowRoots": [{ "nodeId": 3, "shadowRootType": "open", "children": [
                { "nodeId": 4, "shadowRoots": [{ "nodeId": 5, "shadowRootType": "closed" }] }
            ] }] },
            { "nodeId": 6, "contentDocument": { "nodeId": 7, "children": [
                { "nodeId": 8, "shadowRoots": [{ "nodeId": 9, "shadowRootType": "closed" }] }
            ] } }
        ] });
        let mut ids = Vec::new();
        closed_in(&doc, &mut ids);
        assert_eq!(ids, [5, 9], "closed ones only, inside an open root and inside a frame");
    }

    #[test]
    fn frames_of_another_origin_are_those_read_apart() {
        let tree = json!({ "frame": { "id": "main", "securityOrigin": "http://127.0.0.1:5000" }, "childFrames": [
            { "frame": { "id": "same", "securityOrigin": "http://127.0.0.1:5000" }, "childFrames": [
                { "frame": { "id": "deep", "securityOrigin": "https://pay.example" } }
            ] },
            { "frame": { "id": "away", "securityOrigin": "http://localhost:5000" } }
        ] });
        let mut ids = Vec::new();
        frames_in(&tree, "http://127.0.0.1:5000", &mut ids);
        assert_eq!(ids, ["deep", "away"], "a frame of the page's own origin is read with the page");
    }
}
