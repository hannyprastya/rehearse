//! `rehearse studio`: the workspace's files, devices and past runs handed to
//! Studio's server, and its page opened in the browser.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use clap::Args;
use rehearse_core::Bus;
use rehearse_flow::steps::StepsFile;
use rehearse_flow::{AiSpec, Environment, Flow, Step, Workspace};
use rehearse_host::studio::{
    Bench, Choice, Choices, Devices, Environments, FinishedGuide, Found, LookAsked, Looked, Opened, PlanChoice,
    Problem, Ran, Server, StartOptions, ToRun,
};
use rehearse_ports::Sink;
use rehearse_ports::events::Failure;
use rehearse_protocol::ErrorCode;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::look::{Draft, finished};
use crate::{bad, exit, find, guides, prep};

#[derive(Debug, Args)]
pub struct StudioArgs {
    /// A flow to open, and start the apps of. Default: choose one in the page.
    flow: Option<PathBuf>,
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    workspace: Option<PathBuf>,
    /// The environment to open in (`dev`, `stg`); the page can switch. Default: REHEARSE_ENVIRONMENT,
    /// else the workspace's `environment:`.
    #[arg(long, short = 'e', value_name = "NAME")]
    environment: Option<String>,
    /// windows, macos, linux, android, ios or web.
    #[arg(long)]
    platform: Option<String>,
    /// A variable for every session: name=value. Repeatable.
    #[arg(long = "var", value_name = "NAME=VALUE")]
    vars: Vec<String>,
    /// Where results go. Default: the workspace's `output`.
    #[arg(long)]
    output: Option<PathBuf>,
    /// Print the link, and open no browser.
    #[arg(long)]
    no_open: bool,
}

/// How many past runs Studio looks back over.
const RUNS: usize = 100;

#[derive(Debug)]
struct Desk {
    /// The workspace's file, there or not yet.
    file: PathBuf,
    base: PathBuf,
    /// The workspace as last read without fault: its files may be edited while Studio runs, in it or not.
    read: Mutex<Workspace>,
    /// The environment sessions start in, once one is chosen.
    environment: Mutex<Option<String>>,
    /// `--output` and `--platform`, which win over the workspace's.
    output: Option<PathBuf>,
    platform: Option<String>,
    vars: BTreeMap<String, String>,
    /// Secrets typed in the page, by their variables' names: here and nowhere on the disk.
    kept: Mutex<BTreeMap<String, String>>,
    /// The guide's page last drawn for the page to show, and how many there were.
    draft: Mutex<(usize, Option<Draft>)>,
}

/// A flow file's place, from its path in the workspace: a `.yaml` inside its
/// folder, whatever links lie between, and not the workspace file itself.
fn flow_file(base: &Path, path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    let plain = !path.contains([':', '\\']) && p.components().all(|c| matches!(c, Component::Normal(_)));
    let yaml = p.extension().is_some_and(|e| e == "yaml" || e == "yml");
    let skipped = p.components().any(|c| {
        let name = c.as_os_str().to_string_lossy();
        name.starts_with('.') || find::SKIP.contains(&name.as_ref())
    });
    if !plain || !yaml || skipped || p.file_name().is_some_and(|n| find::is_workspace_name(&n.to_string_lossy())) {
        return Err(format!("`{path}` can't be a flow's file: it is a .yaml in the workspace's folder"));
    }
    let file = base.join(p);
    // The nearest part that is there at all, with its links followed, must still be
    // inside. A link that leads nowhere yet is there: writing through it would make a file where it points.
    let real = |p: &Path| p.ancestors().find(|a| a.symlink_metadata().is_ok()).and_then(|a| a.canonicalize().ok());
    match (base.canonicalize(), real(&file)) {
        (Ok(base), Some(at)) if at.starts_with(&base) => Ok(file),
        _ => Err(format!("`{path}` leads out of the workspace")),
    }
}

/// A flow's text with a step that does nothing when it has none yet: a session takes none of them.
/// `None` for any other text, which is to be read as it is, so that errors keep their lines.
fn startable(text: &str) -> Option<String> {
    let Ok(serde_yaml_ng::Value::Mapping(mut m)) = serde_yaml_ng::from_str(text) else { return None };
    let empty = match m.get("steps") {
        None | Some(serde_yaml_ng::Value::Null) => true,
        Some(serde_yaml_ng::Value::Sequence(s)) => s.is_empty(),
        _ => false,
    };
    if !empty {
        return None;
    }
    m.insert("steps".into(), serde_yaml_ng::from_str("[{ wait: 1ms }]").ok()?);
    serde_yaml_ng::to_string(&m).ok()
}

/// Which of a flow's steps can't be read, when that is what is wrong with it.
/// Lines typed in the page, as the command line would take them: trimmed, the blank ones left out.
fn lines(given: &[String]) -> Vec<String> {
    given.iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

fn bad_step(text: &str) -> Option<usize> {
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).ok()?;
    v.get("steps")?.as_sequence()?.iter().position(|s| serde_yaml_ng::from_value::<Step>(s.clone()).is_err())
}

impl Desk {
    /// The workspace as its files say now, in no environment yet, or what is wrong with one of them.
    fn written(&self) -> Result<Workspace, String> {
        let ws = if self.file.exists() { prep::read_workspace(&self.file)? } else { Workspace::default() };
        *lock(&self.read) = ws.clone();
        Ok(ws)
    }

    /// The workspace in the environment chosen: what a session runs by.
    fn now(&self) -> Result<Workspace, String> {
        let ws = self.written()?;
        match ws.pick_environment(lock(&self.environment).as_deref())? {
            Some(name) => ws.in_environment(&name),
            None => Ok(ws),
        }
    }

    /// The workspace as a plan has it: in the plan's environment, else the one chosen here.
    fn planned(&self, plan: &str) -> Result<Workspace, String> {
        let ws = self.written()?.with_plan(plan)?;
        let asked = ws.plans[plan].environment.clone().or_else(|| lock(&self.environment).clone());
        let ws = match ws.pick_environment(asked.as_deref())? {
            Some(name) => ws.in_environment(&name)?,
            None => ws,
        };
        Ok(ws.with_plan_vars())
    }

    /// The workspace, as it last was without fault: what is only shown goes on while a file is half edited.
    fn ws(&self) -> Workspace {
        self.now().unwrap_or_else(|_| lock(&self.read).clone())
    }

    /// Where a file the workspace is written in is, by its name: its own, or one an environment can have.
    fn workspace_path(&self, name: &str) -> Result<(PathBuf, Option<String>), String> {
        if name == file_name(&self.file) {
            return Ok((self.file.clone(), None));
        }
        let stem = self.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let environment = name
            .strip_prefix(&format!("{stem}."))
            .and_then(|r| r.strip_suffix(".yaml").or_else(|| r.strip_suffix(".yml")))
            .ok_or_else(|| format!("`{name}` is no file of the workspace's: an environment's is {stem}.<name>.yaml"))?;
        Environment::check_name(environment)?;
        Ok((self.file.with_file_name(name), Some(environment.to_string())))
    }

    /// What is wrong with a text for one of the workspace's files, beside the others as they are.
    fn faults(&self, name: &str, text: &str) -> Vec<Problem> {
        let problem = |e: rehearse_flow::FlowError| vec![Problem { line: e.line, step: None, message: e.message }];
        let twice = |name: &str, own: &Path| {
            vec![Problem { line: None, step: None, message: prep::written_twice(name, &self.file, own) }]
        };
        match self.workspace_path(name) {
            Err(message) => vec![Problem { line: None, step: None, message }],
            Ok((_, None)) => match Workspace::from_yaml(text) {
                Err(e) => problem(e),
                Ok(ws) => prep::environment_files(&self.file)
                    .iter()
                    .find(|(n, _)| ws.environments.contains_key(n))
                    .map(|(n, own)| twice(n, own))
                    .unwrap_or_default(),
            },
            Ok((own, Some(environment))) => match Environment::from_yaml(text) {
                Err(e) => problem(e),
                Ok(_) => {
                    let main = std::fs::read_to_string(&self.file).ok().and_then(|t| Workspace::from_yaml(&t).ok());
                    match main.is_some_and(|w| w.environments.contains_key(&environment)) {
                        true => twice(&environment, &own),
                        false => Vec::new(),
                    }
                }
            },
        }
    }

    /// The workspace's YAML files that are steps files, or that are not.
    fn files(&self, steps: bool) -> Vec<String> {
        find::flow_files(&[], &self.ws(), &self.base)
            .unwrap_or_default()
            .iter()
            .filter(|f| std::fs::read_to_string(f).is_ok_and(|t| StepsFile::is_steps_file(&t) == steps))
            .map(|f| f.strip_prefix(&self.base).unwrap_or(f).to_string_lossy().replace('\\', "/"))
            .collect()
    }

    /// What a session or a run goes by: `--var`, and the secrets typed here, which are masked.
    /// The run's options; `asked`, the variables given for this run alone, win over the rest.
    fn options(
        &self,
        mut ws: Workspace,
        platform: Option<String>,
        run: String,
        asked: BTreeMap<String, String>,
    ) -> rehearse_core::RunOptions {
        let kept = lock(&self.kept).clone();
        for name in kept.keys().filter(|n| !self.vars.contains_key(*n) && !asked.contains_key(*n)) {
            if !ws.secrets.contains(name) {
                ws.secrets.push(name.clone());
            }
        }
        // `--var` was asked for by name, so it wins; and one given for this run over that.
        let mut vars = kept;
        vars.extend(self.vars.clone());
        vars.extend(asked);
        prep::options(ws, self.base.clone(), platform, vars, run)
    }

    fn output(&self) -> PathBuf {
        prep::output(self.output.as_deref(), &self.ws(), &self.base)
    }

    /// Where guides go, as `rehearse guide` puts them.
    fn guides(&self) -> PathBuf {
        self.base.join("guides")
    }

    /// A past run's folder.
    fn run_folder(&self, run: &str) -> Option<PathBuf> {
        within(&self.output(), run).filter(|p| p.is_dir())
    }

    /// A finished video guide's folder, by its path in the guides folder.
    fn guide(&self, path: &str) -> Result<PathBuf, String> {
        let root = self.guides();
        let there = within(&root, path).is_some_and(|p| p.join("storyboard.json").is_file());
        // As it is written, and not as Windows spells it out: what is drawn there is told of by its path.
        there.then(|| root.join(path)).ok_or_else(|| format!("{path}: no video guide there"))
    }

    /// What `show` may open: a past run's folder, a file it wrote, or a guide's, of the kinds in SHOWN.
    fn showable(&self, run: Option<&str>, path: &str) -> Result<PathBuf, String> {
        let place = match run {
            Some(r) if path.is_empty() => self.run_folder(r),
            Some(r) => self.result(r, path),
            None => within(&self.guides(), path).filter(|p| p.is_file()),
        };
        let place = place.ok_or_else(|| format!("{path}: no such file"))?;
        let kind = place.extension().and_then(|e| e.to_str()).unwrap_or_default();
        if !place.is_dir() && !SHOWN.contains(&kind) {
            return Err(format!("{path}: only a report, a guide, a video or a PDF opens from here"));
        }
        Ok(place)
    }

    /// The page's choices, as the command line's: the seed a past run had, when that is asked for.
    fn picked(&self, c: &Choices) -> Result<prep::Choices, String> {
        let seed = match (&c.seed, &c.seed_of) {
            (Some(s), _) if !s.trim().is_empty() => {
                Some(s.trim().parse::<u64>().map_err(|_| format!("seed {s}: a whole number"))?)
            }
            (_, Some(run)) => {
                Some(rehearse_results::past_run(&self.output(), run).map(|d| d.seed).ok_or(format!("no run {run}"))?)
            }
            _ => None,
        };
        let tags = |t: &[String]| t.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        Ok(prep::Choices {
            include_tags: tags(&c.include_tags),
            exclude_tags: tags(&c.exclude_tags),
            retries: c.retries,
            screenshots: c.screenshots.clone(),
            seed,
            video: c.video,
            no_ai: c.no_ai,
        })
    }

    /// A file under the results folder, links followed, and nothing outside it.
    fn result(&self, run: &str, path: &str) -> Option<PathBuf> {
        let output = self.output();
        let dir = rehearse_results::safe_relative(&output, run)?;
        let file = rehearse_results::safe_relative(&dir, path)?.canonicalize().ok()?;
        (file.is_file() && file.starts_with(output.canonicalize().ok()?)).then_some(file)
    }
}

#[async_trait]
impl Bench for Desk {
    fn flows(&self) -> Vec<String> {
        // A steps file is called by flows, and has no apps to start.
        self.files(false)
    }

    fn shared(&self) -> Vec<String> {
        self.files(true)
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let (old, new) = (flow_file(&self.base, from)?, flow_file(&self.base, to)?);
        if new.exists() {
            return Err(format!("{to} exists already"));
        }
        if let Some(dir) = new.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{to}: {e}"))?;
        }
        std::fs::rename(old, new).map_err(|e| format!("{from}: {e}"))
    }

    fn delete(&self, path: &str) -> Result<(), String> {
        std::fs::remove_file(flow_file(&self.base, path)?).map_err(|e| format!("{path}: {e}"))
    }

    fn keep(&self, name: &str, value: &str) {
        lock(&self.kept).insert(name.to_string(), value.to_string());
    }

    async fn run(
        &self,
        what: &ToRun,
        choices: &Choices,
        feed: Box<dyn Sink>,
        cancel: watch::Receiver<bool>,
    ) -> Result<Ran, String> {
        let picked = self.picked(choices)?;
        let guide = match &choices.guide {
            Some(g) => Some((guides::Kind::parse(&g.format)?, g)),
            None => None,
        };
        let (mut ws, files) = match what {
            ToRun::Flows(paths) => {
                (self.now()?, paths.iter().map(|p| flow_file(&self.base, p)).collect::<Result<Vec<_>, _>>()?)
            }
            // Its own flows, which the workspace's `flows` need not hold.
            ToRun::Plan(plan) => {
                let ws = self.planned(plan)?;
                let files = find::flow_files(&[], &ws, &self.base)?;
                (ws, files)
            }
        };
        picked.settle(&mut ws)?;
        // What was chosen for this run wins over the plan and Studio's own, as on the command line.
        let asked_vars = prep::parse_vars(&lines(&choices.vars))?;
        let asked_platform = choices.platform.as_deref().map(str::trim).filter(|p| !p.is_empty());
        let platform = prep::platform(asked_platform.or(self.platform.as_deref()), &ws)?;
        let mut found = prep::flows(&files, &ws, &self.base)?;
        let left_out = found.said();
        let guides_root = self.guides();
        let looks = match guide {
            Some((guides::Kind::Video, _)) => {
                guides::Looks::of(&mut found.flows, &guides::Asked::default(), &ws, &self.base, &guides_root)?
            }
            _ => guides::Looks::default(),
        };
        if found.flows.is_empty() {
            return Err(std::iter::once("no flows to run".to_string()).chain(left_out).collect::<Vec<_>>().join("\n"));
        }
        let mut devices = prep::devices_for(&found.flows, platform.as_deref()).await;
        let mut named = BTreeMap::new();
        let asked_devices = prep::device_args(&ws, &lines(&choices.devices));
        if !asked_devices.is_empty() {
            (devices, named) = prep::pick_devices(devices, &asked_devices, &found.flows)?;
        }
        let unclear = prep::unclear(&devices, &found.flows, platform.as_deref(), &named);
        if !unclear.is_empty() {
            return Err(unclear.join("\n"));
        }
        let engine = prep::engine(devices).await?;
        let (run, results) = prep::run_folder(&self.output())?;
        let mut sinks = prep::result_sinks(&results)?;
        if let Some((kind, _)) = guide {
            sinks.push(Box::new(rehearse_results::GuideSink::new(&guides_root, kind.pages())));
        }
        sinks.push(feed);
        let mut options = self.options(ws, platform, run.clone(), asked_vars);
        picked.apply(&mut options);
        if let Some((kind, g)) = guide {
            options.guide = Some(rehearse_core::GuideOptions {
                all_steps: g.all_steps,
                crop: g.crop,
                video: kind == guides::Kind::Video,
            });
            options.locale = g.locale.clone().filter(|l| !l.is_empty());
        }
        options.cancel = Some(cancel);
        options.devices = named;
        let started = std::time::SystemTime::now();
        let mut bus = Bus::new(sinks);
        let summary = engine.run_flows(&found.flows, &options, &mut bus).await;
        let faults = bus.finish();
        if !faults.is_empty() {
            return Err(format!("writing the results: {}", faults.join("; ")));
        }
        let (mut made, mut said) = (Vec::new(), Vec::new());
        if let Some((kind, _)) = guide {
            made = guides::finish(&guides_root, started, kind, &looks, &mut |line, _| said.push(line)).await.files;
            if made.is_empty() {
                said.push(
                    "No guide written: a flow writes one when it passes and has steps with `say:` (or choose all steps)"
                        .into(),
                );
            }
        }
        let guides = made
            .iter()
            .filter_map(|p| p.strip_prefix(&guides_root).ok())
            .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
            .collect();
        Ok(Ran {
            run,
            passed: summary.passed(),
            failed: summary.failed(),
            flaky: summary.flaky.len(),
            left_out,
            guides,
            said,
        })
    }

    fn plans(&self) -> Vec<PlanChoice> {
        let ws = self.written().unwrap_or_else(|_| lock(&self.read).clone());
        ws.plans
            .iter()
            .map(|(name, plan)| {
                // What its button would run: its flows, as its tags and its environment's let them.
                let found = self.planned(name).and_then(|p| prep::flows(&[], &p, &self.base));
                let (flows, left_out, problem) = match found {
                    Ok(f) => {
                        let said = f.said();
                        (f.flows.into_iter().map(|f| f.file).collect(), said, None)
                    }
                    Err(e) => (Vec::new(), Vec::new(), Some(e)),
                };
                PlanChoice { name: name.clone(), flows, left_out, environment: plan.environment.clone(), problem }
            })
            .collect()
    }

    fn read(&self, path: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(flow_file(&self.base, path)?) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{path}: {e}")),
        }
    }

    fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let file = flow_file(&self.base, path)?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{path}: {e}"))?;
        }
        std::fs::write(file, text).map_err(|e| format!("{path}: {e}"))
    }

    fn check(&self, text: &str) -> Vec<Problem> {
        if StepsFile::is_steps_file(text) {
            let fault = match StepsFile::from_yaml(text) {
                Ok(s) => return prep::calls_of(&s.steps, &self.base).into_iter().map(Problem::of).collect(),
                // One with no steps yet is being written.
                Err(_) if startable(text).is_some() => return Vec::new(),
                Err(e) => e,
            };
            let step = if fault.line.is_none() { bad_step(text) } else { None };
            return vec![Problem { line: fault.line, step, message: fault.message }];
        }
        // One with no steps yet is no mistake here: it is being written.
        let text = &match startable(text) {
            Some(with_one) => with_one,
            None => text.to_string(),
        };
        match Flow::from_yaml_in(text, &self.ws()) {
            Err(e) => {
                let step = if e.line.is_none() { bad_step(text) } else { None };
                vec![Problem { line: e.line, step, message: e.message }]
            }
            Ok(flow) => prep::calls("this flow", &flow, &self.base).into_iter().map(Problem::of).collect(),
        }
    }

    fn same_setup(&self, one: &str, other: &str) -> Option<bool> {
        let ws = self.ws();
        let read = |t: &str| Flow::from_yaml_in(startable(t).as_deref().unwrap_or(t), &ws).ok();
        Some(read(one)?.same_setup(&read(other)?))
    }

    fn leaves_out(&self, text: &str) -> Option<String> {
        // Its tags alone, so that a flow with a fault elsewhere is told of that and not of this.
        let flow: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).unwrap_or_default();
        let tags = flow.get("tags").and_then(|t| t.as_sequence());
        let tags: Vec<String> = tags.into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
        self.ws().leaves_out(&tags)
    }

    fn environments(&self) -> Environments {
        let ws = self.written().unwrap_or_else(|_| lock(&self.read).clone());
        let own = prep::environment_files(&self.file);
        let chosen = ws.pick_environment(lock(&self.environment).as_deref()).ok().flatten();
        let all = ws.environments.iter().map(|(name, e)| Choice {
            name: name.clone(),
            agents: e.agents,
            file: own.iter().find(|(n, _)| n == name).map(|(_, f)| file_name(f)),
        });
        Environments { all: all.collect(), chosen }
    }

    fn choose_environment(&self, name: &str) -> Result<(), String> {
        self.written()?.pick_environment(Some(name))?;
        *lock(&self.environment) = Some(name.to_string());
        Ok(())
    }

    fn workspace_files(&self) -> Vec<String> {
        let own = prep::environment_files(&self.file);
        std::iter::once(file_name(&self.file)).chain(own.iter().map(|(_, f)| file_name(f))).collect()
    }

    fn workspace(&self, file: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(self.workspace_path(file)?.0) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{file}: {e}")),
        }
    }

    fn check_workspace(&self, file: &str, text: &str) -> Vec<Problem> {
        self.faults(file, text)
    }

    /// As `rehearse check` with nothing named: the workspace as its files say, every flow and plan.
    fn check_all(&self) -> Vec<Found> {
        let alone = |message: String| vec![Found { path: None, plan: None, line: None, message }];
        // The workspace's own file can't be read: that is the one problem, and Settings shows where.
        let ws = match self.written() {
            Ok(ws) => ws,
            Err(e) => return alone(e),
        };
        let files = match prep::every_file(&ws, &self.base) {
            Ok(f) => f,
            Err(e) => return alone(e),
        };
        let plans: Vec<String> = ws.plans.keys().cloned().collect();
        let (_, found) = prep::check_files(&ws, &self.base, &files, &plans);
        found.into_iter().map(|p| Found { path: p.file, plan: p.plan, line: p.line, message: p.message }).collect()
    }

    /// The names the workspace's flows (and every plan's) and its plans give devices.
    fn device_names(&self) -> Vec<String> {
        let ws = self.ws();
        let files = prep::every_file(&ws, &self.base).unwrap_or_default();
        let (flows, _) = prep::read_flows(&files, &ws, &self.base);
        let mut names: Vec<String> = flows.iter().flat_map(|f| f.flow.devices.keys().cloned()).collect();
        names.extend(ws.plans.values().flat_map(|p| p.devices.keys().cloned()));
        names.sort();
        names.dedup();
        names
    }

    /// What `rehearse test --watch` would watch for this run: its flows, the steps files they
    /// call, and the workspace's file.
    fn used_files(&self, what: &ToRun) -> Vec<PathBuf> {
        let (ws, files) = match what {
            ToRun::Flows(paths) if paths.is_empty() => {
                let ws = self.ws();
                let files = find::flow_files(&[], &ws, &self.base).unwrap_or_default();
                (ws, files)
            }
            ToRun::Flows(paths) => (self.ws(), paths.iter().filter_map(|p| flow_file(&self.base, p).ok()).collect()),
            ToRun::Plan(plan) => match self.planned(plan) {
                Ok(ws) => {
                    let files = find::flow_files(&[], &ws, &self.base).unwrap_or_default();
                    (ws, files)
                }
                Err(_) => (self.ws(), Vec::new()),
            },
        };
        let mut used = prep::used_files(&files, &ws, &self.base);
        used.push(self.file.clone());
        used
    }

    fn write_workspace(&self, file: &str, text: &str) -> Result<(), String> {
        let (path, _) = self.workspace_path(file)?;
        if let Some(p) = self.faults(file, text).first() {
            return Err(format!("not saved, since no command could read it: {}", p.message));
        }
        std::fs::write(path, text).map_err(|e| format!("{file}: {e}"))
    }

    async fn open(&self, path: &str, text: &str, feed: Box<dyn Sink>) -> Result<Opened, Failure> {
        let fail = |code: ErrorCode, message: String| Failure::new(code, message);
        let setup = |e: String| fail(ErrorCode::SetupFailed, e);
        let ws = self.now().map_err(setup)?;
        let platform = prep::platform(self.platform.as_deref(), &ws).map_err(setup)?;
        let source = prep::read_flow(path, startable(text).as_deref().unwrap_or(text), &ws, &self.base)
            .map_err(|e| fail(ErrorCode::BadFlow, e.join("\n")))?;
        let devices = prep::devices_for(std::slice::from_ref(&source), platform.as_deref()).await;
        let unclear = prep::unclear(&devices, std::slice::from_ref(&source), platform.as_deref(), &BTreeMap::new());
        if !unclear.is_empty() {
            return Err(setup(unclear.join("\n")));
        }
        let engine = prep::engine(devices).await.map_err(setup)?;
        let (run, results) = prep::run_folder(&self.output()).map_err(setup)?;
        let mut sinks = prep::result_sinks(&results).map_err(setup)?;
        sinks.push(feed);
        let options = self.options(ws, platform, run, BTreeMap::new());
        let session = engine.start_session(source, options, Bus::new(sinks)).await?;
        Ok(Opened { session, results })
    }

    fn past_runs(&self) -> Value {
        json!(rehearse_results::past_runs(&self.output(), RUNS))
    }

    fn past_run(&self, run: &str) -> Option<Value> {
        rehearse_results::past_run(&self.output(), run).map(|r| json!(r))
    }

    fn past_file(&self, run: &str, path: &str) -> Option<PathBuf> {
        self.result(run, path)
    }

    fn flaky_steps(&self) -> Value {
        json!(rehearse_results::flaky_steps(&self.output(), RUNS))
    }

    fn ai(&self) -> Option<AiSpec> {
        self.ws().ai
    }

    fn show(&self, run: Option<&str>, path: &str) -> Result<(), String> {
        let place = self.showable(run, path)?;
        let mut command = opener();
        command.arg(place.as_os_str());
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        command.spawn().map(drop).map_err(|e| format!("{path} could not be opened: {e}"))
    }

    fn guides(&self) -> Vec<FinishedGuide> {
        finished(&self.guides())
    }

    fn look(&self, asked: &LookAsked) -> Result<Looked, String> {
        let dir = self.guide(&asked.guide)?;
        let mut ws = self.written()?;
        if let Some(text) = &asked.workspace {
            let name = file_name(&self.file);
            ws.guide = Workspace::from_yaml(text).map_err(|e| format!("{name}: {e}"))?.guide;
        }
        let n = {
            let mut draft = lock(&self.draft);
            draft.0 += 1;
            draft.0
        };
        let (made, looked) = Draft::of(n, &dir, asked.flow.as_deref(), &ws, &self.base, &self.guides())?;
        let mut draft = lock(&self.draft);
        // One asked for later may be done sooner: the page shows that one.
        if draft.1.as_ref().is_none_or(|d| d.n < n) {
            draft.1 = Some(made);
        }
        Ok(looked)
    }

    fn look_file(&self, n: usize, path: &str) -> Option<PathBuf> {
        lock(&self.draft).1.as_ref().filter(|d| d.n == n)?.file(path)
    }

    async fn draw(&self, guide: &str, mut say: Box<dyn FnMut(String, bool) + Send>) -> Result<(), String> {
        let dir = self.guide(guide)?;
        let ws = self.written()?;
        let mut wrong = None;
        let mut said = |line: String, problem: bool| {
            if problem {
                wrong = Some(line.clone());
            }
            say(line, problem);
        };
        let all = guides::render(&dir, &guides::Asked::default(), &ws, &self.base, &self.guides(), &mut said).await?;
        if all { Ok(()) } else { Err(wrong.unwrap_or_else(|| "no video was made".into())) }
    }

    async fn report_pdf(&self, run: &str) -> Result<String, String> {
        let page = self.result(run, "report.html").ok_or("that run has no report")?;
        let out = page.with_extension("pdf");
        let mut said = Vec::new();
        match guides::print_pdf(&page, &out, &mut |line, _| said.push(line)).await {
            Some(_) => Ok("report.pdf".into()),
            None => Err(said.join("\n")),
        }
    }

    async fn devices(&self) -> Devices {
        let mut d = Devices { attached: crate::bench::attached().await, ..Devices::default() };
        match rehearse_platform_android::Adb::find() {
            Some(adb) => match rehearse_platform_android::emulator::list(&adb) {
                Ok(e) => d.emulators = e,
                Err(e) => d.problem = Some(e),
            },
            None => d.problem = Some("no adb: install the Android SDK's platform-tools".into()),
        }
        for (serial, lines, _) in rehearse_platform_android::pending(&rehearse_platform_android::state_dir()) {
            d.left.push(format!("a run that was killed left {} change(s) on {serial}", lines.len()));
        }
        d
    }

    async fn start_device(&self, name: Option<&str>, how: StartOptions) -> Result<String, String> {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let log = std::env::temp_dir().join(format!("rehearse-emulator-{stamp}.log"));
        let name = name.filter(|n| !n.is_empty());
        rehearse_platform_android::emulator::start(name, how.create, how.headless, how.read_only, &log).await
    }

    async fn restore_devices(&self) -> Vec<String> {
        let mut said: Vec<String> = rehearse_platform_desktop::restore_left().into_iter().collect();
        said.extend(rehearse_platform_ios::restore_left().await);
        said.extend(rehearse_platform_android::restore_left().await);
        said
    }
}

/// What Studio opens in the machine's own apps: reports, guides, videos, PDFs, and the files beside them.
const SHOWN: [&str; 6] = ["html", "md", "pdf", "mp4", "xml", "json"];

/// The program that opens a file or folder in the app the machine gives it.
fn opener() -> std::process::Command {
    std::process::Command::new(if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    })
}

/// A file or folder under `root`, links followed, and nothing outside it.
pub(crate) fn within(root: &Path, path: &str) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let place = rehearse_results::safe_relative(&root, path)?.canonicalize().ok()?;
    place.starts_with(&root).then_some(place)
}

pub async fn studio(a: StudioArgs) -> ExitCode {
    // Studio runs flows, which put back what they change: it goes on if its output's reader goes.
    crate::PUTS_BACK.store(true, std::sync::atomic::Ordering::SeqCst);
    let desk = match desk(&a) {
        Ok(d) => Arc::new(d),
        Err(e) => return bad(e),
    };
    let flow = match a.flow.as_deref().map(|f| given(&desk, f)).transpose() {
        Ok(f) => f,
        Err(e) => return bad(e),
    };
    let server = match Server::bind(desk).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("can't start Studio: {e}");
            return ExitCode::from(exit::MACHINE);
        }
    };
    let url = server.url();
    outln!("Studio is at {url}");
    outln!("The link lets whoever has it drive the app: keep it to yourself. Ctrl-C ends Studio.");
    if !a.no_open {
        open(&url).await;
    }
    let mut cancel = crate::on_ctrl_c();
    let stop = async move {
        let _ = cancel.wait_for(|c| *c).await;
    };
    server.serve(flow, stop).await;
    ExitCode::SUCCESS
}

fn desk(a: &StudioArgs) -> Result<Desk, String> {
    let (ws, base) = prep::load_workspace(a.workspace.as_deref())?;
    let platform = prep::platform(a.platform.as_deref(), &Workspace::default())?;
    prep::platform(None, &ws)?;
    let vars = prep::parse_vars(&a.vars)?;
    let file = prep::workspace_file(a.workspace.as_deref())?.unwrap_or_else(|| base.join(Workspace::FILE));
    // One asked for must be there; with several and none asked for, the page has them to choose from.
    let environment = match prep::asked_environment(a.environment.as_deref()) {
        Some(e) => ws.pick_environment(Some(&e))?,
        None => None,
    };
    Ok(Desk {
        file,
        base,
        read: Mutex::new(ws),
        environment: Mutex::new(environment),
        output: a.output.clone(),
        platform,
        vars,
        kept: Mutex::default(),
        draft: Mutex::default(),
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The flow given on the command line, as its path in the workspace.
fn given(desk: &Desk, flow: &Path) -> Result<String, String> {
    let shown = flow.display();
    let real = flow.canonicalize().map_err(|e| format!("{shown}: {e}"))?;
    let base = desk.base.canonicalize().map_err(|e| format!("{}: {e}", desk.base.display()))?;
    let path = real
        .strip_prefix(&base)
        .map_err(|_| format!("{shown} is outside the workspace, {}", desk.base.display()))?
        .to_string_lossy()
        .replace('\\', "/");
    match desk.read(&path)? {
        Some(text) if StepsFile::is_steps_file(&text) => {
            Err(format!("{shown} is a steps file, which flows call: open a flow that does"))
        }
        Some(_) => Ok(path),
        None => Err(format!("{shown}: no such file")),
    }
}

/// How long the browser has to read the page that leads to Studio.
const OPENING: Duration = Duration::from_secs(60);

/// Opens the link in the browser, by way of a page in a file only this user can
/// read: given to the browser itself, the token would show in the machine's list of processes.
async fn open(url: &str) {
    let page = tempfile::Builder::new().prefix("rehearse-studio-").suffix(".html").tempfile().and_then(|mut f| {
        write!(
            f,
            "<!doctype html><meta charset=\"utf-8\"><title>Rehearse Studio</title>\
             <meta http-equiv=\"refresh\" content=\"0;url={url}\"><a href=\"{url}\">Open Studio</a>"
        )?;
        Ok(f.into_temp_path())
    });
    let page = match page {
        Ok(p) => p,
        Err(_) => return eprintln!("(open the link above in a browser)"),
    };
    let mut command = tokio::process::Command::from(opener());
    command.arg(page.as_os_str());
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if command.spawn().is_err() {
        return eprintln!("(open the link above in a browser)");
    }
    tokio::spawn(async move {
        tokio::time::sleep(OPENING).await;
        drop(page);
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_flows_file_inside_the_workspace_is_read_or_written() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("ws");
        std::fs::create_dir_all(base.join("flows")).unwrap();
        std::fs::write(root.path().join("secret.yaml"), "x").unwrap();
        assert!(flow_file(&base, "flows/a.yaml").is_ok());
        assert!(flow_file(&base, "new/folder/a.yml").is_ok(), "a folder may be new");
        for no in [
            "../secret.yaml",
            "/etc/x.yaml",
            "flows/../../secret.yaml",
            "flows/a.sh",
            "rehearse.yaml",
            ".git/x.yaml",
            ".github/workflows/ci.yml",
            "node_modules/a.yaml",
            r"flows\..\a.yaml",
            "C:/a.yaml",
            "",
        ] {
            assert!(flow_file(&base, no).is_err(), "{no}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.path(), base.join("out")).unwrap();
            std::os::unix::fs::symlink(root.path().join("secret.yaml"), base.join("flows/link.yaml")).unwrap();
            assert!(flow_file(&base, "out/secret.yaml").is_err(), "through a linked folder");
            assert!(flow_file(&base, "out/new.yaml").is_err());
            assert!(flow_file(&base, "flows/link.yaml").is_err(), "a linked file");
            std::os::unix::fs::symlink(root.path().join("not-yet.yaml"), base.join("flows/later.yaml")).unwrap();
            assert!(flow_file(&base, "flows/later.yaml").is_err(), "a link to a file not there yet");
        }
    }

    #[test]
    fn a_flow_with_no_steps_yet_can_start_a_session() {
        for none in
            ["name: x\napp: { web: http://localhost }\n", "name: x\napp: { web: http://localhost }\nsteps: []\n"]
        {
            assert!(Flow::from_yaml(none).is_err());
            assert!(Flow::from_yaml(&startable(none).unwrap()).is_ok(), "{none}");
        }
    }

    fn desk_in(dir: &Path, workspace: &str) -> Desk {
        let file = dir.join(Workspace::FILE);
        std::fs::write(&file, workspace).unwrap();
        Desk {
            file,
            base: dir.into(),
            read: Mutex::new(Workspace::default()),
            environment: Mutex::new(None),
            output: None,
            platform: None,
            vars: BTreeMap::new(),
            kept: Mutex::default(),
            draft: Mutex::default(),
        }
    }

    #[test]
    fn the_workspace_is_gone_by_as_soon_as_its_file_is_saved_here_or_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "# mine\noutput: first\n");
        assert!(desk.output().ends_with("first"));
        assert_eq!(desk.workspace("rehearse.yaml").unwrap().as_deref(), Some("# mine\noutput: first\n"));

        let refused = desk.write_workspace("rehearse.yaml", "outputt: second\n").unwrap_err();
        assert!(refused.contains("outputt"), "{refused}");
        assert!(desk.output().ends_with("first"), "nothing was written");
        desk.write_workspace("rehearse.yaml", "output: second\nai: { model: claude-opus-5-5 }\n").unwrap();
        assert!(desk.output().ends_with("second") && desk.ai().is_some());

        // Half edited in another editor: the last good one is shown by, and a session says what is wrong.
        std::fs::write(&desk.file, "output: [\n").unwrap();
        assert!(desk.output().ends_with("second"));
        assert!(desk.now().is_err());
        std::fs::write(&desk.file, "output: third\n").unwrap();
        assert!(desk.output().ends_with("third"));
    }

    #[test]
    fn environments_are_switched_whichever_way_they_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let shared = "apps: { shop: { web: \"${site}\" } }\nenvironments: { dev: { vars: { site: a } } }\n";
        let desk = desk_in(dir.path(), shared);
        assert_eq!(desk.environments().chosen.as_deref(), Some("dev"), "the only one");

        // One with a file of its own shows up as it is made.
        let prod = "vars: { site: b }\ntags: { include: [smoke] }\nagents: false\n";
        desk.write_workspace("rehearse.prod.yaml", prod).unwrap();
        let now = desk.environments();
        assert_eq!(
            now.all.iter().map(|e| (e.name.as_str(), e.agents)).collect::<Vec<_>>(),
            [("dev", true), ("prod", false)]
        );
        assert_eq!(now.all[1].file.as_deref(), Some("rehearse.prod.yaml"));
        assert_eq!(now.chosen, None, "two now, and none chosen: never a guess");
        assert!(desk.now().unwrap_err().contains("dev, prod"));
        assert_eq!(desk.workspace_files(), ["rehearse.yaml", "rehearse.prod.yaml"]);
        assert!(!desk.flows().iter().any(|f| f.contains("prod")), "it is no flow");

        desk.choose_environment("prod").unwrap();
        assert!(desk.leaves_out("name: x\ntags: [slow]\n").unwrap().contains("on prod"));
        assert_eq!(desk.leaves_out("name: x\ntags: [smoke]\n"), None);
        assert!(desk.choose_environment("stg").is_err());

        // In both places is refused, from either side.
        assert!(desk.write_workspace("rehearse.dev.yaml", "vars: {}\n").unwrap_err().contains("in both"));
        assert!(desk.write_workspace("rehearse.yaml", "environments: { prod: {} }\n").unwrap_err().contains("in both"));
        for no in ["other.yaml", "rehearse.a.b.yaml", "rehearse.../x.yaml", "../rehearse.yaml", "rehearse.x/y.yaml"] {
            assert!(desk.write_workspace(no, "").is_err(), "{no}");
        }
    }

    #[test]
    fn steps_files_are_listed_apart_and_checked_as_what_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "flows: [flows/*.yaml]\n");
        desk.write("flows/a.yaml", "name: a\napp: { web: http://x }\nsteps:\n  - flow: flows/in.yaml\n").unwrap();
        desk.write("flows/in.yaml", "name: sign in\nsteps:\n  - tap: { id: a }\n").unwrap();
        assert_eq!((desk.flows(), desk.shared()), (vec!["flows/a.yaml".into()], vec!["flows/in.yaml".into()]));
        assert!(desk.check("name: x\nsteps:\n  - tap: { id: a }\n").is_empty());
        assert!(desk.check("name: x\nsteps:\n").is_empty());
        assert_eq!(desk.check("name: x\nsteps:\n  - tap: { id: a }\n  - tapp: {}\n").len(), 1);

        assert!(desk.rename("flows/in.yaml", "flows/a.yaml").is_err(), "never over another");
        assert!(desk.rename("flows/in.yaml", "../in.yaml").is_err());
        desk.rename("flows/in.yaml", "flows/shared/in.yaml").unwrap();
        assert!(desk.check(&desk.read("flows/a.yaml").unwrap().unwrap())[0].message.contains("flows/in.yaml"));
        desk.delete("flows/shared/in.yaml").unwrap();
        assert_eq!(desk.read("flows/shared/in.yaml").unwrap(), None);
        assert!(desk.delete("rehearse.yaml").is_err());
    }

    #[test]
    fn check_all_marks_each_flow_a_rename_broke_and_a_plan_whose_flows_are_gone() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "flows: [flows/*.yaml]\nplans:\n  smoke: { flows: [flows/gone*.yaml] }\n");
        let calls = |name: &str| format!("name: {name}\napp: {{ web: http://x }}\nsteps:\n  - flow: flows/in.yaml\n");
        desk.write("flows/a.yaml", &calls("a")).unwrap();
        desk.write("flows/b.yaml", &calls("b")).unwrap();
        desk.write("flows/in.yaml", "name: sign in\nsteps:\n  - tap: { id: a }\n").unwrap();
        desk.write("flows/c.yaml", "name: c\napp: { web: http://x }\nsteps:\n  - tap: { id: a }\n  - tapp: {}\n")
            .unwrap();
        // The steps file renamed by hand, in another editor: nothing told the flows that call it.
        std::fs::rename(dir.path().join("flows/in.yaml"), dir.path().join("flows/sign-in.yaml")).unwrap();

        let found = desk.check_all();
        let of = |p: &str| found.iter().filter(|f| f.path.as_deref() == Some(p)).collect::<Vec<_>>();
        for caller in ["flows/a.yaml", "flows/b.yaml"] {
            assert!(of(caller).iter().any(|f| f.message.contains("calls the steps file `flows/in.yaml`")), "{found:?}");
        }
        let c = of("flows/c.yaml");
        assert_eq!(c.len(), 1, "{found:?}");
        let typed = desk.check(&desk.read("flows/c.yaml").unwrap().unwrap());
        assert!(c[0].line.is_some());
        assert_eq!(c[0].line, typed[0].line, "the line the editor marks for the same flow");
        assert!(found.iter().any(|f| f.plan.as_deref() == Some("smoke") && f.path.is_none()), "{found:?}");
        assert!(of("flows/sign-in.yaml").is_empty(), "the steps file itself is fine");
    }

    #[test]
    fn a_run_uses_its_flows_the_steps_files_they_call_and_the_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "flows: [flows/*.yaml]\n");
        desk.write("flows/a.yaml", "name: a\napp: { web: http://x }\nsteps:\n  - flow: flows/in.yaml\n").unwrap();
        desk.write("flows/b.yaml", "name: b\napp: { web: http://x }\nsteps:\n  - tap: { id: b }\n").unwrap();
        desk.write("flows/in.yaml", "name: sign in\nsteps:\n  - flow: flows/deeper.yaml\n").unwrap();
        desk.write("flows/deeper.yaml", "name: deeper\nsteps:\n  - tap: { id: a }\n").unwrap();
        let names = |what: ToRun| {
            let mut n: Vec<String> = desk
                .used_files(&what)
                .iter()
                .map(|p| p.strip_prefix(dir.path()).unwrap().to_string_lossy().replace('\\', "/"))
                .collect();
            n.sort();
            n
        };
        assert_eq!(
            names(ToRun::Flows(vec!["flows/a.yaml".into()])),
            ["flows/a.yaml", "flows/deeper.yaml", "flows/in.yaml", "rehearse.yaml"],
            "not flows/b.yaml, which the run doesn't read"
        );
        assert!(names(ToRun::Flows(Vec::new())).contains(&"flows/b.yaml".to_string()), "every flow");
    }

    #[test]
    fn a_secret_typed_stands_in_for_the_one_the_workspace_reads() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "env: [PW]\nvars: { password: \"${env.PW}\" }\n");
        desk.keep("password", "typed");
        let o = desk.options(desk.now().unwrap(), None, "r".into(), BTreeMap::new());
        assert_eq!(o.vars["password"], "typed");
        assert!(o.workspace.secrets.contains(&"password".to_string()), "masked, though nobody listed it");

        // One given for a run alone wins over the one typed, and over the workspace's.
        let asked = BTreeMap::from([("password".to_string(), "for this run".to_string())]);
        let o = desk.options(desk.now().unwrap(), None, "r".into(), asked);
        assert_eq!(o.vars["password"], "for this run");
    }

    #[test]
    fn device_names_are_those_flows_and_plans_give() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(
            dir.path(),
            "flows: [flows/*.yaml]\nplans:\n  phones: { flows: [flows/*.yaml], devices: { tablet: emulator-5556 } }\n",
        );
        let flow = "name: a\napp: { android: { apk: a.apk, package: a.b } }\ndevices: { phone: { platform: android } }\nsteps:\n  - tap: { id: a }\n";
        desk.write("flows/a.yaml", flow).unwrap();
        assert_eq!(desk.device_names(), ["phone", "tablet"]);
    }

    #[test]
    fn a_problem_is_put_at_its_own_steps_line_whatever_app_the_flow_names() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "apps:\n  shop: { web: http://localhost }\n");
        let p = desk.check("name: x\napp: shop\nsteps:\n  - tap: { id: a }\n  - tapp: { id: a }\n");
        assert_eq!((p[0].line, p[0].step), (Some(5), None), "{p:?}");
        assert!(desk.check("name: x\napp: shop\nsteps:\n  - tap: { id: a }\n").is_empty());
        assert!(desk.check("name: x\napp: shop\nsteps:\n").is_empty(), "no steps yet is no mistake");
    }

    #[test]
    fn only_results_and_guides_of_a_few_kinds_are_opened() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "output: out\n");
        let run = dir.path().join("out/2026-12-15_10-00-00");
        std::fs::create_dir_all(&run).unwrap();
        for f in ["report.html", "junit.xml", "run.sh"] {
            std::fs::write(run.join(f), "").unwrap();
        }
        let guide = dir.path().join("guides/login/en");
        std::fs::create_dir_all(&guide).unwrap();
        std::fs::write(guide.join("index.pdf"), "%PDF-").unwrap();
        std::fs::write(dir.path().join("secret.html"), "").unwrap();
        let r = Some("2026-12-15_10-00-00");
        assert!(desk.showable(r, "report.html").is_ok());
        assert!(desk.showable(r, "junit.xml").is_ok());
        assert!(desk.showable(r, "").unwrap().is_dir(), "its folder");
        assert!(desk.showable(None, "login/en/index.pdf").is_ok());
        assert!(desk.showable(r, "run.sh").unwrap_err().contains("only a report"), "nothing that would run");
        assert!(desk.showable(r, "../../secret.html").is_err());
        assert!(desk.showable(None, "../secret.html").is_err());
        assert!(desk.showable(None, "login/en").is_err(), "a guide's folder is no page");
        assert!(desk.showable(Some(".."), "").is_err());
    }

    #[test]
    fn a_seed_is_given_as_text_or_taken_from_a_past_run() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk_in(dir.path(), "output: out\n");
        let max = Choices { seed: Some("18446744073709551615".into()), ..Choices::default() };
        assert_eq!(desk.picked(&max).unwrap().seed, Some(u64::MAX), "exactly, though a page's numbers can't hold it");
        let bad = Choices { seed: Some("12x".into()), ..Choices::default() };
        assert!(desk.picked(&bad).is_err());
        let none = Choices { seed_of: Some("no-such".into()), ..Choices::default() };
        assert!(desk.picked(&none).unwrap_err().contains("no run"));
        let tags = Choices { include_tags: vec![" smoke ".into(), String::new()], ..Choices::default() };
        assert_eq!(desk.picked(&tags).unwrap().include_tags, vec!["smoke".to_string()]);
    }
}
