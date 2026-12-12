//! What a person sees while a run goes: a line per step. With `--json`,
//! the events themselves, one per line.

use rehearse_ports::events::{FlowStatus, StepStatus};
use rehearse_ports::{Event, Sink};

#[derive(Debug)]
pub struct Console {
    json: bool,
}

impl Console {
    pub fn new(json: bool) -> Self {
        Self { json }
    }
}

fn mark(s: StepStatus) -> &'static str {
    match s {
        StepStatus::Passed => "ok  ",
        StepStatus::Failed => "FAIL",
        StepStatus::Warned => "warn",
        StepStatus::Skipped => "skip",
    }
}

impl Sink for Console {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        if self.json {
            println!("{}", serde_json::to_string(e)?);
            return Ok(());
        }
        match e {
            Event::FlowStarted { name, file, .. } => println!("\n{name}  ({file})"),
            Event::SetupFinished { failure: Some(f), .. } => println!("  setup failed: {}", f.message),
            Event::StepFinished { step, verb, status, duration_ms, unsettled, failure, .. } => {
                let num: Vec<String> = step.iter().map(ToString::to_string).collect();
                let moving = if *unsettled { "  (screen still moving)" } else { "" };
                println!("  {} {:>6} {verb}  {}ms{moving}", mark(*status), num.join("."), duration_ms);
                if let Some(f) = failure {
                    println!("         {}: {}", f.code, f.message);
                    for n in &f.nearest {
                        println!("         nearest: {n}");
                    }
                }
            }
            Event::FlowFinished { status, failure, .. } => {
                let word = match status {
                    FlowStatus::Passed => "passed",
                    FlowStatus::Failed => "failed",
                    FlowStatus::Crashed => "crashed",
                    FlowStatus::Hung => "hung",
                    FlowStatus::Error => "could not start",
                };
                println!("  => {word}");
                if let (FlowStatus::Error, Some(f)) = (status, failure) {
                    println!("     {}: {}", f.code, f.message);
                }
            }
            Event::RunFinished { passed, failed, duration_ms } => {
                println!("\n{passed} passed, {failed} failed, in {:.1}s", *duration_ms as f64 / 1000.0);
            }
            _ => {}
        }
        Ok(())
    }
}
