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
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use rehearse_ports::{Driver, DriverError};
use rehearse_protocol::{
    Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, LogLevel, NodeId, PROTOCOL, Point, Size, Tree,
};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::cdp::Cdp;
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
/// in the page, by node, for the actions that follow.
const TREE_JS: &str = r#"(() => {
  const nodes = [], out = [];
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
  const INLINE = ['B', 'I', 'EM', 'STRONG', 'SPAN', 'SMALL', 'CODE', 'BR', 'SUB', 'SUP', 'MARK', 'ABBR', 'TIME', 'Q', 'S', 'U'];
  const ownText = el => clean(Array.from(el.childNodes).filter(n => n.nodeType === 3).map(n => n.textContent).join(' '));
  const inlineOnly = el => Array.from(el.children).every(c => INLINE.includes(c.tagName) && !roleOf(c));
  const nameOf = (el, role) => {
    let l = el.getAttribute('aria-label');
    const by = el.getAttribute('aria-labelledby');
    if (!l && by) l = by.split(/\s+/).map(id => (el.ownerDocument.getElementById(id) || {}).innerText || '').join(' ');
    if (!l && el.labels && el.labels.length) l = Array.from(el.labels).map(x => x.innerText).join(' ');
    if (!l && el.tagName === 'IMG') l = el.alt;
    if (!l && el.tagName === 'INPUT' && ['button', 'submit', 'reset'].includes(el.type)) l = el.value;
    if (!l && !['textField', 'comboBox', 'list'].includes(role)) l = el.innerText;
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
    if (!role && (own || whole && clean(el.innerText))) role = 'text';
    let me = parent;
    if (role) {
      // An option is drawn by its list, not where it is: it is where its list is.
      const r = rectOf(el.tagName === 'OPTION' && el.closest('select') || el);
      const field = role === 'textField' || role === 'comboBox';
      const secret = el.tagName === 'INPUT' && el.type === 'password';
      // A list's value is the words of what is chosen, as a person reads it.
      const shown = el.tagName === 'SELECT' ? (el.selectedOptions[0] || {}).text
        : el.value !== undefined ? el.value : el.innerText;
      const value = field ? (secret ? undefined : clean(shown))
        : role === 'slider' ? clean(el.value) : undefined;
      const tappable = TAPS.includes(role) || el.hasAttribute('onclick') || el.hasAttribute('tabindex');
      const actions = tappable ? ['tap', 'doubleTap', 'longPress'] : [];
      if (role === 'textField') actions.push('setText');
      if (el.scrollHeight > el.clientHeight + 1 && /(auto|scroll)/.test(s.overflowY)) actions.push('scroll');
      const ac = el.getAttribute('aria-checked'), as = el.getAttribute('aria-selected');
      nodes.push(el);
      const node = nodes.length;
      out.push({
        node, parent: parent || undefined,
        id: clean(el.getAttribute('data-testid')) || clean(el.id),
        role,
        label: role === 'text' ? (whole ? clean(el.innerText) : own) : role === 'header' ? clean(el.innerText) : nameOf(el, role),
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
        hidden: s.visibility === 'hidden' || s.opacity === '0' || r.width <= 0 || r.height <= 0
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
    if (el.shadowRoot) for (const c of el.shadowRoot.children) visit(c, me);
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
})()"#;

/// The element a node names, brought into view: where its centre is on the
/// page (a frame's element included), or null when it has gone.
fn centre_js(node: u64) -> String {
    format!(
        "{WATCH_JS}; (() => {{ const el = (window.__rehearseNodes || [])[{i}]; if (!el || !el.isConnected) return null; \
         el.scrollIntoView({{ block: 'center', inline: 'center' }}); const r = window.__rehearseRect(el); \
         return [r.left + r.width / 2, r.top + r.height / 2]; }})()",
        i = node.wrapping_sub(1)
    )
}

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
}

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

impl BrowserDriver {
    pub(crate) async fn new(cdp: Cdp) -> Result<Self, String> {
        let cdp = Arc::new(cdp);
        let (events, _) = broadcast::channel(256);
        let network: Arc<Mutex<(HashMap<String, Instant>, Instant)>> =
            Arc::new(Mutex::new((HashMap::new(), Instant::now())));
        let mut heard = cdp.events();
        let task = {
            let (events, network) = (events.clone(), network.clone());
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
                            let words: Vec<String> = p
                                .get("args")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .map(|v| match v.get("value") {
                                            Some(Value::String(s)) => s.clone(),
                                            Some(other) => other.to_string(),
                                            None => {
                                                v.get("description").and_then(Value::as_str).unwrap_or("").to_string()
                                            }
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            let _ = events.send(DriverEvent::Log { level, message: words.join(" ") });
                        }
                        "Runtime.exceptionThrown" => {
                            let d = p.get("exceptionDetails").cloned().unwrap_or_default();
                            let message = d
                                .pointer("/exception/description")
                                .or_else(|| d.get("text"))
                                .and_then(Value::as_str)
                                .unwrap_or("an uncaught error")
                                .to_string();
                            let _ = events.send(DriverEvent::Error { message, stack: None });
                        }
                        "Page.loadEventFired" | "Page.frameNavigated" => {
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
        Ok(Self { cdp, hello, events, network, task, scale: 1.0 })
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
    async fn centre(&self, node: NodeId) -> Result<Point, DriverError> {
        let v = self.cdp.eval(&centre_js(node.0)).await.map_err(failed)?;
        match (v.get(0).and_then(Value::as_f64), v.get(1).and_then(Value::as_f64)) {
            (Some(x), Some(y)) => Ok(Point { x, y }),
            _ => Err(DriverError::new(ErrorCode::StaleRef, "that element is no longer on the page: the page changed")),
        }
    }

    async fn place(&self, node: Option<NodeId>, point: Option<Point>) -> Result<Point, DriverError> {
        match (node, point) {
            (_, Some(p)) => Ok(self.page_point(p)),
            (Some(n), None) => self.centre(n).await,
            (None, None) => Err(DriverError::new(ErrorCode::BadFlow, "a tap needs an element or a point")),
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
        // The helpers first: a page loaded before they were set up has none.
        let v = self.cdp.eval(&format!("{WATCH_JS}; {TREE_JS}")).await.map_err(failed)?;
        let mut elements: Vec<Element> = serde_json::from_value(v)
            .map_err(|e| DriverError::new(ErrorCode::Internal, format!("the page's elements: {e}")))?;
        if self.scale != 1.0 {
            for e in &mut elements {
                let r = &mut e.rect;
                (r.x, r.y, r.width, r.height) =
                    (r.x * self.scale, r.y * self.scale, r.width * self.scale, r.height * self.scale);
            }
        }
        Ok(Tree { elements, settled: false })
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        match action {
            Action::Tap { node, point } => {
                if let (Some(n), None) = (node, point) {
                    if self.cdp.eval(&choose_js(n.0)).await.map_err(failed)? == Value::Bool(true) {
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
            Action::Swipe { from, to, duration_ms } => {
                let (from, to) = (self.page_point(from), self.page_point(to));
                self.mouse("mouseMoved", from, 0, 0).await?;
                self.mouse("mousePressed", from, 1, 0).await?;
                let steps: u32 = 10;
                for i in 1..=steps {
                    let f = f64::from(i) / f64::from(steps);
                    let at = Point { x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f };
                    tokio::time::sleep(Duration::from_millis(duration_ms / u64::from(steps))).await;
                    self.cdp
                        .input(
                            "Input.dispatchMouseEvent",
                            json!({ "type": "mouseMoved", "x": at.x, "y": at.y, "button": "left", "buttons": 1 }),
                        )
                        .await
                        .map_err(failed)?;
                }
                self.mouse("mouseReleased", to, 1, 0).await
            }
            Action::SetText { node, text } => {
                // Focused and its whole content selected, so what is typed replaces it.
                let js = format!(
                    "(() => {{ const el = (window.__rehearseNodes || [])[{i}]; if (!el || !el.isConnected) return false; \
                     el.scrollIntoView({{ block: 'center' }}); el.focus(); \
                     if (typeof el.select === 'function') el.select(); else getSelection().selectAllChildren(el); \
                     return true; }})()",
                    i = node.0.wrapping_sub(1)
                );
                if self.cdp.eval(&js).await.map_err(failed)? != Value::Bool(true) {
                    return Err(DriverError::new(
                        ErrorCode::StaleRef,
                        "that element is no longer on the page: the page changed",
                    ));
                }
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
                let start = node
                    .map_or("null".to_string(), |n| format!("(window.__rehearseNodes || [])[{}]", n.0.wrapping_sub(1)));
                let js = format!(
                    "(() => {{ let el = {start}; \
                     while (el && el !== document.body && !(el.scrollHeight > el.clientHeight + 1 || el.scrollWidth > el.clientWidth + 1)) el = el.parentElement; \
                     const t = el && el !== document.body ? el : (document.scrollingElement || document.documentElement); \
                     t.scrollBy({{ left: {dx} * t.clientWidth * 0.8, top: {dy} * t.clientHeight * 0.8, behavior: 'instant' }}); \
                     return true; }})()"
                );
                self.cdp.eval(&js).await.map(|_| ()).map_err(failed)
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

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        let deadline = Instant::now() + budget;
        loop {
            let dom = self.cdp.eval("window.__rehearseQuiet ? window.__rehearseQuiet() : 1e9").await;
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
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| DriverError::new(ErrorCode::Internal, format!("the page's picture: {e}")))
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
        self.cdp.eval("1").await.map(|_| ()).map_err(failed)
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

    #[test]
    fn a_node_names_its_element_by_its_place() {
        assert!(centre_js(3).contains("[2]"));
    }
}
