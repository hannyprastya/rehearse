//! A browser's DevTools protocol over two pipes the browser inherits, as
//! `--remote-debugging-pipe` has it: nothing listens on a port, so no other
//! process on the machine, nor another user, can reach the browser.
//!
//! Each message is JSON, ended by a NUL byte. Commands are answered by id;
//! events are handed to whoever listens, with the session they came from.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot};

/// An event: the session it came from (none for the browser's own), its method, its parameters.
pub type DevtoolsEvent = (Option<String>, String, Value);

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

const CLOSED: &str = "the browser closed its connection";

/// A connection to a browser's DevTools protocol. Several calls may wait at once.
pub struct Devtools {
    outbox: mpsc::Sender<Vec<u8>>,
    waiting: Waiting,
    next: AtomicU64,
    events: broadcast::Sender<DevtoolsEvent>,
    alive: Arc<AtomicBool>,
}

impl std::fmt::Debug for Devtools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Devtools").field("alive", &self.alive()).finish()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Devtools {
    /// Speaks the protocol over `from`, what the browser writes, and `to`,
    /// what it reads. Each is a thread's: a pipe can't be waited on otherwise
    /// everywhere.
    pub fn over(from: impl Read + Send + 'static, to: impl Write + Send + 'static) -> Self {
        let waiting: Waiting = Arc::default();
        let (events, _) = broadcast::channel(1024);
        let alive = Arc::new(AtomicBool::new(true));
        let (outbox, sending) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut to = to;
            for mut message in sending {
                message.push(0);
                if to.write_all(&message).and_then(|()| to.flush()).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn({
            let (waiting, events, alive) = (waiting.clone(), events.clone(), alive.clone());
            move || {
                let mut from = BufReader::new(from);
                let mut message = Vec::new();
                loop {
                    message.clear();
                    match from.read_until(0, &mut message) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    if message.last() == Some(&0) {
                        message.pop();
                    }
                    let Ok(v) = serde_json::from_slice::<Value>(&message) else { continue };
                    if let Some(id) = v.get("id").and_then(Value::as_u64) {
                        if let Some(tx) = lock(&waiting).remove(&id) {
                            let r = match v.get("error") {
                                Some(e) => {
                                    Err(e.get("message").and_then(Value::as_str).unwrap_or("failed").to_string())
                                }
                                None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                            };
                            let _ = tx.send(r);
                        }
                    } else if let Some(method) = v.get("method").and_then(Value::as_str) {
                        let session = v.get("sessionId").and_then(Value::as_str).map(str::to_string);
                        let params = v.get("params").cloned().unwrap_or(Value::Null);
                        let _ = events.send((session, method.to_string(), params));
                    }
                }
                alive.store(false, Ordering::SeqCst);
                // Whoever waits hears the connection went.
                for (_, tx) in lock(&waiting).drain() {
                    let _ = tx.send(Err(CLOSED.into()));
                }
            }
        });
        Devtools { outbox, waiting, next: AtomicU64::new(0), events, alive }
    }

    /// Sends a command, to a session or (none) to the browser, and waits for its answer.
    /// A command not answered within `limit` fails as `the browser did not answer …`.
    pub async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = oneshot::channel();
        lock(&self.waiting).insert(id, tx);
        // Gone before it was asked: the reader drained the waiting already.
        if !self.alive() {
            lock(&self.waiting).remove(&id);
            return Err(CLOSED.into());
        }
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        if self.outbox.send(msg.to_string().into_bytes()).is_err() {
            lock(&self.waiting).remove(&id);
            return Err(CLOSED.into());
        }
        match tokio::time::timeout(limit, rx).await {
            Ok(Ok(r)) => r.map_err(|e| if e == CLOSED { e } else { format!("`{method}`: {e}") }),
            Ok(Err(_)) => Err(CLOSED.into()),
            Err(_) => {
                lock(&self.waiting).remove(&id);
                Err(format!("the browser did not answer `{method}`"))
            }
        }
    }

    /// Events from now on.
    pub fn events(&self) -> broadcast::Receiver<DevtoolsEvent> {
        self.events.subscribe()
    }

    /// Whether the browser's end is still open.
    pub fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
}

/// Starts a Chromium browser (Chrome, Edge) with its DevTools protocol on two
/// pipes, and connects to it. The command is given the arguments that say so.
pub fn spawn_browser(command: &mut tokio::process::Command) -> std::io::Result<(tokio::process::Child, Devtools)> {
    #[cfg(windows)]
    {
        windows::spawn_browser(command)
    }
    #[cfg(unix)]
    {
        unix::spawn_browser(command)
    }
}

/// Windows passes no descriptors past the standard three, so the browser is
/// told its pipes' handles: `--remote-debugging-io-pipes=<it reads>,<it writes>`.
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use core::ffi::c_void;
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::Mutex;

    use super::Devtools;

    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreatePipe(read: *mut *mut c_void, write: *mut *mut c_void, attributes: *mut c_void, size: u32) -> i32;
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    }

    /// One browser started at a time from here: the browser's ends are
    /// inheritable while it starts, and another start meanwhile would take them too.
    static STARTING: Mutex<()> = Mutex::new(());

    /// An anonymous pipe, synchronous at both ends: its read end, then its write end.
    fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut read, mut write) = (core::ptr::null_mut(), core::ptr::null_mut());
        // SAFETY: both pointers are this function's own, written only on
        // success; no attributes, so neither handle is inherited yet.
        if unsafe { CreatePipe(&mut read, &mut write, core::ptr::null_mut(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreatePipe made both handles, and nothing else owns them.
        Ok(unsafe { (OwnedHandle::from_raw_handle(read), OwnedHandle::from_raw_handle(write)) })
    }

    fn inheritable(h: &OwnedHandle) -> io::Result<()> {
        // SAFETY: `h` is open for the call; only its inherit flag changes.
        if unsafe { SetHandleInformation(h.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn spawn_browser(
        command: &mut tokio::process::Command,
    ) -> io::Result<(tokio::process::Child, Devtools)> {
        let (it_reads, we_write) = pipe()?;
        let (we_read, it_writes) = pipe()?;
        let child = {
            let _alone = STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            inheritable(&it_reads)?;
            inheritable(&it_writes)?;
            command.arg("--remote-debugging-pipe").arg(format!(
                "--remote-debugging-io-pipes={},{}",
                it_reads.as_raw_handle() as usize,
                it_writes.as_raw_handle() as usize
            ));
            let child = command.spawn();
            // The browser has its own copies now; ours close, so its end alone holds each pipe open.
            drop((it_reads, it_writes));
            child?
        };
        Ok((child, Devtools::over(std::fs::File::from(we_read), std::fs::File::from(we_write))))
    }
}

/// Elsewhere the browser reads its commands on descriptor 3 and writes on 4.
#[cfg(unix)]
#[allow(unsafe_code)]
mod unix {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

    use super::Devtools;

    /// A copy of `fd` above the descriptors the browser is given, closed on exec:
    /// so putting one at 3 can't overwrite the other.
    fn high_copy(fd: RawFd) -> io::Result<OwnedFd> {
        // SAFETY: `fd` is open; F_DUPFD_CLOEXEC returns a new descriptor, owned here.
        let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
        if copy < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `copy` was just made, and nothing else owns it.
        Ok(unsafe { OwnedFd::from_raw_fd(copy) })
    }

    pub(super) fn spawn_browser(
        command: &mut tokio::process::Command,
    ) -> io::Result<(tokio::process::Child, Devtools)> {
        let (it_reads, we_write) = io::pipe()?;
        let (we_read, it_writes) = io::pipe()?;
        let (r, w) = (high_copy(it_reads.as_raw_fd())?, high_copy(it_writes.as_raw_fd())?);
        drop((it_reads, it_writes));
        let (rfd, wfd) = (r.as_raw_fd(), w.as_raw_fd());
        command.arg("--remote-debugging-pipe");
        // SAFETY: between fork and exec only dup2, which is async-signal-safe,
        // runs; both descriptors are open in the child, being copies of the
        // parent's, and above 4, so neither is overwritten before it is copied.
        // dup2 leaves the new descriptors open across exec.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(rfd, 3) < 0 || libc::dup2(wfd, 4) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn();
        drop((r, w));
        Ok((child?, Devtools::over(we_read, we_write)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A browser of our own on the other end of two pipes: it answers each
    /// command with its method, fails `Fail`, ignores `Ignore`, and sends an
    /// event before each answer.
    fn fake() -> Devtools {
        let (from_browser, browser_writes) = std::io::pipe().unwrap();
        let (browser_reads, to_browser) = std::io::pipe().unwrap();
        std::thread::spawn(move || {
            let (mut out, mut input) = (browser_writes, BufReader::new(browser_reads));
            let mut m = Vec::new();
            while input.read_until(0, &mut m).unwrap_or(0) > 0 {
                m.pop();
                let v: Value = serde_json::from_slice(&m).unwrap();
                m.clear();
                let method = v["method"].as_str().unwrap().to_string();
                if method == "Ignore" {
                    continue;
                }
                if method == "Close" {
                    return;
                }
                let event = json!({ "method": "Seen", "params": { "m": method }, "sessionId": v["sessionId"] });
                let answer = if method == "Fail" {
                    json!({ "id": v["id"], "error": { "message": "no such thing" } })
                } else {
                    json!({ "id": v["id"], "result": { "m": method, "session": v["sessionId"] } })
                };
                for msg in [event, answer] {
                    out.write_all(msg.to_string().as_bytes()).unwrap();
                    out.write_all(&[0]).unwrap();
                }
            }
        });
        Devtools::over(from_browser, to_browser)
    }

    const SOON: Duration = Duration::from_secs(5);

    #[tokio::test]
    async fn commands_are_answered_by_id_and_events_say_their_session() {
        let d = fake();
        let mut events = d.events();
        let (a, b) =
            tokio::join!(d.call(None, "One", json!({}), SOON), d.call(Some("s1"), "Two", json!({ "x": 1 }), SOON));
        assert_eq!(a.unwrap(), json!({ "m": "One", "session": null }));
        assert_eq!(b.unwrap(), json!({ "m": "Two", "session": "s1" }));
        let mut seen = vec![events.recv().await.unwrap(), events.recv().await.unwrap()];
        seen.sort_by(|x, y| x.1.cmp(&y.1).then(x.2.to_string().cmp(&y.2.to_string())));
        assert!(seen.iter().any(|e| e.0.as_deref() == Some("s1") && e.2 == json!({ "m": "Two" })), "{seen:?}");
        assert!(seen.iter().any(|e| e.0.is_none() && e.2 == json!({ "m": "One" })), "{seen:?}");
    }

    #[tokio::test]
    async fn a_failure_a_silence_and_a_closed_browser_each_say_so() {
        let d = fake();
        assert_eq!(d.call(None, "Fail", json!({}), SOON).await.unwrap_err(), "`Fail`: no such thing");
        let silent = d.call(None, "Ignore", json!({}), Duration::from_millis(200)).await.unwrap_err();
        assert_eq!(silent, "the browser did not answer `Ignore`");
        let _ = d.call(None, "Close", json!({}), Duration::from_secs(2)).await;
        let deadline = std::time::Instant::now() + SOON;
        while d.alive() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!d.alive());
        assert_eq!(d.call(None, "One", json!({}), SOON).await.unwrap_err(), CLOSED);
    }
}
