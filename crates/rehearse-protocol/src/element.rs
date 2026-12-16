use serde::{Deserialize, Serialize};

/// A driver's handle for an element, good for as long as the element is on
/// screen. Acting on a node that has gone fails with `stale_ref`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u64);

/// A rectangle on screen, in the screen's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn center(&self) -> Point {
        Point { x: self.x + self.width / 2.0, y: self.y + self.height / 2.0 }
    }
    pub fn right(&self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
}

/// A point on screen, in the screen's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A screen's size, in pixels, and how many pixels make one logical pixel.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

/// An element's states. `None` means the element has no such state (a label
/// is neither checked nor unchecked).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct States {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    /// A field that hides what is typed into it, as for a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obscured: Option<bool>,
}

impl States {
    pub fn is_empty(&self) -> bool {
        *self == States::default()
    }
}

/// One element on screen, as every driver reports it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    /// The driver's handle for it.
    pub node: NodeId,
    /// The element it sits in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<NodeId>,
    /// The identifier the app gave it: the stable handle a flow should prefer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "States::is_empty")]
    pub states: States,
    pub rect: Rect,
    /// The tree marks it hidden, or nothing of it is inside the view.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The actions it accepts (`tap`, `setText`, `scroll`…).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
}

impl Element {
    /// What it shows: its value when it has one, else its label.
    pub fn shown(&self) -> Option<&str> {
        self.value.as_deref().filter(|v| !v.is_empty()).or(self.label.as_deref())
    }
}

/// What is on screen, in tree order (a parent before its children).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub elements: Vec<Element>,
    /// Whether the screen was settled when the tree was taken.
    #[serde(default)]
    pub settled: bool,
    /// Where the app's view starts on the screen, in the screen's pixels,
    /// when that isn't the screen's corner: an Android app in split screen or
    /// in a window of its own. The elements' rectangles are the view's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Point>,
}

impl Tree {
    pub fn get(&self, node: NodeId) -> Option<&Element> {
        self.elements.iter().find(|e| e.node == node)
    }

    /// Whether `inner` sits, at any depth, inside `outer`.
    pub fn is_inside(&self, inner: NodeId, outer: NodeId) -> bool {
        let mut at = self.get(inner).and_then(|e| e.parent);
        let mut steps = 0;
        while let Some(node) = at {
            if node == outer {
                return true;
            }
            steps += 1;
            if steps > self.elements.len() {
                return false; // a cycle: a driver's fault, not a reason to hang
            }
            at = self.get(node).and_then(|e| e.parent);
        }
        false
    }
}
