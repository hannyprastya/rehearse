//! What happens around every step, written once: `when`, which app,
//! settling, timing, logs, screenshots, `optional`, and the failure bundle.
//! A verb's own file says only what is its own.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use rehearse_flow::{Condition, Screenshots, Selector, Step, StepKind};
use rehearse_ports::events::{Artifact, ArtifactKind, Failure, StepPath, StepStatus};
use rehearse_ports::{Driver, DriverError, Event};
use rehearse_protocol::{Ability, Action, DriverEvent, Element, ErrorCode, NodeId, Tree};

use crate::run::{FlowRun, fail, is_system};
use crate::select::{self, MatchCx};

/// How long a driver may take to answer one call before the app counts as hung.
pub(crate) const CALL_LIMIT: Duration = Duration::from_secs(5);

/// The same for the device's outside driver, whose every call goes through `adb`.
pub(crate) const SYSTEM_LIMIT: Duration = Duration::from_secs(30);

/// What a step reports when it is done.
#[derive(Debug, Default)]
pub(crate) struct Done {
    /// The element it acted on, described.
    pub element: Option<String>,
    /// Its `when:` did not hold.
    pub skipped: bool,
}

pub(crate) type StepResult = Result<Done, Failure>;

/// How a step went, once it is over.
#[derive(Debug, Clone)]
pub(crate) struct StepOutcome {
    pub status: StepStatus,
    /// The element it acted on, described.
    pub element: Option<String>,
    pub failure: Option<Failure>,
}

/// What a wait wants of a selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    /// Exactly one element, to act on (hidden ones too, when no shown one matches).
    One,
    /// At least one shown element.
    Any,
    /// No shown element.
    None,
}

pub(crate) fn path_text(p: &[usize]) -> String {
    p.iter().map(|n| format!("{n:03}")).collect::<Vec<_>>().join(".")
}

/// What a wait on the screen ended with, and whether it wasn't there at the first look.
struct Found {
    element: Option<Element>,
    waited: bool,
}

/// What is done to an element a selector named.
pub(crate) enum Touch {
    Act(Action),
    /// Files of this machine given to the file field it opens the chooser of.
    ChooseFiles {
        node: NodeId,
        files: Vec<PathBuf>,
    },
}

/// How long after a session's tap a file chooser may open and still be told of with it. Most open during
/// the tap; an app may look something up first. Each of a session's taps waits this long.
const CHOOSER_SOON: Duration = Duration::from_millis(200);

/// The file choosers of a session, which has someone to ask for the file.
#[derive(Debug, Default)]
pub(crate) struct Choosers {
    /// The step under way is a tap that is to hold one back.
    pub watched: bool,
    /// It opened one.
    pub opened: bool,
    /// The one open, until the next step answers it or closes it.
    pub open: Option<Open>,
}

/// A file chooser held back.
#[derive(Debug, Clone)]
pub(crate) struct Open {
    pub app: String,
    /// The selectors that name what was tapped: as the step gave it, and as a flow writes it.
    pub tapped: [Selector; 2],
    /// What was tapped, described: it may be gone since, as a menu's item is.
    pub element: Option<String>,
}

impl From<Action> for Touch {
    fn from(a: Action) -> Self {
        Touch::Act(a)
    }
}

/// Whether a verb touches an app.
pub(crate) fn needs_app(kind: &StepKind) -> bool {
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
            | StepKind::Launch(_)
            | StepKind::Stop(_)
            | StepKind::Kill(_)
            | StepKind::ClearState(_)
            | StepKind::OpenLink(_)
            | StepKind::Back(_)
            | StepKind::Permissions(_)
            | StepKind::Location(_)
            | StepKind::Travel(_)
            | StepKind::Orientation(_)
            | StepKind::DarkMode(_)
            | StepKind::AddMedia(_)
    )
}

/// The step as one line, for the report: its label, or its verb and arguments.
fn step_text(step: &Step) -> String {
    if let Some(l) = &step.label {
        return l.clone();
    }
    let args = step.to_value().ok().and_then(|v| v.as_mapping().and_then(|m| m.get(step.kind.verb()).cloned()));
    let args = args.and_then(|a| serde_json::to_string(&a).ok()).unwrap_or_default();
    format!("{} {args}", step.kind.verb())
}

impl FlowRun<'_> {
    /// Runs steps in order; the first failure stops them.
    pub(crate) fn run_steps<'a>(
        &'a mut self,
        steps: &'a [Step],
        prefix: StepPath,
    ) -> Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'a>> {
        self.run_steps_from(steps, prefix, 0)
    }

    /// The same, numbering from `offset + 1`.
    pub(crate) fn run_steps_from<'a>(
        &'a mut self,
        steps: &'a [Step],
        prefix: StepPath,
        offset: usize,
    ) -> Pin<Box<dyn Future<Output = Result<(), Failure>> + Send + 'a>> {
        Box::pin(async move {
            for (i, step) in steps.iter().enumerate() {
                let mut path = prefix.clone();
                path.push(offset + i + 1);
                self.run_step(step, path).await?;
            }
            Ok(())
        })
    }

    async fn run_step(&mut self, step: &Step, path: StepPath) -> Result<(), Failure> {
        let outcome = self.take_step(step, path).await;
        match (outcome.status, outcome.failure) {
            (StepStatus::Failed, Some(f)) => Err(f),
            _ => Ok(()),
        }
    }

    /// Takes one step, with everything around it, and says how it went.
    pub(crate) async fn take_step(&mut self, step: &Step, path: StepPath) -> StepOutcome {
        let started = Instant::now();
        let on_the_app = matches!(
            step.kind,
            StepKind::Launch(_)
                | StepKind::Stop(_)
                | StepKind::Kill(_)
                | StepKind::ClearState(_)
                | StepKind::OpenLink(_)
                | StepKind::Permissions(_)
        );
        let app =
            if needs_app(&step.kind) || on_the_app || step.on.is_some() { self.app_name(step).ok() } else { None };
        let system = matches!(step.kind, StepKind::System(_)) || app.as_deref().is_some_and(is_system);
        self.bus.emit(Event::StepStarted {
            flow: self.index,
            step: path.clone(),
            verb: step.kind.verb().into(),
            text: step_text(step),
            app: app.clone(),
        });
        self.step_logs.clear();
        self.app_error = None;

        let mut unsettled = false;
        // A step around others (a `repeat`) keeps its own.
        let around = std::mem::take(&mut self.moving);
        let cancel = self.opts.cancel.clone();
        let work = async {
            if self.opts.cancelled() {
                return Err(fail(ErrorCode::Internal, "the run was stopped"));
            }
            if matches!(step.kind, StepKind::Run(_)) && !self.opts.allow_commands {
                return Err(fail(
                    ErrorCode::Unsupported,
                    "this session may not start programs: put the `run` step in a flow file and run it with \
                     `rehearse test`, or start `rehearse mcp` with --allow-commands",
                ));
            }
            if matches!(&step.kind, StepKind::Launch(l) if l.args.is_some()) && !self.opts.allow_commands {
                return Err(fail(
                    ErrorCode::Unsupported,
                    "this session may not choose an app's arguments: `launch` without `args` starts it as it was \
                     started first. Put the step in a flow file and run it with `rehearse test`, or start \
                     `rehearse mcp` with --allow-commands",
                ));
            }
            if let Some(key) = app.as_deref().filter(|_| system) {
                self.ensure_system(key).await?;
            }
            if let Some(c) = &step.when {
                if !self.condition(c, step).await? {
                    return Ok(Done { element: None, skipped: true });
                }
            }
            // A step on what the device shows, or that starts something there: done in its person's hands.
            if on_their_screen(&step.kind) {
                if let Some(name) = step.on.clone().or_else(|| app.clone()).filter(|a| !is_system(a)) {
                    self.bring_person(&name).await?;
                }
            }
            if needs_app(&step.kind) {
                let name = self.app_name(step)?;
                self.check_alive(&name).await?;
                self.bring_forward(&name).await?;
                self.check_abilities(&name, &step.kind)?;
                let budget = step.settle.unwrap_or(self.opts.workspace.timeouts.settle).0;
                unsettled = !self.settle(&name, budget).await?;
            }
            // In a guide run, the page for the step: what the reader is about to touch.
            self.guide_step(step, &path).await?;
            // A step that waits without touching an app (a pause, a command, a
            // request asked again) watches the apps meanwhile, so one that hangs
            // or ends is told at once, not at the next step that touches it.
            if matches!(step.kind, StepKind::Wait(_) | StepKind::Run(_) | StepKind::Http(_) | StepKind::Script(_)) {
                let watched = self.watched();
                if !watched.is_empty() {
                    return tokio::select! {
                        r = crate::steps::execute(self, step, &path) => r,
                        f = watch(watched) => Err(f),
                    };
                }
            }
            crate::steps::execute(self, step, &path).await
        };
        let result: StepResult = match cancel {
            Some(mut rx) => tokio::select! {
                biased;
                _ = rx.wait_for(|c| *c) => Err(fail(ErrorCode::Internal, "the run was stopped")),
                r = work => r,
            },
            None => work.await,
        };

        // A video guide's step: the screen once it has acted.
        let mut result = result;
        if let Err(f) = self.guide_after(&path, result.is_ok()).await {
            result = Err(f);
        }
        let logs = self.report_events(Some(&path));
        self.step_logs.extend(logs);
        // An app that stopped answering: the system may say so too (Android's
        // "isn't responding" dialog), and the failure names it.
        if let Err(f) = &mut result {
            self.say_if_cut_off(f);
            if f.code == ErrorCode::AppHung {
                let devices = self.placement.as_ref().map(crate::run::Placement::distinct).unwrap_or_default();
                for d in devices {
                    if let Some(shown) = d.blocking_dialog().await {
                        f.message.push_str(&format!("; {shown}"));
                        break;
                    }
                }
            }
        }
        if result.is_ok() && self.opts.workspace.fail_on_app_error {
            if let Some(e) = self.app_error.take() {
                result = Err(fail(
                    ErrorCode::AppError,
                    format!("the app threw: {}", crate::view::quoted(&self.bus.mask_text(&e))),
                ));
            }
        }

        let unsettled = unsettled | std::mem::replace(&mut self.moving, around);
        let (status, element, failure) = match result {
            Ok(Done { skipped: true, .. }) => (StepStatus::Skipped, None, None),
            Ok(done) => {
                if self.opts.workspace.screenshots == Screenshots::All && needs_app(&step.kind) {
                    self.take_screenshot(step, &path, &format!("{}/steps/{}.png", self.slug, path_text(&path))).await;
                }
                (StepStatus::Passed, done.element, None)
            }
            Err(f) if step.optional && !self.opts.cancelled() => (StepStatus::Warned, None, Some(f)),
            Err(f) => {
                if !self.opts.cancelled() {
                    self.write_bundle(step, &path, &f).await;
                }
                (StepStatus::Failed, None, Some(f))
            }
        };
        self.bus.emit(Event::StepFinished {
            flow: self.index,
            step: path,
            verb: step.kind.verb().into(),
            status,
            duration_ms: started.elapsed().as_millis() as u64,
            unsettled,
            element: element.clone(),
            failure: failure.clone(),
        });
        StepOutcome { status, element, failure }
    }

    /// Which app a step is for.
    pub(crate) fn app_name(&self, step: &Step) -> Result<String, Failure> {
        if matches!(step.kind, StepKind::System(_)) {
            return self.system_for(step.on.as_deref());
        }
        if let Some(on) = &step.on {
            return Ok(on.clone());
        }
        let mut names = self.flow.all_apps().into_keys();
        match (names.next(), names.next()) {
            (Some(only), None) => Ok(only),
            _ => Err(fail(ErrorCode::BadFlow, "this flow has several apps, so the step needs `on:`")),
        }
    }

    pub(crate) fn driver(&self, app: &str) -> Result<Arc<dyn Driver>, Failure> {
        self.apps
            .get(app)
            .map(|a| a.driver.clone())
            .ok_or_else(|| fail(ErrorCode::NotConnected, format!("app `{app}` is not running")))
    }

    fn check_abilities(&self, app: &str, kind: &StepKind) -> Result<(), Failure> {
        if let StepKind::System(s) = kind {
            return match s.step() {
                Some(inner) => self.check_abilities(app, &inner.kind),
                None => Ok(()),
            };
        }
        let d = self.driver(app)?;
        let unsupported = |what: &str| {
            fail(
                ErrorCode::Unsupported,
                format!("app `{app}`'s driver ({} on {}) can't {what}", d.hello().driver, d.hello().platform),
            )
        };
        let needs: &[Ability] = match kind {
            StepKind::Network(_) => &[Ability::Network],
            StepKind::Screenshot(_) | StepKind::MatchScreenshot(_) => &[Ability::Screenshot],
            _ => &[Ability::Tree],
        };
        for a in needs {
            if !d.can(*a) {
                return Err(unsupported(&format!("{a:?}").to_lowercase()));
            }
        }
        let action = match kind {
            StepKind::Tap(_) => "tap",
            StepKind::DoubleTap(_) => "doubleTap",
            StepKind::LongPress(_) => "longPress",
            StepKind::SetText(_) => "setText",
            StepKind::ChooseFile(_) => "chooseFile",
            StepKind::Type(_) => "type",
            StepKind::Erase(_) => "erase",
            StepKind::Key(_) => "key",
            StepKind::Scroll(_) => "scroll",
            StepKind::Swipe(_) => "swipe",
            _ => return Ok(()),
        };
        if !d.does(action) {
            return Err(unsupported(action));
        }
        Ok(())
    }

    /// Fails as crashed when an app's process has ended.
    async fn check_alive(&self, app: &str) -> Result<(), Failure> {
        if let Some(a) = self.apps.get(app) {
            if let Some(why) = &a.stopped {
                return Err(fail(
                    ErrorCode::NotConnected,
                    format!("app `{app}` is not running: it {why}. A `launch` step starts it again"),
                ));
            }
            if let Some(how) = a.running.exited().await {
                return Err(fail(ErrorCode::AppCrashed, format!("app `{app}`'s process ended ({how})")));
            }
        }
        Ok(())
    }

    /// One call to a driver, with the runner keeping time: no answer within
    /// `limit` is a hung app; a lost connection is a crashed one.
    pub(crate) async fn call<T>(
        &self,
        app: &str,
        limit: Duration,
        fut: impl Future<Output = Result<T, DriverError>>,
    ) -> Result<T, Failure> {
        // The device's screens can't hang as an app does, and reading them is
        // slow: UIAutomator waits for an animation to end before it answers.
        let limit = if is_system(app) { limit.max(SYSTEM_LIMIT) } else { limit };
        match tokio::time::timeout(limit, fut).await {
            Err(_) if is_system(app) => Err(fail(
                ErrorCode::Internal,
                format!("the device's screens gave no answer in {}s: is the device still attached?", limit.as_secs()),
            )),
            Err(_) => Err(fail(
                ErrorCode::AppHung,
                format!("app `{app}` stopped answering: no reply in {}s", limit.as_secs()),
            )),
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => {
                if matches!(e.code, ErrorCode::AppCrashed | ErrorCode::NotConnected)
                    || !self.driver(app).is_ok_and(|d| d.is_connected())
                {
                    self.check_alive(app).await?;
                    return Err(fail(ErrorCode::AppCrashed, format!("app `{app}`: {}", e.message)));
                }
                Err(Failure::new(e.code, e.message))
            }
        }
    }

    /// Whether an app is driven from outside it: the device's screens, or one with `driver: outside`.
    fn is_driven_from_outside(&self, app: &str) -> bool {
        is_system(app) || self.specs.get(app).is_some_and(|s| s.driver == rehearse_flow::AppDriver::Outside)
    }

    pub(crate) async fn settle(&mut self, app: &str, budget: Duration) -> Result<bool, Failure> {
        let d = self.driver(app)?;
        if !d.can(Ability::Settle) {
            return Ok(true);
        }
        self.call(app, budget + CALL_LIMIT, d.settle(budget)).await
    }

    pub(crate) async fn tree(&mut self, app: &str) -> Result<Tree, Failure> {
        let d = self.driver(app)?;
        let tree = self.call(app, CALL_LIMIT, d.tree()).await?;
        if let Some(a) = self.apps.get_mut(app) {
            a.last_tree = Some(tree.clone());
        }
        Ok(tree)
    }

    pub(crate) fn match_cx(&self, app: &str) -> (Option<crate::texts::Texts>, Option<String>) {
        let a = self.apps.get(app);
        (a.and_then(|a| a.texts.clone()), a.and_then(|a| a.driver.hello().locale.clone()))
    }

    /// An element, described for a person, its secrets masked before its words are cut short: half a
    /// secret no longer reads as one.
    pub(crate) fn describe(&self, e: &Element) -> String {
        select::describe(&crate::view::masked(e, &|s| self.bus.mask_text(s)))
    }

    pub(crate) fn resolve_selector(&self, sel: &Selector) -> Result<Selector, Failure> {
        self.vars.resolve_selector(sel).map_err(|e| fail(ErrorCode::ScriptError, e))
    }

    pub(crate) fn resolve(&self, t: &rehearse_flow::Text) -> Result<String, Failure> {
        self.vars.resolve(t).map_err(|e| fail(ErrorCode::ScriptError, e))
    }

    /// Waits, until the deadline, for a selector to be as `want` says.
    pub(crate) async fn wait_for(
        &mut self,
        app: &str,
        sel: &Selector,
        want: Want,
        timeout: Duration,
    ) -> Result<Option<Element>, Failure> {
        self.wait_until(app, sel, want, &mut (Instant::now() + timeout), timeout).await.map(|f| f.element)
    }

    /// The same, until a deadline, which moves on while part of the driver starts. `timeout` is the
    /// whole time the step has, for a failure to say.
    async fn wait_until(
        &mut self,
        app: &str,
        sel: &Selector,
        want: Want,
        deadline: &mut Instant,
        timeout: Duration,
    ) -> Result<Found, Failure> {
        if let Some(r) = &sel.reference {
            return self.wait_for_ref(app, r, want, *deadline).await.map(|element| Found { element, waited: false });
        }
        let mut waited = false;
        let end = |element: Option<&Element>, waited| Ok(Found { element: element.cloned(), waited });
        let sel = self.resolve_selector(sel)?;
        let (texts, locale) = self.match_cx(app);
        let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
        let mut checked = Instant::now();
        loop {
            if self.opts.cancelled() {
                return Err(fail(ErrorCode::Internal, "the run was stopped"));
            }
            let tree = self.tree(app).await?;
            // While part of the driver starts, what it will see isn't there yet: that time isn't the step's.
            let now = Instant::now();
            if self.driver(app).is_ok_and(|d| d.starting()) {
                *deadline += now - checked;
            }
            checked = now;
            let shown = select::find(&tree, &sel, cx, false).map_err(|e| fail(ErrorCode::BadFlow, e.0))?;
            match want {
                Want::Any if !shown.is_empty() => return end(shown.first().copied(), waited),
                Want::None if shown.is_empty() => return end(None, waited),
                Want::One => {
                    let found = if shown.is_empty() {
                        select::find(&tree, &sel, cx, true).map_err(|e| fail(ErrorCode::BadFlow, e.0))?
                    } else {
                        shown
                    };
                    match found.len() {
                        0 => {}
                        1 => return end(found.first().copied(), waited),
                        n => {
                            return Err(Failure {
                                code: ErrorCode::SeveralMatch,
                                message: format!(
                                    "`{}` matches {n} elements: add an `index`, or a relation such as `below`",
                                    sel.describe()
                                ),
                                nearest: found.iter().take(5).map(|e| self.describe(e)).collect(),
                                said: Vec::new(),
                            });
                        }
                    }
                }
                _ => {}
            }
            if Instant::now() >= *deadline {
                let waited = rehearse_flow::Dur(timeout);
                return Err(match want {
                    Want::None => Failure {
                        code: ErrorCode::CheckFailed,
                        message: format!("`{}` still shows after {waited}", sel.describe()),
                        nearest: select::find(&tree, &sel, cx, false)
                            .unwrap_or_default()
                            .iter()
                            .take(3)
                            .map(|e| self.describe(e))
                            .collect(),
                        said: Vec::new(),
                    },
                    _ => Failure {
                        code: ErrorCode::NoMatch,
                        message: {
                            // One that matches is there, only not shown: off screen, as a long page's
                            // lower part, or hidden.
                            let unseen = select::find(&tree, &sel, cx, true).is_ok_and(|f| !f.is_empty());
                            let hint = select::behind_a_dialog(&tree)
                                .or_else(|| select::found_inside(&tree, &sel, &|s| self.bus.mask_text(s)));
                            match (unseen, hint) {
                                (true, _) => format!(
                                    "nothing shown matches `{}` after {waited}: one is there but off screen or \
                                     hidden. `scroll: {{ until: … }}` brings one that is off screen into view",
                                    sel.describe()
                                ),
                                (false, Some(hint)) => {
                                    format!("nothing matches `{}` after {waited}: {hint}", sel.describe())
                                }
                                (false, None) => format!("nothing matches `{}` after {waited}", sel.describe()),
                            }
                        },
                        nearest: select::nearest(&tree, &sel, cx, &|e| self.describe(e)),
                        said: Vec::new(),
                    },
                });
            }
            waited = true;
            self.wait_change(app, *deadline).await;
        }
    }

    /// Has an app's driver do something.
    pub(crate) async fn act(&self, app: &str, action: Action) -> Result<(), Failure> {
        let d = self.driver(app)?;
        self.call(app, CALL_LIMIT * 2, d.act(action)).await
    }

    /// Does something to the field that has the focus (`type`, `erase`, `paste`). A field may take it a
    /// moment after it is shown, so while none has it one is waited for, until the step's time is up.
    pub(crate) async fn act_on_focus(&mut self, app: &str, step: &Step, action: Action) -> Result<(), Failure> {
        let timeout = self.timeout(step);
        let deadline = Instant::now() + timeout;
        loop {
            match self.act(app, action.clone()).await {
                Err(f) if f.code == ErrorCode::NoMatch && Instant::now() < deadline => {
                    self.wait_change(app, deadline).await;
                }
                Err(mut f) if f.code == ErrorCode::NoMatch => {
                    f.message = format!("{} after {}", f.message, rehearse_flow::Dur(timeout));
                    return Err(f);
                }
                done => return done,
            }
        }
    }

    /// Finds the one element a selector names, and does to it what `action` says. An element
    /// replaced between the two (a page still coming in builds its own anew) is `stale_ref`, and
    /// nothing was done to it: it is looked for again, until the step's time is up. A session's ref
    /// names that one element, so it is stale at once.
    pub(crate) async fn act_on<T: Into<Touch>>(
        &mut self,
        app: &str,
        step: &Step,
        sel: &Selector,
        timeout: Duration,
        action: impl Fn(&Element) -> T + Send + Sync,
    ) -> Result<Element, Failure> {
        let mut deadline = Instant::now() + timeout;
        loop {
            let mut found = self.wait_until(app, sel, Want::One, &mut deadline, timeout).await?;
            // Seen from outside the app, what came just now is in the tree before it stops moving, at
            // the place where it will end, and a touch there is lost: a sheet, an alert.
            if found.waited && self.is_driven_from_outside(app) && self.driver(app)?.can(Ability::Settle) {
                let budget = step.settle.unwrap_or(self.opts.workspace.timeouts.settle).0;
                let left = deadline.saturating_duration_since(Instant::now());
                self.moving = !self.settle(app, budget.min(left)).await?;
                found = self.wait_until(app, sel, Want::One, &mut deadline, timeout).await?;
            }
            let el = found.element.ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
            let touch = action(&el).into();
            let done = match touch {
                Touch::Act(a) if self.choosers.watched => {
                    let d = self.driver(app)?;
                    let held = d.hold_chooser(Some(el.node), CHOOSER_SOON, d.act(a));
                    self.call(app, CALL_LIMIT * 2, held).await.map(|opened| self.choosers.opened = opened)
                }
                Touch::Act(a) => self.act(app, a).await,
                Touch::ChooseFiles { node, files } => {
                    let d = self.driver(app)?;
                    self.call(app, CALL_LIMIT * 2, d.choose_files(node, &files)).await
                }
            };
            match done {
                Err(f) if f.code == ErrorCode::StaleRef && sel.reference.is_none() && Instant::now() < deadline => {
                    self.wait_change(app, deadline).await;
                }
                done => return done.map(|()| el),
            }
        }
    }

    /// The same for a session's ref: the element it names is on screen now,
    /// or it is `stale_ref` at once (a ref names what a tree showed, so there
    /// is nothing to wait for); for `notSee`, until it has gone.
    async fn wait_for_ref(
        &mut self,
        app: &str,
        r: &str,
        want: Want,
        deadline: Instant,
    ) -> Result<Option<Element>, Failure> {
        loop {
            let tree = self.tree(app).await?;
            let found = match self.refs.find(app, r, &tree) {
                Ok(e) => e.cloned(),
                Err(crate::view::RefError::Unknown) => {
                    return Err(fail(
                        ErrorCode::StaleRef,
                        format!("no element is called `{r}`: read the tree again for the names it has now"),
                    ));
                }
                Err(crate::view::RefError::OtherApp(other)) => {
                    return Err(fail(
                        ErrorCode::BadFlow,
                        format!("`{r}` is an element of app `{other}`, and this step is on `{app}`"),
                    ));
                }
            };
            match (want, found) {
                (Want::None, None) => return Ok(None),
                (Want::None, Some(e)) if Instant::now() >= deadline => {
                    return Err(Failure {
                        code: ErrorCode::CheckFailed,
                        message: format!("`{r}` still shows, after the step's whole timeout"),
                        nearest: vec![self.describe(&e)],
                        said: Vec::new(),
                    });
                }
                (Want::None, Some(_)) => self.wait_change(app, deadline).await,
                (_, Some(e)) => return Ok(Some(e)),
                (_, None) => {
                    return Err(fail(
                        ErrorCode::StaleRef,
                        format!("`{r}` is no longer on screen: read the tree again"),
                    ));
                }
            }
        }
    }

    /// Waits for the app's tree to change, a short while, or the deadline.
    async fn wait_change(&mut self, app: &str, deadline: Instant) {
        let until = deadline.min(Instant::now() + Duration::from_millis(250));
        let Some(a) = self.apps.get_mut(app) else { return };
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match tokio::time::timeout(left, a.events.recv()).await {
                Ok(Ok(DriverEvent::Changed)) => return,
                Ok(Ok(other)) => self.pending.push((app.to_string(), other)),
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => return,
                Ok(Err(_)) | Err(_) => return,
            }
        }
    }

    /// How long a step may wait on the app.
    pub(crate) fn timeout(&self, step: &Step) -> Duration {
        step.timeout.unwrap_or(self.opts.workspace.timeouts.step).0
    }

    /// Whether a `when:` (or `while:`) holds now. Selectors are looked at once.
    pub(crate) async fn condition(&mut self, c: &Condition, step: &Step) -> Result<bool, Failure> {
        if let Some(p) = &c.platform {
            if *p != self.platform {
                return Ok(false);
            }
        }
        for (sel, want_shown) in [(&c.see, true), (&c.not_see, false)] {
            if let Some(sel) = sel {
                let app = self.app_name(step)?;
                // Read from outside, only what is in front can be looked at.
                match step.on.as_deref().filter(|_| is_system(&app)) {
                    Some(on) => self.bring_person(on).await?,
                    None => self.look_at(&app).await?,
                }
                let sel = self.resolve_selector(sel)?;
                let tree = self.tree(&app).await?;
                let (texts, locale) = self.match_cx(&app);
                let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
                let shown =
                    !select::find(&tree, &sel, cx, false).map_err(|e| fail(ErrorCode::BadFlow, e.0))?.is_empty();
                if shown != want_shown {
                    return Ok(false);
                }
            }
        }
        if let Some(e) = &c.expression {
            if !self.vars.truthy(e).map_err(|e| fail(ErrorCode::ScriptError, e))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(crate) fn artifact(&mut self, path: &[usize], file: String, kind: ArtifactKind, bytes: Vec<u8>) {
        self.bus.emit(Event::Artifact {
            flow: self.index,
            step: Some(path.to_vec()),
            artifact: Artifact { path: file, kind, bytes: Arc::new(bytes) },
        });
    }

    /// A line in the step's log, from Rehearse itself.
    pub(crate) fn note(&mut self, path: &[usize], message: String) {
        self.bus.emit(Event::Log {
            flow: self.index,
            step: Some(path.to_vec()),
            app: None,
            level: rehearse_protocol::LogLevel::Info,
            message,
        });
    }

    async fn take_screenshot(&mut self, step: &Step, path: &[usize], file: &str) {
        let Ok(app) = self.app_name(step) else { return };
        let Ok(d) = self.driver(&app) else { return };
        if !d.can(Ability::Screenshot) {
            return;
        }
        if let Ok(png) = self.call(&app, CALL_LIMIT, d.screenshot()).await {
            self.artifact(path, file.to_string(), ArtifactKind::Screenshot, png);
        }
    }

    /// The failure bundle: the step, the error, the tree, the screen, the log.
    async fn write_bundle(&mut self, step: &Step, path: &[usize], f: &Failure) {
        let dir = format!("{}/failures/{}", self.slug, path_text(path));
        let step_json = serde_json::json!({
            "step": step.to_value().ok().and_then(|v| serde_json::to_value(v).ok()),
            "failure": f,
        });
        self.artifact(
            path,
            format!("{dir}/step.json"),
            ArtifactKind::Step,
            serde_json::to_vec_pretty(&step_json).unwrap_or_default(),
        );
        let log = self.step_logs.join("\n");
        self.artifact(path, format!("{dir}/log.txt"), ArtifactKind::Log, log.into_bytes());
        let Ok(app) = self.app_name(step) else { return };
        if !self.apps.contains_key(&app) {
            return;
        }
        // A crashed or hung app can't be asked: keep the last tree it gave.
        let alive = !matches!(f.code, ErrorCode::AppCrashed | ErrorCode::AppHung);
        let tree = if alive { self.tree(&app).await.ok() } else { None };
        let tree = tree.or_else(|| self.apps.get(&app).and_then(|a| a.last_tree.clone()));
        if let Some(t) = tree {
            self.artifact(
                path,
                format!("{dir}/tree.json"),
                ArtifactKind::Tree,
                serde_json::to_vec_pretty(&t).unwrap_or_default(),
            );
        }
        if alive {
            self.take_screenshot(step, path, &format!("{dir}/screen.png")).await;
        } else if !is_system(&app) {
            // The app can't be asked: the device shows what became of it (a
            // window that stopped answering, the system's dialog about it).
            let Ok(device) = self.device_of(&app) else { return };
            let pid = self.apps.get(&app).and_then(|a| a.running.pid());
            let Ok(Ok(outside)) = tokio::time::timeout(CALL_LIMIT, device.outside_of(pid)).await else { return };
            if let Ok(Ok(png)) = tokio::time::timeout(CALL_LIMIT * 2, outside.screenshot()).await {
                self.artifact(path, format!("{dir}/device.png"), ArtifactKind::Screenshot, png);
            }
        }
    }
}

/// How often a step that waits pings the apps, and how long an app may take to answer.
const PING_EVERY: Duration = Duration::from_secs(1);

impl FlowRun<'_> {
    /// The apps to watch while a step waits: running, connected, and not the device's own screens.
    fn watched(&self) -> Vec<(String, Arc<dyn Driver>)> {
        self.apps
            .iter()
            .filter(|(name, a)| !is_system(name) && a.stopped.is_none() && a.driver.is_connected())
            .map(|(name, a)| (name.clone(), a.driver.clone()))
            .collect()
    }
}

/// Pings each app once a second, for as long as it is polled; ends only when
/// one has hung (no answer in [`CALL_LIMIT`]) or its connection has gone.
async fn watch(apps: Vec<(String, Arc<dyn Driver>)>) -> Failure {
    loop {
        tokio::time::sleep(PING_EVERY).await;
        for (name, d) in &apps {
            match tokio::time::timeout(CALL_LIMIT, d.ping()).await {
                Err(_) => {
                    return fail(
                        ErrorCode::AppHung,
                        format!(
                            "app `{name}` stopped answering while the step waited: no reply in {}s",
                            CALL_LIMIT.as_secs()
                        ),
                    );
                }
                Ok(Err(e)) if !d.is_connected() => {
                    return fail(
                        ErrorCode::AppCrashed,
                        format!("app `{name}` went while the step waited: {}", e.message),
                    );
                }
                Ok(_) => {}
            }
        }
    }
}

impl FlowRun<'_> {
    /// Brings the step's app to the front when another one is there: on a
    /// phone only the app in front draws. A desktop's device does nothing.
    async fn bring_forward(&mut self, app: &str) -> Result<(), Failure> {
        if is_system(app) {
            return Ok(());
        }
        let Ok(device) = self.device_of(app) else { return Ok(()) };
        // Only the apps on this app's device take turns in front.
        let on_it = |k: &String| !is_system(k) && self.device_of(k).is_ok_and(|d| Arc::ptr_eq(&d, &device));
        let several = self.apps.keys().filter(|k| on_it(k)).count() > 1;
        let user = self.user_of(app);
        let there = self
            .front
            .get(&self.device_name_of(app))
            .is_some_and(|f| f.user == user && f.apps.get(&user).map(String::as_str) == Some(app));
        if !several || there {
            return Ok(());
        }
        let Some(spec) = self.specs.get(app).cloned() else { return Ok(()) };
        device
            .bring_forward(&spec)
            .await
            .map_err(|e| fail(ErrorCode::SetupFailed, format!("bringing app `{app}` forward: {e}")))?;
        self.now_in_front(app);
        Ok(())
    }

    /// Brings the person an app is run as to the front, when another has the device, and leaves what
    /// they see as it is: the app, or what the system shows over it.
    pub(crate) async fn bring_person(&mut self, app: &str) -> Result<(), Failure> {
        let (user, place) = (self.user_of(app), self.device_name_of(app));
        // Before anything started there is no one to bring: the app's start does.
        if self.front.get(&place).is_none_or(|f| f.user == user) {
            return Ok(());
        }
        let device = self.device_of(app)?;
        let Some(spec) = self.specs.get(app).cloned() else { return Ok(()) };
        device
            .bring_person(&spec)
            .await
            .map_err(|e| fail(ErrorCode::SetupFailed, format!("bringing the person app `{app}` is for: {e}")))?;
        if let Some(f) = self.front.get_mut(&place) {
            f.user = user;
        }
        Ok(())
    }

    /// Readies an app to be looked at. Its own driver sees it wherever it is; the outside
    /// driver sees what is in front, so the app is brought there.
    pub(crate) async fn look_at(&mut self, app: &str) -> Result<(), Failure> {
        match self.specs.get(app) {
            Some(s) if s.driver == rehearse_flow::AppDriver::Outside => self.bring_forward(app).await,
            _ => Ok(()),
        }
    }
}

/// Whether a step acts on what its person's screen shows, or starts something there, and is
/// not brought its app by the pipeline as the steps on an app's elements are.
fn on_their_screen(kind: &StepKind) -> bool {
    matches!(
        kind,
        StepKind::System(_)
            | StepKind::Launch(_)
            | StepKind::OpenLink(_)
            | StepKind::Kill(_)
            | StepKind::Back(_)
            | StepKind::Location(_)
            | StepKind::Travel(_)
            | StepKind::Orientation(_)
            | StepKind::DarkMode(_)
            | StepKind::AddMedia(_)
    )
}
