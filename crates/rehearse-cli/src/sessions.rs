//! Sessions from a shell: `rehearse session start` leaves a host running;
//! `rehearse do`, `tree`, `screenshot` and `steps` talk to it; `rehearse
//! session stop` ends it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Subcommand};
use rehearse_core::Bus;
use rehearse_flow::StepKind;
use rehearse_host::{Reply, Request, SessionFile, call_with};
use rehearse_ports::events::Failure;

use crate::{Common, bad, exit, prep};

/// How long one step may take, at most, before the client gives up waiting.
const STEP_LIMIT: Duration = Duration::from_secs(15 * 60);
/// How long a session may take to start: setup, install, launch.
const START_LIMIT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Subcommand)]
pub enum SessionCommand {
    /// Starts a session from a flow's apps and setup (not its steps), and leaves it running.
    Start(StartArgs),
    /// Ends a session: its apps stop, what setup started stops, the device is put back.
    Stop(Which),
    /// The sessions running for this workspace.
    List(Which),
}

#[derive(Debug, Args)]
pub struct StartArgs {
    /// The flow whose apps, devices and setup the session uses.
    flow: PathBuf,
    #[command(flatten)]
    common: Common,
    /// The environment to run in (`dev`, `stg`): one under `environments:`, or with a file of its own.
    /// Default: REHEARSE_ENVIRONMENT, else the workspace's `environment:`.
    #[arg(long, short = 'e', value_name = "NAME")]
    environment: Option<String>,
    /// windows, macos, linux or android.
    #[arg(long)]
    platform: Option<String>,
    /// A variable: name=value. Repeatable.
    #[arg(long = "var", value_name = "NAME=VALUE")]
    vars: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
}

/// Which session a command means.
#[derive(Debug, Args)]
pub struct Which {
    /// The session's id. Default: `REHEARSE_SESSION`, else the only one running.
    #[arg(long)]
    session: Option<String>,
    #[command(flatten)]
    common: Common,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DoArgs {
    /// The step, as YAML: `tap: { ref: e12 }`.
    step: String,
    /// The app, when the session has several (`on:`).
    #[arg(long)]
    app: Option<String>,
    #[command(flatten)]
    which: Which,
}

#[derive(Debug, Args)]
pub struct TreeArgs {
    /// The app, when the session has several; `system` for the device's own screens.
    app: Option<String>,
    #[command(flatten)]
    which: Which,
}

#[derive(Debug, Args)]
pub struct ShotArgs {
    /// The app, when the session has several.
    #[arg(long)]
    app: Option<String>,
    /// The device's whole screen, the system's parts included.
    #[arg(long)]
    device: bool,
    /// Where to write the PNG. Default: in the session's results.
    #[arg(long, short)]
    out: Option<PathBuf>,
    #[command(flatten)]
    which: Which,
}

#[derive(Debug, Args)]
pub struct StepsArgs {
    /// Write the flow to this file instead of printing it.
    #[arg(long, short)]
    out: Option<PathBuf>,
    #[command(flatten)]
    which: Which,
}

#[derive(Debug, Args)]
pub struct HostArgs {
    flow: PathBuf,
    #[arg(long)]
    id: String,
    #[arg(long)]
    results: PathBuf,
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// The environment to run in (`dev`, `stg`): one under `environments:`, or with a file of its own.
    /// Default: REHEARSE_ENVIRONMENT, else the workspace's `environment:`.
    #[arg(long, short = 'e', value_name = "NAME")]
    environment: Option<String>,
    #[arg(long)]
    platform: Option<String>,
    #[arg(long = "var")]
    vars: Vec<String>,
}

pub async fn session(c: SessionCommand) -> ExitCode {
    match c {
        SessionCommand::Start(a) => start(a).await,
        SessionCommand::Stop(w) => match find(&w).await {
            Err(code) => code,
            Ok(s) => {
                stop_one(&s).await;
                outln!("Session {} stopped. Its results: {}", s.id, s.results.join("report.html").display());
                ExitCode::SUCCESS
            }
        },
        SessionCommand::List(w) => {
            let Ok((output, base)) = output_of(&w.common, w.output.as_deref()) else { return bad("no workspace") };
            let all = rehearse_host::find_for(&output, &base).await;
            if w.common.json {
                outln!("{}", serde_json::to_string(&all).unwrap_or_default());
            } else if all.is_empty() {
                outln!("No session is running.");
            } else {
                for s in all {
                    outln!("{}  {}  {}  {}", s.id, s.platform, s.apps.join(","), s.flow);
                }
            }
            ExitCode::SUCCESS
        }
    }
}

/// The workspace's results folder (or the one given), and the workspace's own folder.
fn output_of(common: &Common, given: Option<&Path>) -> Result<(PathBuf, PathBuf), String> {
    let (ws, base) = prep::load_workspace(common.workspace.as_deref())?;
    Ok((prep::output(given, &ws, &base), base))
}

/// The session a command means: by id, else `REHEARSE_SESSION`, else the only one running.
async fn find(w: &Which) -> Result<SessionFile, ExitCode> {
    let (output, base) = output_of(&w.common, w.output.as_deref()).map_err(bad)?;
    let wanted = w.session.clone().or_else(|| std::env::var("REHEARSE_SESSION").ok());
    // Whatever folder each writes its results to: `--output` names one more to look in.
    let all = rehearse_host::find_for(&output, &base).await;
    match wanted {
        Some(id) => all.into_iter().find(|s| s.id == id).ok_or_else(|| {
            bad(format!("no session `{id}` is running here: `rehearse session list` shows those that are"))
        }),
        None => {
            let mut all = all;
            match all.len() {
                0 => Err(bad("no session is running: start one with `rehearse session start <flow>`")),
                1 => Ok(all.remove(0)),
                _ => Err(bad(format!(
                    "{} sessions are running: name one with --session or REHEARSE_SESSION ({})",
                    all.len(),
                    all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", ")
                ))),
            }
        }
    }
}

pub async fn stop_one(s: &SessionFile) {
    let _ = call_with(&s.endpoint(), &Request::Stop, START_LIMIT).await;
}

async fn start(a: StartArgs) -> ExitCode {
    let (ws, base) = match prep::load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    // Read it here too, so a broken flow is reported at once and not by a host.
    let ws = match prep::settle(ws, a.environment.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    if let Err(e) = prep::one_flow(&a.flow, &ws, &base) {
        return bad(e);
    }
    let output = prep::output(a.output.as_deref(), &ws, &base);
    let (_, dir) = match prep::run_folder(&output) {
        Ok(r) => r,
        Err(e) => return bad(e),
    };
    let id = match rehearse_host::new_id() {
        Ok(id) => id,
        Err(e) => return bad(e),
    };
    let mut args: Vec<String> = vec!["session-host".into(), a.flow.to_string_lossy().into()];
    args.extend(["--id".into(), id.clone(), "--results".into(), dir.to_string_lossy().into()]);
    if let Some(w) = &a.common.workspace {
        args.extend(["--workspace".into(), w.to_string_lossy().into()]);
    }
    if let Some(c) = &ws.chosen {
        args.extend(["--environment".into(), c.name.clone()]);
    }
    if let Some(p) = &a.platform {
        args.extend(["--platform".into(), p.clone()]);
    }
    for v in &a.vars {
        args.extend(["--var".into(), v.clone()]);
    }
    let mut child = match spawn_detached(&args, &dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("can't start the session's host: {e}");
            return ExitCode::from(exit::MACHINE);
        }
    };
    let ready = dir.join(SessionFile::NAME);
    let failed = dir.join("session-error.json");
    let deadline = std::time::Instant::now() + START_LIMIT;
    loop {
        if let Some(s) = SessionFile::read(&ready) {
            if a.common.json {
                outln!("{}", serde_json::to_string(&s).unwrap_or_default());
            } else {
                outln!("Session {} started on {}: {}.", s.id, s.platform, s.apps.join(", "));
                outln!("See the screen with `rehearse tree`, take a step with `rehearse do '<step>'`,");
                outln!("and end it with `rehearse session stop`. Results: {}", s.results.display());
            }
            return ExitCode::SUCCESS;
        }
        if let Ok(text) = std::fs::read_to_string(&failed) {
            let f: Option<Failure> = serde_json::from_str(&text).ok();
            match f {
                Some(f) => eprintln!("the session did not start: {}: {}", f.code, f.message),
                None => eprintln!("the session did not start: {text}"),
            }
            eprintln!("Its results, with the log: {}", dir.display());
            return ExitCode::from(exit::FAILED);
        }
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!(
                "the session's host ended before it was ready ({status}); see {}",
                dir.join("session.log").display()
            );
            return ExitCode::from(exit::MACHINE);
        }
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            return bad("the session took too long to start");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Starts this program again, in the background, outliving the shell that asked.
fn spawn_detached(args: &[String], dir: &Path) -> std::io::Result<std::process::Child> {
    let exe = std::env::current_exe()?;
    let log = std::fs::File::create(dir.join("session.log"))?;
    let cwd = std::env::current_dir()?;
    rehearse_process::spawn_detached(&exe, args, &cwd, &log)
}

/// The host: starts the session, writes `session.json`, serves until stopped.
/// A session opened in this process: what the host and `inspect` share.
/// Returns the session and the flow's file as given.
async fn open_session(
    flow: &Path,
    workspace: Option<&Path>,
    environment: Option<&str>,
    platform: Option<&str>,
    vars: &[String],
    results: &Path,
) -> Result<(rehearse_core::Session, String, PathBuf), Failure> {
    let setup = |e: String| Failure::new(rehearse_protocol::ErrorCode::SetupFailed, e);
    let (ws, base) = prep::load_workspace(workspace).map_err(setup)?;
    let ws = prep::settle(ws, environment).map_err(setup)?;
    let source = prep::one_flow(flow, &ws, &base).map_err(setup)?;
    let vars = prep::parse_vars(vars).map_err(setup)?;
    let platform = prep::platform(platform, &ws).map_err(setup)?;
    let devices = prep::devices_for(std::slice::from_ref(&source), platform.as_deref()).await;
    let unclear =
        prep::unclear(&devices, std::slice::from_ref(&source), platform.as_deref(), &std::collections::BTreeMap::new());
    if !unclear.is_empty() {
        return Err(setup(unclear.join("\n")));
    }
    let engine = prep::engine(devices).await.map_err(setup)?;
    let sinks = prep::result_sinks(results).map_err(setup)?;
    let run = results.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let options = prep::options(ws, base.clone(), platform, vars, run);
    let flow_file = source.file.clone();
    let session = engine.start_session(source, options, Bus::new(sinks)).await?;
    Ok((session, flow_file, base))
}

pub async fn host(a: HostArgs) -> ExitCode {
    let err_file = a.results.join("session-error.json");
    let fail_with = |f: Failure| {
        let _ = std::fs::write(&err_file, serde_json::to_string(&f).unwrap_or_default());
        ExitCode::from(exit::FAILED)
    };
    let setup = |e: String| Failure::new(rehearse_protocol::ErrorCode::SetupFailed, e);
    let (session, flow_file, base) = match open_session(
        &a.flow,
        a.workspace.as_deref(),
        a.environment.as_deref(),
        a.platform.as_deref(),
        &a.vars,
        &a.results,
    )
    .await
    {
        Ok(s) => s,
        Err(f) => return fail_with(f),
    };
    let hosted =
        rehearse_host::host(session.clone(), &a.id, flow_file, &a.results, Some(&base), rehearse_host::IDLE).await;
    let serving = match hosted {
        Ok(s) => s,
        Err(e) => {
            session.stop().await;
            return fail_with(setup(format!("writing {} in {}: {e}", SessionFile::NAME, a.results.display())));
        }
    };
    match serving.await {
        Ok(Ok(())) => ExitCode::SUCCESS,
        _ => ExitCode::from(exit::MACHINE),
    }
}

fn failure_text(f: &Failure) -> String {
    let mut s = format!("{}: {}", f.code, f.message);
    for n in f.notes() {
        s.push_str(&format!("\n  {n}"));
    }
    s
}

async fn ask(w: &Which, req: Request, limit: Duration) -> Result<(SessionFile, Reply), ExitCode> {
    let s = find(w).await?;
    match call_with(&s.endpoint(), &req, limit).await {
        Ok(Reply::Failed(f)) => {
            eprintln!("{}", failure_text(&f));
            Err(ExitCode::from(exit::FAILED))
        }
        Ok(r) => Ok((s, r)),
        Err(e) => {
            eprintln!("{e}");
            Err(ExitCode::from(exit::MACHINE))
        }
    }
}

pub async fn do_step(a: DoArgs) -> ExitCode {
    // Read it here, so a mistake is told at once with the same words a flow would get.
    if let Err(f) = rehearse_host::parse_step(&a.step, None) {
        return bad(f.message);
    }
    let (_, reply) = match ask(&a.which, Request::Step { step: a.step, app: a.app }, STEP_LIMIT).await {
        Ok(r) => r,
        Err(code) => return code,
    };
    let Reply::Step(report) = reply else { return bad("an answer that is not a step's") };
    if a.which.common.json {
        outln!("{report}");
    } else {
        print_report(&report);
    }
    if report["status"] == "failed" { ExitCode::from(exit::FAILED) } else { ExitCode::SUCCESS }
}

fn print_report(r: &serde_json::Value) {
    let status = r["status"].as_str().unwrap_or("?");
    let mut line = format!("{status}  step {}", r["step"]);
    if let Some(e) = r["element"].as_str() {
        line.push_str(&format!("  on {e}"));
    }
    outln!("{line}");
    if r["instead"].is_object() {
        outln!("{}", rehearse_core::CHOOSER_WAITS);
    }
    if let Ok(f) = serde_json::from_value::<Failure>(r["failure"].clone()) {
        outln!("{}", failure_text(&f));
    }
    if let Some(changes) = r["changes"].as_array() {
        for c in changes {
            outln!("{}", c.as_str().unwrap_or_default());
        }
    }
}

pub async fn tree(a: TreeArgs) -> ExitCode {
    match ask(&a.which, Request::Tree { app: a.app }, STEP_LIMIT).await {
        Ok((_, Reply::Tree(lines))) => {
            if a.which.common.json {
                outln!("{}", serde_json::to_string(&lines).unwrap_or_default());
            } else {
                crate::out(&lines.join(
                    "
",
                ));
            }
            ExitCode::SUCCESS
        }
        Ok(_) => bad("an answer that is not a tree"),
        Err(code) => code,
    }
}

pub async fn screenshot(a: ShotArgs) -> ExitCode {
    let s = match find(&a.which).await {
        Ok(s) => s,
        Err(code) => return code,
    };
    let out = match a.out {
        Some(p) if p.is_absolute() => p,
        Some(p) => std::env::current_dir().map(|d| d.join(&p)).unwrap_or(p),
        None => {
            let dir = s.results.join("screenshots");
            let _ = std::fs::create_dir_all(&dir);
            let n = std::fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) + 1;
            dir.join(format!("session-{n:03}.png"))
        }
    };
    let req = Request::Screenshot { app: a.app, device: a.device, out: out.to_string_lossy().into() };
    match call_with(&s.endpoint(), &req, STEP_LIMIT).await {
        Ok(Reply::Saved(p)) => {
            outln!("{p}");
            ExitCode::SUCCESS
        }
        Ok(Reply::Failed(f)) => {
            eprintln!("{}", failure_text(&f));
            ExitCode::from(exit::FAILED)
        }
        Ok(_) => bad("an answer that is not a picture's"),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(exit::MACHINE)
        }
    }
}

pub async fn steps(a: StepsArgs) -> ExitCode {
    match ask(&a.which, Request::Steps, STEP_LIMIT).await {
        Ok((_, Reply::Flow(yaml))) => match a.out {
            Some(p) => match std::fs::write(&p, yaml) {
                Ok(()) => {
                    outln!("{}", p.display());
                    ExitCode::SUCCESS
                }
                Err(e) => bad(format!("{}: {e}", p.display())),
            },
            None => {
                crate::out(yaml.trim_end());
                ExitCode::SUCCESS
            }
        },
        Ok(_) => bad("an answer that is not a flow"),
        Err(code) => code,
    }
}

/// `rehearse tap e12`, `rehearse setText e3 1234`, `rehearse key enter`: a verb
/// as a command, made into the step `rehearse do` would take.
pub async fn verb(words: Vec<String>) -> ExitCode {
    let mut words = words.into_iter();
    let Some(verb) = words.next() else { return bad("no command") };
    if !StepKind::VERBS.contains(&verb.as_str()) {
        return bad(format!("`{verb}` is not a command or a step: `rehearse --help` lists the commands"));
    }
    let mut rest: Vec<String> = Vec::new();
    let mut which = Which { session: None, common: Common { workspace: None, json: false }, output: None };
    let mut app = None;
    let mut words = words.peekable();
    while let Some(w) = words.next() {
        match w.as_str() {
            "--json" => which.common.json = true,
            "--app" => app = words.next(),
            "--session" => which.session = words.next(),
            "--workspace" => which.common.workspace = words.next().map(PathBuf::from),
            "--output" => which.output = words.next().map(PathBuf::from),
            _ => rest.push(w),
        }
    }
    let Some(step) = short_form(&verb, &rest) else {
        return bad(format!(
            "`rehearse {verb}` takes a ref (`rehearse {verb} e12`) or the step's YAML (`rehearse do '{verb}: {{ … }}'`)"
        ));
    };
    do_step(DoArgs { step, app, which }).await
}

fn is_ref(s: &str) -> bool {
    s.len() > 1 && s.starts_with('e') && s[1..].chars().all(|c| c.is_ascii_digit())
}

/// The step a short form stands for.
pub fn short_form(verb: &str, rest: &[String]) -> Option<String> {
    let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
    match (verb, rest) {
        (_, []) => None,
        ("setText", [r, text]) if is_ref(r) => Some(format!("setText: {{ ref: {r}, to: {} }}", quoted(text))),
        ("chooseFile", [r, files @ ..]) if is_ref(r) && !files.is_empty() => Some(format!(
            "chooseFile: {{ ref: {r}, file: [{}] }}",
            files.iter().map(|f| quoted(f)).collect::<Vec<_>>().join(", ")
        )),
        ("read", [r, name]) if is_ref(r) => Some(format!("read: {{ ref: {r}, as: {name} }}")),
        ("type", words) => Some(format!("type: {}", quoted(&words.join(" ")))),
        (_, [r]) if is_ref(r) => Some(format!("{verb}: {{ ref: {r} }}")),
        (_, words) => Some(format!("{verb}: {}", words.join(" "))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn short_forms() {
        assert_eq!(short_form("tap", &s(&["e12"])).unwrap(), "tap: { ref: e12 }");
        assert_eq!(short_form("setText", &s(&["e3", "12 34"])).unwrap(), "setText: { ref: e3, to: \"12 34\" }");
        assert_eq!(short_form("read", &s(&["e3", "code"])).unwrap(), "read: { ref: e3, as: code }");
        assert_eq!(short_form("key", &s(&["enter"])).unwrap(), "key: enter");
        assert_eq!(short_form("type", &s(&["hello", "world"])).unwrap(), "type: \"hello world\"");
        assert_eq!(short_form("tap", &s(&["{", "id:", "pay", "}"])).unwrap(), "tap: { id: pay }");
        assert_eq!(short_form("tap", &[]), None);
        for f in [
            short_form("tap", &s(&["e12"])),
            short_form("setText", &s(&["e3", "x"])),
            short_form("chooseFile", &s(&["e3", "a.csv", "b c.csv"])),
            short_form("system", &s(&["pin"])),
        ] {
            rehearse_host::parse_step(&f.unwrap(), None).unwrap();
        }
    }
}

#[derive(Debug, Args)]
pub struct InspectArgs {
    /// The flow whose app (and setup) to start.
    flow: PathBuf,
    /// The app to watch, when the flow has several; `system` for the device's own screens.
    #[arg(long)]
    app: Option<String>,
    #[command(flatten)]
    common: Common,
    /// The environment to run in (`dev`, `stg`): one under `environments:`, or with a file of its own.
    /// Default: REHEARSE_ENVIRONMENT, else the workspace's `environment:`.
    #[arg(long, short = 'e', value_name = "NAME")]
    environment: Option<String>,
    /// windows, macos, linux or android.
    #[arg(long)]
    platform: Option<String>,
    /// A variable: name=value. Repeatable.
    #[arg(long = "var", value_name = "NAME=VALUE")]
    vars: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
}

/// Starts the app, prints its tree, then what changes, until Ctrl-C: for
/// people writing a flow by hand, using the app as they go.
pub async fn inspect(a: InspectArgs) -> ExitCode {
    let output = match output_of(&a.common, a.output.as_deref()) {
        Ok((o, _)) => o,
        Err(e) => return bad(e),
    };
    let (_, dir) = match prep::run_folder(&output) {
        Ok(r) => r,
        Err(e) => return bad(e),
    };
    let (session, _, _) = match open_session(
        &a.flow,
        a.common.workspace.as_deref(),
        a.environment.as_deref(),
        a.platform.as_deref(),
        &a.vars,
        &dir,
    )
    .await
    {
        Ok(s) => s,
        Err(f) => {
            eprintln!("{}", failure_text(&f));
            return ExitCode::from(exit::FAILED);
        }
    };
    let mut last = match session.tree(a.app.clone()).await {
        Ok(lines) => lines,
        Err(f) => {
            session.stop().await;
            eprintln!("{}", failure_text(&f));
            return ExitCode::from(exit::FAILED);
        }
    };
    for l in &last {
        outln!("{l}");
    }
    eprintln!("(watching: use the app, and what changes is printed; Ctrl-C ends it)");
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            () = tokio::time::sleep(Duration::from_millis(700)) => {
                let Ok(now) = session.tree(a.app.clone()).await else { break };
                let changed = rehearse_core::view::changes(&last, &now);
                if !changed.is_empty() {
                    outln!("---");
                    for c in changed {
                        outln!("{c}");
                    }
                    last = now;
                }
            }
        }
    }
    session.stop().await;
    ExitCode::SUCCESS
}
