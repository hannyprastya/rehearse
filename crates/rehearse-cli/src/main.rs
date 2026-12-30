//! `rehearse`: the composition root. The one place that knows every
//! adapter, and hands them to the core.

/// A line to standard output, as `println!`, but never a panic when the reader has gone: see [`write_out`].
macro_rules! outln {
    () => {
        $crate::write_out(format_args!(""))
    };
    ($($t:tt)*) => {
        $crate::write_out(format_args!($($t)*))
    };
}

mod bench;
mod console;
mod dotenv;
mod find;
mod guides;
mod look;
mod prep;
mod recorded;
mod sessions;
mod shards;
mod studio;
mod watching;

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
#[command(
    name = "rehearse",
    version = env!("REHEARSE_VERSION"),
    about = "Run an app through flows, and check what it shows.",
    disable_help_subcommand = true,
    disable_version_flag = true
)]
struct Cli {
    /// Print the version, and the commit it was built from
    #[arg(short = 'v', long, short_alias = 'V', action = clap::ArgAction::Version)]
    version: (),
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Runs flows, each from a fresh app start. Exits 0 when all pass, 1 when one fails,
    /// 2 for a flow or command it could not read, 3 when the machine was at fault.
    Test(TestArgs),
    /// Runs flows and writes them up as how-to guides: the steps with `say:` (or every step that
    /// touches an app, with --all-steps), each with a picture of its element ringed. A failing flow writes none.
    Guide(GuideArgs),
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
    /// Starts the app and prints its tree as it changes, while you use it: for writing a flow by hand.
    Inspect(sessions::InspectArgs),
    /// Opens Studio in the browser: the app's screen live, a click on an element for the steps that fit it,
    /// the flow beside it, and past runs. Ctrl-C ends it and puts the device back.
    Studio(studio::StudioArgs),
    /// Serves MCP over stdin and stdout, for agents such as Claude Code.
    Mcp(McpArgs),
    /// What there is to run on; `rehearse devices restore` puts back what a killed run left on a device.
    Devices(DevicesArgs),
    /// The JSON Schemas, for editors and agents: `flow` (the default), `steps`, `workspace` or `environment`.
    Schema(SchemaArgs),
    /// Help on a command; with `--json`, every command and its options, for agents.
    Help(HelpArgs),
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
    /// A plan of the workspace's (`plans:`): its flows, with its environment, platform, devices and
    /// variables. What this command line says wins over it.
    #[arg(long, value_name = "NAME", conflicts_with = "paths")]
    plan: Option<String>,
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
    /// Only flows with one of these tags.
    #[arg(long, value_delimiter = ',')]
    include_tags: Vec<String>,
    /// No flows with any of these tags.
    #[arg(long, value_delimiter = ',')]
    exclude_tags: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
    /// When to take screenshots: all, failures or none. Default: the workspace's `screenshots`.
    #[arg(long)]
    screenshots: Option<String>,
    /// Which real device a flow's named one is: `phone=emulator-5554`. Repeatable.
    #[arg(long = "device", value_name = "NAME=SERIAL")]
    devices: Vec<String>,
    /// A video of each flow, in the results (Android and Windows record).
    #[arg(long)]
    video: bool,
    /// Skips `ai:` steps, so nothing goes to a model: for a run that must replay exactly, or has no key.
    #[arg(long)]
    no_ai: bool,
    /// Run again each time a flow, a steps file, a script or a translation file is saved.
    #[arg(long)]
    watch: bool,
    /// Split the flows across this many attached Android devices, side by side; `all` runs every flow on each.
    #[arg(long, value_name = "N|all")]
    shards: Option<String>,
    /// The seed for `random.*` in scripts: the one a past run's results give makes its data again.
    #[arg(long)]
    seed: Option<u64>,
    /// How many more times a flow that failed runs, from a fresh start; one that passes then is
    /// marked flaky. Default: the workspace's `retries` (0).
    #[arg(long, value_name = "N")]
    retries: Option<u32>,
}

#[derive(Debug, Args)]
struct DevicesArgs {
    /// `restore`: put back what runs that were killed left on attached devices.
    /// `start [name]`: boot an Android emulator (the one named, else the first) and wait until it is ready.
    action: Option<String>,
    /// For `start`: the emulator (AVD) to boot.
    name: Option<String>,
    /// For `start`: make an emulator from the newest system image installed when there is none.
    #[arg(long)]
    create: bool,
    /// For `start`: no window, as on a server.
    #[arg(long)]
    headless: bool,
    /// For `start`: keep nothing, so several copies of one emulator can run side by side.
    #[arg(long)]
    read_only: bool,
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// Flow files or folders. Default: the workspace's `flows`, and every plan's.
    paths: Vec<PathBuf>,
    /// Only this plan's flows, and the plan itself.
    #[arg(long, value_name = "NAME", conflicts_with = "paths")]
    plan: Option<String>,
    /// In place of flows: a built app (an APK, an app bundle, a folder) to check carries no driver,
    /// for the build that ships. Exits 1 when it does.
    #[arg(long, value_name = "BUILD")]
    release: Option<PathBuf>,
    #[command(flatten)]
    common: Common,
}

#[derive(Debug, Args)]
struct McpArgs {
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// The environment to run in (`dev`, `stg`): one under `environments:`, or with a file of its own.
    /// Default: REHEARSE_ENVIRONMENT, else the workspace's `environment:`.
    #[arg(long, short = 'e', value_name = "NAME")]
    environment: Option<String>,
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
    // Before anything starts a program: none of them may hold this process's output open.
    rehearse_process::keep_standard_handles();
    let cli = Cli::parse();
    match cli.command {
        Command::Test(a) => test(a).await,
        Command::Guide(a) => guide(a).await,
        Command::Check(a) => check(a),
        Command::Session(c) => sessions::session(c).await,
        Command::Do(a) => sessions::do_step(a).await,
        Command::Tree(a) => sessions::tree(a).await,
        Command::Screenshot(a) => sessions::screenshot(a).await,
        Command::Steps(a) => sessions::steps(a).await,
        Command::Inspect(a) => sessions::inspect(a).await,
        Command::SessionHost(a) => sessions::host(a).await,
        Command::Verb(words) => sessions::verb(words).await,
        Command::Studio(a) => studio::studio(a).await,
        Command::Mcp(a) => mcp(a).await,
        Command::Devices(a) => devices(a).await,
        Command::Schema(a) => schema(a),
        Command::Help(a) => help(a),
    }
}

pub fn bad(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("{e}");
    ExitCode::from(exit::BAD_INPUT)
}

fn check(a: CheckArgs) -> ExitCode {
    if let Some(build) = &a.release {
        return check_release(build);
    }
    let (ws, base) = match prep::load_workspace(a.common.workspace.as_deref()) {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    let plans: Vec<String> = match &a.plan {
        Some(p) => vec![p.clone()],
        None if a.paths.is_empty() => ws.plans.keys().cloned().collect(),
        None => Vec::new(),
    };
    let found = match &a.plan {
        Some(p) => ws.clone().with_plan(p).and_then(|planned| find::flow_files(&[], &planned, &base)),
        // With nothing named, every plan's flows too: they need not be among the workspace's.
        None if a.paths.is_empty() => prep::every_file(&ws, &base),
        None => find::flow_files(&a.paths, &ws, &base),
    };
    let files = match found {
        Ok(f) => f,
        Err(e) => return bad(e),
    };
    // The same check as Studio's Check all.
    let (flows, found) = prep::check_files(&ws, &base, &files, &plans);
    let errors: Vec<String> = found.iter().map(ToString::to_string).collect();
    if a.common.json {
        let out = serde_json::json!({ "ok": errors.is_empty(), "flows": flows.iter().map(|f| &f.file).collect::<Vec<_>>(), "errors": errors });
        outln!("{out}");
    } else {
        for e in &errors {
            eprintln!("{e}");
        }
        if errors.is_empty() {
            outln!("{} flow{} checked: no problems.", flows.len(), if flows.len() == 1 { "" } else { "s" });
        }
    }
    if errors.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(exit::BAD_INPUT) }
}

/// Ctrl-C finishes the step running and puts everything back; again, quits at once. Being
/// told to end (`kill`, the terminal closed) is taken as Ctrl-C: what the run changed on its
/// devices is put back, not left running (a simulator's recording, an emulator's settings).
pub fn on_ctrl_c() -> watch::Receiver<bool> {
    let (stop, cancel) = watch::channel(false);
    tokio::spawn(async move {
        if told_to_stop().await {
            eprintln!(
                "stopping: finishing the current step and putting everything back (Ctrl-C again to quit at once)"
            );
            let _ = stop.send(true);
            if told_to_stop().await {
                std::process::exit(130);
            }
        }
    });
    cancel
}

/// Waits for Ctrl-C, or on Unix for a request to end (SIGTERM) or the terminal gone (SIGHUP).
async fn told_to_stop() -> bool {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut hup)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup())) else {
            return tokio::signal::ctrl_c().await.is_ok();
        };
        tokio::select! {
            r = tokio::signal::ctrl_c() => r.is_ok(),
            _ = term.recv() => true,
            _ = hup.recv() => true,
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await.is_ok()
    }
}

async fn test(a: TestArgs) -> ExitCode {
    PUTS_BACK.store(true, std::sync::atomic::Ordering::SeqCst);
    let cancel = on_ctrl_c();
    if !a.watch {
        return run_tests(&a, cancel, None).await;
    }
    loop {
        let code = run_tests(&a, cancel.clone(), None).await;
        if *cancel.borrow() {
            return code;
        }
        outln!("\nwatching the flows for changes (Ctrl-C to stop)");
        if !watching::changed(&a.paths, a.common.workspace.as_deref(), cancel.clone()).await {
            return code;
        }
        outln!("\na flow changed: running again");
    }
}

/// One run of `rehearse test`: the flows on this machine's devices, or split
/// across Android devices with `--shards`.
async fn run_tests(a: &TestArgs, cancel: watch::Receiver<bool>, guide: Option<&GuideRun>) -> ExitCode {
    let loaded = prep::load_workspace(a.common.workspace.as_deref())
        .and_then(|(ws, base)| Ok((prep::settle_plan(ws, a.plan.as_deref(), a.environment.as_deref())?, base)));
    let (mut ws, base) = match loaded {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    let choices = prep::Choices {
        include_tags: a.include_tags.clone(),
        exclude_tags: a.exclude_tags.clone(),
        retries: a.retries,
        screenshots: a.screenshots.clone(),
        seed: a.seed,
        video: a.video,
        no_ai: a.no_ai,
    };
    if let Err(e) = choices.settle(&mut ws) {
        return bad(e);
    }
    let vars = match prep::parse_vars(&a.vars) {
        Ok(v) => v,
        Err(e) => return bad(e),
    };
    let mut flows = match prep::flows(&a.paths, &ws, &base) {
        Ok(f) => {
            for line in f.said() {
                eprintln!("{line}");
            }
            if f.flows.is_empty() {
                return bad("no flows to run");
            }
            f.flows
        }
        Err(e) => return bad(e),
    };
    let platform = match prep::platform(a.platform.as_deref(), &ws) {
        Ok(p) => p,
        Err(e) => return bad(e),
    };
    if let Some(g) = guide.filter(|g| g.kind == guides::Kind::Video) {
        match guides::Looks::of(&mut flows, &g.asked, &ws, &base, &base.join(&g.folder)) {
            Ok(looks) => drop(g.looks.set(looks)),
            Err(e) => return bad(e),
        }
    }
    let output = prep::output(a.output.as_deref(), &ws, &base);
    let device_args = prep::device_args(&ws, &a.devices);
    // A flow starts fresh: a session holding the same apps would be in its way.
    for s in rehearse_host::find_for(&output, &base).await {
        sessions::stop_one(&s).await;
        eprintln!("stopped session {} first, so the flows start fresh", s.id);
    }
    let (run, dir) = match prep::run_folder(&output) {
        Ok(r) => r,
        Err(e) => return bad(e),
    };
    let mut options = prep::options(ws, base, platform, vars, run);
    choices.apply(&mut options);
    options.cancel = Some(cancel);
    if let Some(g) = guide {
        options.guide = Some(g.options);
        options.locale = g.locale.clone();
    }

    if let Some(s) = &a.shards {
        if guide.is_some() {
            return bad("a guide is written from one device: leave out --shards");
        }
        return sharded(a, s, flows, options, &dir).await;
    }

    let mut devices = prep::devices_for(&flows, options.platform.as_deref()).await;
    let mut named = std::collections::BTreeMap::new();
    if !device_args.is_empty() {
        match prep::pick_devices(devices, &device_args, &flows) {
            Ok((d, n)) => (devices, named) = (d, n),
            Err(e) => return bad(e),
        }
    }
    let unclear = prep::unclear(&devices, &flows, options.platform.as_deref(), &named);
    if !unclear.is_empty() {
        return bad(unclear.join("\n"));
    }
    options.devices = named;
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
    if let Some(g) = guide {
        sinks.push(Box::new(rehearse_results::GuideSink::new(&options.base.join(&g.folder), g.kind.pages())));
    }
    sinks.push(Box::new(console::Console::new(a.common.json)));
    let mut bus = Bus::new(sinks);
    let summary = engine.run_flows(&flows, &options, &mut bus).await;
    let faults = bus.finish();
    for e in &faults {
        eprintln!("writing results: {e}");
    }
    if !a.common.json {
        outln!("Results: {}", dir.join("report.html").display());
    }
    // The guide is what a guide run is for: one that could not be written is no success.
    match summary.exit_code() {
        0 if guide.is_some() && !faults.is_empty() => ExitCode::from(exit::MACHINE),
        code => ExitCode::from(code as u8),
    }
}

/// `--shards N`: the flows dealt across N attached Android devices, a share
/// each, side by side; `--shards all`: every flow on each device. Each
/// shard's results go to `shard-<n>/` in the run's folder, and its lines are
/// marked `[n]`. The exit code is the worst shard's.
async fn sharded(
    a: &TestArgs,
    how: &str,
    flows: Vec<rehearse_core::FlowSource>,
    options: rehearse_core::RunOptions,
    dir: &std::path::Path,
) -> ExitCode {
    let phones: Vec<Arc<dyn rehearse_ports::Device>> = rehearse_platform_android::AndroidDevice::connected()
        .await
        .into_iter()
        .map(|d| Arc::new(d) as Arc<dyn rehearse_ports::Device>)
        .collect();
    let plan = match shards::plan(how, flows, phones.len()) {
        Ok(p) => p,
        Err(e) => return bad(e),
    };
    let mut running = tokio::task::JoinSet::new();
    for (i, (share, phone)) in plan.into_iter().zip(phones).enumerate() {
        let n = i + 1;
        let shard_dir = dir.join(format!("shard-{n}"));
        let mut opts = options.clone();
        opts.shard = Some(n);
        opts.platform = Some("android".into());
        let json = a.common.json;
        running.spawn(async move {
            let engine = match prep::engine(vec![phone]).await {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("[{n}] {e}");
                    return exit::MACHINE as i32;
                }
            };
            let made = std::fs::create_dir_all(&shard_dir);
            let mut sinks = match made.map_err(|e| e.to_string()).and_then(|()| prep::result_sinks(&shard_dir)) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("[{n}] {e}");
                    return exit::BAD_INPUT as i32;
                }
            };
            sinks.push(Box::new(console::Console::for_shard(json, n)));
            let mut bus = Bus::new(sinks);
            let summary = engine.run_flows(&share, &opts, &mut bus).await;
            for e in bus.finish() {
                eprintln!("[{n}] writing results: {e}");
            }
            summary.exit_code()
        });
    }
    let mut worst = 0;
    while let Some(done) = running.join_next().await {
        worst = worst.max(done.unwrap_or(exit::MACHINE as i32));
    }
    if !a.common.json {
        outln!("Results: {}", dir.display());
    }
    ExitCode::from(worst as u8)
}

async fn mcp(a: McpArgs) -> ExitCode {
    let loaded = prep::load_workspace(a.workspace.as_deref())
        .and_then(|(ws, base)| Ok((prep::settle(ws, a.environment.as_deref())?, base)));
    let (ws, base) = match loaded {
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

async fn devices(a: DevicesArgs) -> ExitCode {
    match a.action.as_deref() {
        Some("restore") => {
            if let Some(line) = rehearse_platform_desktop::restore_left() {
                outln!("{line}");
            }
            for line in rehearse_platform_ios::restore_left().await {
                outln!("{line}");
            }
            for line in rehearse_platform_android::restore_left().await {
                outln!("{line}");
            }
            ExitCode::SUCCESS
        }
        Some("start") => {
            // One log each: an emulator already running keeps its own open.
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let log = std::env::temp_dir().join(format!("rehearse-emulator-{stamp}.log"));
            eprintln!("starting the emulator: this takes a minute or two");
            match rehearse_platform_android::emulator::start(a.name.as_deref(), a.create, a.headless, a.read_only, &log)
                .await
            {
                Ok(serial) => {
                    outln!("{serial}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(exit::MACHINE)
                }
            }
        }
        Some(other) => bad(format!("`rehearse devices {other}`: `start` or `restore`")),
        None => {
            outln!("{}  this machine", std::env::consts::OS);
            for d in rehearse_platform_android::AndroidDevice::connected().await {
                outln!("android  {}", d.serial());
            }
            for s in rehearse_platform_ios::Simulator::booted().await {
                outln!("ios  {}  {}", s.udid(), s.name());
            }
            for p in rehearse_platform_ios::Iphone::wired().await {
                outln!("ios  {}  {} (a real iPhone, on the cable)", p.udid(), p.name());
            }
            for (serial, lines, _) in rehearse_platform_android::pending(&rehearse_platform_android::state_dir()) {
                outln!(
                    "note: a run that was killed left {} change{} on {serial}: `rehearse devices restore` puts {} back",
                    lines.len(),
                    if lines.len() == 1 { "" } else { "s" },
                    if lines.len() == 1 { "it" } else { "them" }
                );
            }
            ExitCode::SUCCESS
        }
    }
}

/// What only the Dart driver's code holds: a build that carries it has this in its compiled Dart.
const DRIVER_MARK: &[u8] = b"REHEARSE_TOKEN";

fn check_release(build: &std::path::Path) -> ExitCode {
    let mut files = Vec::new();
    let mut stack = vec![build.to_path_buf()];
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            match std::fs::read_dir(&p) {
                Ok(d) => stack.extend(d.flatten().map(|e| e.path())),
                Err(e) => return bad(format!("{}: {e}", p.display())),
            }
        } else if p.is_file() {
            files.push(p);
        } else {
            return bad(format!("{}: no such file or folder", p.display()));
        }
    }
    let mut carrying = Vec::new();
    for f in &files {
        match std::fs::read(f) {
            Ok(bytes) if bytes.windows(DRIVER_MARK.len()).any(|w| w == DRIVER_MARK) => {
                carrying.push(f.display().to_string())
            }
            Ok(_) => {}
            Err(e) => return bad(format!("{}: {e}", f.display())),
        }
    }
    if carrying.is_empty() {
        outln!("{}: no driver in {} file{}.", build.display(), files.len(), if files.len() == 1 { "" } else { "s" });
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "{} carries rehearse_driver, which must never ship: build it from lib/main.dart, not lib/main_rehearse.dart.\nFound in: {}",
            build.display(),
            carrying.join(", ")
        );
        ExitCode::from(exit::FAILED)
    }
}

#[derive(Debug, Args)]
struct SchemaArgs {
    /// flow, steps or workspace.
    which: Option<String>,
}

#[derive(Debug, Args)]
struct HelpArgs {
    /// The command to explain.
    command: Vec<String>,
    /// Every command and its options, as JSON.
    #[arg(long)]
    json: bool,
}

fn schema(a: SchemaArgs) -> ExitCode {
    let s = match a.which.as_deref().unwrap_or("flow") {
        "flow" => rehearse_flow::schema::flow(),
        "steps" => rehearse_flow::schema::steps_file(),
        "workspace" => rehearse_flow::schema::workspace(),
        "environment" => rehearse_flow::schema::environment(),
        other => return bad(format!("`rehearse schema {other}`: flow, steps, workspace or environment")),
    };
    out(&serde_json::to_string_pretty(&s).unwrap_or_default());
    ExitCode::SUCCESS
}

/// Long output, written so that a reader that stops early (`| head`) ends it quietly.
pub fn out(text: &str) {
    write_out(format_args!("{text}"));
}

/// Whether a run is under way that has devices and apps to put back: it goes on when its
/// output's reader has gone, rather than end before it has put them back.
pub(crate) static PUTS_BACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What `rehearse` writes to standard output, a line at a time. A reader that stops early
/// (`| head`) closes it: a command that only reads or asks then ends there, quietly, as a
/// program a closed pipe stops does (141), not with a panic; a run (`test`, `guide`) goes on,
/// what it would print dropped, so that it still puts back what it changed.
pub fn write_out(line: std::fmt::Arguments) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let written = o.write_fmt(format_args!("{line}\n")).and_then(|()| o.flush());
    if let Err(e) = written {
        if e.kind() == std::io::ErrorKind::BrokenPipe && !PUTS_BACK.load(std::sync::atomic::Ordering::SeqCst) {
            std::process::exit(141);
        }
    }
}

/// A command and its options as JSON, from the same definitions the parser uses.
fn command_json(c: &clap::Command) -> serde_json::Value {
    let args: Vec<serde_json::Value> = c
        .get_arguments()
        .filter(|a| !a.is_hide_set() && a.get_id() != "help" && a.get_id() != "version")
        .map(|a| {
            serde_json::json!({
                "name": a.get_id().as_str(),
                "long": a.get_long(),
                "short": a.get_short().map(String::from),
                "positional": a.is_positional(),
                "repeatable": matches!(a.get_action(), clap::ArgAction::Append),
                "flag": matches!(a.get_action(), clap::ArgAction::SetTrue),
                "help": a.get_help().map(|h| h.to_string()),
            })
        })
        .collect();
    let subs: Vec<serde_json::Value> = c.get_subcommands().filter(|s| !s.is_hide_set()).map(command_json).collect();
    serde_json::json!({
        "name": c.get_name(),
        "about": c.get_about().map(|a| a.to_string()),
        "arguments": args,
        "commands": subs,
    })
}

fn help(a: HelpArgs) -> ExitCode {
    use clap::CommandFactory;
    let mut root = Cli::command();
    if a.json {
        out(&serde_json::to_string_pretty(&command_json(&root)).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    let mut c = &mut root;
    for name in &a.command {
        match c.find_subcommand_mut(name) {
            Some(s) => c = s,
            None => return bad(format!("`{name}` is not a command: `rehearse help` lists them")),
        }
    }
    let _ = c.print_long_help();
    ExitCode::SUCCESS
}

#[derive(Debug, Args)]
struct GuideArgs {
    #[command(flatten)]
    test: TestArgs,
    /// Every step that touches an app, in words made from the step, not only those with `say:`.
    #[arg(long)]
    all_steps: bool,
    /// Each picture cut to the area around the element the step touches.
    #[arg(long)]
    crop: bool,
    /// The apps' language: set on Android 13 and later and on iOS; `${rehearse.locale}` for a desktop app's `args:`.
    #[arg(long)]
    locale: Option<String>,
    /// md (the default), html, video (an animated page that plays, and `guide.mp4` rendered from it), or
    /// pdf (the html page, and `index.pdf` printed from it).
    #[arg(long, default_value = "md")]
    format: String,
    /// Where the guides go, from the workspace's folder.
    #[arg(long, default_value = "guides")]
    guides: PathBuf,
    /// A video's design, over the flows' own: guide, promo, or a folder of the workspace with a style.css.
    #[arg(long)]
    style: Option<String>,
    /// A video without its voice: nothing is sent to be spoken.
    #[arg(long)]
    no_voice: bool,
    /// Draws the video guides in this folder again, no app run: the look, the voice and the music as the
    /// flows' `guide:` has them now, the steps, words and pictures as they were.
    #[arg(long, value_name = "FOLDER", conflicts_with_all = ["paths", "all_steps", "crop", "locale"])]
    render: Option<PathBuf>,
}

/// What a guide run adds to a run.
#[derive(Debug)]
struct GuideRun {
    options: rehearse_core::GuideOptions,
    locale: Option<String>,
    kind: guides::Kind,
    folder: PathBuf,
    asked: guides::Asked,
    /// How the videos look, once the flows are read: what the end of the run draws them by.
    looks: std::sync::OnceLock<guides::Looks>,
}

/// A line of what a guide run makes: one that went wrong on standard error.
fn said(line: String, problem: bool) {
    if problem { eprintln!("{line}") } else { outln!("{line}") }
}

/// `rehearse guide --render`: the videos drawn again. Fails when one is not made.
async fn render_again(a: &GuideArgs, folder: &std::path::Path, asked: &guides::Asked) -> ExitCode {
    let loaded = prep::load_workspace(a.test.common.workspace.as_deref()).and_then(|(ws, base)| {
        Ok((prep::settle_plan(ws, a.test.plan.as_deref(), a.test.environment.as_deref())?, base))
    });
    let (ws, base) = match loaded {
        Ok(w) => w,
        Err(e) => return bad(e),
    };
    match guides::render(folder, asked, &ws, &base, &base.join(&a.guides), &mut said).await {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(exit::FAILED),
        Err(e) => bad(e),
    }
}

async fn guide(a: GuideArgs) -> ExitCode {
    PUTS_BACK.store(true, std::sync::atomic::Ordering::SeqCst);
    let kind = match guides::Kind::parse(&a.format) {
        Ok(k) => k,
        Err(e) => return bad(e),
    };
    if a.test.watch {
        return bad("a guide is written once: leave out --watch");
    }
    let asked = guides::Asked { style: a.style.clone(), no_voice: a.no_voice };
    if let Some(folder) = &a.render {
        return render_again(&a, folder, &asked).await;
    }
    if kind != guides::Kind::Video && (asked.style.is_some() || asked.no_voice) {
        return bad("--style and --no-voice are for a video: add --format video");
    }
    let run = GuideRun {
        options: rehearse_core::GuideOptions {
            all_steps: a.all_steps,
            crop: a.crop,
            video: kind == guides::Kind::Video,
        },
        locale: a.locale.clone(),
        kind,
        folder: a.guides.clone(),
        asked,
        looks: std::sync::OnceLock::new(),
    };
    let started = std::time::SystemTime::now();
    let code = run_tests(&a.test, on_ctrl_c(), Some(&run)).await;
    // The pages this run wrote.
    let root = prep::load_workspace(a.test.common.workspace.as_deref()).map(|(_, base)| base.join(&a.guides));
    if let Ok(root) = root {
        let looks = run.looks.get().cloned().unwrap_or_default();
        let made = guides::finish(&root, started, kind, &looks, &mut said).await;
        if made.failed {
            return ExitCode::from(exit::FAILED);
        }
        if made.files.is_empty() && !a.test.common.json {
            outln!("No guide written: a flow writes one when it passes and has steps with `say:` (or use --all-steps)");
        }
    }
    code
}
