//! A stand-in for an app built with Rehearse's driver.
//!
//! It reads where to dial as a real app does, connects, and answers the
//! protocol for the contract app. It can be told to misbehave: crash or
//! stop answering when a given element is tapped, or speak another
//! protocol version.

use futures_util::{SinkExt, StreamExt};
use rehearse_ports::fake::{FakeApp, PNG_1X1, fake_hello};
use rehearse_protocol::{Action, ErrorCode, QUERY_NAME, QUERY_TOKEN, RpcError, RpcMessage, Tree, method, notification};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// How the fake app should behave.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Draws a picture finer when asked to, as drivers since 1.1 do; one from before says no scale.
    pub finer: bool,
    /// The protocols it claims; empty means this crate's.
    pub protocols: Vec<String>,
    /// Exit as if crashed when the element with this id is tapped.
    pub crash_on: Option<String>,
    /// Stop answering when the element with this id is tapped.
    pub hang_on: Option<String>,
    pub platform: Option<String>,
}

impl Options {
    /// Reads `--crash-on=ID`, `--hang-on=ID`, `--protocol=P`, `--platform=P`.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Self {
        let mut o = Options::default();
        for a in args {
            if let Some(v) = a.strip_prefix("--crash-on=") {
                o.crash_on = Some(v.into());
            } else if let Some(v) = a.strip_prefix("--hang-on=") {
                o.hang_on = Some(v.into());
            } else if let Some(v) = a.strip_prefix("--protocol=") {
                o.protocols.push(v.into());
            } else if let Some(v) = a.strip_prefix("--platform=") {
                o.platform = Some(v.into());
            }
        }
        o
    }
}

/// How serving ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The runner closed the connection.
    Closed,
    /// The element named by `crash_on` was tapped.
    Crashed,
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn tapped_id(app: &dyn FakeApp, action: &Action) -> Option<String> {
    let node = match action {
        Action::Tap { node: Some(n), .. }
        | Action::DoubleTap { node: Some(n), .. }
        | Action::LongPress { node: Some(n), .. } => *n,
        _ => return None,
    };
    app.tree().into_iter().find(|e| e.node == node).and_then(|e| e.id)
}

fn error(id: u64, code: ErrorCode, message: String) -> RpcMessage {
    RpcMessage::error(id, RpcError { code: -32000, message, data: Some(json!({ "code": code })) })
}

/// Connects and serves until the runner closes the connection, or a crash is asked for.
pub async fn serve(
    url: &str,
    token: &str,
    name: &str,
    mut app: impl FakeApp,
    options: Options,
) -> Result<Ended, String> {
    let address = format!("{url}?{QUERY_TOKEN}={}&{QUERY_NAME}={}", encode(token), encode(name));
    let (ws, _) = tokio_tungstenite::connect_async(address).await.map_err(|e| format!("could not connect: {e}"))?;
    let (mut tx, mut rx) = ws.split();
    let mut hello = fake_hello(options.platform.as_deref().unwrap_or(std::env::consts::OS));
    hello.driver = "rehearse-fake-app".into();
    hello.version = env!("CARGO_PKG_VERSION").into();
    if !options.protocols.is_empty() {
        hello.protocols = options.protocols.clone();
    }
    let mut hung = false;
    let send = |m: RpcMessage| Message::Text(serde_json::to_string(&m).unwrap_or_default().into());

    while let Some(Ok(m)) = rx.next().await {
        let Message::Text(text) = m else {
            if matches!(m, Message::Close(_)) {
                return Ok(Ended::Closed);
            }
            continue;
        };
        if hung {
            continue;
        }
        let Ok(req) = serde_json::from_str::<RpcMessage>(text.as_str()) else { continue };
        let (Some(id), Some(m)) = (req.id, req.method.as_deref()) else { continue };
        let params = req.params.clone().unwrap_or(Value::Null);
        let mut after: Vec<RpcMessage> = Vec::new();
        let reply = match m {
            method::HELLO => RpcMessage::response(id, serde_json::to_value(&hello).unwrap_or_default()),
            method::PING => RpcMessage::response(id, json!({})),
            method::TREE => RpcMessage::response(
                id,
                serde_json::to_value(Tree { elements: app.tree(), settled: true, origin: None }).unwrap_or_default(),
            ),
            method::SETTLE => RpcMessage::response(id, json!({ "settled": true })),
            method::NETWORK => {
                app.set_network(params.get("online").and_then(Value::as_bool).unwrap_or(true));
                RpcMessage::response(id, json!({}))
            }
            method::SCREENSHOT => {
                let mut frame = id.to_be_bytes().to_vec();
                frame.extend_from_slice(PNG_1X1);
                tx.send(Message::Binary(frame.into())).await.map_err(|e| e.to_string())?;
                let scale = params.get("scale").and_then(Value::as_f64).filter(|_| options.finer);
                let bytes = PNG_1X1.len();
                RpcMessage::response(
                    id,
                    scale.map_or(json!({ "bytes": bytes }), |s| json!({ "bytes": bytes, "scale": s })),
                )
            }
            method::ACT => match serde_json::from_value::<Action>(params) {
                Err(e) => RpcMessage::error(id, RpcError { code: -32602, message: e.to_string(), data: None }),
                Ok(action) => {
                    let target = tapped_id(&app, &action);
                    if target.is_some() && target == options.crash_on {
                        return Ok(Ended::Crashed);
                    }
                    if target.is_some() && target == options.hang_on {
                        hung = true;
                        continue;
                    }
                    match app.act(&action) {
                        Ok(()) => {
                            for line in app.take_logs() {
                                after.push(RpcMessage::notification(
                                    notification::LOG,
                                    json!({ "level": "info", "message": line }),
                                ));
                            }
                            after.push(RpcMessage::notification(notification::CHANGED, json!({})));
                            RpcMessage::response(id, json!({}))
                        }
                        Err(e) => error(id, e.code, e.message),
                    }
                }
            },
            other => {
                RpcMessage::error(id, RpcError { code: -32601, message: format!("no method `{other}`"), data: None })
            }
        };
        // What a call caused (logs, a changed tree) is told before the call's answer.
        for n in after {
            tx.send(send(n)).await.map_err(|e| e.to_string())?;
        }
        tx.send(send(reply)).await.map_err(|e| e.to_string())?;
    }
    Ok(Ended::Closed)
}
