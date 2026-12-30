//! A flow, from its first line to the end that puts everything back.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use rehearse_flow::{AppSpec, Flow, SYSTEM};
use rehearse_ports::events::{Failure, FlowStatus};
use rehearse_ports::{Device, Driver, Event, Launch, Running};
use rehearse_protocol::{DriverEvent, ErrorCode, Tree};
use tokio::sync::broadcast;

use crate::Bus;
use crate::api::{Engine, FlowSource, RunOptions, now};
use crate::setup::{self, ReadyCheck, Started};
use crate::texts::Texts;
use crate::vars::{self, Vars};

/// An app in a running flow.
#[derive(Debug)]
pub(crate) struct AppRun {
    pub driver: Arc<dyn Driver>,
    pub running: Box<dyn Running>,
    pub events: broadcast::Receiver<DriverEvent>,
    pub texts: Option<Texts>,
    pub last_tree: Option<Tree>,
    /// Why it is not running, when a step stopped it: a step on it then says so.
    pub stopped: Option<String>,
}

/// What stands for a process behind `system:` steps: the device's own
/// screens, which never end and have nothing to stop.
#[derive(Debug)]
struct SystemScreens;

#[async_trait::async_trait]
impl Running for SystemScreens {
    fn pid(&self) -> Option<u32> {
        None
    }
    async fn exited(&self) -> Option<String> {
        None
    }
    async fn stop(&self) -> Result<(), rehearse_ports::DeviceError> {
        Ok(())
    }
}

/// A flow being run: what it has started, and what it knows.
pub(crate) struct FlowRun<'r> {
    pub engine: &'r Engine,
    pub opts: &'r RunOptions,
    pub bus: &'r mut Bus,
    pub index: usize,
    pub flow: &'r Flow,
    /// The flow's folder in the results: `01-the-till-sells`.
    pub slug: String,
    pub platform: String,
    pub apps: BTreeMap<String, AppRun>,
    pub vars: Vars,
    pub started: Vec<Started>,
    /// Driver events read while waiting, not yet reported.
    pub pending: Vec<(String, DriverEvent)>,
    /// What the apps printed during the step now running.
    pub step_logs: Vec<String>,
    /// An uncaught error in an app during the step now running.
    pub app_error: Option<String>,
    /// What the step under way touched was on a screen that didn't come to rest.
    pub moving: bool,
    /// Ports of this machine opened to each device, to close at the end.
    pub opened: Vec<(Arc<dyn Device>, Vec<u16>)>,
    /// In a session: its file choosers.
    pub choosers: crate::pipeline::Choosers,
    /// Variables a client keeps as secrets, beside the workspace's `secrets:`.
    pub kept: std::collections::BTreeSet<String>,
    /// The flow's apps, with the variables in where their builds are put in.
    pub specs: BTreeMap<String, AppSpec>,
    /// The arguments each app was first started with, before any step could change a variable.
    pub first_args: BTreeMap<String, Vec<String>>,
    /// The flow's own device (its first app's), once chosen.
    pub device: Option<Arc<dyn Device>>,
    /// Where each app runs, once chosen.
    pub placement: Option<Placement>,
    /// The flow's file, from the workspace's folder: pictures it keeps sit beside it.
    pub file: String,
    /// In a guide run: what its pictures must not show, and the one still to take.
    pub guide: crate::guide::State,
    /// The screen recordings running, for the flow's video.
    pub recordings: Vec<Box<dyn rehearse_ports::Recording>>,
    /// Each device's PIN, by its name in `devices:`.
    pub pins: BTreeMap<String, String>,
    /// In a session: the names the session gave elements (`e12`).
    pub refs: crate::view::Refs,
    /// The variables steps captured, by name, in order: a recorded step types `${name}` for their values.
    pub captured: Vec<String>,
    /// The steps files being run, outermost first, to refuse a loop.
    pub calling: Vec<String>,
    /// Permissions `permissions` steps answered, per app: a later `launch` keeps them.
    pub permissions: BTreeMap<String, BTreeMap<String, rehearse_flow::Permission>>,
    /// The HTTP client, made on the first `http` step.
    pub http: Option<reqwest::Client>,
    /// Accounts signed in this flow, by name.
    pub signed_in: BTreeMap<String, crate::steps::http::Auth>,
    /// What is in front on each device, by the device's name.
    pub front: BTreeMap<String, Front>,
    /// How often its devices' connections had dropped before it began.
    pub drops_before: u64,
}

/// What is in front on a device: the person, and for each person the app they see when they are.
#[derive(Debug, Clone, Default)]
pub struct Front {
    /// The app's `user:`; none for the device's first user.
    pub user: Option<String>,
    /// The app last brought to the front (or started), by its person.
    pub apps: BTreeMap<Option<String>, String>,
}

impl std::fmt::Debug for FlowRun<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlowRun").field("index", &self.index).field("slug", &self.slug).finish()
    }
}

pub(crate) fn slug(index: usize, name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    format!("{index:02}-{}", s.trim_end_matches('-'))
}

pub(crate) fn fail(code: ErrorCode, message: impl Into<String>) -> Failure {
    Failure::new(code, message)
}

fn status_of(f: &Failure) -> FlowStatus {
    match f.code {
        ErrorCode::AppCrashed => FlowStatus::Crashed,
        ErrorCode::AppHung => FlowStatus::Hung,
        _ => FlowStatus::Failed,
    }
}

/// How a try of a flow ended.
pub(crate) struct Ended {
    pub status: FlowStatus,
    /// Its device's connection dropped while it ran, and that is why it failed.
    pub cut_off: bool,
}

/// Said of a failure that came as the device's connection dropped.
const DROPPED: &str = "the connection to the device dropped while the flow ran";

/// Whether a lost connection can be why: the app or its device was not reached. What a flow found
/// on a screen it did see, or in a file, is no matter of the connection.
fn is_unreached(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::AppCrashed
            | ErrorCode::AppHung
            | ErrorCode::NotConnected
            | ErrorCode::SetupFailed
            | ErrorCode::Internal
    )
}

pub(crate) async fn run_flow(
    engine: &Engine,
    opts: &RunOptions,
    bus: &mut Bus,
    index: usize,
    source: &FlowSource,
    attempt: u32,
) -> Ended {
    let started = Instant::now();
    let flow = &source.flow;
    bus.emit(Event::FlowStarted {
        flow: index,
        name: flow.name.clone(),
        file: source.file.clone(),
        time: now(),
        properties: flow.properties.clone(),
        attempt,
    });

    let mut run = FlowRun::new(engine, opts, bus, index, flow);
    if attempt > 1 {
        // Each try's pictures and failure bundle of its own: `01-sign-in-try2`.
        run.slug = format!("{}-try{attempt}", run.slug);
    }

    let prepared = match opts.cancel.clone() {
        Some(mut rx) => tokio::select! {
            biased;
            _ = rx.wait_for(|c| *c) => Err(fail(ErrorCode::Internal, "the run was stopped")),
            r = run.prepare(&source.file) => r,
        },
        None => run.prepare(&source.file).await,
    };
    let (status, mut failure) = match prepared {
        Err(f) => (FlowStatus::Error, Some(f)),
        Ok(()) => {
            run.guide_start();
            let steps = run.run_steps(&flow.steps, Vec::new()).await;
            let mut status = match &steps {
                Ok(()) => FlowStatus::Passed,
                Err(f) => status_of(f),
            };
            let mut failure = steps.err();
            if status == FlowStatus::Passed {
                run.guide_end();
            }
            if !flow.teardown.is_empty() && !opts.cancelled() {
                // Teardown runs pass or fail; it is numbered after the steps.
                let teardown = run.run_steps_from(&flow.teardown, Vec::new(), flow.steps.len()).await;
                if let (Err(f), FlowStatus::Passed) = (teardown, status) {
                    status = status_of(&f);
                    failure = Some(f);
                }
            }
            (status, failure)
        }
    };
    run.finish().await;
    // Asked again now that the apps are stopped: a drop may show only in the commands that did it.
    let cut_off = failure.as_mut().is_some_and(|f| run.say_if_cut_off(f));
    run.bus.emit(Event::FlowFinished {
        flow: index,
        status,
        duration_ms: started.elapsed().as_millis() as u64,
        failure,
    });
    Ended { status, cut_off }
}

impl<'r> FlowRun<'r> {
    pub(crate) fn new(
        engine: &'r Engine,
        opts: &'r RunOptions,
        bus: &'r mut Bus,
        index: usize,
        flow: &'r Flow,
    ) -> Self {
        let mut vars = Vars::new(opts.env.clone());
        vars.limit = opts.workspace.timeouts.script.0;
        vars.root = Some(std::sync::Arc::new(opts.base.clone()));
        if !opts.allow_commands {
            // Over MCP a script's requests reach only the hosts the files name.
            vars.hosts = Some(std::sync::Arc::new(named_hosts(opts, flow)));
        }
        FlowRun {
            engine,
            opts,
            bus,
            index,
            flow,
            slug: slug(index, &flow.name),
            platform: String::new(),
            opened: Vec::new(),
            kept: Default::default(),
            specs: BTreeMap::new(),
            first_args: BTreeMap::new(),
            device: None,
            placement: None,
            file: String::new(),
            recordings: Vec::new(),
            guide: crate::guide::State::default(),
            pins: BTreeMap::new(),
            apps: BTreeMap::new(),
            vars,
            started: Vec::new(),
            pending: Vec::new(),
            step_logs: Vec::new(),
            app_error: None,
            moving: false,
            choosers: crate::pipeline::Choosers::default(),
            refs: crate::view::Refs::default(),
            captured: Vec::new(),
            calling: Vec::new(),
            permissions: BTreeMap::new(),
            http: None,
            signed_in: BTreeMap::new(),
            front: BTreeMap::new(),
            drops_before: 0,
        }
    }
}

impl FlowRun<'_> {
    /// Everything before the first step: variables, the devices, setup, the apps.
    pub(crate) async fn prepare(&mut self, file: &str) -> Result<(), Failure> {
        self.file = file.to_string();
        self.set_variables(file)?;
        self.resolve_apps()?;
        let placement = self.place()?;
        self.drops_before = placement.distinct().iter().map(|d| d.drops()).sum();
        // The flow's own device: its first app's, which `${rehearse.platform}` names.
        let first = self.flow.all_apps().into_keys().next().unwrap_or_default();
        let device = placement
            .of(&first)
            .or_else(|| placement.devices.values().next())
            .cloned()
            .ok_or_else(|| fail(ErrorCode::Internal, "no device was placed"))?;
        self.platform = device.platform().to_string();
        self.vars.set_given("platform", &self.platform);
        if let Some(on) = device.dark_mode().await {
            self.vars.set_given("darkMode", if on { "true" } else { "false" });
        }
        self.device = Some(device);
        self.placement = Some(placement);
        self.prepare_devices().await?;
        self.run_setup().await?;
        self.open_ports().await?;
        self.close_left_alerts().await;
        self.launch_apps().await?;
        if self.flow.video || self.opts.video {
            self.start_video().await;
        }
        Ok(())
    }

    /// Whether the flow failed for its device's connection, which dropped while it ran; the failure then says so.
    pub(crate) fn say_if_cut_off(&self, f: &mut Failure) -> bool {
        let drops: u64 = self.placement.iter().flat_map(Placement::distinct).map(|d| d.drops()).sum();
        let cut_off = is_unreached(f.code) && drops > self.drops_before;
        if cut_off && !f.message.contains(DROPPED) {
            f.message.push_str(&format!("; {DROPPED}"));
        }
        cut_off
    }

    /// Readies each device as the flow's `devices:` says: its screen lock.
    async fn prepare_devices(&mut self) -> Result<(), Failure> {
        // The people first: a device's lock is then each one's.
        if let Some(p) = &self.placement {
            for (place, device) in &p.devices {
                let mut names: Vec<String> =
                    p.apps.iter().filter(|(_, d)| *d == place).filter_map(|(a, _)| self.user_of(a)).collect();
                names.sort();
                names.dedup();
                if !names.is_empty() {
                    device.prepare_users(&names).await.map_err(|e| fail(ErrorCode::SetupFailed, e.0))?;
                }
            }
        }
        for (name, spec) in &self.flow.devices {
            let Some(device) = self.named_device(name) else { continue };
            if let Some(pin) = &spec.pin {
                self.bus.add_secret(pin);
                self.pins.insert(name.clone(), pin.clone());
            }
            device
                .prepare(spec)
                .await
                .map_err(|e| fail(ErrorCode::SetupFailed, format!("preparing device `{name}`: {e}")))?;
        }
        Ok(())
    }

    /// Closes what earlier flows left open over the screen, where this one will look at it from outside.
    async fn close_left_alerts(&self) {
        let outside = self.specs.values().any(|s| s.driver == rehearse_flow::AppDriver::Outside);
        let mut files = BTreeSet::new();
        if !outside
            && !self.sees_system(&self.flow.steps, &mut files)
            && !self.sees_system(&self.flow.teardown, &mut files)
        {
            return;
        }
        for device in self.placement.iter().flat_map(Placement::distinct) {
            device.close_left_alerts().await;
        }
    }

    /// Whether any of these steps is a `system:` one, in the files they call too.
    fn sees_system(&self, steps: &[rehearse_flow::Step], files: &mut BTreeSet<String>) -> bool {
        let here = |s: &rehearse_flow::Step| matches!(s.kind, rehearse_flow::StepKind::System(_));
        steps.iter().any(|s| here(s) || self.sees_system(s.kind.inner_steps(), files))
            || rehearse_flow::steps::files_called(steps).into_iter().any(|f| {
                // One that can't be read fails at its own step.
                files.insert(f.clone())
                    && self.load_steps(&f).is_ok_and(|called| self.sees_system(&called.steps, files))
            })
    }

    /// A device by its name in `devices:`: the one apps naming it run on; for a
    /// name no app gives, the flow's own device.
    fn named_device(&self, name: &str) -> Option<Arc<dyn Device>> {
        self.placement.as_ref().and_then(|p| p.devices.get(name)).cloned().or_else(|| self.device.clone())
    }

    /// The flow's own device.
    pub(crate) fn device(&self) -> Result<Arc<dyn Device>, Failure> {
        self.device.clone().ok_or_else(|| fail(ErrorCode::Internal, "the flow has no device yet"))
    }

    /// An app's device.
    pub(crate) fn device_of(&self, app: &str) -> Result<Arc<dyn Device>, Failure> {
        match self.placement.as_ref().and_then(|p| p.of(app)) {
            Some(d) => Ok(d.clone()),
            None => self.device(),
        }
    }

    /// The name of an app's device in `devices:` (`""` when it names none).
    pub(crate) fn device_name_of(&self, app: &str) -> String {
        self.placement.as_ref().and_then(|p| p.apps.get(app)).cloned().unwrap_or_default()
    }

    /// The PIN of the device an app runs on (the flow's own when no app is named).
    pub(crate) fn pin_for(&self, app: Option<&str>) -> Option<String> {
        match app.map(|a| self.device_name_of(a)) {
            Some(name) if !name.is_empty() => self.pins.get(&name).cloned(),
            // An app naming no device is on the flow's own, which an entry no
            // app names stands for: its PIN, when exactly one such entry has one.
            Some(_) => {
                let named: Vec<&String> = self.placement.iter().flat_map(|p| p.apps.values()).collect();
                let mut unnamed = self.pins.iter().filter(|(n, _)| !named.contains(n));
                match (unnamed.next(), unnamed.next()) {
                    (Some((_, pin)), None) => Some(pin.clone()),
                    _ => None,
                }
            }
            // One device: the one PIN the flow declares, whatever it named the device.
            None if self.pins.len() == 1 => self.pins.values().next().cloned(),
            None => None,
        }
    }

    /// What a `system:` step goes to: `system`, the flow's own device's screens;
    /// `system:<name>` another device's, when its `on:` names an app there.
    /// With no `on:` in a flow on several devices, it asks rather than guess.
    pub(crate) fn system_for(&self, on: Option<&str>) -> Result<String, Failure> {
        let Some(app) = on.filter(|a| !is_system(a)) else {
            if self.placement.as_ref().is_some_and(|p| p.distinct().len() > 1) {
                return Err(fail(
                    ErrorCode::BadFlow,
                    "this flow's apps are on several devices, so a `system:` step needs `on:` naming an app on the one it is for",
                ));
            }
            return Ok(SYSTEM.to_string());
        };
        let theirs = self.device_of(app)?;
        let ours = self.device()?;
        Ok(if Arc::ptr_eq(&theirs, &ours) {
            SYSTEM.to_string()
        } else {
            format!("{SYSTEM}:{}", self.device_name_of(app))
        })
    }

    /// Makes a device's outside driver ready for `system:` steps, as the app
    /// named `system` (or `system:<device>`), the first time a step needs it.
    pub(crate) async fn ensure_system(&mut self, key: &str) -> Result<(), Failure> {
        if self.apps.contains_key(key) {
            return Ok(());
        }
        let device = match key.strip_prefix(&format!("{SYSTEM}:")) {
            Some(name) => {
                self.named_device(name).ok_or_else(|| fail(ErrorCode::BadFlow, format!("no device `{name}`")))?
            }
            None => self.device()?,
        };
        let driver = device.system_driver().await.map_err(|e| fail(ErrorCode::Unsupported, e.0))?;
        let events = driver.events();
        self.apps.insert(
            key.to_string(),
            AppRun { driver, running: Box::new(SystemScreens), events, texts: None, last_tree: None, stopped: None },
        );
        Ok(())
    }

    /// The ports the flow names under `reverse:`, and those its setup waits on,
    /// opened to the device so its apps reach them as their own `localhost`.
    async fn open_ports(&mut self) -> Result<(), Failure> {
        let ws = &self.opts.workspace;
        let mut ports: Vec<u16> = ws.reverse.iter().chain(&self.flow.reverse).copied().collect();
        ports.extend(ws.setup.iter().chain(&self.flow.setup).filter_map(|s| s.ready.as_ref().and_then(|r| r.port)));
        ports.sort_unstable();
        ports.dedup();
        if ports.is_empty() {
            return Ok(());
        }
        let devices = self.placement.as_ref().map(Placement::distinct).unwrap_or_default();
        for device in devices {
            device
                .open_ports(&ports)
                .await
                .map_err(|e| fail(ErrorCode::SetupFailed, format!("opening ports {ports:?} to the device: {e}")))?;
            self.opened.push((device, ports.clone()));
        }
        Ok(())
    }

    fn set_variables(&mut self, file: &str) -> Result<(), Failure> {
        let bad = |e: String| fail(ErrorCode::ScriptError, e);
        if !self.opts.allow_commands && !self.opts.flow_is_a_file {
            if let Some(name) = self.flow.vars.keys().find(|k| used_by(&self.opts.workspace, k)) {
                return Err(fail(
                    ErrorCode::Unsupported,
                    format!(
                        "this flow sets `{name}`, which rehearse.yaml uses: a flow written in a call may add variables \
                         of its own, but not change what the workspace's apps and setup are made of. Give it another \
                         name, or save the flow as a file, or start `rehearse mcp` with --allow-commands"
                    ),
                ));
            }
        }
        self.vars.set_given("flow", file);
        self.vars.seed = vars::flow_seed(self.opts.seed, file);
        if let Some(n) = self.opts.shard {
            self.vars.set_given("shard", &n.to_string());
        }
        if let Some(l) = &self.opts.locale {
            self.vars.set_given("locale", l);
        }
        // Empty with none, so a flow can ask in any workspace.
        self.vars.set_given("environment", self.opts.workspace.chosen.as_ref().map_or("", |c| c.name.as_str()));
        let ws = &self.opts.workspace;
        // What the run was given wins, and stands in for what a file's value would be made of: one
        // written `${env.NAME}` needs no such variable then.
        let given = &self.opts.vars;
        for (k, v) in given {
            self.vars.set(k, serde_json::Value::String(v.clone()));
        }
        for (k, v) in ws.vars.iter().chain(self.flow.vars.iter()).filter(|(k, _)| !given.contains_key(*k)) {
            let value = match v {
                serde_yaml_ng::Value::String(s) => {
                    serde_json::Value::String(self.vars.resolve(&rehearse_flow::Text(s.clone())).map_err(bad)?)
                }
                other => vars::from_yaml(other),
            };
            self.vars.set(k, value);
        }
        for s in &ws.secrets {
            let value = match s.strip_prefix("env.") {
                Some(name) => self.opts.env.get(name).cloned().flatten(),
                None => self.vars.get(s).map(vars::to_text),
            };
            if let Some(v) = value {
                self.bus.add_secret(&v);
            }
        }
        Ok(())
    }

    /// Where each app's build is, in this run's environment.
    fn resolve_apps(&mut self) -> Result<(), Failure> {
        for (name, spec) in self.flow.all_apps() {
            let here = spec
                .resolved(|s| self.vars.resolve(&rehearse_flow::Text(s.to_string())))
                .map_err(|e| fail(ErrorCode::ScriptError, format!("app `{name}`: {e}")))?;
            self.specs.insert(name, here);
        }
        Ok(())
    }

    /// Sets a variable a step captured; a secret's value is masked from now on.
    pub fn capture(&mut self, name: &str, value: serde_json::Value) {
        if !self.captured.iter().any(|c| c == name) {
            self.captured.push(name.to_string());
        }
        if self.kept.contains(name) || self.opts.workspace.secrets.iter().any(|s| s == name) {
            self.bus.add_secret(&vars::to_text(&value));
        }
        self.vars.set(name, value);
    }

    fn place(&self) -> Result<Placement, Failure> {
        place_apps(&self.engine.devices, self.flow, self.opts.platform.as_deref(), &self.opts.devices).map_err(|e| {
            match e {
                Choice::Ambiguous(m) => fail(ErrorCode::BadFlow, m),
                Choice::Nothing(m) => fail(ErrorCode::SetupFailed, m),
            }
        })
    }

    pub(crate) fn resolve_all(&self, list: &[rehearse_flow::Text]) -> Result<Vec<String>, Failure> {
        list.iter().map(|t| self.vars.resolve(t).map_err(|e| fail(ErrorCode::ScriptError, e))).collect()
    }

    pub fn command_list(&self, cmd: &rehearse_flow::Command) -> Result<Vec<String>, Failure> {
        let list = cmd.for_this_os().ok_or_else(|| {
            fail(
                ErrorCode::BadFlow,
                format!("this command has no form for {}", if cfg!(windows) { "windows" } else { "unix" }),
            )
        })?;
        self.resolve_all(list)
    }

    async fn run_setup(&mut self) -> Result<(), Failure> {
        let ws = &self.opts.workspace;
        // The workspace's setup first, then the flow's own.
        for (i, entry) in ws.setup.iter().chain(&self.flow.setup).enumerate() {
            let cmd = match (&entry.run, &entry.start) {
                (Some(c), _) | (None, Some(c)) => self.command_list(c)?,
                (None, None) => continue,
            };
            let cwd = self.opts.base.join(entry.cwd.as_deref().unwrap_or("."));
            self.bus.emit(Event::SetupStarted { flow: self.index, entry: i + 1, command: cmd.clone() });
            let result = if entry.run.is_some() {
                setup::run_to_end(&cmd, &cwd, ws.timeouts.command.0).await.map(|_| ())
            } else {
                let ready = match &entry.ready {
                    Some(r) => ReadyCheck {
                        http: r
                            .http
                            .as_ref()
                            .map(|h| self.vars.resolve(h))
                            .transpose()
                            .map_err(|e| fail(ErrorCode::ScriptError, e))?,
                        port: r.port,
                        line: r
                            .line
                            .as_ref()
                            .map(|l| self.vars.resolve(l))
                            .transpose()
                            .map_err(|e| fail(ErrorCode::ScriptError, e))?,
                    },
                    None => ReadyCheck::default(),
                };
                let timeout = entry.ready.as_ref().and_then(|r| r.timeout).unwrap_or(ws.timeouts.ready).0;
                setup::start(&cmd, &cwd, &ready, timeout).await.map(|s| self.started.push(s))
            };
            let failure = result.err().map(|e| fail(ErrorCode::SetupFailed, format!("setup entry {}: {e}", i + 1)));
            self.bus.emit(Event::SetupFinished { flow: self.index, entry: i + 1, failure: failure.clone() });
            if let Some(f) = failure {
                return Err(f);
            }
        }
        Ok(())
    }

    async fn launch_apps(&mut self) -> Result<(), Failure> {
        // One person's apps after another's, so a device changes hands once for each.
        let mut specs: Vec<(String, AppSpec)> = self.specs.clone().into_iter().collect();
        specs.sort_by(|(_, a), (_, b)| a.user.cmp(&b.user));
        for (name, spec) in specs {
            let args = self.resolve_all(&spec.args)?;
            self.first_args.insert(name.clone(), args.clone());
            let device = self.device_of(&name)?;
            self.launch_one(&device, &name, &spec, !spec.keep_state, args, None).await?;
        }
        Ok(())
    }

    /// Starts one app (its data cleared first when `clear`) and waits for its
    /// driver to dial in; it then stands in `apps` under its name.
    pub(crate) async fn launch_one(
        &mut self,
        device: &Arc<dyn Device>,
        name: &str,
        spec: &AppSpec,
        clear: bool,
        args: Vec<String>,
        link: Option<String>,
    ) -> Result<(), Failure> {
        self.vars.set_given("app", name);
        let texts = match &spec.texts {
            Some(p) => Some(
                Texts::load(p, &self.opts.base).map_err(|e| fail(ErrorCode::BadFlow, format!("app `{name}`: {e}")))?,
            ),
            None => None,
        };
        if clear {
            device
                .clear_state(spec, &self.opts.base)
                .await
                .map_err(|e| fail(ErrorCode::SetupFailed, format!("app `{name}`: clearing its data: {e}")))?;
        }
        let launch = Launch {
            name: name.to_string(),
            endpoint: self.engine.hub.endpoint(),
            args,
            base: self.opts.base.clone(),
            locale: self.opts.locale.clone(),
            link,
        };
        self.engine.hub.forget(name).await;
        self.refs.forget(name);
        let running = device.launch(spec, &launch).await.map_err(|e| {
            // A device's own words for a failure may repeat the command, with the run's token in it.
            let e = without_token(&e.0, &launch.endpoint.token);
            fail(ErrorCode::SetupFailed, format!("app `{name}` could not start: {e}"))
        })?;
        let given = running.driver();
        let outside = given.is_some();
        let driver = match given {
            Some(d) => Ok(d),
            None => self.wait_for_driver(name, running.as_ref(), self.opts.workspace.timeouts.launch.0).await,
        };
        let driver = match driver {
            Ok(d) => d,
            Err(f) => {
                let f = self.with_last_words(f, name, running.as_ref(), &launch.endpoint.token).await;
                let _ = running.stop().await;
                return Err(f);
            }
        };
        // An app with its own driver, on a phone or in a browser: what its platform views show joins its tree.
        let driver: Arc<dyn Driver> = if !outside && matches!(device.platform(), "android" | "ios" | "web") {
            Arc::new(crate::joined::Joined::new(driver, device.clone(), running.pid()))
        } else {
            driver
        };
        let hello = driver.hello().clone();
        self.bus.emit(Event::AppConnected {
            flow: self.index,
            app: name.to_string(),
            driver: hello.driver.clone(),
            driver_version: hello.version.clone(),
            platform: hello.platform.clone(),
            locale: hello.locale.clone(),
        });
        let events = driver.events();
        self.apps.insert(name.to_string(), AppRun { driver, running, events, texts, last_tree: None, stopped: None });
        // What started last is in front, on its device.
        self.now_in_front(name);
        Ok(())
    }

    /// The failure of an app that never connected, with the last of what it said: the only clue there is.
    /// The whole of it goes in the log. The run's token, which a page has in its address, is left out,
    /// and what a web address holds after its `?`; secrets first, while they are still whole.
    /// Its words stay apart from the message, each on one line, so neither passes for the other.
    async fn with_last_words(&mut self, mut f: Failure, name: &str, app: &dyn Running, token: &str) -> Failure {
        const LIMIT: Duration = Duration::from_secs(10);
        const SHOWN: usize = 8;
        let said = tokio::time::timeout(LIMIT, app.last_words()).await.unwrap_or_default();
        let said: Vec<String> = (said.iter())
            .map(|l| without_token(l, token))
            .map(|l| crate::view::bare_addresses(&self.bus.mask_text(l.trim_end())))
            .filter(|l| !l.is_empty())
            .collect();
        let one_line = |l: &String| crate::view::cut(&l.split_whitespace().collect::<Vec<_>>().join(" "), 300);
        f.said = said[said.len().saturating_sub(SHOWN)..].iter().map(one_line).collect();
        for message in said {
            let level = rehearse_protocol::LogLevel::Info;
            self.pending.push((name.to_string(), DriverEvent::Log { level, message }));
        }
        f
    }

    /// Notes that an app is in front on its device, and its person with it.
    pub(crate) fn now_in_front(&mut self, app: &str) {
        let user = self.user_of(app);
        let front = self.front.entry(self.device_name_of(app)).or_default();
        front.user = user.clone();
        front.apps.insert(user, app.to_string());
    }

    /// The person an app is run as, by name; none for the device's first user.
    pub(crate) fn user_of(&self, app: &str) -> Option<String> {
        self.specs.get(app).and_then(|s| s.user.clone())
    }

    /// Waits for an app's driver to dial in, noticing if the app ends first.
    async fn wait_for_driver(
        &self,
        name: &str,
        running: &dyn Running,
        timeout: Duration,
    ) -> Result<Arc<dyn Driver>, Failure> {
        let hub = self.engine.hub.clone();
        let wait = hub.wait_for(name, timeout);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                r = &mut wait => {
                    return r.map_err(|e| if e.code != ErrorCode::NotConnected { fail(ErrorCode::NotConnected, e.message) } else { fail(ErrorCode::NotConnected, format!(
                        "app `{name}` started but did not connect within {}s: is this the build whose entry is main_rehearse.dart?",
                        timeout.as_secs()
                    )) });
                }
                () = tokio::time::sleep(Duration::from_millis(200)) => {
                    if let Some(how) = running.exited().await {
                        return Err(fail(ErrorCode::AppCrashed, format!("app `{name}` ended before it connected ({how})")));
                    }
                }
            }
        }
    }

    /// The end, however the flow ended: apps stop, then what setup started.
    pub(crate) async fn finish(&mut self) {
        self.report_events(None);
        self.finish_video().await;
        let apps = std::mem::take(&mut self.apps);
        for (name, app) in apps.into_iter().rev() {
            let _ = app.running.stop().await;
            self.engine.hub.forget(&name).await;
        }
        while let Some(mut s) = self.started.pop() {
            s.stop().await;
        }
        for (device, ports) in std::mem::take(&mut self.opened) {
            device.close_ports(&ports).await;
        }
        let devices = match &self.placement {
            Some(p) => p.distinct(),
            None => self.device.iter().cloned().collect(),
        };
        for device in devices {
            device.restore().await;
        }
    }

    /// Reports what the apps said since the last time: logs and errors.
    pub fn report_events(&mut self, step: Option<&[usize]>) -> Vec<String> {
        let mut events = std::mem::take(&mut self.pending);
        for (name, app) in &self.apps {
            for line in app.running.take_output() {
                events
                    .push((name.clone(), DriverEvent::Log { level: rehearse_protocol::LogLevel::Info, message: line }));
            }
        }
        for (name, app) in &mut self.apps {
            loop {
                match app.events.try_recv() {
                    Ok(e) => events.push((name.clone(), e)),
                    Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
        let mut lines = Vec::new();
        for (app, e) in events {
            let (level, message) = match e {
                DriverEvent::Log { level, message } => (level, message),
                DriverEvent::Error { message, stack } => {
                    self.app_error = Some(message.clone());
                    let full = match stack {
                        Some(s) => format!("{message}\n{s}"),
                        None => message,
                    };
                    (rehearse_protocol::LogLevel::Error, full)
                }
                DriverEvent::Changed | DriverEvent::Lifecycle { .. } => continue,
            };
            lines.push(format!("[{app}] {message}"));
            self.bus.emit(Event::Log {
                flow: self.index,
                step: step.map(<[usize]>::to_vec),
                app: Some(app),
                level,
                message,
            });
        }
        lines
    }
}

/// Why no device was chosen for a flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Devices of more than one platform could run it, and none was chosen:
    /// the person must say which (`--platform`, or `platform:` in the workspace).
    Ambiguous(String),
    /// Nothing here can run it.
    Nothing(String),
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Choice::Ambiguous(m) | Choice::Nothing(m) => f.write_str(m),
        }
    }
}

/// Those of some devices left for apps whose device nobody named: where a variable names one of its
/// kind (`ANDROID_SERIAL`, `REHEARSE_SIMULATOR`), that one alone.
fn unnamed(d: &Arc<dyn Device>) -> bool {
    d.is_chosen() != Some(false)
}

/// Said when a variable names none of the devices that would do: that it does, and what they are.
fn passed_over(fits: impl Iterator<Item = Arc<dyn Device>>) -> String {
    let left: Vec<Arc<dyn Device>> = fits.filter(|d| !unnamed(d)).collect();
    let Some(variable) = left.first().and_then(|d| d.chosen_by()) else { return String::new() };
    let serials: Vec<&str> = left.iter().filter_map(|d| d.serial()).collect();
    format!("; {variable} names none of those attached that can: {}", serials.join(", "))
}

/// The device a flow runs on: one that can run all its apps, on the platform
/// asked for. With none asked for, the platform must be the only one that fits;
/// the run never guesses between, say, this desktop and an attached phone, nor
/// between two phones.
pub fn choose_device(
    devices: &[Arc<dyn Device>],
    flow: &rehearse_flow::Flow,
    asked: Option<&str>,
) -> Result<Arc<dyn Device>, Choice> {
    let apps = flow.all_apps();
    let able =
        || devices.iter().filter(|d| asked.is_none_or(|p| p == d.platform()) && apps.values().all(|a| d.can_run(a)));
    let fits: Vec<&Arc<dyn Device>> = able().filter(|d| unnamed(d)).collect();
    let mut platforms: Vec<&str> = fits.iter().map(|d| d.platform()).collect();
    platforms.dedup();
    // Several phones or simulators of one platform: one of them may be a person's own.
    let serials: Vec<&str> = fits.iter().filter_map(|d| d.serial()).collect();
    match (fits.first(), platforms.len()) {
        (Some(d), 1) if serials.len() > 1 => Err(Choice::Ambiguous(format!(
            "this flow can run on any of {}: {}, or name a device under the flow's `devices:` and give \
             --device NAME=SERIAL",
            serials.join(", "),
            match d.chosen_by() {
                Some(variable) => format!("set {variable} to one of them"),
                None => "leave only one attached".into(),
            }
        ))),
        (Some(d), 1) => Ok((*d).clone()),
        (Some(_), _) => Err(Choice::Ambiguous(format!(
            "this flow can run on {} here: choose one with --platform, or with `platform:` in {}",
            platforms.join(" and "),
            rehearse_flow::Workspace::FILE
        ))),
        (None, _) => {
            let offered: Vec<&str> = devices.iter().map(|d| d.platform()).collect();
            let wanted: Vec<String> =
                apps.iter().map(|(n, a)| format!("`{n}` has builds for {}", a.platforms().join(", "))).collect();
            let asked = asked.map(|p| format!(" on {p}")).unwrap_or_default();
            Err(Choice::Nothing(format!(
                "nothing here can run this flow{asked}: {}; this machine offers {}{}",
                wanted.join("; "),
                if offered.is_empty() { "no device".into() } else { offered.join(", ") },
                passed_over(able().cloned())
            )))
        }
    }
}

/// Where a flow's apps run.
#[derive(Debug, Clone)]
pub struct Placement {
    /// The devices, by their names in the flow; apps that name none are under `""`.
    pub devices: BTreeMap<String, Arc<dyn Device>>,
    /// Each app's device, by the device's name.
    pub apps: BTreeMap<String, String>,
}

impl Placement {
    /// An app's device.
    pub fn of(&self, app: &str) -> Option<&Arc<dyn Device>> {
        self.apps.get(app).and_then(|d| self.devices.get(d))
    }

    /// Each device once, however many names it goes by.
    pub fn distinct(&self) -> Vec<Arc<dyn Device>> {
        let mut out: Vec<Arc<dyn Device>> = Vec::new();
        for d in self.devices.values() {
            if !out.iter().any(|o| Arc::ptr_eq(o, d)) {
                out.push(d.clone());
            }
        }
        out
    }
}

fn without_token(text: &str, token: &str) -> String {
    if token.is_empty() { text.to_string() } else { text.replace(token, crate::bus::MASK) }
}

/// Where each of a flow's apps runs. Apps grouped by the device they name
/// (`device: phone`); each group on one device: of the platform its
/// `devices:` entry gives (else `--platform`'s), with the serial `--device`
/// gives, that can run every app in it. A flow that names no devices runs as
/// [`choose_device`] says. Never a guess: when several devices could be one,
/// the run stops and asks.
pub fn place_apps(
    devices: &[Arc<dyn Device>],
    flow: &rehearse_flow::Flow,
    asked: Option<&str>,
    serials: &BTreeMap<String, String>,
) -> Result<Placement, Choice> {
    let apps = flow.all_apps();
    let mut groups: BTreeMap<String, Vec<(String, &AppSpec)>> = BTreeMap::new();
    for (name, spec) in &apps {
        groups.entry(spec.device.clone().unwrap_or_default()).or_default().push((name.clone(), *spec));
    }
    let placed_by_name = |devices: BTreeMap<String, Arc<dyn Device>>| {
        let apps = groups.iter().flat_map(|(d, members)| members.iter().map(|(a, _)| (a.clone(), d.clone()))).collect();
        Placement { devices, apps }
    };
    // One device, nothing said of where: as it always was.
    if groups.len() == 1 {
        let name = groups.keys().next().cloned().unwrap_or_default();
        let platform = flow.devices.get(&name).and_then(|s| s.platform.as_deref());
        if platform.is_none() && !serials.contains_key(&name) {
            let d = choose_device(devices, flow, asked)?;
            return Ok(placed_by_name(BTreeMap::from([(name, d)])));
        }
    }
    let mut chosen = BTreeMap::new();
    for (name, members) in &groups {
        let shown =
            if name.is_empty() { "the apps that name no device".to_string() } else { format!("device `{name}`") };
        let platform = flow.devices.get(name).and_then(|s| s.platform.as_deref()).or(asked);
        let serial = serials.get(name);
        let able = || {
            devices
                .iter()
                .filter(|d| platform.is_none_or(|p| p == d.platform()))
                .filter(|d| serial.is_none_or(|s| d.serial() == Some(s.as_str())))
                .filter(|d| members.iter().all(|(_, a)| d.can_run(a)))
        };
        let fits: Vec<&Arc<dyn Device>> = able().filter(|d| serial.is_some() || unnamed(d)).collect();
        let mut platforms: Vec<&str> = fits.iter().map(|d| d.platform()).collect();
        platforms.dedup();
        match fits.as_slice() {
            [one] => {
                chosen.insert(name.clone(), (*one).clone());
            }
            [] => {
                let names: Vec<&str> = members.iter().map(|(a, _)| a.as_str()).collect();
                let on = platform.map(|p| format!(" on {p}")).unwrap_or_default();
                let serial = serial.map(|s| format!(" with the serial {s}")).unwrap_or_default();
                return Err(Choice::Nothing(format!(
                    "nothing here{on}{serial} can be {shown}, for {}{}",
                    names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", "),
                    passed_over(able().cloned())
                )));
            }
            _ if platforms.len() > 1 => {
                return Err(Choice::Ambiguous(format!(
                    "{shown} could be on {}: say which with `platform:` under its name in `devices:`, or --platform",
                    platforms.join(" and ")
                )));
            }
            many => {
                // Several of one platform: this machine is one device, so only phones get here.
                let serials: Vec<&str> = many.iter().filter_map(|d| d.serial()).collect();
                if serials.len() < 2 {
                    chosen.insert(name.clone(), many[0].clone());
                    continue;
                }
                return Err(Choice::Ambiguous(format!(
                    "{shown} could be any of {}: choose with --device {}=SERIAL",
                    serials.join(", "),
                    if name.is_empty() { "NAME" } else { name }
                )));
            }
        }
    }
    Ok(placed_by_name(chosen))
}

/// The hosts the workspace's and the flow's files name, in `vars:` and `accounts:`.
/// A flow that is no file (an agent wrote it in a call) names none: only the workspace's count.
pub(crate) fn named_hosts(opts: &RunOptions, flow: &Flow) -> Vec<String> {
    let ws = &opts.workspace;
    let own = opts.flow_is_a_file;
    let mut named = Vec::new();
    for v in ws.vars.values().chain(flow.vars.values().filter(|_| own)) {
        if let serde_yaml_ng::Value::String(s) = v {
            named.push(s.clone());
        }
    }
    for a in ws.accounts.values().chain(flow.accounts.values().filter(|_| own)) {
        named.push(a.url.0.clone());
    }
    named
}

/// Whether the workspace's own text holds a name as a word: as a variable it sets, or anywhere a
/// `${…}` of its apps, its setup or its accounts could read it. Wider than need be, on purpose: no
/// script is read to tell.
fn used_by(ws: &rehearse_flow::Workspace, name: &str) -> bool {
    // Each text as it is, not as JSON writes it: there a line's end before a name is `\n`, and its `n` a letter.
    fn held(v: &serde_json::Value, name: &str) -> bool {
        match v {
            serde_json::Value::String(s) => holds_word(s, name),
            serde_json::Value::Array(a) => a.iter().any(|x| held(x, name)),
            serde_json::Value::Object(o) => o.iter().any(|(k, x)| holds_word(k, name) || held(x, name)),
            _ => false,
        }
    }
    serde_json::to_value(ws).map_or(true, |v| held(&v, name))
}

/// Whether a text holds a name with no letter, digit, `_` or `$` against either end.
fn holds_word(text: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

/// Whether an app name is a device's own screens: `system`, or `system:<device>`.
pub(crate) fn is_system(app: &str) -> bool {
    app == SYSTEM || app.strip_prefix(SYSTEM).is_some_and(|r| r.starts_with(':'))
}

impl FlowRun<'_> {
    /// Starts each device recording its screen. A device that can't says
    /// so in the flow's log; the flow goes on without its video.
    async fn start_video(&mut self) {
        let devices = match &self.placement {
            Some(p) => p.distinct(),
            None => self.device.iter().cloned().collect(),
        };
        for device in devices {
            match device.record().await {
                Ok(r) => self.recordings.push(r),
                Err(e) => self.flow_note(format!("no video from {}: {e}", device.platform())),
            }
        }
    }

    /// Stops the recordings; their videos go into the results.
    async fn finish_video(&mut self) {
        let recordings = std::mem::take(&mut self.recordings);
        let several = recordings.len() > 1;
        for (d, r) in recordings.into_iter().enumerate() {
            match r.finish().await {
                Ok(videos) => {
                    let parts = videos.len();
                    for (i, bytes) in videos.into_iter().enumerate() {
                        let name = match (several, parts > 1) {
                            (false, false) => "video.mp4".to_string(),
                            (false, true) => format!("video-{}.mp4", i + 1),
                            (true, false) => format!("video-device{}.mp4", d + 1),
                            (true, true) => format!("video-device{}-{}.mp4", d + 1, i + 1),
                        };
                        self.bus.emit(Event::Artifact {
                            flow: self.index,
                            step: None,
                            artifact: rehearse_ports::events::Artifact {
                                path: format!("{}/{name}", self.slug),
                                kind: rehearse_ports::events::ArtifactKind::Video,
                                bytes: Arc::new(bytes),
                            },
                        });
                    }
                }
                Err(e) => self.flow_note(format!("the video was lost: {e}")),
            }
        }
    }

    /// A line in the flow's log, from Rehearse itself.
    fn flow_note(&mut self, message: String) {
        self.flow_log(rehearse_protocol::LogLevel::Info, message);
    }

    /// What the runner itself has to say of the flow. A warning is shown on the console too.
    pub(crate) fn flow_log(&mut self, level: rehearse_protocol::LogLevel, message: String) {
        self.bus.emit(Event::Log { flow: self.index, step: None, app: None, level, message });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_name_the_workspace_holds_is_found_however_it_is_written() {
        let ws = |yaml: &str| rehearse_flow::Workspace::from_yaml(yaml).unwrap();
        for yaml in [
            "vars: { build: x }",
            "apps: { a: { linux: \"${build}\" } }",
            // After a line's end or a tab, which JSON writes with a letter.
            "apps: { a: { linux: \"${\\nbuild\\n}\" } }",
            "apps: { a: { linux: \"${\\tbuild}\" } }",
            "setup: [{ run: [docker, \"${vars['build']}\"] }]",
        ] {
            assert!(used_by(&ws(yaml), "build"), "{yaml}");
        }
        assert!(!used_by(&ws("vars: { builds: x, rebuild: y, build_dir: z }"), "build"));
    }
}
