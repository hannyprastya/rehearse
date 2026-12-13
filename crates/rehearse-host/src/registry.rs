//! `session.json`: what a host writes when it is ready, so later commands
//! find it, and marks ended when it stops.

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
        if let Some(dir) = file.parent() {
            let _ = s.write(dir);
        }
    }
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
