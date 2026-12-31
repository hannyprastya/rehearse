//! An Android device, through `adb`, as a Rehearse device.
//!
//! An app is installed from its APK (again only when the APK changed), its
//! data cleared with `pm clear`, and started with `am start`, which carries
//! the run's settings as extras in the launch intent, for the driver's Android
//! part to read. The driver dials the run's
//! port on the device's `localhost`, which `adb reverse` carries to this
//! machine. What the app logs comes from `logcat`, for its process alone.
//!
//! While an app runs, the device's animations are off, so screens settle
//! as soon as they are drawn; they are put back when it stops.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use rehearse_flow::steps::{Orientation, Place};
use rehearse_flow::{AppSpec, DeviceSpec, Permission};
use rehearse_ports::{Device, DeviceError, DeviceStep, Driver, Launch, Recording, Running};
use rehearse_protocol::launch;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Child;

pub mod emulator;
mod helper;
mod people;
mod system;
mod undo;

pub use people::{
    created_user, knows_colours, parse_users, pin_taps, process_of, processes_line, remove_user_line, switch_back_line,
};
use undo::Undo;
pub use undo::{pending, state_dir};

pub use system::{input_text, key_codes, parse_bounds, parse_density, parse_dump, parse_size, role_of, scroll_path};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The longest one `adb` command may take. Installing a large APK is the slow one.
const ADB_LIMIT: Duration = Duration::from_secs(180);

/// The intent extra the app's own arguments travel in.
const ARGS_EXTRA: &str = "REHEARSE_ARGS";

/// What `am` said of a start that failed, from its first error on, out of adb's words for the failure.
pub fn am_said(failure: &str) -> Option<&str> {
    let said = failure.split_once("` failed: ")?.1;
    said.find("Error").map(|at| said[at..].trim())
}

/// What starts an app.
#[derive(Debug, Clone, Copy)]
pub enum Opened<'a> {
    /// Its launcher's activity.
    Activity(&'a str),
    /// A link, which goes to whichever activity of the package takes it.
    Link { link: &'a str, package: &'a str },
}

/// The device shell's line that starts an app with the run's settings.
///
/// They travel as intent extras, which the driver's Android part reads: a
/// release build of Flutter hands Dart's entry point the intent's own
/// arguments (`dart_entrypoint_args`) only when the app sent the intent itself.
pub fn start_command(user: u32, opened: Opened<'_>, url: &str, token: &str, name: &str, args: &[String]) -> String {
    // `am` reads options up to the first word that is none, the package: it comes last.
    let (what, last) = match opened {
        Opened::Activity(activity) => (format!("-n {}", shell_quote(activity)), String::new()),
        Opened::Link { link, package } => {
            (format!("-a android.intent.action.VIEW -d {}", shell_quote(link)), format!(" {}", shell_quote(package)))
        }
    };
    let mut line = format!(
        "am start -W --user {user} {what} --es {} {} --es {} {} --es {} {}",
        launch::URL,
        shell_quote(url),
        launch::TOKEN,
        shell_quote(token),
        launch::NAME,
        shell_quote(name),
    );
    if !args.is_empty() {
        line.push_str(&format!(" --esal {ARGS_EXTRA} {}", shell_quote(&string_list(args))));
    }
    line + &last
}

/// The settings that make a device's animations run, each `0` while an app runs.
const ANIMATIONS: [&str; 3] = ["window_animation_scale", "transition_animation_scale", "animator_duration_scale"];

/// The variable that names the one device to use, by its serial: `adb`'s own.
const CHOSEN: &str = "ANDROID_SERIAL";

/// The `adb` program.
#[derive(Debug, Clone)]
pub struct Adb {
    program: PathBuf,
    /// How long a device whose connection dropped is waited for.
    device_back: Duration,
    /// The devices waited for in vain, until one answers: the next command on it is asked once.
    gone: Arc<Mutex<BTreeSet<String>>>,
    /// How often each device's connection dropped and came back.
    drops: Arc<Mutex<BTreeMap<String, u64>>>,
}

impl Adb {
    pub fn new(program: PathBuf) -> Self {
        Self { program, device_back: DEVICE_BACK, gone: Arc::default(), drops: Arc::default() }
    }

    /// Where the program is.
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// `adb` from the Android SDK: `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, the
    /// SDK's usual place for this OS, else the PATH.
    pub fn find() -> Option<Self> {
        let exe = format!("adb{}", std::env::consts::EXE_SUFFIX);
        let mut sdks: Vec<PathBuf> =
            ["ANDROID_HOME", "ANDROID_SDK_ROOT"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            sdks.push(PathBuf::from(local).join("Android").join("Sdk"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            sdks.push(home.join("Library").join("Android").join("sdk"));
            sdks.push(home.join("Android").join("Sdk"));
        }
        sdks.into_iter()
            .map(|sdk| sdk.join("platform-tools").join(&exe))
            .find(|p| p.is_file())
            .or_else(|| rehearse_process::resolve("adb", Path::new(".")).ok())
            .map(Self::new)
    }

    /// Runs `adb [-s serial] args…` to its end and returns what it printed.
    pub async fn run(&self, serial: Option<&str>, args: &[&str]) -> Result<String, DeviceError> {
        let (stdout, stderr) = self.run_raw(serial, args).await?;
        Ok(format!("{}{}", String::from_utf8_lossy(&stdout), String::from_utf8_lossy(&stderr)))
    }

    /// The same, for output that is not text (`exec-out screencap -p`): its stdout as it came.
    pub async fn run_bytes(&self, serial: Option<&str>, args: &[&str]) -> Result<Vec<u8>, DeviceError> {
        Ok(self.run_raw(serial, args).await?.0)
    }

    async fn run_raw(&self, serial: Option<&str>, args: &[&str]) -> Result<(Vec<u8>, Vec<u8>), DeviceError> {
        let mut all: Vec<String> = Vec::new();
        if let Some(s) = serial {
            all.extend(["-s".to_string(), s.to_string()]);
        }
        all.extend(args.iter().map(|a| a.to_string()));
        let cwd = std::env::temp_dir();
        // An adb server that doesn't answer (a machine under load, one starting again) is waited
        // for and asked again, a little longer each time; the command never reached the device.
        let mut waits = DAEMON_WAITS.iter();
        // So is a device whose connection dropped, as an emulator's does for a second or two.
        let mut dropped = None;
        loop {
            let out = tokio::time::timeout(ADB_LIMIT, rehearse_process::command(&self.program, &all, &cwd).output())
                .await
                .map_err(|_| DeviceError(format!("`adb {}` took over {}s", args.join(" "), ADB_LIMIT.as_secs())))?
                .map_err(|e| DeviceError(format!("can't run {}: {e}", self.program.display())))?;
            if out.status.success() {
                if let Some(s) = serial {
                    if lock(&self.gone).remove(s) || dropped.is_some() {
                        self.dropped(s);
                    }
                }
                return Ok((out.stdout, out.stderr));
            }
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            if let Some(s) = serial.filter(|s| device_away(&text, s)) {
                let since = *dropped.get_or_insert_with(tokio::time::Instant::now);
                if since.elapsed() < self.device_back && !lock(&self.gone).contains(s) {
                    tokio::time::sleep(DEVICE_AGAIN).await;
                    continue;
                }
                lock(&self.gone).insert(s.to_string());
            }
            match waits.next() {
                Some(wait) if daemon_away(&text) => tokio::time::sleep(*wait).await,
                _ => return Err(DeviceError(format!("`adb {}` failed: {}", args.join(" "), text.trim()))),
            }
        }
    }

    /// Counts a drop of a device's connection.
    fn dropped(&self, serial: &str) {
        *lock(&self.drops).entry(serial.to_string()).or_default() += 1;
    }

    /// The serials of the devices ready to use.
    pub async fn devices(&self) -> Result<Vec<String>, DeviceError> {
        Ok(parse_devices(&self.run(None, &["devices"]).await?))
    }

    /// The same, looking again for this long while there is none.
    async fn devices_within(&self, limit: Duration) -> Vec<String> {
        let until = tokio::time::Instant::now() + limit;
        loop {
            let found = self.devices().await.unwrap_or_default();
            if !found.is_empty() || tokio::time::Instant::now() >= until {
                return found;
            }
            tokio::time::sleep(DEVICE_AGAIN).await;
        }
    }
}

/// How long to wait before asking adb again, each time its server didn't answer.
const DAEMON_WAITS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(4)];

/// Whether adb failed for want of its server, not for what it was asked: the client couldn't
/// reach the daemon, or one was starting and not up yet.
fn daemon_away(said: &str) -> bool {
    ["cannot connect to daemon", "daemon not running", "daemon still not running", "failed to start daemon"]
        .iter()
        .any(|s| said.contains(s))
}

/// How long a device whose connection dropped is waited for, and how often it is asked. An emulator's
/// came back within two seconds; a runner under load takes longer.
const DEVICE_BACK: Duration = Duration::from_secs(10);
const DEVICE_AGAIN: Duration = Duration::from_millis(250);
/// How long a run on Android looks for a device when none is there as it starts.
const DEVICE_FOUND: Duration = Duration::from_secs(5);

/// Whether adb had no connection to the device, so the command never reached it. As the connection
/// comes back adb says that the device is offline, that there is none, and that it is offline again.
fn device_away(said: &str, serial: &str) -> bool {
    let missing = format!("device '{serial}' not found");
    said.lines().filter_map(|l| l.trim().split_once(": ")).any(|(_, why)| why == "device offline" || why == missing)
}

/// The serials `adb devices` lists as ready (not offline, not unauthorized).
pub fn parse_devices(out: &str) -> Vec<String> {
    out.lines()
        .skip_while(|l| !l.starts_with("List of devices"))
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            match (parts.next(), parts.next()) {
                (Some(serial), Some("device")) => Some(serial.to_string()),
                _ => None,
            }
        })
        .collect()
}

/// One argument for the device's shell, which `adb shell` hands a single line to.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// A list for `am start --esal`, which splits on commas: each comma in a value escaped.
pub fn string_list(values: &[String]) -> String {
    values.iter().map(|v| v.replace(',', "\\,")).collect::<Vec<_>>().join(",")
}

/// The port in a WebSocket address such as `ws://127.0.0.1:4100/`.
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?']).next()?;
    authority.rsplit_once(':')?.1.parse().ok()
}

/// What the device says of why it can't start an app now, if anything:
/// from `dumpsys user` and `dumpsys trust`. Only the Android user in front
/// counts: another one's screen is always locked while it is behind.
pub fn locked_reason(users: &str, trust: &str) -> Option<String> {
    let current = current_user(trust);
    let users = current.and_then(|id| user_block(users, id)).unwrap_or(users);
    let trust = trust.lines().find(|l| l.contains("(current)")).unwrap_or(trust);
    if users.contains("RUNNING_LOCKED") {
        return Some(
            "the device has not been unlocked since it started, so Android starts no app: unlock it once \
             (or, for an emulator, use one with no screen lock)"
                .into(),
        );
    }
    if trust.contains("deviceLocked=1") {
        return Some("the device's screen is locked: unlock it, or remove its screen lock".into());
    }
    None
}

/// The id of the user in front, from `dumpsys trust`: ` User "staff" (id=10, flags=0x410) (current): …`.
fn current_user(trust: &str) -> Option<u32> {
    let line = trust.lines().find(|l| l.contains("(current)"))?;
    let digits: String = line.split_once("(id=")?.1.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// What `dumpsys user` says of one user: from its `UserInfo{10:` to the next user's.
fn user_block(users: &str, id: u32) -> Option<&str> {
    let rest = &users[users.find(&format!("UserInfo{{{id}:"))?..];
    let end = rest[1..].find("UserInfo{").map_or(rest.len(), |i| i + 1);
    Some(&rest[..end])
}

/// The shell line that puts a person's own setting back as it was: `settings` with no user named
/// is about whoever is in front when it runs.
pub fn restore_user_setting(user: u32, namespace: &str, name: &str, was: &str) -> String {
    if was == "null" {
        format!("settings delete --user {user} {namespace} {name}")
    } else {
        format!("settings put --user {user} {namespace} {name} {}", shell_quote(was))
    }
}

/// The shell line that puts a global setting back as it was: `settings get`
/// says `null` for one never set, which must be deleted, not set to `null`.
pub fn restore_setting(name: &str, was: &str) -> String {
    restore_setting_in("global", name, was)
}

/// Waits, 5s at most, until the screen is turned as `user_rotation` says. The
/// setting returns before the screen turns, and a slow device given back to its
/// sensor by then stays as it was: the next flow would start in landscape.
const TURNED: &str = "for i in $(seq 50); do r=$(settings get system user_rotation); \
     dumpsys window displays 2>/dev/null | grep -q \"mCurrentRotation=ROTATION_$((r * 90))\" && break; sleep 0.1; done";

/// The same, for a setting in another namespace (`secure`, `system`).
pub fn restore_setting_in(namespace: &str, name: &str, was: &str) -> String {
    if was == "null" {
        format!("settings delete {namespace} {name}")
    } else {
        format!("settings put {namespace} {name} {}", shell_quote(was))
    }
}

/// The same, for every user the device has.
pub fn restore_for_all(namespace: &str, name: &str, was: &str) -> String {
    let put = match was {
        "null" => format!("settings delete --user $u {namespace} {name}"),
        _ => format!("settings put --user $u {namespace} {name} {}", shell_quote(was)),
    };
    format!("for u in $(pm list users | sed -nE 's/.*UserInfo\\{{([0-9]+):.*/\\1/p'); do {put}; done")
}

/// The settings that change typed text or cover the screen while a person
/// types, each with the value that turns it off: the spell checker, which
/// marks and corrects words, and autofill, whose suggestions cover elements.
/// The keyboard's own suggestion strip is the keyboard's, with no setting.
pub const TYPING: [(&str, &str, &str); 2] =
    [("secure", "spell_checker_enabled", "0"), ("secure", "autofill_service", "null")];

/// The settings that let the screen go off, or a screen saver and then the lock screen cover it,
/// while a long flow waits: half an hour with no touch, and no screen saver.
pub const AWAKE: [(&str, &str, &str); 2] =
    [("system", "screen_off_timeout", "1800000"), ("secure", "screensaver_enabled", "0")];

/// Whether a person's setting is already as a flow wants it, so nothing is changed or put back.
pub fn already(name: &str, was: &str, wanted: &str) -> bool {
    match name {
        // An autofill service never set is already off; a spell checker never set is on.
        "autofill_service" => was.is_empty() || was == wanted,
        // A screen that stays on longer still is left so.
        "screen_off_timeout" => was.parse::<u64>().is_ok_and(|w| wanted.parse().is_ok_and(|x: u64| w >= x)),
        _ => was == wanted,
    }
}

/// The activity a launcher starts, from `cmd package resolve-activity --brief`.
pub fn parse_activity(out: &str) -> Option<String> {
    out.lines().map(str::trim).rfind(|l| l.contains('/') && !l.contains(' ')).map(str::to_string)
}

/// The short names `permissions:` takes, each with the Android permissions it stands for.
pub const PERMISSIONS: &[(&str, &[&str])] = &[
    ("camera", &["CAMERA"]),
    ("microphone", &["RECORD_AUDIO"]),
    ("location", &["ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION"]),
    ("backgroundLocation", &["ACCESS_BACKGROUND_LOCATION"]),
    ("notifications", &["POST_NOTIFICATIONS"]),
    ("contacts", &["READ_CONTACTS", "WRITE_CONTACTS"]),
    ("calendar", &["READ_CALENDAR", "WRITE_CALENDAR"]),
    ("photos", &["READ_MEDIA_IMAGES", "READ_MEDIA_VIDEO"]),
    ("phone", &["CALL_PHONE", "READ_PHONE_STATE"]),
    ("sms", &["SEND_SMS", "RECEIVE_SMS", "READ_SMS"]),
    ("bluetooth", &["BLUETOOTH_CONNECT", "BLUETOOTH_SCAN"]),
];

/// The Android permissions a name in `permissions:` stands for: a short name
/// from [`PERMISSIONS`], or a full one such as `android.permission.CAMERA`.
pub fn permission_names(name: &str) -> Result<Vec<String>, DeviceError> {
    if name.contains('.') {
        return Ok(vec![name.to_string()]);
    }
    match PERMISSIONS.iter().find(|(short, _)| *short == name) {
        Some((_, list)) => Ok(list.iter().map(|p| format!("android.permission.{p}")).collect()),
        None => Err(DeviceError(format!(
            "`{name}` is not a permission: use {}, or a full name such as android.permission.CAMERA",
            PERMISSIONS.iter().map(|(s, _)| *s).collect::<Vec<_>>().join(", ")
        ))),
    }
}

/// The shell lines that give one permission its answer. `deny` also marks it
/// as the person's final choice, so asking shows no dialog; `ask` clears
/// that mark, so the dialog shows even for an app that kept its state.
pub fn permission_lines(user: u32, package: &str, permission: &str, answer: Permission) -> Vec<String> {
    let what = format!("--user {user} {} {}", shell_quote(package), shell_quote(permission));
    match answer {
        Permission::Allow => vec![format!("pm grant {what}")],
        Permission::Deny => {
            vec![format!("pm revoke {what}"), format!("pm set-permission-flags {what} user-set user-fixed")]
        }
        Permission::Ask => {
            vec![format!("pm revoke {what}"), format!("pm clear-permission-flags {what} user-set user-fixed")]
        }
    }
}

/// The app an app-not-responding dialog is about, from `dumpsys window`'s
/// focus: `mCurrentFocus=Window{4f1 u0 Application Not Responding: dev.x}`.
pub fn anr_showing(window: &str) -> Option<String> {
    named_after(window, "Application Not Responding: ")
}

/// The app any of Android's dialogs about one in trouble is about: that it isn't responding, or
/// that it has stopped (`Application Error: dev.x`).
pub fn trouble_showing(window: &str) -> Option<String> {
    anr_showing(window).or_else(|| named_after(window, "Application Error: "))
}

fn named_after(window: &str, title: &str) -> Option<String> {
    let rest = window.split(title).nth(1)?;
    let package: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
    (!package.is_empty()).then_some(package)
}

/// Whether the window with the focus takes a PIN: the system's credential
/// prompt (`BiometricPrompt`, or `ConfirmLock…` before Android 10), or the
/// lock screen's bouncer (`StatusBar` before Android 11). Not the screen an app's request passes through
/// on its way there, which has no field.
pub fn pin_window_focused(focus: &str) -> bool {
    !focus.contains("ConfirmDeviceCredentialActivity")
        && ["BiometricPrompt", "ConfirmLock", "NotificationShade", "StatusBar", "Bouncer", "Keyguard"]
            .iter()
            .any(|w| focus.contains(w))
}

/// Whether `dumpsys window` says the lock screen is up.
pub fn keyguard_showing(window: &str) -> bool {
    window.contains("isKeyguardShowing=true") || window.contains("mDreamingLockscreen=true")
}

/// What `locksettings verify` says, with no PIN given: that there is no lock.
pub fn has_no_lock(verify: &str) -> bool {
    verify.contains("verified successfully")
}

/// What is installed of an APK: its size and time, by its package and whose it is.
type Installed = BTreeMap<(String, u32), (u64, Option<SystemTime>)>;

/// An Android device or emulator, by its serial. Clones are the same device.
#[derive(Debug, Clone)]
pub struct AndroidDevice {
    adb: Adb,
    serial: String,
    /// The APKs installed by this run, for whom: a changed build is installed again.
    installed: Arc<Mutex<Installed>>,
    /// Whose apps the flow runs here.
    people: Arc<Mutex<people::People>>,
    /// Shell lines that put back what a flow changed on the device (its
    /// screen lock, airplane mode), run last first by `restore`.
    undo: Undo,
}

impl AndroidDevice {
    pub fn new(adb: Adb, serial: String) -> Self {
        let undo = Undo::new(&serial);
        Self { adb, serial, installed: Default::default(), people: Default::default(), undo }
    }

    /// Every device `adb` has ready, whichever `$ANDROID_SERIAL` names. None when there is no `adb`.
    pub async fn connected() -> Vec<AndroidDevice> {
        Self::connected_within(Duration::ZERO).await
    }

    /// The same for a run that needs one, which would fail without: its connection may be coming back.
    pub async fn awaited() -> Vec<AndroidDevice> {
        Self::connected_within(DEVICE_FOUND).await
    }

    async fn connected_within(limit: Duration) -> Vec<AndroidDevice> {
        let Some(adb) = Adb::find() else { return Vec::new() };
        let serials = adb.devices_within(limit).await;
        serials.into_iter().map(|s| AndroidDevice::new(adb.clone(), s)).collect()
    }

    pub fn serial(&self) -> &str {
        &self.serial
    }

    pub(crate) async fn adb(&self, args: &[&str]) -> Result<String, DeviceError> {
        self.adb.run(Some(&self.serial), args).await
    }

    pub(crate) async fn shell(&self, line: &str) -> Result<String, DeviceError> {
        self.adb(&["shell", line]).await
    }

    /// The device's Android API level (31 is Android 12).
    async fn sdk(&self) -> Result<u32, DeviceError> {
        let out = self.shell("getprop ro.build.version.sdk").await?;
        out.trim().parse().map_err(|_| DeviceError(format!("the device's Android version is unknown: {}", out.trim())))
    }

    /// Readies the test providers [`Device::set_location`] feeds, once a
    /// flow: the shell allowed to mock locations, location on, a test
    /// provider in place of each real one. Each put back by `restore`.
    async fn mock_location(&self) -> Result<(), DeviceError> {
        let remove = |p: &str| format!("cmd location providers remove-test-provider {p}");
        if self.undo.has(&remove(LOCATION_PROVIDERS[0])) {
            return Ok(());
        }
        // The shell that feeds them is the first user's, whoever is in front.
        let was = self.shell("appops get --user 0 com.android.shell android:mock_location").await?;
        self.undo.push(format!("appops set --user 0 com.android.shell android:mock_location {}", appop_mode(&was)));
        self.shell("appops set --user 0 com.android.shell android:mock_location allow").await?;
        // Each person's own switch: a user just made can start with it off.
        for user in self.everyone().await? {
            if self.shell(&format!("cmd location is-location-enabled --user {user}")).await?.trim() == "false" {
                self.undo.push(format!("cmd location set-location-enabled false --user {user}"));
                self.shell(&format!("cmd location set-location-enabled true --user {user}")).await?;
            }
        }
        for p in LOCATION_PROVIDERS {
            self.undo.push(remove(p));
            let out = self
                .shell(&format!(
                    "cmd location providers add-test-provider {p} 2>&1 && \
                     cmd location providers set-test-provider-enabled {p} true 2>&1"
                ))
                .await?;
            if out.contains("Exception") || out.contains("Error") {
                return Err(DeviceError(format!("the device would not take a test location for {p}: {}", out.trim())));
            }
        }
        Ok(())
    }

    pub(crate) async fn adb_bytes(&self, args: &[&str]) -> Result<Vec<u8>, DeviceError> {
        self.adb.run_bytes(Some(&self.serial), args).await
    }

    fn package(app: &AppSpec) -> Result<&rehearse_flow::AndroidBuild, DeviceError> {
        app.android.as_ref().ok_or_else(|| DeviceError("the app has no android build".into()))
    }

    /// Installs the app's APK for the one whose it is, unless this run installed the same one already.
    async fn install(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError> {
        let build = Self::package(app)?;
        let user = self.user_of(app).await?;
        let apk = if Path::new(&build.apk).is_absolute() { PathBuf::from(&build.apk) } else { base.join(&build.apk) };
        let meta = std::fs::metadata(&apk).map_err(|_| {
            DeviceError(format!(
                "the app's APK is not at {}: build it with `flutter build apk --target lib/main_rehearse.dart`",
                apk.display()
            ))
        })?;
        let stamp = (meta.len(), meta.modified().ok());
        let key = (build.package.clone(), user);
        if lock(&self.installed).get(&key) == Some(&stamp) {
            return Ok(());
        }
        // Another person has this very build: given to this one too, which leaves theirs running.
        let theirs = lock(&self.installed).iter().any(|((p, _), s)| *p == build.package && *s == stamp);
        let out = if theirs {
            self.shell(&format!("pm install-existing --user {user} {}", shell_quote(&build.package))).await?
        } else {
            let path = apk.to_string_lossy().to_string();
            self.adb(&["install", "-r", "--user", &user.to_string(), &path]).await?
        };
        if !out.contains("Success") && !out.contains("installed for user") {
            return Err(DeviceError(format!("installing {}: {}", apk.display(), out.trim())));
        }
        lock(&self.installed).insert(key, stamp);
        Ok(())
    }

    /// Wakes the device and has its lock screen go, or fails, saying why it can't start an app now. One
    /// started with the screen off, or before the lock screen is gone, connects but draws nothing: its
    /// steps would act on a screen that never changes. A screen that has locked since the flow's PIN opened
    /// it is opened again: a person's lock screen comes up seconds after they do, and one left alone while
    /// the flow's `setup:` ran locks by itself.
    async fn check_unlocked(&self) -> Result<(), DeviceError> {
        let until = tokio::time::Instant::now() + people::UNLOCKING;
        loop {
            // A swipe-only lock screen goes; one with a PIN stays, and is reported when the flow has none.
            let _ = self.shell("input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard").await;
            let users = self.shell("dumpsys user").await?;
            let trust = self.shell("dumpsys trust").await.unwrap_or_default();
            if let Some(why) = locked_reason(&users, &trust) {
                if !self.has_a_pin() || tokio::time::Instant::now() > until {
                    return Err(DeviceError(format!("{}: {why}", self.serial)));
                }
                self.unlock().await?;
            } else if !keyguard_showing(&self.shell("dumpsys window").await.unwrap_or_default()) {
                return Ok(());
            } else if tokio::time::Instant::now() > until {
                return Err(DeviceError(format!(
                    "{}: the lock screen is still up after {}s: unlock the device",
                    self.serial,
                    people::UNLOCKING.as_secs()
                )));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Gives the app's permissions the answers its block lists. A name that
    /// stands for several (`location`) needs only one of them in the app's
    /// manifest; a name none of whose permissions the app uses fails.
    async fn give_permissions(&self, app: &AppSpec, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError> {
        let package = &Self::package(app)?.package;
        let user = self.user_of(app).await?;
        for (name, answer) in answers {
            let mut refused = Vec::new();
            let names = permission_names(name)?;
            for perm in &names {
                for line in permission_lines(user, package, perm, *answer) {
                    if let Err(e) = self.shell(&line).await {
                        refused.push(e.0);
                        break;
                    }
                }
            }
            if refused.len() == names.len() {
                return Err(DeviceError(format!(
                    "permission `{name}`: {} (is it in the app's AndroidManifest.xml?)",
                    refused.join("; ")
                )));
            }
        }
        Ok(())
    }

    /// Wakes the device and, if its lock screen is up, brings up the PIN pad.
    /// Fails when nothing that takes a PIN comes up: typed anyway, the PIN
    /// would go into whatever has the focus, the app's own field included.
    async fn show_pin_pad(&self) -> Result<(), DeviceError> {
        self.shell("input keyevent KEYCODE_WAKEUP").await?;
        let window = self.shell("dumpsys window").await.unwrap_or_default();
        if keyguard_showing(&window) {
            self.shell("wm dismiss-keyguard").await?;
            // The pad slides up; typing before it is there types into nothing.
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
        // An app's own request for the credential comes up a moment after the
        // tap that asked for it, through a screen with no field: typing goes
        // only once a window that takes the PIN has the focus.
        let mut focus = String::new();
        for _ in 0..50 {
            focus = self.shell("dumpsys window | grep mCurrentFocus").await.unwrap_or_default();
            if pin_window_focused(&focus) {
                tokio::time::sleep(Duration::from_millis(300)).await;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(DeviceError(format!(
            "{}: no PIN pad or credential prompt came up, so the PIN was not typed; the focus is on: {}",
            self.serial,
            focus.trim()
        )))
    }

    /// Turns the animations off; returns what they were, to put back.
    async fn animations_off(&self) -> Vec<(String, String)> {
        let mut before = Vec::new();
        for name in ANIMATIONS {
            if let Ok(v) = self.shell(&format!("settings get global {name}")).await {
                let v = v.trim().to_string();
                if v != "0" && v != "0.0" {
                    // Written down before it is changed, for a run killed before it can put it back.
                    self.undo.push(restore_setting(name, &v));
                    let _ = self.shell(&format!("settings put global {name} 0")).await;
                    before.push((name.to_string(), v));
                }
            }
        }
        before
    }

    /// Turns off, for one person, what changes typed text or covers the screen ([`TYPING`], [`AWAKE`]),
    /// written down to put back when the flow ends.
    async fn calm(&self, user: u32) {
        let wanted: Vec<_> = TYPING.iter().chain(&AWAKE).collect();
        let ask: Vec<String> = wanted
            .iter()
            .map(|(namespace, name, _)| format!("settings get --user {user} {namespace} {name}"))
            .collect();
        let Ok(said) = self.shell(&ask.join("; ")).await else { return };
        let said: Vec<&str> = said.lines().map(str::trim).collect();
        if said.len() != wanted.len() {
            return;
        }
        for ((namespace, name, value), was) in wanted.into_iter().zip(said) {
            if already(name, was, value) {
                continue;
            }
            self.undo.push(restore_user_setting(user, namespace, name, was));
            let _ = self.shell(&format!("settings put --user {user} {namespace} {name} {value}")).await;
        }
    }

    /// This machine's port, opened on the device as its own. The run's was chosen as free here, and the
    /// device can have it in use for a moment (a connection going out takes any): asked again until it hasn't.
    async fn reverse(&self, port: u16) -> Result<(), DeviceError> {
        let rule = format!("tcp:{port}");
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            match self.adb(&["reverse", &rule, &rule]).await {
                Err(e) if e.0.contains("Address already in use") && tokio::time::Instant::now() < until => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                other => return other.map(|_| ()),
            }
        }
    }

    /// The process of one person's app.
    async fn pid_of(&self, package: &str, user: u32) -> Result<Option<u32>, DeviceError> {
        Ok(process_of(&self.shell(&processes_line(package)).await?, user))
    }

    /// The activity a launcher starts a person's app with.
    async fn launcher_activity(&self, package: &str, user: u32) -> Result<String, DeviceError> {
        let found = self
            .shell(&format!(
                "cmd package resolve-activity --brief --user {user} -c android.intent.category.LAUNCHER {}",
                shell_quote(package)
            ))
            .await?;
        parse_activity(&found)
            .ok_or_else(|| DeviceError(format!("{package} has no activity a launcher can start: {}", found.trim())))
    }
}

#[async_trait]
impl Device for AndroidDevice {
    fn platform(&self) -> &str {
        "android"
    }

    fn serial(&self) -> Option<&str> {
        Some(&self.serial)
    }

    fn drops(&self) -> u64 {
        lock(&self.adb.drops).get(&self.serial).copied().unwrap_or_default()
    }

    fn chosen_by(&self) -> Option<&str> {
        Some(CHOSEN)
    }

    fn is_chosen(&self) -> Option<bool> {
        std::env::var(CHOSEN).ok().filter(|v| !v.is_empty()).map(|c| c == self.serial)
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.android.is_some()
    }

    fn starts_from_links(&self) -> bool {
        true
    }

    async fn clear_state(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError> {
        // Before anything is installed: a locked device takes the app but won't run it.
        self.check_unlocked().await?;
        let package = &Self::package(app)?.package;
        let user = self.user_of(app).await?;
        if self.several_people() {
            // `pm clear --user` ends the app for everyone (seen on Android 15), and another person's is to
            // go on running. Taken from this one and given back, it is as new, and only theirs. Not there yet: no matter.
            let _ = self.shell(&format!("pm uninstall --user {user} {}", shell_quote(package))).await;
            lock(&self.installed).remove(&(package.clone(), user));
            return self.install(app, base).await;
        }
        self.install(app, base).await?;
        let out = self.shell(&format!("pm clear --user {user} {}", shell_quote(package))).await?;
        if !out.contains("Success") {
            return Err(DeviceError(format!("`pm clear {package}`: {}", out.trim())));
        }
        Ok(())
    }

    async fn launch(&self, app: &AppSpec, l: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let package = Self::package(app)?.package.clone();
        let user = self.user_of(app).await?;
        if self.several_people() {
            // Android starts no app for someone who is behind.
            self.bring_user(user).await?;
        }
        self.check_unlocked().await?;
        self.install(app, &l.base).await?;
        self.started_package(&package);
        let port = port_of(&l.endpoint.url)
            .ok_or_else(|| DeviceError(format!("no port in the run's address {}", l.endpoint.url)))?;
        self.reverse(port).await?;
        self.shell(&format!("am force-stop --user {user} {}", shell_quote(&package))).await?;
        let activity = self.launcher_activity(&package, user).await?;

        self.give_permissions(app, &app.permissions).await?;
        if let Some(locale) = &l.locale {
            // The app's own language (Android 13 and later), as a person sets it in Settings; put back at the end.
            let pkg = shell_quote(&package);
            let back = format!("cmd locale set-app-locales {pkg} --user {user} --locales ''");
            self.undo.remove(&back);
            self.undo.push(back);
            let out = self
                .shell(&format!("cmd locale set-app-locales {pkg} --user {user} --locales {}", shell_quote(locale)))
                .await?;
            if out.contains("Exception") || out.contains("Unknown") {
                return Err(DeviceError(format!("setting {package}'s language to {locale}: {}", out.trim())));
            }
        }
        let animations = self.animations_off().await;
        self.calm(user).await;
        let opened = match &l.link {
            Some(link) => Opened::Link { link, package: &package },
            None => Opened::Activity(&activity),
        };
        let line = start_command(user, opened, &l.endpoint.url, &l.endpoint.token, &l.name, &l.args);
        // A failure of `am` comes as adb's, which repeats the line: only `am`'s own words are told.
        let started = match self.shell(&line).await {
            Ok(out) => out,
            Err(e) => match am_said(&e.0) {
                Some(said) => said.to_string(),
                None => return Err(e),
            },
        };
        if started.contains("Error") {
            return Err(DeviceError(match &l.link {
                Some(link) => format!("{package} has nothing that opens {link}: {}", started.trim()),
                None => format!("`am start` for {activity}: {}", started.trim()),
            }));
        }

        let mut pid = None;
        for _ in 0..50 {
            pid = self.pid_of(&package, user).await?;
            if pid.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let pid = pid.ok_or_else(|| DeviceError(format!("{package} started, but no process of it is running")))?;

        let output: Arc<Mutex<VecDeque<String>>> = Default::default();
        let logcat = self.follow_log(pid, &output);
        let running = Box::new(AndroidRunning {
            device: self.clone(),
            package,
            user,
            pid,
            port,
            animations,
            undo: self.undo.clone(),
            logcat: Mutex::new(logcat),
            output,
            stopped: Mutex::new(false),
        });
        if app.driver != rehearse_flow::AppDriver::Outside {
            return Ok(running);
        }
        // No driver inside: UIAutomator reads the screen the app is on, in front.
        match system::SystemDriver::new(self.clone(), self.undo.clone()).await {
            Ok(d) => Ok(Box::new(rehearse_ports::WithDriver { running, driver: Arc::new(d) })),
            Err(e) => {
                let _ = running.stop().await;
                Err(DeviceError(format!("the outside driver: {}", e.message)))
            }
        }
    }

    async fn open_ports(&self, ports: &[u16]) -> Result<(), DeviceError> {
        for p in ports {
            let rule = format!("tcp:{p}");
            self.adb(&["reverse", &rule, &rule]).await?;
        }
        Ok(())
    }

    async fn close_ports(&self, ports: &[u16]) {
        for p in ports {
            let _ = self.adb(&["reverse", "--remove", &format!("tcp:{p}")]).await;
        }
    }

    async fn prepare_users(&self, names: &[String]) -> Result<(), DeviceError> {
        self.ready_people(names).await
    }

    /// Sets the flow's PIN as the screen lock of each person it is about, where they have none, and
    /// clears it in `restore`. One who has a lock keeps it, and only when the flow's PIN is that
    /// lock's. A screen that is locked is then unlocked with it.
    async fn prepare(&self, spec: &DeviceSpec) -> Result<(), DeviceError> {
        let Some(pin) = &spec.pin else { return Ok(()) };
        let quoted = shell_quote(pin);
        for user in self.everyone().await? {
            let verify = self.shell(&format!("locksettings verify --user {user} 2>&1 || true")).await?;
            if has_no_lock(&verify) {
                self.undo.push("wm dismiss-keyguard".into());
                self.undo.push("input keyevent KEYCODE_WAKEUP".into());
                self.undo.push(format!("locksettings clear --old {quoted} --user {user}"));
                self.shell(&format!("locksettings set-pin --user {user} {quoted}")).await?;
                continue;
            }
            let ours = self.shell(&format!("locksettings verify --old {quoted} --user {user} 2>&1 || true")).await?;
            if !has_no_lock(&ours) {
                return Err(DeviceError(format!(
                    "{} already has a screen lock, and the flow's PIN is not it: remove the device's lock, \
                     or give the flow its PIN; if a run that was killed set it, `rehearse devices restore` takes it off",
                    self.serial
                )));
            }
        }
        self.keep_pin(pin);
        self.unlock().await
    }

    async fn bring_person(&self, app: &AppSpec) -> Result<(), DeviceError> {
        self.bring_user(self.user_of(app).await?).await
    }

    fn has_system_screens(&self) -> bool {
        true
    }

    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        let driver =
            system::SystemDriver::new(self.clone(), self.undo.clone()).await.map_err(|e| DeviceError(e.message))?;
        Ok(Arc::new(driver))
    }

    async fn enter_pin(&self, pin: &str) -> Result<(), DeviceError> {
        self.show_pin_pad().await?;
        // The lock screen's pad is tapped; the system's prompt over an app has a field, which is typed in.
        if keyguard_showing(&self.shell("dumpsys window").await?) {
            if self.is_the_flows(pin) {
                // It does open the lock: the step is done once the screen is open, not once the PIN is in.
                return self.unlock().await;
            }
            if self.tap_pin(pin, Duration::from_secs(3)).await? {
                return Ok(());
            }
        }
        let typed = input_text(pin).map_err(|e| DeviceError(e.message))?;
        self.shell(&format!("input text {typed}")).await?;
        self.shell("input keyevent KEYCODE_ENTER").await?;
        Ok(())
    }

    async fn restore(&self) {
        self.forget_people().await;
        for line in self.undo.take_all().iter() {
            let _ = self.shell(line).await;
        }
    }

    fn device_steps(&self) -> &[DeviceStep] {
        &[DeviceStep::Location, DeviceStep::Orientation, DeviceStep::DarkMode, DeviceStep::Window, DeviceStep::AddMedia]
    }

    /// Android 12 and later: the system's own test providers, which the shell
    /// may feed (a phone's GPS and network locations replaced, as a
    /// mock-location app does), put back at the end. An older emulator: its
    /// console's GPS fix. An older phone can't be told.
    async fn set_location(&self, place: Place) -> Result<(), DeviceError> {
        let at = format!("{},{}", place.latitude, place.longitude);
        if self.sdk().await? < 31 {
            if !self.serial.starts_with("emulator-") {
                return Err(DeviceError("a phone is told where it is from Android 12 on; this one is older".into()));
            }
            let (lon, lat) = (place.longitude.to_string(), place.latitude.to_string());
            let out = self.adb(&["emu", "geo", "fix", &lon, &lat]).await?;
            if out.contains("KO") {
                return Err(DeviceError(format!("the emulator refused the location: {}", out.trim())));
            }
            return Ok(());
        }
        self.mock_location().await?;
        for p in LOCATION_PROVIDERS {
            let out = self
                .shell(&format!("cmd location providers set-test-provider-location {p} --location {at} 2>&1"))
                .await?;
            if out.contains("Exception") || out.contains("Error") {
                return Err(DeviceError(format!("the device refused the location for {p}: {}", out.trim())));
            }
        }
        Ok(())
    }

    /// Rotation by hand, not by the sensor, put back at the end. It is the screen's and no one's own: at a
    /// switch of users Android writes it into the settings of the one who comes. So in a
    /// flow of several people it is put back for them all.
    async fn set_orientation(&self, orientation: Orientation) -> Result<(), DeviceError> {
        let rotation = match orientation {
            Orientation::Portrait => "0",
            Orientation::Landscape => "1",
        };
        for (name, value) in [("accelerometer_rotation", "0"), ("user_rotation", rotation)] {
            let was = self.shell(&format!("settings get system {name}")).await?;
            let line = match self.several_people() {
                true => restore_for_all("system", name, was.trim()),
                false => restore_setting_in("system", name, was.trim()),
            };
            self.undo.remove(&line);
            self.undo.push(line);
            // Undone between the two: turned back first, then the sensor again.
            if name == "accelerometer_rotation" && !self.undo.has(TURNED) {
                self.undo.push(TURNED.into());
            }
            self.shell(&format!("settings put system {name} {value}")).await?;
        }
        Ok(())
    }

    async fn set_dark_mode(&self, on: bool) -> Result<(), DeviceError> {
        let was = self.shell("cmd uimode night").await?;
        let user = self.front_user().await?;
        let back = restore_dark_mode(user, was.contains("yes"));
        self.undo.remove(&back);
        self.undo.push(back);
        self.shell(&format!("cmd uimode night {}", if on { "yes" } else { "no" })).await?;
        Ok(())
    }

    async fn dark_mode(&self) -> Option<bool> {
        let out = self.shell("cmd uimode night").await.ok()?;
        Some(out.contains("Night mode: yes"))
    }

    /// The screen's size: a phone's app fills it. Put back at the end.
    async fn resize(&self, _app: &AppSpec, _running: &dyn Running, width: u32, height: u32) -> Result<(), DeviceError> {
        let density = system::parse_density(&self.shell("wm density").await?).unwrap_or(160.0) / 160.0;
        let (w, h) = ((f64::from(width) * density).round() as u32, (f64::from(height) * density).round() as u32);
        self.undo.remove("wm size reset");
        self.undo.push("wm size reset".into());
        self.shell(&format!("wm size {w}x{h}")).await?;
        // Done when the device says so: `wm size` can return before the size
        // holds, and a reset that came first would leave it in place.
        let want = format!("Override size: {w}x{h}");
        for _ in 0..50 {
            if self.shell("wm size").await?.contains(&want) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(DeviceError(format!("the screen did not take the size {w}x{h} within 5s")))
    }

    /// Into `Pictures/Rehearse`, where the gallery finds them; the folder goes at the end.
    async fn add_media(&self, files: &[PathBuf]) -> Result<(), DeviceError> {
        const FOLDER: &str = "/sdcard/Pictures/Rehearse";
        if self.several_people() && self.front_user().await? != self.user_of(&AppSpec::default()).await? {
            return Err(DeviceError(
                "pictures go in the gallery of the device's first user alone: Android lets no one from outside into \
                 another's files"
                    .into(),
            ));
        }
        let gone = format!("rm -rf {FOLDER}");
        self.undo.remove(&gone);
        self.undo.push(gone);
        for f in files {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let on_device = format!("{FOLDER}/{name}");
            let local = f.to_string_lossy().into_owned();
            let out = self.adb(&["push", &local, &on_device]).await?;
            if !out.contains("pushed") {
                return Err(DeviceError(format!("putting {name} on the device: {}", out.trim())));
            }
            // Android 11 and later index it as it lands; older ones when told.
            let _ = self
                .shell(&format!(
                    "am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d {}",
                    shell_quote(&format!("file://{on_device}"))
                ))
                .await;
        }
        Ok(())
    }

    /// `screenrecord`, in parts of three minutes (its limit) one after another.
    async fn record(&self) -> Result<Box<dyn Recording>, DeviceError> {
        let gone = format!("rm -f {VIDEO_PREFIX}*.mp4");
        self.undo.remove(&gone);
        self.undo.push(gone.clone());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (adb, serial, stopping) = (self.adb.clone(), self.serial.clone(), stop.clone());
        let task = tokio::spawn(async move {
            let mut parts = Vec::new();
            for i in 0.. {
                let file = format!("{VIDEO_PREFIX}{i}.mp4");
                let args: Vec<String> =
                    ["-s", &serial, "shell", "screenrecord", "--bit-rate", "4000000", "--time-limit", "180", &file]
                        .iter()
                        .map(|s| s.to_string())
                        .collect();
                let Ok(mut child) = rehearse_process::command(&adb.program, &args, &std::env::temp_dir()).spawn()
                else {
                    break;
                };
                let _ = child.wait().await;
                parts.push(file);
                if stopping.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
            }
            parts
        });
        // Running before the flow goes on: a short flow would stop it before it started.
        let mut started = false;
        for _ in 0..50 {
            if !self.shell("pidof screenrecord || true").await?.trim().is_empty() {
                started = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !started {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            return Err(DeviceError("screenrecord did not start within 5s".into()));
        }
        Ok(Box::new(AndroidRecording { device: self.clone(), undo: self.undo.clone(), gone, stop, task }))
    }

    async fn blocking_dialog(&self) -> Option<String> {
        let window = self.shell("dumpsys window | grep mCurrentFocus || true").await.ok()?;
        anr_showing(&window).map(|p| {
            format!("Android shows that {p} isn't responding (`system: {{ dismiss: anr }}` answers it with Wait)")
        })
    }

    /// The launcher's own intent: Android brings the app's task forward, as it is, without starting it again.
    async fn bring_forward(&self, app: &AppSpec) -> Result<(), DeviceError> {
        let package = &Self::package(app)?.package;
        let user = self.user_of(app).await?;
        if self.several_people() {
            self.bring_user(user).await?;
        }
        let activity = self.launcher_activity(package, user).await?;
        let out = self
            .shell(&format!(
                "am start -W --user {user} -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n {}",
                shell_quote(&activity)
            ))
            .await?;
        if out.contains("Error") {
            return Err(DeviceError(format!("bringing {package} forward: {}", out.trim())));
        }
        if self.several_people() && app.driver == rehearse_flow::AppDriver::Outside {
            self.wait_until_seen().await;
        }
        Ok(())
    }

    async fn open_link(&self, app: &AppSpec, _running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError> {
        let package = &Self::package(app)?.package;
        let user = self.user_of(app).await?;
        let out = self
            .shell(&format!(
                "am start -W --user {user} -a android.intent.action.VIEW -d {} {}",
                shell_quote(link),
                shell_quote(package)
            ))
            .await?;
        if out.contains("Error") {
            return Err(DeviceError(format!("{package} has nothing that opens {link}: {}", out.trim())));
        }
        Ok(())
    }

    /// As Android does under memory pressure: the app sent to the background,
    /// then its process ended, so that starting it again restores what it saved.
    async fn kill_app(&self, app: &AppSpec, running: &dyn Running) -> Result<(), DeviceError> {
        let package = Self::package(app)?.package.clone();
        let user = self.user_of(app).await?;
        self.shell("input keyevent KEYCODE_HOME").await?;
        // Asked again until it ends: `am kill` passes over an app Android hasn't
        // put in the background yet, which takes a slow device a while.
        let until = tokio::time::Instant::now() + Duration::from_secs(15);
        while tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(800)).await;
            self.shell(&format!("am kill --user {user} {}", shell_quote(&package))).await?;
            tokio::time::sleep(Duration::from_millis(200)).await;
            if self.pid_of(&package, user).await?.is_none() {
                // Put back what starting it changed (its port, the animations), as a stop does.
                let _ = running.stop().await;
                return Ok(());
            }
        }
        Err(DeviceError(format!("{package} kept running in the background: it may hold a foreground service")))
    }

    async fn set_permissions(&self, app: &AppSpec, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError> {
        self.give_permissions(app, answers).await
    }
}

/// The line that gives a person their dark mode back: `cmd uimode` sets that of whoever is in front,
/// so one who is behind has it written in their settings, for when they come back.
pub fn restore_dark_mode(user: u32, was: bool) -> String {
    let (word, number) = if was { ("yes", 2) } else { ("no", 1) };
    format!(
        "if [ \"$(am get-current-user)\" = {user} ]; then cmd uimode night {word}; \
         else settings put --user {user} secure ui_night_mode {number}; fi"
    )
}

/// The location providers a test location replaces: satellites, and the network's.
const LOCATION_PROVIDERS: [&str; 2] = ["gps", "network"];

/// An app operation's mode, from `appops get`: `allow`, `ignore`, `deny`, or
/// `default` when the app has none set.
fn appop_mode(out: &str) -> &'static str {
    let mode = out.split_once(':').map(|(_, m)| m.trim()).unwrap_or("");
    ["allow", "ignore", "deny", "foreground"].into_iter().find(|m| mode.starts_with(m)).unwrap_or("default")
}
/// Where a flow's video is recorded on the device, part by part.
const VIDEO_PREFIX: &str = "/sdcard/rehearse-video-";

#[derive(Debug)]
struct AndroidRecording {
    device: AndroidDevice,
    undo: Undo,
    /// The line that removes the parts, which `finish` does itself.
    gone: String,
    stop: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::JoinHandle<Vec<String>>,
}

#[async_trait]
impl Recording for AndroidRecording {
    async fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError> {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        // An interrupt, not a kill: screenrecord then writes out the end of the file.
        let _ = self.device.shell("pkill -INT screenrecord").await;
        let parts = tokio::time::timeout(Duration::from_secs(15), self.task)
            .await
            .map_err(|_| DeviceError("the recording did not stop".into()))?
            .map_err(|e| DeviceError(e.to_string()))?;
        let mut videos = Vec::new();
        for part in &parts {
            let bytes = self.device.adb_bytes(&["exec-out", "cat", part]).await?;
            if !bytes.is_empty() {
                videos.push(bytes);
            }
        }
        let _ = self.device.shell(&self.gone).await;
        self.undo.remove(&self.gone);
        Ok(videos)
    }
}

const KEEP_LINES: usize = 5000;

impl AndroidDevice {
    /// Follows `logcat` for one process: what the app's Dart code printed
    /// before the driver connected, and every error (a Java crash among them).
    fn follow_log(&self, pid: u32, output: &Arc<Mutex<VecDeque<String>>>) -> Option<Child> {
        let args: Vec<String> =
            ["-s", &self.serial, "logcat", &format!("--pid={pid}"), "-v", "tag", "flutter:V", "*:E"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let mut child = rehearse_process::command(&self.adb.program, &args, &std::env::temp_dir()).spawn().ok()?;
        if let Some(out) = child.stdout.take() {
            let o = output.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    if l.starts_with("--------- beginning of") {
                        continue;
                    }
                    let mut q = lock(&o);
                    if q.len() == KEEP_LINES {
                        q.pop_front();
                    }
                    q.push_back(l);
                }
            });
        }
        Some(child)
    }
}

#[derive(Debug)]
struct AndroidRunning {
    device: AndroidDevice,
    package: String,
    /// Whose it is: another person's of the same package is not touched.
    user: u32,
    pid: u32,
    port: u16,
    animations: Vec<(String, String)>,
    undo: Undo,
    logcat: Mutex<Option<Child>>,
    output: Arc<Mutex<VecDeque<String>>>,
    stopped: Mutex<bool>,
}

impl AndroidRunning {
    /// Counts a drop of the device's connection that no command met: the app's log, which `adb`
    /// follows as long as the app runs, ends with the connection. Asked once the device has answered.
    fn note_a_drop(&self) {
        let mut log = lock(&self.logcat);
        if log.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_)))) {
            *log = None;
            self.device.adb.dropped(&self.device.serial);
        }
    }
}

#[async_trait]
impl Running for AndroidRunning {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    async fn exited(&self) -> Option<String> {
        if *lock(&self.stopped) {
            return Some("stopped".into());
        }
        let mut now = self.device.pid_of(&self.package, self.user).await;
        if now.is_err() {
            // The question itself may have been cut off with the device's connection: asked again,
            // it waits for that to come back.
            now = self.device.pid_of(&self.package, self.user).await;
        }
        if now.is_ok() {
            self.note_a_drop();
        }
        match now {
            Ok(Some(p)) if p == self.pid => None,
            Ok(Some(p)) => Some(format!("its process {} ended, and another ({p}) took its place", self.pid)),
            Ok(None) => Some(format!("its process {} ended", self.pid)),
            Err(e) => Some(format!("the device stopped answering: {e}")),
        }
    }

    async fn stop(&self) -> Result<(), DeviceError> {
        {
            let mut stopped = lock(&self.stopped);
            if *stopped {
                return Ok(());
            }
            *stopped = true;
        }
        let result = self
            .device
            .shell(&format!("am force-stop --user {} {}", self.user, shell_quote(&self.package)))
            .await
            .map(|_| ());
        if result.is_ok() {
            self.note_a_drop();
        }
        let _ = self.device.adb(&["reverse", "--remove", &format!("tcp:{}", self.port)]).await;
        for (name, value) in &self.animations {
            let line = restore_setting(name, value);
            let _ = self.device.shell(&line).await;
            self.undo.remove(&line);
        }
        let child = lock(&self.logcat).take();
        if let Some(mut c) = child {
            let _ = c.kill().await;
        }
        result
    }

    fn take_output(&self) -> Vec<String> {
        lock(&self.output).drain(..).collect()
    }
}

/// Puts back what runs that were killed left on the devices attached now,
/// from their records under [`state_dir`]. Says what it did, a line per device.
pub async fn restore_left() -> Vec<String> {
    let left = pending(&state_dir());
    if left.is_empty() {
        return vec!["No device has anything a run left to put back.".into()];
    }
    let Some(adb) = Adb::find() else {
        return vec!["Runs left changes to put back, and there is no adb to reach their devices.".into()];
    };
    let attached = adb.devices().await.unwrap_or_default();
    let mut out = Vec::new();
    for (serial, lines, path) in left {
        if !attached.contains(&serial) {
            out.push(format!("{serial}: not attached; attach it (or start the emulator) and run this again"));
            continue;
        }
        let mut failed = Vec::new();
        for line in &lines {
            if let Err(e) = adb.run(Some(&serial), &["shell", line]).await {
                failed.push(e.0);
            }
        }
        let _ = std::fs::remove_file(&path);
        if failed.is_empty() {
            out.push(format!("{serial}: put back {} change{}", lines.len(), if lines.len() == 1 { "" } else { "s" }));
        } else {
            out.push(format!("{serial}: put back what it could; these failed: {}", failed.join("; ")));
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn an_adb_server_away_is_told_from_a_command_that_failed() {
        // As a soak on a loaded machine saw them (#47).
        for away in [
            "* daemon still not running\nadb.exe: cannot connect to daemon at tcp:5037: cannot connect to 127.0.0.1:5037",
            "* daemon not running; starting now at tcp:5037\n* failed to start daemon\nadb.exe: cannot connect to daemon",
            "adb: failed to run abb_exec. Error: cannot connect to daemon at tcp:5037",
        ] {
            assert!(daemon_away(away), "{away}");
        }
        for failed in
            ["adb: device 'emulator-5556' not found", "Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]", "error: closed"]
        {
            assert!(!daemon_away(failed), "{failed}");
        }
    }

    /// An `adb` that fails with `said` the first `n` times it runs, then lists a device.
    #[cfg(windows)]
    fn flaky_adb(dir: &Path, n: usize, said: &str) -> PathBuf {
        adb_that(dir, n, &format!("echo {said} 1>&2\r\n  exit /b 1"))
    }

    /// An `adb` that does `first` the first `n` times it runs, then lists a device.
    #[cfg(windows)]
    fn adb_that(dir: &Path, n: usize, first: &str) -> PathBuf {
        let count = dir.join("count");
        std::fs::write(&count, "").unwrap();
        let script = dir.join("adb.cmd");
        std::fs::write(
            &script,
            // Windows' own `find`, by its path: a shell such as Git Bash puts another first.
            format!(
                "@echo off\r\necho x>> \"{c}\"\r\nfor /f %%a in ('type \"{c}\" ^| %SystemRoot%\\System32\\find.exe /c \"x\"') do set n=%%a\r\nif %n% LEQ {n} (\r\n  {first}\r\n)\r\necho List of devices attached\r\necho emulator-5554	device\r\n",
                c = count.display()
            ),
        )
        .unwrap();
        script
    }

    /// How many times it ran.
    #[cfg(windows)]
    fn tries(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("count")).unwrap().lines().count()
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_is_asked_again_while_the_adb_server_is_away() {
        let away = "adb.exe: cannot connect to daemon at tcp:5037";
        let dir = tempfile::tempdir().unwrap();
        let adb = Adb::new(flaky_adb(dir.path(), 2, away));
        assert_eq!(adb.devices().await.unwrap(), ["emulator-5554"], "the third try answers");
        let adb = Adb::new(flaky_adb(dir.path(), 5, away));
        let e = adb.devices().await.unwrap_err().0;
        assert!(e.contains("cannot connect to daemon"), "given up after three tries: {e}");
    }

    #[test]
    fn a_device_whose_connection_dropped_is_told_from_a_command_that_failed() {
        // As adb 37 says them while an emulator's connection comes back, a second or two (#156).
        for away in ["adb: device offline", "adb.exe: device offline\r\n", "adb: device 'emulator-5554' not found"] {
            assert!(device_away(away, "emulator-5554"), "{away}");
        }
        for failed in [
            "adb: device 'emulator-5556' not found",
            "error: closed",
            "Error: the printer is a device offline since Monday",
            "adb: device unauthorized.",
        ] {
            assert!(!device_away(failed, "emulator-5554"), "{failed}");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_is_asked_again_while_the_devices_connection_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let adb = Adb::new(flaky_adb(dir.path(), 3, "adb.exe: device offline"));
        let device = AndroidDevice::new(adb.clone(), "emulator-5554".into());
        assert_eq!(device.drops(), 0);
        assert!(adb.run(Some("emulator-5554"), &["shell", "id"]).await.is_ok(), "the fourth try answers");
        assert_eq!(tries(dir.path()), 4);
        assert_eq!(device.drops(), 1, "counted once, however often it was asked");
        assert!(adb.run(Some("emulator-5554"), &["shell", "id"]).await.is_ok());
        assert_eq!(device.drops(), 1, "and not again while it answers");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_run_that_starts_as_the_connection_comes_back_finds_its_device() {
        let none = "echo List of devices attached\r\n  exit /b 0";
        let dir = tempfile::tempdir().unwrap();
        let adb = Adb::new(adb_that(dir.path(), 2, none));
        assert_eq!(adb.devices_within(Duration::from_secs(5)).await, ["emulator-5554"], "the third look finds it");
        let adb = Adb::new(adb_that(dir.path(), 2, none));
        assert!(adb.devices_within(Duration::ZERO).await.is_empty(), "one look where none is awaited");
        assert_eq!(tries(dir.path()), 1);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_device_that_stays_away_is_waited_for_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut adb = Adb::new(flaky_adb(dir.path(), 1000, "adb.exe: device 'R58M' not found"));
        adb.device_back = Duration::from_secs(1);
        let e = adb.run(Some("R58M"), &["shell", "id"]).await.unwrap_err().0;
        assert!(e.contains("device 'R58M' not found"), "{e}");
        let waited = tries(dir.path());
        assert!(waited > 1, "it was asked again");
        // A phone unplugged mid-run: what tidies up after the flow, in many commands, doesn't wait for each.
        assert!(adb.clone().run(Some("R58M"), &["shell", "id"]).await.is_err());
        assert_eq!(tries(dir.path()), waited + 1);
    }

    #[test]
    fn a_pin_is_typed_only_once_a_window_that_takes_it_has_the_focus() {
        let shown = "  mCurrentFocus=Window{155e51d u0 BiometricPrompt}";
        let on_the_way = "  mCurrentFocus=Window{eb31c2a u0 com.android.settings/com.android.settings.password.ConfirmDeviceCredentialActivity}";
        let app = "  mCurrentFocus=Window{e49c50e u0 dev.rehearse.examples.team.manager/dev.rehearse.examples.team.MainActivity}";
        assert!(pin_window_focused(shown));
        assert!(!pin_window_focused(on_the_way), "no field yet");
        assert!(!pin_window_focused(app));
        assert!(pin_window_focused("mCurrentFocus=Window{1 u0 NotificationShade}"), "the lock screen's bouncer");
        assert!(pin_window_focused("mCurrentFocus=Window{1 u0 StatusBar}"), "the same, before Android 11");
        assert!(!pin_window_focused("mCurrentFocus=null"));
    }

    #[test]
    fn the_mode_an_app_operation_had() {
        assert_eq!(appop_mode("MOCK_LOCATION: allow; time=+2m ago"), "allow");
        assert_eq!(appop_mode("MOCK_LOCATION: ignore"), "ignore");
        assert_eq!(appop_mode("No operations."), "default");
    }

    #[test]
    fn devices_ready_to_use() {
        let out = "* daemon started successfully\nList of devices attached\nemulator-5554\tdevice\n\
                   R58M\tunauthorized\n192.168.1.4:5555\toffline\nPIXEL7\tdevice product:x model:Pixel_7\n\n";
        assert_eq!(parse_devices(out), ["emulator-5554", "PIXEL7"]);
        assert!(parse_devices("List of devices attached\n\n").is_empty());
    }

    #[test]
    fn arguments_reach_the_device_shell_as_one_word_each() {
        assert_eq!(shell_quote("plain"), "'plain'");
        assert_eq!(shell_quote("it's; rm -rf /"), "'it'\\''s; rm -rf /'");
        assert_eq!(shell_quote("$HOME `x`"), "'$HOME `x`'");
    }

    #[test]
    fn a_list_for_am_start_escapes_its_commas() {
        let v = vec!["REHEARSE_URL=ws://127.0.0.1:4100/".to_string(), "--names=a,b".to_string()];
        assert_eq!(string_list(&v), "REHEARSE_URL=ws://127.0.0.1:4100/,--names=a\\,b");
    }

    #[test]
    fn the_start_line_carries_the_settings_as_extras() {
        let line =
            start_command(0, Opened::Activity("dev.x/.MainActivity"), "ws://127.0.0.1:4100/", "t0k", "till", &[]);
        assert_eq!(
            line,
            "am start -W --user 0 -n 'dev.x/.MainActivity' --es REHEARSE_URL 'ws://127.0.0.1:4100/' \
             --es REHEARSE_TOKEN 't0k' --es REHEARSE_NAME 'till'"
        );
        let with_args =
            start_command(10, Opened::Activity("a/.B"), "u", "t", "n", &["--server=x".into(), "a,b".into()]);
        assert!(with_args.starts_with("am start -W --user 10 -n 'a/.B'"), "{with_args}");
        assert!(with_args.ends_with(" --esal REHEARSE_ARGS '--server=x,a\\,b'"), "{with_args}");
    }

    #[test]
    fn a_failed_start_is_told_in_ams_words_without_the_line() {
        let failure = "`adb shell am start -d 'x://a' --es REHEARSE_TOKEN 't0k3n' 'dev.x'` failed: Starting: Intent { }\n\
                       Error: Activity not started, unable to resolve Intent { }";
        assert_eq!(am_said(failure), Some("Error: Activity not started, unable to resolve Intent { }"));
        assert_eq!(am_said("`adb shell am start` took over 60s"), None);
    }

    #[test]
    fn a_link_starts_the_app_with_the_settings_before_the_package() {
        let opened = Opened::Link { link: "x://a?b=1&c=2", package: "dev.x" };
        assert_eq!(
            start_command(0, opened, "u", "t", "n", &["--demo".into()]),
            "am start -W --user 0 -a android.intent.action.VIEW -d 'x://a?b=1&c=2' --es REHEARSE_URL 'u' \
             --es REHEARSE_TOKEN 't' --es REHEARSE_NAME 'n' --esal REHEARSE_ARGS '--demo' 'dev.x'"
        );
    }

    #[test]
    fn the_port_of_the_runs_address() {
        assert_eq!(port_of("ws://127.0.0.1:4100/"), Some(4100));
        assert_eq!(port_of("ws://127.0.0.1:4100"), Some(4100));
        assert_eq!(port_of("ws://localhost:80/?a=b"), Some(80));
        assert_eq!(port_of("ws://127.0.0.1/"), None);
    }

    #[test]
    fn a_locked_device_says_so() {
        let locked = "Users:\n  UserInfo{0:Owner:4c13} running\n    State: RUNNING_LOCKED\n";
        assert!(locked_reason(locked, "").unwrap().contains("not been unlocked since it started"));
        let screen = " User \"Owner\" (id=0) (current): trustState=UNTRUSTED, deviceLocked=1, strongAuth=0";
        assert!(locked_reason("State: RUNNING_UNLOCKED", screen).unwrap().contains("screen is locked"));
        assert_eq!(locked_reason("State: RUNNING_UNLOCKED", "deviceLocked=0"), None);
        // Two users: only the one in front counts, each way round.
        let users = "Users:\n  UserInfo{0:null:4c13} serialNo=0\n    State: RUNNING_LOCKED\n  UserInfo{10:staff:410} serialNo=10\n    State: RUNNING_UNLOCKED\n";
        let owner = " User \"Owner\" (id=0, flags=0x4c13)";
        let staff = " User \"staff\" (id=10, flags=0x410)";
        let in_front = format!("{owner}: deviceLocked=1\n{staff} (current): deviceLocked=0\n");
        assert_eq!(locked_reason(users, &in_front), None);
        let locked_screen = format!("{owner}: deviceLocked=0\n{staff} (current): deviceLocked=1\n");
        assert!(locked_reason(users, &locked_screen).unwrap().contains("screen is locked"));
        let behind = format!("{owner} (current): deviceLocked=0\n{staff}: deviceLocked=0\n");
        assert!(locked_reason(users, &behind).unwrap().contains("not been unlocked since it started"));
    }

    #[test]
    fn a_setting_never_set_is_deleted_not_set_to_null() {
        assert_eq!(
            restore_setting("animator_duration_scale", "null"),
            "settings delete global animator_duration_scale"
        );
        assert_eq!(
            restore_setting("window_animation_scale", "1.0"),
            "settings put global window_animation_scale '1.0'"
        );
    }

    #[test]
    fn a_persons_setting_is_put_back_as_theirs() {
        assert_eq!(
            restore_user_setting(10, "system", "screen_off_timeout", "60000"),
            "settings put --user 10 system screen_off_timeout '60000'"
        );
        assert_eq!(
            restore_user_setting(0, "secure", "screensaver_enabled", "null"),
            "settings delete --user 0 secure screensaver_enabled"
        );
        assert_eq!(
            restore_for_all("system", "user_rotation", "0"),
            r"for u in $(pm list users | sed -nE 's/.*UserInfo\{([0-9]+):.*/\1/p'); do settings put --user $u system user_rotation '0'; done"
        );
        assert!(restore_dark_mode(10, false).ends_with("else settings put --user 10 secure ui_night_mode 1; fi"));
    }

    #[test]
    fn a_setting_already_so_is_left() {
        assert!(already("autofill_service", "null", "null") && already("autofill_service", "", "null"));
        assert!(!already("autofill_service", "x/.Y", "null"));
        assert!(!already("spell_checker_enabled", "null", "0"), "never set is on");
        assert!(already("screen_off_timeout", "2147483647", "1800000"), "longer still");
        assert!(
            !already("screen_off_timeout", "60000", "1800000") && !already("screen_off_timeout", "null", "1800000")
        );
    }

    #[test]
    fn permissions_by_short_name_or_full() {
        assert_eq!(permission_names("camera").unwrap(), ["android.permission.CAMERA"]);
        assert_eq!(permission_names("location").unwrap().len(), 2);
        assert_eq!(permission_names("com.example.permission.X").unwrap(), ["com.example.permission.X"]);
        let e = permission_names("teleport").unwrap_err().0;
        assert!(e.contains("camera, microphone"), "{e}");
    }

    #[test]
    fn each_answer_to_a_permission() {
        let p = "android.permission.CAMERA";
        assert_eq!(
            permission_lines(10, "dev.x", p, Permission::Allow),
            ["pm grant --user 10 'dev.x' 'android.permission.CAMERA'"]
        );
        let deny = permission_lines(0, "dev.x", p, Permission::Deny);
        assert_eq!(deny[0], "pm revoke --user 0 'dev.x' 'android.permission.CAMERA'");
        assert!(deny[1].starts_with("pm set-permission-flags") && deny[1].ends_with("user-set user-fixed"));
        let ask = permission_lines(0, "dev.x", p, Permission::Ask);
        assert!(ask[1].starts_with("pm clear-permission-flags"));
    }

    #[test]
    fn an_app_not_responding() {
        let w = "  mCurrentFocus=Window{4f1c2a u0 Application Not Responding: dev.rehearse.x}\n";
        assert_eq!(anr_showing(w).as_deref(), Some("dev.rehearse.x"));
        assert_eq!(anr_showing("  mCurrentFocus=Window{4f1c2a u0 dev.x/dev.x.MainActivity}"), None);
        let stopped = "  mCurrentFocus=Window{4f1c2a u0 Application Error: com.example.launcher}";
        assert_eq!(anr_showing(stopped), None);
        assert_eq!(trouble_showing(stopped).as_deref(), Some("com.example.launcher"));
        assert_eq!(trouble_showing(w).as_deref(), Some("dev.rehearse.x"));
    }

    #[test]
    fn the_lock_screen_and_the_lock() {
        assert!(keyguard_showing("    mShowingDream=false mDreamingLockscreen=true\n    isKeyguardShowing=true"));
        assert!(!keyguard_showing("    mShowingDream=false mDreamingLockscreen=false\n    isKeyguardShowing=false"));
        assert!(has_no_lock("Lock credential verified successfully\n"));
        assert!(!has_no_lock("Error while executing command: verify\njava.lang.IllegalArgumentException"));
    }

    #[test]
    fn the_launcher_activity() {
        assert_eq!(
            parse_activity("priority=0 preferredOrder=0 match=0x108000\ndev.rehearse.x/.MainActivity\n").as_deref(),
            Some("dev.rehearse.x/.MainActivity")
        );
        assert_eq!(parse_activity("No activity found\n"), None);
    }
}
