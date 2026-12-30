//! What the page can ask for. Each request is a call into the session, the
//! workspace's files or the past runs, and adds no meaning of its own.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use http_body_util::Either;
use hyper::body::{Bytes, Incoming};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use rehearse_core::assist::{self, Assistant};
use rehearse_flow::{Selector, Step, StepKind, schema};
use rehearse_ports::events::Failure;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use super::http::{Reply, Stream, body, bytes_of, json_of, problem, query};
use super::{StartOptions, State, Studio, agent};

type Answer = Result<Value, Reply>;

/// A step, a session or a model that could not: the request was fine, so the page shows why.
fn failed(f: &Failure) -> Reply {
    json_of(StatusCode::CONFLICT, &json!({ "message": f.message, "failure": f }))
}

fn refused(why: impl AsRef<str>) -> Reply {
    problem(StatusCode::BAD_REQUEST, why.as_ref())
}

pub(super) async fn route(studio: Arc<Studio>, req: Request<Incoming>) -> Reply {
    let path = req.uri().path().to_string();
    let is = |m: &Method| req.method() == m;
    let answer = match path.trim_start_matches("/api/") {
        "events" if is(&Method::GET) => return events(&studio),
        "runs/file" if is(&Method::GET) => return run_file(&studio, &req),
        "info" if is(&Method::GET) => Ok(info(&studio)),
        "words" if is(&Method::GET) => Ok(words()),
        "screen" if is(&Method::GET) => screen(&studio, &req).await,
        "vars" if is(&Method::GET) => vars(&studio).await,
        "flow" if is(&Method::GET) => read(&studio, &req),
        "flow" if is(&Method::PUT) => save(&studio, req).await,
        "flow" if is(&Method::DELETE) => delete(&studio, &req),
        "flow/rename" if is(&Method::POST) => rename(&studio, req).await,
        "step/read" if is(&Method::POST) => read_step(req).await,
        "secret" if is(&Method::PUT) => keep(&studio, req).await,
        "run" if is(&Method::POST) => run(&studio, req).await,
        "run" if is(&Method::DELETE) => {
            studio.stop_run();
            Ok(json!({}))
        }
        "flow/check" if is(&Method::POST) => check(&studio, req).await,
        "environment" if is(&Method::PUT) => choose(&studio, req).await,
        "workspace" if is(&Method::GET) => workspace(&studio, &req),
        "workspace" if is(&Method::PUT) => save_workspace(&studio, req).await,
        "workspace/check" if is(&Method::POST) => check_workspace(&studio, req).await,
        "check" if is(&Method::POST) => Ok(json!(studio.bench.check_all())),
        "run/again" if is(&Method::PUT) => run_again(&studio, req).await,
        "session" if is(&Method::POST) => start(&studio, req).await,
        "session" if is(&Method::DELETE) => end(&studio).await,
        "step" if is(&Method::POST) => step(&studio, req).await,
        "step" if is(&Method::DELETE) => {
            if let Ok(session) = studio.session() {
                session.cancel_step();
            }
            Ok(json!({}))
        }
        "runs" if is(&Method::GET) => Ok(studio.bench.past_runs()),
        "runs/one" if is(&Method::GET) => query(&req, "run")
            .and_then(|r| studio.bench.past_run(&r))
            .ok_or_else(|| problem(StatusCode::NOT_FOUND, "no such run")),
        "flaky" if is(&Method::GET) => Ok(studio.bench.flaky_steps()),
        "show" if is(&Method::POST) => show(&studio, req).await,
        "runs/pdf" if is(&Method::POST) => report_pdf(&studio, req).await,
        "guides" if is(&Method::GET) => Ok(studio.finished_guides()),
        "guides/look" if is(&Method::POST) => look(&studio, req).await,
        "guides/draw" if is(&Method::POST) => draw(&studio, req).await,
        "guides/draw" if is(&Method::DELETE) => {
            studio.stop_drawing();
            Ok(json!({}))
        }
        "devices" if is(&Method::GET) => Ok(json!(studio.bench.devices().await)),
        "devices/start" if is(&Method::POST) => start_device(&studio, req).await,
        "devices/restore" if is(&Method::POST) => Ok(json!({ "said": studio.bench.restore_devices().await })),
        "ai/chat" if is(&Method::POST) => chat(&studio, req).await,
        "ai/agent" if is(&Method::POST) => set_goal(&studio, req).await,
        "ai/agent" if is(&Method::DELETE) => {
            studio.agent.stop();
            if let Ok(session) = studio.session() {
                session.cancel_step();
            }
            Ok(json!({}))
        }
        _ => Err(problem(StatusCode::NOT_FOUND, "Studio has no such request")),
    };
    match answer {
        Ok(v) => json_of(StatusCode::OK, &v),
        Err(r) => r,
    }
}

fn info(studio: &Studio) -> Value {
    let session = match studio.state() {
        State::None => json!({ "state": "none" }),
        State::Starting { flow } => json!({ "state": "starting", "flow": flow }),
        State::Running { flow, session } => {
            let i = session.info();
            json!({ "state": "running", "flow": flow, "apps": i.apps, "platform": i.platform,
                "environment": i.environment, "agents": i.agents })
        }
        State::Failed { flow, failure } => json!({ "state": "failed", "flow": flow, "failure": failure }),
        State::Ended { flow } => json!({ "state": "ended", "flow": flow }),
    };
    let spec = studio.bench.ai();
    let (provider, model) = assist::describe(spec.as_ref());
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "session": session,
        "flows": studio.bench.flows(),
        "shared": studio.bench.shared(),
        "running": studio.runs(),
        "runAgain": studio.runs_again(),
        "deviceNames": studio.bench.device_names(),
        "environments": studio.bench.environments(),
        "plans": studio.bench.plans(),
        "ai": {
            // Where the screen goes: to another's address, when the workspace gives one.
            "provider": spec.as_ref().and_then(|s| s.url.clone()).unwrap_or(provider),
            "model": model,
            "problem": Assistant::new(spec.as_ref()).err(),
            "busy": studio.agent.busy(),
        },
    })
}

/// What a step can be made of, for completion: the verbs, the selector's keys, and the keys beside a verb.
fn words() -> Value {
    let verbs: Vec<Value> = StepKind::VERBS
        .iter()
        .map(|v| json!({ "name": v, "detail": schema::verb_schema(v).and_then(|s| described(&s)) }))
        .collect();
    json!({ "verbs": verbs, "selectorKeys": Selector::KEYS, "modifiers": Step::MODIFIERS })
}

fn described(s: &Value) -> Option<String> {
    s.get("description").and_then(Value::as_str).map(String::from)
}

async fn screen(studio: &Studio, req: &Request<Incoming>) -> Answer {
    let session = studio.session().map_err(|f| failed(&f))?;
    let look = session.inspect(query(req, "app"), query(req, "seen")).await.map_err(|f| failed(&f))?;
    let Some(look) = look else { return Ok(json!({ "unchanged": true })) };
    let mut v = serde_json::to_value(&look).map_err(|e| refused(e.to_string()))?;
    // With the elements in one answer, so the outlines are of this very picture.
    v["picture"] = look
        .picture
        .map(|p| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(p)))
        .into();
    Ok(v)
}

async fn vars(studio: &Studio) -> Answer {
    let vars = studio.session().map_err(|f| failed(&f))?.vars().await.map_err(|f| failed(&f))?;
    Ok(json!(vars))
}

/// A text in short, to tell when a file is no longer the one the page read.
fn version(text: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn read(studio: &Studio, req: &Request<Incoming>) -> Answer {
    let path = query(req, "path").ok_or_else(|| refused("which flow?"))?;
    match studio.bench.read(&path).map_err(refused)? {
        Some(text) => Ok(json!({ "path": path, "yaml": text, "version": version(&text) })),
        None => Err(problem(StatusCode::NOT_FOUND, &format!("{path}: no such file"))),
    }
}

#[derive(Deserialize)]
struct Save {
    path: String,
    yaml: String,
    /// What the page last read or wrote; none for a file that should not exist yet.
    version: Option<String>,
}

async fn save(studio: &Studio, req: Request<Incoming>) -> Answer {
    let s: Save = body(req).await?;
    let now = studio.bench.read(&s.path).map_err(refused)?;
    unchanged(&s.path, now.as_deref(), s.version.as_deref())?;
    studio.bench.write(&s.path, &s.yaml).map_err(refused)?;
    Ok(json!({ "version": version(&s.yaml) }))
}

/// Whether a file is still as the page knew it (`None`: not there), so that a save loses nobody's work.
fn unchanged(path: &str, now: Option<&str>, known: Option<&str>) -> Result<(), Reply> {
    let now = now.map(version);
    if now.as_deref() == known {
        return Ok(());
    }
    let why = match (&now, known) {
        (Some(_), None) => format!("{path} exists already"),
        (None, _) => format!("{path} is gone from the disk"),
        _ => format!("{path} was changed outside Studio since it was opened"),
    };
    Err(json_of(StatusCode::CONFLICT, &json!({ "message": why, "version": now })))
}

/// The files the workspace is written in, the one asked for (its own, when none is), and the settings one may hold.
fn workspace(studio: &Studio, req: &Request<Incoming>) -> Answer {
    let files = studio.bench.workspace_files();
    let file = query(req, "file").or_else(|| files.first().cloned()).unwrap_or_default();
    let text = studio.bench.workspace(&file).map_err(refused)?;
    let schema = if files.first() == Some(&file) { schema::workspace() } else { schema::environment() };
    let settings: Vec<Value> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, s)| json!({ "name": name, "detail": described(s) }))
        .collect();
    let version = text.as_deref().map(version);
    Ok(json!({ "files": files, "path": file, "yaml": text, "version": version, "settings": settings }))
}

#[derive(Deserialize)]
struct SaveWorkspace {
    file: String,
    yaml: String,
    version: Option<String>,
}

async fn save_workspace(studio: &Studio, req: Request<Incoming>) -> Answer {
    let s: SaveWorkspace = body(req).await?;
    let now = studio.bench.workspace(&s.file).map_err(refused)?;
    unchanged(&s.file, now.as_deref(), s.version.as_deref())?;
    studio.bench.write_workspace(&s.file, &s.yaml).map_err(refused)?;
    Ok(json!({ "version": version(&s.yaml) }))
}

#[derive(Deserialize)]
struct CheckWorkspace {
    file: String,
    yaml: String,
}

async fn check_workspace(studio: &Studio, req: Request<Incoming>) -> Answer {
    let t: CheckWorkspace = body(req).await?;
    Ok(json!(studio.bench.check_workspace(&t.file, &t.yaml)))
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

async fn choose(studio: &Studio, req: Request<Incoming>) -> Answer {
    let n: Named = body(req).await?;
    studio.bench.choose_environment(&n.name).map_err(refused)?;
    Ok(json!({}))
}

/// Deletes the file the page read, and no newer one.
fn delete(studio: &Studio, req: &Request<Incoming>) -> Answer {
    let path = query(req, "path").ok_or_else(|| refused("which flow?"))?;
    let now = studio.bench.read(&path).map_err(refused)?;
    unchanged(&path, now.as_deref(), query(req, "version").as_deref())?;
    studio.bench.delete(&path).map_err(refused)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct Rename {
    from: String,
    to: String,
}

async fn rename(studio: &Studio, req: Request<Incoming>) -> Answer {
    let r: Rename = body(req).await?;
    studio.bench.rename(&r.from, &r.to).map_err(refused)?;
    Ok(json!({}))
}

/// A step's YAML as data, for a form to change.
async fn read_step(req: Request<Incoming>) -> Answer {
    let t: Text = body(req).await?;
    let step = crate::parse_step(&t.yaml, None).map_err(|f| refused(f.message))?;
    Ok(json!(step))
}

#[derive(Deserialize)]
struct Secret {
    name: String,
    value: String,
}

/// A password typed in Studio: kept here under a name, for the flow to hold only the name.
async fn keep(studio: &Studio, req: Request<Incoming>) -> Answer {
    let s: Secret = body(req).await?;
    rehearse_flow::steps::check_variable_name(&s.name).map_err(refused)?;
    if s.value.is_empty() {
        return Err(refused("the value is empty"));
    }
    if let Ok(session) = studio.session() {
        session.keep(s.name.clone(), s.value.clone()).await.map_err(|f| failed(&f))?;
    }
    studio.bench.keep(&s.name, &s.value);
    Ok(json!({}))
}

#[derive(Deserialize)]
struct Run {
    /// The flows; with none, every one.
    #[serde(default)]
    paths: Vec<String>,
    /// A plan, in place of paths.
    #[serde(default)]
    plan: Option<String>,
    #[serde(default)]
    choices: super::Choices,
}

async fn run(studio: &Arc<Studio>, req: Request<Incoming>) -> Answer {
    let r: Run = body(req).await?;
    let what = match (r.plan, r.paths.is_empty()) {
        (Some(_), false) => return Err(problem(StatusCode::BAD_REQUEST, "a plan or paths, not both")),
        (Some(p), true) => super::ToRun::Plan(p),
        (None, _) => super::ToRun::Flows(r.paths),
    };
    studio.run(what, r.choices).map_err(|e| problem(StatusCode::CONFLICT, e))?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct Text {
    yaml: String,
}

async fn check(studio: &Studio, req: Request<Incoming>) -> Answer {
    let t: Text = body(req).await?;
    // With the app started from another flow: whether it serves this one as it is.
    let started = match studio.state() {
        State::Running { flow, .. } => studio.bench.read(&flow).ok().flatten(),
        _ => None,
    };
    let same = started.and_then(|s| studio.bench.same_setup(&s, &t.yaml));
    Ok(
        json!({ "problems": studio.bench.check(&t.yaml), "leftOut": studio.bench.leaves_out(&t.yaml), "sameSetup": same }),
    )
}

#[derive(Deserialize)]
struct Start {
    path: String,
    yaml: String,
    /// Its steps are to be run, not only its apps started: as `rehearse test`, only where its tags let it.
    #[serde(default)]
    run: bool,
}

async fn start(studio: &Arc<Studio>, req: Request<Incoming>) -> Answer {
    let s: Start = body(req).await?;
    if studio.runs() {
        return Err(refused("flows are being run: stop them first"));
    }
    if let Some(why) = studio.bench.leaves_out(&s.yaml).filter(|_| s.run) {
        return Err(refused(format!("this flow does not run here: {why}")));
    }
    // In a task of its own: a page closed meanwhile must not leave a session half started.
    let studio = studio.clone();
    match tokio::spawn(async move { studio.start(s.path, s.yaml).await }).await {
        Ok(Ok(())) => Ok(json!({})),
        Ok(Err(f)) => Err(failed(&f)),
        Err(e) => Err(problem(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())),
    }
}

async fn end(studio: &Arc<Studio>) -> Answer {
    let studio = studio.clone();
    let done = tokio::spawn(async move {
        let _one = studio.changing.lock().await;
        studio.end().await;
    });
    done.await.map_err(|e| problem(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct Take {
    /// The step, as YAML or as JSON.
    step: Value,
}

async fn step(studio: &Studio, req: Request<Incoming>) -> Answer {
    let t: Take = body(req).await?;
    if studio.agent.busy() {
        return Err(problem(StatusCode::CONFLICT, "the agent is at work: stop it first"));
    }
    let text = match t.step {
        Value::String(s) => s,
        other => other.to_string(),
    };
    let step = crate::parse_step(&text, None).map_err(|f| refused(f.message))?;
    let report = studio.session().map_err(|f| failed(&f))?.step(step).await.map_err(|f| failed(&f))?;
    let mut v = json!(report);
    v["written"] = json!(report.written);
    Ok(v)
}

/// The log so far and all that follows, as server-sent events.
fn events(studio: &Studio) -> Reply {
    let (kept, mut rest) = studio.feed.follow();
    let (tx, rx) = mpsc::channel::<Bytes>(64);
    let line = |s: &str| Bytes::from(format!("data: {s}\n\n"));
    tokio::spawn(async move {
        for k in kept {
            if tx.send(line(&k)).await.is_err() {
                return;
            }
        }
        loop {
            let next = tokio::select! {
                // Now and then a comment, so a page that is gone is noticed.
                () = tokio::time::sleep(Duration::from_secs(15)) => Bytes::from_static(b": still here\n\n"),
                got = rest.recv() => match got {
                    Ok(s) => line(&s),
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return,
                },
            };
            if tx.send(next).await.is_err() {
                return;
            }
        }
    });
    let mut r = Response::new(Either::Right(Stream(rx)));
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    r
}

fn run_file(studio: &Studio, req: &Request<Incoming>) -> Reply {
    let none = || problem(StatusCode::NOT_FOUND, "no such file");
    let (Some(run), Some(path)) = (query(req, "run"), query(req, "path")) else { return none() };
    let Some(bytes) = studio.bench.past_file(&run, &path).and_then(|f| std::fs::read(f).ok()) else { return none() };
    // Only as a picture or as text: never as something a browser would run.
    let kind = if path.ends_with(".png") {
        "image/png"
    } else if path.ends_with(".mp4") {
        "video/mp4"
    } else {
        "text/plain; charset=utf-8"
    };
    bytes_of(kind, bytes.into())
}

#[derive(Deserialize)]
struct Show {
    /// A past run's folder; with none, `path` is a guide's.
    #[serde(default)]
    run: Option<String>,
    #[serde(default)]
    path: String,
}

async fn show(studio: &Studio, req: Request<Incoming>) -> Answer {
    let s: Show = body(req).await?;
    studio.bench.show(s.run.as_deref(), &s.path).map_err(refused)?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct OfRun {
    run: String,
}

async fn report_pdf(studio: &Studio, req: Request<Incoming>) -> Answer {
    let r: OfRun = body(req).await?;
    let path = studio.bench.report_pdf(&r.run).await.map_err(refused)?;
    Ok(json!({ "path": path }))
}

async fn look(studio: &Arc<Studio>, req: Request<Incoming>) -> Answer {
    let asked: super::LookAsked = body(req).await?;
    studio.look(asked).await.map_err(refused)
}

#[derive(Deserialize)]
struct OfGuide {
    guide: String,
}

async fn draw(studio: &Arc<Studio>, req: Request<Incoming>) -> Answer {
    let g: OfGuide = body(req).await?;
    studio.draw(g.guide).map_err(|e| problem(StatusCode::CONFLICT, e))?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct StartDevice {
    #[serde(default)]
    name: Option<String>,
    #[serde(flatten)]
    how: StartOptions,
}

async fn start_device(studio: &Studio, req: Request<Incoming>) -> Answer {
    let d: StartDevice = body(req).await?;
    let serial = studio.bench.start_device(d.name.as_deref(), d.how).await.map_err(refused)?;
    Ok(json!({ "serial": serial }))
}

#[derive(Deserialize)]
struct Chat {
    asked: String,
    flow: String,
    /// What was said before, as text.
    #[serde(default)]
    talk: String,
    app: Option<String>,
}

async fn chat(studio: &Studio, req: Request<Incoming>) -> Answer {
    let c: Chat = body(req).await?;
    let assistant = Assistant::new(studio.bench.ai().as_ref()).map_err(refused)?;
    let session = studio.session().map_err(|f| failed(&f))?;
    let view = session.for_model(c.app, vec![c.flow, c.talk, c.asked]).await.map_err(|f| failed(&f))?;
    let [flow, talk, asked] = view.texts.as_slice() else { return Err(refused("nothing was asked")) };
    let advice = assistant.advise(&view, flow, talk, asked).await.map_err(|e| problem(StatusCode::BAD_GATEWAY, &e))?;
    let mut steps = Vec::new();
    for p in advice.steps {
        // Written for the flow now, while the elements it names are on the screen.
        let written = match crate::parse_step(&p.step, None) {
            Ok(s) => session.written(s).await,
            Err(f) => Err(f),
        };
        steps.push(match written {
            Ok(s) => json!({ "written": s, "why": p.why, "runs": assist::allowed(&s).is_ok() }),
            Err(f) => json!({ "text": p.step, "why": p.why, "problem": f.message }),
        });
    }
    Ok(json!({ "text": advice.text, "steps": steps }))
}

#[derive(Deserialize)]
struct Goal {
    goal: String,
    app: Option<String>,
}

async fn set_goal(studio: &Arc<Studio>, req: Request<Incoming>) -> Answer {
    let g: Goal = body(req).await?;
    let assistant = Assistant::new(studio.bench.ai().as_ref()).map_err(refused)?;
    let session = studio.session().map_err(|f| failed(&f))?;
    session.agents().map_err(|f| failed(&f))?;
    agent::start(studio, session, assistant, g.app, g.goal).map_err(|e| problem(StatusCode::CONFLICT, e))?;
    Ok(json!({}))
}

#[derive(Deserialize)]
struct RunAgain {
    on: bool,
}

/// Run again on save, switched on or off.
async fn run_again(studio: &Studio, req: Request<Incoming>) -> Answer {
    let r: RunAgain = body(req).await?;
    studio.run_again(r.on);
    Ok(json!({ "on": r.on }))
}
