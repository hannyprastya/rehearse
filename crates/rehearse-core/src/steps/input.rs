use rehearse_flow::Step;
use rehearse_flow::steps::{Erase, Key, SetText, Type};
use rehearse_protocol::{Action, ErrorCode};

use crate::pipeline::{CALL_LIMIT, Done, StepResult, Want};
use crate::run::{FlowRun, fail};
use crate::select;

async fn act(run: &mut FlowRun<'_>, step: &Step, action: Action) -> Result<(), rehearse_ports::events::Failure> {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT * 2, d.act(action)).await
}

pub(super) async fn set_text(run: &mut FlowRun<'_>, step: &Step, a: &SetText) -> StepResult {
    let app = run.app_name(step)?;
    let text = run.resolve(&a.to)?;
    let timeout = run.timeout(step);
    let el = run
        .wait_for(&app, &a.selector, Want::One, timeout)
        .await?
        .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
    act(run, step, Action::SetText { node: el.node, text }).await?;
    Ok(Done { element: Some(select::describe(&el)), ..Done::default() })
}

pub(super) async fn type_text(run: &mut FlowRun<'_>, step: &Step, a: &Type) -> StepResult {
    let text = run.resolve(&a.text)?;
    act(run, step, Action::Type { text }).await?;
    Ok(Done::default())
}

pub(super) async fn erase(run: &mut FlowRun<'_>, step: &Step, a: &Erase) -> StepResult {
    act(run, step, Action::Erase { count: a.count }).await?;
    Ok(Done::default())
}

pub(super) async fn key(run: &mut FlowRun<'_>, step: &Step, a: &Key) -> StepResult {
    act(run, step, Action::Key { key: a.key.clone() }).await?;
    Ok(Done::default())
}
