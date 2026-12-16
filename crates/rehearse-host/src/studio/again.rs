//! Run again on save, as `rehearse test --watch` does: once switched on, the
//! last run Studio started (a plan, the flows picked, or one flow) starts
//! again when a file it uses is saved, in Studio or in another editor.
//!
//! What it uses is the bench's to say (the flows, the steps files they call,
//! the workspace's file); they are polled twice a second, as `--watch` polls,
//! so a save through any editor or tool is seen. A run going on finishes its
//! step and starts again; saves close together start one run.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::{Choices, Studio, ToRun};

/// How often the files are looked at.
const EVERY: Duration = Duration::from_millis(500);

/// Whether to run again, and what.
#[derive(Debug, Default)]
pub(super) struct Again {
    pub(super) on: bool,
    /// The last run asked for, and its options: what runs again.
    last: Option<(ToRun, Choices)>,
}

fn lock(studio: &Studio) -> std::sync::MutexGuard<'_, Again> {
    studio.again.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Studio {
    /// Switches running again on or off. Off, nothing is watched.
    pub(super) fn run_again(&self, on: bool) {
        lock(self).on = on;
    }

    pub(super) fn runs_again(&self) -> bool {
        lock(self).on
    }

    /// The run asked for now: the one that runs again from now on.
    pub(super) fn remember_run(&self, what: &ToRun, choices: &Choices) {
        lock(self).last = Some((what.clone(), choices.clone()));
    }
}

/// Each file a run reads, and when it changed last (none when it isn't there).
type Stamps = BTreeMap<PathBuf, Option<SystemTime>>;

/// When each file changed last; none for one that isn't there.
fn stamps(files: &[PathBuf]) -> Stamps {
    files.iter().map(|f| (f.clone(), std::fs::metadata(f).and_then(|m| m.modified()).ok())).collect()
}

/// Watches for as long as Studio serves.
pub(super) async fn watch(studio: Arc<Studio>) {
    // The run being watched for, and its files as they were.
    let mut seen: Option<((ToRun, Choices), Stamps)> = None;
    let mut saved = false;
    loop {
        tokio::time::sleep(EVERY).await;
        let last = {
            let again = lock(&studio);
            if again.on { again.last.clone() } else { None }
        };
        let Some(last) = last else {
            (seen, saved) = (None, false);
            continue;
        };
        let now = stamps(&studio.bench.used_files(&last.0));
        match &seen {
            // Another run asked for, or just switched on: its files as they are now.
            Some((was, _)) if *was != last => (seen, saved) = (Some((last, now)), false),
            None => (seen, saved) = (Some((last, now)), false),
            // A save: started once the saving has stopped, a look later.
            Some((_, before)) if *before != now => {
                seen = Some((last, now));
                saved = true;
            }
            Some(_) if saved => {
                saved = false;
                studio.stop_run();
                while studio.runs() {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let (what, choices) = last;
                let _ = studio.run(what, choices);
            }
            Some(_) => {}
        }
    }
}
