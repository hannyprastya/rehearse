//! The `http` step: a request, checks on its answer, and accounts signed in
//! once per flow. HTTP has one implementation, so the core uses a client
//! directly rather than through a port.

use std::collections::BTreeMap;
use std::time::Duration;

use rehearse_flow::Text;
use rehearse_flow::steps::{Account, Expect, Http};
use rehearse_ports::Event;
use rehearse_ports::events::Failure;
use rehearse_protocol::{ErrorCode, LogLevel};
use serde_json::Value;
use serde_json_path::JsonPath;
use tokio::time::Instant;

use crate::pipeline::{Done, StepResult};
use crate::run::{FlowRun, fail};

/// One request's limit, when the step gives none.
const REQUEST_LIMIT: Duration = Duration::from_secs(30);
/// How long `within:` waits between tries.
const AGAIN: Duration = Duration::from_secs(1);

/// What a signed-in account sends with each request.
#[derive(Debug, Clone)]
pub(crate) struct Auth {
    header: String,
    value: String,
}

/// An answer, read.
struct Answer {
    status: u16,
    text: String,
    json: Option<Value>,
}

fn client() -> Result<reqwest::Client, Failure> {
    // TLS through rustls, with certificates checked against the operating system's own store.
    reqwest::Client::builder()
        .user_agent(concat!("rehearse/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| fail(ErrorCode::Internal, format!("no HTTP client: {e}")))
}

/// A YAML value with every `${…}` in its text resolved; a text that is only `${…}` keeps its type.
fn resolve_value(run: &FlowRun<'_>, v: &serde_yaml_ng::Value) -> Result<Value, Failure> {
    use serde_yaml_ng::Value as Y;
    Ok(match v {
        Y::String(s) => {
            let t = Text(s.clone());
            let whole = s.trim().starts_with("${") && s.trim().ends_with('}') && s.matches("${").count() == 1;
            if whole {
                run.vars.resolve_value(&t).map_err(|e| fail(ErrorCode::ScriptError, e))?
            } else {
                Value::String(run.resolve(&t)?)
            }
        }
        Y::Sequence(items) => Value::Array(items.iter().map(|i| resolve_value(run, i)).collect::<Result<_, _>>()?),
        Y::Mapping(m) => {
            let mut out = serde_json::Map::new();
            for (k, val) in m {
                let key = match k {
                    Y::String(s) => s.clone(),
                    other => crate::vars::to_text(&crate::vars::from_yaml(other)),
                };
                out.insert(key, resolve_value(run, val)?);
            }
            Value::Object(out)
        }
        other => crate::vars::from_yaml(other),
    })
}

/// Every text inside a value, for masking.
fn texts_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => items.iter().for_each(|i| texts_in(i, out)),
        Value::Object(m) => m.values().for_each(|i| texts_in(i, out)),
        _ => {}
    }
}

fn excerpt(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 300 { format!("{}…", one.chars().take(300).collect::<String>()) } else { one }
}

/// The values a JSONPath finds.
fn found(json: Option<&Value>, path: &str) -> Vec<Value> {
    let (Some(json), Ok(p)) = (json, JsonPath::parse(path)) else { return Vec::new() };
    p.query(json).all().into_iter().cloned().collect()
}

impl FlowRun<'_> {
    fn log(&mut self, path: &[usize], message: String) {
        let index = self.index;
        self.bus.emit(Event::Log { flow: index, step: Some(path.to_vec()), app: None, level: LogLevel::Info, message });
    }

    #[allow(clippy::too_many_arguments)]
    async fn send(
        &mut self,
        path: &[usize],
        method: &str,
        url: &str,
        headers: &BTreeMap<String, Text>,
        body: Option<&serde_yaml_ng::Value>,
        auth: Option<&Auth>,
        limit: Duration,
    ) -> Result<(Answer, Vec<String>), Failure> {
        let client = match &self.http {
            Some(c) => c.clone(),
            None => {
                let c = client()?;
                self.http = Some(c.clone());
                c
            }
        };
        let m = reqwest::Method::from_bytes(method.to_uppercase().as_bytes())
            .map_err(|e| fail(ErrorCode::BadFlow, format!("`{method}`: {e}")))?;
        let mut req = client.request(m, url).timeout(limit);
        for (k, v) in headers {
            req = req.header(k.as_str(), self.resolve(v)?);
        }
        if let Some(a) = auth {
            req = req.header(a.header.as_str(), a.value.as_str());
        }
        if let Some(b) = body {
            req = match resolve_value(self, b)? {
                Value::String(s) => req.body(s),
                other => req
                    .header("content-type", "application/json")
                    .body(serde_json::to_string(&other).map_err(|e| fail(ErrorCode::Internal, e.to_string()))?),
            };
        }
        let started = Instant::now();
        let res = req.send().await.map_err(|e| {
            let why = if e.is_timeout() {
                format!("no answer in {}s", limit.as_secs())
            } else if e.is_connect() {
                format!("can't connect: {e}")
            } else {
                e.to_string()
            };
            fail(ErrorCode::HttpFailed, format!("{} {url}: {why}", method.to_uppercase()))
        })?;
        let status = res.status().as_u16();
        let cookies: Vec<String> = res
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|c| c.split(';').next().map(str::trim).map(String::from))
            .collect();
        let text = res.text().await.unwrap_or_default();
        self.log(path, format!("{} {url} → {status} in {}ms", method.to_uppercase(), started.elapsed().as_millis()));
        let json = serde_json::from_str(&text).ok();
        Ok((Answer { status, text, json }, cookies))
    }

    /// The account's sign-in, made once per flow, its token or cookies kept for later requests.
    async fn sign_in(&mut self, name: &str, path: &[usize]) -> Result<Auth, Failure> {
        if let Some(a) = self.signed_in.get(name) {
            return Ok(a.clone());
        }
        let account: Account =
            self.flow.accounts.get(name).or_else(|| self.opts.workspace.accounts.get(name)).cloned().ok_or_else(
                || {
                    fail(
                        ErrorCode::BadFlow,
                        format!(
                            "no account is called `{name}`: list it under `accounts:` in the flow or rehearse.yaml"
                        ),
                    )
                },
            )?;
        // What signs in is a secret, always: masked before anything is sent.
        if let Some(b) = &account.body {
            let mut secret = Vec::new();
            texts_in(&resolve_value(self, b)?, &mut secret);
            for s in secret.iter().filter(|s| s.len() >= 3) {
                self.bus.add_secret(s);
            }
        }
        let url = self.resolve(&account.url)?;
        let (answer, cookies) = self
            .send(path, &account.method, &url, &account.headers, account.body.as_ref(), None, REQUEST_LIMIT)
            .await?;
        if answer.status >= 400 {
            return Err(fail(
                ErrorCode::HttpFailed,
                format!(
                    "account `{name}` could not sign in: {} answered {}: {}",
                    url,
                    answer.status,
                    excerpt(&answer.text)
                ),
            ));
        }
        let auth = match &account.token {
            Some(p) => {
                let token = found(answer.json.as_ref(), p)
                    .first()
                    .map(crate::vars::to_text)
                    .filter(|t| !t.is_empty())
                    .ok_or_else(|| {
                        fail(
                            ErrorCode::HttpFailed,
                            format!("account `{name}`: the sign-in answer has nothing at `{p}`"),
                        )
                    })?;
                self.bus.add_secret(&token);
                match &account.header {
                    Some(h) => Auth { header: h.clone(), value: token },
                    None => Auth { header: "authorization".into(), value: format!("Bearer {token}") },
                }
            }
            None => {
                if cookies.is_empty() {
                    return Err(fail(
                        ErrorCode::HttpFailed,
                        format!("account `{name}`: the sign-in answer set no cookie, and the account names no `token`"),
                    ));
                }
                for c in &cookies {
                    if let Some((_, v)) = c.split_once('=') {
                        self.bus.add_secret(v);
                    }
                }
                Auth { header: "cookie".into(), value: cookies.join("; ") }
            }
        };
        self.signed_in.insert(name.to_string(), auth.clone());
        Ok(auth)
    }

    /// What is wrong with an answer, each check that failed as a line.
    fn misses(&self, expect: &[Expect], a: &Answer) -> Result<Vec<String>, Failure> {
        let mut out = Vec::new();
        for e in expect {
            if let Some(s) = e.status {
                if a.status != s {
                    out.push(format!("status: wanted {s}, got {}", a.status));
                }
            }
            let Some(path) = &e.path else { continue };
            let values = found(a.json.as_ref(), path);
            if a.json.is_none() {
                out.push(format!("`{path}`: the answer is not JSON"));
                continue;
            }
            if let Some(want) = e.exists {
                if want == values.is_empty() {
                    out.push(format!("`{path}`: wanted it {}", if want { "to exist" } else { "not to exist" }));
                }
            }
            if let Some(n) = e.count {
                let got = match values.as_slice() {
                    [Value::Array(items)] => items.len(),
                    many => many.len(),
                };
                if got != n {
                    out.push(format!("`{path}`: wanted {n}, found {got}"));
                }
            }
            if let Some(want) = &e.equals {
                let want = match want {
                    serde_yaml_ng::Value::String(s) => Value::String(self.resolve(&Text(s.clone()))?),
                    other => crate::vars::from_yaml(other),
                };
                let got = values.first();
                let same = got.is_some_and(|g| {
                    g == &want || crate::vars::to_text(g) == crate::vars::to_text(&want) && !matches!(want, Value::Null)
                });
                if !same {
                    let shown = got.map_or("nothing".to_string(), |g| g.to_string());
                    out.push(format!("`{path}`: wanted {want}, found {shown}"));
                }
            }
            if let Some(r) = &e.matches {
                let re = regex::Regex::new(&format!("^(?:{r})$"))
                    .map_err(|err| fail(ErrorCode::BadFlow, format!("`{r}`: {err}")))?;
                let got = values.first().map(crate::vars::to_text).unwrap_or_default();
                if !re.is_match(&got) {
                    out.push(format!("`{path}`: wanted /{r}/, found {got:?}"));
                }
            }
        }
        Ok(out)
    }

    /// Over MCP an agent's request may reach only this machine and the hosts
    /// the workspace and the flow name in their files.
    fn host_allowed(&self, url: &str) -> Result<(), Failure> {
        if self.opts.allow_commands {
            return Ok(());
        }
        let host = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default();
        if matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]") {
            return Ok(());
        }
        let ws = &self.opts.workspace;
        let mut named: Vec<String> = Vec::new();
        for v in ws.vars.values().chain(self.flow.vars.values()) {
            if let serde_yaml_ng::Value::String(s) = v {
                named.push(s.to_lowercase());
            }
        }
        for a in ws.accounts.values().chain(self.flow.accounts.values()) {
            named.push(a.url.0.to_lowercase());
        }
        if !host.is_empty() && named.iter().any(|n| n.contains(&host)) {
            return Ok(());
        }
        Err(fail(
            ErrorCode::Unsupported,
            format!(
                "this session may reach only this machine and the hosts the workspace and the flow name, not `{host}`: \
                 name it in rehearse.yaml\x27s `vars:`, or start `rehearse mcp` with --allow-commands"
            ),
        ))
    }
}

pub(super) async fn http(run: &mut FlowRun<'_>, a: &Http, path: &[usize]) -> StepResult {
    let url = run.resolve(&a.url)?;
    run.host_allowed(&url)?;
    let auth = match &a.account {
        Some(name) => Some(run.sign_in(name, path).await?),
        None => None,
    };
    let limit = a.timeout.map_or(REQUEST_LIMIT, |t| t.0);
    let deadline = a.within.map(|w| Instant::now() + w.0);
    loop {
        let (answer, _) = run.send(path, &a.method, &url, &a.headers, a.body.as_ref(), auth.as_ref(), limit).await?;
        let misses = run.misses(&a.expect, &answer)?;
        if misses.is_empty() {
            for (name, p) in &a.save {
                let value = found(answer.json.as_ref(), p).into_iter().next().ok_or_else(|| {
                    fail(ErrorCode::HttpFailed, format!("`save: {name}`: the answer has nothing at `{p}`"))
                })?;
                run.capture(name, value);
            }
            return Ok(Done::default());
        }
        if deadline.is_none_or(|d| Instant::now() + AGAIN > d) {
            let within = a.within.map(|w| format!(" (asked again for {w})")).unwrap_or_default();
            return Err(Failure {
                code: ErrorCode::HttpFailed,
                message: format!(
                    "{} {url}{within}: {}\nthe answer: {} {}",
                    a.method.to_uppercase(),
                    misses.join("; "),
                    answer.status,
                    excerpt(&answer.text)
                ),
                nearest: Vec::new(),
            });
        }
        tokio::time::sleep(AGAIN).await;
    }
}
