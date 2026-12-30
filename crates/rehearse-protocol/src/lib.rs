//! The protocol between Rehearse's runner and a driver inside an app.
//!
//! JSON-RPC 2.0 over a WebSocket, one connection per app. The app opens the
//! socket, giving the run's token and its own name in the request's query
//! (`?token=…&name=…`). The runner then makes the calls; the driver answers
//! them and sends notifications. What a call causes (a log line, a changed
//! tree) is notified before the call's answer, so it is counted in that call's step.
//!
//! This crate is data only: no I/O. Every message here has an example in
//! `vectors/`, which the Rust crates and the Dart driver both test against.

mod element;
mod message;

pub use element::{Element, NodeId, Point, Rect, Size, States, Tree};
pub use message::{
    Ability, Action, Direction, DriverEvent, ErrorCode, Hello, Lifecycle, LogLevel, RpcError, RpcMessage, Settled,
};

/// The protocol version this crate speaks.
pub const PROTOCOL: &str = "rehearse/1";

/// The query parameter that carries the run's token when a driver connects.
pub const QUERY_TOKEN: &str = "token";
/// The query parameter that carries the app's name when a driver connects.
pub const QUERY_NAME: &str = "name";

/// The environment variables (or, on Android, entry-point arguments) through
/// which the runner tells an app where to dial, at launch time.
pub mod launch {
    /// The runner's WebSocket address, on this machine.
    pub const URL: &str = "REHEARSE_URL";
    /// The run's token.
    pub const TOKEN: &str = "REHEARSE_TOKEN";
    /// The app's name in the flow.
    pub const NAME: &str = "REHEARSE_NAME";
}

/// Method names, as they appear in JSON-RPC requests.
pub mod method {
    pub const HELLO: &str = "hello";
    pub const PING: &str = "ping";
    pub const TREE: &str = "tree";
    pub const ACT: &str = "act";
    pub const SETTLE: &str = "settle";
    pub const SCREENSHOT: &str = "screenshot";
    pub const NETWORK: &str = "network";
    pub const TEXTS: &str = "texts";
    pub const CLIPBOARD: &str = "clipboard";
}

/// Notification names, sent by the driver.
pub mod notification {
    pub const LOG: &str = "log";
    pub const ERROR: &str = "error";
    pub const CHANGED: &str = "changed";
    pub const LIFECYCLE: &str = "lifecycle";
}

/// A screenshot travels as a binary WebSocket frame: the request's id as an
/// 8-byte big-endian unsigned integer, then the PNG. The JSON-RPC response to
/// `screenshot` follows it, with `{"bytes": <length of the PNG>}`. A request may ask `{"scale": 2}`,
/// a picture drawn twice as fine as the screen; a driver that does says so in its answer's `scale`,
/// and with none there the picture is in the screen's own pixels.
pub const SCREENSHOT_ID_BYTES: usize = 8;

/// The largest message either end accepts, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
