//! `rehearse`: the composition root. The one place that knows every
//! adapter, and hands them to the core.

mod bench;
mod console;
mod find;
mod prep;
mod sessions;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Args, Parser, Subcommand};
use rehearse_core::Bus;
use tokio::sync::watch;

/// Exit codes, as DESIGN.md lists them.
mod exit {
    pub const FAILED: u8 = 1;
    pub const BAD_INPUT: u8 = 2;
    pub const MACHINE: u8 = 3;
}

#[derive(Debug, Parser)]
#[command(name = "rehearse", version, about = "Run an app through flows, and check what it shows.")]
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
    /// A session: a flow's apps and setup kept running, to take steps one at a time.
    #[command(subcommand)]
    Session(sessions::SessionCommand),
    /// Takes any flow step in the session: `rehearse do 'tap: { ref: e12 }'`.
    Do(sessions::DoArgs),
    /// What is on screen in the session, one line per element with its ref.
    Tree(sessions::TreeArgs),
    /// A picture of the session's app, or of the device's whole screen.
    Screenshot(sessions::ShotArgs),
    /// The session's steps that passed, as a flow.
    Steps(sessions::StepsArgs),
    /// Serves MCP over stdin and stdout, for agents such as Claude Code.
    Mcp(McpArgs),
    /// The session host itself, started by `rehearse session start`.
    #[command(hide = true)]
    SessionHost(sessions::HostArgs),
    /// A step's verb as a command: `rehearse tap e12`, `rehearse key enter`.
    #[command(external_subcommand)]
    Verb(Vec<String>),
}

#[derive(Debug, Args)]
pub struct Common {
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    pub workspace: Option<PathBuf>,
    /// Print JSON: events one per line, or the command's answer.
    #[arg(long)]
    pub json: bool,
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

#[derive(Debug, Args)]
struct McpArgs {
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// Let the agent's steps, and flows it writes in a call, start programs
    /// (`run`, `setup:`). Off by default: an app's screen can hold text written to steer an agent.
    #[arg(long)]
    allow_commands: bool,
    /// A variable for every run and session: name=value. Repeatable.
    #[arg(long = "var", value_name = "NAME=VALUE")]
    vars: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Test(a) => test(a).await,
        Command::Check(a) => check(a),
        Command::Session(c) => sessions::session(c).await,
        Command::Do(a) => sessions::do_step(a).await,
        Command::Tree(a) => sessions::tree(a).await,
        Command::Screenshot(a) => sessions::screenshot(a).await,
        Command::Steps(a) => sessions::steps(a).await,
        Command::SessionHost(a) => sessions::host(a).await,
        Command::Verb(words) => sessions::verb(words).await,
        Command::Mcp(a) => mcp(a).await,
    }
}

pub fn bad(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("{e}");
    ExitCode::from(exit::BAD_INPUT)
}

fn check(a: CheckArgs) -> ExitCode {
    let (ws, base) = match prep::load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    let files = match find::flow_files(&a.paths, &ws, &base) {
        Ok(f) => f,
        Err(e) => return bad(e),
    };
    let (flows, errors) = prep::read_flows(&files, &ws, &base);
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

async fn test(a: TestArgs) -> ExitCode {
    let (mut ws, base) = match prep::load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    if !a.include_tags.is_empty() {
        ws.include_tags = a.include_tags.clone();
    }
    if !a.exclude_tags.is_empty() {
        ws.exclude_tags = a.exclude_tags.clone();
    }
    let vars = match prep::parse_vars(&a.vars) {
        Ok(v) => v,
        Err(e) => return bad(e),
    };
    let flows = match prep::flows(&a.paths, &ws, &base) {
        Ok(f) if f.is_empty() => return bad("no flows to run"),
        Ok(f) => f,
        Err(e) => return bad(e),
    };
    let platform = match prep::platform(a.platform.as_deref(), &ws) {
        Ok(p) => p,
        Err(e) => return bad(e),
    };
    let devices = prep::devices_for(&flows).await;
    let unclear = prep::unclear(&devices, &flows, platform.as_deref());
    if !unclear.is_empty() {
        return bad(unclear.join("\n"));
    }

    let output = prep::output(a.output.as_deref(), &ws, &base);
    // A flow starts fresh: a session holding the same apps would be in its way.
    for s in rehearse_host::find(&output).await {
        sessions::stop_one(&s).await;
        eprintln!("stopped session {} first, so the flows start fresh", s.id);
    }
    let (run, dir) = match prep::run_folder(&output) {
        Ok(r) => r,
        Err(e) => return bad(e),
    };
    let engine = match prep::engine(devices).await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(exit::MACHINE);
        }
    };
    let mut sinks = match prep::result_sinks(&dir) {
        Ok(s) => s,
        Err(e) => return bad(e),
    };
    sinks.push(Box::new(console::Console::new(a.common.json)));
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

    let mut options = prep::options(ws, base, platform, vars, run);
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

async fn mcp(a: McpArgs) -> ExitCode {
    let (ws, base) = match prep::load_workspace(a.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    let vars = match prep::parse_vars(&a.vars) {
        Ok(v) => v,
        Err(e) => return bad(e),
    };
    let output = prep::output(a.output.as_deref(), &ws, &base);
    let bench = Arc::new(bench::Bench { ws, base, output, vars });
    let server = rehearse_mcp::Server::new(bench, a.allow_commands);
    let input = tokio::io::BufReader::new(tokio::io::stdin());
    match rehearse_mcp::serve(&server, input, tokio::io::stdout()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rehearse mcp: {e}");
            ExitCode::from(exit::MACHINE)
        }
    }
}
