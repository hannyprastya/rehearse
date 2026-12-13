//! `http`: a request to the backend, with checks on its answer; and the
//! accounts requests are signed in as.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use super::shared::{StepArgs, plain, variable_name, write};
use crate::{Dur, Text};

/// The methods a request takes, as their keys in a step.
pub const METHODS: &[&str] = &["get", "post", "put", "patch", "delete", "head"];

/// A JSONPath (RFC 9535), checked when the flow is read.
fn check_path(p: &str) -> Result<(), String> {
    serde_json_path::JsonPath::parse(p).map(|_| ()).map_err(|e| format!("`{p}` is not a JSONPath: {e}"))
}

/// The method and address a map gives, under one of [`METHODS`].
fn method_of(m: &mut Mapping, what: &str) -> Result<(String, Text), String> {
    let mut found: Option<(String, Text)> = None;
    for method in METHODS {
        if let Some(v) = m.remove(*method) {
            let Value::String(url) = v else { return Err(format!("`{method}` is an address, as text")) };
            if let Some((first, _)) = &found {
                return Err(format!("{what} has one method, and this one has `{first}` and `{method}`"));
            }
            found = Some((method.to_string(), Text(url)));
        }
    }
    found.ok_or_else(|| format!("{what} needs a method and its address: `get: http://…`, or {}", METHODS.join(", ")))
}

/// A check on an answer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// A JSONPath into the answer's body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The value there equals this (`${…}` resolved in text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    /// The value there, as text, matches this regular expression, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<String>,
    /// How many values the path finds; a list's length when it finds one list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Whether the path finds anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
}

impl Expect {
    fn validate(&self) -> Result<(), String> {
        let about_path =
            self.equals.is_some() || self.matches.is_some() || self.count.is_some() || self.exists.is_some();
        match (&self.path, self.status) {
            (None, _) if about_path => return Err("`equals`, `matches`, `count` and `exists` need a `path`".into()),
            (None, None) => return Err("a check needs `status` or `path`".into()),
            (Some(_), _) if !about_path => {
                return Err("a `path` check needs `equals`, `matches`, `count` or `exists`".into());
            }
            (None, Some(_)) if about_path => {
                return Err("`equals`, `matches`, `count` and `exists` need a `path`".into());
            }
            _ => {}
        }
        if let Some(p) = &self.path {
            check_path(p)?;
        }
        if let Some(r) = &self.matches {
            regex::Regex::new(r).map_err(|e| format!("`{r}` is not a regular expression: {e}"))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct HttpRest {
    #[serde(default)]
    headers: BTreeMap<String, Text>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    account: Option<String>,
    #[serde(default)]
    within: Option<Dur>,
    #[serde(default)]
    timeout: Option<Dur>,
    #[serde(default)]
    expect: Vec<Expect>,
    #[serde(default)]
    save: BTreeMap<String, String>,
}

/// A request, with checks on its answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Http {
    /// `get`, `post`…
    pub method: String,
    pub url: Text,
    pub headers: BTreeMap<String, Text>,
    /// Sent as JSON when it is a map or a list; as text when it is text.
    pub body: Option<Value>,
    /// The account the request is signed in as.
    pub account: Option<String>,
    /// Asked again, a second apart, until every check holds or this long has passed.
    pub within: Option<Dur>,
    /// One request's limit: 30 s when not given.
    pub timeout: Option<Dur>,
    pub expect: Vec<Expect>,
    /// Variables to set from the answer, each from a JSONPath.
    pub save: BTreeMap<String, String>,
}

impl StepArgs for Http {
    fn parse(v: Value) -> Result<Self, String> {
        let Value::Mapping(mut m) = v else {
            return Err("`http` is a map: `http: { get: http://…, expect: [ { status: 200 } ] }`".into());
        };
        let (method, url) = method_of(&mut m, "`http`")?;
        let rest: HttpRest = plain(Value::Mapping(m))?;
        for e in &rest.expect {
            e.validate()?;
        }
        for (name, path) in &rest.save {
            variable_name(name)?;
            check_path(path)?;
        }
        Ok(Http {
            method,
            url,
            headers: rest.headers,
            body: rest.body,
            account: rest.account,
            within: rest.within,
            timeout: rest.timeout,
            expect: rest.expect,
            save: rest.save,
        })
    }

    fn to_value(&self) -> Result<Value, String> {
        let mut m = Mapping::new();
        m.insert(self.method.clone().into(), self.url.0.clone().into());
        if !self.headers.is_empty() {
            m.insert("headers".into(), write(&self.headers)?);
        }
        if let Some(b) = &self.body {
            m.insert("body".into(), b.clone());
        }
        if let Some(a) = &self.account {
            m.insert("account".into(), a.clone().into());
        }
        if let Some(w) = &self.within {
            m.insert("within".into(), w.to_string().into());
        }
        if let Some(t) = &self.timeout {
            m.insert("timeout".into(), t.to_string().into());
        }
        if !self.expect.is_empty() {
            m.insert("expect".into(), write(&self.expect)?);
        }
        if !self.save.is_empty() {
            m.insert("save".into(), write(&self.save)?);
        }
        Ok(Value::Mapping(m))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountRest {
    #[serde(default)]
    headers: BTreeMap<String, Text>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    header: Option<String>,
}

/// How requests sign in as someone: the sign-in request, and what of its
/// answer to send with each request after it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Account {
    pub method: String,
    pub url: Text,
    pub headers: BTreeMap<String, Text>,
    /// The sign-in body: always masked in results.
    pub body: Option<Value>,
    /// A JSONPath to the token in the answer. Without it, the answer's cookies are sent instead.
    pub token: Option<String>,
    /// The header the token goes in, as it is; without it, `Authorization: Bearer <token>`.
    pub header: Option<String>,
}

impl Serialize for Account {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = Mapping::new();
        m.insert(self.method.clone().into(), self.url.0.clone().into());
        if !self.headers.is_empty() {
            m.insert("headers".into(), write(&self.headers).map_err(serde::ser::Error::custom)?);
        }
        if let Some(b) = &self.body {
            m.insert("body".into(), b.clone());
        }
        if let Some(t) = &self.token {
            m.insert("token".into(), t.clone().into());
        }
        if let Some(h) = &self.header {
            m.insert("header".into(), h.clone().into());
        }
        Value::Mapping(m).serialize(s)
    }
}

impl<'de> Deserialize<'de> for Account {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let Value::Mapping(mut m) = Value::deserialize(d)? else {
            return Err(D::Error::custom("an account is a map: `{ post: http://…/login, body: {…}, token: $.token }`"));
        };
        let (method, url) = method_of(&mut m, "an account").map_err(D::Error::custom)?;
        let rest: AccountRest = plain(Value::Mapping(m)).map_err(D::Error::custom)?;
        if let Some(t) = &rest.token {
            check_path(t).map_err(D::Error::custom)?;
        }
        if rest.header.is_some() && rest.token.is_none() {
            return Err(D::Error::custom("`header` says where the `token` goes: give `token` too"));
        }
        Ok(Account { method, url, headers: rest.headers, body: rest.body, token: rest.token, header: rest.header })
    }
}
