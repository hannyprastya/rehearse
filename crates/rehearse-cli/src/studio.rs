//! `rehearse studio`: the workspace's files, devices and past runs handed to
//! Studio's server, and its page opened in the browser.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use clap::Args;
use rehearse_core::Bus;
use rehearse_flow::steps::StepsFile;
use rehearse_flow::{AiSpec, Flow, Step, Workspace};
use rehearse_host::studio::{Bench, Opened, Problem, Server};
use rehearse_ports::Sink;
use rehearse_ports::events::Failure;
use rehearse_protocol::ErrorCode;
use serde_json::{Value, json};

use crate::{bad, exit, find, prep};

#[derive(Debug, Args)]
pub struct StudioArgs {
    /// A flow to open, and start the apps of. Default: choose one in the page.
    flow: Option<PathBuf>,
    /// The workspace file. Default: rehearse.yaml here or in a folder above.
    #[arg(long)]
    workspace: Option<PathBuf>,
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
    ws: Workspace,
    base: PathBuf,
    output: PathBuf,
    platform: Option<String>,
    vars: BTreeMap<String, String>,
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
    if !plain || !yaml || skipped || p.file_name().is_some_and(|n| n == Workspace::FILE) {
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
fn bad_step(text: &str) -> Option<usize> {
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).ok()?;
    v.get("steps")?.as_sequence()?.iter().position(|s| serde_yaml_ng::from_value::<Step>(s.clone()).is_err())
}

impl Desk {
    /// A file under the results folder, links followed, and nothing outside it.
    fn result(&self, run: &str, path: &str) -> Option<PathBuf> {
        let dir = rehearse_results::safe_relative(&self.output, run)?;
        let file = rehearse_results::safe_relative(&dir, path)?.canonicalize().ok()?;
        (file.is_file() && file.starts_with(self.output.canonicalize().ok()?)).then_some(file)
    }
}

#[async_trait]
impl Bench for Desk {
    fn flows(&self) -> Vec<String> {
        find::flow_files(&[], &self.ws, &self.base)
            .unwrap_or_default()
            .iter()
            // A steps file is called by flows, and has no apps to start.
            .filter(|f| std::fs::read_to_string(f).is_ok_and(|t| !StepsFile::is_steps_file(&t)))
            .map(|f| f.strip_prefix(&self.base).unwrap_or(f).to_string_lossy().replace('\\', "/"))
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
        // One with no steps yet is no mistake here: it is being written.
        let text = &match startable(text) {
            Some(with_one) => with_one,
            None => text.to_string(),
        };
        match Flow::from_yaml_in(text, &self.ws) {
            Err(e) => {
                let step = if e.line.is_none() { bad_step(text) } else { None };
                vec![Problem { line: e.line, step, message: e.message }]
            }
            Ok(flow) => prep::calls("this flow", &flow, &self.base)
                .into_iter()
                .map(|message| Problem { line: None, step: None, message })
                .collect(),
        }
    }

    async fn open(&self, path: &str, text: &str, feed: Box<dyn Sink>) -> Result<Opened, Failure> {
        let fail = |code: ErrorCode, message: String| Failure { code, message, nearest: Vec::new() };
        let setup = |e: String| fail(ErrorCode::SetupFailed, e);
        let source = prep::read_flow(path, startable(text).as_deref().unwrap_or(text), &self.ws, &self.base)
            .map_err(|e| fail(ErrorCode::BadFlow, e.join("\n")))?;
        let devices = prep::devices_for(std::slice::from_ref(&source)).await;
        let unclear =
            prep::unclear(&devices, std::slice::from_ref(&source), self.platform.as_deref(), &BTreeMap::new());
        if !unclear.is_empty() {
            return Err(setup(unclear.join("\n")));
        }
        let engine = prep::engine(devices).await.map_err(setup)?;
        let (run, results) = prep::run_folder(&self.output).map_err(setup)?;
        let mut sinks = prep::result_sinks(&results).map_err(setup)?;
        sinks.push(feed);
        let options = prep::options(self.ws.clone(), self.base.clone(), self.platform.clone(), self.vars.clone(), run);
        let session = engine.start_session(source, options, Bus::new(sinks)).await?;
        Ok(Opened { session, results })
    }

    fn past_runs(&self) -> Value {
        json!(rehearse_results::past_runs(&self.output, RUNS))
    }

    fn past_run(&self, run: &str) -> Option<Value> {
        rehearse_results::past_run(&self.output, run).map(|r| json!(r))
    }

    fn past_file(&self, run: &str, path: &str) -> Option<PathBuf> {
        self.result(run, path)
    }

    fn flaky_steps(&self) -> Value {
        json!(rehearse_results::flaky_steps(&self.output, RUNS))
    }

    fn ai(&self) -> Option<AiSpec> {
        self.ws.ai.clone()
    }
}

pub async fn studio(a: StudioArgs) -> ExitCode {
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
    println!("Studio is at {url}");
    println!("The link lets whoever has it drive the app: keep it to yourself. Ctrl-C ends Studio.");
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
    let platform = prep::platform(a.platform.as_deref(), &ws)?;
    let vars = prep::parse_vars(&a.vars)?;
    let output = prep::output(a.output.as_deref(), &ws, &base);
    Ok(Desk { ws, base, output, platform, vars })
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
    let mut command = if cfg!(target_os = "macos") {
        tokio::process::Command::new("open")
    } else if cfg!(windows) {
        tokio::process::Command::new("explorer.exe")
    } else {
        tokio::process::Command::new("xdg-open")
    };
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

    #[test]
    fn a_problem_is_put_at_its_step_when_its_line_is_lost() {
        let ws = Workspace::from_yaml("apps:\n  shop: { web: http://localhost }\n").unwrap();
        let desk = Desk { ws, base: ".".into(), output: "x".into(), platform: None, vars: BTreeMap::new() };
        let p = desk.check("name: x\napp: shop\nsteps:\n  - tap: { id: a }\n  - tapp: { id: a }\n");
        assert_eq!((p[0].line, p[0].step), (None, Some(1)), "{p:?}");
        assert!(desk.check("name: x\napp: shop\nsteps:\n  - tap: { id: a }\n").is_empty());
        assert!(desk.check("name: x\napp: shop\nsteps:\n").is_empty(), "no steps yet is no mistake");
    }
}
