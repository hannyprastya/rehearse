use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use rehearse_ports::{Driver, DriverError, Endpoint, Hub};
use rehearse_protocol::{ErrorCode, MAX_MESSAGE_BYTES, QUERY_NAME, QUERY_TOKEN};
use subtle::ConstantTimeEq;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::connection::RemoteDriver;

/// How long a driver has, once connected, to answer `hello`.
const HELLO_LIMIT: Duration = Duration::from_secs(10);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Default)]
struct State {
    drivers: HashMap<String, Arc<RemoteDriver>>,
    /// Why a name's connection was refused after it opened (a protocol it
    /// doesn't speak), so `wait_for` can say so.
    refused: HashMap<String, String>,
}

/// The hub: a WebSocket on loopback that apps' drivers dial.
#[derive(Debug)]
pub struct RemoteHub {
    endpoint: Endpoint,
    state: Arc<Mutex<State>>,
    arrived: Arc<Notify>,
    accept: tokio::task::JoinHandle<()>,
}

impl Drop for RemoteHub {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness for the run's token: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| percent_decode(v))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let byte = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = byte {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a browser page's origin is this machine.
fn local_origin(origin: &str) -> bool {
    let rest = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).unwrap_or("");
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = if host.starts_with('[') {
        host.split(']').next().map(|h| format!("{h}]")).unwrap_or_default()
    } else {
        host.split(':').next().unwrap_or("").to_string()
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

fn refuse(status: StatusCode, why: &str) -> ErrorResponse {
    let mut r = ErrorResponse::new(Some(why.to_string()));
    *r.status_mut() = status;
    r
}

impl RemoteHub {
    /// Listens on loopback, on a free port, with a new token.
    pub async fn bind() -> Result<Arc<Self>, String> {
        let listener =
            TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("can't listen on this machine: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let endpoint = Endpoint { url: format!("ws://127.0.0.1:{port}/"), token: new_token()? };
        let state: Arc<Mutex<State>> = Default::default();
        let arrived = Arc::new(Notify::new());
        let accept = {
            let (state, arrived, token) = (state.clone(), arrived.clone(), endpoint.token.clone());
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let (state, arrived, token) = (state.clone(), arrived.clone(), token.clone());
                    tokio::spawn(async move { accept_one(stream, token, state, arrived).await });
                }
            })
        };
        Ok(Arc::new(Self { endpoint, state, arrived, accept }))
    }
}

async fn accept_one(stream: TcpStream, token: String, state: Arc<Mutex<State>>, arrived: Arc<Notify>) {
    let _ = stream.set_nodelay(true);
    let mut name = String::new();
    let check = |req: &Request, resp: Response| -> Result<Response, ErrorResponse> {
        let query = req.uri().query().unwrap_or("");
        let given = query_value(query, QUERY_TOKEN).unwrap_or_default();
        if !bool::from(given.as_bytes().ct_eq(token.as_bytes())) {
            return Err(refuse(StatusCode::UNAUTHORIZED, "wrong or missing token"));
        }
        if let Some(origin) = req.headers().get("origin").and_then(|o| o.to_str().ok()) {
            if !local_origin(origin) {
                return Err(refuse(StatusCode::FORBIDDEN, "a page from another machine may not connect"));
            }
        }
        let n = query_value(query, QUERY_NAME).unwrap_or_default();
        if n.is_empty() || n.len() > 100 {
            return Err(refuse(StatusCode::BAD_REQUEST, "the app's name is missing"));
        }
        if lock(&state).drivers.get(&n).is_some_and(|d| d.is_connected()) {
            return Err(refuse(StatusCode::CONFLICT, "an app of that name is already connected"));
        }
        name = n;
        Ok(resp)
    };
    let config =
        WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE_BYTES)).max_frame_size(Some(MAX_MESSAGE_BYTES));
    let Ok(ws) = tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config)).await else { return };
    let driver = RemoteDriver::start(ws);
    match tokio::time::timeout(HELLO_LIMIT, driver.handshake()).await {
        Ok(Ok(())) => {
            lock(&state).refused.remove(&name);
            lock(&state).drivers.insert(name, driver);
        }
        Ok(Err(e)) => {
            lock(&state).refused.insert(name, e.message);
            driver.close();
        }
        Err(_) => {
            lock(&state).refused.insert(name, "the app connected but did not answer hello".into());
            driver.close();
        }
    }
    arrived.notify_waiters();
}

#[async_trait]
impl Hub for RemoteHub {
    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    async fn wait_for(&self, name: &str, timeout: Duration) -> Result<Arc<dyn Driver>, DriverError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let notified = self.arrived.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let s = lock(&self.state);
                if let Some(d) = s.drivers.get(name) {
                    return Ok(d.clone());
                }
                if let Some(why) = s.refused.get(name) {
                    return Err(DriverError::new(
                        ErrorCode::Unsupported,
                        format!("app `{name}` connected, but: {why}"),
                    ));
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return Err(DriverError::new(ErrorCode::NotConnected, format!("app `{name}` did not connect")));
            }
        }
    }

    async fn forget(&self, name: &str) {
        let mut s = lock(&self.state);
        s.refused.remove(name);
        if let Some(d) = s.drivers.remove(name) {
            d.close();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn query_values() {
        assert_eq!(query_value("token=ab&name=till%20one", "name").as_deref(), Some("till one"));
        assert_eq!(query_value("token=ab&name=x", "token").as_deref(), Some("ab"));
        assert_eq!(query_value("name=x", "token"), None);
        assert_eq!(percent_decode("a%2Fb%"), "a/b%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn origins() {
        assert!(local_origin("http://localhost:5000"));
        assert!(local_origin("http://127.0.0.1"));
        assert!(local_origin("http://[::1]:8080/x"));
        assert!(!local_origin("https://evil.example"));
        assert!(!local_origin("http://localhost.evil.example"));
        assert!(!local_origin("null"));
    }

    #[test]
    fn tokens_are_new_and_long() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
