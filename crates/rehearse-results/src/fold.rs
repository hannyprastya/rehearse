use std::path::{Path, PathBuf};

use rehearse_ports::events::{ArtifactKind, Failure, FlowStatus, RESULTS_VERSION, StepPath, StepStatus};
use rehearse_ports::{Event, Sink};
use rehearse_protocol::LogLevel;
use serde::{Deserialize, Serialize};

/// A step, as `run.json` holds it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepDoc {
    pub step: StepPath,
    pub verb: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<StepStatus>,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsettled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screenshot: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<String>,
}

/// A flow, as `run.json` holds it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowDoc {
    pub index: usize,
    pub name: String,
    pub file: String,
    pub time: String,
    /// The flow's `properties:`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, String>,
    /// Its videos, when it was recorded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub videos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FlowStatus>,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// Apps that connected: name → driver, its version, platform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<serde_json::Value>,
    pub steps: Vec<StepDoc>,
    /// Lines the apps printed outside any step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<String>,
    /// The tries before this one, when it failed and was run again (`retries:`), the first first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tries: Vec<FlowTry>,
    /// It failed, then passed when run again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flaky: bool,
}

/// A try of a flow that was run again: how it went, and its steps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowTry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<FlowStatus>,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    pub steps: Vec<StepDoc>,
}

/// `run.json`: a run, versioned.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDoc {
    pub version: String,
    pub rehearse: String,
    pub run: String,
    pub time: String,
    pub platform: String,
    /// The seed of the run's random data: `rehearse test --seed` repeats it.
    #[serde(default)]
    pub seed: u64,
    /// The suite's name, from the workspace's `name:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suite: Option<String>,
    /// The environment it ran in, when the workspace has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// The workspace's plan it ran, when one was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub flows: Vec<FlowDoc>,
    pub passed: usize,
    pub failed: usize,
    /// Of those passed, how many failed first and passed when run again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub flaky: usize,
    pub duration_ms: u64,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Events folded into a [`RunDoc`].
#[derive(Debug, Default)]
pub struct Report {
    pub doc: RunDoc,
}

fn level(l: LogLevel) -> &'static str {
    match l {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warning => "warning",
        LogLevel::Error => "error",
    }
}

impl Report {
    fn flow(&mut self, index: usize) -> Option<&mut FlowDoc> {
        self.doc.flows.iter_mut().rev().find(|f| f.index == index)
    }

    fn step(&mut self, index: usize, step: &StepPath) -> Option<&mut StepDoc> {
        self.flow(index)?.steps.iter_mut().rev().find(|s| &s.step == step)
    }

    pub fn add(&mut self, e: &Event) {
        match e {
            Event::RunStarted { version, rehearse, run, time, platform, seed, suite, environment, plan } => {
                self.doc = RunDoc {
                    version: version.clone(),
                    rehearse: rehearse.clone(),
                    run: run.clone(),
                    time: time.clone(),
                    platform: platform.clone(),
                    seed: *seed,
                    suite: suite.clone(),
                    environment: environment.clone(),
                    plan: plan.clone(),
                    ..RunDoc::default()
                };
            }
            Event::FlowStarted { flow, name, file, time, properties, attempt } => {
                // Another try: the last one kept beside it, as it went.
                let mut tries = Vec::new();
                if *attempt > 1 {
                    if let Some(at) = self.doc.flows.iter().rposition(|f| f.index == *flow) {
                        let last = self.doc.flows.remove(at);
                        tries = last.tries;
                        tries.push(FlowTry {
                            status: last.status,
                            duration_ms: last.duration_ms,
                            failure: last.failure,
                            steps: last.steps,
                        });
                    }
                }
                self.doc.flows.push(FlowDoc {
                    index: *flow,
                    name: name.clone(),
                    file: file.clone(),
                    time: time.clone(),
                    properties: properties.clone(),
                    tries,
                    ..FlowDoc::default()
                });
            }
            Event::AppConnected { flow, app, driver, driver_version, platform, locale } => {
                if let Some(f) = self.flow(*flow) {
                    f.apps.push(serde_json::json!({ "app": app, "driver": driver, "driverVersion": driver_version, "platform": platform, "locale": locale }));
                }
            }
            Event::SetupStarted { .. } => {}
            Event::SetupFinished { flow, failure: Some(fl), .. } => {
                if let Some(f) = self.flow(*flow) {
                    f.logs.push(format!("setup: {}", fl.message));
                }
            }
            Event::SetupFinished { .. } => {}
            Event::StepStarted { flow, step, verb, text, app } => {
                if let Some(f) = self.flow(*flow) {
                    f.steps.push(StepDoc {
                        step: step.clone(),
                        verb: verb.clone(),
                        text: text.clone(),
                        app: app.clone(),
                        ..StepDoc::default()
                    });
                }
            }
            Event::Log { flow, step, app, level: l, message } => {
                let line =
                    format!("{}[{}] {message}", app.as_ref().map(|a| format!("{a} ")).unwrap_or_default(), level(*l));
                match step {
                    Some(s) => {
                        if let Some(d) = self.step(*flow, s) {
                            d.logs.push(line);
                        }
                    }
                    None => {
                        if let Some(f) = self.flow(*flow) {
                            f.logs.push(line);
                        }
                    }
                }
            }
            Event::Artifact { flow, step: Some(s), artifact } => {
                if let Some(d) = self.step(*flow, s) {
                    if artifact.kind == ArtifactKind::Screenshot
                        && d.screenshot.is_none()
                        && !artifact.path.contains("/failures/")
                    {
                        d.screenshot = Some(artifact.path.clone());
                    } else {
                        d.files.push(artifact.path.clone());
                    }
                }
            }
            Event::Artifact { flow, step: None, artifact } if artifact.kind == ArtifactKind::Video => {
                if let Some(f) = self.flow(*flow) {
                    f.videos.push(artifact.path.clone());
                }
            }
            Event::Artifact { .. } => {}
            Event::StepFinished { flow, step, status, duration_ms, unsettled, element, failure, .. } => {
                if let Some(d) = self.step(*flow, step) {
                    d.status = Some(*status);
                    d.duration_ms = *duration_ms;
                    d.unsettled = *unsettled;
                    d.element = element.clone();
                    d.failure = failure.clone();
                }
            }
            Event::FlowFinished { flow, status, duration_ms, failure } => {
                if let Some(f) = self.flow(*flow) {
                    f.status = Some(*status);
                    f.duration_ms = *duration_ms;
                    f.failure = failure.clone();
                    f.flaky = *status == FlowStatus::Passed && !f.tries.is_empty();
                }
            }
            // The guide writer reads these; run.json holds the run.
            Event::GuideStarted { .. } | Event::GuideStep { .. } | Event::GuideAfter { .. } => {}
            Event::RunFinished { passed, failed, duration_ms, flaky } => {
                self.doc.passed = *passed;
                self.doc.failed = *failed;
                self.doc.flaky = *flaky;
                self.doc.duration_ms = *duration_ms;
            }
        }
    }
}

/// Folds events, and at the end writes `run.json`, `junit.xml` and `report.html`.
#[derive(Debug)]
pub struct ReportSink {
    dir: PathBuf,
    report: Report,
}

impl ReportSink {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf(), report: Report::default() }
    }
}

impl Sink for ReportSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        self.report.add(e);
        Ok(())
    }

    fn finish(&mut self) -> std::io::Result<()> {
        let doc = &mut self.report.doc;
        if doc.version.is_empty() {
            doc.version = RESULTS_VERSION.into();
        }
        std::fs::write(self.dir.join("run.json"), serde_json::to_vec_pretty(doc)?)?;
        std::fs::write(self.dir.join("junit.xml"), crate::junit::render(doc))?;
        std::fs::write(self.dir.join("report.html"), crate::html::render(doc))
    }
}
