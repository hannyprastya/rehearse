use std::collections::BTreeMap;

use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};

use super::other::steps_value;
use super::shared::{StepArgs, plain, variable_name};
use crate::{FlowError, Step, StepKind};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct FlowMap {
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    vars: BTreeMap<String, Value>,
}

/// Steps from a steps file, or written in place, with variables set first:
/// `flow: shared/sign-in.yaml`, `flow: { file: shared/sign-in.yaml, vars: { pin: "1234" } }`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowStep {
    /// A steps file, relative to the workspace's folder.
    pub file: Option<String>,
    /// Steps written in place, when there is no file.
    pub steps: Vec<Step>,
    /// Set before the steps run, and still set after. They win over the file's own `vars`.
    pub vars: BTreeMap<String, Value>,
}

impl StepArgs for FlowStep {
    fn parse(v: Value) -> Result<Self, String> {
        let m: FlowMap = match v {
            Value::String(file) => FlowMap { file: Some(file), steps: Vec::new(), vars: BTreeMap::new() },
            other => plain(other)?,
        };
        match (&m.file, m.steps.is_empty()) {
            (None, true) => {
                return Err("`flow` names a steps file (`flow: shared/sign-in.yaml`) or holds `steps`".into());
            }
            (Some(_), false) => return Err("`flow` takes a `file` or `steps`, not both".into()),
            _ => {}
        }
        for name in m.vars.keys() {
            variable_name(name)?;
        }
        Ok(FlowStep { file: m.file, steps: m.steps, vars: m.vars })
    }

    fn to_value(&self) -> Result<Value, String> {
        if self.vars.is_empty() {
            if let Some(f) = &self.file {
                return Ok(Value::String(f.clone()));
            }
        }
        let mut m = Mapping::new();
        if let Some(f) = &self.file {
            m.insert("file".into(), f.clone().into());
        } else {
            m.insert("steps".into(), steps_value(&self.steps)?);
        }
        if !self.vars.is_empty() {
            let vars: Mapping = self.vars.iter().map(|(k, v)| (Value::String(k.clone()), v.clone())).collect();
            m.insert("vars".into(), Value::Mapping(vars));
        }
        Ok(Value::Mapping(m))
    }

    fn inner_steps(&self) -> &[Step] {
        &self.steps
    }
}

/// A steps file: steps another flow calls with `flow:`, with defaults for the
/// variables they use. It names no app, so it is not a flow, and `rehearse
/// test` leaves it out when it finds it in a folder of flows.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepsFile {
    /// What the steps do, for people.
    #[serde(default)]
    pub name: Option<String>,
    /// Used when a variable has no value yet: the caller's, and the flow's, win.
    #[serde(default)]
    pub vars: BTreeMap<String, Value>,
    pub steps: Vec<Step>,
}

impl StepsFile {
    pub fn from_yaml(text: &str) -> Result<StepsFile, FlowError> {
        let s: StepsFile = serde_yaml_ng::from_str(text).map_err(|e| FlowError::from_yaml(&e))?;
        if s.steps.is_empty() {
            return Err(FlowError::new("a steps file needs at least one step"));
        }
        for name in s.vars.keys() {
            variable_name(name).map_err(FlowError::new)?;
        }
        Ok(s)
    }

    /// Whether a YAML file is a steps file rather than a flow: it has `steps`
    /// and names no app.
    pub fn is_steps_file(text: &str) -> bool {
        let Ok(Value::Mapping(m)) = serde_yaml_ng::from_str::<Value>(text) else { return false };
        m.contains_key("steps") && !m.contains_key("app") && !m.contains_key("apps")
    }
}

/// The steps files these steps call, at any depth inside them (not inside the files).
pub fn files_called(steps: &[Step]) -> Vec<String> {
    let mut out = Vec::new();
    for s in steps {
        match &s.kind {
            StepKind::FlowStep(f) => out.extend(f.file.clone()),
            StepKind::Retry(r) => out.extend(r.file.clone()),
            _ => {}
        }
        out.extend(files_called(s.kind.inner_steps()));
    }
    out
}
