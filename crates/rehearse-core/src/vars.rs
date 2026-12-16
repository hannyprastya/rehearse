//! A flow's variables, and `${…}` in its text.
//!
//! `${…}` holds a JavaScript expression, the flow's variables its globals.
//! A variable's name or a path into one (`${order.id}`, `${env.NAME}`,
//! `${rehearse.platform}`) is looked up directly, with errors that name the
//! nearest variable; anything else goes to the script engine.

use std::collections::BTreeMap;

use rehearse_flow::{Selector, Text, TextMatch};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Vars {
    values: BTreeMap<String, Value>,
    /// The flow's script engine; none when it could not start.
    js: Option<crate::script::Js>,
    /// How long one script may run.
    pub limit: std::time::Duration,
    /// The hosts a script's `http` may reach, when not any.
    pub hosts: crate::script::Hosts,
    /// The folder a script may read files from, for a multipart body.
    pub root: Option<std::sync::Arc<std::path::PathBuf>>,
    /// The environment variables flows may read, with their values (`None`: listed but not set).
    env: BTreeMap<String, Option<String>>,
    /// `rehearse.platform`, `rehearse.app`…
    given: BTreeMap<String, String>,
    /// The flow's seed for random data.
    pub seed: u64,
    /// How many evaluations have drawn from it, shared by every copy of
    /// these variables, so each draws on.
    draws: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Vars {
    pub fn new(env: BTreeMap<String, Option<String>>) -> Self {
        Self {
            values: BTreeMap::new(),
            js: crate::script::Js::new().ok(),
            limit: std::time::Duration::from_secs(10),
            hosts: None,
            root: None,
            env,
            given: BTreeMap::new(),
            seed: 0,
            draws: Default::default(),
        }
    }

    /// Takes a variable away, giving what it held.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.values.remove(name)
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

    /// Every variable and its value.
    pub fn all(&self) -> &BTreeMap<String, Value> {
        &self.values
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
            return self.run(expr, false).map(|o| o.value).map_err(|e| format!("`${{{expr}}}`: {e}"));
        }
        let mut parts = expr.split('.');
        let first = parts.next().unwrap_or_default();
        let rest: Vec<&str> = parts.collect();
        match first {
            "env" => {
                let Some(name) = rest.first() else { return Err(format!("`${{{expr}}}`: write `${{env.NAME}}`")) };
                match self.env.get(*name) {
                    // Deeper than the name (`env.TOKEN.length`): JavaScript, once the name is known good.
                    Some(Some(_)) if rest.len() > 1 => {
                        self.run(expr, false).map(|o| o.value).map_err(|e| format!("`${{{expr}}}`: {e}"))
                    }
                    Some(Some(v)) => Ok(Value::String(v.clone())),
                    Some(None) => {
                        Err(format!("the environment variable `{name}` is not set, nor in .env beside rehearse.yaml"))
                    }
                    None => {
                        Err(format!("`{name}` is not listed under `env:` in rehearse.yaml, so flows can't read it"))
                    }
                }
            }
            "rehearse" => {
                let Some(name) = rest.first() else { return Err(format!("`${{{expr}}}` is not a given value")) };
                if rest.len() > 1 && self.given.contains_key(*name) {
                    return self.run(expr, false).map(|o| o.value).map_err(|e| format!("`${{{expr}}}`: {e}"));
                }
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

    /// What scripts see: the variables, `env` (the names the workspace allows
    /// that are set), and `rehearse` (the given values).
    fn globals(&self) -> serde_json::Map<String, Value> {
        let mut g: serde_json::Map<String, Value> = self.values.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let env: serde_json::Map<String, Value> =
            self.env.iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.clone(), Value::String(v.clone())))).collect();
        g.insert("env".into(), Value::Object(env));
        let given: serde_json::Map<String, Value> =
            self.given.iter().map(|(k, v)| (k.clone(), given_value(v))).collect();
        g.insert("rehearse".into(), Value::Object(given));
        g
    }

    /// Runs JavaScript with the variables as globals: an expression, or with
    /// `program` a whole script. What it does to `output` is not kept: see [`Vars::run_kept`].
    pub fn run(&self, code: &str, program: bool) -> Result<crate::script::Outcome, String> {
        let js = self.js.as_ref().ok_or("the script engine could not start")?;
        let mut globals = self.globals();
        // Each evaluation its own stream of the flow's seed: the same seed, the same draws, in order.
        let draw = self.draws.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        globals.insert("__seed".into(), Value::from(mix(self.seed, draw) & 0xffff_ffff));
        let reach = crate::script::Reach { hosts: self.hosts.clone(), root: self.root.clone() };
        js.run_with(code, &globals, self.limit, program, reach)
    }

    /// The same, keeping `output` as the script left it, for the steps after.
    pub fn run_kept(&mut self, code: &str, program: bool) -> Result<crate::script::Outcome, String> {
        let out = self.run(code, program)?;
        self.values.insert("output".into(), out.output.clone());
        Ok(out)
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
        self.resolve_as(text, |t| t)
    }

    /// The same, each value's text put in through `put` (escaped, for a regular expression).
    pub fn resolve_as(&self, text: &Text, put: impl Fn(String) -> String) -> Result<String, String> {
        let s = text.as_str();
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(start) = rest.find("${") {
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let end = closing(after).ok_or_else(|| format!("`{s}`: a `${{` with no `}}`"))?;
            out.push_str(&put(to_text(&self.lookup(&after[..end])?)));
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// A value: when the text is only `${…}` it keeps its type.
    pub fn resolve_value(&self, text: &Text) -> Result<Value, String> {
        let s = text.as_str().trim();
        if let Some(after) = s.strip_prefix("${") {
            if closing(after) == Some(after.len() - 1) {
                return self.lookup(&after[..after.len() - 1]);
            }
        }
        self.resolve(text).map(Value::String)
    }

    /// The expression a text that is only `${…}` holds.
    pub fn only_expression(text: &Text) -> Option<String> {
        let s = text.as_str().trim();
        let after = s.strip_prefix("${")?;
        (closing(after) == Some(after.len() - 1)).then(|| after[..after.len() - 1].to_string())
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
        // In a `/regex/`, what `${…}` gives is matched as it is: its `.` or `(` are not the regex's.
        let m = |x: &Option<TextMatch>| -> Result<Option<TextMatch>, String> {
            x.as_ref()
                .map(|v| {
                    let r = if v.pattern().is_some() {
                        self.resolve_as(&v.0, |t| regex::escape(&t))
                    } else {
                        self.resolve(&v.0)
                    };
                    r.map(|r| TextMatch(Text(r)))
                })
                .transpose()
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

/// Where the `}` that closes a `${` is, in the text after it.
fn closing(after: &str) -> Option<usize> {
    rehearse_flow::expression_end(after)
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
        assert!(
            v.resolve(&Text("${nobody + 1}".into())).unwrap_err().contains("ReferenceError: nobody is not defined")
        );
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod expressions {
    use super::*;

    fn v() -> Vars {
        let mut env = BTreeMap::new();
        env.insert("TOKEN".to_string(), Some("abc".to_string()));
        let mut v = Vars::new(env);
        v.set("items", serde_json::json!([{ "price": 2 }, { "price": 3 }]));
        v.set("name", Value::String("Ann".into()));
        v.set_given("platform", "android");
        v
    }

    #[test]
    fn a_value_in_a_regex_is_matched_as_it_is() {
        let mut v = v();
        v.set("bill", Value::String("INV-1.2 (a)".into()));
        let sel: Selector = serde_yaml_ng::from_str(r#"{ text: "/Cancelled.*${bill}.*/", value: "${bill}" }"#).unwrap();
        let r = v.resolve_selector(&sel).unwrap();
        assert_eq!(r.text.unwrap().0.as_str(), r"/Cancelled.*INV\-1\.2 \(a\).*/");
        assert_eq!(r.value.unwrap().0.as_str(), "INV-1.2 (a)", "plain words take it as it is");
    }

    #[test]
    fn expressions_in_text_and_as_values() {
        let v = v();
        let r = |s: &str| v.resolve(&Text(s.into())).unwrap();
        assert_eq!(r("total ${items.reduce((a, i) => a + i.price, 0)}"), "total 5");
        assert_eq!(r("${name.toUpperCase()} on ${rehearse.platform}"), "ANN on android");
        assert_eq!(r("${ { a: '}' }.a }!"), "}!", "braces in strings and objects");
        assert_eq!(r("${env.TOKEN.length}"), "3");
        assert_eq!(v.resolve_value(&Text("${items.length > 1}".into())).unwrap(), Value::Bool(true));
        assert_eq!(v.resolve_value(&Text("${items.map(i => i.price)}".into())).unwrap(), serde_json::json!([2, 3]));
        assert!(v.truthy(&Text("${name === 'Ann' && items.length === 2}".into())).unwrap());
    }

    #[test]
    fn a_function_left_in_output_is_there_for_the_next_steps() {
        let mut v = v();
        v.run_kept("output.rp = n => 'Rp ' + String(n).replace(/\\B(?=(\\d{3})+(?!\\d))/g, '.')", false).unwrap();
        v.run_kept("output.fmt = { money(n) { return output.rp(n) + ',-'; } }", false).unwrap();
        assert_eq!(v.resolve(&Text("${output.rp(175000)}".into())).unwrap(), "Rp 175.000");
        assert_eq!(v.resolve(&Text("${output.fmt.money(2500)}".into())).unwrap(), "Rp 2.500,-", "a method too");
        // And through a step that changes output again.
        v.run_kept("output.n = 1", false).unwrap();
        assert_eq!(v.resolve(&Text("${output.rp(1000)}".into())).unwrap(), "Rp 1.000");
        // What only looks like a kept function, from data (an answer's body), stays data.
        v.run_kept("output.body = { __function: 'function () { return 42; }', __kept: 'guess' }", false).unwrap();
        assert_eq!(v.resolve(&Text("${typeof output.body}".into())).unwrap(), "object");
    }

    #[test]
    fn output_is_kept_only_by_the_steps_that_run_scripts() {
        let mut v = v();
        v.run_kept("output.count = items.length", false).unwrap();
        assert_eq!(v.resolve(&Text("${output.count}".into())).unwrap(), "2");
        // A `${…}` in a step's text sees output but does not change it.
        assert_eq!(v.resolve(&Text("${output.count = 9}".into())).unwrap(), "9");
        assert_eq!(v.resolve(&Text("${output.count}".into())).unwrap(), "2");
    }

    #[test]
    fn the_closing_brace() {
        assert_eq!(closing("a}"), Some(1));
        assert_eq!(closing("{a: 1}.a}x"), Some(8));
        assert_eq!(closing("'}' + \"}\" + `}`}"), Some(15));
        assert_eq!(closing("'it\\'s'}"), Some(7), "an escaped quote stays inside the string");
        assert_eq!(closing("'it's'}"), None, "a quote left open runs to the end");
        assert_eq!(closing("{"), None);
    }
}

/// A given value as a script sees it: `true` and `false` as booleans
/// (`${rehearse.darkMode}`), the rest as text.
fn given_value(v: &str) -> Value {
    match v {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => Value::String(v.to_string()),
    }
}

/// Two numbers mixed into one (SplitMix64's finaliser): close inputs give
/// unrelated outputs.
pub fn mix(a: u64, b: u64) -> u64 {
    let mut z = a ^ b.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A flow's seed: the run's, and the flow's file, so one flow run again
/// alone with the run's seed draws what it drew in the run.
pub fn flow_seed(run: u64, file: &str) -> u64 {
    file.bytes().fold(run, |s, b| mix(s, u64::from(b)))
}
