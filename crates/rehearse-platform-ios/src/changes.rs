//! What a run changed on a simulator, as the commands that put it back, written to disk before each change: a run killed before its end
//! leaves the record for `rehearse devices restore`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::lock;

const EXTENSION: &str = "simulator";

/// One simulator's record: what was changed, with the command that puts it back.
#[derive(Debug, Clone)]
pub(crate) struct Changes {
    file: PathBuf,
    back: Arc<Mutex<BTreeMap<String, Vec<String>>>>,
}

impl Changes {
    pub(crate) fn new(udid: &str) -> Self {
        Self::in_dir(udid, &rehearse_process::state_dir())
    }

    /// The simulator's record, with what an earlier run left in it.
    pub(crate) fn in_dir(udid: &str, dir: &Path) -> Self {
        let file = dir.join(format!("{udid}.{EXTENSION}"));
        let left = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, back: Arc::new(Mutex::new(left)) }
    }

    /// Keeps how to put `what` back, before it is first changed: a later
    /// change doesn't alter how things were.
    pub(crate) fn keep(&self, what: &str, command: &[&str]) {
        let mut back = lock(&self.back);
        if !back.contains_key(what) {
            back.insert(what.to_string(), command.iter().map(|s| s.to_string()).collect());
            self.save(&back);
        }
    }

    /// Forgets how to put these back, once that is done.
    pub(crate) fn forget(&self, what: &[&str]) {
        let mut back = lock(&self.back);
        back.retain(|k, _| !what.contains(&k.as_str()));
        self.save(&back);
    }

    /// The commands that put these back, if an earlier run left them changed, and their record
    /// cleared: to be run before this run changes them again.
    pub(crate) fn left(&self, what: &[&str]) -> Vec<Vec<String>> {
        let mut back = lock(&self.back);
        let out: Vec<Vec<String>> = what.iter().filter_map(|w| back.remove(*w)).collect();
        if !out.is_empty() {
            self.save(&back);
        }
        out
    }

    /// Every command, and the record cleared.
    pub(crate) fn take_all(&self) -> Vec<Vec<String>> {
        let mut back = lock(&self.back);
        let out = std::mem::take(&mut *back).into_values().collect();
        self.save(&back);
        out
    }

    fn save(&self, back: &BTreeMap<String, Vec<String>>) {
        if back.is_empty() {
            let _ = std::fs::remove_file(&self.file);
            return;
        }
        let Some(dir) = self.file.parent() else { return };
        let Ok(text) = serde_json::to_vec(back) else { return };
        if std::fs::create_dir_all(dir).is_ok() {
            let tmp = self.file.with_extension("tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, &self.file);
            }
        }
    }
}

/// The simulators killed runs left changes on, by UDID.
pub(crate) fn pending(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == EXTENSION))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn how_things_were_is_on_disk_until_it_is_put_back() {
        let dir = tempfile::tempdir().unwrap();
        let c = Changes::in_dir("A-1", dir.path());
        c.keep("appearance", &["ui", "A-1", "appearance", "light"]);
        c.keep("appearance", &["ui", "A-1", "appearance", "dark"]);
        assert_eq!(pending(dir.path()), ["A-1"]);
        c.keep("video", &["pkill", "simctl"]);
        c.forget(&["video"]);
        // Another run finds it, as the first run found things.
        let left = Changes::in_dir("A-1", dir.path());
        assert_eq!(left.take_all(), [["ui", "A-1", "appearance", "light"]]);
        assert!(pending(dir.path()).is_empty());
    }
}
