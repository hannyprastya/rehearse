//! What crosses the host's socket: one request, one answer, each a line of JSON.

use rehearse_core::{SessionInfo, StepReport};
use rehearse_ports::events::Failure;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "camelCase")]
pub enum Request {
    Info,
    /// A flow step, as YAML or JSON; `app` sets its `on:`.
    Step {
        step: String,
        #[serde(default)]
        app: Option<String>,
    },
    Tree {
        #[serde(default)]
        app: Option<String>,
    },
    /// The host writes the PNG to `out`, a path on this machine.
    Screenshot {
        #[serde(default)]
        app: Option<String>,
        #[serde(default)]
        device: bool,
        out: String,
    },
    Steps,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "answer", content = "value", rename_all = "camelCase")]
pub enum Answer {
    Info(SessionInfo),
    Step(StepReport),
    Tree(Vec<String>),
    /// Where the picture was written.
    Saved(String),
    /// The recorded steps, as a flow.
    Flow(String),
    Stopped,
    Failed(Failure),
}

/// The answer as the client reads it: the same, with each value as JSON.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "answer", content = "value", rename_all = "camelCase")]
pub enum Reply {
    Info(serde_json::Value),
    Step(serde_json::Value),
    Tree(Vec<String>),
    Saved(String),
    Flow(String),
    Stopped,
    Failed(Failure),
}
