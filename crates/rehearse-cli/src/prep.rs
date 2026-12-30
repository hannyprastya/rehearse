//! What every command that runs something builds the same way: the
//! workspace, the flows, the devices, the engine, the results folder and its
//! sinks, the run's options.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rehearse_core::{Engine, FlowSource, RunOptions};
use rehearse_flow::steps::{StepsFile, files_called};
use rehearse_flow::{Environment, Workspace};
use rehearse_ports::{Device, Sink};

/// The workspace's file: the one given, else the nearest, here or in a folder above.
pub fn workspace_file(given: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    Ok(match given {
        Some(f) => Some(if f.is_absolute() { f.to_path_buf() } else { cwd.join(f) }),
        None => cwd.ancestors().map(|d| d.join(Workspace::FILE)).find(|p| p.is_file()),
    })
}

/// The workspace, with the environments that have files of their own, and the
/// folder paths are read from. No environment is chosen yet: see [`settle`].
pub fn load_workspace(given: Option<&Path>) -> Result<(Workspace, PathBuf), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    match workspace_file(given)? {
        None => {
            let mut ws = Workspace::default();
            crate::dotenv::give_key(&mut ws, &cwd)?;
            Ok((ws, cwd))
        }
        Some(f) => {
            let ws = read_workspace(&f)?;
            let base = f.parent().map(Path::to_path_buf).unwrap_or(cwd);
            Ok((ws, base))
        }
    }
}

/// A workspace's file, and its environments' beside it.
pub fn read_workspace(file: &Path) -> Result<Workspace, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut ws = Workspace::from_yaml(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    for (name, own) in environment_files(file) {
        let text = std::fs::read_to_string(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        let e = Environment::from_yaml(&text).map_err(|e| format!("{}: {e}", own.display()))?;
        if ws.environments.insert(name.clone(), e).is_some() {
            return Err(written_twice(&name, file, &own));
        }
    }
    if let Some(dir) = file.parent() {
        crate::dotenv::give_key(&mut ws, dir)?;
    }
    Ok(ws)
}

/// Why an environment may not be in both places: a value's place would no longer be plain.
pub fn written_twice(name: &str, file: &Path, own: &Path) -> String {
    let shown = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("environment `{name}` is in both {} and {}: keep one of them", shown(file), shown(own))
}

/// The environments with a file of their own: `rehearse.stg.yaml` beside `rehearse.yaml` is `stg`.
pub fn environment_files(file: &Path) -> Vec<(String, PathBuf)> {
    let (Some(dir), Some(stem)) = (file.parent(), file.file_stem()) else { return Vec::new() };
    let stem = format!("{}.", stem.to_string_lossy());
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p != file)
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.strip_prefix(&stem)?.to_string();
            let name = name.strip_suffix(".yaml").or_else(|| name.strip_suffix(".yml"))?.to_string();
            Environment::check_name(&name).is_ok().then_some((name, p))
        })
        .collect();
    out.sort();
    out
}

/// What chooses an environment where no option does: for a CI job.
pub const ENVIRONMENT_VAR: &str = "REHEARSE_ENVIRONMENT";

/// The environment asked for: `--environment`, else `REHEARSE_ENVIRONMENT`.
pub fn asked_environment(given: Option<&str>) -> Option<String> {
    given.map(String::from).or_else(|| std::env::var(ENVIRONMENT_VAR).ok()).filter(|e| !e.is_empty())
}

/// The workspace as it is in the environment asked for, or its own default.
pub fn settle(ws: Workspace, given: Option<&str>) -> Result<Workspace, String> {
    match ws.pick_environment(asked_environment(given).as_deref())? {
        Some(name) => ws.in_environment(&name),
        None => Ok(ws),
    }
}

/// The workspace as a plan has it, when one is asked for, in the environment asked for (else the
/// plan's, else the workspace's own), with the plan's variables over the environment's.
pub fn settle_plan(ws: Workspace, plan: Option<&str>, given: Option<&str>) -> Result<Workspace, String> {
    let ws = match plan {
        Some(p) => ws.with_plan(p)?,
        None => ws,
    };
    Ok(settle(ws, given)?.with_plan_vars())
}

/// `--device`, over the plan's devices: a name given there wins over the plan's.
pub fn device_args(ws: &Workspace, given: &[String]) -> Vec<String> {
    let named = |d: &String| d.split_once('=').map(|(n, _)| n.to_string());
    let asked: Vec<String> = given.iter().filter_map(named).collect();
    let planned = ws.plan_devices().into_iter().filter(|d| named(d).is_none_or(|n| !asked.contains(&n)));
    planned.chain(given.iter().cloned()).collect()
}

/// A problem `rehearse check` finds, and where: the file it is in, relative
/// to the workspace (none for the workspace's own file), the plan it is of,
/// the line when known. Written out, it reads as `rehearse check` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file: Option<String>,
    /// The flow or steps file that called the file at fault, when the fault is the called file's.
    pub via: Option<String>,
    pub plan: Option<String>,
    pub line: Option<usize>,
    /// What is wrong, its line and column first when known.
    pub message: String,
}

impl Found {
    fn in_file(file: &str, message: String) -> Self {
        Found { file: Some(file.to_string()), via: None, plan: None, line: None, message }
    }

    fn flow_error(file: &str, e: &rehearse_flow::FlowError) -> Self {
        Found { line: e.line, ..Found::in_file(file, e.to_string()) }
    }

    fn of(message: String) -> Self {
        Found { file: None, via: None, plan: None, line: None, message }
    }

    fn of_plan(plan: &str, message: String) -> Self {
        Found { plan: Some(plan.to_string()), ..Found::of(message) }
    }
}

impl std::fmt::Display for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.file, &self.via) {
            (Some(file), Some(via)) => write!(f, "{file} (called from {via}): {}", self.message),
            (Some(file), None) => write!(f, "{file}: {}", self.message),
            (None, _) => f.write_str(&self.message),
        }
    }
}

fn texts(found: Vec<Found>) -> Vec<String> {
    found.iter().map(Found::to_string).collect()
}

/// The flow files `rehearse check` reads with nothing named: the workspace's,
/// and every plan's, which need not be among them.
pub fn every_file(ws: &Workspace, base: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = crate::find::flow_files(&[], ws, base)?;
    for p in ws.plans.keys() {
        let more = ws.clone().with_plan(p).and_then(|planned| crate::find::flow_files(&[], &planned, base));
        files.extend(more.unwrap_or_default().into_iter().filter(|f| !files.contains(f)).collect::<Vec<_>>());
    }
    Ok(files)
}

/// What `rehearse check` checks: these files, these plans, and the workspace's
/// own variables and default environment. The flows that read well, and every problem.
pub fn check_files(ws: &Workspace, base: &Path, files: &[PathBuf], plans: &[String]) -> (Vec<FlowSource>, Vec<Found>) {
    let (flows, mut found) = read_flows_found(files, ws, base);
    found.extend(ws.uneven_variables().into_iter().map(Found::of));
    for p in plans {
        found.extend(plan_problems_found(ws, p, base));
    }
    // The default there is, though none may be asked for here.
    if let Some(name) = ws.environment.as_deref() {
        found.extend(ws.pick_environment(Some(name)).err().map(Found::of));
    }
    (flows, found)
}

/// What is wrong with a plan: its flows match nothing, it names an environment there isn't, or a
/// device none of its flows has.
fn plan_problems_found(ws: &Workspace, name: &str, base: &Path) -> Vec<Found> {
    let planned = match ws.clone().with_plan(name) {
        Ok(p) => p,
        Err(e) => return vec![Found::of_plan(name, e)],
    };
    let mut out = Vec::new();
    let plan = &ws.plans[name];
    if let Some(e) = &plan.environment {
        out.extend(ws.pick_environment(Some(e)).err().map(|e| Found::of_plan(name, format!("plan `{name}`: {e}"))));
    }
    let files = match crate::find::flow_files(&[], &planned, base) {
        Ok(f) => f,
        Err(e) => {
            out.push(Found::of_plan(name, format!("plan `{name}`: {e}")));
            return out;
        }
    };
    let (flows, _) = read_flows(&files, &planned, base);
    for device in plan.devices.keys() {
        if !flows.iter().any(|f| f.flow.devices.contains_key(device)) {
            out.push(Found::of_plan(
                name,
                format!("plan `{name}`: none of its flows names a device `{device}` under `devices:`"),
            ));
        }
    }
    out
}

/// Reads every flow; returns the flows, and every error with its file.
pub fn read_flows(files: &[PathBuf], ws: &Workspace, base: &Path) -> (Vec<FlowSource>, Vec<String>) {
    let (flows, found) = read_flows_found(files, ws, base);
    (flows, texts(found))
}

fn read_flows_found(files: &[PathBuf], ws: &Workspace, base: &Path) -> (Vec<FlowSource>, Vec<Found>) {
    let mut flows = Vec::new();
    let mut errors = Vec::new();
    for f in files {
        let shown = f.strip_prefix(base).unwrap_or(f).to_string_lossy().replace('\\', "/");
        match std::fs::read_to_string(f) {
            Err(e) => errors.push(Found::in_file(&shown, e.to_string())),
            // A steps file is called by flows, not run on its own: checked, and left out.
            Ok(text) if StepsFile::is_steps_file(&text) => match StepsFile::from_yaml(&text) {
                Ok(s) => errors.extend(check_called(&files_called(&s.steps), base, &mut vec![shown.clone()])),
                Err(e) => errors.push(Found::flow_error(&shown, &e)),
            },
            Ok(text) => match read_flow_found(&shown, &text, ws, base) {
                Ok(f) => flows.push(f),
                Err(e) => errors.extend(e),
            },
        }
    }
    (flows, errors)
}

/// A flow from its text, with the steps files it calls checked; or what is wrong with it.
pub fn read_flow(shown: &str, text: &str, ws: &Workspace, base: &Path) -> Result<FlowSource, Vec<String>> {
    read_flow_found(shown, text, ws, base).map_err(texts)
}

fn read_flow_found(shown: &str, text: &str, ws: &Workspace, base: &Path) -> Result<FlowSource, Vec<Found>> {
    let flow = rehearse_flow::Flow::from_yaml_in(text, ws).map_err(|e| vec![Found::flow_error(shown, &e)])?;
    let mut called = files_called(&flow.steps);
    called.extend(files_called(&flow.teardown));
    let problems = check_called(&called, base, &mut vec![shown.to_string()]);
    if problems.is_empty() { Ok(FlowSource { file: shown.to_string(), flow }) } else { Err(problems) }
}

/// The files these flows read: themselves, and the steps files they call at any depth, each once.
/// A file that can't be read is among them all the same: saving it is a change too.
pub fn used_files(files: &[PathBuf], ws: &Workspace, base: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut todo: Vec<PathBuf> = files.to_vec();
    while let Some(f) = todo.pop() {
        if out.contains(&f) {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let called = if StepsFile::is_steps_file(&text) {
            StepsFile::from_yaml(&text).map(|s| files_called(&s.steps)).unwrap_or_default()
        } else {
            rehearse_flow::Flow::from_yaml_in(&text, ws)
                .map(|flow| files_called(&flow.steps).into_iter().chain(files_called(&flow.teardown)).collect())
                .unwrap_or_default()
        };
        out.push(f);
        todo.extend(called.into_iter().map(|c| base.join(c)));
    }
    out
}

/// The problems with the steps files a flow calls.
pub fn calls(shown: &str, flow: &rehearse_flow::Flow, base: &Path) -> Vec<String> {
    let mut called = files_called(&flow.steps);
    called.extend(files_called(&flow.teardown));
    texts(check_called(&called, base, &mut vec![shown.to_string()]))
}

/// The problems with the steps files a steps file calls.
pub fn calls_of(steps: &[rehearse_flow::Step], base: &Path) -> Vec<String> {
    texts(check_called(&files_called(steps), base, &mut vec!["these steps".to_string()]))
}

/// The problems with the steps files these steps call, at any depth: each must
/// exist and read as a steps file, and none may call itself through others.
/// A steps file that can't be read is the fault of the file that calls it, which is told.
fn check_called(files: &[String], base: &Path, chain: &mut Vec<String>) -> Vec<Found> {
    let mut errors = Vec::new();
    for f in files {
        let from = chain.last().cloned().unwrap_or_default();
        if chain.contains(f) {
            let looped = format!("steps files call each other in a loop: {} → {f}", chain.join(" → "));
            errors.push(Found::in_file(&from, looped));
            continue;
        }
        let text = match std::fs::read_to_string(base.join(f)) {
            Ok(t) => t,
            Err(e) => {
                errors.push(Found::in_file(&from, format!("calls the steps file `{f}`: {e}")));
                continue;
            }
        };
        match StepsFile::from_yaml(&text) {
            Err(e) => errors.push(Found { via: Some(from), ..Found::flow_error(f, &e) }),
            Ok(s) => {
                chain.push(f.clone());
                errors.extend(check_called(&files_called(&s.steps), base, chain));
                chain.pop();
            }
        }
    }
    errors
}

/// Flows from files or folders (the workspace's `flows` when none), read and checked.
pub fn all_flows(paths: &[PathBuf], ws: &Workspace, base: &Path) -> Result<Vec<FlowSource>, String> {
    let files = crate::find::flow_files(paths, ws, base)?;
    let (mut flows, errors) = read_flows(&files, ws, base);
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    // `order:`'s flows first, as it lists them; the rest after, as found.
    flows.sort_by_key(|f| ordered(&ws.order, &f.file));
    Ok(flows)
}

/// One flow, whatever its tags: for a session, which takes none of its steps.
pub fn one_flow(path: &Path, ws: &Workspace, base: &Path) -> Result<FlowSource, String> {
    let mut flows = all_flows(&[path.to_path_buf()], ws, base)?;
    match flows.len() {
        1 => Ok(flows.remove(0)),
        0 => Err(format!("{}: a steps file has no apps of its own: name a flow", path.display())),
        n => Err(format!("{} holds {n} flows: name one file", path.display())),
    }
}

/// Flows to run, and those their tags leave out, each with why: the
/// environment's tags, and the workspace's or the command's.
#[derive(Debug, Default)]
pub struct ToRun {
    pub flows: Vec<FlowSource>,
    pub left_out: Vec<(String, String)>,
}

impl ToRun {
    /// What was left out, by reason, a line each.
    pub fn said(&self) -> Vec<String> {
        let mut by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (file, why) in &self.left_out {
            by.entry(why).or_default().push(file);
        }
        by.into_iter()
            .map(|(why, files)| {
                let n = files.len();
                // Named while they are few: a person reads which.
                let named = if n <= 5 { format!(": {}", files.join(", ")) } else { String::new() };
                format!("{n} flow{} left out, since {why}{named}", if n == 1 { "" } else { "s" })
            })
            .collect()
    }
}

pub fn flows(paths: &[PathBuf], ws: &Workspace, base: &Path) -> Result<ToRun, String> {
    let mut out = ToRun::default();
    for f in all_flows(paths, ws, base)? {
        match ws.leaves_out(&f.flow.tags) {
            Some(why) => out.left_out.push((f.file, why)),
            None => out.flows.push(f),
        }
    }
    Ok(out)
}

/// Where a flow file comes in `order:`, by its name without `.yaml`; after all of them when it isn't listed.
pub fn ordered(order: &[String], file: &str) -> usize {
    let stem = Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    order.iter().position(|o| *o == stem).unwrap_or(order.len())
}

/// `--var name=value`, each checked.
pub fn parse_vars(given: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut vars = BTreeMap::new();
    for v in given {
        let Some((k, val)) = v.split_once('=') else { return Err(format!("--var {v}: write it as name=value")) };
        rehearse_flow::steps::check_variable_name(k).map_err(|e| format!("--var {v}: {e}"))?;
        vars.insert(k.to_string(), val.to_string());
    }
    Ok(vars)
}

/// `--platform`, else the workspace's; checked.
pub fn platform(given: Option<&str>, ws: &Workspace) -> Result<Option<String>, String> {
    let p = given.map(String::from).or_else(|| ws.platform.clone());
    if let Some(p) = p.as_deref().filter(|p| !Workspace::PLATFORMS.contains(p)) {
        return Err(format!("--platform {p}: one of {}", Workspace::PLATFORMS.join(", ")));
    }
    Ok(p)
}

/// This machine, and the Android devices attached and the iOS simulators
/// booted when a flow has a build for them (asking starts adb's server, so only then).
/// A run asked for on Android looks a few seconds for a device; any other may go elsewhere.
pub async fn devices_for(flows: &[FlowSource], platform: Option<&str>) -> Vec<Arc<dyn Device>> {
    let mut devices: Vec<Arc<dyn Device>> = vec![Arc::new(rehearse_platform_desktop::Desktop::this_machine())];
    if flows.iter().any(|f| f.flow.all_apps().values().any(|a| a.android.is_some())) {
        let found = match platform {
            Some("android") => rehearse_platform_android::AndroidDevice::awaited().await,
            _ => rehearse_platform_android::AndroidDevice::connected().await,
        };
        for d in found {
            devices.push(Arc::new(d));
        }
    }
    if flows.iter().any(|f| f.flow.all_apps().values().any(|a| a.ios.is_some())) {
        for s in rehearse_platform_ios::Simulator::booted().await {
            devices.push(Arc::new(s));
        }
    }
    if flows.iter().any(|f| f.flow.all_apps().values().any(|a| a.ios.as_ref().is_some_and(|b| b.device.is_some()))) {
        for p in rehearse_platform_ios::Iphone::wired().await {
            devices.push(Arc::new(p));
        }
    }
    if flows.iter().any(|f| f.flow.all_apps().values().any(|a| a.web.is_some())) {
        if let Some(browser) = rehearse_platform_desktop::web::find_browser() {
            devices.push(Arc::new(rehearse_platform_desktop::web::Web::new(browser)));
        }
    }
    devices
}

/// The flows that could run on more than one platform here, with none chosen: never a guess.
pub fn unclear(
    devices: &[Arc<dyn Device>],
    flows: &[FlowSource],
    platform: Option<&str>,
    serials: &BTreeMap<String, String>,
) -> Vec<String> {
    flows
        .iter()
        .filter_map(|f| match rehearse_core::place_apps(devices, &f.flow, platform, serials) {
            Err(e @ rehearse_core::Choice::Ambiguous(_)) => Some(format!("{}: {e}", f.file)),
            _ => None,
        })
        .collect()
}

pub async fn engine(devices: Vec<Arc<dyn Device>>) -> Result<Engine, String> {
    let hub = rehearse_remote::RemoteHub::bind().await.map_err(|e| e.to_string())?;
    Ok(Engine::new(hub, devices))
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

/// A folder for a run's results, new.
pub fn run_folder(root: &Path) -> Result<(String, PathBuf), String> {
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

/// The sinks that write a run's results into its folder.
pub fn result_sinks(dir: &Path) -> Result<Vec<Box<dyn Sink>>, String> {
    let jsonl = rehearse_results::JsonlSink::create(&dir.join("events.jsonl"))
        .map_err(|e| format!("can't write results in {}: {e}", dir.display()))?;
    Ok(vec![
        Box::new(jsonl),
        Box::new(rehearse_results::ArtifactSink::new(dir)),
        Box::new(rehearse_results::ReportSink::new(dir)),
    ])
}

/// What a run is asked for beside its flows: on the command line, or in Studio.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choices {
    /// Only flows with one of these tags; none: as the workspace says.
    pub include_tags: Vec<String>,
    /// No flows with any of these; none: as the workspace says.
    pub exclude_tags: Vec<String>,
    pub retries: Option<u32>,
    /// all, failures or none.
    pub screenshots: Option<String>,
    pub seed: Option<u64>,
    pub video: bool,
    pub no_ai: bool,
}

impl Choices {
    /// Into the workspace: which flows run, how often, and with which pictures.
    pub fn settle(&self, ws: &mut Workspace) -> Result<(), String> {
        if !self.include_tags.is_empty() {
            ws.tags.include = self.include_tags.clone();
        }
        if !self.exclude_tags.is_empty() {
            ws.tags.exclude = self.exclude_tags.clone();
        }
        if let Some(r) = self.retries {
            ws.retries = r;
        }
        if let Some(s) = &self.screenshots {
            ws.screenshots = match s.as_str() {
                "all" => rehearse_flow::Screenshots::All,
                "failures" => rehearse_flow::Screenshots::Failures,
                "none" => rehearse_flow::Screenshots::None,
                other => return Err(format!("--screenshots {other}: all, failures or none")),
            };
        }
        Ok(())
    }

    /// Into the run's options.
    pub fn apply(&self, options: &mut RunOptions) {
        if let Some(seed) = self.seed {
            options.seed = seed;
        }
        options.video = self.video;
        options.no_ai = self.no_ai;
    }
}

/// A run's options, with the environment variables the workspace allows.
pub fn options(
    ws: Workspace,
    base: PathBuf,
    platform: Option<String>,
    vars: BTreeMap<String, String>,
    run: String,
) -> RunOptions {
    let env = crate::dotenv::variables(&ws, &base);
    let mut options = RunOptions::new(ws, base);
    options.platform = platform;
    options.vars = vars;
    options.env = env;
    options.run_id = run;
    options
}

/// Where a workspace's results go.
pub fn output(given: Option<&Path>, ws: &Workspace, base: &Path) -> PathBuf {
    given.map(Path::to_path_buf).unwrap_or_else(|| base.join(&ws.output))
}

/// The devices kept, and which serial each name in `devices:` is.
pub type Picked = (Vec<Arc<dyn Device>>, BTreeMap<String, String>);

/// `--device name=serial`: of the Android devices and simulators attached, only those named
/// (this machine is always kept), and the one that `ANDROID_SERIAL` or `REHEARSE_SIMULATOR` names, for
/// the apps whose device is not named here. Each name must be one a flow's `devices:`
/// gives, and each serial one that is attached.
pub fn pick_devices(devices: Vec<Arc<dyn Device>>, given: &[String], flows: &[FlowSource]) -> Result<Picked, String> {
    let mut serials = Vec::new();
    let mut named = BTreeMap::new();
    for g in given {
        let Some((name, serial)) = g.split_once('=') else {
            return Err(format!("--device {g}: write it as name=serial, such as phone=emulator-5554"));
        };
        if !flows.iter().any(|f| f.flow.devices.contains_key(name)) {
            return Err(format!("device {g}: no flow names a device `{name}` under `devices:`"));
        }
        serials.push(serial.to_string());
        named.insert(name.to_string(), serial.to_string());
    }
    let attached: Vec<String> = devices.iter().filter_map(|d| d.serial().map(String::from)).collect();
    if let Some(missing) = serials.iter().find(|s| !attached.contains(s)) {
        return Err(format!(
            "--device: `{missing}` is not attached (attached: {})",
            if attached.is_empty() { "none".to_string() } else { attached.join(", ") }
        ));
    }
    let named_or_chosen =
        |d: &Arc<dyn Device>| d.serial().is_none_or(|s| serials.iter().any(|x| x == s)) || d.is_chosen() == Some(true);
    let kept = devices.into_iter().filter(named_or_chosen).collect();
    Ok((kept, named))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// What `rehearse check` takes a platform to do is what its devices say they do.
    #[test]
    fn the_steps_refused_for_a_platform_are_those_its_devices_refuse() {
        use rehearse_ports::DeviceStep as D;
        let web = rehearse_platform_desktop::web::Web::new("chrome".into());
        let android = rehearse_platform_android::AndroidDevice::new(
            rehearse_platform_android::Adb::new("adb".into()),
            "emulator-5554".into(),
        );
        let simulator = rehearse_platform_ios::Simulator::new(rehearse_platform_ios::Booted {
            udid: "A".into(),
            name: "iPhone".into(),
        });
        let here = rehearse_platform_desktop::Desktop::this_machine();
        let devices: [&dyn Device; 4] = [&here, &web, &android, &simulator];
        for (step, written) in [
            (D::Location, "location: \"52.37,4.89\""),
            (D::Location, "travel: { route: [\"52.37,4.89\", \"52.38,4.90\"], duration: 3s }"),
            (D::Orientation, "orientation: portrait"),
            (D::DarkMode, "darkMode: true"),
            (D::Window, "window: { width: 640, height: 720 }"),
            (D::AddMedia, "addMedia: a.png"),
        ] {
            let read: rehearse_flow::Step = serde_yaml_ng::from_str(written).unwrap();
            let only = read.kind.only_on().unwrap();
            for d in devices {
                assert_eq!(
                    only.contains(&d.platform()),
                    d.device_steps().contains(&step),
                    "{written} on {}",
                    d.platform()
                );
            }
        }
    }

    #[test]
    fn device_names_any_attached_whichever_the_variable_names() {
        use rehearse_ports::fake::{FakeDevice, FakeHub};
        let phone = |serial: &str, chosen: Option<bool>| -> Arc<dyn Device> {
            let d = FakeDevice::new("ios", FakeHub::new(), |_| None).with_serial(serial);
            Arc::new(if let Some(c) = chosen { d.with_chosen(c) } else { d })
        };
        let flow = "name: F\ndevices: { first: {}, second: {} }\napps:\n  a: { ios: { app: a.app, bundle: a }, device: first }\n  b: { ios: { app: b.app, bundle: b }, device: second }\nsteps:\n  - wait: 1s\n";
        let flows = [FlowSource { file: "f.yaml".into(), flow: rehearse_flow::Flow::from_yaml(flow).unwrap() }];
        let kept = |devices, given: &[&str]| {
            let given: Vec<String> = given.iter().map(ToString::to_string).collect();
            pick_devices(devices, &given, &flows)
                .map(|(d, _)| d.iter().filter_map(|d| d.serial().map(String::from)).collect::<Vec<_>>())
        };
        // The variable names A: B is attached all the same, and A stays for what names no device.
        let set = || vec![phone("A", Some(true)), phone("B", Some(false)), phone("C", Some(false))];
        assert_eq!(kept(set(), &["first=A", "second=B"]).unwrap(), ["A", "B"]);
        assert_eq!(kept(set(), &["first=B", "second=C"]).unwrap(), ["A", "B", "C"]);
        let e = kept(set(), &["first=D"]).unwrap_err();
        assert!(e.contains("`D` is not attached (attached: A, B, C)"), "{e}");
        // Not set: only those named, as ever.
        let unset = vec![phone("A", None), phone("B", None), phone("C", None)];
        assert_eq!(kept(unset, &["first=B", "second=C"]).unwrap(), ["B", "C"]);
    }

    #[test]
    fn choices_win_over_the_workspace_and_go_into_the_run() {
        let mut ws = Workspace::from_yaml("tags: { include: [all] }\nretries: 0\n").unwrap();
        let c = Choices {
            include_tags: vec!["smoke".into()],
            retries: Some(2),
            screenshots: Some("none".into()),
            seed: Some(7),
            video: true,
            no_ai: true,
            ..Choices::default()
        };
        c.settle(&mut ws).unwrap();
        assert_eq!(ws.tags.include, vec!["smoke".to_string()]);
        assert!(ws.tags.exclude.is_empty());
        assert_eq!(ws.retries, 2);
        assert_eq!(ws.screenshots, rehearse_flow::Screenshots::None);
        let mut o = RunOptions::new(ws.clone(), PathBuf::new());
        c.apply(&mut o);
        assert_eq!((o.seed, o.video, o.no_ai), (7, true, true));
        // Nothing chosen leaves the workspace as it is.
        let before = ws.clone();
        Choices::default().settle(&mut ws).unwrap();
        assert_eq!(ws, before);
        let bad = Choices { screenshots: Some("some".into()), ..Choices::default() };
        assert!(bad.settle(&mut ws).unwrap_err().contains("all, failures or none"));
    }
}
