//! What a person writes: flows, selectors, and the steps a flow takes.
//!
//! This crate reads YAML and checks it. It does no other I/O: reading the
//! files a flow names, running it and resolving `${…}` belong to the core.

mod captions;
mod environment;
mod error;
mod flow;
mod place;
mod plan;
pub mod schema;
mod selector;
mod show;
mod sound;
mod speak;
mod step;
pub mod steps;
mod values;
mod workspace;

pub use captions::Captions;
pub use environment::{Chosen, Environment, TagFilter};
pub use error::FlowError;
pub use flow::{
    AndroidBuild, AppDriver, AppSpec, Command, DeviceSpec, Flow, GuideLook, GuideSpec, IosBuild, Permission, Ready,
    SYSTEM, SetupCommand, Words, pick_language,
};
pub use plan::Plan;
pub use selector::{Selector, TextMatch};
pub use show::Show;
pub use sound::{Music, OrOff, VoiceSettings, VoiceSpec};
pub use speak::{Recording, Speak, recordings};
pub use step::{Condition, Say, Step, StepKind};
pub use values::{Dur, Text, expression_end, replace_expressions};
pub use workspace::{AiSpec, Key, Screenshots, Timeouts, Workspace};
