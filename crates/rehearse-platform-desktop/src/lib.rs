//! This machine as a device: Windows, macOS or Linux.
//!
//! An app is started by its executable, with the run's address, token and
//! the app's name in its environment, its own arguments after. What it
//! prints is kept, for the report. Its stored data is cleared from the
//! folders its block lists under `data:`, and never from a folder that is,
//! or holds, the home folder, the workspace or a drive's root.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use rehearse_flow::AppSpec;
use rehearse_ports::{Device, DeviceError, DeviceStep, Launch, Running};
use rehearse_protocol::launch;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Child;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// This machine.
#[derive(Debug, Clone)]
pub struct Desktop {
    platform: &'static str,
    /// The processes of the apps it started, newest last: whose window a video shows.
    started: Arc<Mutex<Vec<u32>>>,
    /// Where the theme setting as it was is kept, while a flow has it changed.
    theme_record: PathBuf,
    /// Whether this run changed the theme: only then does `restore` put it back,
    /// and never for another run on the machine.
    theme_changed: Arc<std::sync::atomic::AtomicBool>,
}

impl Desktop {
    pub fn this_machine() -> Self {
        Self {
            platform: platform(),
            started: Default::default(),
            theme_record: theme_record(),
            theme_changed: Default::default(),
        }
    }
}

/// The file that holds the theme setting as it was before `darkMode`, written
/// before it is changed and removed once it is put back: a run killed between
/// leaves it for `rehearse devices restore`.
fn theme_record() -> PathBuf {
    rehearse_process::state_dir().join("this-machine.theme")
}

/// The setting a record holds: `none` when there was none.
fn read_theme_record(path: &Path) -> Option<Option<u32>> {
    let text = std::fs::read_to_string(path).ok()?;
    match text.trim() {
        "none" => Some(None),
        v => v.parse().ok().map(Some),
    }
}

/// Puts back the theme a killed run left changed on this machine, if it did. Says what it did.
pub fn restore_left() -> Option<String> {
    let path = theme_record();
    let was = read_theme_record(&path)?;
    Some(match rehearse_process::set_apps_theme(was) {
        Ok(()) => {
            let _ = std::fs::remove_file(&path);
            "this machine: put back the apps' light or dark theme".into()
        }
        Err(e) => format!("this machine: the theme could not be put back: {e}"),
    })
}

/// `windows`, `macos` or `linux`.
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

/// Replaces `%NAME%` (Windows), `$NAME`, `${NAME}` and a leading `~` with their values.
pub fn expand(path: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut s = path.to_string();
    if s == "~" || s.starts_with("~/") || s.starts_with("~\\") {
        let home = env("HOME").or_else(|| env("USERPROFILE")).ok_or("`~` needs HOME to be set")?;
        s = format!("{home}{}", &s[1..]);
    }
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find(['%', '$']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let (name, used) = if let Some(t) = tail.strip_prefix('%') {
            match t.find('%') {
                Some(end) => (&t[..end], end + 2),
                None => return Err(format!("`{path}`: a `%` with no closing `%`")),
            }
        } else if let Some(t) = tail.strip_prefix("${") {
            match t.find('}') {
                Some(end) => (&t[..end], end + 3),
                None => return Err(format!("`{path}`: a `${{` with no `}}`")),
            }
        } else {
            let t = &tail[1..];
            let end = t.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(t.len());
            (&t[..end], end + 1)
        };
        if name.is_empty() {
            return Err(format!("`{path}`: an empty variable name"));
        }
        out.push_str(&env(name).ok_or_else(|| format!("`{path}`: `{name}` is not set"))?);
        rest = &tail[used..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A path with `.` and `..` worked out, and links followed as far as it
/// exists: what is not there yet still sits under folders that are, and those
/// may be reached through a link (macOS's `/var` is one).
fn settle_path(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            Component::Normal(name) => {
                out.push(name);
                if let Ok(c) = std::fs::canonicalize(&out) {
                    out = c;
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Why a folder may not be deleted, if it may not.
pub fn refuse_to_clear(folder: &Path, protect: &[PathBuf]) -> Option<String> {
    if !folder.is_absolute() {
        return Some(format!("{} is not a full path", folder.display()));
    }
    let f = settle_path(folder);
    if f.parent().is_none() || f.components().count() <= 2 && cfg!(windows) || f.components().count() <= 1 {
        return Some(format!("{} is a drive's root", f.display()));
    }
    for p in protect {
        let p = settle_path(p);
        if p.starts_with(&f) {
            return Some(format!("{} is, or holds, {}", f.display(), p.display()));
        }
    }
    None
}

/// The folders to protect: the home folder and the workspace.
fn protected(base: &Path) -> Vec<PathBuf> {
    let mut v = vec![base.to_path_buf()];
    for var in ["HOME", "USERPROFILE"] {
        if let Some(h) = std::env::var_os(var) {
            v.push(PathBuf::from(h));
        }
    }
    v
}

#[derive(Debug)]
pub(crate) struct DesktopRunning {
    pub(crate) pid: Option<u32>,
    pub(crate) child: Mutex<Option<Child>>,
    pub(crate) output: Arc<Mutex<VecDeque<String>>>,
}

const KEEP_LINES: usize = 5000;

pub(crate) fn read_output(child: &mut Child, output: &Arc<Mutex<VecDeque<String>>>) {
    let push = |o: Arc<Mutex<VecDeque<String>>>, line: String| {
        let mut q = lock(&o);
        if q.len() == KEEP_LINES {
            q.pop_front();
        }
        q.push_back(line);
    };
    if let Some(out) = child.stdout.take() {
        let o = output.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                push(o.clone(), l);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let o = output.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                push(o.clone(), l);
            }
        });
    }
}

#[async_trait]
impl Running for DesktopRunning {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    async fn exited(&self) -> Option<String> {
        let mut c = lock(&self.child);
        match c.as_mut() {
            None => Some("stopped".into()),
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.to_string()),
                Ok(None) => None,
                Err(e) => Some(e.to_string()),
            },
        }
    }

    async fn stop(&self) -> Result<(), DeviceError> {
        let child = lock(&self.child).take();
        if let Some(mut c) = child {
            rehearse_process::kill_tree(&mut c).await;
        }
        Ok(())
    }

    fn take_output(&self) -> Vec<String> {
        lock(&self.output).drain(..).collect()
    }
}

#[async_trait]
impl Device for Desktop {
    fn platform(&self) -> &str {
        self.platform
    }

    fn device_steps(&self) -> &[DeviceStep] {
        match self.platform {
            "windows" => &[DeviceStep::Window, DeviceStep::DarkMode],
            "macos" => &[DeviceStep::Window, DeviceStep::DarkMode],
            _ => &[],
        }
    }

    /// The apps' theme, as Settings sets it; the setting as it was is kept on
    /// disk first, and put back by `restore`.
    async fn set_dark_mode(&self, on: bool) -> Result<(), DeviceError> {
        if read_theme_record(&self.theme_record).is_none() {
            let was = rehearse_process::apps_theme().map_err(DeviceError)?;
            let text = was.map_or_else(|| "none".to_string(), |v| v.to_string());
            if let Some(dir) = self.theme_record.parent() {
                std::fs::create_dir_all(dir).map_err(|e| DeviceError(format!("{}: {e}", dir.display())))?;
            }
            std::fs::write(&self.theme_record, text)
                .map_err(|e| DeviceError(format!("{}: {e}", self.theme_record.display())))?;
        }
        self.theme_changed.store(true, std::sync::atomic::Ordering::SeqCst);
        rehearse_process::set_apps_theme(Some(u32::from(!on))).map_err(DeviceError)
    }

    async fn dark_mode(&self) -> Option<bool> {
        if !matches!(self.platform, "windows" | "macos") {
            return None;
        }
        rehearse_process::apps_theme().ok().map(|v| v == Some(0))
    }

    async fn restore(&self) {
        if !self.theme_changed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        if let Some(was) = read_theme_record(&self.theme_record) {
            if rehearse_process::set_apps_theme(was).is_ok() {
                let _ = std::fs::remove_file(&self.theme_record);
            }
        }
    }

    fn has_system_screens(&self) -> bool {
        matches!(self.platform, "windows" | "macos")
    }

    /// What the system shows over the apps it started: through UI Automation on Windows, the
    /// accessibility API on macOS.
    async fn system_driver(&self) -> Result<Arc<dyn rehearse_ports::Driver>, DeviceError> {
        #[cfg(windows)]
        {
            let d = system::WindowsSystem::new(self.started.clone()).map_err(|e| DeviceError(e.message))?;
            Ok(Arc::new(d))
        }
        #[cfg(target_os = "macos")]
        {
            let d = ax::MacSystem::new(self.started.clone()).map_err(|e| DeviceError(e.message))?;
            Ok(Arc::new(d))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Err(DeviceError(format!(
                "`system:` steps on {} come later; today on Android, iOS simulators, Windows and macOS",
                self.platform
            )))
        }
    }

    /// The window of the app it started last, as it is drawn.
    async fn record(&self) -> Result<Box<dyn rehearse_ports::Recording>, DeviceError> {
        if !matches!(self.platform, "windows" | "macos") {
            return Err(DeviceError(format!(
                "a video on {} comes later; today on Windows, macOS and Android",
                self.platform
            )));
        }
        Ok(Box::new(record::DesktopRecording::start(self.started.clone())))
    }

    async fn resize(&self, _app: &AppSpec, running: &dyn Running, width: u32, height: u32) -> Result<(), DeviceError> {
        let pid = running.pid().ok_or_else(|| DeviceError("the app's process is not known".into()))?;
        #[cfg(target_os = "macos")]
        {
            ax::resize(pid, width, height).map_err(DeviceError)
        }
        #[cfg(not(target_os = "macos"))]
        {
            rehearse_process::resize_window(pid, width, height).map_err(DeviceError)
        }
    }

    /// Hands the link to the system, as a click on it would: the app that
    /// registered its scheme gets it (a running one, or a new one, as that app decides).
    async fn open_link(&self, _app: &AppSpec, _running: Option<&dyn Running>, link: &str) -> Result<(), DeviceError> {
        let (program, args): (&str, Vec<&str>) = match self.platform {
            "windows" => ("rundll32", vec!["url.dll,FileProtocolHandler", link]),
            "macos" => ("open", vec![link]),
            _ => ("xdg-open", vec![link]),
        };
        let out = tokio::process::Command::new(program)
            .args(&args)
            .output()
            .await
            .map_err(|e| DeviceError(format!("can't run {program}: {e}")))?;
        if !out.status.success() {
            return Err(DeviceError(format!(
                "{program} could not open {link}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(())
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.desktop_build(self.platform).is_some()
    }

    async fn clear_state(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError> {
        let Some(folders) = app.data.get(self.platform) else { return Ok(()) };
        let env = |n: &str| std::env::var(n).ok();
        let protect = protected(base);
        for raw in folders {
            let expanded = expand(raw, &env).map_err(DeviceError)?;
            let folder = PathBuf::from(&expanded);
            if let Some(why) = refuse_to_clear(&folder, &protect) {
                return Err(DeviceError(format!("won't delete `{raw}`: {why}")));
            }
            match tokio::fs::remove_dir_all(&folder).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(DeviceError(format!("can't delete {}: {e}", folder.display()))),
            }
        }
        Ok(())
    }

    async fn launch(&self, app: &AppSpec, l: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let build =
            app.desktop_build(self.platform).ok_or_else(|| DeviceError(format!("no {} build", self.platform)))?;
        let exe = if Path::new(build).is_absolute() { PathBuf::from(build) } else { l.base.join(build) };
        if !exe.is_file() {
            return Err(DeviceError(format!(
                "the app's build is not at {}: build it with `flutter build {} --target lib/main_rehearse.dart`",
                exe.display(),
                self.platform
            )));
        }
        let cwd = exe.parent().map(Path::to_path_buf).unwrap_or_else(|| l.base.clone());
        let mut cmd = rehearse_process::command(&exe, &l.args, &cwd);
        cmd.env(launch::URL, &l.endpoint.url).env(launch::TOKEN, &l.endpoint.token).env(launch::NAME, &l.name);
        let mut child = cmd.spawn().map_err(|e| DeviceError(format!("{} could not start: {e}", exe.display())))?;
        let output: Arc<Mutex<VecDeque<String>>> = Default::default();
        read_output(&mut child, &output);
        if let Some(pid) = child.id() {
            lock(&self.started).push(pid);
        }
        let pid = child.id();
        let running = Box::new(DesktopRunning { pid, child: Mutex::new(Some(child)), output });
        if app.driver != rehearse_flow::AppDriver::Outside {
            return Ok(running);
        }
        // No driver inside: the outside one, reading this app's own windows (its dialogs among them).
        #[cfg(windows)]
        {
            let pids = Arc::new(Mutex::new(pid.into_iter().collect::<Vec<u32>>()));
            match system::WindowsSystem::new(pids) {
                Ok(d) => Ok(Box::new(rehearse_ports::WithDriver { running, driver: Arc::new(d) })),
                Err(e) => {
                    let _ = running.stop().await;
                    Err(DeviceError(format!("the outside driver: {}", e.message)))
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let pids = Arc::new(Mutex::new(pid.into_iter().collect::<Vec<u32>>()));
            match ax::MacSystem::new(pids) {
                Ok(d) => Ok(Box::new(rehearse_ports::WithDriver { running, driver: Arc::new(d) })),
                Err(e) => {
                    let _ = running.stop().await;
                    Err(DeviceError(format!("the outside driver: {}", e.message)))
                }
            }
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = running.stop().await;
            Err(DeviceError(format!(
                "`driver: outside` on {} comes later; today on Windows, macOS, Android, iOS (simulators and wired iPhones) and the web",
                self.platform
            )))
        }
    }
}

mod ax;
mod browser;
mod cdp;
mod dialog;
mod record;
mod system;
pub mod web;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn env(n: &str) -> Option<String> {
        match n {
            "APPDATA" => Some("C:\\Users\\me\\AppData\\Roaming".into()),
            "HOME" => Some("/home/me".into()),
            _ => None,
        }
    }

    /// This machine's own `data:` folders, whatever it is (Windows, macOS, Linux): cleared, and
    /// one that isn't there is no fault.
    #[tokio::test]
    async fn an_apps_data_folders_on_this_machine_are_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let (kept, gone) = (dir.path().join("work"), dir.path().join("data"));
        std::fs::create_dir_all(gone.join("deep")).unwrap();
        std::fs::write(gone.join("deep/store.db"), b"sales").unwrap();
        std::fs::create_dir_all(&kept).unwrap();
        let desktop = Desktop::this_machine();
        let mut app = AppSpec::default();
        let folders =
            vec![gone.to_string_lossy().into_owned(), dir.path().join("never").to_string_lossy().into_owned()];
        app.data.insert(desktop.platform().to_string(), folders);
        desktop.clear_state(&app, &kept).await.unwrap();
        assert!(!gone.exists(), "the app's data is gone");
        assert!(kept.exists(), "and the workspace is not");
        // The workspace itself is never a data folder.
        app.data.insert(desktop.platform().to_string(), vec![kept.to_string_lossy().into_owned()]);
        assert!(desktop.clear_state(&app, &kept).await.unwrap_err().0.contains("won't delete"));
    }

    #[test]
    fn variables_in_paths() {
        assert_eq!(expand("%APPDATA%/till", &env).unwrap(), "C:\\Users\\me\\AppData\\Roaming/till");
        assert_eq!(expand("~/.local/share/till", &env).unwrap(), "/home/me/.local/share/till");
        assert_eq!(expand("$HOME/x", &env).unwrap(), "/home/me/x");
        assert_eq!(expand("${HOME}/x", &env).unwrap(), "/home/me/x");
        assert!(expand("%NOPE%/x", &env).unwrap_err().contains("`NOPE` is not set"));
        assert!(expand("%APPDATA/x", &env).unwrap_err().contains("no closing"));
    }

    #[test]
    fn folders_that_are_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let ws = home.join("project");
        std::fs::create_dir_all(&ws).unwrap();
        let protect = vec![home.clone(), ws.clone()];
        assert!(refuse_to_clear(&home, &protect).is_some(), "the home folder");
        assert!(refuse_to_clear(&ws, &protect).is_some(), "the workspace");
        assert!(refuse_to_clear(dir.path(), &protect).is_some(), "a folder holding the home folder");
        assert!(refuse_to_clear(&ws.join("sub").join(".."), &protect).is_some(), "`..` is worked out first");
        assert!(refuse_to_clear(Path::new("relative/x"), &protect).is_some());
        let root = if cfg!(windows) { PathBuf::from("C:\\") } else { PathBuf::from("/") };
        assert!(refuse_to_clear(&root, &protect).is_some(), "a drive's root");
        assert!(refuse_to_clear(&home.join("AppData").join("till"), &protect).is_none(), "an app's own folder is fine");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_does_not_hide_a_protected_folder() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&home, &link).unwrap();
        let protect = vec![home];
        assert!(refuse_to_clear(&link, &protect).is_some());
        assert!(refuse_to_clear(&link.join("sub").join(".."), &protect).is_some(), "`sub` does not exist");
        assert!(refuse_to_clear(&link.join("till"), &protect).is_none());
    }
}
