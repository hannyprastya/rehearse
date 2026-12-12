use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::shared::{NoArgs, StepArgs, join, need_selector, split, variable_name, write};
use crate::Selector;

/// Passes when something matches, within the timeout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct See {
    pub selector: Selector,
}

impl StepArgs for See {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, NoArgs {}) = split(v, &[])?;
        need_selector(&selector, "see")?;
        Ok(See { selector })
    }
    fn to_value(&self) -> Result<Value, String> {
        write(&self.selector)
    }
}

/// Passes when nothing matches, within the timeout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NotSee {
    pub selector: Selector,
}

impl StepArgs for NotSee {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, NoArgs {}) = split(v, &[])?;
        need_selector(&selector, "notSee")?;
        Ok(NotSee { selector })
    }
    fn to_value(&self) -> Result<Value, String> {
        write(&self.selector)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AsArgs {
    #[serde(rename = "as")]
    name: String,
}

/// What an element shows, into a variable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Read {
    pub selector: Selector,
    pub into: String,
}

impl StepArgs for Read {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, a): (Selector, AsArgs) = split(v, &["as"]).map_err(|e| {
            if e.contains("missing field `as`") { "`read` needs `as`: the variable to put it in".into() } else { e }
        })?;
        need_selector(&selector, "read")?;
        variable_name(&a.name)?;
        Ok(Read { selector, into: a.name })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.selector, &AsArgs { name: self.into.clone() })
    }
}
