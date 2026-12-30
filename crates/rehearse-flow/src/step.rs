use std::collections::BTreeMap;

use serde::de::value::MapAccessDeserializer;
use serde::de::{Error as _, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use serde_yaml_ng::{Mapping, Value};

use crate::steps::*;
use crate::{Dur, Selector, Show, Text};

/// Declares every step verb once. From this list come the `StepKind` type
/// the rest of the code matches on, the parser, and the list of verbs that
/// the CLI, MCP and the docs show. A verb with no file in the core's
/// `steps/` does not compile, because the core's match would have a gap.
macro_rules! steps {
    ($($verb:literal => $name:ident),* $(,)?) => {
        /// What a step does: its verb and the verb's own arguments.
        #[derive(Debug, Clone, PartialEq)]
        pub enum StepKind { $($name($name)),* }

        impl StepKind {
            /// Every verb, as a flow spells it.
            pub const VERBS: &'static [&'static str] = &[$($verb),*];

            pub fn verb(&self) -> &'static str {
                match self { $(StepKind::$name(_) => $verb),* }
            }

            fn parse(verb: &str, args: Value) -> Result<Self, String> {
                match verb {
                    $($verb => <$name as StepArgs>::parse(args).map(StepKind::$name),)*
                    other => Err(unknown_verb(other)),
                }
            }

            fn args_value(&self) -> Result<Value, String> {
                match self { $(StepKind::$name(a) => a.to_value(),)* }
            }

            /// The steps this one holds (`repeat`, `retry`), for checks that walk a flow.
            pub fn inner_steps(&self) -> &[Step] {
                match self { $(StepKind::$name(a) => a.inner_steps(),)* }
            }
        }
    };
}

steps! {
    "tap" => Tap,
    "doubleTap" => DoubleTap,
    "longPress" => LongPress,
    "swipe" => Swipe,
    "scroll" => Scroll,
    "setText" => SetText,
    "chooseFile" => ChooseFile,
    "type" => Type,
    "erase" => Erase,
    "key" => Key,
    "see" => See,
    "notSee" => NotSee,
    "read" => Read,
    "screenshot" => Screenshot,
    "matchScreenshot" => MatchScreenshot,
    "wait" => Wait,
    "network" => Network,
    "run" => Run,
    "repeat" => Repeat,
    "retry" => Retry,
    "flow" => FlowStep,
    "http" => Http,
    "script" => Script,
    "eval" => Eval,
    "check" => Check,
    "launch" => Launch,
    "stop" => Stop,
    "kill" => Kill,
    "clearState" => ClearState,
    "openLink" => OpenLink,
    "back" => Back,
    "permissions" => Permissions,
    "location" => Location,
    "travel" => Travel,
    "orientation" => Orientation,
    "darkMode" => DarkMode,
    "window" => Window,
    "addMedia" => AddMedia,
    "clipboard" => Clipboard,
    "hideKeyboard" => HideKeyboard,
    "paste" => Paste,
    "ai" => Ai,
    "system" => System,
}

impl StepKind {
    /// The platforms that can do this step, where not all of them can. The device steps among them are
    /// what each platform's `device_steps` lists.
    pub fn only_on(&self) -> Option<&'static [&'static str]> {
        match self {
            StepKind::Back(_) | StepKind::Orientation(_) | StepKind::AddMedia(_) => Some(&["android"]),
            StepKind::Location(_) | StepKind::Travel(_) | StepKind::Permissions(_) => Some(&["android", "ios"]),
            StepKind::DarkMode(_) => Some(&["windows", "macos", "android", "ios"]),
            StepKind::Window(_) => Some(&["windows", "macos", "android", "web"]),
            StepKind::ChooseFile(_) => Some(&["web"]),
            _ => None,
        }
    }

    /// The selectors this step holds itself (not those of the steps it holds,
    /// except a `system:` step's one), so they can be read or rewritten.
    pub fn selectors_mut(&mut self) -> Vec<&mut Selector> {
        let mut out: Vec<&mut Selector> = Vec::new();
        match self {
            StepKind::Tap(a) => out.push(&mut a.selector),
            StepKind::DoubleTap(a) => out.push(&mut a.selector),
            StepKind::LongPress(a) => out.push(&mut a.selector),
            StepKind::Swipe(a) => out.extend(a.from.as_mut()),
            StepKind::Scroll(a) => {
                out.push(&mut a.area);
                out.extend(a.until.as_mut());
            }
            StepKind::SetText(a) => out.push(&mut a.selector),
            StepKind::ChooseFile(a) => out.push(&mut a.selector),
            StepKind::See(a) => out.push(&mut a.selector),
            StepKind::NotSee(a) => out.push(&mut a.selector),
            StepKind::Read(a) => out.push(&mut a.selector),
            StepKind::Screenshot(a) => out.extend(a.of.as_mut()),
            StepKind::MatchScreenshot(a) => out.extend(a.of.as_mut()),
            StepKind::System(System::Step(inner)) => out.extend(inner.kind.selectors_mut()),
            StepKind::Type(_)
            | StepKind::Erase(_)
            | StepKind::Key(_)
            | StepKind::Wait(_)
            | StepKind::Network(_)
            | StepKind::Run(_)
            | StepKind::Repeat(_)
            | StepKind::Retry(_)
            | StepKind::FlowStep(_)
            | StepKind::Http(_)
            | StepKind::Script(_)
            | StepKind::Eval(_)
            | StepKind::Check(_)
            | StepKind::Launch(_)
            | StepKind::Stop(_)
            | StepKind::Kill(_)
            | StepKind::ClearState(_)
            | StepKind::OpenLink(_)
            | StepKind::Back(_)
            | StepKind::Permissions(_)
            | StepKind::Location(_)
            | StepKind::Travel(_)
            | StepKind::Orientation(_)
            | StepKind::DarkMode(_)
            | StepKind::Window(_)
            | StepKind::AddMedia(_)
            | StepKind::Clipboard(_)
            | StepKind::HideKeyboard(_)
            | StepKind::Paste(_)
            | StepKind::Ai(_)
            | StepKind::System(System::Pin(_) | System::Dismiss(_)) => {}
        }
        out.retain(|s| !s.is_empty());
        out
    }
}

fn unknown_verb(verb: &str) -> String {
    let nearest = StepKind::VERBS
        .iter()
        .map(|v| (strsim::jaro_winkler(&verb.to_lowercase(), &v.to_lowercase()), *v))
        .filter(|(score, _)| *score > 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    match nearest {
        Some((_, v)) => format!("`{verb}` is not a step. Did you mean `{v}`?"),
        None => format!("`{verb}` is not a step. The steps are: {}", StepKind::VERBS.join(", ")),
    }
}

/// When a step runs. Every key given must hold.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Condition {
    /// Something matches now (looked at once, not waited for).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub see: Option<Selector>,
    /// Nothing matches now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_see: Option<Selector>,
    /// `windows`, `macos`, `linux`, `android`, `ios` or `web`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// A `${…}` expression that must be true.
    #[serde(default, rename = "true", skip_serializing_if = "Option::is_none")]
    pub expression: Option<Text>,
}

pub(crate) fn condition_from_value(v: Value) -> Result<Condition, String> {
    Condition::from_value(v)
}

impl Condition {
    fn from_value(v: Value) -> Result<Self, String> {
        match v {
            // `when: ${attempts < 3}`
            Value::String(s) => Ok(Condition { expression: Some(Text(s)), ..Default::default() }),
            v @ Value::Mapping(_) => {
                let c: Condition = serde_yaml_ng::from_value(v).map_err(|e| e.to_string())?;
                if c == Condition::default() {
                    return Err("a condition needs `see`, `notSee`, `platform` or an expression".into());
                }
                for s in [&c.see, &c.not_see].into_iter().flatten() {
                    s.validate()?;
                }
                Ok(c)
            }
            other => Err(format!("a condition is a map or a `${{…}}` expression, not {}", crate::values::kind(&other))),
        }
    }
}

/// One step of a flow: a verb, and the keys beside it that say how it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub kind: StepKind,
    /// Which app, when the flow has several.
    pub on: Option<String>,
    /// How long to wait for the step's selector.
    pub timeout: Option<Dur>,
    /// How long to let the screen settle first.
    pub settle: Option<Dur>,
    /// Only when this holds; skipped otherwise.
    pub when: Option<Condition>,
    /// Its name in the report, in place of its values.
    pub label: Option<String>,
    /// A failure is a warning, and the flow goes on.
    pub optional: bool,
    /// What a guide says for the step (`rehearse guide`): a step without it is left out.
    pub say: Option<Say>,
    /// How the guide shows it.
    pub show: Option<Show>,
}

impl Step {
    /// The keys that may sit beside a step's verb.
    pub const MODIFIERS: &'static [&'static str] =
        &["on", "timeout", "settle", "when", "label", "optional", "say", "show"];

    pub fn new(kind: StepKind) -> Self {
        Step {
            kind,
            on: None,
            timeout: None,
            settle: None,
            when: None,
            label: None,
            optional: false,
            say: None,
            show: None,
        }
    }

    pub(crate) fn from_mapping(map: Mapping) -> Result<Self, String> {
        let mut verb: Option<(String, Value)> = None;
        let mut step_on = None;
        let mut timeout = None;
        let mut settle = None;
        let mut when = None;
        let mut label = None;
        let mut optional = false;
        let mut say = None;
        let mut show = None;
        for (k, v) in map {
            let Value::String(key) = k else { return Err("a step's keys are words".into()) };
            match key.as_str() {
                "on" => step_on = Some(string(v, "on")?),
                "timeout" => timeout = Some(dur(v, "timeout")?),
                "settle" => settle = Some(dur(v, "settle")?),
                "when" => when = Some(Condition::from_value(v)?),
                "label" => label = Some(string(v, "label")?),
                "say" => say = Some(Say::of("say", v)?),
                "show" => show = Some(Show::from_value(v)?),
                "optional" => {
                    optional = match v {
                        Value::Bool(b) => b,
                        _ => return Err("`optional` is true or false".into()),
                    }
                }
                _ => {
                    if let Some((first, _)) = &verb {
                        if [first.as_str(), &key] == ["flow", "vars"] || [first.as_str(), &key] == ["vars", "flow"] {
                            return Err("`vars` goes inside `flow`, not beside it: \
                                        `flow: { file: shared/sign-in.yaml, vars: { pin: \"0000\" } }`"
                                .into());
                        }
                        return Err(format!(
                            "a step has one verb, and this one has `{first}` and `{key}`. Beside the verb go only: {}",
                            Step::MODIFIERS.join(", ")
                        ));
                    }
                    verb = Some((key, v));
                }
            }
        }
        let Some((verb, args)) = verb else {
            return Err(format!("this step has no verb. The steps are: {}", StepKind::VERBS.join(", ")));
        };
        let kind = StepKind::parse(&verb, args)
            .map_err(|e| if e.starts_with('`') && e.contains("is not a step") { e } else { format!("{verb}: {e}") })?;
        Ok(Step { kind, on: step_on, timeout, settle, when, label, optional, say, show })
    }

    /// The step as a flow would write it.
    pub fn to_value(&self) -> Result<Value, String> {
        let mut map = Mapping::new();
        if let Some(on) = &self.on {
            map.insert("on".into(), on.clone().into());
        }
        map.insert(self.kind.verb().into(), self.kind.args_value()?);
        if let Some(t) = &self.timeout {
            map.insert("timeout".into(), t.to_string().into());
        }
        if let Some(t) = &self.settle {
            map.insert("settle".into(), t.to_string().into());
        }
        if let Some(w) = &self.when {
            map.insert("when".into(), serde_yaml_ng::to_value(w).map_err(|e| e.to_string())?);
        }
        if let Some(l) = &self.label {
            map.insert("label".into(), l.clone().into());
        }
        if self.optional {
            map.insert("optional".into(), true.into());
        }
        if let Some(s) = &self.say {
            map.insert("say".into(), s.to_value());
        }
        if let Some(s) = &self.show {
            map.insert("show".into(), s.to_value()?);
        }
        Ok(Value::Mapping(map))
    }
}

fn string(v: Value, key: &str) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s),
        other => Err(format!("`{key}` is text, not {}", crate::values::kind(&other))),
    }
}

fn dur(v: Value, key: &str) -> Result<Dur, String> {
    serde_yaml_ng::from_value(v).map_err(|e| format!("`{key}`: {e}"))
}

impl<'de> Deserialize<'de> for Step {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StepVisitor)
    }
}

/// Reads a step where it stands: what is wrong with it is told while its own map is read, so the
/// error's line is the step's, and not that of the list it is in.
struct StepVisitor;

impl StepVisitor {
    fn not_one<E: serde::de::Error>(v: &Value) -> Result<Step, E> {
        Err(E::custom(format!(
            "a step is a map with one verb, such as `tap: {{ id: pay }}`, not {}",
            crate::values::kind(v)
        )))
    }
}

impl<'de> Visitor<'de> for StepVisitor {
    type Value = Step;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a step: a map with one verb, such as `tap: { id: pay }`")
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Step, A::Error> {
        let map = Mapping::deserialize(MapAccessDeserializer::new(map))?;
        Step::from_mapping(map).map_err(A::Error::custom)
    }
    fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Step, E> {
        Self::not_one(&s.into())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Step, E> {
        Self::not_one(&Value::Null)
    }
    fn visit_bool<E: serde::de::Error>(self, b: bool) -> Result<Step, E> {
        Self::not_one(&b.into())
    }
    fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Step, E> {
        Self::not_one(&n.into())
    }
    fn visit_i64<E: serde::de::Error>(self, n: i64) -> Result<Step, E> {
        Self::not_one(&n.into())
    }
    fn visit_f64<E: serde::de::Error>(self, n: f64) -> Result<Step, E> {
        Self::not_one(&n.into())
    }
    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<Step, A::Error> {
        Self::not_one(&Value::Sequence(Vec::new()))
    }
}

impl Serialize for Step {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.to_value().map_err(serde::ser::Error::custom)?;
        let Value::Mapping(map) = v else { return Err(serde::ser::Error::custom("a step writes as a map")) };
        let mut out = s.serialize_map(Some(map.len()))?;
        for (k, v) in &map {
            out.serialize_entry(k, v)?;
        }
        out.end()
    }
}

/// What a guide says for a step: Markdown, with `${…}` resolved and
/// `${label}` the words of the element the step touched, as the app showed them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    /// The same words in every language.
    Words(String),
    /// Words per language: `{ en: Enter your PIN., de: Geben Sie Ihre PIN ein. }`.
    PerLanguage(BTreeMap<String, String>),
    /// A key from the app's translation files: `{ t: guide.enterPin }`.
    Key(String),
}

impl Say {
    /// From what `key` holds.
    pub(crate) fn of(key: &str, v: Value) -> Result<Say, String> {
        let bad = || format!("`{key}` is Markdown, words per language (`{{ en: …, de: … }}`), or `{{ t: key }}`");
        match v {
            Value::String(s) => Ok(Say::Words(s)),
            Value::Mapping(m) => {
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    let (Value::String(k), Value::String(v)) = (k, v) else { return Err(bad()) };
                    out.insert(k, v);
                }
                if out.len() == 1 {
                    if let Some(key) = out.get("t") {
                        return Ok(Say::Key(key.clone()));
                    }
                }
                if out.is_empty() { Err(bad()) } else { Ok(Say::PerLanguage(out)) }
            }
            _ => Err(bad()),
        }
    }

    pub(crate) fn to_value(&self) -> Value {
        match self {
            Say::Words(s) => Value::String(s.clone()),
            Say::Key(k) => {
                let mut m = Mapping::new();
                m.insert("t".into(), k.clone().into());
                Value::Mapping(m)
            }
            Say::PerLanguage(by) => {
                let mut m = Mapping::new();
                for (k, v) in by {
                    m.insert(k.clone().into(), v.clone().into());
                }
                Value::Mapping(m)
            }
        }
    }
}
