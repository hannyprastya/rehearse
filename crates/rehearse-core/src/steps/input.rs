use std::path::PathBuf;

use rehearse_flow::Step;
use rehearse_flow::steps::{ChooseFile, Erase, Key, SetText, Type};
use rehearse_ports::events::Failure;
use rehearse_protocol::{Action, ErrorCode};

use crate::pipeline::{CALL_LIMIT, Done, StepResult, Touch};
use crate::run::{FlowRun, fail};

pub(super) async fn set_text(run: &mut FlowRun<'_>, step: &Step, a: &SetText) -> StepResult {
    let app = run.app_name(step)?;
    let text = run.resolve(&a.to)?;
    let timeout = run.timeout(step);
    let el = run
        .act_on(&app, step, &a.selector, timeout, |el| Action::SetText { node: el.node, text: text.clone() })
        .await?;
    Ok(Done { element: Some(run.describe(&el)), ..Done::default() })
}

pub(super) async fn choose_file(run: &mut FlowRun<'_>, step: &Step, a: &ChooseFile) -> StepResult {
    let app = run.app_name(step)?;
    let mut files = Vec::new();
    for f in &a.files {
        files.push(to_choose(run, &run.resolve(f)?)?);
    }
    // The chooser that the session's last tap opened is waiting for these.
    if let Some(open) = run.choosers.open.clone().filter(|o| o.app == app && o.tapped.contains(&a.selector)) {
        let d = run.driver(&app)?;
        run.call(&app, CALL_LIMIT * 2, d.answer_chooser(&files)).await?;
        run.choosers.open = None;
        return Ok(Done { element: open.element, ..Done::default() });
    }
    let timeout = run.timeout(step);
    let el = run
        .act_on(&app, step, &a.selector, timeout, |el| Touch::ChooseFiles { node: el.node, files: files.clone() })
        .await?;
    Ok(Done { element: Some(run.describe(&el)), ..Done::default() })
}

/// A file of the workspace a page may be given. The page sends it where it likes, so one asked for in a
/// session an agent opened, where what the app shows could have asked for it, is truly in the
/// workspace's folder, wherever its links lead, and never holds the environment's secrets.
fn to_choose(run: &FlowRun<'_>, named: &str) -> Result<PathBuf, Failure> {
    let refused = |why: String| fail(ErrorCode::BadFlow, format!("`chooseFile`: {why}"));
    let base = &run.opts.base;
    let path = crate::script::inside(base, named).ok_or_else(|| {
        refused(format!("`{named}`: a file is named from the workspace's folder, with `/`, and stays inside it"))
    })?;
    if !path.is_file() {
        return Err(refused(format!("no file at {}", path.display())));
    }
    if !run.opts.allow_commands {
        let real = |p: &std::path::Path| p.canonicalize().map_err(|e| refused(format!("{}: {e}", p.display())));
        let (real, root) = (real(&path)?, real(base)?);
        let name = real.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !real.starts_with(&root) || name.starts_with(".env") {
            return Err(fail(
                ErrorCode::Unsupported,
                format!(
                    "this session may not give the page `{named}`: only the workspace's own files, and none that \
                     holds its environment (`.env`); or start `rehearse mcp` with --allow-commands"
                ),
            ));
        }
    }
    std::path::absolute(&path).map_err(|e| refused(format!("{}: {e}", path.display())))
}

pub(super) async fn type_text(run: &mut FlowRun<'_>, step: &Step, a: &Type) -> StepResult {
    let text = run.resolve(&a.text)?;
    run.act_on_focus(&run.app_name(step)?, step, Action::Type { text }).await?;
    Ok(Done::default())
}

pub(super) async fn erase(run: &mut FlowRun<'_>, step: &Step, a: &Erase) -> StepResult {
    run.act_on_focus(&run.app_name(step)?, step, Action::Erase { count: a.count }).await?;
    Ok(Done::default())
}

pub(super) async fn key(run: &mut FlowRun<'_>, step: &Step, a: &Key) -> StepResult {
    run.act(&run.app_name(step)?, Action::Key { key: a.key.clone() }).await?;
    Ok(Done::default())
}
