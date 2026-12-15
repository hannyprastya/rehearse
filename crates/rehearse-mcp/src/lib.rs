//! `rehearse mcp`: Rehearse as an MCP server, over stdio.
//!
//! An agent starts a session from a flow's apps and setup, reads the app's
//! tree, takes any flow step, and gets back the steps it took as a flow,
//! which then runs from a fresh start with `run_flow`. Each tool is a thin
//! call into the core's session; the server adds no meaning of its own.
//!
//! The protocol is JSON-RPC 2.0, one message per line: `initialize`,
//! `tools/list`, `tools/call` and `ping`. Notifications are read and need no answer.
//!
//! What came from the app (its tree, what a step found) is marked as the
//! app's content, and steps that start programs are refused unless the
//! server was started with `--allow-commands`: an app's screen can hold
//! text written to steer an agent.

mod base64;
mod tools;

use std::path::PathBuf;

use async_trait::async_trait;
use rehearse_core::{Bus, Engine, FlowSource, RunOptions};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub use tools::Server;

/// A run made ready by the binary, which alone knows the devices and the sinks.
#[derive(Debug)]
pub struct Opened {
    pub engine: Engine,
    pub options: RunOptions,
    pub bus: Bus,
    /// The run's results folder.
    pub results: PathBuf,
}

/// What the server needs from the binary.
#[async_trait]
pub trait Workbench: Send + Sync {
    /// Flows from files or folders (relative to the workspace), whatever their tags.
    fn read_flows(&self, paths: &[String]) -> Result<Vec<FlowSource>, String>;
    /// Those of them to run, as the environment's tags and these say, and a line on each left out.
    fn flows_to_run(&self, paths: &[String], tags: &[String]) -> Result<(Vec<FlowSource>, Vec<String>), String>;
    /// Why a flow given in a call would not run here, when it would not.
    fn leaves_out(&self, _flow: &rehearse_flow::Flow) -> Option<String> {
        None
    }
    /// Whether an agent may act in this environment: with false it may look, and run the workspace's own flows.
    fn agents(&self) -> bool {
        true
    }
    /// The flows of one of the workspace's plans, as `rehearse test --plan` runs it, and a line on each left out.
    fn plan_to_run(&self, plan: &str) -> Result<(Vec<FlowSource>, Vec<String>), String> {
        Err(format!("no plan `{plan}` here"))
    }
    /// An engine that can run these flows, and a new run's options and results: with a plan's
    /// settings, when they are a plan's.
    async fn open_run(
        &self,
        flows: &[FlowSource],
        platform: Option<String>,
        plan: Option<&str>,
    ) -> Result<Opened, String>;
    /// What there is to run on, one line each.
    async fn devices(&self) -> Vec<String>;
    /// A flow given as YAML in a call, read as the workspace reads flows (its named apps).
    fn read_yaml(&self, yaml: &str) -> Result<rehearse_flow::Flow, String> {
        rehearse_flow::Flow::from_yaml(yaml).map_err(|e| e.to_string())
    }
}

/// The protocol versions this server knows; it answers with the client's when it is one of them.
const PROTOCOLS: &[&str] = &["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Serves MCP on a reader and a writer (stdin and stdout) until the reader ends.
pub async fn serve<R, W>(server: &Server, input: R, mut output: W) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => Some(error(Value::Null, -32700, &format!("not JSON: {e}"))),
            Ok(msg) => handle(server, msg).await,
        };
        if let Some(r) = reply {
            let mut text = r.to_string();
            text.push('\n');
            output.write_all(text.as_bytes()).await?;
            output.flush().await?;
        }
    }
    server.shutdown().await;
    Ok(())
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn result(id: Value, value: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": value })
}

async fn handle(server: &Server, msg: Value) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default().to_string();
    // A message with no id is a notification: nothing is sent back.
    let id = msg.get("id").cloned()?;
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method.as_str() {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "rehearse", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": tools::INSTRUCTIONS,
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": tools::list() })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match server.call(&name, &args).await {
                Some(out) => result(id, out),
                None => error(id, -32602, &format!("no tool is called `{name}`")),
            }
        }
        other => error(id, -32601, &format!("`{other}` is not a method this server has")),
    })
}
