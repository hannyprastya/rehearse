use serde_yaml_ng::Value;

use super::input::Key;
use super::shared::StepArgs;
use crate::{Step, StepKind, Text};

/// A step for the device's outside driver, which sees and touches what the
/// operating system shows over the app: a permission dialog, the PIN pad.
#[derive(Debug, Clone, PartialEq)]
pub enum System {
    /// `system: pin` types the PIN the flow's `devices:` declares;
    /// `system: { pin: "0000" }` types this one.
    Pin(Option<Text>),
    /// An ordinary step, done on what the system shows:
    /// `system: { tap: { id: "android:id/button1" } }`.
    Step(Box<Step>),
    /// `system: { dismiss: anr }` answers a dialog the system shows over an app.
    Dismiss(Dialog),
}

/// A dialog the system shows over an app, that `dismiss` answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    /// "App isn't responding": answered with Wait, so the app goes on.
    Anr,
}

impl Dialog {
    pub const NAMES: &'static [&'static str] = &["anr"];

    pub fn name(self) -> &'static str {
        match self {
            Dialog::Anr => "anr",
        }
    }
}

impl System {
    /// The verbs a `system:` step can hold.
    pub const VERBS: &'static [&'static str] = &[
        "tap",
        "longPress",
        "swipe",
        "scroll",
        "setText",
        "type",
        "erase",
        "key",
        "see",
        "notSee",
        "read",
        "screenshot",
        "network",
    ];
}

impl StepArgs for System {
    fn parse(v: Value) -> Result<Self, String> {
        let map = match v {
            Value::String(s) if s == "pin" => return Ok(System::Pin(None)),
            Value::Mapping(m) => m,
            other => {
                return Err(format!(
                    "`system` holds `pin`, or one step such as `{{ tap: {{ id: … }} }}`, not {}",
                    crate::values::kind(&other)
                ));
            }
        };
        if map.len() == 1 {
            if let Some(pin) = map.get("pin") {
                return match pin {
                    Value::String(s) => Ok(System::Pin(Some(Text(s.clone())))),
                    Value::Number(n) => Ok(System::Pin(Some(Text(n.to_string())))),
                    other => Err(format!("`pin` is text, such as \"1234\", not {}", crate::values::kind(other))),
                };
            }
        }
        if map.len() == 1 {
            if let Some(d) = map.get("dismiss") {
                return match d {
                    Value::String(s) if s == "anr" => Ok(System::Dismiss(Dialog::Anr)),
                    _ => Err(format!("`dismiss` answers a dialog the system shows: {}", Dialog::NAMES.join(", "))),
                };
            }
        }
        // The device's own keys (`lock`, `volumeUp`) are pressed only here.
        if map.len() == 1 {
            if let Some(Value::String(k)) = map.get("key") {
                if Key::DEVICE.contains(&k.as_str()) {
                    return Ok(System::Step(Box::new(Step::new(StepKind::Key(Key { key: k.clone() })))));
                }
            }
        }
        let step = Step::from_mapping(map)?;
        if step != Step::new(step.kind.clone()) {
            return Err(format!(
                "`on`, `timeout`, `when`, `label` and the rest go beside `system`, not inside it: \
                 `- system: {{ {}: … }}` then `  timeout: 5s`",
                step.kind.verb()
            ));
        }
        if !System::VERBS.contains(&step.kind.verb()) {
            return Err(format!(
                "`{}` can't be a system step. A system step is one of: {}, `pin` or `dismiss`",
                step.kind.verb(),
                System::VERBS.join(", ")
            ));
        }
        Ok(System::Step(Box::new(step)))
    }

    fn to_value(&self) -> Result<Value, String> {
        match self {
            System::Pin(None) => Ok(Value::String("pin".into())),
            System::Pin(Some(t)) => {
                let mut m = serde_yaml_ng::Mapping::new();
                m.insert("pin".into(), t.0.clone().into());
                Ok(Value::Mapping(m))
            }
            System::Step(s) => s.to_value(),
            System::Dismiss(d) => {
                let mut m = serde_yaml_ng::Mapping::new();
                m.insert("dismiss".into(), d.name().into());
                Ok(Value::Mapping(m))
            }
        }
    }
}

impl System {
    /// The step held, if it is one.
    pub fn step(&self) -> Option<&Step> {
        match self {
            System::Step(s) => Some(s),
            System::Pin(_) | System::Dismiss(_) => None,
        }
    }
}
