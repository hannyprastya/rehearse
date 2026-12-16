//! `session.json`: what a host writes when it is ready, so later commands
//! find it, and marks ended when it stops. It is in the session's results
//! folder, wherever `--output` put that; and a line in this user's index of
//! sessions points to it, so a command finds it without the same `--output`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Endpoint, Request};

/// A session, as its file describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub id: String,
    /// The host's process.
    pub pid: u32,
    /// Where the host listens.
    pub endpoint: String,
    pub apps: Vec<String>,
    pub platform: String,
    /// The flow it was started from.
    pub flow: String,
    /// Its results folder.
    pub results: PathBuf,
    #[serde(default)]
    pub ended: bool,
    /// The workspace's folder it was started in: whose commands find it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
}

impl SessionFile {
    pub const NAME: &'static str = "session.json";

    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Written whole, then renamed: a reader never sees half a file.
        let tmp = dir.join("session.json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join(Self::NAME))
    }

    pub fn read(path: &Path) -> Option<SessionFile> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    pub fn endpoint(&self) -> Endpoint {
        Endpoint::from_name(&self.endpoint)
    }
}

pub(crate) fn mark_ended(file: &Path) {
    if let Some(mut s) = SessionFile::read(file) {
        s.ended = true;
        if let Some(entry) = index_entry(&s.id) {
            let _ = std::fs::remove_file(entry);
        }
        if let Some(dir) = file.parent() {
            let _ = s.write(dir);
        }
    }
}

/// This user's index of the sessions running: a file for each, named by its id, holding
/// where its results are. Beside the devices' records, in this user's own state folder.
pub fn index_dir() -> PathBuf {
    rehearse_process::state_dir().with_file_name("sessions")
}

/// A session's file in the index: only for an id as [`crate::new_id`] makes them, 32 hex digits.
/// An id is read from a `session.json`, which anyone may have put in a results folder, so it is
/// never trusted as a path.
fn index_entry(id: &str) -> Option<PathBuf> {
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| index_dir().join(id))
}

/// Puts a session in the index, so its workspace's commands find it whatever folder it writes to.
pub(crate) fn index(s: &SessionFile) -> std::io::Result<()> {
    let entry = index_entry(&s.id).ok_or_else(|| std::io::Error::other("a session's id is 32 hex digits"))?;
    std::fs::create_dir_all(index_dir())?;
    std::fs::write(entry, s.results.to_string_lossy().as_bytes())
}

/// The same folder, however it was named.
fn same_folder(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// The run folders under a results folder, newest first.
pub fn latest_runs(output: &Path) -> Vec<PathBuf> {
    let mut runs: Vec<PathBuf> = std::fs::read_dir(output)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect())
        .unwrap_or_default();
    runs.sort();
    runs.reverse();
    runs
}

/// Whether a session's host answers.
pub async fn alive(s: &SessionFile) -> bool {
    !s.ended && crate::call_with(&s.endpoint(), &Request::Info, Duration::from_secs(3)).await.is_ok()
}

/// The sessions of a workspace whose hosts still answer: those under its results folder, newest
/// first, then those the index names that were started in it with another `--output`.
pub async fn find_for(output: &Path, workspace: &Path) -> Vec<SessionFile> {
    let mut out = find(output).await;
    let Ok(entries) = std::fs::read_dir(index_dir()) else { return out };
    for e in entries.flatten() {
        if index_entry(&e.file_name().to_string_lossy()).is_none() {
            continue;
        }
        let Ok(results) = std::fs::read_to_string(e.path()) else { continue };
        let file = PathBuf::from(results.trim()).join(SessionFile::NAME);
        let Some(s) = SessionFile::read(&file) else {
            // Its results are gone: so is the session.
            let _ = std::fs::remove_file(e.path());
            continue;
        };
        // The file it points to must be the session it is named for.
        if s.id != e.file_name().to_string_lossy() {
            let _ = std::fs::remove_file(e.path());
            continue;
        }
        if out.iter().any(|o| o.id == s.id) || !s.workspace.as_deref().is_some_and(|w| same_folder(w, workspace)) {
            continue;
        }
        if alive(&s).await {
            out.push(s);
        } else {
            mark_ended(&file);
        }
    }
    out
}

/// The sessions under a results folder whose hosts still answer, newest first.
pub async fn find(output: &Path) -> Vec<SessionFile> {
    let mut out = Vec::new();
    for run in latest_runs(output) {
        let Some(s) = SessionFile::read(&run.join(SessionFile::NAME)) else { continue };
        if s.ended {
            continue;
        }
        if alive(&s).await {
            out.push(s);
        } else {
            // Its host is gone (killed, or the machine restarted): say so in its file.
            mark_ended(&run.join(SessionFile::NAME));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_id_as_new_id_makes_them_names_a_file_in_the_index() {
        assert!(index_entry("0123456789abcdef0123456789ABCDEF").is_some());
        for id in ["../../etc/passwd", "..", "", "0123456789abcdef0123456789abcde/", "t1"] {
            assert!(index_entry(id).is_none(), "{id}");
        }
    }
}
