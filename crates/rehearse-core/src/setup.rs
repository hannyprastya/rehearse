//! Commands a flow runs: `run` to its end, `start` left running until its
//! `ready` check passes. No shell, and everything a command starts is
//! ended with it.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Child;

const KEEP_LINES: usize = 200;

/// What a command printed, the last lines of it.
#[derive(Debug, Clone, Default)]
pub struct Output(Arc<Mutex<VecDeque<String>>>);

impl Output {
    fn push(&self, line: String) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() == KEEP_LINES {
            q.pop_front();
        }
        q.push_back(line);
    }
    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect()
    }
    fn contains(&self, text: &str) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| l.contains(text))
    }
    fn tail(&self, n: usize) -> String {
        let l = self.lines();
        let start = l.len().saturating_sub(n);
        l[start..].join("\n")
    }
}

fn spawn(cmd: &[String], cwd: &Path) -> Result<Child, String> {
    let (program, args) = cmd.split_first().ok_or("an empty command")?;
    let path = rehearse_process::resolve(program, cwd).map_err(|e| e.0)?;
    rehearse_process::command(&path, args, cwd).spawn().map_err(|e| format!("`{program}` could not start: {e}"))
}

fn read_lines(child: &mut Child, output: &Output) {
    if let Some(out) = child.stdout.take() {
        let o = output.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                o.push(l);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let o = output.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                o.push(l);
            }
        });
    }
}

/// What `run` gives back.
#[derive(Debug, Clone)]
pub struct Finished {
    pub stdout: String,
}

/// Runs a command to its end. A non-zero exit, or the time running out, is a failure.
pub async fn run_to_end(cmd: &[String], cwd: &Path, timeout: Duration) -> Result<Finished, String> {
    let mut child = spawn(cmd, cwd)?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let collect = async {
        let mut out = Vec::new();
        let mut err = Vec::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_end(&mut out).await;
        }
        if let Some(s) = stderr.as_mut() {
            let _ = s.read_to_end(&mut err).await;
        }
        (out, err)
    };
    let finished = tokio::time::timeout(timeout, async {
        let (out, err) = collect.await;
        let status = child.wait().await;
        (out, err, status)
    })
    .await;
    match finished {
        Err(_) => {
            rehearse_process::kill_tree(&mut child).await;
            Err(format!("`{}` was still running after {}s, and was stopped", cmd.join(" "), timeout.as_secs()))
        }
        Ok((out, err, status)) => {
            let status = status.map_err(|e| e.to_string())?;
            let stdout = String::from_utf8_lossy(&out).into_owned();
            if status.success() {
                Ok(Finished { stdout })
            } else {
                let err = String::from_utf8_lossy(&err);
                let tail: Vec<&str> = err.lines().rev().take(10).collect::<Vec<_>>().into_iter().rev().collect();
                Err(format!(
                    "`{}` ended with {status}{}",
                    cmd.join(" "),
                    if tail.is_empty() { String::new() } else { format!(":\n{}", tail.join("\n")) }
                ))
            }
        }
    }
}

/// When a started command is ready.
#[derive(Debug, Clone, Default)]
pub struct ReadyCheck {
    pub http: Option<String>,
    pub port: Option<u16>,
    pub line: Option<String>,
}

/// A command left running.
#[derive(Debug)]
pub struct Started {
    pub command: String,
    child: Child,
    pub output: Output,
}

impl Started {
    pub async fn stop(&mut self) {
        rehearse_process::kill_tree(&mut self.child).await;
    }
}

/// Starts a command and waits for its ready check. The process must still
/// be running when the check passes, so a server left over from before,
/// answering on the same port, doesn't pass for this one.
pub async fn start(cmd: &[String], cwd: &Path, ready: &ReadyCheck, timeout: Duration) -> Result<Started, String> {
    let mut child = spawn(cmd, cwd)?;
    let output = Output::default();
    read_lines(&mut child, &output);
    let mut started = Started { command: cmd.join(" "), child, output };
    if ready.http.is_none() && ready.port.is_none() && ready.line.is_none() {
        return Ok(started);
    }
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if let Ok(Some(status)) = started.child.try_wait() {
            return Err(format!(
                "`{}` ended ({status}) before it was ready:\n{}",
                started.command,
                started.output.tail(10)
            ));
        }
        if is_ready(ready, &started.output).await {
            // Still ours? A check can pass against an old server while this one dies on a taken port.
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Ok(Some(status)) = started.child.try_wait() {
                return Err(format!(
                    "`{}` ended ({status}), though something answered its ready check: is another copy already running?\n{}",
                    started.command,
                    started.output.tail(10)
                ));
            }
            return Ok(started);
        }
        if tokio::time::Instant::now() >= deadline {
            started.stop().await;
            return Err(format!(
                "`{}` was not ready after {}s:\n{}",
                started.command,
                timeout.as_secs(),
                started.output.tail(10)
            ));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn is_ready(ready: &ReadyCheck, output: &Output) -> bool {
    if let Some(port) = ready.port {
        if TcpStream::connect(("127.0.0.1", port)).await.is_err() {
            return false;
        }
    }
    if let Some(line) = &ready.line {
        if !output.contains(line) {
            return false;
        }
    }
    if let Some(url) = &ready.http {
        if !matches!(http_status(url).await, Ok(s) if s < 400) {
            return false;
        }
    }
    true
}

/// The status of a GET to an `http://` address. Enough for a ready check;
/// the `http` step proper uses a full client.
pub async fn http_status(url: &str) -> Result<u16, String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| format!("`{url}` is not an http:// address"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => {
            (h.trim_matches(['[', ']']), p.parse::<u16>().map_err(|_| format!("`{url}`: bad port"))?)
        }
        _ => (authority.trim_matches(['[', ']']), 80),
    };
    // Each address its own try: `localhost` is `::1` before `127.0.0.1`, and
    // Windows takes two seconds to refuse a port nothing listens on.
    let addresses: Vec<std::net::SocketAddr> =
        tokio::net::lookup_host((host, port)).await.map_err(|e| e.to_string())?.collect();
    let mut stream = None;
    let mut last = "no address".to_string();
    for a in addresses {
        match tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(a)).await {
            Ok(Ok(s)) => {
                stream = Some(s);
                break;
            }
            Ok(Err(e)) => last = e.to_string(),
            Err(_) => last = "timed out".to_string(),
        }
    }
    let mut stream = stream.ok_or(last)?;
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nUser-Agent: rehearse\r\n\r\n");
    stream.write_all(request.as_bytes()).await.map_err(|e| e.to_string())?;
    let mut first = String::new();
    let mut reader = BufReader::new(stream);
    tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut first))
        .await
        .map_err(|_| "no answer".to_string())?
        .map_err(|e| e.to_string())?;
    first
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("`{url}` did not answer as HTTP"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Vec<String> {
        if cfg!(windows) {
            vec!["cmd".into(), "/c".into(), script.into()]
        } else {
            vec!["sh".into(), "-c".into(), script.into()]
        }
    }

    #[tokio::test]
    async fn run_gives_its_output_or_its_failure() {
        let dir = tempfile::tempdir().unwrap();
        let ok = run_to_end(&shell("echo hello"), dir.path(), Duration::from_secs(10)).await.unwrap();
        assert_eq!(ok.stdout.trim(), "hello");
        let e =
            run_to_end(&shell("echo broken 1>&2 && exit 3"), dir.path(), Duration::from_secs(10)).await.unwrap_err();
        assert!(e.contains("ended with") && e.contains("broken"), "{e}");
    }

    #[tokio::test]
    async fn run_is_stopped_at_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let slow = if cfg!(windows) { shell("ping -n 30 127.0.0.1 > nul") } else { shell("sleep 30") };
        let e = run_to_end(&slow, dir.path(), Duration::from_millis(500)).await.unwrap_err();
        assert!(e.contains("still running"), "{e}");
    }

    #[tokio::test]
    async fn start_waits_for_a_line() {
        let dir = tempfile::tempdir().unwrap();
        let script = if cfg!(windows) {
            "echo starting && echo listening on 9 && ping -n 30 127.0.0.1 > nul"
        } else {
            "echo starting; echo listening on 9; sleep 30"
        };
        let ready = ReadyCheck { line: Some("listening".into()), ..Default::default() };
        let mut s = start(&shell(script), dir.path(), &ready, Duration::from_secs(10)).await.unwrap();
        assert!(s.output.lines().iter().any(|l| l.contains("listening")));
        s.stop().await;
    }

    #[tokio::test]
    async fn a_command_that_ends_before_ready_fails_with_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let ready = ReadyCheck { line: Some("never".into()), ..Default::default() };
        let e =
            start(&shell("echo port in use && exit 1"), dir.path(), &ready, Duration::from_secs(10)).await.unwrap_err();
        assert!(e.contains("before it was ready") && e.contains("port in use"), "{e}");
    }

    #[tokio::test]
    async fn the_http_check_reads_a_status() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            for status in ["200 OK", "503 Service Unavailable"] {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).await;
            }
        });
        assert_eq!(http_status(&format!("http://127.0.0.1:{port}/health")).await.unwrap(), 200);
        assert_eq!(http_status(&format!("http://127.0.0.1:{port}/health")).await.unwrap(), 503);
        assert!(http_status("https://x").await.is_err());
    }
}
