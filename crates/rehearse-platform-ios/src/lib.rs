//! An iOS simulator, through `xcrun simctl`, as a Rehearse device.
//!
//! An app is installed from its `.app` folder and started with the run's
//! settings in its environment, as on a desktop: `simctl` hands an app the
//! variables it was given under `SIMCTL_CHILD_…`. A simulator shares this
//! machine's network, so the driver dials the run's address with no port to
//! forward. What the app prints comes through `simctl launch --console`.
//!
//! A link starts an app too, as a person's tap on one does. `simctl openurl`
//! hands it no variables, so they stand in the simulator's own environment
//! until the app has started, and what it prints can't be read.
//!
//! `simctl` is Apple's and comes with Xcode, so there are simulators only on
//! a Mac: elsewhere [`Simulator::booted`] finds none.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use rehearse_flow::steps::Place;
use rehearse_flow::{AppDriver, AppSpec, IosBuild, Permission};
use rehearse_ports::{Device, DeviceError, DeviceStep, Driver, Launch, Recording, Running};
use rehearse_protocol::launch;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Child;

mod changes;
mod iphone;
mod runner;
mod screen;
mod system;
mod usbmux;

pub use iphone::{Iphone, Wired, askable, mac_side, over_cable, parse_wired, team_of};

use changes::Changes;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The variable that names the one simulator or wired iPhone to use, by its UDID or its name.
/// Needed when several are there.
pub const CHOSEN: &str = "REHEARSE_SIMULATOR";

/// What [`CHOSEN`] is set to; an empty one is not set.
pub(crate) fn chosen() -> Option<String> {
    std::env::var(CHOSEN).ok().filter(|v| !v.is_empty())
}

/// The longest one `simctl` command may take: the first install on a simulator just booted is the slow one.
const SIMCTL_LIMIT: Duration = Duration::from_secs(120);

/// The variable the app's own arguments travel in, a JSON list: Flutter on
/// iOS hands Dart's entry point none of the process's.
pub(crate) const ARGS: &str = "REHEARSE_ARGS";

const KEEP_LINES: usize = 5000;

/// How long an app may take to start once a link to it was opened.
const STARTED_BY_LINK: Duration = Duration::from_secs(20);

/// A booted simulator, as `simctl list` tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Booted {
    pub udid: String,
    pub name: String,
}

/// The iOS simulators in `simctl list devices booted --json`: not the watches and televisions.
pub fn parse_booted(json: &str) -> Vec<Booted> {
    let list: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let Some(runtimes) = list["devices"].as_object() else { return Vec::new() };
    runtimes
        .iter()
        .filter(|(runtime, _)| runtime.contains("SimRuntime.iOS"))
        .flat_map(|(_, devices)| devices.as_array().into_iter().flatten())
        .filter(|d| d["state"] == "Booted")
        .filter_map(|d| Some(Booted { udid: d["udid"].as_str()?.to_string(), name: d["name"].as_str()?.to_string() }))
        .collect()
}

/// The short names `permissions:` takes, each with `simctl privacy`'s own.
pub const PERMISSIONS: &[(&str, &str)] = &[
    ("microphone", "microphone"),
    ("location", "location"),
    ("backgroundLocation", "location-always"),
    ("contacts", "contacts"),
    ("calendar", "calendar"),
    ("photos", "photos"),
];

/// What `simctl privacy` names beyond the short names.
const SERVICES: &[&str] = &["contacts-limited", "photos-add", "media-library", "motion", "reminders", "siri"];

/// The service of `simctl privacy` a name in `permissions:` stands for.
pub fn service(name: &str) -> Result<&'static str, DeviceError> {
    if let Some((_, s)) = PERMISSIONS.iter().find(|(short, _)| *short == name) {
        return Ok(s);
    }
    SERVICES.iter().find(|s| **s == name).copied().ok_or_else(|| {
        DeviceError(format!(
            "permission `{name}` can't be set on an iOS simulator: it can set {}",
            PERMISSIONS.iter().map(|(s, _)| *s).chain(SERVICES.iter().copied()).collect::<Vec<_>>().join(", ")
        ))
    })
}

/// `simctl privacy`'s word for an answer.
pub fn action(answer: Permission) -> &'static str {
    match answer {
        Permission::Allow => "grant",
        Permission::Deny => "revoke",
        Permission::Ask => "reset",
    }
}

/// Runs `xcrun simctl args…` to its end and returns its stdout.
async fn simctl(args: &[&str]) -> Result<String, DeviceError> {
    let all: Vec<String> = std::iter::once("simctl").chain(args.iter().copied()).map(str::to_string).collect();
    let mut command = rehearse_process::command(Path::new("xcrun"), &all, &std::env::temp_dir());
    let out = tokio::time::timeout(SIMCTL_LIMIT, command.output())
        .await
        .map_err(|_| DeviceError(format!("`simctl {}` took over {}s", args.join(" "), SIMCTL_LIMIT.as_secs())))?
        .map_err(|e| DeviceError(format!("can't run xcrun, which comes with Xcode: {e}")))?;
    if !out.status.success() {
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        return Err(DeviceError(format!("`simctl {}` failed: {}", args.join(" "), text.trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs one of the commands a record holds: its program, then its arguments.
async fn put_back(command: &[String]) -> Result<(), DeviceError> {
    let Some((program, args)) = command.split_first() else { return Ok(()) };
    let out = rehearse_process::command(Path::new(program), args, &std::env::temp_dir())
        .output()
        .await
        .map_err(|e| DeviceError(format!("can't run {program}: {e}")))?;
    if let ("pkill", Some(pattern)) = (program.as_str(), args.last()) {
        // What was found ends in its own time; nothing found is as it should be.
        for _ in 0..100 {
            let left = tokio::process::Command::new("pgrep").args(["-f", pattern]).output().await;
            if !left.is_ok_and(|o| o.status.success()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        return Ok(());
    }
    if out.status.success() {
        return Ok(());
    }
    Err(DeviceError(format!("`{}` failed: {}", command.join(" "), String::from_utf8_lossy(&out.stderr).trim())))
}

/// One booted simulator.
#[derive(Debug)]
pub struct Simulator {
    udid: String,
    name: String,
    /// The builds installed by this run, by bundle, with when they were made: a changed build is installed again.
    installed: Mutex<BTreeMap<String, Option<SystemTime>>>,
    /// The apps this run started, by bundle: the outside driver reads those in front.
    launched: Arc<Mutex<BTreeSet<String>>>,
    /// The outside driver, from a flow's start to its end when it is sure to be used: its runner
    /// lasts as long as a driver on it does.
    kept: Mutex<Option<system::SystemDriver>>,
    changes: Changes,
}

impl Simulator {
    pub fn new(found: Booted) -> Self {
        let changes = Changes::new(&found.udid);
        Self {
            udid: found.udid,
            name: found.name,
            installed: Mutex::default(),
            launched: Arc::default(),
            kept: Mutex::default(),
            changes,
        }
    }

    /// Every simulator booted, whichever [`CHOSEN`] names. None on a machine that has no simulators.
    pub async fn booted() -> Vec<Simulator> {
        if !cfg!(target_os = "macos") {
            return Vec::new();
        }
        let list = simctl(&["list", "devices", "booted", "--json"]).await.unwrap_or_default();
        parse_booted(&list).into_iter().map(Simulator::new).collect()
    }

    pub fn udid(&self) -> &str {
        &self.udid
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The outside driver, through Rehearse's runner on the simulator.
    async fn outside(&self) -> Result<system::SystemDriver, DeviceError> {
        let target = runner::Target::Simulator(self.udid.clone());
        let runner = runner::Runner::get(&target, &self.changes).await.map_err(DeviceError)?;
        system::SystemDriver::new(runner, self.launched.clone()).await.map_err(|e| DeviceError(e.message))
    }

    fn build(app: &AppSpec) -> Result<&IosBuild, DeviceError> {
        app.ios.as_ref().ok_or_else(|| DeviceError("the app has no ios build".into()))
    }

    /// Installs the app, unless this run installed the same build already.
    async fn install(&self, build: &IosBuild, base: &Path) -> Result<(), DeviceError> {
        let app = if Path::new(&build.app).is_absolute() { PathBuf::from(&build.app) } else { base.join(&build.app) };
        // The folder's own time stays as it was when a file in it is written anew: its Info.plist's doesn't.
        let Ok(plist) = std::fs::metadata(app.join("Info.plist")) else {
            return Err(DeviceError(format!(
                "the app's build is not at {}: build it with \
                 `flutter build ios --simulator --debug --target lib/main_rehearse.dart`",
                app.display()
            )));
        };
        let made = plist.modified().ok();
        if lock(&self.installed).get(&build.bundle) == Some(&made) {
            return Ok(());
        }
        simctl(&["install", &self.udid, &app.to_string_lossy()]).await?;
        lock(&self.installed).insert(build.bundle.clone(), made);
        Ok(())
    }

    async fn give_permissions(&self, bundle: &str, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError> {
        for (name, answer) in answers {
            simctl(&["privacy", &self.udid, action(*answer), service(name)?, bundle]).await?;
        }
        Ok(())
    }

    /// Starts the app as `simctl` does, its console bridged.
    fn start(&self, build: &IosBuild, l: &Launch) -> Result<SimulatorRunning, DeviceError> {
        let mut args: Vec<String> =
            ["simctl", "launch", "--console", "--terminate-running-process", &self.udid, &build.bundle]
                .iter()
                .map(|s| s.to_string())
                .collect();
        if let Some(locale) = &l.locale {
            args.extend(language_args(locale));
        }
        let mut command = rehearse_process::command(Path::new("xcrun"), &args, &std::env::temp_dir());
        let mut give = |name: &str, value: &str| {
            command.env(format!("SIMCTL_CHILD_{name}"), value);
        };
        give(launch::URL, &l.endpoint.url);
        give(launch::TOKEN, &l.endpoint.token);
        give(launch::NAME, &l.name);
        if !l.args.is_empty() {
            give(ARGS, &serde_json::Value::from(l.args.clone()).to_string());
        }
        let mut child =
            command.spawn().map_err(|e| DeviceError(format!("can't run xcrun, which comes with Xcode: {e}")))?;
        let output: Arc<Mutex<VecDeque<String>>> = Arc::default();
        let pid: Arc<Mutex<Option<u32>>> = Arc::default();
        if let Some(out) = child.stdout.take() {
            follow(out, output.clone(), Some((build.bundle.clone(), pid.clone())));
        }
        if let Some(err) = child.stderr.take() {
            follow(err, output.clone(), None);
        }
        Ok(SimulatorRunning {
            udid: self.udid.clone(),
            bundle: build.bundle.clone(),
            pid,
            child: Mutex::new(Some(child)),
            output,
        })
    }

    /// Opens a link, for the app to handle. Before it opens a scheme of an app's own, the simulator
    /// asks "Open in “My App”?", in its language, and until someone answers the app gets nothing. So
    /// the answer is given before, as the one a person gave stays; the end puts back how it was.
    async fn open(&self, link: &str, bundle: &str) -> Result<(), DeviceError> {
        if let Some(scheme) = own_scheme(link) {
            let key = format!("com.apple.CoreSimulator.CoreSimulatorBridge-->{scheme}");
            let was = simctl(&["spawn", &self.udid, "defaults", "read", APPROVALS, &key]).await.ok();
            if was.as_deref().map(str::trim) != Some(bundle) {
                let mut back = vec!["xcrun", "simctl", "spawn", &self.udid, "defaults"];
                match &was {
                    Some(app) => back.extend(["write", APPROVALS, &key, app.trim()]),
                    None => back.extend(["delete", APPROVALS, &key]),
                }
                self.changes.keep(&format!("links of {scheme}"), &back);
                simctl(&["spawn", &self.udid, "defaults", "write", APPROVALS, &key, bundle]).await?;
            }
        }
        simctl(&["openurl", &self.udid, link]).await.map(|_| ())
    }

    /// Starts the app from a link, with the run's settings in the simulator's own environment until it
    /// has started: an app a link starts is given that, and nothing else can be handed to it.
    async fn start_from(&self, link: &str, bundle: &str, l: &Launch) -> Result<StartedByLink, DeviceError> {
        const KEPT: &str = "settings";
        if let Some(locale) = &l.locale {
            return Err(DeviceError(format!(
                "a simulator can't start an app from a link in another language (`--locale {locale}`)"
            )));
        }
        // One that still runs would get the link, and none of the settings.
        let _ = simctl(&["terminate", &self.udid, bundle]).await;
        let args = serde_json::Value::from(l.args.clone()).to_string();
        let mut set = vec!["spawn", &self.udid, "launchctl", "setenv"];
        set.extend([launch::URL, &l.endpoint.url, launch::TOKEN, &l.endpoint.token, launch::NAME, &l.name]);
        if !l.args.is_empty() {
            set.extend([ARGS, &args]);
        }
        let unset = ["spawn", &self.udid, "launchctl", "unsetenv", launch::URL, launch::TOKEN, launch::NAME, ARGS];
        let mut back = vec!["xcrun", "simctl"];
        back.extend(unset);
        self.changes.keep(KEPT, &back);
        // Not simctl's own words for a failure: they repeat the command, with the token in it.
        let ready = simctl(&set).await.map_err(|_| DeviceError("the simulator didn't take the run's settings".into()));
        let started = match ready {
            Ok(_) => self.opened_by(link, bundle).await,
            Err(e) => Err(e),
        };
        if simctl(&unset).await.is_ok() {
            self.changes.forget(&[KEPT]);
        }
        let pid = started?;
        Ok(StartedByLink { udid: self.udid.clone(), bundle: bundle.to_string(), pid, stopped: Mutex::new(false) })
    }

    /// Opens a link and waits for the app it starts: its process id.
    async fn opened_by(&self, link: &str, bundle: &str) -> Result<u32, DeviceError> {
        self.open(link, bundle).await?;
        let until = tokio::time::Instant::now() + STARTED_BY_LINK;
        while tokio::time::Instant::now() < until {
            let list = simctl(&["spawn", &self.udid, "launchctl", "list"]).await?;
            if let Some(pid) = listed_pid(&list, bundle) {
                return Ok(pid);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(DeviceError(format!(
            "{link} was opened, and {bundle} didn't start within {}s: is it the app that takes such links \
             (`CFBundleURLTypes` in its Info.plist; for a web address, its associated domains)?",
            STARTED_BY_LINK.as_secs()
        )))
    }
}

/// The arguments that set an app's own language for one start, as iOS reads them.
pub fn language_args(locale: &str) -> Vec<String> {
    let tag = locale.replace('_', "-");
    vec!["-AppleLanguages".into(), format!("({tag})"), "-AppleLocale".into(), locale.replace('-', "_")]
}

/// The simulator's list of the apps that may be opened by whose links without a question first, by
/// who asks and the link's scheme: `com.apple.CoreSimulator.CoreSimulatorBridge-->myapp`.
const APPROVALS: &str = "com.apple.launchservices.schemeapproval";

/// A link's scheme, where it is an app's own: a web address opens without a question.
pub fn own_scheme(link: &str) -> Option<String> {
    let scheme = link.split_once(':')?.0.to_ascii_lowercase();
    let is_one = scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    (is_one && scheme != "http" && scheme != "https").then_some(scheme)
}

/// The process id of an app in the simulator's `launchctl list`, a line of which is its process id,
/// its last status and its label, `UIKitApplication:dev.example.till[5b30][rb-legacy]`.
pub fn listed_pid(list: &str, bundle: &str) -> Option<u32> {
    let label = format!("UIKitApplication:{bundle}[");
    list.lines()
        .find(|l| l.split_whitespace().nth(2).is_some_and(|name| name.starts_with(&label)))
        .and_then(|l| l.split_whitespace().next()?.parse().ok())
}

/// The process id in `simctl launch`'s first line, `dev.example.till: 4242`.
pub fn launched_pid(line: &str, bundle: &str) -> Option<u32> {
    line.strip_prefix(bundle)?.strip_prefix(": ")?.trim().parse().ok()
}

#[async_trait]
impl Device for Simulator {
    fn platform(&self) -> &str {
        "ios"
    }

    fn serial(&self) -> Option<&str> {
        Some(&self.udid)
    }

    fn chosen_by(&self) -> Option<&str> {
        Some(CHOSEN)
    }

    fn is_chosen(&self) -> Option<bool> {
        chosen().map(|c| c == self.udid || c == self.name)
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.ios.is_some()
    }

    fn device_steps(&self) -> &[DeviceStep] {
        &[DeviceStep::Location, DeviceStep::DarkMode]
    }

    /// The app taken off and put on again, and the keychain emptied: what an
    /// app keeps there outlives it. The keychain is the whole simulator's,
    /// and `simctl` empties no part of it alone.
    async fn clear_state(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError> {
        let build = Self::build(app)?;
        // Fine when it isn't there: `simctl uninstall` says nothing of it.
        simctl(&["uninstall", &self.udid, &build.bundle]).await?;
        lock(&self.installed).remove(&build.bundle);
        simctl(&["keychain", &self.udid, "reset"]).await?;
        self.install(build, base).await
    }

    async fn launch(&self, app: &AppSpec, l: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let build = Self::build(app)?;
        self.install(build, &l.base).await?;
        self.give_permissions(&build.bundle, &app.permissions).await?;
        let running: Box<dyn Running> = match &l.link {
            Some(link) => Box::new(self.start_from(link, &build.bundle, l).await?),
            None => Box::new(self.start(build, l)?),
        };
        lock(&self.launched).insert(build.bundle.clone());
        if app.driver != AppDriver::Outside {
            return Ok(running);
        }
        // No driver inside: XCUITest reads the app in front.
        match self.outside().await {
            Ok(d) => Ok(Box::new(rehearse_ports::WithDriver { running, driver: Arc::new(d) })),
            Err(e) => {
                let _ = running.stop().await;
                Err(DeviceError(format!("the outside driver: {}", e.0)))
            }
        }
    }

    fn starts_from_links(&self) -> bool {
        true
    }

    fn has_system_screens(&self) -> bool {
        true
    }

    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        Ok(Arc::new(self.outside().await?))
    }

    async fn set_dark_mode(&self, on: bool) -> Result<(), DeviceError> {
        let was = simctl(&["ui", &self.udid, "appearance"]).await?;
        if let was @ ("light" | "dark") = was.trim() {
            self.changes.keep("appearance", &["xcrun", "simctl", "ui", &self.udid, "appearance", was]);
        }
        simctl(&["ui", &self.udid, "appearance", if on { "dark" } else { "light" }]).await.map(|_| ())
    }

    async fn dark_mode(&self) -> Option<bool> {
        match simctl(&["ui", &self.udid, "appearance"]).await.ok()?.trim() {
            "dark" => Some(true),
            "light" => Some(false),
            _ => None,
        }
    }

    /// A simulator can't be asked where it says it is, so the end clears the
    /// place: one set by hand before the run goes too.
    async fn set_location(&self, place: Place) -> Result<(), DeviceError> {
        self.changes.keep("location", &["xcrun", "simctl", "location", &self.udid, "clear"]);
        let at = format!("{},{}", place.latitude, place.longitude);
        simctl(&["location", &self.udid, "set", &at]).await.map(|_| ())
    }

    /// An alert outlives its app, the app's uninstalling and the run: only its answer closes it.
    async fn close_left_alerts(&self) {
        // Where the driver can't start, the step that needs it says why.
        if let Ok(driver) = self.outside().await {
            let _ = driver.close_alerts().await;
            *lock(&self.kept) = Some(driver);
        }
    }

    async fn restore(&self) {
        lock(&self.kept).take();
        for command in self.changes.take_all() {
            let _ = put_back(&command).await;
        }
    }

    async fn record(&self) -> Result<Box<dyn Recording>, DeviceError> {
        SimulatorRecording::start(&self.udid, self.changes.clone()).await.map(|r| Box::new(r) as Box<dyn Recording>)
    }

    async fn open_link(&self, app: &AppSpec, _running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError> {
        self.open(link, &Self::build(app)?.bundle).await
    }

    async fn bring_forward(&self, app: &AppSpec) -> Result<(), DeviceError> {
        // Launching an app that runs brings it to the front, as tapping its icon does.
        simctl(&["launch", &self.udid, &Self::build(app)?.bundle]).await.map(|_| ())
    }

    async fn set_permissions(&self, app: &AppSpec, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError> {
        self.give_permissions(&Self::build(app)?.bundle, answers).await
    }
}

/// Keeps what a stream says, line by line; the line that names the app's
/// process id is `simctl`'s own, so it is taken out.
pub(crate) fn follow(
    stream: impl AsyncRead + Unpin + Send + 'static,
    output: Arc<Mutex<VecDeque<String>>>,
    mut told: Option<(String, Arc<Mutex<Option<u32>>>)>,
) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some((bundle, pid)) = &told {
                if let Some(found) = launched_pid(&line, bundle) {
                    *lock(pid) = Some(found);
                    told = None;
                    continue;
                }
            }
            let mut q = lock(&output);
            if q.len() == KEEP_LINES {
                q.pop_front();
            }
            q.push_back(line);
        }
    });
}

#[derive(Debug)]
struct SimulatorRunning {
    udid: String,
    bundle: String,
    pid: Arc<Mutex<Option<u32>>>,
    /// `simctl launch --console`, which lasts as long as the app does.
    child: Mutex<Option<Child>>,
    output: Arc<Mutex<VecDeque<String>>>,
}

#[async_trait]
impl Running for SimulatorRunning {
    fn pid(&self) -> Option<u32> {
        *lock(&self.pid)
    }

    async fn exited(&self) -> Option<String> {
        match lock(&self.child).as_mut() {
            None => Some("stopped".into()),
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.to_string()),
                Ok(None) => None,
                Err(e) => Some(e.to_string()),
            },
        }
    }

    async fn stop(&self) -> Result<(), DeviceError> {
        let Some(mut child) = lock(&self.child).take() else { return Ok(()) };
        // It fails when the app has ended already, which is what was asked.
        let _ = simctl(&["terminate", &self.udid, &self.bundle]).await;
        rehearse_process::kill_tree(&mut child).await;
        Ok(())
    }

    fn take_output(&self) -> Vec<String> {
        lock(&self.output).drain(..).collect()
    }
}

/// An app a link started: its process is one of this Mac's, and nothing of Rehearse's stays with it.
#[derive(Debug)]
struct StartedByLink {
    udid: String,
    bundle: String,
    pid: u32,
    stopped: Mutex<bool>,
}

#[async_trait]
impl Running for StartedByLink {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    async fn exited(&self) -> Option<String> {
        if *lock(&self.stopped) {
            return Some("stopped".into());
        }
        let alive = tokio::process::Command::new("kill").args(["-0", &self.pid.to_string()]).output().await;
        alive.is_ok_and(|o| !o.status.success()).then(|| "it is not running any more".into())
    }

    async fn stop(&self) -> Result<(), DeviceError> {
        if !std::mem::replace(&mut *lock(&self.stopped), true) {
            // It fails when the app has ended already, which is what was asked.
            let _ = simctl(&["terminate", &self.udid, &self.bundle]).await;
        }
        Ok(())
    }

    async fn last_words(&self) -> Vec<String> {
        vec!["(what an app prints can't be read when a link started it)".into()]
    }
}

/// `simctl io recordVideo`, writing a file until it is interrupted.
#[derive(Debug)]
struct SimulatorRecording {
    child: Child,
    file: PathBuf,
    changes: Changes,
}

impl SimulatorRecording {
    /// The names its record goes by: first the recording ended, then its file removed.
    const KEPT: [&str; 2] = ["video", "video file"];

    async fn start(udid: &str, changes: Changes) -> Result<Self, DeviceError> {
        // A recording a killed run left would hold the simulator, which takes one at a time:
        // ended first, as its record says.
        for command in changes.left(&Self::KEPT) {
            let _ = put_back(&command).await;
        }
        match Self::begin(udid, &changes).await {
            // One whose record is gone too (its run was killed hard): ended if nothing runs it now.
            Err(e) if e.0.contains("already in progress") && end_orphaned_recordings(udid).await => {
                Self::begin(udid, &changes).await
            }
            r => r,
        }
    }

    async fn begin(udid: &str, changes: &Changes) -> Result<Self, DeviceError> {
        let changes = changes.clone();
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let file = std::env::temp_dir().join(format!("rehearse-video-{udid}-{stamp}.mp4"));
        // simctl outlives a run that is killed, and would go on recording. Interrupted, never
        // killed: the simulator then takes it as recording still, and refuses another until it is restarted.
        let name = file.to_string_lossy();
        changes.keep(Self::KEPT[0], &["pkill", "-INT", "-f", &format!("recordVideo.*{name}")]);
        changes.keep(Self::KEPT[1], &["rm", "-f", &name]);
        // H.264, which every browser plays; its own choice, HEVC, few do.
        let args: Vec<String> = ["simctl", "io", udid, "recordVideo", "--codec=h264", &file.to_string_lossy()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut child = rehearse_process::command(Path::new("xcrun"), &args, &std::env::temp_dir())
            .spawn()
            .map_err(|e| DeviceError(format!("can't run xcrun, which comes with Xcode: {e}")))?;
        let Some(err) = child.stderr.take() else { return Err(DeviceError("no output from simctl".into())) };
        let mut lines = BufReader::new(err).lines();
        let started = tokio::time::timeout(Duration::from_secs(15), async {
            let mut said = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.contains("Recording started") {
                    return Ok(());
                }
                said.push(line);
            }
            Err(DeviceError(format!("the recording ended as it started: {}", said.join(" "))))
        })
        .await
        .map_err(|_| DeviceError("the recording did not start within 15s".into()))
        .and_then(|r| r);
        if let Err(e) = started {
            rehearse_process::kill_tree(&mut child).await;
            let _ = std::fs::remove_file(&file);
            changes.forget(&Self::KEPT);
            return Err(e);
        }
        // Read to its end, so what it says later never blocks it.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Self { child, file, changes })
    }
}

/// Ends the recordings of this simulator whose runs have gone (their parent is the system's
/// first process now), as interrupts, so each writes its file out and lets the simulator go.
/// Whether there was one.
async fn end_orphaned_recordings(udid: &str) -> bool {
    let Ok(out) = tokio::process::Command::new("ps").args(["-axo", "pid=,ppid=,args="]).output().await else {
        return false;
    };
    let mut ended = false;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let mut parts = line.split_whitespace();
        let (Some(pid), Some(ppid)) = (parts.next(), parts.next()) else { continue };
        let args: Vec<&str> = parts.collect();
        let recording = args.contains(&"recordVideo") && args.contains(&udid);
        if recording && ppid == "1" {
            let _ = tokio::process::Command::new("kill").args(["-INT", pid]).status().await;
            ended = true;
        }
    }
    if ended {
        // The simulator lets go of a recording a moment after it ends.
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    ended
}

#[async_trait]
impl Recording for SimulatorRecording {
    async fn finish(mut self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError> {
        if let Some(pid) = self.child.id() {
            // An interrupt, not a kill: simctl then writes out the end of the
            // file. To its whole group: the child is xcrun, or what it became.
            let group = format!("-{pid}");
            let _ = tokio::process::Command::new("kill").args(["-INT", "--", &group]).status().await;
        }
        let ended = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        if ended.is_err() {
            rehearse_process::kill_tree(&mut self.child).await;
        }
        let video = std::fs::read(&self.file);
        let _ = std::fs::remove_file(&self.file);
        self.changes.forget(&Self::KEPT);
        if ended.is_err() {
            return Err(DeviceError("the recording did not stop".into()));
        }
        video.map(|v| vec![v]).map_err(|e| DeviceError(format!("no video was written: {e}")))
    }
}

/// Puts back what runs that were killed left changed on the simulators booted
/// now, and on this Mac for the iPhones (what a run leaves of an iPhone's is on
/// this Mac: its runner's xcodebuild, its video). Says what it did, a line each;
/// nothing when there is nothing to do.
pub async fn restore_left() -> Vec<String> {
    let left = changes::pending(&rehearse_process::state_dir());
    if left.is_empty() {
        return Vec::new();
    }
    let booted = parse_booted(&simctl(&["list", "devices", "booted", "--json"]).await.unwrap_or_default());
    let all = simctl(&["list", "devices", "--json"]).await.unwrap_or_default();
    let mut out = Vec::new();
    for udid in left {
        let name = match booted.iter().find(|b| b.udid == udid) {
            Some(sim) => sim.name.clone(),
            None if all.contains(&udid) => {
                out.push(format!("simulator {udid}: not booted; boot it and run this again"));
                continue;
            }
            None => format!("iPhone {udid}"),
        };
        let changes = Changes::new(&udid);
        let mut failed = Vec::new();
        for command in changes.take_all() {
            if let Err(e) = put_back(&command).await {
                failed.push(e.0);
            }
        }
        out.push(if failed.is_empty() {
            format!("{name}: put back what a run left changed")
        } else {
            format!("{name}: could not put everything back: {}", failed.join("; "))
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn only_booted_iphones_and_ipads_are_devices() {
        let json = r#"{"devices":{
          "com.apple.CoreSimulator.SimRuntime.iOS-27-0":[
            {"udid":"A","name":"iPhone 17","state":"Booted"},
            {"udid":"B","name":"iPad mini","state":"Shutdown"}],
          "com.apple.CoreSimulator.SimRuntime.watchOS-27-0":[{"udid":"C","name":"Watch","state":"Booted"}]}}"#;
        assert_eq!(parse_booted(json), [Booted { udid: "A".into(), name: "iPhone 17".into() }]);
        assert!(parse_booted("not json").is_empty());
    }

    #[test]
    fn permissions_by_their_short_names() {
        assert_eq!(service("backgroundLocation").unwrap(), "location-always");
        assert_eq!(service("reminders").unwrap(), "reminders");
        let why = service("camera").unwrap_err().0;
        assert!(why.contains("`camera` can't be set") && why.contains("microphone"), "{why}");
        assert_eq!([Permission::Allow, Permission::Deny, Permission::Ask].map(action), ["grant", "revoke", "reset"]);
    }

    #[test]
    fn a_links_own_scheme() {
        assert_eq!(own_scheme("myApp://orders/42?to=a:b").as_deref(), Some("myapp"));
        assert_eq!(own_scheme("com.example.till:open").as_deref(), Some("com.example.till"));
        for none in ["https://example.com/a", "HTTP://x", "orders/42", "/orders:42", "4u://x", "://x", "my app://x"] {
            assert_eq!(own_scheme(none), None, "{none}");
        }
    }

    #[test]
    fn the_process_id_of_an_app_a_link_started() {
        let list = "PID\tStatus\tLabel\n-\t0\tcom.apple.x\n\
                    51\t0\tUIKitApplication:dev.example.till.x[1a2b][rb-legacy]\n\
                    4242\t0\tUIKitApplication:dev.example.till[5b30][rb-legacy]\n";
        assert_eq!(listed_pid(list, "dev.example.till"), Some(4242));
        assert_eq!(listed_pid(list, "dev.example"), None);
        let ended = "-\t0\tUIKitApplication:dev.example.till[5b30][rb-legacy]\n";
        assert_eq!(listed_pid(ended, "dev.example.till"), None, "listed, and not running");
    }

    #[test]
    fn the_process_id_simctl_prints() {
        assert_eq!(launched_pid("dev.example.till: 4242", "dev.example.till"), Some(4242));
        assert_eq!(launched_pid("dev.example.till.x: 4242", "dev.example.till"), None);
        assert_eq!(launched_pid("dev.example.till: opened", "dev.example.till"), None);
    }

    #[test]
    fn a_language_as_ios_takes_it() {
        assert_eq!(language_args("pt_BR"), ["-AppleLanguages", "(pt-BR)", "-AppleLocale", "pt_BR"]);
    }
}
