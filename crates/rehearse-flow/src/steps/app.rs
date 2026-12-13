//! Steps on the app itself, not on what it shows: starting it again,
//! stopping it, its stored data, a link into it, its permissions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use super::shared::{StepArgs, plain, write};
use crate::{Permission, Text};

/// A verb that takes nothing: `- stop:` or `- stop: {}`.
pub(crate) fn nothing(v: Value, verb: &str) -> Result<(), String> {
    match v {
        Value::Null => Ok(()),
        Value::Mapping(m) if m.is_empty() => Ok(()),
        _ => Err(format!(
            "`{verb}` takes nothing: write `- {verb}:`, and `on:` beside it when the flow has several apps"
        )),
    }
}

pub(crate) fn empty() -> Value {
    Value::Mapping(Mapping::new())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Launch {
    /// Its stored data cleared first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear_state: bool,
    /// Its own arguments this time, in place of its block's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<Vec<Text>>,
}

impl StepArgs for Launch {
    fn parse(v: Value) -> Result<Self, String> {
        match v {
            Value::Null => Ok(Launch::default()),
            other => plain(other),
        }
    }
    fn to_value(&self) -> Result<Value, String> {
        write(self)
    }
}

macro_rules! bare {
    ($($name:ident => $verb:literal: $doc:literal),* $(,)?) => {$(
        #[doc = $doc]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub struct $name;

        impl StepArgs for $name {
            fn parse(v: Value) -> Result<Self, String> {
                nothing(v, $verb).map(|()| $name)
            }
            fn to_value(&self) -> Result<Value, String> {
                Ok(empty())
            }
        }
    )*};
}

bare! {
    Stop => "stop": "Closes the app.",
    Kill => "kill": "Ends the app's process as the system would under pressure (Android: sent to the background, then ended), to test what it restores.",
    ClearState => "clearState": "Stops the app and clears what it stored, until a `launch`.",
    Back => "back": "The device's back button (Android).",
}

/// A link opened on the device, such as a deep link into the app: `openLink: "myapp://orders/42"`.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenLink {
    pub link: Text,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkMap {
    link: Text,
}

impl StepArgs for OpenLink {
    fn parse(v: Value) -> Result<Self, String> {
        let link = match v {
            Value::String(s) => Text(s),
            other => plain::<LinkMap>(other)?.link,
        };
        if link.0.trim().is_empty() {
            return Err("`openLink` needs a link, such as \"myapp://orders/42\"".into());
        }
        Ok(OpenLink { link })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(self.link.0.clone()))
    }
}

/// Answers given to permissions mid-flow: `permissions: { camera: deny }`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Permissions {
    pub answers: BTreeMap<String, Permission>,
}

impl StepArgs for Permissions {
    fn parse(v: Value) -> Result<Self, String> {
        let answers: BTreeMap<String, Permission> = plain(v)?;
        if answers.is_empty() {
            return Err("`permissions` lists at least one: `{ camera: allow }`".into());
        }
        Ok(Permissions { answers })
    }
    fn to_value(&self) -> Result<Value, String> {
        write(&self.answers)
    }
}
