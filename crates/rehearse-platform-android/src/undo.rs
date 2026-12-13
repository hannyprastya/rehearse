//! What a run changed on a device, as the shell lines that put it back,
//! written to disk as they are added: a run that is killed before its end
//! leaves the record behind, and `rehearse devices restore` replays it, so a
//! device is never left with a lock nobody set by hand.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::lock;

/// The folder records are kept in: this user's own state folder.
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

/// A serial as a file's name: `192.168.1.4:5555` has no place in one.
fn file_name(serial: &str) -> String {
    let safe: String =
        serial.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
    format!("{safe}.undo")
}

/// One device's record. Clones share it.
#[derive(Debug, Clone)]
pub(crate) struct Undo {
    serial: String,
    dir: PathBuf,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Undo {
    pub(crate) fn new(serial: &str) -> Self {
        Self::in_dir(serial, state_dir())
    }

    /// The device's record, with what an earlier run left in it: nothing is written over.
    pub(crate) fn in_dir(serial: &str, dir: PathBuf) -> Self {
        let left = pending(&dir)
            .into_iter()
            .find(|(s, _, _)| s == serial)
            .map(|(_, mut lines, _)| {
                lines.reverse();
                lines
            })
            .unwrap_or_default();
        Undo { serial: serial.to_string(), dir, lines: Arc::new(Mutex::new(left)) }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(file_name(&self.serial))
    }

    /// Written whole each time: the serial, then a line each. Gone when there is nothing to put back.
    fn save(&self, lines: &[String]) {
        let path = self.path();
        if lines.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if std::fs::create_dir_all(&self.dir).is_ok() {
            let mut text = format!("{}\n", self.serial);
            for l in lines {
                text.push_str(l);
                text.push('\n');
            }
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    /// Adds a line that puts something back, before the change is made.
    pub(crate) fn push(&self, line: String) {
        let mut lines = lock(&self.lines);
        lines.push(line);
        self.save(&lines);
    }

    /// Forgets a line, once what it puts back has been put back.
    pub(crate) fn remove(&self, line: &str) {
        let mut lines = lock(&self.lines);
        if let Some(i) = lines.iter().rposition(|l| l == line) {
            lines.remove(i);
        }
        self.save(&lines);
    }

    /// Every line, last first, and the record cleared.
    pub(crate) fn take_all(&self) -> Vec<String> {
        let mut lines = lock(&self.lines);
        let out: Vec<String> = lines.drain(..).rev().collect();
        self.save(&lines);
        out
    }
}

/// What killed runs left behind: each device's serial, and its lines, last first.
pub fn pending(dir: &Path) -> Vec<(String, Vec<String>, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "undo") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let mut lines = text.lines().map(str::to_string);
        let Some(serial) = lines.next() else { continue };
        let mut cmds: Vec<String> = lines.filter(|l| !l.trim().is_empty()).collect();
        cmds.reverse();
        out.push((serial, cmds, path));
    }
    out.sort();
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_record_is_on_disk_while_there_is_something_to_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let u = Undo::in_dir("192.168.1.4:5555", dir.path().into());
        u.push("locksettings clear --old '1234'".into());
        u.push("settings put global window_animation_scale '1.0'".into());
        let left = pending(dir.path());
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, "192.168.1.4:5555");
        assert_eq!(left[0].1[0], "settings put global window_animation_scale '1.0'", "last first");
        u.remove("settings put global window_animation_scale '1.0'");
        assert_eq!(pending(dir.path())[0].1, ["locksettings clear --old '1234'"]);
        assert_eq!(u.take_all(), ["locksettings clear --old '1234'"]);
        assert!(pending(dir.path()).is_empty(), "nothing left, no file");
    }
}
