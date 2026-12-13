use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::shared::{StepArgs, plain, variable_name, write};
use crate::Text;

/// A step a model judges, from the screen's picture and its tree: what no
/// selector can say. The workspace's `ai:` names the model.
#[derive(Debug, Clone, PartialEq)]
pub enum Ai {
    /// Passes when the model finds this true of the screen.
    See(Text),
    /// Passes when the model finds nothing cut off, overlapping, unreadable or untranslated.
    NoDefects,
    /// What the model reads off the screen, into a variable.
    Read { what: Text, into: String },
}

#[derive(Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AiMap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    see: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    no_defects: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    read: Option<String>,
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    into: Option<String>,
}

impl StepArgs for Ai {
    fn parse(v: Value) -> Result<Self, String> {
        const FORMS: &str =
            "`ai` takes one of `{ see: \"what is true\" }`, `{ noDefects: true }` or `{ read: \"what\", as: name }`";
        let m: AiMap = plain(v).map_err(|e| format!("{FORMS}: {e}"))?;
        match (m.see, m.no_defects, m.read, m.into) {
            (Some(s), None, None, None) if !s.trim().is_empty() => Ok(Ai::See(Text(s))),
            (None, Some(true), None, None) => Ok(Ai::NoDefects),
            (None, None, Some(r), Some(into)) if !r.trim().is_empty() => {
                variable_name(&into)?;
                Ok(Ai::Read { what: Text(r), into })
            }
            (None, None, Some(_), None) => Err("`ai: { read: … }` needs `as:`, the variable it goes into".into()),
            _ => Err(FORMS.into()),
        }
    }

    fn to_value(&self) -> Result<Value, String> {
        let m = match self {
            Ai::See(t) => AiMap { see: Some(t.0.clone()), ..Default::default() },
            Ai::NoDefects => AiMap { no_defects: Some(true), ..Default::default() },
            Ai::Read { what, into } => {
                AiMap { read: Some(what.0.clone()), into: Some(into.clone()), ..Default::default() }
            }
        };
        write(&m)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(yaml: &str) -> Result<Ai, String> {
        Ai::parse(serde_yaml_ng::from_str(yaml).unwrap())
    }

    #[test]
    fn the_three_forms_and_nothing_else() {
        assert_eq!(
            parse("{ see: the receipt lists two items }").unwrap(),
            Ai::See(Text("the receipt lists two items".into()))
        );
        assert_eq!(parse("{ noDefects: true }").unwrap(), Ai::NoDefects);
        assert_eq!(
            parse("{ read: the order number, as: order }").unwrap(),
            Ai::Read { what: Text("the order number".into()), into: "order".into() }
        );
        assert!(parse("{ read: the order number }").unwrap_err().contains("needs `as:`"));
        assert!(parse("{ see: a, noDefects: true }").is_err(), "one form at a time");
        assert!(parse("{ noDefects: false }").is_err());
        assert!(parse("{ look: x }").is_err());
        for yaml in ["{ see: x }", "{ noDefects: true }", "{ read: y, as: v }"] {
            let a = parse(yaml).unwrap();
            assert_eq!(Ai::parse(a.to_value().unwrap()).unwrap(), a, "round trip");
        }
    }
}
