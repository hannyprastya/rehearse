#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Studio over its real port: who it lets in, and a session of the fake app driven through it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use rehearse_core::{Bus, Engine, FlowSource, RunOptions};
use rehearse_flow::{AiSpec, Flow, Workspace};
use rehearse_host::studio::{
    Bench, Choice, Choices, Environments, FinishedGuide, Found, GuideChoice, LookAsked, Looked, Opened, PlanChoice,
    Problem, Ran, Server, StartOptions, ToRun,
};
use rehearse_ports::events::Failure;
use rehearse_ports::fake::{ContractApp, FakeDevice, FakeDriver, FakeHub};
use rehearse_ports::{Event, Sink};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

const FLOW: &str = "name: Contract\napp: { windows: app.exe }\nsteps:\n  - wait: 1ms\n";

struct Desk {
    dir: tempfile::TempDir,
    device: Mutex<Option<Arc<FakeDevice>>>,
    ai: Option<AiSpec>,
    in_prod: AtomicBool,
    /// Every tap in the app opens a file chooser.
    choosers: AtomicBool,
    kept: Mutex<Vec<(String, String)>>,
    /// What the last run was asked for beside its flows.
    chose: Mutex<Option<Choices>>,
    /// What the page asked to have opened.
    shown: Mutex<Vec<(Option<String>, String)>>,
    /// How many runs were started.
    runs: std::sync::atomic::AtomicUsize,
    /// The emulator the page asked to start, and how.
    started: Mutex<Option<(Option<String>, StartOptions)>>,
}

impl Desk {
    fn ws(&self) -> Workspace {
        let ws = Workspace::from_yaml("environments: { dev: {}, prod: { agents: false } }").unwrap();
        ws.in_environment(if self.in_prod.load(Ordering::SeqCst) { "prod" } else { "dev" }).unwrap()
    }
}

#[async_trait]
impl Bench for Desk {
    fn flows(&self) -> Vec<String> {
        vec!["a.yaml".into()]
    }
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        if path.contains("..") {
            return Err("outside".into());
        }
        Ok(std::fs::read_to_string(self.dir.path().join(path)).ok())
    }
    fn write(&self, path: &str, text: &str) -> Result<(), String> {
        std::fs::write(self.dir.path().join(path), text).map_err(|e| e.to_string())
    }
    fn shared(&self) -> Vec<String> {
        Vec::new()
    }
    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(self.dir.path().join(from), self.dir.path().join(to)).map_err(|e| e.to_string())
    }
    fn delete(&self, path: &str) -> Result<(), String> {
        std::fs::remove_file(self.dir.path().join(path)).map_err(|e| e.to_string())
    }
    fn keep(&self, name: &str, value: &str) {
        self.kept.lock().unwrap().push((name.into(), value.into()));
    }
    async fn run(
        &self,
        what: &ToRun,
        choices: &Choices,
        mut feed: Box<dyn Sink>,
        mut cancel: tokio::sync::watch::Receiver<bool>,
    ) -> Result<Ran, String> {
        *self.chose.lock().unwrap() = Some(choices.clone());
        self.runs.fetch_add(1, Ordering::SeqCst);
        let file = match what {
            ToRun::Flows(paths) => paths[0].clone(),
            ToRun::Plan(name) => format!("plan {name}"),
        };
        let name = "x".to_string();
        feed.event(&Event::FlowStarted {
            flow: 1,
            name,
            file,
            time: String::new(),
            properties: Default::default(),
            attempt: 1,
        })
        .unwrap();
        // Until it is stopped, as a long one would go on.
        let _ = cancel.wait_for(|c| *c).await;
        Ok(Ran { run: "r".into(), passed: 0, failed: 1, ..Ran::default() })
    }
    fn same_setup(&self, one: &str, other: &str) -> Option<bool> {
        Some(Flow::from_yaml(one).ok()?.same_setup(&Flow::from_yaml(other).ok()?))
    }
    async fn start_device(&self, name: Option<&str>, how: StartOptions) -> Result<String, String> {
        *self.started.lock().unwrap() = Some((name.map(str::to_string), how));
        Ok("emulator-5556".into())
    }
    fn used_files(&self, what: &ToRun) -> Vec<PathBuf> {
        match what {
            ToRun::Flows(paths) => paths.iter().map(|p| self.dir.path().join(p)).collect(),
            ToRun::Plan(_) => Vec::new(),
        }
    }
    fn plans(&self) -> Vec<PlanChoice> {
        vec![PlanChoice { name: "login".into(), flows: vec!["a.yaml".into()], ..PlanChoice::default() }]
    }
    fn check(&self, text: &str) -> Vec<Problem> {
        Flow::from_yaml(text)
            .err()
            .map(|e| Problem { line: e.line, step: None, message: e.message })
            .into_iter()
            .collect()
    }
    fn leaves_out(&self, text: &str) -> Option<String> {
        self.in_prod
            .load(Ordering::SeqCst)
            .then(|| !text.contains("smoke"))
            .filter(|no| *no)
            .map(|_| "on prod, no".into())
    }
    fn environments(&self) -> Environments {
        let one = |name: &str, agents| Choice { name: name.into(), agents, file: None };
        let chosen = if self.in_prod.load(Ordering::SeqCst) { "prod" } else { "dev" };
        Environments { all: vec![one("dev", true), one("prod", false)], chosen: Some(chosen.into()) }
    }
    fn choose_environment(&self, name: &str) -> Result<(), String> {
        if !["dev", "prod"].contains(&name) {
            return Err(format!("no environment `{name}`"));
        }
        self.in_prod.store(name == "prod", Ordering::SeqCst);
        Ok(())
    }
    fn workspace_files(&self) -> Vec<String> {
        vec!["rehearse.yaml".into()]
    }
    fn workspace(&self, file: &str) -> Result<Option<String>, String> {
        self.read(file)
    }
    fn check_workspace(&self, _: &str, text: &str) -> Vec<Problem> {
        let e = Workspace::from_yaml(text).err();
        e.map(|e| Problem { line: e.line, step: None, message: e.message }).into_iter().collect()
    }
    fn check_all(&self) -> Vec<Found> {
        let message = "line 3, column 5: `tapp` is not a step".to_string();
        let at = Found { path: Some("flows/a.yaml".into()), plan: None, line: Some(3), message };
        let plan = Found {
            path: None,
            plan: Some("smoke".into()),
            line: None,
            message: "plan `smoke`: no flows match".into(),
        };
        vec![at, plan]
    }
    fn write_workspace(&self, file: &str, text: &str) -> Result<(), String> {
        Workspace::from_yaml(text).map_err(|e| e.to_string())?;
        self.write(file, text)
    }
    async fn open(&self, path: &str, text: &str, feed: Box<dyn Sink>) -> Result<Opened, Failure> {
        let flow = Flow::from_yaml(text).map_err(|e| Failure {
            code: rehearse_protocol::ErrorCode::BadFlow,
            message: e.to_string(),
            nearest: Vec::new(),
            said: Vec::new(),
        })?;
        let hub = FakeHub::new();
        let choosers = self.choosers.load(Ordering::SeqCst);
        let device = Arc::new(FakeDevice::new("windows", hub.clone(), move |_| {
            let app = FakeDriver::new(ContractApp::new());
            app.set_opens_chooser(choosers);
            Some(app)
        }));
        *self.device.lock().unwrap() = Some(device.clone());
        let session = Engine::new(hub, vec![device])
            .start_session(
                FlowSource { file: path.into(), flow },
                RunOptions::new(self.ws(), self.dir.path().into()),
                Bus::new(vec![feed]),
            )
            .await?;
        let results = tempfile::tempdir_in(self.dir.path()).unwrap().keep();
        Ok(Opened { session, results })
    }
    fn past_runs(&self) -> Value {
        json!([])
    }
    fn past_run(&self, _: &str) -> Option<Value> {
        None
    }
    fn past_file(&self, _: &str, path: &str) -> Option<PathBuf> {
        Some(self.dir.path().join(path)).filter(|p| !path.contains("..") && p.is_file())
    }
    fn flaky_steps(&self) -> Value {
        json!([])
    }
    fn ai(&self) -> Option<AiSpec> {
        self.ai.clone()
    }
    fn guides(&self) -> Vec<FinishedGuide> {
        vec![FinishedGuide {
            path: "pay/en".into(),
            title: "Paying".into(),
            file: "a.yaml".into(),
            ..Default::default()
        }]
    }
    fn look(&self, asked: &LookAsked) -> Result<Looked, String> {
        if asked.guide != "pay/en" {
            return Err("there is no such guide".into());
        }
        std::fs::write(self.dir.path().join("guide.html"), asked.workspace.as_deref().unwrap_or("as saved")).unwrap();
        std::fs::write(self.dir.path().join("notes.txt"), "of nobody's business").unwrap();
        Ok(Looked { n: 7, look: json!({ "theme": "dark" }), seconds: 12.0, ..Default::default() })
    }
    fn look_file(&self, n: usize, path: &str) -> Option<PathBuf> {
        Some(self.dir.path().join(path)).filter(|p| n == 7 && !path.contains("..") && p.is_file())
    }
    async fn draw(&self, guide: &str, mut say: Box<dyn FnMut(String, bool) + Send>) -> Result<(), String> {
        say(format!("drawing {guide}"), false);
        match guide {
            "quick" => Ok(()),
            "broken" => Err("the browser is gone".into()),
            // Until it is stopped, as a long one would go on.
            _ => std::future::pending().await,
        }
    }
    fn show(&self, run: Option<&str>, path: &str) -> Result<(), String> {
        if path.contains("..") {
            return Err("outside".into());
        }
        self.shown.lock().unwrap().push((run.map(String::from), path.into()));
        Ok(())
    }
}

struct Page {
    desk: Arc<Desk>,
    host: String,
    token: String,
    stop: Option<oneshot::Sender<()>>,
    server: tokio::task::JoinHandle<()>,
}

struct Got {
    status: u16,
    head: String,
    body: String,
}

impl Got {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

/// A request as bytes on the wire, with just these headers.
async fn send(host: &str, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Got {
    let mut c = TcpStream::connect(host).await.unwrap();
    let mut text = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    for (k, v) in headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    text.push_str("\r\n");
    text.push_str(body);
    c.write_all(text.as_bytes()).await.unwrap();
    let mut all = Vec::new();
    c.read_to_end(&mut all).await.unwrap();
    let all = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = all.split_once("\r\n\r\n").unwrap_or((&all, ""));
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Got { status, head: head.to_lowercase(), body: body.to_string() }
}

impl Page {
    async fn open(ai: Option<AiSpec>) -> Page {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.yaml"), FLOW).unwrap();
        let desk = Arc::new(Desk {
            dir,
            device: Mutex::new(None),
            ai,
            in_prod: AtomicBool::new(false),
            choosers: AtomicBool::new(false),
            kept: Mutex::default(),
            chose: Mutex::default(),
            shown: Mutex::default(),
            runs: Default::default(),
            started: Mutex::default(),
        });
        let server = Server::bind(desk.clone()).await.unwrap();
        let url = server.url();
        let (host, token) = url.strip_prefix("http://").unwrap().split_once("/#token=").unwrap();
        let (host, token) = (host.to_string(), token.to_string());
        let (stop, stopped) = oneshot::channel::<()>();
        let server = tokio::spawn(server.serve(None, async move {
            let _ = stopped.await;
        }));
        Page { desk, host, token, stop: Some(stop), server }
    }

    /// As the page itself asks.
    async fn ask(&self, method: &str, path: &str, body: Value) -> Got {
        let origin = format!("http://{}", self.host);
        let headers = [("Host", self.host.as_str()), ("Origin", &origin), ("X-Rehearse-Token", &self.token)];
        let body = if body.is_null() { String::new() } else { body.to_string() };
        send(&self.host, method, path, &headers, &body).await
    }

    async fn started(&self) {
        let r = self.ask("POST", "/api/session", json!({ "path": "a.yaml", "yaml": FLOW })).await;
        assert_eq!(r.status, 200, "{}", r.body);
    }

    async fn close(mut self) -> Vec<String> {
        self.stop.take().unwrap().send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(10), self.server).await.unwrap().unwrap();
        let device = self.desk.device.lock().unwrap().clone();
        device.map(|d| d.log()).unwrap_or_default()
    }
}

#[tokio::test]
async fn only_the_page_itself_is_let_in() {
    let p = Page::open(None).await;
    let (host, token) = (p.host.as_str(), p.token.as_str());
    let origin = format!("http://{host}");
    let port = host.rsplit_once(':').unwrap().1;
    let get = |h: Vec<(&'static str, String)>| async move {
        let h: Vec<(&str, &str)> = h.iter().map(|(k, v)| (*k, v.as_str())).collect();
        send(host, "GET", "/api/info", &h, "").await.status
    };
    let ok = |k: &'static str, v: &str| (k, v.to_string());
    let t = || ok("X-Rehearse-Token", token);

    assert_eq!(get(vec![ok("Host", host), t()]).await, 200);
    assert_eq!(get(vec![ok("Host", host)]).await, 401, "no token");
    assert_eq!(get(vec![ok("Host", host), ok("X-Rehearse-Token", &"0".repeat(64))]).await, 401, "another token");
    assert_eq!(get(vec![ok("Host", host), ok("X-Rehearse-Token", &token[..63])]).await, 401, "part of it");
    assert_eq!(get(vec![ok("Host", &format!("evil.example:{port}")), t()]).await, 421, "a name pointed here");
    assert_eq!(get(vec![ok("Host", &format!("localhost:{port}")), t()]).await, 421);
    assert_eq!(get(vec![ok("Host", "127.0.0.1"), t()]).await, 421, "another port");
    for foreign in ["http://evil.example", "null", &format!("https://{host}"), &format!("http://localhost:{port}")] {
        assert_eq!(get(vec![ok("Host", host), t(), ok("Origin", foreign)]).await, 403, "{foreign}");
    }
    assert_eq!(get(vec![ok("Host", host), t(), ok("Sec-Fetch-Site", "cross-site")]).await, 403);
    assert_eq!(get(vec![ok("Host", host), t(), ok("Origin", &origin), ok("Origin", "http://x")]).await, 403, "two");

    // What changes something must say where it comes from.
    let h = [("Host", host), ("X-Rehearse-Token", token)];
    assert_eq!(send(host, "POST", "/api/step", &h, "{\"step\":\"wait: 1ms\"}").await.status, 403);
    // No other origin is ever told it may ask.
    let h = [("Host", host), ("Origin", "http://evil.example"), ("Access-Control-Request-Method", "POST")];
    let asked = send(host, "OPTIONS", "/api/step", &h, "").await;
    assert_eq!(asked.status, 403);
    assert!(!asked.head.contains("access-control-allow"), "{}", asked.head);
    p.close().await;
}

#[tokio::test]
async fn the_page_runs_its_own_script_and_nothing_else() {
    let p = Page::open(None).await;
    let page = send(&p.host, "GET", "/", &[("Host", &p.host)], "").await;
    assert_eq!(page.status, 200);
    let policy = page.head.lines().find(|l| l.starts_with("content-security-policy:")).unwrap();
    for part in
        ["default-src 'none'", "script-src 'self';", "frame-ancestors 'none'", "base-uri 'none'", "media-src blob:;"]
    {
        assert!(policy.contains(part), "{policy}");
    }
    assert!(!policy.contains("unsafe"), "{policy}");
    let nonce = policy.split("'nonce-").nth(1).unwrap().split('\'').next().unwrap();
    assert!(page.body.contains(nonce) && !page.body.contains(&p.token), "the page is told the nonce, not the token");
    let again = send(&p.host, "GET", "/", &[("Host", &p.host)], "").await;
    assert!(!again.body.contains(nonce), "a fresh one each time");
    assert_eq!(send(&p.host, "GET", "/", &[("Host", "evil.example")], "").await.status, 421);
    assert_eq!(send(&p.host, "GET", "/../Cargo.toml", &[("Host", &p.host)], "").await.status, 404);
    p.close().await;
}

#[tokio::test]
async fn a_session_is_started_driven_and_put_back() {
    let p = Page::open(None).await;
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["session"]["state"], "none");
    assert_eq!(p.ask("GET", "/api/screen", Value::Null).await.status, 409, "nothing to look at yet");
    p.started().await;
    let info = p.ask("GET", "/api/info", Value::Null).await.json();
    assert_eq!(info["session"]["state"], "running");
    assert_eq!(info["session"]["apps"], json!(["app"]));

    let look = p.ask("GET", "/api/screen?app=app", Value::Null).await.json();
    assert!(look["picture"].as_str().unwrap().starts_with("data:image/png;base64,"));
    let pin = look["elements"].as_array().unwrap().iter().find(|e| e["id"] == "pin").unwrap().clone();
    assert_eq!(pin["steps"][0], json!({ "step": { "setText": { "id": "pin", "to": "" } }, "needs": "to" }));
    let same = p.ask("GET", &format!("/api/screen?app=app&seen={}", look["seen"].as_str().unwrap()), Value::Null).await;
    assert_eq!(same.json(), json!({ "unchanged": true }));

    let typed = p.ask("POST", "/api/step", json!({ "step": { "setText": { "ref": pin["ref"], "to": "1234" } } })).await;
    let typed = typed.json();
    assert_eq!(typed["status"], "passed");
    assert_eq!(typed["written"], json!({ "setText": { "id": "pin", "to": "1234" } }));
    let wrong = p.ask("POST", "/api/step", json!({ "step": "tapp: { id: pin }" })).await;
    assert_eq!(wrong.status, 400);
    assert!(wrong.json()["message"].as_str().unwrap().contains("Did you mean `tap`"), "{}", wrong.body);

    // Its log is told to a page that opens later too.
    let mut c = TcpStream::connect(&p.host).await.unwrap();
    let ask = format!("GET /api/events HTTP/1.1\r\nHost: {}\r\nX-Rehearse-Token: {}\r\n\r\n", p.host, p.token);
    c.write_all(ask.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(c).lines();
    let found = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(l) = lines.next_line().await.unwrap() {
            if l.contains("setText") && l.contains("passed in") {
                return;
            }
        }
        panic!("the stream ended");
    });
    found.await.unwrap();

    // Starting again ends the first.
    let first = p.desk.device.lock().unwrap().clone().unwrap();
    p.started().await;
    assert_eq!(first.log().last().unwrap(), "stop app");
    assert_eq!(p.close().await, ["clear app.exe", "launch app", "stop app"], "closing Studio puts the rest back");
}

#[tokio::test]
async fn a_session_that_can_not_start_says_why() {
    let p = Page::open(None).await;
    let r = p.ask("POST", "/api/session", json!({ "path": "a.yaml", "yaml": "name: x\n" })).await;
    assert_eq!(r.status, 409);
    let s = p.ask("GET", "/api/info", Value::Null).await.json();
    assert_eq!(s["session"]["state"], "failed");
    assert_eq!(s["session"]["failure"]["code"], "bad_flow");
    p.close().await;
}

#[tokio::test]
async fn a_flow_is_saved_only_over_what_the_page_read() {
    let p = Page::open(None).await;
    let read = p.ask("GET", "/api/flow?path=a.yaml", Value::Null).await.json();
    assert_eq!(read["yaml"], FLOW);
    let save = |yaml: &'static str, version: Value| {
        p.ask("PUT", "/api/flow", json!({ "path": "a.yaml", "yaml": yaml, "version": version }))
    };
    let saved = save("name: one\n", read["version"].clone()).await;
    assert_eq!(saved.status, 200, "{}", saved.body);
    std::fs::write(p.desk.dir.path().join("a.yaml"), "name: edited elsewhere\n").unwrap();
    let lost = save("name: two\n", saved.json()["version"].clone()).await;
    assert_eq!(lost.status, 409);
    assert_eq!(std::fs::read_to_string(p.desk.dir.path().join("a.yaml")).unwrap(), "name: edited elsewhere\n");
    assert_eq!(save("name: new\n", Value::Null).await.status, 409, "a new file never replaces one");
    assert_eq!(p.ask("GET", "/api/flow?path=..%2Fa.yaml", Value::Null).await.status, 400);
    p.close().await;
}

#[tokio::test]
async fn the_workspaces_own_file_is_made_and_changed() {
    let p = Page::open(None).await;
    let none = p.ask("GET", "/api/workspace", Value::Null).await.json();
    assert_eq!((&none["path"], &none["yaml"], &none["version"]), (&json!("rehearse.yaml"), &Value::Null, &Value::Null));
    assert!(none["settings"].as_array().unwrap().iter().any(|s| s["name"] == "secrets"));

    let save = |yaml: &'static str, version: Value| {
        p.ask("PUT", "/api/workspace", json!({ "file": "rehearse.yaml", "yaml": yaml, "version": version }))
    };
    let bad = save("flowz: []\n", Value::Null).await;
    assert_eq!(bad.status, 400);
    let made = save("name: shop\n", Value::Null).await;
    assert_eq!(made.status, 200, "{}", made.body);
    assert_eq!(save("name: other\n", Value::Null).await.status, 409, "it is there now");
    assert_eq!(save("name: other\n", made.json()["version"].clone()).await.status, 200);
    let check = p
        .ask("POST", "/api/workspace/check", json!({ "file": "rehearse.yaml", "yaml": "name: x\nflowz: []\n" }))
        .await
        .json();
    assert!(check[0]["message"].as_str().unwrap().contains("flowz"), "{check}");
    let h = [("Host", p.host.as_str()), ("X-Rehearse-Token", p.token.as_str())];
    assert_eq!(send(&p.host, "PUT", "/api/workspace", &h, "{}").await.status, 403, "no origin");
    p.close().await;
}

#[tokio::test]
async fn an_environment_is_switched_and_keeps_its_rules() {
    let (spec, asked) = model(Vec::new()).await;
    let p = Page::open(Some(spec)).await;
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["environments"]["chosen"], "dev");
    assert_eq!(p.ask("PUT", "/api/environment", json!({ "name": "stg" })).await.status, 400);
    assert_eq!(p.ask("PUT", "/api/environment", json!({ "name": "prod" })).await.status, 200);

    let check = p.ask("POST", "/api/flow/check", json!({ "yaml": FLOW })).await.json();
    assert_eq!(check, json!({ "problems": [], "leftOut": "on prod, no", "sameSetup": null }), "no app runs");
    let run = p.ask("POST", "/api/session", json!({ "path": "a.yaml", "yaml": FLOW, "run": true })).await;
    assert_eq!(run.status, 400, "{}", run.body);
    assert!(p.desk.device.lock().unwrap().is_none(), "no app was started for it");

    // Started to be looked at and clicked through: a person may, an agent may not.
    p.started().await;
    let s = p.ask("GET", "/api/info", Value::Null).await.json()["session"].clone();
    assert_eq!((&s["environment"], &s["agents"]), (&json!("prod"), &json!(false)));

    // Another flow with the same app goes on with the one running; one with another app does not.
    let same = FLOW.replace("name: Contract", "name: Other").replace("wait: 1ms", "wait: 2ms");
    let check = p.ask("POST", "/api/flow/check", json!({ "yaml": same })).await.json();
    assert_eq!(check["sameSetup"], true);
    let other = FLOW.replace("app.exe", "other.exe");
    let check = p.ask("POST", "/api/flow/check", json!({ "yaml": other })).await.json();
    assert_eq!(check["sameSetup"], false);
    let by_hand = p.ask("POST", "/api/step", json!({ "step": "tap: { id: signIn }" })).await;
    assert_eq!(by_hand.json()["status"], "passed", "{}", by_hand.body);
    let goal = p.ask("POST", "/api/ai/agent", json!({ "goal": "Sign in" })).await;
    assert_eq!(goal.status, 409);
    assert!(goal.json()["message"].as_str().unwrap().contains("agents: false"), "{}", goal.body);
    assert!(asked.lock().unwrap().is_empty(), "the model was not even asked");
    p.close().await;
}

#[tokio::test]
async fn a_password_typed_is_kept_under_a_name_and_shown_nowhere() {
    let p = Page::open(None).await;
    p.started().await;
    let keep = |name: &str, value: &str| p.ask("PUT", "/api/secret", json!({ "name": name, "value": value }));
    assert_eq!(keep("not a name", "x").await.status, 400);
    assert_eq!(keep("pin", "1234").await.status, 200);
    assert_eq!(*p.desk.kept.lock().unwrap(), [("pin".to_string(), "1234".to_string())]);
    let typed = p.ask("POST", "/api/step", json!({ "step": { "setText": { "id": "pin", "to": "${pin}" } } })).await;
    assert_eq!(typed.json()["status"], "passed", "{}", typed.body);
    assert_eq!(typed.json()["written"]["setText"]["to"], "${pin}");
    assert_eq!(p.ask("GET", "/api/vars", Value::Null).await.json()["pin"], "***");
    let signed = p.ask("POST", "/api/step", json!({ "step": "tap: { id: signIn }" })).await;
    assert_eq!(signed.json()["status"], "passed");
    let seen = p.ask("POST", "/api/step", json!({ "step": "see: { text: Welcome back }" })).await;
    assert_eq!(seen.json()["status"], "passed", "the value itself was typed");
    p.close().await;
}

#[tokio::test]
async fn flows_are_renamed_deleted_and_run_together() {
    let p = Page::open(None).await;
    p.started().await;
    let read = p.ask("GET", "/api/flow?path=a.yaml", Value::Null).await.json();
    let renamed = p.ask("POST", "/api/flow/rename", json!({ "from": "a.yaml", "to": "b.yaml" })).await;
    assert_eq!(renamed.status, 200, "{}", renamed.body);

    // The session ends first: it holds the same apps.
    let run = p.ask("POST", "/api/run", json!({ "paths": ["b.yaml"] })).await;
    assert_eq!(run.status, 200, "{}", run.body);
    let info = p.ask("GET", "/api/info", Value::Null).await.json();
    assert_eq!(info["running"], true);
    assert_eq!(p.ask("POST", "/api/run", json!({ "paths": ["b.yaml"] })).await.status, 409, "one at a time");
    let start = p.ask("POST", "/api/session", json!({ "path": "b.yaml", "yaml": FLOW })).await;
    assert_eq!(start.status, 400, "{}", start.body);
    p.ask("DELETE", "/api/run", Value::Null).await;
    for _ in 0..100 {
        if p.ask("GET", "/api/info", Value::Null).await.json()["running"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let info = p.ask("GET", "/api/info", Value::Null).await.json();
    assert_eq!((&info["running"], &info["session"]["state"]), (&json!(false), &json!("none")));

    let version = read["version"].as_str().unwrap();
    assert_eq!(p.ask("DELETE", "/api/flow?path=b.yaml&version=old", Value::Null).await.status, 409);
    assert_eq!(p.ask("DELETE", &format!("/api/flow?path=b.yaml&version={version}"), Value::Null).await.status, 200);
    assert!(!p.desk.dir.path().join("b.yaml").exists());
    let step = p.ask("POST", "/api/step/read", json!({ "yaml": "tap: { id: a }\ntimeout: 5s" })).await.json();
    assert_eq!(step, json!({ "tap": { "id": "a" }, "timeout": "5s" }));
    p.close().await;
}

#[tokio::test]
async fn a_plan_is_listed_and_run_by_its_name() {
    let p = Page::open(None).await;
    let info = p.ask("GET", "/api/info", Value::Null).await.json();
    assert_eq!(info["plans"][0]["name"], "login");
    assert_eq!(info["plans"][0]["flows"], json!(["a.yaml"]));
    let both = p.ask("POST", "/api/run", json!({ "plan": "login", "paths": ["a.yaml"] })).await;
    assert_eq!(both.status, 400, "a plan or paths: {}", both.body);
    let run = p.ask("POST", "/api/run", json!({ "plan": "login" })).await;
    assert_eq!(run.status, 200, "{}", run.body);
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["running"], true);
    p.ask("DELETE", "/api/run", Value::Null).await;
    for _ in 0..100 {
        if p.ask("GET", "/api/info", Value::Null).await.json()["running"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["running"], false);
    p.close().await;
}

/// A model's server that speaks OpenAI's API, and gives these answers in order.
async fn model(answers: Vec<Value>) -> (AiSpec, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    tokio::spawn(async move {
        for a in answers {
            let (c, _) = listener.accept().await.unwrap();
            let mut c = BufReader::new(c);
            let mut length = 0;
            loop {
                let mut line = String::new();
                c.read_line(&mut line).await.unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            c.read_exact(&mut body).await.unwrap();
            seen.lock().unwrap().push(String::from_utf8(body).unwrap());
            let reply = json!({ "choices": [{ "message": { "content": a.to_string() } }] }).to_string();
            let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", reply.len());
            c.write_all((head + &reply).as_bytes()).await.unwrap();
        }
    });
    let spec = AiSpec {
        provider: Some("openai".into()),
        model: Some("fake".into()),
        key_env: None,
        url: Some(url),
        key: None,
    };
    (spec, asked)
}

#[tokio::test]
async fn the_model_proposes_steps_and_none_is_taken() {
    let (spec, asked) = model(vec![json!({ "text": "Type the PIN.", "steps": [
        { "step": "- setText: { ref: e1, to: \"1234\" }", "why": "the PIN" },
        { "step": "run: [rm, -rf, x]", "why": "no" },
        { "step": "tap: { ref: e99 }", "why": "gone" },
    ] })])
    .await;
    let p = Page::open(Some(spec)).await;
    p.started().await;
    let look = p.ask("GET", "/api/screen", Value::Null).await.json();
    let got = p.ask("POST", "/api/ai/chat", json!({ "asked": "How do I sign in?", "flow": FLOW })).await;
    assert_eq!(got.status, 200, "{}", got.body);
    let got = got.json();
    assert_eq!(got["text"], "Type the PIN.");
    assert!(got["steps"][0]["written"]["setText"]["ref"].is_null(), "{got}");
    assert_eq!(got["steps"][0]["runs"], true);
    assert_eq!(got["steps"][1]["runs"], false, "a program is for a person to add");
    assert!(got["steps"][2]["problem"].as_str().unwrap().contains("e99"));
    assert_eq!(p.ask("GET", "/api/screen", Value::Null).await.json()["seen"], look["seen"], "nothing was taken");
    let sent = asked.lock().unwrap()[0].clone();
    assert!(sent.contains("How do I sign in?") && sent.contains("id=pin"), "{sent}");
    p.close().await;
}

#[tokio::test]
async fn the_agent_takes_the_steps_it_may_and_is_refused_the_rest() {
    let step = |s: &str| json!({ "next": "step", "step": s, "why": "because" });
    let (spec, asked) = model(vec![
        step("setText: { id: pin, to: \"1234\" }"),
        step("run: [touch, /tmp/rehearse-was-steered]"),
        step("tap: { id: signIn }"),
        step("see: { text: Welcome back }"),
        json!({ "next": "done", "step": "", "why": "signed in" }),
    ])
    .await;
    let p = Page::open(Some(spec)).await;
    p.started().await;
    let mut c = TcpStream::connect(&p.host).await.unwrap();
    let ask = format!("GET /api/events HTTP/1.1\r\nHost: {}\r\nX-Rehearse-Token: {}\r\n\r\n", p.host, p.token);
    c.write_all(ask.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(c).lines();
    while !lines.next_line().await.unwrap().unwrap().contains("data:") {}

    let set = p.ask("POST", "/api/ai/agent", json!({ "goal": "Sign in" })).await;
    assert_eq!(set.status, 200, "{}", set.body);
    let mut turns = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let l = lines.next_line().await.unwrap().unwrap();
            let Some(v) = l.strip_prefix("data: ").and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
                continue;
            };
            if v["type"] != "agent" {
                continue;
            }
            if !v["end"].is_null() {
                return v;
            }
            turns.push(v);
        }
    })
    .await
    .unwrap();
    assert_eq!(end["end"], "done", "{end}");
    let how: Vec<&str> = turns.iter().map(|t| t["status"].as_str().unwrap()).collect();
    assert_eq!(how, ["passed", "failed", "passed", "passed"]);
    assert_eq!(turns[1]["failure"]["code"], "unsupported");
    assert_eq!(turns[2]["written"], json!({ "tap": { "id": "signIn" } }));
    let third = asked.lock().unwrap()[2].clone();
    assert!(third.contains("may not take `run` steps"), "it is told: {third}");
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["ai"]["busy"], false);
    p.close().await;
}

/// The page is given the step to ask a file for, and the agent is told that it can't give one itself.
#[tokio::test]
async fn a_tap_that_opens_a_file_chooser_says_so_to_the_page_and_to_the_agent() {
    let step = |s: &str| json!({ "next": "step", "step": s, "why": "because" });
    let (spec, asked) =
        model(vec![step("tap: { id: signIn }"), json!({ "next": "stuck", "step": "", "why": "needs a file" })]).await;
    let p = Page::open(Some(spec)).await;
    p.desk.choosers.store(true, Ordering::SeqCst);
    p.started().await;
    let tapped = p.ask("POST", "/api/step", json!({ "step": { "tap": { "id": "signIn" } } })).await.json();
    assert_eq!(
        tapped["instead"],
        json!({ "step": { "chooseFile": { "id": "signIn", "file": "" } }, "needs": "file" }),
        "{tapped}"
    );
    assert_eq!(p.ask("POST", "/api/ai/agent", json!({ "goal": "Import" })).await.status, 200);
    for _ in 0..200 {
        if asked.lock().unwrap().len() > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let second = asked.lock().unwrap()[1].clone();
    assert!(second.contains("only a person can give it a file"), "{second}");
    p.close().await;
}

#[tokio::test]
async fn a_run_takes_the_command_lines_options_and_a_guide() {
    let p = Page::open(None).await;
    let choices = json!({ "video": true, "retries": 2, "seed": "18446744073709551615", "includeTags": ["smoke"],
        "guide": { "format": "pdf", "allSteps": true } });
    let run = p.ask("POST", "/api/run", json!({ "plan": "login", "choices": choices })).await;
    assert_eq!(run.status, 200, "{}", run.body);
    for _ in 0..100 {
        if p.desk.chose.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let chose = p.desk.chose.lock().unwrap().clone().unwrap();
    assert_eq!(
        chose,
        Choices {
            video: true,
            retries: Some(2),
            seed: Some("18446744073709551615".into()),
            include_tags: vec!["smoke".into()],
            guide: Some(GuideChoice { format: "pdf".into(), all_steps: true, ..GuideChoice::default() }),
            ..Choices::default()
        }
    );
    p.ask("DELETE", "/api/run", Value::Null).await;
    // A choice there is none of is no choice made quietly.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let wrong = p.ask("POST", "/api/run", json!({ "plan": "login", "choices": { "vidoe": true } })).await;
    assert_eq!(wrong.status, 400, "{}", wrong.body);
    p.close().await;
}

#[tokio::test]
async fn results_are_opened_on_the_machine_and_never_served_as_a_page() {
    let p = Page::open(None).await;
    let r = p.ask("POST", "/api/show", json!({ "run": "r1", "path": "report.html" })).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(p.ask("POST", "/api/show", json!({ "path": "../x.html" })).await.status, 400);
    assert_eq!(*p.desk.shown.lock().unwrap(), vec![(Some("r1".to_string()), "report.html".to_string())]);
    // A video plays in the page; a report is only ever text there.
    std::fs::write(p.desk.dir.path().join("v.mp4"), "....ftyp").unwrap();
    std::fs::write(p.desk.dir.path().join("report.html"), "<script>x</script>").unwrap();
    let video = p.ask("GET", "/api/runs/file?run=r&path=v.mp4", Value::Null).await;
    assert!(video.head.contains("content-type: video/mp4"), "{}", video.head);
    let report = p.ask("GET", "/api/runs/file?run=r&path=report.html", Value::Null).await;
    assert!(report.head.contains("content-type: text/plain"), "{}", report.head);
    // Where the binary prints no PDF and has no devices, the page is told so.
    assert_eq!(p.ask("POST", "/api/runs/pdf", json!({ "run": "r1" })).await.status, 400);
    assert_eq!(p.ask("GET", "/api/devices", Value::Null).await.json()["attached"], json!([]));
    p.close().await;
}

#[tokio::test]
async fn check_all_gives_each_problem_its_file_plan_and_line() {
    let p = Page::open(None).await;
    let got = p.ask("POST", "/api/check", Value::Null).await;
    assert_eq!(got.status, 200, "{}", got.body);
    let all = got.json();
    assert_eq!(
        all[0],
        json!({ "path": "flows/a.yaml", "plan": null, "line": 3, "message": "line 3, column 5: `tapp` is not a step" })
    );
    assert_eq!((&all[1]["path"], &all[1]["plan"]), (&Value::Null, &json!("smoke")));
}

/// Whether `desk` has started `n` runs within five seconds.
async fn runs_reach(desk: &Desk, n: usize) -> bool {
    for _ in 0..100 {
        if desk.runs.load(Ordering::SeqCst) >= n {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn a_run_starts_again_when_a_file_it_uses_is_saved_and_not_for_another() {
    let p = Page::open(None).await;
    let desk = p.desk.clone();
    let dir = desk.dir.path().to_path_buf();
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["runAgain"], false, "off as Studio starts");
    assert_eq!(p.ask("PUT", "/api/run/again", json!({ "on": true })).await.status, 200);
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["runAgain"], true);
    assert_eq!(p.ask("POST", "/api/run", json!({ "paths": ["a.yaml"] })).await.status, 200);
    assert!(runs_reach(&desk, 1).await);
    // Seen as they are, then a file no run uses saved: nothing starts.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    std::fs::write(dir.join("other.yaml"), "name: other\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(desk.runs.load(Ordering::SeqCst), 1, "a save no run uses starts nothing");
    // The run's own flow saved, while it still runs: it stops after its step and starts again.
    std::fs::write(dir.join("a.yaml"), format!("{FLOW}\n")).unwrap();
    assert!(runs_reach(&desk, 2).await, "the run started again");
    assert_eq!(p.ask("GET", "/api/info", Value::Null).await.json()["running"], true);

    // Off: a save starts nothing more.
    p.ask("PUT", "/api/run/again", json!({ "on": false })).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    std::fs::write(dir.join("a.yaml"), format!("{FLOW}\n\n")).unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(desk.runs.load(Ordering::SeqCst), 2);
    p.ask("DELETE", "/api/run", Value::Null).await;
}

#[tokio::test]
async fn a_run_takes_a_variable_a_platform_and_a_device_for_itself() {
    let p = Page::open(None).await;
    let choices =
        json!({ "vars": ["server=http://staging", ""], "platform": "web", "devices": ["phone=emulator-5554"] });
    let run = p.ask("POST", "/api/run", json!({ "paths": ["a.yaml"], "choices": choices })).await;
    assert_eq!(run.status, 200, "{}", run.body);
    for _ in 0..100 {
        if p.desk.chose.lock().unwrap().is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let chose = p.desk.chose.lock().unwrap().clone().unwrap();
    assert_eq!(chose.vars, ["server=http://staging", ""]);
    assert_eq!(
        (chose.platform.as_deref(), chose.devices.as_slice()),
        (Some("web"), &["phone=emulator-5554".to_string()][..])
    );
    p.ask("DELETE", "/api/run", Value::Null).await;
}

#[tokio::test]
async fn an_emulator_starts_read_only_with_no_window_or_is_made() {
    let p = Page::open(None).await;
    let how = json!({ "name": "Pixel_7", "readOnly": true, "headless": true, "create": false });
    let got = p.ask("POST", "/api/devices/start", how).await;
    assert_eq!((got.status, got.json()["serial"].clone()), (200, json!("emulator-5556")), "{}", got.body);
    let want = StartOptions { read_only: true, headless: true, create: false };
    assert_eq!(p.desk.started.lock().unwrap().clone(), Some((Some("Pixel_7".to_string()), want)));
    // None there yet: one is made, as `rehearse devices start --create` makes it.
    p.ask("POST", "/api/devices/start", json!({ "create": true })).await;
    let made = StartOptions { create: true, ..StartOptions::default() };
    assert_eq!(p.desk.started.lock().unwrap().clone(), Some((None, made)));
}

#[tokio::test]
async fn a_look_is_seen_at_an_address_of_its_own_walled_off_from_the_page() {
    let p = Page::open(None).await;
    let host = [("Host", p.host.as_str())];
    let all = p.ask("GET", "/api/guides", Value::Null).await.json();
    assert_eq!((&all["guides"][0]["path"], &all["drawing"]), (&json!("pay/en"), &json!(null)));
    assert_eq!(p.ask("POST", "/api/guides/look", json!({ "guide": "other/en" })).await.status, 400);

    let asked = json!({ "guide": "pay/en", "workspace": "guide: { theme: dark }" });
    let looked = p.ask("POST", "/api/guides/look", asked.clone()).await.json();
    assert_eq!((&looked["look"]["theme"], &looked["seconds"]), (&json!("dark"), &json!(12.0)));
    let page = looked["page"].as_str().unwrap();
    let key = page.strip_prefix("/look/").unwrap().split('/').next().unwrap();
    assert!(key.len() >= 32 && !page.contains(&p.token), "{page}");

    // A frame has no token to give, and no origin: the key is what lets it in.
    let seen = send(&p.host, "GET", page, &[host[0], ("Origin", "null"), ("Sec-Fetch-Site", "cross-site")], "").await;
    assert_eq!((seen.status, seen.body.as_str()), (200, "guide: { theme: dark }"));
    let policy = seen.head.lines().find(|l| l.starts_with("content-security-policy:")).unwrap();
    for part in ["sandbox allow-scripts;", "default-src 'none'", &format!("frame-ancestors http://{}", p.host)] {
        assert!(policy.contains(part), "{policy}");
    }
    // It could otherwise ask Studio's server for things as the page does.
    assert!(!policy.contains("allow-same-origin") && !policy.contains("connect-src"), "{policy}");
    let studio = send(&p.host, "GET", "/", &host, "").await;
    assert!(studio.head.contains(&format!("frame-src http://{}/look/", p.host)), "{}", studio.head);

    let get = async |path: &str| send(&p.host, "GET", path, &host, "").await.status;
    assert_eq!(get(&page.replace(key, &"0".repeat(key.len()))).await, 404, "another key");
    assert_eq!(get(&page.replace("/7/", "/6/")).await, 404, "one that was replaced");
    assert_eq!(get(&page.replace("guide.html", "notes.txt")).await, 404, "no part of a page");
    assert_eq!(get(&page.replace("guide.html", "..%2Fguide.html")).await, 404);
    assert_eq!(send(&p.host, "POST", page, &host, "").await.status, 404, "it is only read");
    assert_eq!(send(&p.host, "GET", page, &[("Host", "evil.example")], "").await.status, 421);
    // The key opens nothing else.
    let h = [host[0], ("X-Rehearse-Token", key)];
    assert_eq!(send(&p.host, "GET", "/api/guides", &h, "").await.status, 401);
    p.close().await;
}

/// The events of a kind, as the feed gives them, until one that `last` is true of.
async fn told(p: &Page, kind: &str, act: impl AsyncFnOnce(), last: impl Fn(&Value) -> bool) -> Vec<Value> {
    let c = TcpStream::connect(&p.host).await.unwrap();
    let (read, mut write) = c.into_split();
    let ask = format!("GET /api/events HTTP/1.1\r\nHost: {}\r\nX-Rehearse-Token: {}\r\n\r\n", p.host, p.token);
    write.write_all(ask.as_bytes()).await.unwrap();
    let mut lines = BufReader::new(read).lines();
    // Its first line says that it is there.
    assert!(lines.next_line().await.unwrap().unwrap().contains("200"));
    act().await;
    let mut all = Vec::new();
    let read = async {
        while let Some(l) = lines.next_line().await.unwrap() {
            let Some(e) = l.strip_prefix("data: ").and_then(|d| serde_json::from_str::<Value>(d).ok()) else {
                continue;
            };
            if e["type"] == kind {
                all.push(e.clone());
                if last(&e) {
                    break;
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), read).await.unwrap();
    all
}

#[tokio::test]
async fn a_video_is_drawn_one_at_a_time_and_stopped() {
    let p = Page::open(None).await;
    let draw = async |guide: &str| p.ask("POST", "/api/guides/draw", json!({ "guide": guide })).await.status;
    let ended = |e: &Value| ["done", "failed", "stopped"].contains(&e["state"].as_str().unwrap());
    let states = |all: &[Value]| all.iter().map(|e| e["state"].as_str().unwrap().to_string()).collect::<Vec<_>>();

    let all = told(&p, "guide", async || assert_eq!(draw("quick").await, 200), ended).await;
    assert_eq!(states(&all), ["started", "said", "done"]);
    assert_eq!((&all[1]["line"], &all[1]["wrong"]), (&json!("drawing quick"), &json!(false)));
    let all = told(&p, "guide", async || assert_eq!(draw("broken").await, 200), ended).await;
    assert_eq!(all.last().unwrap()["message"], "the browser is gone");

    let act = async || {
        assert_eq!(draw("pay/en").await, 200);
        assert_eq!(draw("quick").await, 409, "one at a time");
        assert_eq!(p.ask("GET", "/api/guides", Value::Null).await.json()["drawing"], "pay/en");
        assert_eq!(p.ask("DELETE", "/api/guides/draw", Value::Null).await.status, 200);
    };
    let all = told(&p, "guide", act, ended).await;
    assert_eq!((states(&all).last().unwrap().as_str(), &all[0]["guide"]), ("stopped", &json!("pay/en")));
    assert_eq!(p.ask("GET", "/api/guides", Value::Null).await.json()["drawing"], Value::Null);
    assert_eq!(p.ask("DELETE", "/api/guides/draw", Value::Null).await.status, 200, "with none to stop");
    assert_eq!(draw("quick").await, 200, "the next may start");
    p.close().await;
}
