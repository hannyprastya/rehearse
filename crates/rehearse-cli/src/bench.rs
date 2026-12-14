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

    fn leaves_out(&self, flow: &rehearse_flow::Flow) -> Option<String> {
        self.ws.leaves_out(&flow.tags)
    }

    fn agents(&self) -> bool {
        self.ws.agents()
    }

    async fn open_run(&self, flows: &[FlowSource], platform: Option<String>) -> Result<Opened, String> {
        let platform = prep::platform(platform.as_deref(), &self.ws)?;
        let devices = prep::devices_for(flows).await;
        let unclear = prep::unclear(&devices, flows, platform.as_deref(), &BTreeMap::new());
        if !unclear.is_empty() {
            return Err(unclear.join("\n"));
        }
        let engine = prep::engine(devices).await?;
        let (run, dir) = prep::run_folder(&self.output)?;
        // No console: stdout is the MCP channel.
        let bus = Bus::new(prep::result_sinks(&dir)?);
        let options = prep::options(self.ws.clone(), self.base.clone(), platform, self.vars.clone(), run);
        Ok(Opened { engine, options, bus, results: dir })
    }

    fn read_yaml(&self, yaml: &str) -> Result<rehearse_flow::Flow, String> {
        rehearse_flow::Flow::from_yaml_in(yaml, &self.ws).map_err(|e| e.to_string())
    }

    async fn devices(&self) -> Vec<String> {
        let mut out = vec![format!("{}: this machine", std::env::consts::OS)];
        for d in rehearse_platform_android::AndroidDevice::connected().await {
            out.push(format!("android: {}", d.serial()));
        }
        for s in rehearse_platform_ios::Simulator::booted().await {
            out.push(format!("ios: {} ({})", s.udid(), s.name()));
        }
        out
    }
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
}
