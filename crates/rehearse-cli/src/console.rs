//! What a person sees while a run goes: a line per step. With `--json`,
//! the events themselves, one per line.

use rehearse_ports::events::{FlowStatus, StepStatus};
use rehearse_ports::{Event, Sink};

#[derive(Debug)]
pub struct Console {
    json: bool,
    /// Before each line: a shard's name, when several run at once.
    prefix: String,
    /// The try of the flow running now, from 1.
    attempt: u32,
}

impl Console {
    pub fn new(json: bool) -> Self {
        Self { json, prefix: String::new(), attempt: 1 }
    }

    /// Words of several lines, each further one marked and set in as the first is.
    fn under(&self, words: &str, by: usize) -> String {
        words.replace('\n', &format!("\n{}{:by$}", self.prefix, ""))
    }

    /// Lines marked as one shard's: `[2] `.
    pub fn for_shard(json: bool, shard: usize) -> Self {
        Self { json, prefix: format!("[{shard}] "), attempt: 1 }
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
            outln!("{}", serde_json::to_string(e)?);
            return Ok(());
        }
        match e {
            Event::RunStarted { environment, plan, .. } => {
                if let Some(p) = plan {
                    outln!("{}plan: {p}", self.prefix);
                }
                if let Some(e) = environment {
                    outln!("{}environment: {e}", self.prefix);
                }
            }
            Event::FlowStarted { name, file, attempt, .. } => {
                self.attempt = *attempt;
                if *attempt > 1 {
                    outln!("{}  => running it again from a fresh start: try {attempt}", self.prefix);
                } else {
                    outln!("\n{}{name}  ({file})", self.prefix);
                }
            }
            Event::SetupFinished { failure: Some(f), .. } => outln!("{}  setup failed: {}", self.prefix, f.message),
            Event::StepFinished { step, verb, status, duration_ms, unsettled, failure, .. } => {
                let num: Vec<String> = step.iter().map(ToString::to_string).collect();
                let moving = if *unsettled { "  (screen still moving)" } else { "" };
                outln!("{}  {} {:>6} {verb}  {}ms{moving}", self.prefix, mark(*status), num.join("."), duration_ms);
                if let Some(f) = failure {
                    outln!("{}         {}: {}", self.prefix, f.code, self.under(&f.message, 9));
                    for n in &f.nearest {
                        outln!("{}         nearest: {n}", self.prefix);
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
                match (status, self.attempt) {
                    (FlowStatus::Passed, n) if n > 1 => outln!("{}  => passed on try {n}: flaky", self.prefix),
                    _ => outln!("{}  => {word}", self.prefix),
                }
                if let (FlowStatus::Error, Some(f)) = (status, failure) {
                    outln!("{}     {}: {}", self.prefix, f.code, self.under(&f.message, 5));
                }
            }
            Event::RunFinished { passed, failed, duration_ms, flaky } => {
                let flaky = if *flaky > 0 { format!(" ({flaky} flaky)") } else { String::new() };
                outln!(
                    "\n{}{passed} passed{flaky}, {failed} failed, in {:.1}s",
                    self.prefix,
                    *duration_ms as f64 / 1000.0
                );
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn further_lines_are_marked_and_set_in_as_the_first() {
        let c = Console { json: false, prefix: "[2] ".into(), attempt: 1 };
        assert_eq!(c.under("one", 5), "one");
        assert_eq!(c.under("one\n  two", 5), "one\n[2]        two");
    }
}
