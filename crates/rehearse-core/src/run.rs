//! A flow, from its first line to the end that puts everything back.

use std::collections::BTreeMap;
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
    /// Ports of this machine opened to the device, to close at the end.
    pub opened: Option<(Arc<dyn Device>, Vec<u16>)>,
    /// The device the flow runs on, once chosen.
    pub device: Option<Arc<dyn Device>>,
    /// The device's PIN, as `devices:` declares it.
    pub pin: Option<String>,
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
    /// The app last brought to the front (or started).
    pub front: Option<String>,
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
    Failure { code, message: message.into(), nearest: Vec::new() }
}

fn status_of(f: &Failure) -> FlowStatus {
    match f.code {
        ErrorCode::AppCrashed => FlowStatus::Crashed,
        ErrorCode::AppHung => FlowStatus::Hung,
        _ => FlowStatus::Failed,
    }
}

pub(crate) async fn run_flow(
    engine: &Engine,
    opts: &RunOptions,
    bus: &mut Bus,
    index: usize,
    source: &FlowSource,
) -> FlowStatus {
    let started = Instant::now();
    let flow = &source.flow;
    bus.emit(Event::FlowStarted { flow: index, name: flow.name.clone(), file: source.file.clone(), time: now() });

    let mut run = FlowRun::new(engine, opts, bus, index, flow);

    let (status, failure) = match run.prepare(&source.file).await {
        Err(f) => (FlowStatus::Error, Some(f)),
        Ok(()) => {
            let steps = run.run_steps(&flow.steps, Vec::new()).await;
            let mut status = match &steps {
                Ok(()) => FlowStatus::Passed,
                Err(f) => status_of(f),
            };
            let mut failure = steps.err();
            if !flow.teardown.is_empty() {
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
    run.bus.emit(Event::FlowFinished {
        flow: index,
        status,
        duration_ms: started.elapsed().as_millis() as u64,
        failure,
    });
    status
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
            opened: None,
            device: None,
            pin: None,
            apps: BTreeMap::new(),
            vars,
            started: Vec::new(),
            pending: Vec::new(),
            step_logs: Vec::new(),
            app_error: None,
            refs: crate::view::Refs::default(),
            captured: Vec::new(),
            calling: Vec::new(),
            permissions: BTreeMap::new(),
            http: None,
            signed_in: BTreeMap::new(),
            front: None,
        }
    }
}

impl FlowRun<'_> {
    /// Everything before the first step: variables, the device, setup, the apps.
    pub(crate) async fn prepare(&mut self, file: &str) -> Result<(), Failure> {
        self.set_variables(file)?;
        let device = self.choose_device()?;
        self.platform = device.platform().to_string();
        self.vars.set_given("platform", &self.platform);
        self.device = Some(device.clone());
        self.prepare_device(&device).await?;
        self.run_setup().await?;
        self.open_ports(&device).await?;
        self.launch_apps(&device).await
    }

    /// Readies the device as the flow's `devices:` says: its screen lock.
    async fn prepare_device(&mut self, device: &Arc<dyn Device>) -> Result<(), Failure> {
        let mut specs = self.flow.devices.iter();
        let spec = match (specs.next(), specs.next()) {
            (None, _) => return Ok(()),
            (Some((_, spec)), None) => spec.clone(),
            (Some(_), Some(_)) => {
                return Err(fail(
                    ErrorCode::BadFlow,
                    "a flow on several devices comes later: today one flow's apps share one device",
                ));
            }
        };
        if let Some(pin) = &spec.pin {
            self.bus.add_secret(pin);
            self.pin = Some(pin.clone());
        }
        device.prepare(&spec).await.map_err(|e| fail(ErrorCode::SetupFailed, format!("preparing the device: {e}")))
    }

    pub(crate) fn device(&self) -> Result<Arc<dyn Device>, Failure> {
        self.device.clone().ok_or_else(|| fail(ErrorCode::Internal, "the flow has no device yet"))
    }

    /// Makes the device's outside driver ready for `system:` steps, as the
    /// app named `system`, the first time a step needs it.
    pub(crate) async fn ensure_system(&mut self) -> Result<(), Failure> {
        if self.apps.contains_key(SYSTEM) {
            return Ok(());
        }
        let driver = self.device()?.system_driver().await.map_err(|e| fail(ErrorCode::Unsupported, e.0))?;
        let events = driver.events();
        self.apps.insert(
            SYSTEM.into(),
            AppRun { driver, running: Box::new(SystemScreens), events, texts: None, last_tree: None, stopped: None },
        );
        Ok(())
    }

    /// The ports the flow names under `reverse:`, and those its setup waits on,
    /// opened to the device so its apps reach them as their own `localhost`.
    async fn open_ports(&mut self, device: &Arc<dyn Device>) -> Result<(), Failure> {
        let ws = &self.opts.workspace;
        let mut ports: Vec<u16> = ws.reverse.iter().chain(&self.flow.reverse).copied().collect();
        ports.extend(ws.setup.iter().chain(&self.flow.setup).filter_map(|s| s.ready.as_ref().and_then(|r| r.port)));
        ports.sort_unstable();
        ports.dedup();
        if ports.is_empty() {
            return Ok(());
        }
        device
            .open_ports(&ports)
            .await
            .map_err(|e| fail(ErrorCode::SetupFailed, format!("opening ports {ports:?} to the device: {e}")))?;
        self.opened = Some((device.clone(), ports));
        Ok(())
    }

    fn set_variables(&mut self, file: &str) -> Result<(), Failure> {
        let bad = |e: String| fail(ErrorCode::ScriptError, e);
        self.vars.set_given("flow", file);
        let ws = &self.opts.workspace;
        for (k, v) in ws.vars.iter().chain(self.flow.vars.iter()) {
            let value = match v {
                serde_yaml_ng::Value::String(s) => {
                    serde_json::Value::String(self.vars.resolve(&rehearse_flow::Text(s.clone())).map_err(bad)?)
                }
                other => vars::from_yaml(other),
            };
            self.vars.set(k, value);
        }
        for (k, v) in &self.opts.vars {
            self.vars.set(k, serde_json::Value::String(v.clone()));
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

    /// Sets a variable a step captured; a secret's value is masked from now on.
    pub fn capture(&mut self, name: &str, value: serde_json::Value) {
        if !self.captured.iter().any(|c| c == name) {
            self.captured.push(name.to_string());
        }
        if self.opts.workspace.secrets.iter().any(|s| s == name) {
            self.bus.add_secret(&vars::to_text(&value));
        }
        self.vars.set(name, value);
    }

    fn choose_device(&self) -> Result<Arc<dyn Device>, Failure> {
        choose_device(&self.engine.devices, self.flow, self.opts.platform.as_deref()).map_err(|e| match e {
            Choice::Ambiguous(m) => fail(ErrorCode::BadFlow, m),
            Choice::Nothing(m) => fail(ErrorCode::SetupFailed, m),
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

    async fn launch_apps(&mut self, device: &Arc<dyn Device>) -> Result<(), Failure> {
        let apps: Vec<(String, AppSpec)> = self.flow.all_apps().into_iter().map(|(k, v)| (k, v.clone())).collect();
        for (name, spec) in apps {
            let args = self.resolve_all(&spec.args)?;
            self.launch_one(device, &name, &spec, !spec.keep_state, args).await?;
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
        let launch =
            Launch { name: name.to_string(), endpoint: self.engine.hub.endpoint(), args, base: self.opts.base.clone() };
        self.engine.hub.forget(name).await;
        let running = device
            .launch(spec, &launch)
            .await
            .map_err(|e| fail(ErrorCode::SetupFailed, format!("app `{name}` could not start: {e}")))?;
        let driver = match self.wait_for_driver(name, running.as_ref(), self.opts.workspace.timeouts.launch.0).await {
            Ok(d) => d,
            Err(f) => {
                let _ = running.stop().await;
                return Err(f);
            }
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
        // What started last is in front.
        self.front = Some(name.to_string());
        Ok(())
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
        let apps = std::mem::take(&mut self.apps);
        for (name, app) in apps.into_iter().rev() {
            let _ = app.running.stop().await;
            self.engine.hub.forget(&name).await;
        }
        while let Some(mut s) = self.started.pop() {
            s.stop().await;
        }
        if let Some((device, ports)) = self.opened.take() {
            device.close_ports(&ports).await;
        }
        if let Some(device) = &self.device {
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

/// The device a flow runs on: one that can run all its apps, on the platform
/// asked for. With none asked for, the platform must be the only one that fits;
/// the run never guesses between, say, this desktop and an attached phone.
pub fn choose_device(
    devices: &[Arc<dyn Device>],
    flow: &rehearse_flow::Flow,
    asked: Option<&str>,
) -> Result<Arc<dyn Device>, Choice> {
    let apps = flow.all_apps();
    let fits: Vec<&Arc<dyn Device>> = devices
        .iter()
        .filter(|d| asked.is_none_or(|p| p == d.platform()) && apps.values().all(|a| d.can_run(a)))
        .collect();
    let mut platforms: Vec<&str> = fits.iter().map(|d| d.platform()).collect();
    platforms.dedup();
    match (fits.first(), platforms.len()) {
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
                "nothing here can run this flow{asked}: {}; this machine offers {}",
                wanted.join("; "),
                if offered.is_empty() { "no device".into() } else { offered.join(", ") }
            )))
        }
    }
}

/// The hosts the workspace's and the flow's files name, in `vars:` and `accounts:`.
pub(crate) fn named_hosts(opts: &RunOptions, flow: &Flow) -> Vec<String> {
    let ws = &opts.workspace;
    let mut named = Vec::new();
    for v in ws.vars.values().chain(flow.vars.values()) {
        if let serde_yaml_ng::Value::String(s) = v {
            named.push(s.clone());
        }
    }
    for a in ws.accounts.values().chain(flow.accounts.values()) {
        named.push(a.url.0.clone());
    }
    named
}
