use rehearse_flow::Step;
use rehearse_flow::steps::{Erase, Key, SetText, Type};
use rehearse_protocol::Action;

use crate::pipeline::{Done, StepResult};
use crate::run::FlowRun;

pub(super) async fn set_text(run: &mut FlowRun<'_>, step: &Step, a: &SetText) -> StepResult {
    let app = run.app_name(step)?;
    let text = run.resolve(&a.to)?;
    let timeout = run.timeout(step);
    let el = run
        .act_on(&app, step, &a.selector, timeout, |el| Action::SetText { node: el.node, text: text.clone() })
        .await?;
    Ok(Done { element: Some(run.describe(&el)), ..Done::default() })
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
