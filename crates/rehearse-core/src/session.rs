//! A session: a flow's apps and setup kept running, taking one step at a
//! time from a client (`rehearse do`, MCP). It is the same run `rehearse
//! test` makes, stopped before its steps: the same pipeline, the same
//! results, the same end that puts everything back.
//!
//! The run lives in a task that owns it; the [`Session`] handle sends that
//! task commands. Dropping every handle ends the session as `stop` would.

use std::collections::BTreeMap;

use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use rehearse_flow::steps::System;
use rehearse_flow::{Flow, SYSTEM, Screenshots, Step, StepKind, Text};
use rehearse_ports::Event;
use rehearse_ports::events::{Failure, FlowStatus, RESULTS_VERSION, StepStatus};
use rehearse_protocol::{Ability, ErrorCode};

use crate::api::{Engine, FlowSource, RunOptions, now};
use crate::pipeline::CALL_LIMIT;
use crate::run::{FlowRun, fail};
use crate::select::MatchCx;
use crate::{Bus, view};

/// What a session is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionInfo {
    /// The apps, by the names steps give in `on:`.
    pub apps: Vec<String>,
    pub platform: String,
}

/// How a step taken in a session went.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepReport {
    /// Its number in the session, from 1.
    pub step: usize,
    pub status: StepStatus,
    /// The app it was taken on, if it touched one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The element it acted on, described.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// What changed in the app's tree: `- line` gone, `+ line` new.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

type Reply<T> = oneshot::Sender<Result<T, Failure>>;

enum Command {
    Step(Box<Step>, Reply<StepReport>),
    Tree(Option<String>, Reply<Vec<String>>),
    Screenshot(Option<String>, bool, Reply<Vec<u8>>),
    Steps(Reply<String>),
    Stop(oneshot::Sender<()>),
}

/// A running session. Cheap to share: every call goes to the task that owns the run.
#[derive(Debug, Clone)]
pub struct Session {
    tx: mpsc::Sender<Command>,
    info: SessionInfo,
}

fn ended() -> Failure {
    fail(ErrorCode::NotConnected, "the session has ended")
}

impl Session {
    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Whether the session is still running.
    pub fn is_alive(&self) -> bool {
        !self.tx.is_closed()
    }

    async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Result<T, Failure> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(make(tx)).await.map_err(|_| ended())?;
        rx.await.map_err(|_| ended())?
    }

    /// Takes any flow step. A step that fails does not end the session.
    pub async fn step(&self, step: Step) -> Result<StepReport, Failure> {
        self.ask(|r| Command::Step(Box::new(step), r)).await
    }

    /// The app's tree as lines, each element with its ref. With no app named,
    /// the only app; `system` for the device's own screens.
    pub async fn tree(&self, app: Option<String>) -> Result<Vec<String>, Failure> {
        self.ask(|r| Command::Tree(app, r)).await
    }

    /// A PNG: what the app drew, or with `device` the device's whole screen.
    pub async fn screenshot(&self, app: Option<String>, device: bool) -> Result<Vec<u8>, Failure> {
        self.ask(|r| Command::Screenshot(app, device, r)).await
    }

    /// The steps that passed so far, as a flow, with refs written as selectors.
    pub async fn steps(&self) -> Result<String, Failure> {
        self.ask(Command::Steps).await
    }

    /// Ends the session: the apps stop, what setup started stops, the device
    /// is put back, and the results are written. Returns once all of that is done.
    pub async fn stop(&self) {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Command::Stop(tx)).await.is_ok() {
            let _ = rx.await;
        }
    }
}

impl Engine {
    /// Starts a session from a flow: its apps, devices, setup and variables,
    /// not its steps. Returns once the apps have dialled in, or why they didn't.
    pub async fn start_session(
        &self,
        source: FlowSource,
        mut options: RunOptions,
        bus: Bus,
    ) -> Result<Session, Failure> {
        // In a session, pictures come when asked for, and with a failure.
        if options.workspace.screenshots == Screenshots::All {
            options.workspace.screenshots = Screenshots::Failures;
        }
        let (tx, rx) = mpsc::channel(8);
        let (ready_tx, ready_rx) = oneshot::channel();
        let engine = self.clone();
        tokio::spawn(run_session(engine, source, options, bus, rx, ready_tx));
        match ready_rx.await {
            Ok(Ok(info)) => Ok(Session { tx, info }),
            Ok(Err(f)) => Err(f),
            Err(_) => Err(fail(ErrorCode::Internal, "the session ended as it started")),
        }
    }
}

/// What the task remembers between commands.
#[derive(Default)]
struct State {
    /// Steps taken so far.
    taken: usize,
    /// The last rendering of each app's tree, for `changes`.
    views: BTreeMap<String, Vec<String>>,
    /// Steps that passed, as a flow should write them.
    recorded: Vec<Step>,
    failed: bool,
}

async fn run_session(
    engine: Engine,
    source: FlowSource,
    options: RunOptions,
    mut bus: Bus,
    mut rx: mpsc::Receiver<Command>,
    ready: oneshot::Sender<Result<SessionInfo, Failure>>,
) {
    let started = Instant::now();
    let flow = &source.flow;
    bus.emit(Event::RunStarted {
        version: RESULTS_VERSION.into(),
        rehearse: env!("CARGO_PKG_VERSION").into(),
        run: options.run_id.clone(),
        time: now(),
        platform: options.platform.clone().unwrap_or_else(|| std::env::consts::OS.into()),
        seed: options.seed,
        suite: options.workspace.name.clone(),
    });
    bus.emit(Event::FlowStarted {
        flow: 1,
        name: flow.name.clone(),
        file: source.file.clone(),
        time: now(),
        properties: flow.properties.clone(),
    });
    let mut stopped: Option<oneshot::Sender<()>> = None;
    let (status, failure) = {
        let mut run = FlowRun::new(&engine, &options, &mut bus, 1, flow);
        match run.prepare(&source.file).await {
            Err(f) => {
                run.finish().await;
                let _ = ready.send(Err(f.clone()));
                (FlowStatus::Error, Some(f))
            }
            Ok(()) => {
                let info = SessionInfo { apps: run.apps.keys().cloned().collect(), platform: run.platform.clone() };
                let _ = ready.send(Ok(info));
                let mut state = State::default();
                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        Command::Stop(reply) => {
                            stopped = Some(reply);
                            break;
                        }
                        Command::Step(step, reply) => {
                            let _ = reply.send(Ok(take(&mut run, &mut state, *step).await));
                        }
                        Command::Tree(app, reply) => {
                            let _ = reply.send(tree(&mut run, &mut state, app).await);
                        }
                        Command::Screenshot(app, device, reply) => {
                            let _ = reply.send(screenshot(&mut run, app, device).await);
                        }
                        Command::Steps(reply) => {
                            let _ = reply.send(recorded_flow(flow, &state.recorded));
                        }
                    }
                }
                run.finish().await;
                (if state.failed { FlowStatus::Failed } else { FlowStatus::Passed }, None)
            }
        }
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    bus.emit(Event::FlowFinished { flow: 1, status, duration_ms, failure });
    let passed = usize::from(status == FlowStatus::Passed);
    bus.emit(Event::RunFinished { passed, failed: 1 - passed, duration_ms });
    bus.finish();
    if let Some(s) = stopped {
        let _ = s.send(());
    }
}

/// The app a tree or picture is asked of: the one named, else the only one.
fn which_app(run: &FlowRun<'_>, app: Option<String>) -> Result<String, Failure> {
    if let Some(a) = app {
        return Ok(a);
    }
    let names: Vec<&String> = run.apps.keys().filter(|k| *k != SYSTEM).collect();
    match names.as_slice() {
        [one] => Ok((*one).clone()),
        _ => Err(fail(
            ErrorCode::BadFlow,
            format!(
                "this session has several apps: name one ({})",
                names.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ),
        )),
    }
}

async fn take(run: &mut FlowRun<'_>, state: &mut State, step: Step) -> StepReport {
    state.taken += 1;
    let n = state.taken;
    let app = run.app_name(&step).ok().filter(|_| touches_app(&step.kind));
    // How the step will be written in a flow: refs become selectors now,
    // while their elements are on screen (a tap may take them away).
    let mut written = step.clone();
    if let Some(a) = &app {
        name_refs(run, a, &mut written).await;
    }
    let outcome = run.take_step(&step, vec![n]).await;
    let mut changes = Vec::new();
    if let Some(a) = &app {
        if run.driver(a).is_ok_and(|d| d.is_connected() && d.can(Ability::Tree)) {
            let before = state.views.get(a).cloned().unwrap_or_default();
            if let Ok(lines) = tree(run, state, Some(a.clone())).await {
                changes = view::changes(&before, &lines);
            }
        }
    }
    match outcome.status {
        StepStatus::Passed | StepStatus::Warned => {
            write_captured(run, &mut written);
            state.recorded.push(written);
        }
        StepStatus::Failed => state.failed = true,
        StepStatus::Skipped => {}
    }
    StepReport { step: n, status: outcome.status, app, element: outcome.element, failure: outcome.failure, changes }
}

fn touches_app(kind: &StepKind) -> bool {
    !matches!(
        kind,
        StepKind::Wait(_)
            | StepKind::Run(_)
            | StepKind::Repeat(_)
            | StepKind::Retry(_)
            | StepKind::FlowStep(_)
            | StepKind::Http(_)
            | StepKind::Script(_)
            | StepKind::Eval(_)
            | StepKind::Check(_)
    )
}

/// Replaces each ref in a step with the selector a flow should use.
async fn name_refs(run: &mut FlowRun<'_>, app: &str, step: &mut Step) {
    if !step.kind.selectors_mut().iter().any(|s| s.reference.is_some()) {
        return;
    }
    let Ok(tree) = run.tree(app).await else { return };
    let (texts, locale) = run.match_cx(app);
    let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
    for sel in step.kind.selectors_mut() {
        let Some(r) = sel.reference.clone() else { continue };
        if let Ok(Some(e)) = run.refs.find(app, &r, &tree) {
            *sel = view::selector_for(e, &tree, cx);
        }
    }
}

/// Text typed that is what an earlier step captured is written as that variable.
fn write_captured(run: &FlowRun<'_>, step: &mut Step) {
    let as_var = |t: &mut Text| {
        for name in &run.captured {
            if let Some(v) = run.vars.get(name) {
                if crate::vars::to_text(v) == t.0 && !t.0.is_empty() {
                    t.0 = format!("${{{name}}}");
                    return;
                }
            }
        }
    };
    match &mut step.kind {
        StepKind::SetText(a) => as_var(&mut a.to),
        StepKind::Type(a) => as_var(&mut a.text),
        StepKind::System(System::Step(inner)) => write_captured(run, inner),
        _ => {}
    }
}

async fn tree(run: &mut FlowRun<'_>, state: &mut State, app: Option<String>) -> Result<Vec<String>, Failure> {
    let app = which_app(run, app)?;
    if crate::run::is_system(&app) {
        run.ensure_system(&app).await?;
    }
    let t = run.tree(&app).await?;
    let (texts, locale) = run.match_cx(&app);
    let lines = view::render(&app, &t, &mut run.refs, texts.as_ref(), locale.as_deref());
    // The rendering the next step's changes are counted from.
    state.views.insert(app, lines.clone());
    Ok(lines)
}

async fn screenshot(run: &mut FlowRun<'_>, app: Option<String>, device: bool) -> Result<Vec<u8>, Failure> {
    let app = if device {
        run.ensure_system(SYSTEM).await?;
        SYSTEM.to_string()
    } else {
        which_app(run, app)?
    };
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT * 2, d.screenshot()).await
}

/// The session's passed steps as a flow, with what it was started from.
fn recorded_flow(started_from: &Flow, steps: &[Step]) -> Result<String, Failure> {
    let flow = Flow {
        name: format!("{} (recorded)", started_from.name),
        tags: Vec::new(),
        steps: steps.to_vec(),
        teardown: Vec::new(),
        ..started_from.clone()
    };
    flow.to_yaml().map_err(|e| fail(ErrorCode::Internal, e.to_string()))
}
