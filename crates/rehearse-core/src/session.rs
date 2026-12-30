//! A session: a flow's apps and setup kept running, taking one step at a
//! time from a client (`rehearse do`, MCP). It is the same run `rehearse
//! test` makes, stopped before its steps: the same pipeline, the same
//! results, the same end that puts everything back.
//!
//! The run lives in a task that owns it; the [`Session`] handle sends that
//! task commands. Dropping every handle ends the session as `stop` would.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Serialize;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use rehearse_flow::steps::System;
use rehearse_flow::{Flow, SYSTEM, Screenshots, Step, StepKind, Text};
use rehearse_ports::Event;
use rehearse_ports::events::{Failure, FlowStatus, RESULTS_VERSION, StepStatus};
use rehearse_protocol::{Ability, ErrorCode, Tree};
use serde_json::Value;

use crate::api::{Engine, FlowSource, RunOptions, now};
use crate::assist::ModelView;
use crate::pipeline::{CALL_LIMIT, Open};
use crate::run::{FlowRun, fail};
use crate::select::MatchCx;
use crate::view::{FittingStep, ScreenView};
use crate::{Bus, view};

/// What a session is running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionInfo {
    /// The apps, by the names steps give in `on:`.
    pub apps: Vec<String>,
    pub platform: String,
    /// The environment it runs in, when the workspace has any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Whether an agent may take steps (the environment's `agents:`): a client that can't
    /// tell an agent from a person asks [`Session::agents`] first.
    pub agents: bool,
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
    /// The step as a flow should hold it, once it passed: refs as selectors, what
    /// was read before as its variable. For a client that writes the flow as it
    /// goes; not in the answer's JSON, since `rehearse steps` gives them all.
    #[serde(skip)]
    pub written: Option<Box<Step>>,
    /// The tap opened a file chooser, which is held back: the step that gives it its files, to take next and
    /// have in the tap's place. Any other step closes the chooser, as Cancel does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instead: Option<Box<FittingStep>>,
}

/// What a client is told of a tap that opened a file chooser (`instead`), beside what came of the step. It
/// quotes nothing of the app's: the client knows how it named what it tapped.
pub const CHOOSER_WAITS: &str = "it opened a file chooser, which waits for its file: give it one with `chooseFile` as the next \
     step, naming what was tapped as this step did. The flow keeps that step in place of the tap. Any other step \
     closes the chooser, with no file";

type Reply<T> = oneshot::Sender<Result<T, Failure>>;

enum Command {
    Step(Box<Step>, Reply<StepReport>),
    /// A step a model chose by itself.
    ModelStep(Box<Step>, Reply<StepReport>),
    Tree(Option<String>, Reply<Vec<String>>),
    Screenshot(Option<String>, bool, Reply<Vec<u8>>),
    Steps(Reply<String>),
    Inspect(Option<String>, Option<String>, Reply<Option<ScreenView>>),
    Vars(Reply<BTreeMap<String, Value>>),
    ForModel(Option<String>, Vec<String>, Reply<ModelView>),
    Written(Box<Step>, Reply<Step>),
    Keep(String, String, Reply<()>),
    Stop(oneshot::Sender<()>),
}

/// A running session. Cheap to share: every call goes to the task that owns the run.
#[derive(Debug, Clone)]
pub struct Session {
    tx: mpsc::Sender<Command>,
    step_cancel: Arc<watch::Sender<bool>>,
    info: SessionInfo,
}

fn ended() -> Failure {
    fail(ErrorCode::NotConnected, "the session has ended")
}

impl Session {
    pub fn info(&self) -> &SessionInfo {
        &self.info
    }

    /// Refuses, in an environment where agents may not act, what could be an agent's step.
    pub fn agents(&self) -> Result<(), Failure> {
        if self.info.agents {
            return Ok(());
        }
        let on = self.info.environment.as_deref().unwrap_or("this environment");
        Err(fail(
            ErrorCode::Unsupported,
            format!(
                "{on} has `agents: false`, so only a person clicking in Studio takes steps there: you can still look"
            ),
        ))
    }

    /// Whether the session is still running.
    pub fn is_alive(&self) -> bool {
        !self.tx.is_closed()
    }

    /// Returns once the session has ended, whoever ended it.
    pub async fn ended(&self) {
        self.tx.closed().await;
    }

    async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> Command) -> Result<T, Failure> {
        let (tx, rx) = oneshot::channel();
        self.tx.send(make(tx)).await.map_err(|_| ended())?;
        rx.await.map_err(|_| ended())?
    }

    /// Cancels whichever step is currently running in this session, without ending the session.
    pub fn cancel_step(&self) {
        let _ = self.step_cancel.send(true);
    }

    /// Takes any flow step. A step that fails does not end the session.
    pub async fn step(&self, step: Step) -> Result<StepReport, Failure> {
        let _ = self.step_cancel.send(false);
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

    /// The app's screen as data, with its picture: both of the same moment, as
    /// no step is taken between. `None` when it is still as `known`, the
    /// [`seen`](ScreenView::seen) of an earlier look, says.
    pub async fn inspect(&self, app: Option<String>, known: Option<String>) -> Result<Option<ScreenView>, Failure> {
        self.ask(|r| Command::Inspect(app, known, r)).await
    }

    /// The variables and what they hold now, secrets masked.
    pub async fn vars(&self) -> Result<BTreeMap<String, Value>, Failure> {
        self.ask(Command::Vars).await
    }

    /// Sets a variable whose value is a secret: steps use it by name, and it is masked from now on.
    pub async fn keep(&self, name: String, value: String) -> Result<(), Failure> {
        self.ask(|r| Command::Keep(name, value, r)).await
    }

    /// The app's screen as a model may see it, and `texts` (the flow, what was
    /// said) masked as its words are.
    pub async fn for_model(&self, app: Option<String>, texts: Vec<String>) -> Result<ModelView, Failure> {
        self.ask(|r| Command::ForModel(app, texts, r)).await
    }

    /// A step as a flow should hold it, not taken: its refs as selectors.
    pub async fn written(&self, step: Step) -> Result<Step, Failure> {
        self.ask(|r| Command::Written(Box::new(step), r)).await
    }

    /// Takes a step a model chose by itself: only those [`allowed`](crate::assist::allowed),
    /// and a `read` only into a variable of its own.
    pub async fn step_for_model(&self, step: Step) -> Result<StepReport, Failure> {
        self.agents()?;
        let _ = self.step_cancel.send(false);
        self.ask(|r| Command::ModelStep(Box::new(step), r)).await
    }

    /// Ends the session: the apps stop, what setup started stops, the device
    /// is put back, and the results are written. Returns once all of that is done.
    pub async fn stop(&self) {
        self.cancel_step();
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
        let (step_cancel, step_cancel_rx) = watch::channel(false);
        if options.cancel.is_none() {
            options.cancel = Some(step_cancel_rx);
        }
        let step_cancel = Arc::new(step_cancel);
        let (ready_tx, ready_rx) = oneshot::channel();
        let engine = self.clone();
        tokio::spawn(run_session(engine, source, options, bus, rx, ready_tx));
        match ready_rx.await {
            Ok(Ok(info)) => Ok(Session { tx, step_cancel, info }),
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
    /// The variables a model's own `read` steps made.
    by_model: BTreeSet<String>,
}

/// Whether a model may take this step now. A variable the flow or a person's
/// step made is not a model's to change: later steps act on what it holds.
fn for_itself(run: &FlowRun<'_>, state: &State, step: &Step) -> Result<(), String> {
    crate::assist::allowed(step)?;
    if let Some(name) = crate::assist::reads_into(step) {
        if run.vars.get(name).is_some() && !state.by_model.contains(name) {
            return Err(format!("`{name}` is already a variable: a model may read only into a new one"));
        }
    }
    Ok(())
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
        environment: options.workspace.chosen.as_ref().map(|c| c.name.clone()),
        plan: options.workspace.plan.clone(),
    });
    bus.emit(Event::FlowStarted {
        flow: 1,
        name: flow.name.clone(),
        file: source.file.clone(),
        time: now(),
        properties: flow.properties.clone(),
        attempt: 1,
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
                // The device's own screens are offered from the start where it has them, though their
                // driver starts only when first asked (an iOS simulator's runner takes seconds).
                let mut apps: Vec<String> = run.apps.keys().cloned().collect();
                let single = run.placement.as_ref().is_none_or(|p| p.distinct().len() <= 1);
                if single
                    && !apps.iter().any(|a| crate::run::is_system(a))
                    && run.device().is_ok_and(|d| d.has_system_screens())
                {
                    apps.push(SYSTEM.to_string());
                }
                let info = SessionInfo {
                    apps,
                    platform: run.platform.clone(),
                    environment: options.workspace.chosen.as_ref().map(|c| c.name.clone()),
                    agents: options.workspace.agents(),
                };
                let _ = ready.send(Ok(info));
                let mut state = State::default();
                while let Some(cmd) = rx.recv().await {
                    match cmd {
                        Command::Stop(reply) => {
                            stopped = Some(reply);
                            break;
                        }
                        Command::Step(step, reply) => {
                            let before = run.vars.all().clone();
                            let into = crate::assist::reads_into(&step).map(String::from);
                            let report = take(&mut run, &mut state, *step).await;
                            // A variable a person's step gave a value is the person's from then on.
                            state.by_model.retain(|n| Some(n) != into.as_ref() && run.vars.get(n) == before.get(n));
                            let _ = reply.send(Ok(report));
                        }
                        Command::ModelStep(step, reply) => {
                            let _ = reply.send(match for_itself(&run, &state, &step) {
                                Ok(()) => {
                                    let report = take(&mut run, &mut state, *step.clone()).await;
                                    if let Some(name) = crate::assist::reads_into(&step) {
                                        // Its own only once it holds what the model read.
                                        if report.status == StepStatus::Passed {
                                            state.by_model.insert(name.to_string());
                                        }
                                    }
                                    Ok(report)
                                }
                                Err(e) => Err(fail(ErrorCode::Unsupported, e)),
                            });
                        }
                        Command::Tree(app, reply) => {
                            let _ = reply.send(tree(&mut run, &mut state, app).await);
                        }
                        Command::Screenshot(app, device, reply) => {
                            let _ = reply.send(screenshot(&mut run, app, device).await);
                        }
                        Command::Inspect(app, known, reply) => {
                            let _ = reply.send(inspect(&mut run, app, known).await);
                        }
                        Command::Keep(name, value, reply) => {
                            // A person's from now on, and a secret whatever it comes to hold.
                            state.by_model.remove(&name);
                            run.kept.insert(name.clone());
                            run.bus.add_secret(&value);
                            run.vars.set(&name, Value::String(value));
                            let _ = reply.send(Ok(()));
                        }
                        Command::Vars(reply) => {
                            let _ = reply.send(Ok(masked_vars(&run)));
                        }
                        Command::ForModel(app, texts, reply) => {
                            let _ = reply.send(for_model(&mut run, app, texts).await);
                        }
                        Command::Written(step, reply) => {
                            let _ = reply.send(written(&mut run, *step).await);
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
    bus.emit(Event::RunFinished { passed, failed: 1 - passed, duration_ms, flaky: 0 });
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
    // A chooser is the next step's to answer; any other closes it.
    let answers = answers_the_chooser(run, &step);
    if !answers {
        close_chooser(run).await;
    } else if let (Some(open), StepKind::ChooseFile(c)) = (&run.choosers.open, &mut written.kind) {
        // As the tap was written: what it touched may be gone since, and no ref names it.
        c.selector = open.tapped[1].clone();
    }
    // Only of an element's own middle, which is where a `chooseFile` step taps.
    let tapped = match &step.kind {
        StepKind::Tap(t) if t.point.is_none() && !t.selector.is_empty() => Some(t.selector.clone()),
        _ => None,
    };
    run.choosers.watched = tapped.is_some();
    let outcome = run.take_step(&step, vec![n]).await;
    run.choosers.watched = false;
    let opened = std::mem::take(&mut run.choosers.opened);
    let passed = matches!(outcome.status, StepStatus::Passed | StepStatus::Warned);
    let mut instead = None;
    if let (true, Some(given), Some(a), StepKind::Tap(t)) = (opened, tapped, &app, &written.kind) {
        let tapped = [given, t.selector.clone()];
        run.choosers.open = Some(Open { app: a.clone(), tapped, element: outcome.element.clone() });
        if passed {
            instead = Some(Box::new(view::choose_file_for(&written, &t.selector)));
        } else {
            close_chooser(run).await;
        }
    }
    let mut changes = Vec::new();
    if let Some(a) = &app {
        if run.driver(a).is_ok_and(|d| d.is_connected() && d.can(Ability::Tree)) {
            let before = state.views.get(a).cloned().unwrap_or_default();
            if let Ok(lines) = tree(run, state, Some(a.clone())).await {
                changes = view::changes(&before, &lines);
            }
        }
    }
    let mut kept = None;
    match outcome.status {
        StepStatus::Passed | StepStatus::Warned => {
            write_captured(run, &mut written);
            // The step that answers a chooser is a flow's whole: it taps what opens it too.
            if answers && run.choosers.open.is_none() {
                state.recorded.pop();
            }
            state.recorded.push(written.clone());
            kept = Some(Box::new(written));
        }
        StepStatus::Failed => state.failed = true,
        StepStatus::Skipped => {}
    }
    // The same words as in the results, where the bus masks them.
    let failure = outcome.failure.map(|f| Failure {
        message: run.bus.mask_text(&f.message),
        nearest: f.nearest.iter().map(|n| run.bus.mask_text(n)).collect(),
        said: f.said.iter().map(|l| run.bus.mask_text(l)).collect(),
        ..f
    });
    StepReport {
        step: n,
        status: outcome.status,
        app,
        element: outcome.element.map(|e| run.bus.mask_text(&e)),
        failure,
        changes,
        written: kept,
        instead,
    }
}

/// Whether a step gives its files to the chooser the last tap opened.
fn answers_the_chooser(run: &FlowRun<'_>, step: &Step) -> bool {
    let (Some(open), StepKind::ChooseFile(c)) = (&run.choosers.open, &step.kind) else { return false };
    open.tapped.contains(&c.selector) && run.app_name(step).is_ok_and(|a| a == open.app)
}

/// Closes the chooser the last tap opened, if there is one: the page is told what it is of a person's Cancel.
async fn close_chooser(run: &mut FlowRun<'_>) {
    let Some(open) = run.choosers.open.take() else { return };
    if let Ok(d) = run.driver(&open.app) {
        // One gone with its page needs no closing.
        let _ = run.call(&open.app, CALL_LIMIT, d.answer_chooser(&[])).await;
    }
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
    run.look_at(&app).await?;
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
    run.look_at(&app).await?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT * 2, d.screenshot()).await
}

/// How many apps of its own the flow runs (not the device's screens).
fn own_apps(run: &FlowRun<'_>) -> Vec<String> {
    run.apps.keys().filter(|k| !crate::run::is_system(k)).cloned().collect()
}

/// The `on:` a step for this app needs: none when it could be for no other.
fn on_for(run: &FlowRun<'_>, app: &str) -> Option<String> {
    let own = own_apps(run);
    if !crate::run::is_system(app) {
        return (own.len() > 1).then(|| app.to_string());
    }
    if run.system_for(None).is_ok() {
        return None;
    }
    // The system's screens of one device of several: named by an app that is on it.
    own.into_iter().find(|a| run.system_for(Some(a)).is_ok_and(|s| s == app))
}

async fn inspect(
    run: &mut FlowRun<'_>,
    app: Option<String>,
    known: Option<String>,
) -> Result<Option<ScreenView>, Failure> {
    let app = which_app(run, app)?;
    if crate::run::is_system(&app) {
        run.ensure_system(&app).await?;
    }
    run.look_at(&app).await?;
    let t = run.tree(&app).await?;
    // What the apps said meanwhile goes out now, so a client's log is live between steps too.
    run.report_events(None);
    let on = on_for(run, &app);
    let (texts, locale) = run.match_cx(&app);
    let lines = view::render(&app, &t, &mut run.refs, texts.as_ref(), locale.as_deref());
    let seen = seen(&app, &lines, &t);
    if known.as_ref() == Some(&seen) {
        return Ok(None);
    }
    let d = run.driver(&app)?;
    let picture =
        if d.can(Ability::Screenshot) { Some(run.call(&app, CALL_LIMIT * 2, d.screenshot()).await?) } else { None };
    let size = picture.as_deref().and_then(crate::picture::size);
    let screen = d.hello().screen;
    let (width, height) = size.unwrap_or((screen.width, screen.height));
    let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
    let elements = view::elements(&app, on.as_deref(), &t, &mut run.refs, cx);
    Ok(Some(ScreenView { app, width, height, elements, seen, picture }))
}

/// A look in short: its lines, and where each element is.
fn seen(app: &str, lines: &[String], tree: &Tree) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    app.hash(&mut h);
    lines.hash(&mut h);
    for e in tree.elements.iter().filter(|e| !e.hidden) {
        for n in [e.rect.x, e.rect.y, e.rect.width, e.rect.height] {
            n.to_bits().hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

async fn written(run: &mut FlowRun<'_>, mut step: Step) -> Result<Step, Failure> {
    if step.kind.selectors_mut().iter().any(|s| s.reference.is_some()) {
        let app = run.app_name(&step)?;
        name_refs(run, &app, &mut step).await;
        if let Some(r) = step.kind.selectors_mut().iter().find_map(|s| s.reference.clone()) {
            return Err(fail(ErrorCode::StaleRef, format!("`{r}` names no element on the screen now")));
        }
    }
    Ok(step)
}

fn masked_vars(run: &FlowRun<'_>) -> BTreeMap<String, Value> {
    let secret = &run.opts.workspace.secrets;
    let mut out = run.vars.all().clone();
    for (name, v) in &mut out {
        if secret.contains(name) || run.kept.contains(name) {
            *v = Value::String(crate::bus::MASK.into());
        } else {
            run.bus.mask_value(v);
        }
    }
    out
}

async fn for_model(run: &mut FlowRun<'_>, app: Option<String>, texts: Vec<String>) -> Result<ModelView, Failure> {
    let app = which_app(run, app)?;
    if crate::run::is_system(&app) {
        run.ensure_system(&app).await?;
    }
    run.look_at(&app).await?;
    // Settled first, as before a step: else the elements are read mid-change (a request under
    // way) and the picture, taken a moment later, shows something else.
    let budget = run.opts.workspace.timeouts.settle.0;
    run.settle(&app, budget).await?;
    let t = run.tree(&app).await?;
    let png = crate::steps::ai::covered_picture(run, &app, &t).await?;
    let (words, locale) = run.match_cx(&app);
    let mask = |s: &str| run.bus.mask_text(s);
    let lines = view::render_masked(&app, &t, &mut run.refs, words.as_ref(), locale.as_deref(), Some(&mask));
    Ok(ModelView {
        apps: own_apps(run),
        png,
        elements: run.bus.mask_text(&lines.join("\n")),
        variables: run.vars.all().keys().cloned().collect(),
        texts: texts.iter().map(|t| run.bus.mask_text(t)).collect(),
        app,
    })
}

/// The session's passed steps as a flow, with what it was started from.
fn recorded_flow(started_from: &Flow, steps: &[Step]) -> Result<String, Failure> {
    let mut flow = started_from.clone();
    flow.name = format!("{} (recorded)", started_from.name);
    flow.tags = Vec::new();
    flow.steps = steps.to_vec();
    flow.teardown = Vec::new();
    flow.to_yaml().map_err(|e| fail(ErrorCode::Internal, e.to_string()))
}
