use rehearse_flow::Step;
use rehearse_flow::steps::{FlowStep, Network, Repeat, Retry, Run, StepsFile, Wait};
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

/// The steps a step holds take its `on:`, unless they name an app themselves: one
/// sign-in, called on either app. Those that hold steps in turn pass it on when they run.
fn give_on(step: &Step, steps: &mut [Step]) {
    if let Some(on) = &step.on {
        for s in steps.iter_mut().filter(|s| s.on.is_none()) {
            s.on = Some(on.clone());
        }
    }
}

pub(super) async fn repeat(run: &mut FlowRun<'_>, step: &Step, a: &Repeat, path: &[usize]) -> StepResult {
    let cap = a.times.unwrap_or(Repeat::WHILE_CAP);
    let mut steps = a.steps.clone();
    give_on(step, &mut steps);
    for round in 1..=cap {
        if let Some(w) = &a.while_ {
            if !run.condition(w, step).await? {
                return Ok(Done::default());
            }
        }
        let mut prefix = path.to_vec();
        prefix.push(round as usize);
        run.run_steps(&steps, prefix).await?;
    }
    if a.times.is_none() {
        return Err(fail(
            ErrorCode::CheckFailed,
            format!("`while` still held after {cap} rounds: give `times` if more are meant"),
        ));
    }
    Ok(Done::default())
}

pub(super) async fn retry(run: &mut FlowRun<'_>, step: &Step, a: &Retry, path: &[usize]) -> StepResult {
    let (mut steps, file) = match &a.file {
        Some(f) => {
            let loaded = run.load_steps(f)?;
            run.set_defaults(&loaded);
            (loaded.steps, Some(f.clone()))
        }
        None => (a.steps.clone(), None),
    };
    give_on(step, &mut steps);
    let mut last = None;
    for attempt in 1..=a.times + 1 {
        let mut prefix = path.to_vec();
        prefix.push(attempt as usize);
        let r = run.called(file.as_deref(), &steps, prefix).await;
        match r {
            Ok(()) => return Ok(Done::default()),
            Err(f) if matches!(f.code, ErrorCode::AppCrashed | ErrorCode::AppHung) => return Err(f),
            Err(f) => last = Some(f),
        }
    }
    Err(last.unwrap_or_else(|| fail(ErrorCode::Internal, "retry ran nothing")))
}

pub(super) async fn flow(run: &mut FlowRun<'_>, step: &Step, a: &FlowStep, path: &[usize]) -> StepResult {
    let (mut steps, file) = match &a.file {
        Some(f) => {
            let loaded = run.load_steps(f)?;
            run.set_defaults(&loaded);
            (loaded.steps, Some(f.clone()))
        }
        None => (a.steps.clone(), None),
    };
    // The caller's values win over the file's defaults, and over what was set before.
    for (name, v) in &a.vars {
        let value = match v {
            serde_yaml_ng::Value::String(s) => serde_json::Value::String(run.resolve(&rehearse_flow::Text(s.clone()))?),
            other => crate::vars::from_yaml(other),
        };
        run.vars.set(name, value);
    }
    give_on(step, &mut steps);
    run.called(file.as_deref(), &steps, path.to_vec()).await?;
    Ok(Done::default())
}

impl FlowRun<'_> {
    /// A steps file, read from the workspace's folder.
    pub(crate) fn load_steps(&self, file: &str) -> Result<StepsFile, rehearse_ports::events::Failure> {
        let path = self.opts.base.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| fail(ErrorCode::BadFlow, format!("the steps file `{file}`: {e}")))?;
        StepsFile::from_yaml(&text).map_err(|e| fail(ErrorCode::BadFlow, format!("the steps file `{file}`: {e}")))
    }

    /// A steps file's `vars`, for the variables that have no value yet.
    pub(crate) fn set_defaults(&mut self, loaded: &StepsFile) {
        for (name, v) in &loaded.vars {
            if self.vars.get(name).is_none() {
                let value = match v {
                    serde_yaml_ng::Value::String(s) => match self.vars.resolve(&rehearse_flow::Text(s.clone())) {
                        Ok(r) => serde_json::Value::String(r),
                        Err(_) => serde_json::Value::String(s.clone()),
                    },
                    other => crate::vars::from_yaml(other),
                };
                self.vars.set(name, value);
            }
        }
    }

    /// Runs steps a `flow` or `retry` brought in, refusing a file that is already being run below.
    pub(crate) async fn called(
        &mut self,
        file: Option<&str>,
        steps: &[Step],
        prefix: Vec<usize>,
    ) -> Result<(), rehearse_ports::events::Failure> {
        if let Some(f) = file {
            if self.calling.iter().any(|c| c == f) {
                let mut chain = self.calling.clone();
                chain.push(f.to_string());
                return Err(fail(
                    ErrorCode::BadFlow,
                    format!("steps files call each other in a loop: {}", chain.join(" → ")),
                ));
            }
            self.calling.push(f.to_string());
        }
        let r = self.run_steps(steps, prefix).await;
        if file.is_some() {
            self.calling.pop();
        }
        r
    }
}
