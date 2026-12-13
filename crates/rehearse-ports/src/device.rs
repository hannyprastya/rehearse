use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use std::collections::BTreeMap;

use rehearse_flow::{AppSpec, DeviceSpec, Permission};

use crate::{Driver, Endpoint};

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
    /// The serial that tells it from others of its kind (an Android device's); none for this machine.
    fn serial(&self) -> Option<&str> {
        None
    }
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

    /// Readies the device for a flow as `devices:` describes it: the screen
    /// lock it sets. What it changes, [`Device::restore`] puts back.
    async fn prepare(&self, spec: &DeviceSpec) -> Result<(), DeviceError> {
        match spec.pin {
            Some(_) => Err(DeviceError(format!("a {} device can't set a screen lock", self.platform()))),
            None => Ok(()),
        }
    }

    /// The device's outside driver: what the operating system shows, seen and
    /// touched as a person would, for `system:` steps. It answers the same
    /// calls as an app's driver.
    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        Err(DeviceError(format!("`system:` steps on {} come later; today they run on Android", self.platform())))
    }

    /// Types a PIN into the system's prompt for one, waking the device and
    /// bringing up the lock screen's PIN pad first if it is locked.
    async fn enter_pin(&self, _pin: &str) -> Result<(), DeviceError> {
        Err(DeviceError(format!("a {} device has no PIN to enter", self.platform())))
    }

    /// Puts back what [`Device::prepare`] and the outside driver changed:
    /// the screen lock, the network. Best effort, and harmless when nothing changed.
    async fn restore(&self) {}

    /// What the system shows in front of the apps that stops them, said for a
    /// person: Android's "isn't responding" dialog. None when there is none.
    async fn blocking_dialog(&self) -> Option<String> {
        None
    }

    /// Brings a running app to the front, where a phone draws only one app.
    /// A desktop draws every window: nothing to do.
    async fn bring_forward(&self, _app: &AppSpec) -> Result<(), DeviceError> {
        Ok(())
    }

    /// Opens a link on the device, for the app (or the system) to handle: a deep link into the app.
    async fn open_link(&self, _app: &AppSpec, _link: &str) -> Result<(), DeviceError> {
        Err(DeviceError(format!("a {} device can't open links yet", self.platform())))
    }

    /// Ends an app's process as the system would under pressure, to test what
    /// it restores. Where a platform has nothing of the kind, it is a stop.
    async fn kill_app(&self, _app: &AppSpec, running: &dyn Running) -> Result<(), DeviceError> {
        running.stop().await
    }

    /// Gives an app's permissions these answers now, while it runs.
    async fn set_permissions(
        &self,
        _app: &AppSpec,
        _answers: &BTreeMap<String, Permission>,
    ) -> Result<(), DeviceError> {
        Err(DeviceError(format!("a {} device has no permissions to set", self.platform())))
    }
}
