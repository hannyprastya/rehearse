//! The contracts between Rehearse's core and the world.
//!
//! The core names what it needs here, as traits; adapters (the WebSocket hub,
//! the desktop, Android, the result writers) fulfil them. The core never
//! names an adapter, and no adapter names another.

mod device;
mod driver;
pub mod events;
pub mod fake;
mod sink;
pub mod suite;

pub use device::{Device, DeviceError, DeviceStep, Launch, Recording, Running, WithDriver};
pub use driver::{CHOOSER, Driver, DriverError, Endpoint, Hub, Opening, Shot};
pub use events::Event;
pub use sink::Sink;
