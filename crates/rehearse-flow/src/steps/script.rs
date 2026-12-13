//! JavaScript steps: a script file, an expression run for what it does to
//! `output`, and a check that an expression holds.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};

use super::shared::{StepArgs, plain, variable_name};

/// The expression a step's text holds: `${…}`, or the text itself.
fn expression_of(v: Value, verb: &str) -> Result<String, String> {
    let Value::String(s) = v else {
        return Err(format!("`{verb}` takes an expression: `{verb}: ${{output.total > 0}}`"));
    };
    let t = s.trim();
    let inner = t.strip_prefix("${").and_then(|x| x.strip_suffix('}')).unwrap_or(t).trim();
    if inner.is_empty() {
        return Err(format!("`{verb}` takes an expression: `{verb}: ${{output.total > 0}}`"));
    }
    Ok(inner.to_string())
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptMap {
    file: String,
    #[serde(default)]
    vars: BTreeMap<String, Value>,
}

/// A JavaScript file, run in the flow's engine: `script: scripts/make-order.js`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Script {
    /// Relative to the workspace's folder.
    pub file: String,
    /// Set before it runs, as `flow:` sets them.
    pub vars: BTreeMap<String, Value>,
}

impl StepArgs for Script {
    fn parse(v: Value) -> Result<Self, String> {
        let m: ScriptMap = match v {
            Value::String(file) => ScriptMap { file, vars: BTreeMap::new() },
            other => plain(other)?,
        };
        if m.file.trim().is_empty() {
            return Err("`script` names a file: `script: scripts/make-order.js`".into());
        }
        for name in m.vars.keys() {
            variable_name(name)?;
        }
        Ok(Script { file: m.file, vars: m.vars })
    }
    fn to_value(&self) -> Result<Value, String> {
        if self.vars.is_empty() {
            return Ok(Value::String(self.file.clone()));
        }
        let mut m = Mapping::new();
        m.insert("file".into(), self.file.clone().into());
        let vars: Mapping = self.vars.iter().map(|(k, v)| (Value::String(k.clone()), v.clone())).collect();
        m.insert("vars".into(), Value::Mapping(vars));
        Ok(Value::Mapping(m))
    }
}

/// An expression run for what it does: `eval: ${output.total = output.items.length}`.
/// What it leaves in `output` is kept for the steps after.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Eval {
    pub expression: String,
}

impl StepArgs for Eval {
    fn parse(v: Value) -> Result<Self, String> {
        expression_of(v, "eval").map(|expression| Eval { expression })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(format!("${{{}}}", self.expression)))
    }
}

/// Passes when an expression is true: `check: ${output.total == 2}`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Check {
    pub expression: String,
}

impl StepArgs for Check {
    fn parse(v: Value) -> Result<Self, String> {
        expression_of(v, "check").map(|expression| Check { expression })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(format!("${{{}}}", self.expression)))
    }
}
