use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use std::collections::BTreeMap;

use rehearse_flow::steps::{Orientation, Place};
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
    /// The language to start the app in (`--locale de`), where the device can set it.
    pub locale: Option<String>,
    /// The link that starts it, as one a person taps does; given only where [`Device::starts_from_links`].
    pub link: Option<String>,
}

impl fmt::Debug for Launch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Launch")
            .field("name", &self.name)
            .field("endpoint", &self.endpoint)
            .field("args", &self.args)
            .field("base", &self.base)
            .field("locale", &self.locale)
            .field("link", &self.link)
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
    /// What there is to say of one that started and never connected, for whoever looks into why: what
    /// it printed, unless its platform knows more.
    async fn last_words(&self) -> Vec<String> {
        self.take_output()
    }
    /// Its driver, when it comes with the app rather than dialling in: an
    /// outside driver, for an app with `driver: outside`.
    fn driver(&self) -> Option<Arc<dyn Driver>> {
        None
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
    /// The environment variable that names the one device of this kind to use, when several are there.
    fn chosen_by(&self) -> Option<&str> {
        None
    }
    /// Whether that variable names this one; none while it is not set. It chooses for the apps whose
    /// device nobody named, so one it does not name is still there for `--device`.
    fn is_chosen(&self) -> Option<bool> {
        None
    }
    /// Whether this device can run the app (it has a build for the platform).
    fn can_run(&self, app: &AppSpec) -> bool;
    /// Clears what the app stored, so it starts fresh.
    async fn clear_state(&self, app: &AppSpec, base: &std::path::Path) -> Result<(), DeviceError>;
    async fn launch(&self, app: &AppSpec, launch: &Launch) -> Result<Box<dyn Running>, DeviceError>;
    /// Whether a link can start an app with the run's settings, so that its driver dials in.
    fn starts_from_links(&self) -> bool {
        false
    }
    /// Lets apps on the device reach these ports of this machine as their
    /// own `localhost` (Android: `adb reverse`). This machine itself needs
    /// nothing.
    async fn open_ports(&self, _ports: &[u16]) -> Result<(), DeviceError> {
        Ok(())
    }
    /// Closes the system's questions an earlier flow left unanswered, before this one's apps start: a
    /// step on the system's screens would answer the old one first. Asked only of a flow that looks at them.
    async fn close_left_alerts(&self) {}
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

    /// Readies the device's users for a flow whose apps name some (`user: staff`): those it has none
    /// of are made, and [`Device::restore`] removes those again. Called before [`Device::prepare`],
    /// whose screen lock is then each person's, and only when an app names one.
    async fn prepare_users(&self, _names: &[String]) -> Result<(), DeviceError> {
        Err(DeviceError(format!(
            "`user:` is an Android user, and a {} device has none: give each person a device of their own",
            self.platform()
        )))
    }

    /// Brings the person whose app this is to the front, their screen unlocked, and leaves what it shows
    /// as it is: the system's prompt over the app, for a `system:` step. Asked only of a device
    /// that took [`Device::prepare_users`].
    async fn bring_person(&self, _app: &AppSpec) -> Result<(), DeviceError> {
        Ok(())
    }

    /// Whether the device has an outside driver for what the operating system shows
    /// ([`Device::system_driver`]), started or not: so a session can offer its screens before
    /// a step has needed them.
    fn has_system_screens(&self) -> bool {
        false
    }

    /// The device's outside driver: what the operating system shows, seen and
    /// touched as a person would, for `system:` steps. It answers the same
    /// calls as an app's driver.
    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        Err(DeviceError(format!("`system:` steps on {} come later; today they run on Android", self.platform())))
    }

    /// The outside driver that sees into an app's platform views, the app being the one whose
    /// process this is ([`Running::pid`]). The device's own, where its apps share a screen; not so
    /// on the web, where each app has a browser to itself.
    async fn outside_of(&self, _pid: Option<u32>) -> Result<Arc<dyn Driver>, DeviceError> {
        self.system_driver().await
    }

    /// Types a PIN into the system's prompt for one, waking the device and
    /// bringing up the lock screen's PIN pad first if it is locked.
    async fn enter_pin(&self, _pin: &str) -> Result<(), DeviceError> {
        Err(DeviceError(format!("a {} device has no PIN to enter", self.platform())))
    }

    /// Puts back what [`Device::prepare`] and the outside driver changed:
    /// the screen lock, the network. Best effort, and harmless when nothing changed.
    async fn restore(&self) {}

    /// Starts recording the screen, for a flow's video.
    async fn record(&self) -> Result<Box<dyn Recording>, DeviceError> {
        Err(DeviceError("this device can't record its screen".into()))
    }

    /// Which of the device steps it can do. The core refuses the rest,
    /// `unsupported`, by name, before calling them.
    fn device_steps(&self) -> &[DeviceStep] {
        &[]
    }

    /// Where the device says it is.
    async fn set_location(&self, _place: Place) -> Result<(), DeviceError> {
        Err(DeviceError("this device can't say where it is".into()))
    }

    /// How the device is held.
    async fn set_orientation(&self, _orientation: Orientation) -> Result<(), DeviceError> {
        Err(DeviceError("this device can't be turned".into()))
    }

    /// The system's dark mode, put back by `restore`.
    async fn set_dark_mode(&self, _on: bool) -> Result<(), DeviceError> {
        Err(DeviceError("this device's dark mode can't be set".into()))
    }

    /// Whether the system is in dark mode, when the device can tell.
    async fn dark_mode(&self) -> Option<bool> {
        None
    }

    /// The app's window this size, in logical pixels (on a phone, the screen's).
    async fn resize(
        &self,
        _app: &AppSpec,
        _running: &dyn Running,
        _width: u32,
        _height: u32,
    ) -> Result<(), DeviceError> {
        Err(DeviceError("this device's windows can't be resized".into()))
    }

    /// Pictures or videos put in the device's gallery, removed by `restore`.
    async fn add_media(&self, _files: &[PathBuf]) -> Result<(), DeviceError> {
        Err(DeviceError("this device has no gallery to add to".into()))
    }

    /// What the system shows in front of the apps that stops them, said for a
    /// person: Android's "isn't responding" dialog. None when there is none.
    async fn blocking_dialog(&self) -> Option<String> {
        None
    }

    /// Brings a running app to the front, where a phone draws only one app, and before
    /// it the person whose it is.
    /// A desktop draws every window: nothing to do.
    async fn bring_forward(&self, _app: &AppSpec) -> Result<(), DeviceError> {
        Ok(())
    }

    /// How often this device's connection to this machine has dropped so far, those that came back
    /// included: an app reached through it is lost each time. A desktop's never does.
    fn drops(&self) -> u64 {
        0
    }

    /// Opens a link on the device, for the app (or the system) to handle: a deep link into the app.
    /// `running` is that app, None when a step ended it.
    async fn open_link(&self, _app: &AppSpec, _running: Option<&dyn Running>, _link: &str) -> Result<(), DeviceError> {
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

/// A device step a device may do: what `device_steps` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStep {
    /// `location` and `travel`.
    Location,
    Orientation,
    DarkMode,
    Window,
    AddMedia,
}

impl DeviceStep {
    /// The verb a flow writes for it.
    pub fn verb(self) -> &'static str {
        match self {
            DeviceStep::Location => "location",
            DeviceStep::Orientation => "orientation",
            DeviceStep::DarkMode => "darkMode",
            DeviceStep::Window => "window",
            DeviceStep::AddMedia => "addMedia",
        }
    }
}

/// A recording of a device's screen, running until it is finished.
#[async_trait]
pub trait Recording: Send + Sync + fmt::Debug {
    /// Stops it, and gives its videos (MP4), in order: a long one comes in parts.
    async fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError>;
}

/// An app that was started, and the outside driver that drives it (`driver: outside`).
#[derive(Debug)]
pub struct WithDriver {
    pub running: Box<dyn Running>,
    pub driver: Arc<dyn Driver>,
}

#[async_trait]
impl Running for WithDriver {
    fn pid(&self) -> Option<u32> {
        self.running.pid()
    }
    async fn exited(&self) -> Option<String> {
        self.running.exited().await
    }
    async fn stop(&self) -> Result<(), DeviceError> {
        self.running.stop().await
    }
    fn take_output(&self) -> Vec<String> {
        self.running.take_output()
    }
    fn driver(&self) -> Option<Arc<dyn Driver>> {
        Some(self.driver.clone())
    }
}
