use std::fmt;
use std::path::PathBuf;

use async_trait::async_trait;
use rehearse_flow::AppSpec;

use crate::Endpoint;

/// A device's failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct DeviceError(pub String);

/// What the core asks a device to start.
#[derive(Clone, PartialEq, Eq)]
pub struct Launch {
    /// The app's name in the flow, which its driver connects under.
    pub name: String,
    /// Where its driver dials.
    pub endpoint: Endpoint,
    /// The app's own arguments, with `${…}` already resolved.
    pub args: Vec<String>,
    /// The folder relative paths are read from.
    pub base: PathBuf,
}

impl fmt::Debug for Launch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launch")
            .field("name", &self.name)
            .field("endpoint", &self.endpoint)
            .field("args", &self.args)
            .field("base", &self.base)
            .finish()
    }
}

/// An app that was started.
#[async_trait]
pub trait Running: Send + Sync + fmt::Debug {
    /// Its process id, where there is one.
    fn pid(&self) -> Option<u32>;
    /// `Some` with how it ended, once it has.
    async fn exited(&self) -> Option<String>;
    /// Ends it and everything it started. Calling it twice is harmless.
    async fn stop(&self) -> Result<(), DeviceError>;
    /// Lines it printed since the last call (its stdout and stderr, or the system log for it).
    fn take_output(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Where apps run.
#[async_trait]
pub trait Device: Send + Sync + fmt::Debug {
    /// `windows`, `macos`, `linux`, `android`…
    fn platform(&self) -> &str;
    /// Whether this device can run the app (it has a build for the platform).
    fn can_run(&self, app: &AppSpec) -> bool;
    /// Clears what the app stored, so it starts fresh.
    async fn clear_state(&self, app: &AppSpec, base: &std::path::Path) -> Result<(), DeviceError>;
    async fn launch(&self, app: &AppSpec, launch: &Launch) -> Result<Box<dyn Running>, DeviceError>;
    /// Lets apps on the device reach these ports of this machine as their
    /// own `localhost` (Android: `adb reverse`). This machine itself needs
    /// nothing.
    async fn open_ports(&self, _ports: &[u16]) -> Result<(), DeviceError> {
        Ok(())
    }
    /// Undoes [`Device::open_ports`]. Best effort: a device that has gone has nothing to undo.
    async fn close_ports(&self, _ports: &[u16]) {}
}
