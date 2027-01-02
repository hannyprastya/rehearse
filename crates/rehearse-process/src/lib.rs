//! Programs, as Rehearse starts them.
//!
//! - No shell: a program and its arguments, as a list. Nothing joins them
//!   into a line, so a value from an app or a model is one argument and no more.
//! - A program a flow names is looked for in its folder first, then on the
//!   `PATH`, with `.exe`, `.cmd` and `.bat` tried on Windows.
//! - Stopping a program ends everything it started: on Windows by
//!   `taskkill /T`, elsewhere by signalling the process group it leads.

mod detached;
mod devtools;
mod pipe;
mod profile;
mod theme;
mod window;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};

pub use detached::{keep_standard_handles, spawn_detached};
pub use devtools::{Devtools, DevtoolsEvent, spawn_browser};
#[cfg(windows)]
pub use pipe::{current_user_sid, pipe_trustees, private_pipe};
pub use profile::Profile;
pub use theme::{apps_theme, set_apps_theme};
pub use window::{
    Shot, Window, bring_to_front, capture_screen, capture_window, foreground_window, resize_window, see_real_pixels,
    windows_of,
};

/// Why a program could not be found or started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessError(pub String);

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProcessError {}

fn extensions() -> Vec<String> {
    if cfg!(windows) {
        let mut v = vec![String::new()];
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".into());
        v.extend(pathext.split(';').filter(|e| !e.is_empty()).map(|e| e.to_ascii_lowercase()));
        v
    } else {
        vec![String::new()]
    }
}

fn is_program(p: &Path) -> bool {
    p.is_file()
}

/// Finds a program as a flow names it: relative to `cwd` when it names a
/// folder or sits in `cwd`, else on the `PATH`.
pub fn resolve(program: &str, cwd: &Path) -> Result<PathBuf, ProcessError> {
    let named = Path::new(program);
    let has_folder = named.components().count() > 1 || named.is_absolute();
    let mut tried = Vec::new();
    let try_at = |base: PathBuf, tried: &mut Vec<PathBuf>| -> Option<PathBuf> {
        for ext in extensions() {
            let mut p: OsString = base.clone().into_os_string();
            p.push(&ext);
            let p = PathBuf::from(p);
            if is_program(&p) {
                return Some(p);
            }
            tried.push(p);
        }
        None
    };
    if has_folder {
        let base = if named.is_absolute() { named.to_path_buf() } else { cwd.join(named) };
        if let Some(p) = try_at(base, &mut tried) {
            return Ok(p);
        }
        return Err(ProcessError(format!("`{program}` was not found at {}", cwd.join(named).display())));
    }
    if let Some(p) = try_at(cwd.join(named), &mut tried) {
        return Ok(p);
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if let Some(p) = try_at(dir.join(named), &mut tried) {
                return Ok(p);
            }
        }
    }
    Err(ProcessError(format!("`{program}` was found neither in {} nor on the PATH", cwd.display())))
}

/// A command ready to start: no shell, its own process group, its output piped.
pub fn command(program: &Path, args: &[String], cwd: &Path) -> Command {
    let mut c = Command::new(program);
    c.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    c.process_group(0);
    #[cfg(windows)]
    {
        // CREATE_NEW_PROCESS_GROUP, so Ctrl-C in the terminal reaches Rehearse, which then stops its children itself.
        c.creation_flags(0x0000_0200);
    }
    c
}

/// Ends a process and everything it started, then waits for it.
pub async fn kill_tree(child: &mut Child) {
    if let Ok(Some(_)) = child.try_wait() {
        return;
    }
    if let Some(pid) = child.id() {
        kill_tree_by_pid(pid).await;
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}

/// Ends a process, known by its id, and everything it started.
pub async fn kill_tree_by_pid(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    #[cfg(unix)]
    {
        // The child leads its own group (process_group(0)), so -pid names the group.
        let group = format!("-{pid}");
        let _ = Command::new("kill")
            .args(["-TERM", "--", &group])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = Command::new("kill")
            .args(["-KILL", "--", &group])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_program_in_the_folder_is_found_first() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(dir.path().join(name), b"").unwrap();
        let found = resolve("tool", dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap().to_string_lossy().to_lowercase(), name);
    }

    #[test]
    fn a_program_with_a_folder_is_read_from_cwd() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        let name = if cfg!(windows) { "srv.cmd" } else { "srv" };
        std::fs::write(dir.path().join("bin").join(name), b"").unwrap();
        assert!(resolve("bin/srv", dir.path()).is_ok());
        let e = resolve("bin/other", dir.path()).unwrap_err();
        assert!(e.0.contains("was not found at"), "{e}");
    }

    #[test]
    fn a_program_on_the_path_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let prog = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(resolve(prog, dir.path()).is_ok());
    }

    #[test]
    fn a_missing_program_says_where_it_looked() {
        let dir = tempfile::tempdir().unwrap();
        let e = resolve("no-such-program-xyz", dir.path()).unwrap_err();
        assert!(e.0.contains("nor on the PATH"), "{e}");
    }

    #[tokio::test]
    async fn arguments_are_not_read_by_a_shell() {
        let dir = tempfile::tempdir().unwrap();
        // If a shell read this, `&& echo injected` would run as a second command.
        let (prog, args): (&str, Vec<String>) = if cfg!(windows) {
            ("cmd", vec!["/c".into(), "echo".into(), "safe && echo injected".into()])
        } else {
            ("echo", vec!["safe && echo injected".into()])
        };
        let p = resolve(prog, dir.path()).unwrap();
        let out = command(&p, &args, dir.path()).output().await.unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        if cfg!(unix) {
            assert_eq!(text.trim(), "safe && echo injected");
        } else {
            // cmd /c reads its own arguments; what matters is that Rehearse added no shell of its own.
            assert!(text.contains("safe"));
        }
    }

    #[tokio::test]
    async fn kill_tree_ends_a_running_program() {
        let dir = tempfile::tempdir().unwrap();
        let (prog, args): (&str, Vec<String>) = if cfg!(windows) {
            ("ping", vec!["-n".into(), "60".into(), "127.0.0.1".into()])
        } else {
            ("sleep", vec!["60".into()])
        };
        let p = resolve(prog, dir.path()).unwrap();
        let mut child = command(&p, &args, dir.path()).spawn().unwrap();
        let started = std::time::Instant::now();
        kill_tree(&mut child).await;
        assert!(child.try_wait().unwrap().is_some(), "still running");
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tree_tests {
    use super::*;

    /// The ids of a process's children, by asking the OS.
    async fn children(pid: u32) -> Vec<u32> {
        let out = if cfg!(windows) {
            Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!("Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}' | ForEach-Object {{ $_.ProcessId }}"),
                ])
                .output()
                .await
        } else {
            Command::new("pgrep").args(["-P", &pid.to_string()]).output().await
        };
        let Ok(out) = out else { return Vec::new() };
        String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
    }

    async fn alive(pid: u32) -> bool {
        let out = if cfg!(windows) {
            Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'yes' }}"),
                ])
                .output()
                .await
        } else {
            Command::new("kill").args(["-0", &pid.to_string()]).output().await.map(|mut o| {
                o.stdout = if o.status.success() { b"yes".to_vec() } else { Vec::new() };
                o
            })
        };
        out.map(|o| String::from_utf8_lossy(&o.stdout).contains("yes")).unwrap_or(false)
    }

    #[tokio::test]
    async fn kill_tree_ends_what_the_program_started() {
        let dir = tempfile::tempdir().unwrap();
        let (prog, args): (&str, Vec<String>) = if cfg!(windows) {
            ("cmd", vec!["/c".into(), "ping -n 60 127.0.0.1 > nul".into()])
        } else {
            ("sh", vec!["-c".into(), "sleep 60; true".into()])
        };
        let p = resolve(prog, dir.path()).unwrap();
        let mut child = command(&p, &args, dir.path()).spawn().unwrap();
        let pid = child.id().unwrap();
        let mut kids = Vec::new();
        for _ in 0..50 {
            kids = children(pid).await;
            if !kids.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!kids.is_empty(), "the program started nothing to test with");
        kill_tree(&mut child).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        for k in kids {
            assert!(!alive(k).await, "child {k} outlived its parent");
        }
    }
}

/// The folder Rehearse keeps what a run must put back in, for a run that is
/// killed before its end: this user's own state folder.
pub fn state_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("state")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("rehearse").join("devices")
}
