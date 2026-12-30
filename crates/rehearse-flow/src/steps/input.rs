use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::shared::{StepArgs, join, need_selector, plain, split, write};
use crate::{Selector, Text};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToArgs {
    to: Text,
}

/// Replaces a field's text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SetText {
    pub selector: Selector,
    pub to: Text,
}

impl StepArgs for SetText {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, a): (Selector, ToArgs) = split(v, &["to"]).map_err(|e| {
            if e.contains("missing field `to`") {
                "`setText` needs `to`: the text to put in the field".into()
            } else {
                e
            }
        })?;
        need_selector(&selector, "setText")?;
        Ok(SetText { selector, to: a.to })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.selector, &ToArgs { to: self.to.clone() })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileArgs {
    file: Value,
}

/// Chooses files for a web page's file field, named by the field or by what a person taps to choose
/// one: `chooseFile: { id: upload, file: fixtures/import.xlsx }`, or a list of them.
#[derive(Debug, Clone, PartialEq)]
pub struct ChooseFile {
    pub selector: Selector,
    /// Named from the workspace's folder.
    pub files: Vec<Text>,
}

impl StepArgs for ChooseFile {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, a): (Selector, FileArgs) = split(v, &["file"]).map_err(|e| {
            if e.contains("missing field `file`") {
                "`chooseFile` needs `file`: the file to choose, named from the workspace's folder".into()
            } else {
                e
            }
        })?;
        need_selector(&selector, "chooseFile")?;
        let files: Vec<Text> = match a.file {
            Value::String(s) => vec![Text(s)],
            other => plain(other).unwrap_or_default(),
        };
        if files.is_empty() || files.iter().any(|f| f.0.trim().is_empty()) {
            return Err("`chooseFile`: `file` takes a file, or a list of them".into());
        }
        Ok(ChooseFile { selector, files })
    }
    fn to_value(&self) -> Result<Value, String> {
        let file = match self.files.as_slice() {
            [one] => Value::String(one.0.clone()),
            many => write(&many)?,
        };
        join(&self.selector, &FileArgs { file })
    }
}

/// Types into the field that has the focus.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Type {
    pub text: Text,
}

impl StepArgs for Type {
    fn parse(v: Value) -> Result<Self, String> {
        let text: Text = super::shared::plain(v).map_err(|_| "`type` takes the text to type".to_string())?;
        Ok(Type { text })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(self.text.0.clone()))
    }
}

/// Removes characters before the cursor in the focused field.
#[derive(Debug, Clone, PartialEq)]
pub struct Erase {
    pub count: u32,
}

impl Erase {
    pub const DEFAULT: u32 = 50;
}

impl StepArgs for Erase {
    fn parse(v: Value) -> Result<Self, String> {
        match v {
            Value::Null => Ok(Erase { count: Erase::DEFAULT }),
            Value::Number(n) => match n.as_u64() {
                Some(c @ 1..=10_000) => Ok(Erase { count: c as u32 }),
                _ => Err(format!("`erase` takes how many characters, 1 to 10000, not {n}")),
            },
            _ => Err("`erase` takes how many characters to remove, such as `erase: 4`".into()),
        }
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::Number(self.count.into()))
    }
}

/// A key or shortcut, inside the app: `enter`, `tab`, `escape`, `ctrl+s`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Key {
    pub key: String,
}

impl Key {
    pub const NAMED: &'static [&'static str] = &[
        "enter",
        "tab",
        "escape",
        "backspace",
        "delete",
        "space",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageUp",
        "pageDown",
    ];
    pub const MODIFIERS: &'static [&'static str] = &["ctrl", "shift", "alt", "meta"];
    /// The device's own keys, which only `system:` steps press.
    pub const DEVICE: &'static [&'static str] =
        &["back", "power", "lock", "wake", "volumeUp", "volumeDown", "menu", "recents"];
}

impl StepArgs for Key {
    fn parse(v: Value) -> Result<Self, String> {
        let Value::String(key) = v else { return Err("`key` takes a key's name, such as `enter` or `ctrl+s`".into()) };
        let parts: Vec<&str> = key.split('+').collect();
        let (last, mods) = parts.split_last().ok_or("`key` is empty")?;
        for m in mods {
            if !Key::MODIFIERS.contains(m) {
                return Err(format!("`{m}` is not a modifier: use {}", Key::MODIFIERS.join(", ")));
            }
        }
        let single = last.chars().count() == 1;
        if !single && !Key::NAMED.contains(last) && !is_function_key(last) {
            return Err(format!(
                "`{last}` is not a key: use a single character, f1 to f12, or one of {}{}",
                Key::NAMED.join(", "),
                if Key::DEVICE.contains(last) {
                    ". The device's own keys go in a `system:` step: `system: { key: lock }`"
                } else {
                    ""
                }
            ));
        }
        Ok(Key { key })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(self.key.clone()))
    }
}

fn is_function_key(k: &str) -> bool {
    k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n))
}
