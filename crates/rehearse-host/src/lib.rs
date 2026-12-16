//! The session host: a [`Session`](rehearse_core::Session) kept running in a
//! process of its own, so commands from a shell (`rehearse do`, `rehearse
//! tree`) reach the same apps one after another.
//!
//! The host listens where only its user can connect: a named pipe on Windows
//! that refuses remote clients, a Unix socket inside a folder only its user
//! may open elsewhere. There is no port and no token. Each connection carries
//! one request and its answer, as a line of JSON each.
//!
//! [`studio`] is the other way in, for `rehearse studio` alone: a browser can't
//! open a socket file, so it has a port on this machine, and a token.
//!
//! A host writes `session.json` in its results folder when it is ready, and
//! marks it ended when it stops, so later commands find it by looking there.

mod endpoint;
mod registry;
pub mod studio;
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
pub use registry::{SessionFile, alive, find, find_for, index_dir, latest_runs};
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
            // Ended some other way than by a request here (Studio starting another).
            () = session.ended() => break,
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

/// Puts a session where this workspace's commands find it: listening first,
/// then `session.json`, so whoever reads the file can connect. The task ends when the session does.
/// With its workspace's folder, it is found from the index too, whatever folder its results are in.
pub async fn host(
    session: Session,
    id: &str,
    flow: String,
    results: &Path,
    workspace: Option<&Path>,
    idle: Duration,
) -> std::io::Result<tokio::task::JoinHandle<std::io::Result<()>>> {
    let endpoint = Endpoint::for_session(id);
    let file = SessionFile {
        id: id.to_string(),
        pid: std::process::id(),
        endpoint: endpoint.name().to_string(),
        apps: session.info().apps.clone(),
        platform: session.info().platform.clone(),
        flow,
        results: results.to_path_buf(),
        ended: false,
        workspace: workspace.map(|w| std::fs::canonicalize(w).unwrap_or_else(|_| w.to_path_buf())),
    };
    let path = results.join(SessionFile::NAME);
    let serving = tokio::spawn({
        let endpoint = endpoint.clone();
        async move { serve(session, endpoint, &path, idle).await }
    });
    for _ in 0..100 {
        if call_with(&endpoint, &Request::Info, Duration::from_secs(1)).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    file.write(results)?;
    // Found from the index too; one that can't be indexed is still found under its results folder.
    let _ = registry::index(&file);
    Ok(serving)
}

/// A name for a session: 128 random bits in hex, so nobody can guess it and
/// take its pipe or socket first.
pub fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(format!("no randomness for a session's id: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

async fn answer(session: &Session, req: Request) -> (Answer, bool) {
    let a = match req {
        Request::Info => Ok(Answer::Info(session.info().clone())),
        Request::Step { step, app } => match parse_step(&step, app) {
            Err(f) => Err(f),
            // A person at a shell and an agent in one look the same from here.
            Ok(s) => match session.agents() {
                Ok(()) => session.step(s).await.map(Answer::Step),
                Err(f) => Err(f),
            },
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
