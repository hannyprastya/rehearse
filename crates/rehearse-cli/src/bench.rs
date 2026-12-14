//! What `rehearse mcp` gets from the binary: flows read as `rehearse test`
//! reads them, and runs built as it builds them, with their results on disk.

use std::collections::BTreeMap;
use std::path::PathBuf;

use async_trait::async_trait;
use rehearse_core::{Bus, FlowSource};
use rehearse_flow::Workspace;
use rehearse_mcp::{Opened, Workbench};

use crate::prep;

#[derive(Debug)]
pub struct Bench {
    pub ws: Workspace,
    pub base: PathBuf,
    pub output: PathBuf,
    pub vars: BTreeMap<String, String>,
}

#[async_trait]
impl Workbench for Bench {
    fn read_flows(&self, paths: &[String]) -> Result<Vec<FlowSource>, String> {
        let paths: Vec<PathBuf> = paths.iter().map(|p| self.base.join(p)).collect();
        prep::all_flows(&paths, &self.ws, &self.base)
    }

    fn flows_to_run(&self, paths: &[String], tags: &[String]) -> Result<(Vec<FlowSource>, Vec<String>), String> {
        let mut ws = self.ws.clone();
        if !tags.is_empty() {
            ws.tags.include = tags.to_vec();
        }
        let paths: Vec<PathBuf> = paths.iter().map(|p| self.base.join(p)).collect();
        let found = prep::flows(&paths, &ws, &self.base)?;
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
