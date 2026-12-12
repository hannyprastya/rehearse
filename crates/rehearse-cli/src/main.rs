//! `rehearse`: the composition root. The one place that knows every
//! adapter, and hands them to the core.

mod console;
mod find;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand};
use rehearse_core::{Bus, Engine, FlowSource, RunOptions};
use rehearse_flow::Workspace;
use rehearse_ports::Sink;
use tokio::sync::watch;

/// Exit codes, as DESIGN.md lists them.
mod exit {
    pub const BAD_INPUT: u8 = 2;
    pub const MACHINE: u8 = 3;
}

#[derive(Debug, Parser)]
#[command(
    name = "rehearse",
    version,
    about = "Run an app through flows, and check what it shows and what its backend recorded."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Runs flows, each from a fresh app start. Exits 0 when all pass, 1 when one fails,
    /// 2 for a flow or command it could not read, 3 when the machine was at fault.
    Test(TestArgs),
    /// Checks flows and the workspace, without running them.
    Check(CheckArgs),
}

#[derive(Debug, Args)]
struct Common {
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// Print events as JSON, one per line.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct TestArgs {
    /// Flow files or folders. Default: the workspace's `flows`.
    paths: Vec<PathBuf>,
    #[command(flatten)]
    common: Common,
    /// windows, macos, linux or android.
    #[arg(long)]
    platform: Option<String>,
    /// A variable: name=value. Repeatable.
    #[arg(long = "var", value_name = "NAME=VALUE")]
    vars: Vec<String>,
    /// Only flows with one of these tags.
    #[arg(long, value_delimiter = ',')]
    include_tags: Vec<String>,
    /// No flows with any of these tags.
    #[arg(long, value_delimiter = ',')]
    exclude_tags: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// Flow files or folders. Default: the workspace's `flows`.
    paths: Vec<PathBuf>,
    #[command(flatten)]
    common: Common,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Test(a) => test(a).await,
        Command::Check(a) => check(a),
    }
}

/// The workspace and the folder paths are read from.
fn load_workspace(given: Option<&Path>) -> Result<(Workspace, PathBuf), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let file = match given {
        Some(f) => Some(if f.is_absolute() { f.to_path_buf() } else { cwd.join(f) }),
        None => cwd.ancestors().map(|d| d.join(Workspace::FILE)).find(|p| p.is_file()),
    };
    match file {
        None => Ok((Workspace::default(), cwd)),
        Some(f) => {
            let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            let ws = Workspace::from_yaml(&text).map_err(|e| format!("{}: {e}", f.display()))?;
            let base = f.parent().map(Path::to_path_buf).unwrap_or(cwd);
            Ok((ws, base))
        }
    }
}

/// Reads every flow; returns the flows, and every error with its file.
fn read_flows(files: &[PathBuf], base: &Path) -> (Vec<FlowSource>, Vec<String>) {
    let mut flows = Vec::new();
    let mut errors = Vec::new();
    for f in files {
        let shown = f.strip_prefix(base).unwrap_or(f).to_string_lossy().replace('\\', "/");
        match std::fs::read_to_string(f) {
            Err(e) => errors.push(format!("{shown}: {e}")),
            Ok(text) => match rehearse_flow::Flow::from_yaml(&text) {
                Ok(flow) => flows.push(FlowSource { file: shown, flow }),
                Err(e) => errors.push(format!("{shown}: {e}")),
            },
        }
    }
    (flows, errors)
}

fn check(a: CheckArgs) -> ExitCode {
    let (ws, base) = match load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(exit::BAD_INPUT);
        }
    };
    let files = match find::flow_files(&a.paths, &ws, &base) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(exit::BAD_INPUT);
        }
    };
    let (flows, errors) = read_flows(&files, &base);
    if a.common.json {
        let out = serde_json::json!({ "ok": errors.is_empty(), "flows": flows.iter().map(|f| &f.file).collect::<Vec<_>>(), "errors": errors });
        println!("{out}");
    } else {
        for e in &errors {
            eprintln!("{e}");
        }
        if errors.is_empty() {
            println!("{} flow{} checked: no problems.", flows.len(), if flows.len() == 1 { "" } else { "s" });
        }
    }
    if errors.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(exit::BAD_INPUT) }
}

fn run_id() -> String {
    let now = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// A folder for this run's results, new.
fn run_folder(root: &Path) -> Result<(String, PathBuf), String> {
    let base = run_id();
    for n in 0..100 {
        let id = if n == 0 { base.clone() } else { format!("{base}-{n}") };
        let dir = root.join(&id);
        if !dir.exists() {
            std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
            return Ok((id, dir));
        }
    }
    Err("too many runs this second".into())
}

async fn test(a: TestArgs) -> ExitCode {
    let bad = |e: String| {
        eprintln!("{e}");
        ExitCode::from(exit::BAD_INPUT)
    };
    let (mut ws, base) = match load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    if !a.include_tags.is_empty() {
        ws.include_tags = a.include_tags.clone();
    }
    if !a.exclude_tags.is_empty() {
        ws.exclude_tags = a.exclude_tags.clone();
    }
    let mut vars = BTreeMap::new();
    for v in &a.vars {
        let Some((k, val)) = v.split_once('=') else { return bad(format!("--var {v}: write it as name=value")) };
        if let Err(e) = rehearse_flow::steps::check_variable_name(k) {
            return bad(format!("--var {v}: {e}"));
        }
        vars.insert(k.to_string(), val.to_string());
    }
    let files = match find::flow_files(&a.paths, &ws, &base) {
        Ok(f) => f,
        Err(e) => return bad(e),
    };
    let (flows, errors) = read_flows(&files, &base);
    if !errors.is_empty() {
        for e in &errors {
            eprintln!("{e}");
        }
        return ExitCode::from(exit::BAD_INPUT);
    }
    let flows: Vec<FlowSource> = flows
        .into_iter()
        .filter(|f| ws.include_tags.is_empty() || f.flow.tags.iter().any(|t| ws.include_tags.contains(t)))
        .filter(|f| !f.flow.tags.iter().any(|t| ws.exclude_tags.contains(t)))
        .collect();
    if flows.is_empty() {
        return bad("no flows to run".into());
    }

    let platform = a.platform.clone().or_else(|| ws.platform.clone());
    if let Some(p) = platform.as_deref().filter(|p| !rehearse_flow::Workspace::PLATFORMS.contains(p)) {
        return bad(format!("--platform {p}: one of {}", rehearse_flow::Workspace::PLATFORMS.join(", ")));
    }
    let mut devices: Vec<Arc<dyn rehearse_ports::Device>> =
        vec![Arc::new(rehearse_platform_desktop::Desktop::this_machine())];
    // Android devices are asked for only when a flow has an Android build: asking starts adb's server.
    if flows.iter().any(|f| f.flow.all_apps().values().any(|a| a.android.is_some())) {
        for d in rehearse_platform_android::AndroidDevice::connected().await {
            devices.push(Arc::new(d));
        }
    }
    // Where each flow runs must be clear before anything starts: never a guess.
    let unclear: Vec<String> = flows
        .iter()
        .filter_map(|f| match rehearse_core::choose_device(&devices, &f.flow, platform.as_deref()) {
            Err(e @ rehearse_core::Choice::Ambiguous(_)) => Some(format!("{}: {e}", f.file)),
            _ => None,
        })
        .collect();
    if !unclear.is_empty() {
        for u in &unclear {
            eprintln!("{u}");
        }
        return ExitCode::from(exit::BAD_INPUT);
    }

    let output = a.output.clone().unwrap_or_else(|| base.join(&ws.output));
    let (run, dir) = match run_folder(&output) {
        Ok(r) => r,
        Err(e) => return bad(e),
    };
    let hub = match rehearse_remote::RemoteHub::bind().await {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(exit::MACHINE);
        }
    };
    let engine = Engine::new(hub, devices);

    let jsonl = match rehearse_results::JsonlSink::create(&dir.join("events.jsonl")) {
        Ok(s) => s,
        Err(e) => return bad(format!("can't write results in {}: {e}", dir.display())),
    };
    let sinks: Vec<Box<dyn Sink>> = vec![
        Box::new(jsonl),
        Box::new(rehearse_results::ArtifactSink::new(&dir)),
        Box::new(rehearse_results::ReportSink::new(&dir)),
        Box::new(console::Console::new(a.common.json)),
    ];
    let mut bus = Bus::new(sinks);

    let (stop, cancel) = watch::channel(false);
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!(
                "stopping: finishing the current step and putting everything back (Ctrl-C again to quit at once)"
            );
            let _ = stop.send(true);
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(130);
            }
        }
    });

    let env: BTreeMap<String, Option<String>> = ws.env.iter().map(|n| (n.clone(), std::env::var(n).ok())).collect();
    let mut options = RunOptions::new(ws, base);
    options.platform = platform;
    options.vars = vars;
    options.env = env;
    options.run_id = run.clone();
    options.cancel = Some(cancel);

    let summary = engine.run_flows(&flows, &options, &mut bus).await;
    for e in bus.finish() {
        eprintln!("writing results: {e}");
    }
    if !a.common.json {
        println!("Results: {}", dir.join("report.html").display());
    }
    ExitCode::from(summary.exit_code() as u8)
}
