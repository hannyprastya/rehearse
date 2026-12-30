//! The agent: the workspace's model taking steps towards a person's goal,
//! one a turn, until it is done, stuck, stopped, or out of turns.

use std::sync::{Arc, Mutex, PoisonError};

use rehearse_core::assist::{Assistant, Move};
use rehearse_core::{Session, StepReport};
use rehearse_ports::events::StepStatus;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::Studio;
use super::feed::Feed;

/// The most turns a goal may take.
const TURNS: usize = 30;
/// This many failures in a row, and it is going nowhere.
const FAILURES: usize = 5;

/// The agent at work, if it is.
#[derive(Debug, Default)]
pub(super) struct Agent(Mutex<Option<watch::Sender<bool>>>);

impl Agent {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<watch::Sender<bool>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn busy(&self) -> bool {
        self.lock().is_some()
    }

    /// Asks it to stop: at once when it is thinking, or once its step is done.
    pub(super) fn stop(&self) {
        if let Some(tx) = &*self.lock() {
            let _ = tx.send(true);
        }
    }

    /// Marks it at work, unless it already is.
    fn begin(&self) -> Option<watch::Receiver<bool>> {
        let mut at = self.lock();
        if at.is_some() {
            return None;
        }
        let (tx, rx) = watch::channel(false);
        *at = Some(tx);
        Some(rx)
    }
}

/// Sets the agent to a goal. Returns at once; what it does goes to the feed.
pub(super) fn start(
    studio: &Arc<Studio>,
    session: Session,
    assistant: Assistant,
    app: Option<String>,
    goal: String,
) -> Result<(), &'static str> {
    let stop = studio.agent.begin().ok_or("the agent is already at work")?;
    let studio = studio.clone();
    tokio::spawn(async move {
        let end = work(&studio.feed, &session, &assistant, app, &goal, stop).await;
        *studio.agent.lock() = None;
        studio.feed.agent(end);
    });
    Ok(())
}

async fn work(
    feed: &Feed,
    session: &Session,
    assistant: &Assistant,
    mut app: Option<String>,
    goal: &str,
    mut stop: watch::Receiver<bool>,
) -> Value {
    let ended = |how: &str, text: String| json!({ "end": how, "text": text });
    let mut taken: Vec<String> = Vec::new();
    let mut failures = 0;
    for turn in 1..=TURNS {
        if *stop.borrow() {
            return ended("stopped", "Stopped.".into());
        }
        let view = match session.for_model(app.clone(), vec![goal.to_string(), taken.join("\n")]).await {
            Ok(v) => v,
            Err(f) => return ended("failed", f.message),
        };
        let (goal, so_far) = (view.texts.first().cloned(), view.texts.get(1).cloned());
        let (goal, so_far) = (goal.unwrap_or_default(), so_far.unwrap_or_default());
        let next = tokio::select! {
            m = assistant.next(&view, &goal, &so_far) => m,
            _ = stop.changed() => return ended("stopped", "Stopped.".into()),
        };
        let (text, why) = match next {
            Err(e) => return ended("failed", e),
            Ok(Move::Done(why)) => return ended("done", why),
            Ok(Move::Stuck(why)) => return ended("stuck", why),
            Ok(Move::Look(other)) => {
                // Looked at now, so an app that is not there is told to the model and not the next turn's fault.
                match session.tree(Some(other.clone())).await {
                    Ok(_) => {
                        taken.push(format!("{turn}. looked at {other}"));
                        app = Some(other);
                    }
                    Err(f) => {
                        taken.push(format!("{turn}. could not look at {other}: {}", f.message));
                        failures += 1;
                    }
                }
                continue;
            }
            Ok(Move::Step { step, why }) => (step, why),
        };
        let took = match crate::parse_step(&text, None) {
            Ok(step) => session.step_for_model(step).await,
            Err(f) => Err(f),
        };
        let (line, how) = told(turn, &text, &why, took);
        if how["status"] == "failed" {
            failures += 1
        } else {
            failures = 0
        }
        taken.push(line);
        feed.agent(how);
        if failures >= FAILURES {
            return ended("stuck", format!("{FAILURES} steps failed one after another."));
        }
    }
    ended("stuck", format!("The goal was not met in {TURNS} steps."))
}

/// A turn, as the model is reminded of it and as the page shows it.
fn told(
    turn: usize,
    text: &str,
    why: &str,
    took: Result<StepReport, rehearse_ports::events::Failure>,
) -> (String, Value) {
    let (status, failure, written, asks) = match took {
        Ok(r) => (r.status, r.failure, r.written, r.instead.is_some()),
        Err(f) => (StepStatus::Failed, Some(f), None, false),
    };
    let how = match &failure {
        // A model gives an app no file by itself, so its next step closes the chooser.
        None if asks => format!(
            "{}: it opened a file chooser, and only a person can give it a file",
            format!("{status:?}").to_lowercase()
        ),
        None => format!("{status:?}").to_lowercase(),
        Some(f) => format!("{}: {}: {}", format!("{status:?}").to_lowercase(), f.code, f.message),
    };
    let shown =
        json!({ "turn": turn, "text": text, "why": why, "status": status, "failure": failure, "written": written });
    (format!("{turn}. {text} -> {how}"), shown)
}
