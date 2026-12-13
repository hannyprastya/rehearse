//! `script`, `eval` and `check`: JavaScript in the flow's engine.

use rehearse_flow::steps::{Check, Eval, Script};
use rehearse_ports::Event;
use rehearse_protocol::{ErrorCode, LogLevel};

use crate::pipeline::{Done, StepResult};
use crate::run::{FlowRun, fail};
use crate::script::Outcome;

/// Runs JavaScript off the runtime's own threads: a script that waits on `http`
/// must not hold up the runtime, whose tasks may be what it waits for.
async fn off_thread(run: &FlowRun<'_>, code: String, program: bool) -> Result<Outcome, String> {
    let vars = run.vars.clone();
    tokio::task::spawn_blocking(move || vars.run(&code, program)).await.map_err(|e| e.to_string())?
}

impl FlowRun<'_> {
    /// What a script printed, into the step's log.
    fn script_logs(&mut self, path: &[usize], out: &Outcome) {
        for line in &out.logs {
            let index = self.index;
            self.bus.emit(Event::Log {
                flow: index,
                step: Some(path.to_vec()),
                app: None,
                level: LogLevel::Info,
                message: line.clone(),
            });
        }
    }
}

pub(super) async fn script(run: &mut FlowRun<'_>, a: &Script, path: &[usize]) -> StepResult {
    let file = run.opts.base.join(&a.file);
    let code = std::fs::read_to_string(&file)
        .map_err(|e| fail(ErrorCode::BadFlow, format!("the script `{}`: {e}", a.file)))?;
    for (name, v) in &a.vars {
        let value = match v {
            serde_yaml_ng::Value::String(s) => serde_json::Value::String(run.resolve(&rehearse_flow::Text(s.clone()))?),
            other => crate::vars::from_yaml(other),
        };
        run.vars.set(name, value);
    }
    let out =
        off_thread(run, code, true).await.map_err(|e| fail(ErrorCode::ScriptError, format!("{}: {e}", a.file)))?;
    run.vars.set("output", out.output.clone());
    run.script_logs(path, &out);
    Ok(Done::default())
}

pub(super) async fn eval(run: &mut FlowRun<'_>, a: &Eval, path: &[usize]) -> StepResult {
    let out = off_thread(run, a.expression.clone(), false)
        .await
        .map_err(|e| fail(ErrorCode::ScriptError, format!("`${{{}}}`: {e}", a.expression)))?;
    run.vars.set("output", out.output.clone());
    run.script_logs(path, &out);
    Ok(Done::default())
}

pub(super) async fn check(run: &mut FlowRun<'_>, a: &Check, path: &[usize]) -> StepResult {
    let out = off_thread(run, a.expression.clone(), false)
        .await
        .map_err(|e| fail(ErrorCode::ScriptError, format!("`${{{}}}`: {e}", a.expression)))?;
    run.script_logs(path, &out);
    let holds = match &out.value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        serde_json::Value::String(s) => !s.is_empty(),
        _ => true,
    };
    if holds {
        Ok(Done::default())
    } else {
        Err(fail(ErrorCode::CheckFailed, format!("`{}` is not true: it is {}", a.expression, out.value)))
    }
}
