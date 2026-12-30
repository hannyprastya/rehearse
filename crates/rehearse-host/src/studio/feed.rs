//! What the page is told as it happens: the session's log, its state, and
//! what the agent does. Kept, the last of it, for a page opened later.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use rehearse_ports::events::{StepPath, StepStatus};
use rehearse_ports::{Event, Sink};
use rehearse_protocol::LogLevel;
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// How many lines are kept for a page opened later.
const KEPT: usize = 2000;

#[derive(Debug, Default)]
struct Kept {
    next: u64,
    lines: VecDeque<Arc<str>>,
}

#[derive(Debug, Clone)]
pub(super) struct Feed {
    kept: Arc<Mutex<Kept>>,
    tx: broadcast::Sender<Arc<str>>,
}

impl Feed {
    pub(super) fn new() -> Self {
        Feed { kept: Arc::default(), tx: broadcast::channel(1024).0 }
    }

    /// Everything kept, then all that follows: nothing is missed or told twice between them.
    pub(super) fn follow(&self) -> (Vec<Arc<str>>, broadcast::Receiver<Arc<str>>) {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        (kept.lines.iter().cloned().collect(), self.tx.subscribe())
    }

    /// The session started, ended or failed: the page asks for the rest.
    pub(super) fn session_changed(&self) {
        let _ = self.tx.send(json!({ "type": "session" }).to_string().into());
    }

    /// What the agent did. Not kept: a page opened later sees the flow.
    pub(super) fn agent(&self, mut what: Value) {
        what["type"] = "agent".into();
        let _ = self.tx.send(what.to_string().into());
    }

    /// How a run of several flows goes. Not kept: a page opened later asks, and has the past runs.
    pub(super) fn run(&self, mut what: Value) {
        what["type"] = "run".into();
        let _ = self.tx.send(what.to_string().into());
    }

    /// How drawing a guide's video goes. Not kept: a page opened later asks which one is being drawn.
    pub(super) fn guide(&self, mut what: Value) {
        what["type"] = "guide".into();
        let _ = self.tx.send(what.to_string().into());
    }

    /// A sink for such a run's events: its log, and each flow as it starts and ends.
    pub(super) fn run_sink(&self) -> Box<dyn Sink> {
        Box::new(RunSink { log: FeedSink { feed: self.clone(), steps: BTreeMap::new() }, files: BTreeMap::new() })
    }

    fn log(&self, level: LogLevel, app: Option<&str>, message: &str) {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.next += 1;
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let line: Arc<str> = json!({
            "type": "log", "id": kept.next, "time": time as u64, "level": level, "app": app, "message": message,
        })
        .to_string()
        .into();
        if kept.lines.len() == KEPT {
            kept.lines.pop_front();
        }
        kept.lines.push_back(line.clone());
        // Sent with the lock held, so `follow` sees each line once.
        let _ = self.tx.send(line);
    }

    /// A sink for a session's events, which the bus has masked.
    pub(super) fn sink(&self) -> Box<dyn Sink> {
        Box::new(FeedSink { feed: self.clone(), steps: BTreeMap::new() })
    }
}

#[derive(Debug)]
struct FeedSink {
    feed: Feed,
    /// The steps running, as they are written.
    steps: BTreeMap<StepPath, (String, Option<String>)>,
}

#[derive(Debug)]
struct RunSink {
    log: FeedSink,
    files: BTreeMap<usize, String>,
}

impl Sink for RunSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        match e {
            Event::FlowStarted { flow, file, attempt, .. } => {
                self.files.insert(*flow, file.clone());
                self.log.feed.run(json!({ "state": "flow", "file": file, "attempt": attempt }));
            }
            Event::FlowFinished { flow, status, duration_ms, failure } => {
                let file = self.files.remove(flow).unwrap_or_default();
                let message = failure.as_ref().map(|f| &f.message);
                self.log.feed.run(json!({
                    "state": "flow", "file": file, "status": status, "durationMs": duration_ms, "message": message,
                }));
            }
            _ => {}
        }
        self.log.event(e)
    }
}

impl Sink for FeedSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        let f = &self.feed;
        match e {
            Event::RunStarted { run, .. } => f.log(LogLevel::Info, None, &format!("{run} started")),
            Event::SetupStarted { command, .. } => {
                f.log(LogLevel::Info, None, &format!("setup: {}", command.join(" ")));
            }
            Event::SetupFinished { failure: Some(x), .. } => {
                f.log(LogLevel::Error, None, &format!("setup: {}", x.message));
            }
            Event::AppConnected { app, driver, platform, .. } => {
                f.log(LogLevel::Info, Some(app), &format!("connected ({driver}, {platform})"));
            }
            Event::StepStarted { step, text, app, .. } => {
                self.steps.insert(step.clone(), (text.clone(), app.clone()));
            }
            Event::Log { app, level, message, .. } => f.log(*level, app.as_deref(), message),
            Event::StepFinished { step, status, duration_ms, failure, .. } => {
                let (text, app) = self.steps.remove(step).unwrap_or_default();
                let (level, how) = match status {
                    StepStatus::Passed => (LogLevel::Info, "passed"),
                    StepStatus::Skipped => (LogLevel::Info, "skipped"),
                    StepStatus::Warned => (LogLevel::Warning, "failed, and was optional"),
                    StepStatus::Failed => (LogLevel::Error, "failed"),
                };
                let mut line = format!("{text}: {how} in {duration_ms} ms");
                if let Some(x) = failure {
                    line.push_str(&format!(": {}: {}", x.code, x.message));
                }
                f.log(level, app.as_deref(), &line);
            }
            Event::RunFinished { .. } => f.log(LogLevel::Info, None, "ended"),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_page_opened_later_gets_what_was_said_before_once() {
        let feed = Feed::new();
        for i in 0..KEPT + 5 {
            feed.log(LogLevel::Info, None, &format!("line {i}"));
        }
        let (kept, mut rest) = feed.follow();
        assert_eq!(kept.len(), KEPT);
        assert!(kept[0].contains("line 5\""), "{}", kept[0]);
        assert!(rest.try_recv().is_err(), "nothing twice");
        feed.log(LogLevel::Info, None, "after");
        assert!(rest.try_recv().unwrap().contains("after"));
    }
}
