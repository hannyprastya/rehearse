//! The core's events: the only thing it outputs. Every result file, the
//! console and `--json` are made from these, in the order they happen.

use std::sync::Arc;

pub use rehearse_flow::GuideLook;
use rehearse_protocol::{ErrorCode, LogLevel};
use serde::{Deserialize, Serialize};

/// The version of the results' format.
pub const RESULTS_VERSION: &str = "rehearse-results/1";

/// Where a step sits: `[3]` is the third step; `[3, 2]` the second step
/// inside it (in a `repeat` or `retry`). Counted from 1.
pub type StepPath = Vec<usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Passed,
    Failed,
    /// It failed and was `optional`.
    Warned,
    /// Its `when:` did not hold.
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowStatus {
    Passed,
    Failed,
    /// An app's process ended.
    Crashed,
    /// An app stopped answering.
    Hung,
    /// It never got to its first step.
    Error,
}

/// What went wrong, as the results carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
    /// For `no_match` and `several_match`: the elements it might have meant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nearest: Vec<String>,
    /// For an app that never connected: the last lines it said. They are the app's words, not
    /// Rehearse's, so whoever hands a failure to a model marks them as such.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
}

impl Failure {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Failure { code, message: message.into(), nearest: Vec::new(), said: Vec::new() }
    }

    /// What goes under its message, a line each.
    pub fn notes(&self) -> Vec<String> {
        let nearest = self.nearest.iter().map(|n| format!("nearest: {n}"));
        nearest.chain(self.said.iter().map(|l| format!("it said: {l}"))).collect()
    }
}

/// A file a step made: a screenshot, a tree. The bytes go to the results
/// folder; the event's JSON carries only the path.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// Relative to the run's folder, with `/` between parts.
    pub path: String,
    pub kind: ArtifactKind,
    #[serde(skip)]
    pub bytes: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Artifact {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Artifact")
            .field("path", &self.path)
            .field("kind", &self.kind)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArtifactKind {
    Screenshot,
    /// A recording of the screen, for a whole flow.
    Video,
    /// A picture for a guide (`rehearse guide`), its element ringed.
    Guide,
    Tree,
    Step,
    Log,
}

fn first() -> u32 {
    1
}

fn is_first(n: &u32) -> bool {
    *n == 1
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// How a video shows a guide's step: its `show:`, words made and times in seconds.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GuideShow {
    /// How close, 1 (the whole screen) to 3; as the style does by itself when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
    /// How long the screen after it stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    /// Markdown, beside the element.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callout: Option<String>,
    /// All but the element darkened.
    pub dim: bool,
    /// What is heard instead of the step's words; nothing, when empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speak: Option<String>,
    /// A sound file of the workspace's, played for the step: it says `speak`, else the step's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    RunStarted {
        version: String,
        rehearse: String,
        run: String,
        time: String,
        platform: String,
        /// The seed of the run's random data: `--seed` repeats it.
        #[serde(default)]
        seed: u64,
        /// The suite's name, from the workspace's `name:`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suite: Option<String>,
        /// The environment it ran in, when the workspace has any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        environment: Option<String>,
        /// The workspace's plan it ran, when one was asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
    },
    FlowStarted {
        flow: usize,
        name: String,
        file: String,
        time: String,
        /// The flow's `properties:`.
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        properties: std::collections::BTreeMap<String, String>,
        /// Which try this is, from 1: a flow that failed is run again from a fresh start, as
        /// `retries:` allows. Its events until `flowFinished` are this try's.
        #[serde(default = "first", skip_serializing_if = "is_first")]
        attempt: u32,
    },
    /// In a guide run (`rehearse guide`), once the apps are up: the guide's heading.
    GuideStarted {
        flow: usize,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        intro: Option<String>,
        /// The language it is written in: the run's `--locale`, else the app's.
        locale: String,
        /// How its video looks: the flow's `guide:`, over the workspace's. For the guide's writer
        /// alone, as it names files of this machine by their whole paths.
        #[serde(skip)]
        look: Box<GuideLook>,
    },
    /// A step of the guide: its words, and its picture (an artifact of kind
    /// `guide`), taken before the step acted, its element ringed.
    GuideStep {
        flow: usize,
        step: StepPath,
        /// The app it was on, when the flow has several (`On the manager's phone:`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        words: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        picture: Option<String>,
        /// Said under the picture: why it is blank, when it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// The element the step touches, in the picture's pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<rehearse_protocol::Rect>,
        /// The step's verb (`tap`, `setText`): how a video shows it.
        #[serde(default)]
        verb: String,
        /// What the step types, for a video to type it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        typed: Option<String>,
        /// How a video shows it, as its `show:` says.
        #[serde(default)]
        show: GuideShow,
    },
    /// For a video guide: the screen once a guide's step has acted.
    GuideAfter {
        flow: usize,
        step: StepPath,
        picture: String,
        /// The step led to another screen, and didn't change a part of the one it was on.
        #[serde(default)]
        new_screen: bool,
        /// The part of the picture that changed, in its pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<rehearse_protocol::Rect>,
    },
    SetupStarted {
        flow: usize,
        entry: usize,
        command: Vec<String>,
    },
    SetupFinished {
        flow: usize,
        entry: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<Failure>,
    },
    AppConnected {
        flow: usize,
        app: String,
        driver: String,
        driver_version: String,
        platform: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locale: Option<String>,
    },
    StepStarted {
        flow: usize,
        step: StepPath,
        verb: String,
        /// The step as the flow wrote it, or its `label`.
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
    Log {
        flow: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepPath>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
        level: LogLevel,
        message: String,
    },
    Artifact {
        flow: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepPath>,
        artifact: Artifact,
    },
    StepFinished {
        flow: usize,
        step: StepPath,
        verb: String,
        status: StepStatus,
        duration_ms: u64,
        /// The screen was still moving when the step went on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unsettled: bool,
        /// The element the step acted on, described.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        element: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<Failure>,
    },
    FlowFinished {
        flow: usize,
        status: FlowStatus,
        duration_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<Failure>,
    },
    RunFinished {
        passed: usize,
        failed: usize,
        duration_ms: u64,
        /// Of those passed, how many failed first and passed when run again.
        #[serde(default, skip_serializing_if = "is_zero")]
        flaky: usize,
    },
}
