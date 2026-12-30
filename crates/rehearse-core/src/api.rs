use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rehearse_flow::{Flow, Workspace};
use rehearse_ports::events::{FlowStatus, RESULTS_VERSION};
use rehearse_ports::{Device, Event, Hub};
use tokio::sync::watch;

use crate::Bus;

/// The engine: built once, with the adapters it may use.
#[derive(Debug, Clone)]
pub struct Engine {
    pub(crate) hub: Arc<dyn Hub>,
    pub(crate) devices: Vec<Arc<dyn Device>>,
}

/// How to run.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub workspace: Workspace,
    /// The folder paths are relative to: the workspace file's, or where Rehearse was run.
    pub base: PathBuf,
    /// `--platform`, if given.
    pub platform: Option<String>,
    /// `--device name=serial`: which attached device each of `devices:` names is.
    pub devices: BTreeMap<String, String>,
    /// `--var name=value`.
    pub vars: BTreeMap<String, String>,
    /// The environment variables the workspace allows, with their values.
    pub env: BTreeMap<String, Option<String>>,
    /// The run's name, for its folder.
    pub run_id: String,
    /// Becomes true to stop the run (Ctrl-C). What has started is still put back.
    pub cancel: Option<watch::Receiver<bool>>,
    /// A guide run (`rehearse guide`): which steps go in, and how they are pictured.
    pub guide: Option<GuideOptions>,
    /// The apps' language for this run (`--locale de`): set on Android and iOS, `${rehearse.locale}` for a desktop app's `args:`.
    pub locale: Option<String>,
    /// Which shard this run is, from 1, when `--shards` split a suite: `${rehearse.shard}`.
    pub shard: Option<usize>,
    /// A video of every flow (`--video`), as a flow's `video: true` asks for one.
    pub video: bool,
    /// The seed of the run's random data (`random.*` in scripts): a fresh one
    /// each run unless `--seed` repeats one, and in the results either way.
    pub seed: u64,
    /// Whether `run` steps may start programs. Off in a session an agent opened
    /// over MCP, where what the app shows could ask for one.
    pub allow_commands: bool,
    /// Whether the flow is a file, which a person can see. Off for one an agent wrote in a call, and
    /// then, where `allow_commands` is off too, it is held to what the workspace says: the hosts it names
    /// (`vars:`, `accounts:`) don't count among those a request may reach, and its `vars:` set nothing the
    /// workspace's own text uses, since that is what its apps' builds, their arguments and its setup are made of.
    pub flow_is_a_file: bool,
    /// `--no-ai`: `ai:` steps are skipped, so a run sends nothing to a model.
    pub no_ai: bool,
}

impl RunOptions {
    pub fn new(workspace: Workspace, base: PathBuf) -> Self {
        Self {
            workspace,
            base,
            platform: None,
            devices: BTreeMap::new(),
            vars: BTreeMap::new(),
            env: BTreeMap::new(),
            run_id: "run".into(),
            cancel: None,
            allow_commands: true,
            flow_is_a_file: true,
            no_ai: false,
            seed: fresh_seed(),
            video: false,
            shard: None,
            guide: None,
            locale: None,
        }
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| *c.borrow())
    }
}

/// A flow to run, and the file it came from.
#[derive(Debug, Clone)]
pub struct FlowSource {
    /// For people: the path as given.
    pub file: String,
    pub flow: Flow,
}

/// How a run went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunSummary {
    pub flows: Vec<(String, FlowStatus)>,
    /// The flows that failed first and passed when run again: passed, and counted among `flows`.
    pub flaky: Vec<String>,
}

impl RunSummary {
    pub fn passed(&self) -> usize {
        self.flows.iter().filter(|(_, s)| *s == FlowStatus::Passed).count()
    }
    pub fn failed(&self) -> usize {
        self.flows.len() - self.passed()
    }
    /// 0 when every flow passed, 1 when one failed, 3 when the machine was at
    /// fault (a flow never got to its first step).
    pub fn exit_code(&self) -> i32 {
        if self.flows.iter().any(|(_, s)| *s == FlowStatus::Error) {
            3
        } else if self.failed() > 0 {
            1
        } else {
            0
        }
    }
}

pub(crate) fn now() -> String {
    time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

impl Engine {
    pub fn new(hub: Arc<dyn Hub>, devices: Vec<Arc<dyn Device>>) -> Self {
        Self { hub, devices }
    }

    /// Runs flows, one after another, each from a fresh start.
    pub async fn run_flows(&self, flows: &[FlowSource], options: &RunOptions, bus: &mut Bus) -> RunSummary {
        let started = tokio::time::Instant::now();
        bus.emit(Event::RunStarted {
            version: RESULTS_VERSION.into(),
            rehearse: env!("CARGO_PKG_VERSION").into(),
            run: options.run_id.clone(),
            time: now(),
            platform: options.platform.clone().unwrap_or_else(|| std::env::consts::OS.into()),
            seed: options.seed,
            suite: options.workspace.name.clone(),
            environment: options.workspace.chosen.as_ref().map(|c| c.name.clone()),
            plan: options.workspace.plan.clone(),
        });
        let mut summary = RunSummary::default();
        // A guide is written once, from a flow's one run.
        let once = options.guide.is_some();
        let tries = if once { 1 } else { options.workspace.retries.saturating_add(1) };
        for (i, source) in flows.iter().enumerate() {
            if options.cancelled() {
                break;
            }
            // A flow that failed runs again from a fresh start, as `retries:` allows: one that
            // passes then is flaky, and a real fault fails every time.
            let mut attempt = 1;
            // One that lost its device's connection says nothing of the app: once, it runs again
            // whatever `retries:` allows, and takes none of its tries.
            let (mut tries, mut cut_off_before) = (tries, once);
            let status = loop {
                let ended = crate::run::run_flow(self, options, bus, i + 1, source, attempt).await;
                if ended.cut_off && !cut_off_before {
                    cut_off_before = true;
                    tries = tries.saturating_add(1);
                }
                let status = ended.status;
                if status == FlowStatus::Passed || attempt >= tries || options.cancelled() {
                    break status;
                }
                attempt += 1;
            };
            if status == FlowStatus::Passed && attempt > 1 {
                summary.flaky.push(source.flow.name.clone());
            }
            summary.flows.push((source.flow.name.clone(), status));
            if status != FlowStatus::Passed && !options.workspace.continue_on_failure {
                break;
            }
        }
        bus.emit(Event::RunFinished {
            passed: summary.passed(),
            failed: summary.failed(),
            duration_ms: started.elapsed().as_millis() as u64,
            flaky: summary.flaky.len(),
        });
        summary
    }
}

/// A seed no two runs are likely to share: the time, mixed.
pub fn fresh_seed() -> u64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    crate::vars::mix(nanos as u64, u64::from(std::process::id()))
}

/// How `rehearse guide` takes its steps and pictures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GuideOptions {
    /// Every step that touches an app, in words made from the step, not only those with `say:`.
    pub all_steps: bool,
    /// Each picture cut to the area around the element the step touches.
    pub crop: bool,
    /// For a video: pictures as they are (the animation marks the element), and one after each step.
    pub video: bool,
}
