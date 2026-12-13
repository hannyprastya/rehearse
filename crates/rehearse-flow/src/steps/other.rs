use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use super::shared::{StepArgs, plain, variable_name, write};
use crate::{Command, Condition, Dur, Step};

/// A picture, kept in the results under the name given.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Screenshot {
    pub name: String,
}

impl Screenshot {
    /// A name is a relative path of plain parts, so a picture can only land
    /// inside the results folder.
    pub fn check_name(name: &str) -> Result<(), String> {
        let bad = || {
            format!(
                "`{name}` can't be a screenshot's name: use letters, digits, `-`, `_` and `.`, with `/` between folders"
            )
        };
        if name.is_empty() || name.len() > 200 || name.starts_with('/') || name.ends_with('/') {
            return Err(bad());
        }
        for part in name.split('/') {
            let plain = !part.is_empty()
                && part != "."
                && part != ".."
                && !part.starts_with('.')
                && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !plain {
                return Err(bad());
            }
        }
        Ok(())
    }
}

impl StepArgs for Screenshot {
    fn parse(v: Value) -> Result<Self, String> {
        let Value::String(name) = v else {
            return Err("`screenshot` takes the picture's name, such as `screenshot: receipt`".into());
        };
        Screenshot::check_name(&name)?;
        Ok(Screenshot { name })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(self.name.clone()))
    }
}

/// A plain pause.
#[derive(Debug, Clone, PartialEq)]
pub struct Wait {
    pub length: Dur,
}

impl StepArgs for Wait {
    fn parse(v: Value) -> Result<Self, String> {
        let length: Dur = plain(v)?;
        if length.0 > std::time::Duration::from_secs(600) {
            return Err(
                "`wait` is for short pauses, up to 10m; to wait for something, use `see` with a `timeout`".into()
            );
        }
        Ok(Wait { length })
    }
    fn to_value(&self) -> Result<Value, String> {
        write(&self.length)
    }
}

/// `offline` or `online`, for the app's own HTTP.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub online: bool,
}

impl StepArgs for Network {
    fn parse(v: Value) -> Result<Self, String> {
        match v.as_str() {
            Some("offline") => Ok(Network { online: false }),
            Some("online") => Ok(Network { online: true }),
            _ => Err("`network` is `offline` or `online`".into()),
        }
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(if self.online { "online" } else { "offline" }.into()))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunMap {
    command: Command,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cwd: Option<String>,
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    into: Option<String>,
}

/// A command, run to its end; what it prints into a variable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Run {
    pub command: Command,
    pub cwd: Option<String>,
    pub into: Option<String>,
}

impl StepArgs for Run {
    fn parse(v: Value) -> Result<Self, String> {
        let run = match v {
            Value::Mapping(ref m) if m.contains_key("command") => {
                let r: RunMap = plain(v)?;
                Run { command: r.command, cwd: r.cwd, into: r.into }
            }
            other => Run { command: plain(other)?, cwd: None, into: None },
        };
        run.command.validate()?;
        if let Some(n) = &run.into {
            variable_name(n)?;
        }
        Ok(run)
    }
    fn to_value(&self) -> Result<Value, String> {
        if self.cwd.is_none() && self.into.is_none() {
            return write(&self.command);
        }
        write(&RunMap { command: self.command.clone(), cwd: self.cwd.clone(), into: self.into.clone() })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepeatMap {
    #[serde(default)]
    times: Option<u32>,
    #[serde(default, rename = "while")]
    while_: Option<Value>,
    steps: Vec<Step>,
}

/// Steps, `times` over, or while a condition holds (capped by `times`).
#[derive(Debug, Clone, PartialEq)]
pub struct Repeat {
    pub times: Option<u32>,
    pub while_: Option<Condition>,
    pub steps: Vec<Step>,
}

impl Repeat {
    /// With only `while`, a loop stops after this many rounds and fails.
    pub const WHILE_CAP: u32 = 1000;
}

impl StepArgs for Repeat {
    fn parse(v: Value) -> Result<Self, String> {
        let r: RepeatMap = plain(v)?;
        if r.times.is_none() && r.while_.is_none() {
            return Err("`repeat` needs `times`, `while`, or both".into());
        }
        if r.steps.is_empty() {
            return Err("`repeat` needs `steps`".into());
        }
        let while_ = match r.while_ {
            Some(w) => Some(serde_yaml_ng::from_value::<ConditionValue>(w).map_err(|e| e.to_string())?.0),
            None => None,
        };
        Ok(Repeat { times: r.times, while_, steps: r.steps })
    }
    fn to_value(&self) -> Result<Value, String> {
        let mut m = Mapping::new();
        if let Some(t) = self.times {
            m.insert("times".into(), t.into());
        }
        if let Some(w) = &self.while_ {
            m.insert("while".into(), condition_value(w)?);
        }
        m.insert("steps".into(), steps_value(&self.steps)?);
        Ok(Value::Mapping(m))
    }
    fn inner_steps(&self) -> &[Step] {
        &self.steps
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RetryMap {
    times: u32,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    file: Option<String>,
}

/// Steps (or a steps file's) tried again when they fail, up to `times` more.
#[derive(Debug, Clone, PartialEq)]
pub struct Retry {
    pub times: u32,
    pub steps: Vec<Step>,
    /// A steps file, in place of `steps`.
    pub file: Option<String>,
}

impl StepArgs for Retry {
    fn parse(v: Value) -> Result<Self, String> {
        let r: RetryMap = plain(v)?;
        if !(1..=10).contains(&r.times) {
            return Err("`retry` takes `times` from 1 to 10".into());
        }
        match (r.steps.is_empty(), &r.file) {
            (true, None) => return Err("`retry` needs `steps`, or a steps `file`".into()),
            (false, Some(_)) => return Err("`retry` takes `steps` or `file`, not both".into()),
            _ => {}
        }
        Ok(Retry { times: r.times, steps: r.steps, file: r.file })
    }
    fn to_value(&self) -> Result<Value, String> {
        let mut m = Mapping::new();
        m.insert("times".into(), self.times.into());
        match &self.file {
            Some(f) => {
                m.insert("file".into(), f.clone().into());
            }
            None => {
                m.insert("steps".into(), steps_value(&self.steps)?);
            }
        }
        Ok(Value::Mapping(m))
    }
    fn inner_steps(&self) -> &[Step] {
        &self.steps
    }
}

pub(crate) fn steps_value(steps: &[Step]) -> Result<Value, String> {
    Ok(Value::Sequence(steps.iter().map(Step::to_value).collect::<Result<_, _>>()?))
}

fn condition_value(c: &Condition) -> Result<Value, String> {
    if c.see.is_none() && c.not_see.is_none() && c.platform.is_none() {
        if let Some(e) = &c.expression {
            return Ok(Value::String(e.0.clone()));
        }
    }
    write(c)
}

/// A condition, read through the same rules as `when:`.
struct ConditionValue(Condition);

impl<'de> Deserialize<'de> for ConditionValue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        crate::step::condition_from_value(v).map(ConditionValue).map_err(serde::de::Error::custom)
    }
}
