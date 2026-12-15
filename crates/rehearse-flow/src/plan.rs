//! Plans: named sets of flows, each with what it runs with, written in the
//! workspace's file under `plans:`. `rehearse test --plan smoke` runs one, and
//! Studio has a button for each.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::{TagFilter, Workspace};

/// One plan: which flows, and what they run with. What the command line says wins over it, and it
/// wins over the rest of the workspace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Its flows: files, folders or globs, from the workspace's folder, as the workspace's `flows`.
    pub flows: Vec<String>,
    /// Which of them run, by their tags, in place of the workspace's.
    #[serde(default, skip_serializing_if = "TagFilter::is_empty")]
    pub tags: TagFilter,
    /// The environment it runs in, unless one is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// The platform, when more than one could run a flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Which real device each name in its flows' `devices:` is, as `--device` says: `phone: emulator-5554`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<String, String>,
    /// Over the workspace's and the environment's; a flow's and `--var` win over these.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, Value>,
    /// Flows that run first, in this order, in place of the workspace's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// How many more times a flow that failed runs, in place of the workspace's `retries`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
}

impl Plan {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.flows.is_empty() {
            return Err("`flows` needs at least one file, folder or pattern".into());
        }
        if let Some(p) = self.platform.as_deref().filter(|p| !Workspace::PLATFORMS.contains(p)) {
            return Err(format!("`platform: {p}` is not a platform: {}", Workspace::PLATFORMS.join(", ")));
        }
        for (name, serial) in &self.devices {
            if serial.is_empty() {
                return Err(format!("device `{name}` needs a serial, such as emulator-5554"));
            }
        }
        self.vars.keys().try_for_each(|name| crate::steps::check_variable_name(name))
    }

    /// Whether a name can be a plan's: it is typed in a shell.
    pub fn check_name(name: &str) -> Result<(), String> {
        let ok = !name.is_empty()
            && !name.starts_with('-')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok { Ok(()) } else { Err(format!("`{name}` can't be a plan's name: use letters, digits, - and _")) }
    }
}

impl Workspace {
    /// The workspace as one of its plans has it: its flows, tags, platform and order in place of the
    /// workspace's, and its environment the default. Its variables go on once the environment is
    /// chosen, with [`Workspace::with_plan_vars`], so that they win over the environment's.
    pub fn with_plan(mut self, name: &str) -> Result<Workspace, String> {
        let Some(plan) = self.plans.get(name).cloned() else {
            let names = self.plans.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
            return Err(if names.is_empty() {
                format!("no plan `{name}`: this workspace has none. Write one under `plans:` in rehearse.yaml")
            } else {
                format!("no plan `{name}`: this workspace has {names}")
            });
        };
        self.flows = plan.flows;
        if !plan.tags.is_empty() {
            self.tags = plan.tags;
        }
        if plan.environment.is_some() {
            self.environment = plan.environment;
        }
        if plan.platform.is_some() {
            self.platform = plan.platform;
        }
        if !plan.order.is_empty() {
            self.order = plan.order;
        }
        if let Some(r) = plan.retries {
            self.retries = r;
        }
        self.plan = Some(name.to_string());
        Ok(self)
    }

    /// The plan's variables over those the workspace has now, its environment's included.
    pub fn with_plan_vars(mut self) -> Workspace {
        if let Some(plan) = self.plan.as_ref().and_then(|p| self.plans.get(p)) {
            let vars = plan.vars.clone();
            self.vars.extend(vars);
        }
        self
    }

    /// The devices the plan names, as `--device` takes them: `name=serial`.
    pub fn plan_devices(&self) -> Vec<String> {
        let plan = self.plan.as_ref().and_then(|p| self.plans.get(p));
        plan.into_iter().flat_map(|p| p.devices.iter().map(|(n, s)| format!("{n}={s}"))).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const WS: &str = "flows: [\"flows/**/*.yaml\"]\nvars: { site: shared, lang: en }\ntags: { exclude: [slow] }\nplatform: web\nenvironments:\n  dev:\n    vars: { site: dev }\n  prod:\n    vars: { site: prod }\n    tags: { include: [smoke] }\nenvironment: dev\nplans:\n  login:\n    flows: [flows/login]\n  smoke:\n    flows: [\"flows/**/*.yaml\"]\n    tags: { include: [smoke] }\n    environment: prod\n    platform: android\n    devices: { phone: emulator-5554 }\n    vars: { site: planned, extra: x }\n    order: [sign-in]\n    retries: 2\n";

    #[test]
    fn a_plan_takes_the_place_of_what_it_names_and_leaves_the_rest() {
        let ws = Workspace::from_yaml(WS).unwrap().with_plan("login").unwrap();
        assert_eq!(ws.flows, ["flows/login"]);
        assert_eq!(ws.tags.exclude, ["slow"], "the workspace's tags, where the plan has none");
        assert_eq!(ws.platform.as_deref(), Some("web"));
        assert_eq!(ws.environment.as_deref(), Some("dev"));
        assert_eq!(ws.plan.as_deref(), Some("login"));
        assert!(ws.plan_devices().is_empty());

        let ws = Workspace::from_yaml(WS).unwrap().with_plan("smoke").unwrap();
        assert_eq!(ws.tags.include, ["smoke"]);
        assert!(ws.tags.exclude.is_empty(), "the plan's tags replace the workspace's");
        assert_eq!(ws.platform.as_deref(), Some("android"));
        assert_eq!(ws.environment.as_deref(), Some("prod"));
        assert_eq!(ws.order, ["sign-in"]);
        assert_eq!(ws.retries, 2, "the plan's, over the workspace's none");
        assert_eq!(ws.plan_devices(), ["phone=emulator-5554"]);
    }

    #[test]
    fn its_variables_win_over_the_environments() {
        let ws = Workspace::from_yaml(WS).unwrap().with_plan("smoke").unwrap();
        let name = ws.pick_environment(None).unwrap().unwrap();
        let ws = ws.in_environment(&name).unwrap().with_plan_vars();
        assert_eq!(ws.vars["site"], Value::from("planned"));
        assert_eq!(ws.vars["extra"], Value::from("x"));
        assert_eq!(ws.vars["lang"], Value::from("en"));
    }

    #[test]
    fn an_environment_asked_for_wins_and_its_tags_still_narrow() {
        let ws = Workspace::from_yaml(WS).unwrap().with_plan("login").unwrap();
        let name = ws.pick_environment(Some("prod")).unwrap().unwrap();
        let ws = ws.in_environment(&name).unwrap();
        assert_eq!(ws.leaves_out(&["slow".to_string()]).unwrap(), "on prod, only flows tagged `smoke` run");
    }

    #[test]
    fn an_unknown_plan_is_named_with_those_there_are() {
        let e = Workspace::from_yaml(WS).unwrap().with_plan("nightly").unwrap_err();
        assert_eq!(e, "no plan `nightly`: this workspace has login, smoke");
        let e = Workspace::default().with_plan("nightly").unwrap_err();
        assert!(e.contains("has none"), "{e}");
    }

    #[test]
    fn a_plan_is_checked_as_it_is_read() {
        for (yaml, says) in [
            ("plans: { a: { flows: [] } }", "plan `a`: `flows` needs"),
            ("plans: { a: { flows: [x], platform: amiga } }", "not a platform"),
            ("plans: { a: { flows: [x], vars: { \"a b\": 1 } } }", "plan `a`"),
            ("plans: { a: { flows: [x], devices: { phone: \"\" } } }", "needs a serial"),
            ("plans: { \"-a\": { flows: [x] } }", "can't be a plan's name"),
            ("plans: { a: { flows: [x], flowz: [] } }", "unknown field `flowz`"),
            ("plans: { a: { tags: { include: [x] } } }", "missing field `flows`"),
        ] {
            let e = Workspace::from_yaml(yaml).unwrap_err().to_string();
            assert!(e.contains(says), "{yaml}: {e}");
        }
    }
}
