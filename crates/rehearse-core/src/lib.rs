//! Rehearse's engine.
//!
//! It runs flows: their setup, their apps, their steps, and the end that
//! puts everything back. It knows no adapter: drivers, devices and sinks
//! come in through the contracts in `rehearse-ports`, and everything it
//! has to say goes out as events on the [`Bus`].

mod ai;
mod api;
pub mod assist;
mod bus;
mod guide;
mod joined;
pub mod picture;
mod pipeline;
mod run;
pub mod script;
pub mod select;
mod session;
mod setup;
mod steps;
pub mod texts;
pub mod vars;
pub mod view;

pub use api::{Engine, FlowSource, GuideOptions, RunOptions, RunSummary};
pub use bus::Bus;
pub use run::{Choice, Placement, choose_device, place_apps};
pub use session::{CHOOSER_WAITS, Session, SessionInfo, StepReport};
