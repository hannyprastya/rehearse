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

/// Where a script runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Where {
    /// The page's own world.
    Page,
    /// A frame of another site, which Chrome runs in a process of its own: its session.
    Target(String),
    /// A world of the driver's own in one of the page's frames, by its context: a frame of
    /// another origin on the same site, whose document the page's world can't reach.
    World(i64),
}

/// The value a `Runtime.evaluate` or `Runtime.callFunctionOn` answered, or the page's failure.
pub(crate) fn value_of(r: &Value) -> Result<Value, String> {
    if let Some(e) = r.get("exceptionDetails") {
        let text = e.pointer("/exception/description").or_else(|| e.get("text")).cloned().unwrap_or_default();
        return Err(format!("the page failed: {}", text.as_str().unwrap_or("an exception")));
    }
    Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
}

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
        self.eval_where(&Where::Page, expression, gesture).await
    }

    /// Runs `expression` where `place` says: the page, a frame of another site (a target of its
    /// own, by its session), or another world in one of the page's frames.
    pub(crate) async fn eval_where(&self, place: &Where, expression: &str, gesture: bool) -> Result<Value, String> {
        let mut params =
            json!({ "expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": gesture });
        if let Where::World(context) = place {
            params["contextId"] = json!(context);
        }
        let r = self.call_where(place, "Runtime.evaluate", params).await?;
        value_of(&r)
    }

    /// The session of what `place` says: a frame of another site's, else the page's.
    fn session_of<'a>(&'a self, place: &'a Where) -> &'a str {
        match place {
            Where::Target(s) => s.as_str(),
            Where::Page | Where::World(_) => self.session.as_str(),
        }
    }

    /// A command where `place` says: a frame of another site's session, else the page's.
    pub(crate) async fn call_where(&self, place: &Where, method: &str, params: Value) -> Result<Value, String> {
        self.devtools.call(Some(self.session_of(place)), method, params, CALL_LIMIT).await
    }

    /// The next event of this name where `place` says, from when this was called.
    pub(crate) fn next_event(&self, place: &Where, name: &'static str) -> impl Future<Output = Result<Value, String>> {
        let (mut heard, ours) = (self.devtools.events(), self.session_of(place).to_string());
        async move {
            loop {
                match heard.recv().await {
                    Ok((Some(s), method, params)) if s == ours && method == name => return Ok(params),
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
                        return Err("the browser closed its connection".into());
                    }
                }
            }
        }
    }

    /// A command to the browser itself, no page's.
    pub(crate) async fn call_browser(&self, method: &str, params: Value) -> Result<Value, String> {
        self.devtools.call(None, method, params, CALL_LIMIT).await
    }

    pub(crate) fn events(&self) -> broadcast::Receiver<CdpEvent> {
        self.events.subscribe()
    }

    pub(crate) fn alive(&self) -> bool {
        self.devtools.alive()
    }
}
