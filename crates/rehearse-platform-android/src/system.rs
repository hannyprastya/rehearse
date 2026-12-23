//! The Android outside driver: the device's screen as UIAutomator sees it,
//! touched through `input`, all through `adb`. It sees what the operating
//! system shows over an app (a permission dialog, the PIN pad), which an
//! app's own driver can't.
//!
//! It answers the same calls as an app's driver, with fewer abilities: no
//! settling (the core polls its tree instead), no double tap (`input` is
//! too slow to make two taps one), and `type` only in ASCII.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use rehearse_ports::{Driver, DriverError};
use rehearse_protocol::{
    Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, NodeId, PROTOCOL, Point, Rect, Size, States,
    Tree,
};
use tokio::sync::broadcast;

use crate::{AndroidDevice, lock, shell_quote};

/// What turns airplane mode back off, once a flow turned it on.
const AIRPLANE_OFF: &str = "cmd connectivity airplane-mode disable";

#[derive(Debug)]
pub(crate) struct SystemDriver {
    device: AndroidDevice,
    hello: Hello,
    /// The rectangles of the last tree's nodes, by node, to act on them.
    last: Mutex<Vec<Rect>>,
    events: broadcast::Sender<DriverEvent>,
    /// Shell lines that put back what this driver changed, shared with the device.
    undo: crate::undo::Undo,
    /// The helper on the device, when it runs there: fast trees, real touches, any language.
    /// Without it, UIAutomator's dump and `input`.
    helper: Option<std::sync::Arc<crate::helper::Helper>>,
}

/// A swipe as the helper reads one: from `x1`, `y1` to `x2`, `y2`.
fn swipe_args(from: Point, to: Point, ms: u64) -> serde_json::Value {
    serde_json::json!({ "x1": from.x, "y1": from.y, "x2": to.x, "y2": to.y, "ms": ms })
}

/// How long a field just tapped may take to accept text.
const FIELD_READY: Duration = Duration::from_secs(3);

/// Whether the helper says the field isn't there yet, or not yet taking text.
fn field_not_ready(e: &str) -> bool {
    e.contains("no field has the focus") || e.contains("the field would not take the text")
}

fn helper_failed(e: String) -> DriverError {
    DriverError::new(ErrorCode::Internal, e)
}

/// The helper's tree: each node with UIAutomator's attributes, as a dump has them.
fn elements_of(v: &serde_json::Value) -> Vec<Element> {
    let items = v.get("elements").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
    items
        .iter()
        .filter_map(|e| {
            let node = NodeId(e.get("node")?.as_u64()?);
            let parent = e.get("parent").and_then(serde_json::Value::as_u64).map(NodeId);
            let attrs: Vec<(String, String)> = e
                .get("attrs")?
                .as_object()?
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                .collect();
            Some(element(node, parent, &attrs))
        })
        .collect()
}

fn err(e: crate::DeviceError) -> DriverError {
    DriverError::new(ErrorCode::Internal, e.0)
}

impl SystemDriver {
    pub(crate) async fn new(device: AndroidDevice, undo: crate::undo::Undo) -> Result<Self, DriverError> {
        let size = device.shell("wm size").await.map_err(err)?;
        let density = device.shell("wm density").await.map_err(err)?;
        let (width, height) = parse_size(&size)
            .ok_or_else(|| DriverError::new(ErrorCode::Internal, format!("`wm size` said: {}", size.trim())))?;
        let scale = parse_density(&density).map_or(1.0, |d| d / 160.0);
        let locale = device.shell("getprop persist.sys.locale").await.ok().map(|l| l.trim().to_string());
        let helper = crate::helper::Helper::get(&device, &undo).await.ok();
        let mut hello = Hello {
            driver: "uiautomator".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocols: vec![PROTOCOL.into()],
            platform: "android".into(),
            locale: locale.filter(|l| !l.is_empty()),
            screen: Size { width, height, scale },
            abilities: vec![Ability::Tree, Ability::Act, Ability::Screenshot, Ability::Network],
            actions: ["tap", "longPress", "setText", "type", "erase", "scroll", "swipe", "key"]
                .map(String::from)
                .to_vec(),
        };
        if helper.is_some() {
            hello.abilities.push(Ability::Settle);
            hello.actions.push("doubleTap".into());
        }
        let (events, _) = broadcast::channel(16);
        Ok(Self { device, hello, last: Mutex::new(Vec::new()), events, undo, helper })
    }

    /// A touch where `p` is: the helper's, else `input`'s.
    async fn touch(&self, op: &str, p: Point, extra: serde_json::Value) -> Result<bool, DriverError> {
        let Some(h) = &self.helper else { return Ok(false) };
        let mut args = serde_json::json!({ "x": p.x, "y": p.y });
        if let (Some(a), Some(e)) = (args.as_object_mut(), extra.as_object()) {
            a.extend(e.clone());
        }
        h.call(op, args).await.map_err(helper_failed)?;
        Ok(true)
    }

    async fn input(&self, line: &str) -> Result<(), DriverError> {
        self.device.shell(&format!("input {line}")).await.map(|_| ()).map_err(err)
    }

    /// Closes Android's dialog that an app "isn't responding" or "keeps stopping", when it is none of the
    /// flow's, and says whether there was one: after a switch of users a busy device's launcher raises
    /// either, over whatever the flow is doing. One about the flow's own app is the flow's to answer.
    async fn close_dialog_in_the_way(&self, elements: &[Element]) -> bool {
        const CLOSE: &str = "android:id/aerr_close";
        let Some(close) = elements.iter().find(|e| e.id.as_deref() == Some(CLOSE)) else { return false };
        let focus = self.device.shell("dumpsys window | grep mCurrentFocus || true").await.unwrap_or_default();
        if !crate::trouble_showing(&focus).is_some_and(|p| self.device.in_the_way(&p)) {
            return false;
        }
        if self.touch("tap", close.rect.center(), serde_json::json!({})).await.is_err() {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        true
    }

    /// Where a node from the last tree is, or a point given.
    fn place(&self, node: Option<NodeId>, point: Option<Point>) -> Result<Point, DriverError> {
        if let Some(p) = point {
            return Ok(p);
        }
        let rect = node.and_then(|n| lock(&self.last).get((n.0 as usize).wrapping_sub(1)).copied());
        rect.map(|r| r.center()).ok_or_else(|| {
            DriverError::new(ErrorCode::StaleRef, "that element is no longer on screen: the screen changed")
        })
    }

    fn rect_of(&self, node: Option<NodeId>) -> Rect {
        let screen = Rect { x: 0.0, y: 0.0, width: self.hello.screen.width, height: self.hello.screen.height };
        node.and_then(|n| lock(&self.last).get((n.0 as usize).wrapping_sub(1)).copied()).unwrap_or(screen)
    }
}

#[async_trait]
impl Driver for SystemDriver {
    fn hello(&self) -> &Hello {
        &self.hello
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        if let Some(h) = &self.helper {
            let mut elements = elements_of(&h.call("tree", serde_json::json!({})).await.map_err(helper_failed)?);
            if self.close_dialog_in_the_way(&elements).await {
                elements = elements_of(&h.call("tree", serde_json::json!({})).await.map_err(helper_failed)?);
            }
            *lock(&self.last) = elements.iter().map(|e| e.rect).collect();
            return Ok(Tree { elements, settled: false, origin: None });
        }
        // UIAutomator refuses while the screen is busy ("could not get idle
        // state"); one more try usually lands in a quiet moment.
        let mut last_error = String::new();
        for _ in 0..2 {
            let out = self.device.adb(&["exec-out", "uiautomator", "dump", "/dev/tty"]).await.map_err(err)?;
            match parse_dump(&out) {
                Some(elements) => {
                    *lock(&self.last) = elements.iter().map(|e| e.rect).collect();
                    return Ok(Tree { elements, settled: false, origin: None });
                }
                // The window in front can't be read (a frozen app's): nothing
                // is readable now, so steps waiting on the screen keep waiting.
                None if out.contains("null root node") => {
                    lock(&self.last).clear();
                    return Ok(Tree { elements: Vec::new(), settled: false, origin: None });
                }
                None => last_error = out.trim().chars().take(300).collect(),
            }
        }
        Err(DriverError::new(ErrorCode::Internal, format!("UIAutomator gave no tree: {last_error}")))
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        match action {
            Action::Tap { node, point } => {
                let p = self.place(node, point)?;
                if self.touch("tap", p, serde_json::json!({})).await? {
                    return Ok(());
                }
                self.input(&format!("tap {} {}", p.x.round(), p.y.round())).await
            }
            Action::DoubleTap { node, point } if self.helper.is_some() => {
                let p = self.place(node, point)?;
                self.touch("doubleTap", p, serde_json::json!({})).await.map(|_| ())
            }
            Action::LongPress { node, point, duration_ms } => {
                let p = self.place(node, point)?;
                let ms = duration_ms.unwrap_or(1000);
                if self.touch("longPress", p, serde_json::json!({ "ms": ms })).await? {
                    return Ok(());
                }
                let (x, y) = (p.x.round(), p.y.round());
                self.input(&format!("swipe {x} {y} {x} {y} {ms}")).await
            }
            Action::Swipe { from, to, duration_ms, .. } if self.helper.is_some() => {
                self.touch("swipe", from, swipe_args(from, to, duration_ms)).await.map(|_| ())
            }
            Action::Scroll { node, direction } if self.helper.is_some() => {
                let (from, to) = scroll_path(self.rect_of(node), direction);
                self.touch("swipe", from, swipe_args(from, to, 400)).await.map(|_| ())
            }
            // The helper sets the focused field's text whole: any language, and no keyboard to type it.
            Action::SetText { node, text } if self.helper.is_some() => {
                let p = self.place(Some(node), None)?;
                self.touch("tap", p, serde_json::json!({})).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                let h = self.helper.as_ref().ok_or_else(|| helper_failed("no helper".into()))?;
                // While the keyboard slides up, a field that has just taken the
                // focus can refuse: asked again until it takes the text.
                let until = tokio::time::Instant::now() + FIELD_READY;
                loop {
                    match h.call("setText", serde_json::json!({ "text": text })).await {
                        Ok(_) => return Ok(()),
                        Err(e) if field_not_ready(&e) && tokio::time::Instant::now() < until => {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                        Err(e) => return Err(helper_failed(e)),
                    }
                }
            }
            Action::Type { text } if self.helper.is_some() => {
                let h = self.helper.as_ref().ok_or_else(|| helper_failed("no helper".into()))?;
                h.call("type", serde_json::json!({ "text": text })).await.map(|_| ()).map_err(helper_failed)
            }
            Action::Swipe { from, to, duration_ms, .. } => {
                let line = format!(
                    "swipe {} {} {} {} {duration_ms}",
                    from.x.round(),
                    from.y.round(),
                    to.x.round(),
                    to.y.round()
                );
                self.input(&line).await
            }
            Action::Scroll { node, direction } => {
                let (from, to) = scroll_path(self.rect_of(node), direction);
                let line = format!("swipe {} {} {} {} 400", from.x.round(), from.y.round(), to.x.round(), to.y.round());
                self.input(&line).await
            }
            Action::SetText { node, text } => {
                let typed = input_text(&text)?;
                let p = self.place(Some(node), None)?;
                self.input(&format!("tap {} {}", p.x.round(), p.y.round())).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                // Everything in the field, selected, then gone.
                self.input("keycombination KEYCODE_CTRL_LEFT KEYCODE_A").await?;
                self.input("keyevent KEYCODE_DEL").await?;
                if !text.is_empty() {
                    self.input(&format!("text {typed}")).await?;
                }
                Ok(())
            }
            Action::Type { text } => {
                let typed = input_text(&text)?;
                self.input(&format!("text {typed}")).await
            }
            Action::Erase { count } => {
                let dels = vec!["KEYCODE_DEL"; count.clamp(1, 500) as usize].join(" ");
                self.input(&format!("keyevent {dels}")).await
            }
            Action::Key { key } => {
                let codes = key_codes(&key)?;
                match codes.as_slice() {
                    // Sent without waiting for an app to take it: a key to a
                    // frozen app must still arrive, so Android can say it
                    // isn't responding. `--async` came with Android 13.
                    [one] => {
                        let out = self.device.shell(&format!("input keyevent --async {one}")).await.map_err(err)?;
                        if out.contains("Error") || out.contains("Usage") {
                            return self.input(&format!("keyevent {one}")).await;
                        }
                        Ok(())
                    }
                    many => self.input(&format!("keycombination {}", many.join(" "))).await,
                }
            }
            Action::HideKeyboard | Action::SetClipboard { .. } | Action::Paste => Err(DriverError::new(
                ErrorCode::Unsupported,
                format!("`{}` is the app's: give the step its app with `on:`, not `system:`", action.name()),
            )),
            Action::DoubleTap { .. } => Err(DriverError::new(
                ErrorCode::Unsupported,
                "the system's screens can't be double-tapped: `input` makes two separate taps",
            )),
        }
    }

    /// With the helper: until the screen has had no change for 300 ms, as UiAutomation sees it.
    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        let Some(h) = &self.helper else { return Ok(true) };
        let v = h
            .call("idle", serde_json::json!({ "quiet": 300, "timeout": budget.as_millis() as u64 }))
            .await
            .map_err(helper_failed)?;
        Ok(v.get("idle").and_then(serde_json::Value::as_bool).unwrap_or(true))
    }

    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        let png = self.device.adb_bytes(&["exec-out", "screencap", "-p"]).await.map_err(err)?;
        if !png.starts_with(b"\x89PNG") {
            return Err(DriverError::new(ErrorCode::Internal, "`screencap` gave no PNG"));
        }
        Ok(png)
    }

    /// The whole device's network, by airplane mode; `adb` and the app's
    /// own connection to the runner, which `adb` carries, stay up.
    async fn set_network(&self, online: bool) -> Result<(), DriverError> {
        if online {
            self.device.shell(AIRPLANE_OFF).await.map_err(err)?;
            self.undo.remove(AIRPLANE_OFF);
            return Ok(());
        }
        let now = self.device.shell("cmd connectivity airplane-mode").await.map_err(err)?;
        if now.trim() == "enabled" {
            return Ok(());
        }
        self.device.shell("cmd connectivity airplane-mode enable").await.map_err(err)?;
        self.undo.push(AIRPLANE_OFF.into());
        Ok(())
    }

    async fn ping(&self) -> Result<(), DriverError> {
        self.device.shell("true").await.map(|_| ()).map_err(err)
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.events.subscribe()
    }

    fn is_connected(&self) -> bool {
        true
    }
}

/// The line that makes a finger go across a rectangle, so the content moves
/// as `direction` says: scrolling down shows what is below, so the finger
/// goes up.
pub fn scroll_path(r: Rect, direction: Direction) -> (Point, Point) {
    let c = r.center();
    let (near, far) = (0.25, 0.75);
    match direction {
        Direction::Down => (Point { x: c.x, y: r.y + r.height * far }, Point { x: c.x, y: r.y + r.height * near }),
        Direction::Up => (Point { x: c.x, y: r.y + r.height * near }, Point { x: c.x, y: r.y + r.height * far }),
        Direction::Right => (Point { x: r.x + r.width * far, y: c.y }, Point { x: r.x + r.width * near, y: c.y }),
        Direction::Left => (Point { x: r.x + r.width * near, y: c.y }, Point { x: r.x + r.width * far, y: c.y }),
    }
}

/// Text for `input text`, as one word for the device's shell. `input`
/// reads `%s` as a space (so a typed `%s` can't be told from one) and types
/// ASCII only.
pub fn input_text(text: &str) -> Result<String, DriverError> {
    if let Some(c) = text.chars().find(|c| !c.is_ascii() || c.is_ascii_control()) {
        return Err(DriverError::new(
            ErrorCode::Unsupported,
            format!("the system's screens take typed ASCII only, and this has {c:?}"),
        ));
    }
    Ok(shell_quote(&text.replace(' ', "%s")))
}

/// The Android key codes for a key or a chord, as `key` steps name them.
pub fn key_codes(key: &str) -> Result<Vec<String>, DriverError> {
    key.split('+')
        .map(|part| {
            let code = match part.trim().to_lowercase().as_str() {
                "home" => "KEYCODE_HOME",
                "back" => "KEYCODE_BACK",
                "enter" => "KEYCODE_ENTER",
                "tab" => "KEYCODE_TAB",
                "escape" | "esc" => "KEYCODE_ESCAPE",
                "backspace" => "KEYCODE_DEL",
                "delete" => "KEYCODE_FORWARD_DEL",
                "space" => "KEYCODE_SPACE",
                "end" => "KEYCODE_MOVE_END",
                "pageup" => "KEYCODE_PAGE_UP",
                "pagedown" => "KEYCODE_PAGE_DOWN",
                f if f.len() <= 3
                    && f.strip_prefix('f')
                        .and_then(|n| n.parse::<u8>().ok())
                        .is_some_and(|n| (1..=12).contains(&n)) =>
                {
                    return Ok(format!("KEYCODE_{}", f.to_uppercase()));
                }
                "up" => "KEYCODE_DPAD_UP",
                "down" => "KEYCODE_DPAD_DOWN",
                "left" => "KEYCODE_DPAD_LEFT",
                "right" => "KEYCODE_DPAD_RIGHT",
                "power" => "KEYCODE_POWER",
                "lock" => "KEYCODE_SLEEP",
                "wake" | "wakeup" => "KEYCODE_WAKEUP",
                "volumeup" => "KEYCODE_VOLUME_UP",
                "volumedown" => "KEYCODE_VOLUME_DOWN",
                "menu" => "KEYCODE_MENU",
                "recents" | "apps" => "KEYCODE_APP_SWITCH",
                "ctrl" | "control" => "KEYCODE_CTRL_LEFT",
                "shift" => "KEYCODE_SHIFT_LEFT",
                "alt" => "KEYCODE_ALT_LEFT",
                "meta" | "cmd" => "KEYCODE_META_LEFT",
                p if p.len() == 1 && p.chars().all(|c| c.is_ascii_alphanumeric()) => {
                    return Ok(format!("KEYCODE_{}", p.to_uppercase()));
                }
                other => {
                    return Err(DriverError::new(
                        ErrorCode::Unsupported,
                        format!(
                            "`{other}` is not a key the system's screens know: home, back, enter, tab, escape, \
                             backspace, space, up, down, left, right, power, lock, wake, volumeUp, volumeDown, \
                             menu, recents, a letter or a digit, and chords such as ctrl+a"
                        ),
                    ));
                }
            };
            Ok(code.to_string())
        })
        .collect()
}

/// `Physical size: 1080x2400`, and `Override size:` when set, which wins.
pub fn parse_size(out: &str) -> Option<(f64, f64)> {
    let pick = |prefix: &str| {
        out.lines().find_map(|l| l.trim().strip_prefix(prefix)).and_then(|s| {
            let (w, h) = s.trim().split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
    };
    pick("Override size:").or_else(|| pick("Physical size:"))
}

/// `Physical density: 420`, and `Override density:` when set, which wins.
pub fn parse_density(out: &str) -> Option<f64> {
    let pick =
        |prefix: &str| out.lines().find_map(|l| l.trim().strip_prefix(prefix)).and_then(|s| s.trim().parse().ok());
    pick("Override density:").or_else(|| pick("Physical density:"))
}

/// The elements of a `uiautomator dump`, in tree order. `None` when the
/// output holds no hierarchy (UIAutomator said why instead).
pub fn parse_dump(xml: &str) -> Option<Vec<Element>> {
    let start = xml.find("<hierarchy")?;
    let end = xml.rfind("</hierarchy>").or_else(|| xml.rfind("/>"))?;
    let body = &xml[start..end];
    let mut elements = Vec::new();
    let mut parents: Vec<NodeId> = Vec::new();
    let mut at = 0;
    while let Some(lt) = body[at..].find('<') {
        let tag_start = at + lt;
        let rest = &body[tag_start..];
        if rest.starts_with("</node") {
            parents.pop();
            at = tag_start + rest.find('>')? + 1;
            continue;
        }
        if !rest.starts_with("<node") {
            at = tag_start + rest.find('>')? + 1;
            continue;
        }
        let close = tag_end(rest)?;
        let tag = &rest[..close];
        let self_closing = tag.ends_with('/');
        let node = NodeId(elements.len() as u64 + 1);
        elements.push(element(node, parents.last().copied(), &attributes(tag)));
        if !self_closing {
            parents.push(node);
        }
        at = tag_start + close + 1;
    }
    Some(elements)
}

/// Where a tag ends: the first `>` outside quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quoted = false;
    for (i, c) in tag.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '>' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag.trim_start_matches("<node");
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].trim().to_string();
        let after = &rest[eq + 2..];
        let Some(close) = after.find('"') else { break };
        out.push((name, unescape(&after[..close])));
        rest = &after[close + 1..];
    }
    out
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        let Some(semi) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let entity = &after[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e => e
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| e.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&after[..=semi]),
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// `[0,63][1080,210]`.
pub fn parse_bounds(b: &str) -> Option<Rect> {
    let nums: Vec<f64> = b
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    match nums.as_slice() {
        [x1, y1, x2, y2] => Some(Rect { x: *x1, y: *y1, width: (x2 - x1).max(0.0), height: (y2 - y1).max(0.0) }),
        _ => None,
    }
}

/// The role a node's Android class plays.
pub fn role_of(class: &str, scrollable: bool) -> &'static str {
    let short = class.rsplit('.').next().unwrap_or(class);
    match short {
        "Button" | "ImageButton" | "FloatingActionButton" | "MaterialButton" => "button",
        "EditText" | "AutoCompleteTextView" | "TextInputEditText" => "textField",
        "CheckBox" | "CheckedTextView" => "checkbox",
        "RadioButton" => "radio",
        "Switch" | "SwitchCompat" | "SwitchMaterial" | "ToggleButton" => "switch",
        "SeekBar" | "RatingBar" => "slider",
        "ImageView" => "image",
        "TextView" => "text",
        "WebView" => "group",
        _ if scrollable => "list",
        s if s.ends_with("ListView") || s.ends_with("RecyclerView") || s.ends_with("ScrollView") => "list",
        _ => "group",
    }
}

fn element(node: NodeId, parent: Option<NodeId>, attrs: &[(String, String)]) -> Element {
    let get = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let yes = |name: &str| get(name) == Some("true");
    let non_empty = |name: &str| get(name).filter(|v| !v.is_empty()).map(str::to_string);
    let class = get("class").unwrap_or("");
    let role = role_of(class, yes("scrollable"));
    let rect = get("bounds").and_then(parse_bounds).unwrap_or_default();
    let text = non_empty("text");
    let desc = non_empty("content-desc");
    let hint = non_empty("hint");
    let (label, value) = if role == "textField" {
        (desc.or(hint.clone()), if yes("password") { None } else { text })
    } else {
        (text.or(desc), None)
    };
    let mut actions = Vec::new();
    if yes("clickable") || role == "textField" {
        actions.push("tap".to_string());
    }
    if yes("long-clickable") {
        actions.push("longPress".to_string());
    }
    if yes("scrollable") {
        actions.push("scroll".to_string());
    }
    if role == "textField" {
        actions.push("setText".to_string());
    }
    Element {
        node,
        parent,
        id: non_empty("resource-id"),
        role: Some(role.to_string()),
        label,
        value,
        hint: if role == "textField" { None } else { hint },
        states: States {
            enabled: Some(yes("enabled")),
            checked: if yes("checkable") { Some(yes("checked")) } else { None },
            focused: if yes("focusable") { Some(yes("focused")) } else { None },
            selected: Some(yes("selected")),
            obscured: yes("password").then_some(true),
        },
        rect,
        hidden: rect.width <= 0.0 || rect.height <= 0.0,
        actions,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const DUMP: &str = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation="0"><node index="0" text="" resource-id="" class="android.widget.FrameLayout" package="com.google.android.permissioncontroller" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][1080,2400]"><node index="0" text="Allow &lt;Rehearse&gt; to take pictures &amp; record video?" resource-id="com.android.permissioncontroller:id/permission_message" class="android.widget.TextView" package="com.google.android.permissioncontroller" content-desc="" checkable="false" checked="false" clickable="false" enabled="true" focusable="false" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[126,1010][954,1171]" /><node index="1" text="While using the app" resource-id="com.android.permissioncontroller:id/permission_allow_foreground_only_button" class="android.widget.Button" package="com.google.android.permissioncontroller" content-desc="" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[126,1255][954,1381]" /><node index="2" text="1234" resource-id="com.android.systemui:id/pinEntry" class="android.widget.EditText" package="com.android.systemui" content-desc="PIN area" checkable="false" checked="false" clickable="true" enabled="true" focusable="true" focused="true" scrollable="false" long-clickable="false" password="true" selected="false" bounds="[0,0][0,0]" /><node index="3" text="" resource-id="" class="android.widget.CheckBox" package="x" content-desc="Remember" checkable="true" checked="true" clickable="true" enabled="false" focusable="true" focused="false" scrollable="false" long-clickable="false" password="false" selected="false" bounds="[0,0][10,10]" /></node></hierarchy>UI hierchary dumped to: /dev/tty"#;

    #[test]
    fn a_dump_becomes_elements_in_tree_order() {
        let els = parse_dump(DUMP).unwrap();
        assert_eq!(els.len(), 5);
        assert_eq!(els[0].parent, None);
        assert!(els[1..].iter().all(|e| e.parent == Some(NodeId(1))));
        assert_eq!(els[1].label.as_deref(), Some("Allow <Rehearse> to take pictures & record video?"));
        assert_eq!(els[1].role.as_deref(), Some("text"));
        let allow = &els[2];
        assert_eq!(
            allow.id.as_deref(),
            Some("com.android.permissioncontroller:id/permission_allow_foreground_only_button")
        );
        assert_eq!(allow.role.as_deref(), Some("button"));
        assert_eq!(allow.label.as_deref(), Some("While using the app"));
        assert_eq!(allow.rect, Rect { x: 126.0, y: 1255.0, width: 828.0, height: 126.0 });
        assert!(allow.actions.contains(&"tap".to_string()));
        assert!(!allow.hidden);
    }

    #[test]
    fn a_field_shows_its_text_as_its_value_and_hides_a_password() {
        let els = parse_dump(DUMP).unwrap();
        let pin = &els[3];
        assert_eq!(pin.role.as_deref(), Some("textField"));
        assert_eq!(pin.label.as_deref(), Some("PIN area"));
        assert_eq!(pin.value, None, "a password field's text is not reported");
        assert_eq!(pin.states.focused, Some(true));
        assert!(pin.hidden, "it has no area");
        assert!(pin.actions.contains(&"setText".to_string()));
    }

    #[test]
    fn states_come_from_the_flags() {
        let els = parse_dump(DUMP).unwrap();
        let check = &els[4];
        assert_eq!(check.role.as_deref(), Some("checkbox"));
        assert_eq!(check.label.as_deref(), Some("Remember"), "no text, so the description");
        assert_eq!(check.states.checked, Some(true));
        assert_eq!(check.states.enabled, Some(false));
        assert_eq!(els[1].states.checked, None, "a label is neither checked nor not");
    }

    #[test]
    fn what_uiautomator_says_instead_of_a_tree_is_no_tree() {
        assert_eq!(parse_dump("ERROR: could not get idle state.\n"), None);
        let empty = parse_dump("<?xml version='1.0' ?><hierarchy rotation=\"0\"></hierarchy>").unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn entities_and_bounds() {
        assert_eq!(unescape("a &amp; b &#10;c &#x41; &bogus; &"), "a & b \nc A &bogus; &");
        assert_eq!(parse_bounds("[0,63][1080,210]"), Some(Rect { x: 0.0, y: 63.0, width: 1080.0, height: 147.0 }));
        assert_eq!(parse_bounds("nonsense"), None);
    }

    #[test]
    fn roles_from_classes() {
        assert_eq!(role_of("android.widget.Button", false), "button");
        assert_eq!(role_of("android.widget.Switch", false), "switch");
        assert_eq!(role_of("androidx.recyclerview.widget.RecyclerView", true), "list");
        assert_eq!(role_of("android.widget.LinearLayout", false), "group");
        assert_eq!(role_of("android.widget.FrameLayout", true), "list");
    }

    #[test]
    fn screen_size_and_density_prefer_the_override() {
        assert_eq!(parse_size("Physical size: 1080x2400\n"), Some((1080.0, 2400.0)));
        assert_eq!(parse_size("Physical size: 1080x2400\nOverride size: 720x1600\n"), Some((720.0, 1600.0)));
        assert_eq!(parse_density("Physical density: 420\n"), Some(420.0));
        assert_eq!(parse_density("Physical density: 420\nOverride density: 320\n"), Some(320.0));
    }

    #[test]
    fn typed_text_is_one_shell_word_with_spaces_as_input_spells_them() {
        assert_eq!(input_text("1234").unwrap(), "'1234'");
        assert_eq!(input_text("a b").unwrap(), "'a%sb'");
        assert_eq!(input_text("it's 50%").unwrap(), "'it'\\''s%s50%'");
        assert_eq!(input_text("café").unwrap_err().code, ErrorCode::Unsupported);
    }

    #[test]
    fn keys_and_chords() {
        assert_eq!(key_codes("home").unwrap(), ["KEYCODE_HOME"]);
        assert_eq!(key_codes("volumeUp").unwrap(), ["KEYCODE_VOLUME_UP"]);
        assert_eq!(key_codes("ctrl+a").unwrap(), ["KEYCODE_CTRL_LEFT", "KEYCODE_A"]);
        assert_eq!(key_codes("lock").unwrap(), ["KEYCODE_SLEEP"]);
        assert_eq!(key_codes("f5").unwrap(), ["KEYCODE_F5"]);
        assert_eq!(key_codes("pageDown").unwrap(), ["KEYCODE_PAGE_DOWN"]);
        assert_eq!(key_codes("delete").unwrap(), ["KEYCODE_FORWARD_DEL"]);
        for k in rehearse_flow::steps::Key::NAMED.iter().chain(rehearse_flow::steps::Key::DEVICE) {
            assert!(key_codes(k).is_ok(), "every key a flow can name is one Android knows: {k}");
        }
        assert!(key_codes("hyperdrive").unwrap_err().message.contains("volumeUp"));
    }

    #[test]
    fn a_swipe_says_where_it_starts_and_ends() {
        let args = swipe_args(Point { x: 1.0, y: 2.0 }, Point { x: 3.0, y: 4.0 }, 400);
        assert_eq!(args, serde_json::json!({ "x1": 1.0, "y1": 2.0, "x2": 3.0, "y2": 4.0, "ms": 400 }));
    }

    #[test]
    fn only_a_field_not_ready_is_asked_again() {
        assert!(field_not_ready("the helper: java.lang.IllegalStateException: the field would not take the text"));
        assert!(field_not_ready("the helper: java.lang.IllegalStateException: no field has the focus"));
        assert!(!field_not_ready("the helper did not answer `setText`"));
    }

    #[test]
    fn scrolling_down_moves_the_finger_up() {
        let r = Rect { x: 0.0, y: 0.0, width: 100.0, height: 1000.0 };
        let (from, to) = scroll_path(r, Direction::Down);
        assert!(from.y > to.y);
        let (from, to) = scroll_path(r, Direction::Up);
        assert!(from.y < to.y);
        let (from, to) = scroll_path(r, Direction::Right);
        assert!(from.x > to.x);
    }
}
