//! A connection to a browser's DevTools protocol, attached to one page:
//! commands answered by id, events passed to whoever listens. Several calls
//! may wait at once.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::lock;

type Sink = SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>;
type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// The longest a command may take.
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// An event from the page: its method, and its parameters.
pub(crate) type CdpEvent = (String, Value);

pub(crate) struct Cdp {
    sink: tokio::sync::Mutex<Sink>,
    waiting: Waiting,
    next: AtomicU64,
    session: String,
    events: broadcast::Sender<CdpEvent>,
    alive: Arc<AtomicBool>,
    reader: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Cdp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cdp").field("session", &self.session).finish()
    }
}

impl Drop for Cdp {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

/// The browser's debugging address, from the file it writes into its profile.
async fn debugging_address(profile: &Path, limit: Duration) -> Result<String, String> {
    let file = profile.join("DevToolsActivePort");
    let deadline = tokio::time::Instant::now() + limit;
    while tokio::time::Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                return Ok(format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("the browser did not open its debugging port".into())
}

impl Cdp {
    /// Connects to the browser started with `profile`, and attaches to its page.
    pub(crate) async fn connect(profile: &Path, limit: Duration) -> Result<Self, String> {
        let address = debugging_address(profile, limit).await?;
        let (socket, _) = tokio_tungstenite::connect_async(address.as_str()).await.map_err(|e| e.to_string())?;
        let (sink, mut stream) = socket.split();
        let waiting: Waiting = Default::default();
        let (events, _) = broadcast::channel(1024);
        let alive = Arc::new(AtomicBool::new(true));
        let session: Arc<Mutex<Option<String>>> = Default::default();
        let reader = {
            let (waiting, events, alive, session) = (waiting.clone(), events.clone(), alive.clone(), session.clone());
            tokio::spawn(async move {
                while let Some(Ok(msg)) = stream.next().await {
                    let Message::Text(text) = msg else { continue };
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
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
                        let ours = lock(&session).clone();
                        if ours.is_some() && v.get("sessionId").and_then(Value::as_str) == ours.as_deref() {
                            let _ = events.send((method.to_string(), v.get("params").cloned().unwrap_or(Value::Null)));
                        }
                    }
                }
                alive.store(false, Ordering::SeqCst);
                // Whoever waits hears the connection went.
                for (_, tx) in lock(&waiting).drain() {
                    let _ = tx.send(Err("the browser closed its connection".into()));
                }
            })
        };
        let mut cdp = Cdp {
            sink: tokio::sync::Mutex::new(sink),
            waiting,
            next: AtomicU64::new(0),
            session: String::new(),
            events,
            alive,
            reader,
        };
        // The page the browser opened with: there is one once it has started.
        let deadline = tokio::time::Instant::now() + limit;
        let target = loop {
            let targets = cdp.send(None, "Target.getTargets", json!({})).await?;
            let page = targets
                .get("targetInfos")
                .and_then(Value::as_array)
                .and_then(|ts| ts.iter().find(|t| t.get("type").and_then(Value::as_str) == Some("page")).cloned());
            if let Some(p) = page {
                break p.get("targetId").and_then(Value::as_str).unwrap_or_default().to_string();
            }
            if tokio::time::Instant::now() > deadline {
                return Err("the browser opened no page".into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let attached = cdp.send(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?;
        let id = attached.get("sessionId").and_then(Value::as_str).ok_or("the page took no session")?.to_string();
        *lock(&session) = Some(id.clone());
        cdp.session = id;
        Ok(cdp)
    }

    async fn send(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        self.send_within(session, method, params, CALL_LIMIT).await
    }

    async fn send_within(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = oneshot::channel();
        lock(&self.waiting).insert(id, tx);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let sent = self.sink.lock().await.send(Message::text(msg.to_string())).await;
        if let Err(e) = sent {
            lock(&self.waiting).remove(&id);
            return Err(format!("the browser's connection: {e}"));
        }
        match tokio::time::timeout(limit, rx).await {
            Ok(Ok(r)) => r.map_err(|e| format!("`{method}`: {e}")),
            Ok(Err(_)) => Err("the browser closed its connection".into()),
            Err(_) => {
                lock(&self.waiting).remove(&id);
                Err(format!("the browser did not answer `{method}`"))
            }
        }
    }

    /// A command to the page that must answer within `limit`.
    pub(crate) async fn call_within(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        self.send_within(Some(&self.session), method, params, limit).await
    }

    /// A command to the page.
    pub(crate) async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.send(Some(&self.session), method, params).await
    }

    /// An input event whose answer may never come: the page it went to left
    /// (a key that submits a form, a click on a link), and the browser would
    /// wait seconds for the old page to take it. Done once sent, if no answer comes soon.
    pub(crate) async fn input(&self, method: &str, params: Value) -> Result<(), String> {
        match self.send_within(Some(&self.session), method, params, Duration::from_millis(800)).await {
            Err(e) if e.starts_with("the browser did not answer") => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// Runs `expression` in the page, awaiting it when it is a promise; its value.
    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }))
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            let text = e.pointer("/exception/description").or_else(|| e.get("text")).cloned().unwrap_or_default();
            return Err(format!("the page failed: {}", text.as_str().unwrap_or("an exception")));
        }
        Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    pub(crate) fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events.subscribe()
    }

    pub(crate) fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }
}
