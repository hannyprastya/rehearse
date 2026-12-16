//! A connection to a browser's DevTools protocol, attached to one page:
//! commands answered by id, events passed to whoever listens. Several calls
//! may wait at once. The protocol runs over two pipes the browser inherits
//! (`rehearse_process::spawn_browser`): it listens on no port.

use std::time::Duration;

use rehearse_process::Devtools;
use serde_json::{Value, json};
use tokio::sync::broadcast;

/// The longest a command may take.
const CALL_LIMIT: Duration = Duration::from_secs(30);

/// An event from the page: its method, and its parameters.
pub(crate) type CdpEvent = (String, Value);

pub(crate) struct Cdp {
    devtools: Devtools,
    session: String,
    events: broadcast::Sender<CdpEvent>,
    forward: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Cdp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cdp").field("session", &self.session).finish()
    }
}

impl Drop for Cdp {
    fn drop(&mut self) {
        self.forward.abort();
    }
}

impl Cdp {
    /// Attaches to the page the browser at the other end of `devtools` opened with.
    pub(crate) async fn attach(devtools: Devtools, limit: Duration) -> Result<Self, String> {
        // The page the browser opened with: there is one once it has started.
        let deadline = tokio::time::Instant::now() + limit;
        let target = loop {
            let targets = devtools.call(None, "Target.getTargets", json!({}), CALL_LIMIT).await?;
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
        let mut heard = devtools.events();
        let attached = devtools
            .call(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }), CALL_LIMIT)
            .await?;
        let session = attached.get("sessionId").and_then(Value::as_str).ok_or("the page took no session")?.to_string();
        // The page's own events, passed on to whoever listens.
        let (events, _) = broadcast::channel(1024);
        let forward = tokio::spawn({
            let (events, ours) = (events.clone(), session.clone());
            async move {
                loop {
                    match heard.recv().await {
                        Ok((Some(s), method, params)) if s == ours => {
                            let _ = events.send((method, params));
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
            }
        });
        Ok(Cdp { devtools, session, events, forward })
    }

    async fn send_within(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        self.devtools.call(Some(&self.session), method, params, limit).await
    }

    /// A command to the page that must answer within `limit`.
    pub(crate) async fn call_within(&self, method: &str, params: Value, limit: Duration) -> Result<Value, String> {
        self.send_within(method, params, limit).await
    }

    /// A command to the page.
    pub(crate) async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.send_within(method, params, CALL_LIMIT).await
    }

    /// An input event whose answer may never come: the page it went to left
    /// (a key that submits a form, a click on a link), and the browser would
    /// wait seconds for the old page to take it. Done once sent, if no answer comes soon.
    pub(crate) async fn input(&self, method: &str, params: Value) -> Result<(), String> {
        match self.send_within(method, params, Duration::from_millis(800)).await {
            Err(e) if e.starts_with("the browser did not answer") => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// Runs `expression` in the page, awaiting it when it is a promise; its value.
    pub(crate) async fn eval(&self, expression: &str) -> Result<Value, String> {
        self.evaluate(expression, false).await
    }

    /// As `eval`, as though a person had just acted on the page: what the
    /// page allows only then (its clipboard) is allowed.
    pub(crate) async fn eval_as_person(&self, expression: &str) -> Result<Value, String> {
        self.evaluate(expression, true).await
    }

    async fn evaluate(&self, expression: &str, gesture: bool) -> Result<Value, String> {
        let r = self
            .call(
                "Runtime.evaluate",
                json!({ "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": gesture }),
            )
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
        self.devtools.alive()
    }
}
