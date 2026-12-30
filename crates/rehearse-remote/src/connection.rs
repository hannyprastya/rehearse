use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use rehearse_ports::{Driver, DriverError, Shot};
use rehearse_protocol::{
    Action, DriverEvent, ErrorCode, Hello, PROTOCOL, RpcMessage, SCREENSHOT_ID_BYTES, Settled, Size, Tree, method,
};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

type Reply = Result<Value, DriverError>;
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Reply>>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

static NO_HELLO: LazyLock<Hello> = LazyLock::new(|| Hello {
    driver: String::new(),
    version: String::new(),
    protocols: Vec::new(),
    platform: String::new(),
    locale: None,
    screen: Size::default(),
    abilities: Vec::new(),
    actions: Vec::new(),
});

fn closed() -> DriverError {
    DriverError::new(ErrorCode::AppCrashed, "the app's connection closed")
}

/// A driver inside an app, reached over its socket.
#[derive(Debug)]
pub struct RemoteDriver {
    hello: OnceLock<Hello>,
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
    /// Screenshots that arrived as binary frames, by request id.
    binaries: Arc<Mutex<HashMap<u64, Vec<u8>>>>,
    next: AtomicU64,
    events: broadcast::Sender<DriverEvent>,
    connected: Arc<AtomicBool>,
}

/// Removes a request's entry if the caller stops waiting (the core timed it out).
struct Waiting<'a> {
    id: u64,
    pending: &'a Pending,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(self.pending).remove(&self.id);
    }
}

impl RemoteDriver {
    pub(crate) fn start(ws: WebSocketStream<TcpStream>) -> Arc<Self> {
        let (mut sink, mut stream) = ws.split();
        let (out, mut rx) = mpsc::unbounded_channel::<Message>();
        let pending: Pending = Default::default();
        let binaries: Arc<Mutex<HashMap<u64, Vec<u8>>>> = Default::default();
        let (events, _) = broadcast::channel(1024);
        let connected = Arc::new(AtomicBool::new(true));

        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                let closing = matches!(m, Message::Close(_));
                if sink.send(m).await.is_err() || closing {
                    break;
                }
            }
            let _ = sink.close().await;
        });

        {
            let (pending, binaries, events, connected) =
                (pending.clone(), binaries.clone(), events.clone(), connected.clone());
            tokio::spawn(async move {
                while let Some(Ok(m)) = stream.next().await {
                    match m {
                        Message::Text(t) => receive(t.as_str(), &pending, &events),
                        Message::Binary(b) if b.len() >= SCREENSHOT_ID_BYTES => {
                            let mut id = [0u8; SCREENSHOT_ID_BYTES];
                            id.copy_from_slice(&b[..SCREENSHOT_ID_BYTES]);
                            let id = u64::from_be_bytes(id);
                            // Only a picture that was asked for and is still waited on is kept, and
                            // those no longer waited on go: an app can't fill the runner's memory with them.
                            let waited: Vec<u64> = lock(&pending).keys().copied().collect();
                            let mut kept = lock(&binaries);
                            kept.retain(|k, _| waited.contains(k));
                            if waited.contains(&id) {
                                kept.insert(id, b[SCREENSHOT_ID_BYTES..].to_vec());
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                connected.store(false, Ordering::SeqCst);
                for (_, waiting) in lock(&pending).drain() {
                    let _ = waiting.send(Err(closed()));
                }
            });
        }

        Arc::new(Self { hello: OnceLock::new(), out, pending, binaries, next: AtomicU64::new(1), events, connected })
    }

    /// Asks `hello`, and checks the driver speaks this runner's protocol.
    pub(crate) async fn handshake(&self) -> Result<(), DriverError> {
        let (_, v) = self.request(method::HELLO, json!({ "protocol": PROTOCOL })).await?;
        let hello: Hello = serde_json::from_value(v)
            .map_err(|e| DriverError::new(ErrorCode::Internal, format!("its hello could not be read: {e}")))?;
        if !hello.protocols.iter().any(|p| p == PROTOCOL) {
            return Err(DriverError::new(
                ErrorCode::NotConnected,
                format!(
                    "its driver ({} {}) speaks {}, and this runner speaks {PROTOCOL}: use versions of the two that match",
                    hello.driver,
                    hello.version,
                    hello.protocols.join(", ")
                ),
            ));
        }
        let _ = self.hello.set(hello);
        Ok(())
    }

    pub(crate) fn close(&self) {
        self.connected.store(false, Ordering::SeqCst);
        let _ = self.out.send(Message::Close(None));
    }

    /// The picture a `screenshot` request brings, in its binary frame. A driver from before `scale`
    /// says none in its answer: its picture is in the screen's own pixels.
    async fn picture(&self, params: Value) -> Result<Shot, DriverError> {
        let (id, v) = self.request(method::SCREENSHOT, params).await?;
        let png = lock(&self.binaries)
            .remove(&id)
            .ok_or_else(|| DriverError::new(ErrorCode::Internal, "the screenshot's picture did not arrive"))?;
        if v.get("bytes").and_then(Value::as_u64) != Some(png.len() as u64) {
            return Err(DriverError::new(ErrorCode::Internal, "the screenshot arrived cut short"));
        }
        Ok(Shot { png, scale: v.get("scale").and_then(Value::as_f64).unwrap_or(1.0) })
    }

    async fn request(&self, method: &str, params: Value) -> Result<(u64, Value), DriverError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(closed());
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        let _waiting = Waiting { id, pending: &self.pending };
        let text = serde_json::to_string(&RpcMessage::request(id, method, params))
            .map_err(|e| DriverError::new(ErrorCode::Internal, e.to_string()))?;
        self.out.send(Message::Text(text.into())).map_err(|_| closed())?;
        let v = rx.await.map_err(|_| closed())??;
        Ok((id, v))
    }

    async fn call<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, DriverError> {
        let (_, v) = self.request(method, params).await?;
        serde_json::from_value(v).map_err(|e| {
            DriverError::new(ErrorCode::Internal, format!("the driver's answer to `{method}` could not be read: {e}"))
        })
    }
}

fn receive(text: &str, pending: &Pending, events: &broadcast::Sender<DriverEvent>) {
    let Ok(msg) = serde_json::from_str::<RpcMessage>(text) else { return };
    if msg.is_response() {
        let Some(id) = msg.id else { return };
        let Some(waiting) = lock(pending).remove(&id) else { return };
        let reply = match msg.error {
            Some(e) => Err(DriverError::new(e.rehearse_code().unwrap_or(ErrorCode::Internal), e.message)),
            None => Ok(msg.result.unwrap_or(Value::Null)),
        };
        let _ = waiting.send(reply);
    } else if let Some(e) = msg.as_event() {
        let _ = events.send(e);
    }
}

#[async_trait]
impl Driver for RemoteDriver {
    fn hello(&self) -> &Hello {
        self.hello.get().unwrap_or(&NO_HELLO)
    }

    async fn tree(&self) -> Result<Tree, DriverError> {
        self.call(method::TREE, json!({})).await
    }

    async fn act(&self, action: Action) -> Result<(), DriverError> {
        let params = serde_json::to_value(&action).map_err(|e| DriverError::new(ErrorCode::Internal, e.to_string()))?;
        self.request(method::ACT, params).await.map(|_| ())
    }

    async fn settle(&self, budget: Duration) -> Result<bool, DriverError> {
        let s: Settled = self.call(method::SETTLE, json!({ "budgetMs": budget.as_millis() as u64 })).await?;
        Ok(s.settled)
    }

    async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
        Ok(self.picture(json!({})).await?.png)
    }

    async fn screenshot_at(&self, scale: f64) -> Result<Shot, DriverError> {
        self.picture(json!({ "scale": scale })).await
    }

    async fn set_network(&self, online: bool) -> Result<(), DriverError> {
        self.request(method::NETWORK, json!({ "online": online })).await.map(|_| ())
    }

    async fn ping(&self) -> Result<(), DriverError> {
        self.request(method::PING, json!({})).await.map(|_| ())
    }

    async fn clipboard(&self) -> Result<Option<String>, DriverError> {
        if !self.can(rehearse_protocol::Ability::Clipboard) {
            return Err(DriverError::new(
                rehearse_protocol::ErrorCode::Unsupported,
                "the app's driver can't read the clipboard: update rehearse_driver",
            ));
        }
        let answer = self.request(method::CLIPBOARD, json!({})).await?;
        Ok(answer.1.get("text").and_then(|t| t.as_str()).map(String::from))
    }

    fn events(&self) -> broadcast::Receiver<DriverEvent> {
        self.events.subscribe()
    }

    fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
}
