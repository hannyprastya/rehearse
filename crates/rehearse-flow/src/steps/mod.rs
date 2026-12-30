//! One file per step verb: its arguments, how they are read, how they are
//! written back. How a step is carried out is the core's, in its own
//! `steps/` folder, one file per verb as here.

mod ai;
mod app;
mod device;
mod gesture;
mod http;
mod input;
mod look;
mod other;
mod reuse;
mod script;
mod shared;
mod system;

pub use ai::Ai;
pub use app::{Back, ClearState, Kill, Launch, OpenLink, Permissions, Stop};
pub use device::{AddMedia, Clipboard, DarkMode, HideKeyboard, Location, Orientation, Paste, Place, Travel, Window};
pub use gesture::{DoubleTap, LongPress, Scroll, Swipe, Tap};
pub use http::{Account, Expect, Http, METHODS};
pub use input::{ChooseFile, Erase, Key, SetText, Type};
pub use look::{NotSee, Read, See};
pub use other::{MatchScreenshot, Network, Repeat, Retry, Run, Screenshot, Wait};
pub use reuse::{FlowStep, StepsFile, files_called};
pub use script::{Check, Eval, Script};
pub use shared::{Coord, Direction, PointSpec, StepArgs};
pub use system::{Dialog, System};

/// Whether a name can be a variable's.
pub fn check_variable_name(name: &str) -> Result<(), String> {
    shared::variable_name(name)
}
