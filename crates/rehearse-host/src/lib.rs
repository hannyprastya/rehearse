//! The session host: a [`Session`](rehearse_core::Session) kept running in a
//! process of its own, so commands from a shell (`rehearse do`, `rehearse
//! tree`) reach the same apps one after another.
//!
//! The host listens where only its user can connect: a named pipe on Windows
//! that refuses remote clients, a Unix socket inside a folder only its user
//! may open elsewhere. There is no port and no token. Each connection carries
//! one request and its answer, as a line of JSON each.
//!
//! A host writes `session.json` in its results folder when it is ready, and
//! marks it ended when it stops, so later commands find it by looking there.

mod endpoint;
mod registry;
mod wire;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rehearse_core::Session;
use rehearse_ports::events::Failure;
use rehearse_protocol::ErrorCode;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use tokio::time::Instant;

pub use endpoint::{Endpoint, call_with};
pub use registry::{SessionFile, alive, find, latest_runs};
pub use wire::{Answer, Reply, Request};

fn fail(code: ErrorCode, message: impl Into<String>) -> Failure {
    Failure { code, message: message.into(), nearest: Vec::new() }
}

/// How long a host nobody has spoken to stays up.
pub const IDLE: Duration = Duration::from_secs(30 * 60);

/// Serves a session until it is told to stop or nobody has spoken to it for `idle`.
/// Then stops the session (its apps, what setup started) and marks its file ended.
pub async fn serve(session: Session, endpoint: Endpoint, file: &Path, idle: Duration) -> std::io::Result<()> {
    let mut listener = endpoint.listen()?;
    let last = Arc::new(Mutex::new(Instant::now()));
    let stop = Arc::new(tokio::sync::Notify::new());
    loop {
        let since = *last.lock().await;
        let quiet_until = since + idle;
        tokio::select! {
            conn = listener.accept() => {
                let Ok(conn) = conn else { continue };
                *last.lock().await = Instant::now();
                let (session, stop) = (session.clone(), stop.clone());
                tokio::spawn(async move {
                    let (r, mut w) = tokio::io::split(conn);
                    let mut lines = BufReader::new(r).lines();
                    let Ok(Some(line)) = lines.next_line().await else { return };
                    let (answer, stopping) = match serde_json::from_str::<Request>(&line) {
                        Ok(req) => answer(&session, req).await,
                        Err(e) => (Answer::Failed(fail(ErrorCode::BadFlow, format!("a request the host can't read: {e}"))), false),
                    };
                    let mut out = serde_json::to_string(&answer).unwrap_or_default();
                    out.push('\n');
                    let _ = w.write_all(out.as_bytes()).await;
                    let _ = w.flush().await;
                    if stopping {
                        stop.notify_one();
                    }
                });
            }
            () = stop.notified() => break,
            () = tokio::time::sleep_until(quiet_until) => {
                if *last.lock().await == since {
                    break;
                }
            }
        }
    }
    session.stop().await;
    registry::mark_ended(file);
    Ok(())
}

async fn answer(session: &Session, req: Request) -> (Answer, bool) {
    let a = match req {
        Request::Info => Ok(Answer::Info(session.info().clone())),
        Request::Step { step, app } => match parse_step(&step, app) {
            Err(f) => Err(f),
            Ok(s) => session.step(s).await.map(Answer::Step),
        },
        Request::Tree { app } => session.tree(app).await.map(Answer::Tree),
        Request::Screenshot { app, device, out } => match session.screenshot(app, device).await {
            Err(f) => Err(f),
            Ok(png) => std::fs::write(&out, png)
                .map(|()| Answer::Saved(out.clone()))
                .map_err(|e| fail(ErrorCode::Internal, format!("writing {out}: {e}"))),
        },
        Request::Steps => session.steps().await.map(Answer::Flow),
        Request::Stop => {
            session.stop().await;
            return (Answer::Stopped, true);
        }
    };
    (a.unwrap_or_else(Answer::Failed), false)
}

/// A step as YAML or JSON, with `on:` set when the request names the app.
pub fn parse_step(text: &str, app: Option<String>) -> Result<rehearse_flow::Step, Failure> {
    let mut step: rehearse_flow::Step =
        serde_yaml_ng::from_str(text).map_err(|e| fail(ErrorCode::BadFlow, format!("not a step: {e}")))?;
    if app.is_some() {
        step.on = app;
    }
    Ok(step)
}
