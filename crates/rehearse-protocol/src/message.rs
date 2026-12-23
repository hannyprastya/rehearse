use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{NodeId, Point, Size};

/// What a driver can do, told in `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ability {
    Tree,
    Act,
    Settle,
    Screenshot,
    Network,
    Logs,
    Texts,
    Lifecycle,
    /// Reads the clipboard (`clipboard`), and sets it (the `setClipboard` action).
    Clipboard,
}

/// The answer to `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    /// The driver's package, such as `rehearse_driver`.
    pub driver: String,
    /// The driver's own version.
    pub version: String,
    /// The protocol versions it speaks, such as `["rehearse/1"]`.
    pub protocols: Vec<String>,
    /// `windows`, `macos`, `linux`, `android`, `ios` or `web`.
    pub platform: String,
    /// The language the app is showing, such as `en` or `de-CH`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    pub screen: Size,
    pub abilities: Vec<Ability>,
    /// The actions `act` accepts.
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// What `act` does. Every action names its target: a node from the last tree,
/// or a point on screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    /// A tap at the centre of a node (scrolled into view first), or at a point.
    Tap {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<Point>,
    },
    DoubleTap {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<Point>,
    },
    #[serde(rename_all = "camelCase")]
    LongPress {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        point: Option<Point>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    /// Focuses a field, then replaces its text.
    SetText { node: NodeId, text: String },
    /// Types into the field that has the focus.
    Type { text: String },
    /// Removes characters before the cursor of the focused field.
    Erase { count: u32 },
    /// Scrolls the nearest scrollable at, or around, a node; or the screen.
    Scroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        direction: Direction,
    },
    /// A finger from one point to another. `node` is the element it starts on, when it starts on
    /// one: a driver that knows what covers the element starts where it can be touched, and goes as
    /// far.
    #[serde(rename_all = "camelCase")]
    Swipe {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        from: Point,
        to: Point,
        duration_ms: u64,
    },
    /// A key or a shortcut: `enter`, `tab`, `escape`, `ctrl+s`.
    Key { key: String },
    /// Puts the on-screen keyboard away, and the focus with it.
    HideKeyboard,
    /// Puts text on the clipboard, as a person copying it would.
    SetClipboard { text: String },
    /// Types what the clipboard holds into the field that has the focus, as a person pasting would.
    Paste,
}

impl Action {
    /// The action's name, as `act` and `hello` spell it.
    pub fn name(&self) -> &'static str {
        match self {
            Action::Tap { .. } => "tap",
            Action::DoubleTap { .. } => "doubleTap",
            Action::LongPress { .. } => "longPress",
            Action::SetText { .. } => "setText",
            Action::Type { .. } => "type",
            Action::Erase { .. } => "erase",
            Action::Scroll { .. } => "scroll",
            Action::Swipe { .. } => "swipe",
            Action::Key { .. } => "key",
            Action::HideKeyboard => "hideKeyboard",
            Action::SetClipboard { .. } => "setClipboard",
            Action::Paste => "paste",
        }
    }
}

/// The answer to `settle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    /// True when the screen settled; false when the budget ran out first.
    pub settled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lifecycle {
    Resumed,
    Inactive,
    Hidden,
    Paused,
    Detached,
}

/// What a driver tells the runner without being asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum DriverEvent {
    /// The tree changed: look again for a selector being waited on.
    Changed,
    /// A line the app printed.
    Log {
        level: LogLevel,
        message: String,
    },
    /// An uncaught error.
    Error {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stack: Option<String>,
    },
    Lifecycle {
        state: Lifecycle,
    },
}

/// Error codes. Every error a person can meet carries one; the results and
/// `--json` repeat it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NoMatch,
    SeveralMatch,
    StaleRef,
    Unsupported,
    CheckFailed,
    HttpFailed,
    ScriptError,
    AppCrashed,
    AppHung,
    NotConnected,
    SetupFailed,
    BadFlow,
    /// The app threw an uncaught error, and the workspace says that fails the step.
    AppError,
    /// A fault in a driver or the runner itself.
    Internal,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::NoMatch => "no_match",
            ErrorCode::SeveralMatch => "several_match",
            ErrorCode::StaleRef => "stale_ref",
            ErrorCode::Unsupported => "unsupported",
            ErrorCode::CheckFailed => "check_failed",
            ErrorCode::HttpFailed => "http_failed",
            ErrorCode::ScriptError => "script_error",
            ErrorCode::AppCrashed => "app_crashed",
            ErrorCode::AppHung => "app_hung",
            ErrorCode::NotConnected => "not_connected",
            ErrorCode::SetupFailed => "setup_failed",
            ErrorCode::BadFlow => "bad_flow",
            ErrorCode::AppError => "app_error",
            ErrorCode::Internal => "internal",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A JSON-RPC error object. `data.code` carries the [`ErrorCode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    /// JSON-RPC's own number: -32601 for an unknown method, -32602 for bad
    /// parameters, -32000 for everything Rehearse names in `data.code`.
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// The Rehearse error code in `data.code`, if there is one.
    pub fn rehearse_code(&self) -> Option<ErrorCode> {
        let code = self.data.as_ref()?.get("code")?.clone();
        serde_json::from_value(code).ok()
    }
}

/// Any JSON-RPC 2.0 message, as read off the socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcMessage {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcMessage {
    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: Some(id),
            method: Some(method.into()),
            params: Some(params),
            result: None,
            error: None,
        }
    }
    pub fn notification(method: &str, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id: None,
            method: Some(method.into()),
            params: Some(params),
            result: None,
            error: None,
        }
    }
    pub fn response(id: u64, result: Value) -> Self {
        Self { jsonrpc: "2.0".into(), id: Some(id), method: None, params: None, result: Some(result), error: None }
    }
    pub fn error(id: u64, error: RpcError) -> Self {
        Self { jsonrpc: "2.0".into(), id: Some(id), method: None, params: None, result: None, error: Some(error) }
    }
    pub fn is_request(&self) -> bool {
        self.id.is_some() && self.method.is_some()
    }
    pub fn is_notification(&self) -> bool {
        self.id.is_none() && self.method.is_some()
    }
    pub fn is_response(&self) -> bool {
        self.id.is_some() && self.method.is_none()
    }

    /// A notification as a [`DriverEvent`], if it is one this crate knows.
    pub fn as_event(&self) -> Option<DriverEvent> {
        let method = self.method.as_deref()?;
        let params = self.params.clone().unwrap_or(Value::Object(Default::default()));
        match method {
            crate::notification::CHANGED => Some(DriverEvent::Changed),
            crate::notification::LOG | crate::notification::ERROR | crate::notification::LIFECYCLE => {
                let mut tagged = params;
                if let Value::Object(map) = &mut tagged {
                    map.insert("event".into(), Value::String(method.into()));
                }
                serde_json::from_value(tagged).ok()
            }
            _ => None,
        }
    }
}
