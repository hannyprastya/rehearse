//! Environments: where the same flows run (`dev`, `stg`, `prod`), and what
//! differs there. Written in the workspace's file under `environments:`, or
//! each in a file of its own beside it (`rehearse.stg.yaml`): the same either way.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::{FlowError, Workspace};

/// Which flows run, by their tags.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagFilter {
    /// Only flows with one of these; with none here, any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// No flows with any of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

impl TagFilter {
    pub fn is_empty(&self) -> bool {
        *self == TagFilter::default()
    }

    /// Why a flow with these tags does not run, when it does not.
    pub fn leaves_out(&self, tags: &[String]) -> Option<String> {
        if let Some(t) = tags.iter().find(|t| self.exclude.contains(t)) {
            return Some(format!("flows tagged `{t}` are excluded"));
        }
        if self.include.is_empty() || tags.iter().any(|t| self.include.contains(t)) {
            return None;
        }
        Some(format!(
            "only flows tagged {} run",
            self.include.iter().map(|t| format!("`{t}`")).collect::<Vec<_>>().join(" or ")
        ))
    }
}

fn yes() -> bool {
    true
}

/// What differs in one environment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    /// Over the workspace's own, by name; a flow's win over these.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "TagFilter::is_empty")]
    pub tags: TagFilter,
    /// Whether an agent may take steps here. With `false` it can look, and not act.
    #[serde(default = "yes")]
    pub agents: bool,
}

impl Default for Environment {
    fn default() -> Self {
        Environment { vars: BTreeMap::new(), tags: TagFilter::default(), agents: true }
    }
}

impl Environment {
    /// The keys one may hold.
    pub const KEYS: &'static [&'static str] = &["vars", "tags", "agents"];

    /// Reads the text of an environment's own file. An empty one changes nothing.
    pub fn from_yaml(text: &str) -> Result<Environment, FlowError> {
        let read: Option<Environment> = serde_yaml_ng::from_str(text).map_err(|e| told(FlowError::from_yaml(&e)))?;
        let e = read.unwrap_or_default();
        e.validate().map_err(FlowError::new)?;
        Ok(e)
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.vars.keys().try_for_each(|name| crate::steps::check_variable_name(name))
    }

    /// Whether a name can be an environment's: it is part of a file's, and typed in a shell.
    pub fn check_name(name: &str) -> Result<(), String> {
        let ok = !name.is_empty()
            && !name.starts_with('-')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok { Ok(()) } else { Err(format!("`{name}` can't be an environment's name: use letters, digits, - and _")) }
    }
}

/// An unknown key here is most often a setting of the whole workspace's: say where it goes.
fn told(mut e: FlowError) -> FlowError {
    if e.message.contains("unknown field") {
        e.message.push_str(". An environment holds only these; any other setting goes at the top of rehearse.yaml");
    }
    e
}

/// The environment a run was given, once chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub name: String,
    pub tags: TagFilter,
    pub agents: bool,
}

impl Workspace {
    /// The environment to use: the one asked for, else the workspace's `environment:`, else the only
    /// one. With several and none chosen it is never guessed. `None` when the workspace has none.
    pub fn pick_environment(&self, asked: Option<&str>) -> Result<Option<String>, String> {
        let names = || self.environments.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
        match asked.or(self.environment.as_deref()) {
            Some(n) if self.environments.contains_key(n) => Ok(Some(n.to_string())),
            Some(n) if self.environments.is_empty() => Err(format!(
                "no environment `{n}`: this workspace has none. Write one under `environments:` in rehearse.yaml, or in rehearse.{n}.yaml beside it"
            )),
            Some(n) => Err(format!("no environment `{n}`: this workspace has {}", names())),
            None if self.environments.len() > 1 => Err(format!(
                "which environment? Choose one with --environment ({}), or set `environment:` in rehearse.yaml",
                names()
            )),
            None => Ok(self.environments.keys().next().cloned()),
        }
    }

    /// The workspace as it is in one of its environments: its variables over the workspace's.
    pub fn in_environment(mut self, name: &str) -> Result<Workspace, String> {
        let e = self.environments.get(name).cloned().ok_or_else(|| format!("no environment `{name}`"))?;
        self.vars.extend(e.vars);
        self.chosen = Some(Chosen { name: name.to_string(), tags: e.tags, agents: e.agents });
        Ok(self)
    }

    /// Why a flow with these tags does not run, when it does not: by the environment's tags, which
    /// nothing lifts, or by the workspace's.
    pub fn leaves_out(&self, tags: &[String]) -> Option<String> {
        let here =
            self.chosen.as_ref().and_then(|c| c.tags.leaves_out(tags).map(|why| format!("on {}, {why}", c.name)));
        here.or_else(|| self.tags.leaves_out(tags))
    }

    /// Whether an agent may take steps.
    pub fn agents(&self) -> bool {
        self.chosen.as_ref().is_none_or(|c| c.agents)
    }

    /// The variables some environments have and others lack, with no value of the workspace's own to
    /// stand in: forgotten, most likely.
    pub fn uneven_variables(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, e) in &self.environments {
            for (other, o) in &self.environments {
                for v in o.vars.keys().filter(|v| !e.vars.contains_key(*v) && !self.vars.contains_key(*v)) {
                    let line = format!("environment `{name}` has no `{v}`");
                    if !out.iter().any(|l: &String| l.starts_with(&line)) {
                        out.push(format!("{line}, which `{other}` has"));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const WS: &str = "vars: { site: shared, lang: en }\nenvironments:\n  dev:\n    vars: { site: dev }\n  prod:\n    vars: { site: prod, extra: x }\n    tags: { include: [smoke], exclude: [writes] }\n    agents: false\n";

    fn tags(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn an_environments_variables_lie_over_the_workspaces() {
        let ws = Workspace::from_yaml(WS).unwrap().in_environment("prod").unwrap();
        assert_eq!(ws.vars["site"], Value::from("prod"));
        assert_eq!(ws.vars["lang"], Value::from("en"));
        assert!(!ws.agents());
        assert!(Workspace::from_yaml(WS).unwrap().in_environment("dev").unwrap().agents());
    }

    #[test]
    fn one_is_asked_for_or_set_or_the_only_one_and_never_guessed() {
        let ws = Workspace::from_yaml(WS).unwrap();
        assert_eq!(ws.pick_environment(Some("prod")).unwrap().as_deref(), Some("prod"));
        let e = ws.pick_environment(None).unwrap_err();
        assert!(e.contains("dev, prod") && e.contains("--environment"), "{e}");
        let e = ws.pick_environment(Some("stg")).unwrap_err();
        assert!(e.contains("no environment `stg`") && e.contains("dev, prod"), "{e}");
        let set = Workspace::from_yaml(&format!("environment: dev\n{WS}")).unwrap();
        assert_eq!(set.pick_environment(None).unwrap().as_deref(), Some("dev"));
        assert_eq!(set.pick_environment(Some("prod")).unwrap().as_deref(), Some("prod"), "asked wins");
        let only = Workspace::from_yaml("environments: { dev: {} }").unwrap();
        assert_eq!(only.pick_environment(None).unwrap().as_deref(), Some("dev"));
        assert_eq!(Workspace::default().pick_environment(None), Ok(None));
        assert!(Workspace::default().pick_environment(Some("dev")).is_err());
    }

    #[test]
    fn tags_only_narrow_and_say_why() {
        let mut ws = Workspace::from_yaml(WS).unwrap().in_environment("prod").unwrap();
        assert_eq!(ws.leaves_out(&tags(&["smoke"])), None);
        assert_eq!(ws.leaves_out(&tags(&["slow"])).unwrap(), "on prod, only flows tagged `smoke` run");
        assert_eq!(ws.leaves_out(&tags(&["smoke", "writes"])).unwrap(), "on prod, flows tagged `writes` are excluded");
        // What a command line asks for replaces the workspace's own, and lifts nothing of the environment's.
        ws.tags = TagFilter { include: tags(&["slow"]), exclude: Vec::new() };
        assert!(ws.leaves_out(&tags(&["slow"])).unwrap().starts_with("on prod"));
        assert_eq!(ws.leaves_out(&tags(&["smoke"])).unwrap(), "only flows tagged `slow` run");
    }

    #[test]
    fn a_file_of_its_own_reads_as_the_same_thing() {
        let own = Environment::from_yaml(
            "vars: { site: prod, extra: x }\ntags:\n  include: [smoke]\n  exclude: [writes]\nagents: false\n",
        );
        assert_eq!(own.unwrap(), Workspace::from_yaml(WS).unwrap().environments["prod"]);
        assert_eq!(Environment::from_yaml("# nothing yet\n").unwrap(), Environment::default());
        let e = Environment::from_yaml("apps: {}").unwrap_err().to_string();
        assert!(e.contains("unknown field `apps`") && e.contains("top of rehearse.yaml"), "{e}");
    }

    #[test]
    fn a_forgotten_variable_is_found() {
        let ws = Workspace::from_yaml(WS).unwrap();
        assert_eq!(ws.uneven_variables(), ["environment `dev` has no `extra`, which `prod` has"]);
    }
}
