//! Rehearse's results, made from its events.
//!
//! `rehearse-results/<run>/` holds:
//! - `events.jsonl`: every event, one per line, as it happens;
//! - `run.json`: the same, folded into one document at the end;
//! - `junit.xml`, for any CI, and `report.html`, for people;
//! - the files steps made: screenshots and failure bundles.
//!
//! Everything here reads only events, so it cannot disagree with them.

mod busy;
mod files;
mod fold;
mod guide;
mod history;
mod html;
mod junit;
mod storyboard;

pub use files::{ArtifactSink, JsonlSink, safe_relative};
pub use fold::{FlowDoc, FlowTry, Report, ReportSink, RunDoc, StepDoc};
pub use guide::{GuideFormat, GuideSink};
pub use history::{FlakyStep, PastRun, flaky_steps, past_run, past_runs};
pub use storyboard::{Recorded, Scene, Speech, Storyboard};
