use rehearse_flow::Step;
use rehearse_flow::steps::{Network, Repeat, Retry, Run, Wait};
use rehearse_protocol::ErrorCode;

use crate::pipeline::{CALL_LIMIT, Done, StepResult};
use crate::run::{FlowRun, fail};
use crate::setup;

pub(super) async fn wait(run: &mut FlowRun<'_>, a: &Wait) -> StepResult {
    let _ = run;
    tokio::time::sleep(a.length.0).await;
    Ok(Done::default())
}

pub(super) async fn network(run: &mut FlowRun<'_>, step: &Step, a: &Network) -> StepResult {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT, d.set_network(a.online)).await?;
    Ok(Done::default())
}

pub(super) async fn run_command(run: &mut FlowRun<'_>, step: &Step, a: &Run) -> StepResult {
    let cmd = run.command_list(&a.command)?;
    let cwd = run.opts.base.join(a.cwd.as_deref().unwrap_or("."));
    let timeout = step.timeout.unwrap_or(run.opts.workspace.timeouts.command).0;
    let out = setup::run_to_end(&cmd, &cwd, timeout).await.map_err(|e| fail(ErrorCode::CheckFailed, e))?;
    if let Some(name) = &a.into {
        let text = out.stdout.trim().to_string();
        // JSON is kept as JSON, so `${order.id}` reaches into it.
        let value = serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text));
        run.capture(name, value);
    }
    Ok(Done::default())
}

pub(super) async fn repeat(run: &mut FlowRun<'_>, step: &Step, a: &Repeat, path: &[usize]) -> StepResult {
    let cap = a.times.unwrap_or(Repeat::WHILE_CAP);
    for round in 1..=cap {
        if let Some(w) = &a.while_ {
            if !run.condition(w, step).await? {
                return Ok(Done::default());
            }
        }
        let mut prefix = path.to_vec();
        prefix.push(round as usize);
        run.run_steps(&a.steps, prefix).await?;
    }
    if a.times.is_none() {
        return Err(fail(
            ErrorCode::CheckFailed,
            format!("`while` still held after {cap} rounds: give `times` if more are meant"),
        ));
    }
    Ok(Done::default())
}

pub(super) async fn retry(run: &mut FlowRun<'_>, a: &Retry, path: &[usize]) -> StepResult {
    let mut last = None;
    for attempt in 1..=a.times + 1 {
        let mut prefix = path.to_vec();
        prefix.push(attempt as usize);
        match run.run_steps(&a.steps, prefix).await {
            Ok(()) => return Ok(Done::default()),
            Err(f) if matches!(f.code, ErrorCode::AppCrashed | ErrorCode::AppHung) => return Err(f),
            Err(f) => last = Some(f),
        }
    }
    Err(last.unwrap_or_else(|| fail(ErrorCode::Internal, "retry ran nothing")))
}
