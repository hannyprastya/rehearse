//! The iOS outside driver: the simulator's screen as XCUITest sees it,
//! through Rehearse's runner there. It sees what the system shows over an
//! app (a permission's alert), an app with no driver inside, and the page in
//! a web view, which an app's own driver can't.
//!
//! The tree is that of the apps this simulator started that are in front,
//! then SpringBoard's, which holds the system's alerts and the home screen.
//! It answers the same calls as an app's driver, with fewer keys: only those
//! a simulator's keyboard has. XCUITest doesn't say when the screen has
//! stopped moving, so to settle the runner compares pictures of it.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use rehearse_ports::{Driver, DriverError};
use rehearse_protocol::{
    Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, NodeId, PROTOCOL, Point, Rect, Size, States,
    Tree,
};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::lock;
use crate::runner::Runner;

#[derive(Debug)]
pub(crate) struct SystemDriver {
    runner: Arc<Runner>,
    hello: Hello,
    /// The apps this simulator started, by bundle: those in front are read.
    apps: Arc<Mutex<BTreeSet<String>>>,
    /// The rectangles of the last tree's nodes, by node, to act on them.
    last: Mutex<Vec<Rect>>,
    events: broadcast::Sender<DriverEvent>,
}

/// How long the screen must stay still to count as settled, in milliseconds: as on Android.
const QUIET: u64 = 300;

fn failed(e: String) -> DriverError {
    DriverError::new(ErrorCode::Internal, e)
}

impl SystemDriver {
    pub(crate) async fn new(runner: Arc<Runner>, apps: Arc<Mutex<BTreeSet<String>>>) -> Result<Self, DriverError> {
        let screen = runner.call("screen", json!({})).await.map_err(failed)?;
        let get = |k: &str| screen.get(k).and_then(Value::as_f64);
        let (Some(width), Some(height)) = (get("width"), get("height")) else {
            return Err(failed(format!("the runner gave no screen: {screen}")));
        };
        let hello = Hello {
            driver: "xcuitest".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocols: vec![PROTOCOL.into()],
            platform: "ios".into(),
            locale: None,
            screen: Size { width, height, scale: get("scale").unwrap_or(1.0) },
            abilities: vec![Ability::Tree, Ability::Act, Ability::Settle, Ability::Screenshot],
            actions: ["tap", "doubleTap", "longPress", "setText", "type", "erase", "scroll", "swipe", "key"]
                .map(String::from)
                .to_vec(),
        };
        let (events, _) = broadcast::channel(16);
        Ok(Self { runner, hello, apps, last: Mutex::new(Vec::new()), events })
    }

    async fn call(&self, op: &str, args: Value) -> Result<Value, DriverError> {
        self.runner.call(op, args).await.map_err(failed)
    }

    /// Closes the alerts that are up, as someone who declines each.
    pub(crate) async fn close_alerts(&self) -> Result<(), DriverError> {
        self.call("closeAlerts", json!({})).await.map(|_| ())
    }

    async fn touch(&self, op: &str, p: Point, extra: Value) -> Result<(), DriverError> {
        let mut args = json!({ "x": p.x, "y": p.y });
        if let (Some(a), Some(e)) = (args.as_object_mut(), extra.as_object()) {
            a.extend(e.clone());
        }
        self.call(op, args).await.map(|_| ())
    }

    fn rect(&self, node: NodeId) -> Option<Rect> {
        lock(&self.last).get((node.0 as usize).wrapping_sub(1)).copied()
    }

    /// Where a node from the last tree is, or a point given.
    fn place(&self, node: Option<NodeId>, point: Option<Point>) -> Result<Point, DriverError> {
        if let Some(p) = point {
            return Ok(p);
        }
        node.and_then(|n| self.rect(n)).map(|r| r.center()).ok_or_else(|| {
            DriverError::new(ErrorCode::StaleRef, "that element is no longer on screen: the screen changed")
        })
    }

    fn screen(&self) -> Rect {
        Rect { x: 0.0, y: 0.0, width: self.hello.screen.width, height: self.hello.screen.height }
    }
}

#[async_trait]
impl Driver for SystemDriver {
    fn hello(&self) -> &Hello {
        &self.hello
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        let apps: Vec<String> = lock(&self.apps).iter().cloned().collect();
        let v = self.call("tree", json!({ "apps": apps })).await?;
        let elements = elements_of(&v, self.screen());
        *lock(&self.last) = elements.iter().map(|e| e.rect).collect();
        Ok(Tree { elements, settled: false, origin: None })
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        match action {
            Action::Tap { node, point } => self.touch("tap", self.place(node, point)?, json!({})).await,
            Action::DoubleTap { node, point } => self.touch("doubleTap", self.place(node, point)?, json!({})).await,
            Action::LongPress { node, point, duration_ms } => {
                let ms = duration_ms.unwrap_or(1000);
                self.touch("longPress", self.place(node, point)?, json!({ "ms": ms })).await
            }
            Action::Swipe { from, to, duration_ms, .. } => {
                self.call("swipe", swipe_args(from, to, duration_ms)).await.map(|_| ())
            }
            Action::Scroll { node, direction } => {
                let r = node.and_then(|n| self.rect(n)).unwrap_or_else(|| self.screen());
                let (from, to) = scroll_path(r, direction);
                self.call("swipe", swipe_args(from, to, 400)).await.map(|_| ())
            }
            // The field tapped, then its text replaced whole through the keyboard: any language.
            Action::SetText { node, text } => {
                self.touch("tap", self.place(Some(node), None)?, json!({})).await?;
                tokio::time::sleep(Duration::from_millis(300)).await;
                self.call("setText", json!({ "text": text })).await.map(|_| ())
            }
            Action::Type { text } => self.call("type", json!({ "text": text })).await.map(|_| ()),
            Action::Erase { count } => self.call("erase", json!({ "count": count })).await.map(|_| ()),
            Action::Key { key } => self.call("key", json!({ "key": key_name(&key)? })).await.map(|_| ()),
            Action::HideKeyboard | Action::SetClipboard { .. } | Action::Paste => Err(DriverError::new(
                ErrorCode::Unsupported,
                format!("`{}` is the app's: give the step its app with `on:`, not `system:`", action.name()),
            )),
        }
    }

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        let v = self.call("still", json!({ "quiet": QUIET, "timeout": budget.as_millis() as u64 })).await?;
        Ok(v.get("still").and_then(Value::as_bool).unwrap_or(true))
    }

    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        let v = self.call("screenshot", json!({})).await?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(v.get("png").and_then(Value::as_str).unwrap_or_default())
            .map_err(|e| failed(format!("the runner's picture: {e}")))?;
        if !png.starts_with(b"\x89PNG") {
            return Err(failed("the runner gave no PNG".into()));
        }
        Ok(png)
    }

    async fn set_network(&self, _online: bool) -> Result<(), DriverError> {
        Err(DriverError::new(
            ErrorCode::Unsupported,
            "a simulator shares this machine's network, so it can't go offline alone",
        ))
    }

    async fn ping(&self) -> Result<(), DriverError> {
        self.call("ping", json!({})).await.map(|_| ())
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.events.subscribe()
    }

    fn is_connected(&self) -> bool {
        true
    }
}

/// A swipe as the runner reads one: from `x1`, `y1` to `x2`, `y2`.
fn swipe_args(from: Point, to: Point, ms: u64) -> Value {
    json!({ "x1": from.x, "y1": from.y, "x2": to.x, "y2": to.y, "ms": ms })
}

/// The line that makes a finger go across a rectangle, so the content moves
/// as `direction` says: scrolling down shows what is below, so the finger goes up.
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

/// The keys a simulator's keyboard and buttons have, as the runner names them.
pub fn key_name(key: &str) -> Result<&'static str, DriverError> {
    match key.trim().to_lowercase().as_str() {
        "home" => Ok("home"),
        "enter" => Ok("enter"),
        "tab" => Ok("tab"),
        "space" => Ok("space"),
        "backspace" => Ok("backspace"),
        other => Err(DriverError::new(
            ErrorCode::Unsupported,
            format!(
                "`{other}` is not a key an iOS simulator's outside driver knows: home, enter, tab, space, backspace"
            ),
        )),
    }
}

/// The role XCUITest's kind of element plays.
pub fn role_of(kind: &str) -> &'static str {
    match kind {
        "button" | "icon" | "key" | "menuItem" | "tab" => "button",
        "textField" | "secureTextField" | "searchField" | "textView" => "textField",
        "checkBox" => "checkbox",
        "radioButton" => "radio",
        "switch" | "toggle" => "switch",
        "slider" => "slider",
        "link" => "link",
        "image" => "image",
        "staticText" => "text",
        "table" | "collectionView" | "scrollView" => "list",
        _ => "group",
    }
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The runner's tree: each element as XCUITest gives it, its rectangle in the screen's pixels.
pub fn elements_of(v: &Value, screen: Rect) -> Vec<Element> {
    let items = v.get("elements").and_then(Value::as_array).cloned().unwrap_or_default();
    items.iter().filter_map(|e| element(e, &screen)).collect()
}

fn element(e: &Value, screen: &Rect) -> Option<Element> {
    let text = |k: &str| e.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    let yes = |k: &str| e.get(k).and_then(Value::as_bool).unwrap_or(false);
    let node = NodeId(e.get("node")?.as_u64()?);
    let parent = e.get("parent").and_then(Value::as_u64).map(NodeId);
    let kind = e.get("type").and_then(Value::as_str).unwrap_or("other");
    let role = role_of(kind);
    let r: Vec<f64> = e.get("rect")?.as_array()?.iter().filter_map(Value::as_f64).collect();
    let rect = match r.as_slice() {
        [x, y, w, h] => Rect { x: *x, y: *y, width: w.max(0.0), height: h.max(0.0) },
        _ => return None,
    };
    let secure = kind == "secureTextField";
    let placeholder = text("placeholder");
    // XCUITest gives an empty field its placeholder as its value.
    let value = text("value").filter(|v| Some(v) != placeholder.as_ref());
    let (label, value, hint) = match role {
        "textField" => (text("label").or(placeholder.clone()), if secure { None } else { value }, None),
        "switch" | "checkbox" | "radio" => (text("label"), None, placeholder),
        _ => (text("label").or(value), None, placeholder),
    };
    let checked = match role {
        "switch" | "checkbox" | "radio" => Some(text("value").as_deref() == Some("1")),
        _ => None,
    };
    let mut actions = Vec::new();
    if matches!(role, "button" | "link" | "checkbox" | "radio" | "switch" | "textField") || kind == "cell" {
        actions.push("tap".to_string());
    }
    if role == "textField" {
        actions.push("setText".to_string());
    }
    if role == "list" {
        actions.push("scroll".to_string());
    }
    Some(Element {
        node,
        parent,
        id: text("id"),
        role: Some(role.to_string()),
        label,
        value,
        hint,
        states: States {
            enabled: Some(yes("enabled")),
            checked,
            focused: (role == "textField").then(|| yes("focused")),
            selected: Some(yes("selected")),
            obscured: secure.then_some(true),
        },
        rect,
        // Nothing of it on the screen: another page of the home screen, a list's far end.
        hidden: rect.width <= 0.0 || rect.height <= 0.0 || !overlaps(&rect, screen),
        actions,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0.0, y: 0.0, width: 1206.0, height: 2622.0 };

    fn tree() -> Value {
        json!({ "elements": [
            { "node": 1, "type": "application", "label": "Plain", "rect": [0, 0, 1206, 2622], "enabled": true },
            { "node": 2, "parent": 1, "type": "secureTextField", "placeholder": "PIN", "value": "••••",
              "rect": [60, 300, 1086, 132], "enabled": true, "focused": true },
            { "node": 3, "parent": 1, "type": "textField", "placeholder": "Name", "value": "Name",
              "rect": [60, 500, 1086, 132], "enabled": true },
            { "node": 4, "parent": 1, "type": "button", "id": "signIn", "label": "Sign in",
              "rect": [60, 700, 300, 132], "enabled": false },
            { "node": 5, "parent": 1, "type": "switch", "label": "Remember", "value": "1",
              "rect": [60, 900, 300, 132], "enabled": true },
            { "node": 6, "parent": 1, "type": "icon", "id": "Maps", "label": "Maps",
              "rect": [-1133, 264, 505, 573], "enabled": true },
            { "node": 7, "parent": 1, "type": "staticText", "label": "Welcome back", "rect": [60, 1100, 600, 60] },
            { "node": 8, "parent": 1, "type": "other", "rect": [1, 2] },
        ]})
    }

    #[test]
    fn the_runners_tree_becomes_elements() {
        let els = elements_of(&tree(), SCREEN);
        assert_eq!(els.len(), 7, "one with no rectangle is left out");
        assert_eq!(els[0].parent, None);
        assert!(els[1..].iter().all(|e| e.parent == Some(NodeId(1))));
        let sign_in = &els[3];
        assert_eq!(sign_in.id.as_deref(), Some("signIn"));
        assert_eq!((sign_in.role.as_deref(), sign_in.label.as_deref()), (Some("button"), Some("Sign in")));
        assert_eq!(sign_in.states.enabled, Some(false));
        assert_eq!(sign_in.rect, Rect { x: 60.0, y: 700.0, width: 300.0, height: 132.0 });
        assert!(sign_in.actions.contains(&"tap".to_string()));
        assert_eq!(els[6].role.as_deref(), Some("text"));
        assert_eq!(els[6].label.as_deref(), Some("Welcome back"));
    }

    #[test]
    fn a_password_is_never_told_and_a_placeholder_is_no_value() {
        let els = elements_of(&tree(), SCREEN);
        let pin = &els[1];
        assert_eq!(pin.role.as_deref(), Some("textField"));
        assert_eq!(pin.label.as_deref(), Some("PIN"), "no label, so the placeholder");
        assert_eq!(pin.value, None);
        assert_eq!(pin.states.obscured, Some(true));
        assert_eq!(pin.states.focused, Some(true));
        assert!(pin.actions.contains(&"setText".to_string()));
        assert_eq!(els[2].value, None, "an empty field shows its placeholder as its value");
    }

    #[test]
    fn a_switch_is_checked_by_its_value_and_what_is_off_screen_is_hidden() {
        let els = elements_of(&tree(), SCREEN);
        assert_eq!(els[4].states.checked, Some(true));
        assert_eq!(els[4].value, None);
        assert!(els[5].hidden, "another page of the home screen");
        assert!(!els[4].hidden);
    }

    #[test]
    fn roles_from_xcuitests_kinds() {
        assert_eq!(role_of("searchField"), "textField");
        assert_eq!(role_of("toggle"), "switch");
        assert_eq!(role_of("scrollView"), "list");
        assert_eq!(role_of("webView"), "group");
        assert_eq!(role_of("link"), "link");
        assert_eq!(role_of("anything else"), "group");
    }

    #[test]
    fn keys_a_simulator_has() {
        assert_eq!(key_name("Home").unwrap(), "home");
        assert_eq!(key_name("enter").unwrap(), "enter");
        assert_eq!(key_name("volumeUp").unwrap_err().code, ErrorCode::Unsupported);
    }

    #[test]
    fn scrolling_down_moves_the_finger_up() {
        let r = Rect { x: 0.0, y: 0.0, width: 100.0, height: 1000.0 };
        let (from, to) = scroll_path(r, Direction::Down);
        assert!(from.y > to.y);
        let (from, to) = scroll_path(r, Direction::Right);
        assert!(from.x > to.x);
        assert_eq!(swipe_args(from, to, 400)["ms"], 400);
    }
}
