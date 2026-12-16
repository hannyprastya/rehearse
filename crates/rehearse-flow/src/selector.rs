use serde::{Deserialize, Serialize};

use crate::Text;

/// What a selector's `text` must match: the label's words, or a regular
/// expression written between slashes (`/Total: .*/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TextMatch(pub Text);

impl TextMatch {
    /// The regular expression, when the text is written between slashes.
    pub fn pattern(&self) -> Option<&str> {
        let s = self.0.as_str();
        (s.len() >= 2 && s.starts_with('/') && s.ends_with('/')).then(|| &s[1..s.len() - 1])
    }
}

/// A selector: which element a step means. Every key given must hold.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selector {
    /// The identifier the app gave the element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Text>,
    /// A translation key: the words that key gives in the app's language now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<Text>,
    /// The label: the whole of it, or any one of its lines, trimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<TextMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<Box<Selector>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<Box<Selector>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_of: Option<Box<Selector>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right_of: Option<Box<Selector>>,
    /// Under another selector's element, at any depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<Box<Selector>>,
    /// Over another selector's element, at any depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contains: Option<Box<Selector>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f64>,
    /// Which one, from 0, when several match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// In a session only: the element a `tree` listed under this ref.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

impl Selector {
    pub fn is_empty(&self) -> bool {
        *self == Selector::default()
    }

    /// The keys a selector may have, for messages and for telling a step's
    /// arguments from its selector.
    pub const KEYS: &'static [&'static str] = &[
        "id",
        "t",
        "text",
        "role",
        "value",
        "enabled",
        "checked",
        "focused",
        "selected",
        "below",
        "above",
        "leftOf",
        "rightOf",
        "inside",
        "contains",
        "width",
        "height",
        "tolerance",
        "index",
        "ref",
    ];

    /// Checks what serde can't: regular expressions compile; `ref` is alone.
    pub fn validate(&self) -> Result<(), String> {
        for m in [&self.text, &self.value].into_iter().flatten() {
            if let Some(p) = m.pattern() {
                // What `${…}` gives is put in when the step runs, as plain text: checked here as a letter.
                let shape = crate::values::replace_expressions(p, |_| "x".into())
                    .ok_or_else(|| format!("`/{p}/`: a `${{` with no `}}`"))?;
                regex::Regex::new(&shape).map_err(|e| format!("`/{p}/` is not a regular expression: {e}"))?;
            }
        }
        if self.reference.is_some() {
            let mut only_ref = self.clone();
            only_ref.reference = None;
            if !only_ref.is_empty() {
                return Err("`ref` names one element by itself: give no other selector keys with it".into());
            }
        }
        for inner in [&self.below, &self.above, &self.left_of, &self.right_of, &self.inside, &self.contains]
            .into_iter()
            .flatten()
        {
            inner.validate()?;
        }
        Ok(())
    }

    /// A short description, for messages: `id=pay`, `t=till.pay text="Pay"`.
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(r) = &self.reference {
            parts.push(format!("ref={r}"));
        }
        if let Some(v) = &self.id {
            parts.push(format!("id={v}"));
        }
        if let Some(v) = &self.t {
            parts.push(format!("t={v}"));
        }
        if let Some(v) = &self.text {
            parts.push(format!("text={:?}", v.0.as_str()));
        }
        if let Some(v) = &self.role {
            parts.push(format!("role={v}"));
        }
        if let Some(v) = &self.value {
            parts.push(format!("value={:?}", v.0.as_str()));
        }
        for (name, v) in [
            ("enabled", self.enabled),
            ("checked", self.checked),
            ("focused", self.focused),
            ("selected", self.selected),
        ] {
            if let Some(v) = v {
                parts.push(format!("{name}={v}"));
            }
        }
        for (name, inner) in [
            ("below", &self.below),
            ("above", &self.above),
            ("leftOf", &self.left_of),
            ("rightOf", &self.right_of),
            ("inside", &self.inside),
            ("contains", &self.contains),
        ] {
            if let Some(inner) = inner {
                parts.push(format!("{name}({})", inner.describe()));
            }
        }
        if let Some(i) = self.index {
            parts.push(format!("index={i}"));
        }
        if parts.is_empty() { "(any element)".into() } else { parts.join(" ") }
    }
}
