use rehearse_flow::Step;
use rehearse_flow::steps::{NotSee, Read, Screenshot, See};
use rehearse_ports::events::ArtifactKind;
use rehearse_protocol::ErrorCode;

use crate::pipeline::{CALL_LIMIT, Done, StepResult, Want};
use crate::run::{FlowRun, fail};
use crate::select;

pub(super) async fn see(run: &mut FlowRun<'_>, step: &Step, a: &See) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let el = run.wait_for(&app, &a.selector, Want::Any, timeout).await?;
    Ok(Done { element: el.as_ref().map(select::describe), ..Done::default() })
}

pub(super) async fn not_see(run: &mut FlowRun<'_>, step: &Step, a: &NotSee) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    run.wait_for(&app, &a.selector, Want::None, timeout).await?;
    Ok(Done::default())
}

pub(super) async fn read(run: &mut FlowRun<'_>, step: &Step, a: &Read) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let el = run
        .wait_for(&app, &a.selector, Want::One, timeout)
        .await?
        .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
    let shown = el.shown().unwrap_or_default().to_string();
    run.capture(&a.into, serde_json::Value::String(shown));
    Ok(Done { element: Some(select::describe(&el)), ..Done::default() })
}

pub(super) async fn screenshot(run: &mut FlowRun<'_>, step: &Step, a: &Screenshot, path: &[usize]) -> StepResult {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    let png = run.call(&app, CALL_LIMIT * 2, d.screenshot()).await?;
    let file = format!("{}/screenshots/{}.png", run.slug, a.name);
    run.artifact(path, file, ArtifactKind::Screenshot, png);
    Ok(Done::default())
}
