//! A real iPhone on this Mac's cable, through `xcrun devicectl`, as a Rehearse device.
//!
//! The app is the one built for devices (`ios: { device: build/ios/iphoneos/Runner.app }`),
//! signed for this iPhone by Xcode. It is installed and started as on a simulator, with
//! the run's settings in its environment (`DEVICECTL_CHILD_…`). An iPhone has a network
//! of its own, so the driver dials this Mac over the cable: the cable makes a private
//! IPv6 network of two addresses, the iPhone's and this Mac's, which nothing else can
//! reach. For each run Rehearse listens on this Mac's address there as well, passing
//! what arrives on to the run's own address on this machine, and the app is given that
//! address; the run's token is checked as ever. The driver dials no other address but
//! its own machine's and the Mac at the other end of its cable.
//!
//! The outside driver (`system:` steps, `driver: outside`, a web view's page) is Rehearse's
//! XCUITest runner, as on a simulator, signed by Xcode for the team that signed the app, and
//! reached over the cable through usbmuxd. It also asks the iPhone again for a permission
//! (`ask`, the one answer that can be set ahead on an iPhone), and sets its dark mode and
//! where it says it is. The video is the iPhone's screen as QuickTime takes it.
//!
//! Only a wired iPhone, paired with this Mac, with Developer Mode on.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::net::{Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use rehearse_flow::steps::Place;
use rehearse_flow::{AppDriver, AppSpec, IosBuild, Permission};
use rehearse_ports::{Device, DeviceError, DeviceStep, Driver, Launch, Recording, Running};
use rehearse_protocol::launch;
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Child;

use crate::changes::Changes;
use crate::runner::{Runner, Target};
use crate::{ARGS, CHOSEN, follow, language_args, lock, system};

/// The longest one `devicectl` command may take: an install over the cable is the slow one.
const DEVICECTL_LIMIT: Duration = Duration::from_secs(300);

/// A wired iPhone, as `devicectl list devices` tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wired {
    pub udid: String,
    pub name: String,
}

/// The iPhones in `devicectl list devices --json-output`: physical, wired, paired, with
/// Developer Mode on. An iPad, a watch, one on Wi-Fi alone: none of them.
pub fn parse_wired(json: &str) -> Vec<Wired> {
    let list: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    list.pointer("/result/devices")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|d| d.pointer("/hardwareProperties/reality") == Some(&"physical".into()))
        .filter(|d| d.pointer("/hardwareProperties/deviceType") == Some(&"iPhone".into()))
        .filter(|d| d.pointer("/connectionProperties/transportType") == Some(&"wired".into()))
        .filter(|d| d.pointer("/connectionProperties/pairingState") == Some(&"paired".into()))
        .filter(|d| d.pointer("/deviceProperties/developerModeStatus") == Some(&"enabled".into()))
        .filter_map(|d| {
            Some(Wired {
                udid: d.pointer("/hardwareProperties/udid")?.as_str()?.to_string(),
                name: d.pointer("/deviceProperties/name")?.as_str()?.to_string(),
            })
        })
        .collect()
}

/// The address on this Mac of the network the cable to an iPhone makes, from the iPhone's
/// own there (`fd2c:40a3:7be1::1`) and this Mac's addresses (as `ifconfig` lists them): the one
/// in the same /64 that is not the iPhone's.
pub fn mac_side(iphone: Ipv6Addr, ifconfig: &str) -> Option<Ipv6Addr> {
    let net = |a: &Ipv6Addr| a.segments()[..4].to_vec();
    ifconfig
        .lines()
        .filter_map(|l| l.trim().strip_prefix("inet6 "))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter_map(|a| a.split('%').next()?.parse::<Ipv6Addr>().ok())
        .find(|a| *a != iphone && net(a) == net(&iphone))
}

/// The run's address on this machine (`ws://127.0.0.1:52000/`), as one on the cable's network.
pub fn over_cable(url: &str, mac: Ipv6Addr, port: u16) -> String {
    let path = url.split_once("://").and_then(|(_, rest)| rest.find('/').map(|i| &rest[i..])).unwrap_or("/");
    format!("ws://[{mac}]:{port}{path}")
}

/// Runs `xcrun devicectl args…` to its end, with its JSON answer read from a file of its own.
async fn devicectl(args: &[&str]) -> Result<serde_json::Value, DeviceError> {
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let answer = std::env::temp_dir().join(format!("rehearse-devicectl-{}-{stamp}.json", std::process::id()));
    let mut all: Vec<String> = std::iter::once("devicectl").chain(args.iter().copied()).map(str::to_string).collect();
    all.extend(["--quiet".into(), "--json-output".into(), answer.to_string_lossy().into_owned()]);
    let mut command = rehearse_process::command(Path::new("xcrun"), &all, &std::env::temp_dir());
    let out = tokio::time::timeout(DEVICECTL_LIMIT, command.output())
        .await
        .map_err(|_| DeviceError(format!("`devicectl {}` took over {}s", args.join(" "), DEVICECTL_LIMIT.as_secs())))?
        .map_err(|e| DeviceError(format!("can't run xcrun, which comes with Xcode: {e}")))?;
    let json = std::fs::read_to_string(&answer).ok().and_then(|t| serde_json::from_str(&t).ok());
    let _ = std::fs::remove_file(&answer);
    if !out.status.success() {
        let said = json
            .as_ref()
            .and_then(|j: &serde_json::Value| j.pointer("/error/userInfo/NSLocalizedDescription/string"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string());
        return Err(DeviceError(format!("`devicectl {}` failed: {said}", args.join(" "))));
    }
    Ok(json.unwrap_or_default())
}

/// The team that signed a build (`TeamIdentifier=…` in what `codesign -dv` says), which the
/// runner is signed by too.
pub fn team_of(codesign: &str) -> Option<String> {
    codesign
        .lines()
        .find_map(|l| l.strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "not set")
        .map(str::to_string)
}

/// The names `permissions:` takes that the runner can ask again on an iPhone.
const ASKED_AGAIN: &[&str] = &[
    "microphone",
    "camera",
    "location",
    "backgroundLocation",
    "contacts",
    "calendar",
    "reminders",
    "photos",
    "media-library",
    "bluetooth",
    "homeKit",
];

/// What a real iPhone can do of `permissions:`: ask again, which the runner does. An answer
/// given ahead is a simulator's.
pub fn askable(answers: &BTreeMap<String, Permission>) -> Result<Vec<&str>, DeviceError> {
    let mut out = Vec::new();
    for (name, answer) in answers {
        if *answer != Permission::Ask {
            return Err(DeviceError(format!(
                "`{name}: {}` can be set ahead on a simulator; a real iPhone asks its person: give `{name}: ask`, \
                 and answer its alert in the flow with `system:`",
                match answer {
                    Permission::Allow => "allow",
                    Permission::Deny => "deny",
                    Permission::Ask => "ask",
                }
            )));
        }
        if !ASKED_AGAIN.contains(&name.as_str()) {
            return Err(DeviceError(format!(
                "permission `{name}` can't be asked again on an iPhone: it can ask {}",
                ASKED_AGAIN.join(", ")
            )));
        }
        out.push(name.as_str());
    }
    Ok(out)
}

/// A wired iPhone.
#[derive(Debug)]
pub struct Iphone {
    udid: String,
    name: String,
    /// The builds installed by this run, by bundle, with when they were made.
    installed: Mutex<BTreeMap<String, Option<SystemTime>>>,
    /// The apps this run started, by bundle: the outside driver reads those in front.
    launched: Arc<Mutex<BTreeSet<String>>>,
    /// The team that signed the apps, the runner's too: known once an app is installed.
    team: Mutex<Option<String>>,
    /// The runner, once started: kept to the end, which puts back what it changed.
    runner: tokio::sync::Mutex<Option<Arc<Runner>>>,
    /// What the run changed, to put back: the dark mode it found, and whether it set a place.
    was_dark: Mutex<Option<bool>>,
    placed: Mutex<bool>,
    changes: Changes,
    /// The cable's ends for each of the run's ports on this machine, by that port: the task that
    /// passes the iPhone's connections on, and the port it listens on. They end with the run, when
    /// it lets go of the device.
    cables: Mutex<BTreeMap<u16, (u16, tokio::task::JoinHandle<()>)>>,
}

impl Drop for Iphone {
    fn drop(&mut self) {
        for (_, (_, task)) in std::mem::take(&mut *lock(&self.cables)) {
            task.abort();
        }
    }
}

impl Iphone {
    /// Every wired iPhone, or only the one [`CHOSEN`] names. None but on a Mac.
    pub async fn wired() -> Vec<Iphone> {
        if !cfg!(target_os = "macos") {
            return Vec::new();
        }
        let Ok(list) = devicectl(&["list", "devices"]).await else { return Vec::new() };
        let only = std::env::var(CHOSEN).ok().filter(|v| !v.is_empty());
        parse_wired(&list.to_string())
            .into_iter()
            .filter(|w| only.as_ref().is_none_or(|o| *o == w.udid || *o == w.name))
            .map(Iphone::new)
            .collect()
    }

    fn new(w: Wired) -> Self {
        let changes = Changes::new(&w.udid);
        Iphone {
            udid: w.udid,
            name: w.name,
            installed: Mutex::default(),
            launched: Arc::default(),
            team: Mutex::default(),
            runner: tokio::sync::Mutex::default(),
            was_dark: Mutex::default(),
            placed: Mutex::default(),
            changes,
            cables: Mutex::default(),
        }
    }

    /// The runner on this iPhone: the one started, else one started now, signed as the apps are.
    async fn runner(&self) -> Result<Arc<Runner>, DeviceError> {
        let mut kept = self.runner.lock().await;
        let team = lock(&self.team).clone().ok_or_else(|| {
            DeviceError(
                "the outside driver on an iPhone is signed as the app is, and starts once the flow's app is on it"
                    .into(),
            )
        })?;
        let target = Target::Iphone { udid: self.udid.clone(), team };
        let r =
            Runner::get(&target, &self.changes).await.map_err(|e| DeviceError(format!("the outside driver: {e}")))?;
        *kept = Some(r.clone());
        Ok(r)
    }

    async fn outside(&self) -> Result<system::SystemDriver, DeviceError> {
        let runner = self.runner().await?;
        system::SystemDriver::new(runner, self.launched.clone()).await.map_err(|e| DeviceError(e.message))
    }

    async fn call(&self, op: &str, args: serde_json::Value) -> Result<serde_json::Value, DeviceError> {
        self.runner().await?.call(op, args).await.map_err(DeviceError)
    }

    pub fn udid(&self) -> &str {
        &self.udid
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn build(app: &AppSpec) -> Result<(&IosBuild, &str), DeviceError> {
        let build = app.ios.as_ref().ok_or_else(|| DeviceError("the app has no ios build".into()))?;
        let device = build.device.as_deref().ok_or_else(|| {
            DeviceError(
                "the app has no build for a real iPhone: give `ios: { device: build/ios/iphoneos/Runner.app }`, \
                 built with `flutter build ios --release --target lib/main_rehearse.dart`"
                    .into(),
            )
        })?;
        Ok((build, device))
    }

    async fn install(&self, build: &IosBuild, device: &str, base: &Path) -> Result<(), DeviceError> {
        let app = if Path::new(device).is_absolute() { PathBuf::from(device) } else { base.join(device) };
        let Ok(plist) = std::fs::metadata(app.join("Info.plist")) else {
            return Err(DeviceError(format!(
                "the app's build for a real iPhone is not at {}: build it with \
                 `flutter build ios --release --target lib/main_rehearse.dart`, signed for this iPhone",
                app.display()
            )));
        };
        if lock(&self.team).is_none() {
            let said = tokio::process::Command::new("codesign").arg("-dv").arg(&app).output().await;
            *lock(&self.team) = said.ok().and_then(|o| team_of(&String::from_utf8_lossy(&o.stderr)));
        }
        let made = plist.modified().ok();
        if lock(&self.installed).get(&build.bundle) == Some(&made) {
            return Ok(());
        }
        devicectl(&["device", "install", "app", "--device", &self.udid, &app.to_string_lossy()]).await?;
        lock(&self.installed).insert(build.bundle.clone(), made);
        Ok(())
    }

    /// The two ends of the cable's network: the iPhone's and this Mac's. The cable's network
    /// is made anew when the iPhone comes back, so both are asked each time.
    async fn cable(&self) -> Result<(Ipv6Addr, Ipv6Addr), DeviceError> {
        let list = devicectl(&["list", "devices"]).await?;
        let iphone = list
            .pointer("/result/devices")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .find(|d| d.pointer("/hardwareProperties/udid").and_then(serde_json::Value::as_str) == Some(&self.udid))
            .and_then(|d| d.pointer("/connectionProperties/tunnelIPAddress"))
            .and_then(serde_json::Value::as_str)
            .and_then(|a| a.parse::<Ipv6Addr>().ok())
            .ok_or_else(|| {
                DeviceError(format!("{}: its cable's network is not up: is it still plugged in?", self.name))
            })?;
        let ifconfig =
            tokio::process::Command::new("ifconfig").output().await.map_err(|e| DeviceError(e.to_string()))?;
        let mac = mac_side(iphone, &String::from_utf8_lossy(&ifconfig.stdout))
            .ok_or_else(|| DeviceError(format!("{}: this Mac has no address on its cable's network", self.name)))?;
        Ok((iphone, mac))
    }

    /// The address the app is given: the run's, on the cable's network, which this Mac listens on
    /// for as long as the run has the iPhone, passing each connection on to the run's own port.
    async fn dial_address(&self, url: &str) -> Result<String, DeviceError> {
        let port = url
            .rsplit_once(':')
            .and_then(|(_, p)| p.trim_end_matches('/').split('/').next()?.parse::<u16>().ok())
            .ok_or_else(|| DeviceError(format!("the run's address `{url}` has no port")))?;
        let (iphone, mac) = self.cable().await?;
        if let Some((listening, _)) = lock(&self.cables).get(&port) {
            return Ok(over_cable(url, mac, *listening));
        }
        let listener = TcpListener::bind(SocketAddr::new(mac.into(), 0))
            .await
            .map_err(|e| DeviceError(format!("can't listen on the cable's network ({mac}): {e}")))?;
        let listening = listener.local_addr().map_err(|e| DeviceError(e.to_string()))?.port();
        let task = tokio::spawn(async move {
            while let Ok((from_iphone, from)) = listener.accept().await {
                // Only the iPhone, from its end of the cable: no other address is on that network,
                // and anything else is refused unheard.
                if from.ip() != std::net::IpAddr::V6(iphone) {
                    continue;
                }
                tokio::spawn(async move {
                    let Ok(to_run) = TcpStream::connect(("127.0.0.1", port)).await else { return };
                    let (mut a, mut b) = (from_iphone, to_run);
                    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                });
            }
        });
        lock(&self.cables).insert(port, (listening, task));
        Ok(over_cable(url, mac, listening))
    }
}

#[async_trait]
impl Device for Iphone {
    fn platform(&self) -> &str {
        "ios"
    }

    fn serial(&self) -> Option<&str> {
        Some(&self.udid)
    }

    fn chosen_by(&self) -> Option<&str> {
        Some(CHOSEN)
    }

    fn can_run(&self, app: &AppSpec) -> bool {
        app.ios.as_ref().is_some_and(|b| b.device.is_some())
    }

    /// The app taken off and put on again. Its keychain items outlive it, as on any iPhone.
    async fn clear_state(&self, app: &AppSpec, base: &Path) -> Result<(), DeviceError> {
        let (build, device) = Self::build(app)?;
        // Fine when it isn't there.
        let _ = devicectl(&["device", "uninstall", "app", "--device", &self.udid, &build.bundle]).await;
        lock(&self.installed).remove(&build.bundle);
        self.install(build, device, base).await
    }

    async fn launch(&self, app: &AppSpec, l: &Launch) -> Result<Box<dyn Running>, DeviceError> {
        let (build, device) = Self::build(app)?;
        let asked = askable(&app.permissions)?;
        self.install(build, device, &l.base).await?;
        for name in asked {
            self.call("resetPermission", json!({ "bundle": build.bundle, "name": name })).await?;
        }
        let url = self.dial_address(&l.endpoint.url).await?;
        let mut args: Vec<String> = [
            "devicectl",
            "device",
            "process",
            "launch",
            "--device",
            &self.udid,
            "--console",
            "--terminate-existing",
            &build.bundle,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if let Some(locale) = &l.locale {
            args.extend(language_args(locale));
        }
        let mut command = rehearse_process::command(Path::new("xcrun"), &args, &std::env::temp_dir());
        let mut give = |name: &str, value: &str| {
            command.env(format!("DEVICECTL_CHILD_{name}"), value);
        };
        give(launch::URL, &url);
        give(launch::TOKEN, &l.endpoint.token);
        give(launch::NAME, &l.name);
        if !l.args.is_empty() {
            give(ARGS, &serde_json::Value::from(l.args.clone()).to_string());
        }
        let mut child =
            command.spawn().map_err(|e| DeviceError(format!("can't run xcrun, which comes with Xcode: {e}")))?;
        lock(&self.launched).insert(build.bundle.clone());
        let output: Arc<Mutex<VecDeque<String>>> = Arc::default();
        if let Some(out) = child.stdout.take() {
            follow(out, output.clone(), None);
        }
        if let Some(err) = child.stderr.take() {
            follow(err, output.clone(), None);
        }
        let running = Box::new(IphoneRunning { child: Mutex::new(Some(child)), output });
        if app.driver != AppDriver::Outside {
            return Ok(running);
        }
        // No driver inside: XCUITest reads the app in front.
        match self.outside().await {
            Ok(d) => Ok(Box::new(rehearse_ports::WithDriver { running, driver: Arc::new(d) })),
            Err(e) => {
                let _ = running.stop().await;
                Err(e)
            }
        }
    }

    fn has_system_screens(&self) -> bool {
        true
    }

    async fn system_driver(&self) -> Result<Arc<dyn Driver>, DeviceError> {
        Ok(Arc::new(self.outside().await?))
    }

    fn device_steps(&self) -> &[DeviceStep] {
        &[DeviceStep::Location, DeviceStep::DarkMode]
    }

    async fn set_dark_mode(&self, on: bool) -> Result<(), DeviceError> {
        let was = self.call("appearance", json!({})).await?.get("dark").and_then(serde_json::Value::as_bool);
        if lock(&self.was_dark).is_none() {
            *lock(&self.was_dark) = was;
        }
        self.call("appearance", json!({ "dark": on })).await.map(|_| ())
    }

    async fn dark_mode(&self) -> Option<bool> {
        self.call("appearance", json!({})).await.ok()?.get("dark").and_then(serde_json::Value::as_bool)
    }

    /// Where XCUITest says the iPhone is, for as long as it runs: its own place comes back after.
    async fn set_location(&self, place: Place) -> Result<(), DeviceError> {
        *lock(&self.placed) = true;
        self.call("location", json!({ "latitude": place.latitude, "longitude": place.longitude })).await.map(|_| ())
    }

    async fn set_permissions(&self, app: &AppSpec, answers: &BTreeMap<String, Permission>) -> Result<(), DeviceError> {
        let (build, _) = Self::build(app)?;
        for name in askable(answers)? {
            self.call("resetPermission", json!({ "bundle": build.bundle, "name": name })).await?;
        }
        Ok(())
    }

    /// The dark mode found, and the iPhone's own place; then the runner ended.
    async fn restore(&self) {
        let running = self.runner.lock().await.clone();
        if let Some(r) = running {
            let was_dark = lock(&self.was_dark).take();
            if let Some(dark) = was_dark {
                let _ = r.call("appearance", json!({ "dark": dark })).await;
            }
            let placed = std::mem::take(&mut *lock(&self.placed));
            if placed {
                let _ = r.call("location", json!({})).await;
            }
        }
        *self.runner.lock().await = None;
        for command in self.changes.take_all() {
            let _ = crate::put_back(&command).await;
        }
    }

    async fn record(&self) -> Result<Box<dyn Recording>, DeviceError> {
        crate::screen::IphoneRecording::start(&self.name, self.changes.clone())
            .await
            .map(|r| Box::new(r) as Box<dyn Recording>)
    }
}

/// An app started on an iPhone: `devicectl` stays with it, its console bridged, until it ends.
#[derive(Debug)]
struct IphoneRunning {
    child: Mutex<Option<Child>>,
    output: Arc<Mutex<VecDeque<String>>>,
}

#[async_trait]
impl Running for IphoneRunning {
    fn pid(&self) -> Option<u32> {
        None
    }

    async fn exited(&self) -> Option<String> {
        match lock(&self.child).as_mut() {
            None => Some("stopped".into()),
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.to_string()),
                Ok(None) => None,
                Err(e) => Some(e.to_string()),
            },
        }
    }

    /// `devicectl` ended, and the app with it: its console session is the app's.
    async fn stop(&self) -> Result<(), DeviceError> {
        let Some(mut child) = lock(&self.child).take() else { return Ok(()) };
        rehearse_process::kill_tree(&mut child).await;
        Ok(())
    }

    fn take_output(&self) -> Vec<String> {
        lock(&self.output).drain(..).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wired_paired_iphone_with_developer_mode() {
        let device = |udid: &str, kind: &str, transport: &str, mode: &str| {
            serde_json::json!({
                "hardwareProperties": { "udid": udid, "reality": "physical", "deviceType": kind },
                "connectionProperties": { "transportType": transport, "pairingState": "paired" },
                "deviceProperties": { "name": format!("phone {udid}"), "developerModeStatus": mode }
            })
        };
        let list = serde_json::json!({ "result": { "devices": [
            device("a", "iPhone", "wired", "enabled"),
            device("b", "iPhone", "localNetwork", "enabled"),
            device("c", "iPad", "wired", "enabled"),
            device("d", "iPhone", "wired", "disabled"),
        ] } });
        let found = parse_wired(&list.to_string());
        assert_eq!(found, vec![Wired { udid: "a".into(), name: "phone a".into() }]);
    }

    #[test]
    fn this_macs_end_of_the_cable_is_the_other_address_on_its_network() {
        let ifconfig = "utun3: flags=8051<UP>\n\tinet6 fe80::1%utun3 prefixlen 64\n\
            utun9: flags=8051<UP,POINTOPOINT>\n\tinet6 fe80::40e:b410%utun9 prefixlen 64 scopeid 0x27\n\
            \tinet6 fd18:f6e4:b0c0::2 prefixlen 64\nen0: flags=8863<UP>\n\tinet6 fd00:1::5 prefixlen 64\n";
        let iphone: Ipv6Addr = "fd18:f6e4:b0c0::1".parse().unwrap();
        assert_eq!(mac_side(iphone, ifconfig), Some("fd18:f6e4:b0c0::2".parse().unwrap()));
        assert_eq!(mac_side("fd99::1".parse().unwrap(), ifconfig), None);
    }

    #[test]
    fn the_team_that_signed_a_build() {
        let said = "Executable=/x/Runner.app/Runner\nIdentifier=dev.example\nTeamIdentifier=ABCDE12345\n";
        assert_eq!(team_of(said).as_deref(), Some("ABCDE12345"));
        assert_eq!(team_of("TeamIdentifier=not set\n"), None, "signed to run here only");
    }

    #[test]
    fn an_iphone_asks_again_and_no_more() {
        let ask = BTreeMap::from([("microphone".to_string(), Permission::Ask), ("camera".into(), Permission::Ask)]);
        assert_eq!(askable(&ask).unwrap(), ["camera", "microphone"]);
        let allow = BTreeMap::from([("camera".to_string(), Permission::Allow)]);
        let why = askable(&allow).unwrap_err().0;
        assert!(why.contains("`camera: allow`") && why.contains("`camera: ask`"), "{why}");
        let siri = BTreeMap::from([("siri".to_string(), Permission::Ask)]);
        assert!(askable(&siri).unwrap_err().0.contains("`siri` can't be asked again"));
    }

    #[test]
    fn the_runs_address_on_the_cable() {
        let mac: Ipv6Addr = "fd18:f6e4:b0c0::2".parse().unwrap();
        assert_eq!(over_cable("ws://127.0.0.1:52000/", mac, 61000), "ws://[fd18:f6e4:b0c0::2]:61000/");
    }
}
