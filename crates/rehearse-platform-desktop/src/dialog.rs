//! A dialog the page opens itself: `alert`, `confirm`, `prompt`, or the
//! browser's "leave this page?". The browser draws it over the page, and
//! while it is open the page runs nothing, the driver's scripts included. So
//! the dialog stands in for the page's elements in the tree until it is
//! answered: its message, a prompt's field, and its OK and Cancel, each with
//! an id that is the same in every language.

use rehearse_protocol::{Element, NodeId, Rect, States};
use serde_json::Value;

/// The dialog's nodes: far above the page's and its frames'.
const BASE: u64 = 1 << 62;
const GROUP: NodeId = NodeId(BASE);
const MESSAGE: NodeId = NodeId(BASE + 1);
pub(crate) const FIELD: NodeId = NodeId(BASE + 2);
pub(crate) const OK: NodeId = NodeId(BASE + 3);
pub(crate) const CANCEL: NodeId = NodeId(BASE + 4);

/// An open dialog, and what a flow has typed into a prompt's field.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Dialog {
    /// `alert`, `confirm`, `prompt` or `beforeunload`.
    pub kind: String,
    pub message: String,
    /// What a prompt's field holds: its default until something is typed.
    pub text: String,
}

impl Dialog {
    /// The dialog a `Page.javascriptDialogOpening` event announces.
    pub fn opening(p: &Value) -> Dialog {
        let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        Dialog { kind: s("type"), message: s("message"), text: s("defaultPrompt") }
    }

    fn has_field(&self) -> bool {
        self.kind == "prompt"
    }

    /// Whether it can be refused: all but an alert, which only has OK.
    fn has_cancel(&self) -> bool {
        self.kind != "alert"
    }

    /// For messages: `the page's confirm "Close December?"`.
    pub fn describe(&self) -> String {
        let kind = if self.kind == "beforeunload" { "leave-this-page dialog" } else { self.kind.as_str() };
        format!("the page's {kind} \"{}\"", self.message.trim())
    }

    /// Its elements, laid out as a box in the upper middle of a screen this size,
    /// in the units the driver reports (`scale` screen pixels to a page pixel).
    pub fn elements(&self, width: f64, height: f64, scale: f64) -> Vec<Element> {
        let (x, y) = ((width / 2.0 - 210.0).max(0.0), height * 0.2);
        let rect = |dx: f64, dy: f64, w: f64, h: f64| Rect {
            x: (x + dx) * scale,
            y: (y + dy) * scale,
            width: w * scale,
            height: h * scale,
        };
        let element = |node: NodeId, id: &str, role: &str, r: Rect| Element {
            node,
            parent: (node != GROUP).then_some(GROUP),
            id: Some(id.into()),
            role: Some(role.into()),
            label: None,
            value: None,
            hint: None,
            states: States::default(),
            rect: r,
            hidden: false,
            actions: Vec::new(),
        };
        let below = if self.has_field() { 112.0 } else { 72.0 };
        let mut out = vec![
            Element {
                label: Some(self.kind.clone()),
                ..element(GROUP, "dialog", "group", rect(0.0, 0.0, 420.0, below + 52.0))
            },
            Element {
                label: Some(self.message.clone()),
                ..element(MESSAGE, "dialog.message", "text", rect(20.0, 16.0, 380.0, 40.0))
            },
        ];
        if self.has_field() {
            out.push(Element {
                value: Some(self.text.clone()),
                states: States { focused: Some(true), ..States::default() },
                actions: vec!["setText".into()],
                ..element(FIELD, "dialog.text", "textField", rect(20.0, 64.0, 380.0, 32.0))
            });
        }
        let button = |node, id: &str, label: &str, dx| Element {
            label: Some(label.into()),
            states: States { enabled: Some(true), ..States::default() },
            actions: vec!["tap".into()],
            ..element(node, id, "button", rect(dx, below, 90.0, 32.0))
        };
        if self.has_cancel() {
            out.push(button(CANCEL, "dialog.cancel", "Cancel", 210.0));
        }
        out.push(button(OK, "dialog.ok", "OK", 310.0));
        out
    }
}

/// Whether a node is one of a dialog's.
pub(crate) fn is_dialog_node(node: NodeId) -> bool {
    node.0 >= BASE
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_confirm_shows_its_words_and_both_answers() {
        let d = Dialog::opening(&json!({ "type": "confirm", "message": "Close December?", "defaultPrompt": "" }));
        let els = d.elements(1280.0, 900.0, 1.0);
        let ids: Vec<_> = els.iter().map(|e| e.id.as_deref().unwrap()).collect();
        assert_eq!(ids, ["dialog", "dialog.message", "dialog.cancel", "dialog.ok"]);
        assert_eq!(els[1].label.as_deref(), Some("Close December?"));
        assert_eq!(els[3].label.as_deref(), Some("OK"));
        assert!(els.iter().all(|e| is_dialog_node(e.node) && !e.hidden));
        assert_eq!(d.describe(), "the page's confirm \"Close December?\"");
    }

    #[test]
    fn an_alert_has_only_ok_and_a_prompt_its_field() {
        let alert = Dialog::opening(&json!({ "type": "alert", "message": "Saved" }));
        assert!(alert.elements(800.0, 600.0, 1.0).iter().all(|e| e.id.as_deref() != Some("dialog.cancel")));
        let prompt = Dialog::opening(&json!({ "type": "prompt", "message": "A note?", "defaultPrompt": "none" }));
        let els = prompt.elements(800.0, 600.0, 2.0);
        let field = els.iter().find(|e| e.node == FIELD).unwrap();
        assert_eq!(field.value.as_deref(), Some("none"));
        assert_eq!(field.rect.width, 760.0, "in the screen's pixels");
    }
}
