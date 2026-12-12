//! A flow's variables, and `${…}` in its text.
//!
//! `${…}` will hold any JavaScript expression once the script engine is in.
//! Until then it holds a variable's name, a path into it (`${order.id}`),
//! an environment variable the workspace allows (`${env.NAME}`), or a given
//! value (`${rehearse.platform}`); anything else is refused, by name, so no
//! flow comes to depend on a half-made language.

use std::collections::BTreeMap;

use rehearse_flow::{Selector, Text, TextMatch};
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct Vars {
    values: BTreeMap<String, Value>,
    /// The environment variables flows may read, with their values (`None`: listed but not set).
    env: BTreeMap<String, Option<String>>,
    /// `rehearse.platform`, `rehearse.app`…
    given: BTreeMap<String, String>,
}

impl Vars {
    pub fn new(env: BTreeMap<String, Option<String>>) -> Self {
        Self { values: BTreeMap::new(), env, given: BTreeMap::new() }
    }

    pub fn set(&mut self, name: &str, value: Value) {
        self.values.insert(name.into(), value);
    }

    pub fn set_given(&mut self, name: &str, value: &str) {
        self.given.insert(name.into(), value.into());
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// Looks up what `${…}` holds.
    pub fn lookup(&self, expr: &str) -> Result<Value, String> {
        let expr = expr.trim();
        let is_path = !expr.is_empty()
            && expr.split('.').all(|p| {
                let mut c = p.chars();
                c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
                    && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
            });
        if !is_path {
            return Err(format!(
                "`${{{expr}}}` is an expression; for now `${{…}}` holds a variable's name, such as `${{server}}` (expressions come with the script engine)"
            ));
        }
        let mut parts = expr.split('.');
        let first = parts.next().unwrap_or_default();
        let rest: Vec<&str> = parts.collect();
        match first {
            "env" => {
                let [name] = rest.as_slice() else { return Err(format!("`${{{expr}}}`: write `${{env.NAME}}`")) };
                match self.env.get(*name) {
                    Some(Some(v)) => Ok(Value::String(v.clone())),
                    Some(None) => Err(format!("the environment variable `{name}` is not set")),
                    None => {
                        Err(format!("`{name}` is not listed under `env:` in rehearse.yaml, so flows can't read it"))
                    }
                }
            }
            "rehearse" => {
                let [name] = rest.as_slice() else { return Err(format!("`${{{expr}}}` is not a given value")) };
                self.given
                    .get(*name)
                    .map(|v| Value::String(v.clone()))
                    .ok_or_else(|| format!("`rehearse.{name}` is not a given value; there are: {}", self.given_names()))
            }
            _ => {
                let mut v = self
                    .values
                    .get(first)
                    .ok_or_else(|| format!("`{first}` is not a variable here{}", self.suggest(first)))?;
                for p in &rest {
                    v = v.get(*p).ok_or_else(|| format!("`${{{expr}}}`: `{p}` is not in it"))?;
                }
                Ok(v.clone())
            }
        }
    }

    fn given_names(&self) -> String {
        self.given.keys().map(|k| format!("rehearse.{k}")).collect::<Vec<_>>().join(", ")
    }

    fn suggest(&self, name: &str) -> String {
        let best = self
            .values
            .keys()
            .map(|k| (strsim::jaro_winkler(k, name), k))
            .filter(|(s, _)| *s > 0.8)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, k)) => format!(". Did you mean `{k}`?"),
            None if self.values.is_empty() => String::new(),
            None => format!(". The variables are: {}", self.values.keys().cloned().collect::<Vec<_>>().join(", ")),
        }
    }

    /// Text with every `${…}` replaced.
    pub fn resolve(&self, text: &Text) -> Result<String, String> {
        let s = text.as_str();
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(start) = rest.find("${") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = after.find('}').ok_or_else(|| format!("`{s}`: a `${{` with no `}}`"))?;
            out.push_str(&to_text(&self.lookup(&after[..end])?));
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// A value: when the text is only `${…}` it keeps its type.
    pub fn resolve_value(&self, text: &Text) -> Result<Value, String> {
        let s = text.as_str().trim();
        if let Some(inner) = s.strip_prefix("${").and_then(|x| x.strip_suffix('}')) {
            if !inner.contains("${") && !inner.contains('}') {
                return self.lookup(inner);
            }
        }
        self.resolve(text).map(Value::String)
    }

    /// Whether `${…}` holds something true.
    pub fn truthy(&self, text: &Text) -> Result<bool, String> {
        Ok(match self.resolve_value(text)? {
            Value::Null => false,
            Value::Bool(b) => b,
            Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
            Value::String(s) => !s.is_empty() && s != "false",
            Value::Array(a) => !a.is_empty(),
            Value::Object(_) => true,
        })
    }

    /// A selector with every `${…}` in it replaced.
    pub fn resolve_selector(&self, s: &Selector) -> Result<Selector, String> {
        let t = |x: &Option<Text>| -> Result<Option<Text>, String> {
            x.as_ref().map(|v| self.resolve(v).map(Text)).transpose()
        };
        let m = |x: &Option<TextMatch>| -> Result<Option<TextMatch>, String> {
            x.as_ref().map(|v| self.resolve(&v.0).map(|r| TextMatch(Text(r)))).transpose()
        };
        let b = |x: &Option<Box<Selector>>| -> Result<Option<Box<Selector>>, String> {
            x.as_ref().map(|v| self.resolve_selector(v).map(Box::new)).transpose()
        };
        Ok(Selector {
            id: t(&s.id)?,
            t: t(&s.t)?,
            text: m(&s.text)?,
            role: t(&s.role)?,
            value: m(&s.value)?,
            below: b(&s.below)?,
            above: b(&s.above)?,
            left_of: b(&s.left_of)?,
            right_of: b(&s.right_of)?,
            inside: b(&s.inside)?,
            contains: b(&s.contains)?,
            ..s.clone()
        })
    }
}

/// A value as the text that stands for it.
pub fn to_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

/// A YAML value as JSON, for `vars:`.
pub fn from_yaml(v: &serde_yaml_ng::Value) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn vars() -> Vars {
        let mut env = BTreeMap::new();
        env.insert("TOKEN".to_string(), Some("abc".to_string()));
        env.insert("UNSET".to_string(), None);
        let mut v = Vars::new(env);
        v.set("server", Value::String("http://localhost:8080".into()));
        v.set("order", serde_json::json!({ "id": 41, "paid": true }));
        v.set("count", serde_json::json!(0));
        v.set_given("platform", "windows");
        v
    }

    #[test]
    fn text_is_resolved() {
        let v = vars();
        assert_eq!(v.resolve(&Text("${server}/health".into())).unwrap(), "http://localhost:8080/health");
        assert_eq!(
            v.resolve(&Text("order ${order.id} on ${rehearse.platform}".into())).unwrap(),
            "order 41 on windows"
        );
        assert_eq!(v.resolve(&Text("Bearer ${env.TOKEN}".into())).unwrap(), "Bearer abc");
        assert_eq!(v.resolve(&Text("no vars".into())).unwrap(), "no vars");
    }

    #[test]
    fn a_whole_value_keeps_its_type() {
        let v = vars();
        assert_eq!(v.resolve_value(&Text("${order.id}".into())).unwrap(), serde_json::json!(41));
        assert!(v.truthy(&Text("${order.paid}".into())).unwrap());
        assert!(!v.truthy(&Text("${count}".into())).unwrap());
    }

    #[test]
    fn errors_name_the_fix() {
        let v = vars();
        assert!(v.resolve(&Text("${sever}".into())).unwrap_err().contains("Did you mean `server`?"));
        assert!(v.resolve(&Text("${env.HOME}".into())).unwrap_err().contains("not listed under `env:`"));
        assert!(v.resolve(&Text("${env.UNSET}".into())).unwrap_err().contains("is not set"));
        assert!(v.resolve(&Text("${count + 1}".into())).unwrap_err().contains("is an expression"));
        assert!(v.resolve(&Text("${server".into())).unwrap_err().contains("no `}`"));
        assert!(v.resolve(&Text("${rehearse.nope}".into())).unwrap_err().contains("rehearse.platform"));
    }

    #[test]
    fn selectors_are_resolved_inside_relations() {
        let v = vars();
        let s: Selector =
            serde_yaml_ng::from_str("{ id: \"row-${order.id}\", below: { text: \"${rehearse.platform}\" } }").unwrap();
        let r = v.resolve_selector(&s).unwrap();
        assert_eq!(r.id.unwrap().as_str(), "row-41");
        assert_eq!(r.below.unwrap().text.unwrap().0.as_str(), "windows");
    }
}
