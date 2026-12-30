//! What `rehearse mcp` gets from the binary: flows read as `rehearse test`
//! reads them, and runs built as it builds them, with their results on disk.

use std::collections::BTreeMap;
use std::path::PathBuf;

use async_trait::async_trait;
use rehearse_core::{Bus, FlowSource};
use rehearse_flow::Workspace;
use rehearse_mcp::{Opened, Workbench};

use crate::{find, prep};

#[derive(Debug)]
pub struct Bench {
    pub ws: Workspace,
    pub base: PathBuf,
    pub output: PathBuf,
    pub vars: BTreeMap<String, String>,
}

impl Bench {
    /// The workspace as a plan has it. This server stays in its environment, so a plan that names
    /// another is refused, and says how to start one in it.
    fn planned(&self, plan: &str) -> Result<Workspace, String> {
        let ws = self.ws.clone().with_plan(plan)?;
        let here = self.ws.chosen.as_ref().map(|c| c.name.clone());
        if let Some(wanted) = ws.plans[plan].environment.clone().filter(|w| here.as_ref() != Some(w)) {
            let here = here.map_or("no environment".to_string(), |h| format!("`{h}`"));
            return Err(format!(
                "plan `{plan}` runs in `{wanted}`, and this server is in {here}: start it with `rehearse mcp -e {wanted}`"
            ));
        }
        Ok(ws.with_plan_vars())
    }

    /// The paths asked for, from the workspace's folder. Where agents may not act, only those of
    /// the workspace's own flows: another file would be the agent's own say in what runs.
    fn asked(&self, paths: &[String]) -> Result<Vec<PathBuf>, String> {
        let paths: Vec<PathBuf> = paths.iter().map(|p| self.base.join(p)).collect();
        if self.ws.agents() || paths.is_empty() {
            return Ok(paths);
        }
        let real = |p: &PathBuf| p.canonicalize().map_err(|e| format!("{}: {e}", p.display()));
        let own = find::flow_files(&[], &self.ws, &self.base)?.iter().map(real).collect::<Result<Vec<_>, _>>()?;
        for f in find::flow_files(&paths, &self.ws, &self.base)? {
            if !own.contains(&real(&f)?) {
                return Err(format!("{}: with `agents: false` only the workspace's own flows are read", f.display()));
            }
        }
        Ok(paths)
    }
}

#[async_trait]
impl Workbench for Bench {
    fn read_flows(&self, paths: &[String]) -> Result<Vec<FlowSource>, String> {
        prep::all_flows(&self.asked(paths)?, &self.ws, &self.base)
    }

    fn flows_to_run(&self, paths: &[String], tags: &[String]) -> Result<(Vec<FlowSource>, Vec<String>), String> {
        let mut ws = self.ws.clone();
        if !tags.is_empty() {
            ws.tags.include = tags.to_vec();
        }
        let found = prep::flows(&self.asked(paths)?, &ws, &self.base)?;
        let said = found.said();
        Ok((found.flows, said))
    }

    fn plan_to_run(&self, plan: &str) -> Result<(Vec<FlowSource>, Vec<String>), String> {
        // The workspace's own, named in its file: no more an agent's say than its `flows` are.
        let found = prep::flows(&[], &self.planned(plan)?, &self.base)?;
        let said = found.said();
        Ok((found.flows, said))
    }

    fn leaves_out(&self, flow: &rehearse_flow::Flow) -> Option<String> {
        self.ws.leaves_out(&flow.tags)
    }

    fn agents(&self) -> bool {
        self.ws.agents()
    }

    async fn open_run(
        &self,
        flows: &[FlowSource],
        platform: Option<String>,
        plan: Option<&str>,
    ) -> Result<Opened, String> {
        let ws = match plan {
            Some(p) => self.planned(p)?,
            None => self.ws.clone(),
        };
        let platform = prep::platform(platform.as_deref(), &ws)?;
        let mut devices = prep::devices_for(flows, platform.as_deref()).await;
        let mut named = BTreeMap::new();
        let planned = ws.plan_devices();
        if !planned.is_empty() {
            (devices, named) = prep::pick_devices(devices, &planned, flows)?;
        }
        let unclear = prep::unclear(&devices, flows, platform.as_deref(), &named);
        if !unclear.is_empty() {
            return Err(unclear.join("\n"));
        }
        let engine = prep::engine(devices).await?;
        let (run, dir) = prep::run_folder(&self.output)?;
        // No console: stdout is the MCP channel.
        let bus = Bus::new(prep::result_sinks(&dir)?);
        let mut options = prep::options(ws, self.base.clone(), platform, self.vars.clone(), run);
        options.devices = named;
        Ok(Opened { engine, options, bus, results: dir })
    }

    fn read_yaml(&self, yaml: &str) -> Result<rehearse_flow::Flow, String> {
        rehearse_flow::Flow::from_yaml_in(yaml, &self.ws).map_err(|e| e.to_string())
    }

    async fn devices(&self) -> Vec<String> {
        attached().await
    }
}

/// The devices there are to run on, a line each: this machine first.
pub async fn attached() -> Vec<String> {
    let mut out = vec![format!("{}: this machine", std::env::consts::OS)];
    for d in rehearse_platform_android::AndroidDevice::connected().await {
        out.push(format!("android: {}", d.serial()));
    }
    for s in rehearse_platform_ios::Simulator::booted().await {
        out.push(format!("ios: {} ({})", s.udid(), s.name()));
    }
    for p in rehearse_platform_ios::Iphone::wired().await {
        out.push(format!("ios: {} ({}, a real iPhone)", p.udid(), p.name()));
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn where_agents_may_not_act_only_the_workspaces_own_flows_are_read() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("ws");
        std::fs::create_dir_all(base.join("flows")).unwrap();
        let flow = "name: x\napp: { web: http://localhost }\nsteps:\n  - wait: 1ms\n";
        for f in [base.join("flows/a.yaml"), base.join("other.yaml"), root.path().join("out.yaml")] {
            std::fs::write(f, flow).unwrap();
        }
        let ws = Workspace::from_yaml("environments: { prod: { agents: false }, dev: {} }").unwrap();
        let bench = |name: &str| Bench {
            ws: ws.clone().in_environment(name).unwrap(),
            base: base.clone(),
            output: base.join("out"),
            vars: BTreeMap::new(),
        };
        let given = |p: &str| vec![p.to_string()];
        assert_eq!(bench("prod").read_flows(&given("flows/a.yaml")).unwrap().len(), 1);
        assert_eq!(bench("prod").flows_to_run(&[], &[]).unwrap().0.len(), 1);
        for no in ["other.yaml", "../out.yaml", "."] {
            assert!(bench("prod").flows_to_run(&given(no), &[]).is_err(), "{no}");
            assert!(bench("prod").read_flows(&given(no)).is_err(), "{no}");
        }
        assert_eq!(bench("dev").read_flows(&given("../out.yaml")).unwrap().len(), 1, "elsewhere as ever");
    }

    #[test]
    fn a_plan_runs_in_this_servers_environment_or_says_how_to_start_one_in_its_own() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().to_path_buf();
        std::fs::create_dir_all(base.join("flows/login")).unwrap();
        let flow = "name: x\napp: { web: http://localhost }\nsteps:\n  - wait: 1ms\n";
        for f in ["flows/login/a.yaml", "flows/b.yaml"] {
            std::fs::write(base.join(f), flow).unwrap();
        }
        let ws = Workspace::from_yaml(
            "environments: { prod: {}, dev: {} }\nplans:\n  login: { flows: [flows/login], vars: { who: staff } }\n  release: { flows: [flows], environment: prod }\n",
        )
        .unwrap();
        let bench = Bench {
            ws: ws.in_environment("dev").unwrap(),
            base: base.clone(),
            output: base.join("out"),
            vars: BTreeMap::new(),
        };
        let (flows, _) = bench.plan_to_run("login").unwrap();
        assert_eq!(flows.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["flows/login/a.yaml"]);
        assert_eq!(bench.planned("login").unwrap().vars["who"], serde_yaml_ng::Value::from("staff"));
        let e = bench.plan_to_run("release").unwrap_err();
        assert!(e.contains("runs in `prod`, and this server is in `dev`") && e.contains("rehearse mcp -e prod"), "{e}");
        assert!(bench.plan_to_run("nightly").unwrap_err().contains("no plan `nightly`"));
    }
}
