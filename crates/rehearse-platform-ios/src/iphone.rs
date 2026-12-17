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
//! Only a wired iPhone, paired with this Mac, with Developer Mode on. No outside driver,
//! device steps or video yet.

use std::collections::{BTreeMap, VecDeque};
use std::net::{Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use rehearse_flow::{AppSpec, IosBuild};
use rehearse_ports::{Device, DeviceError, Launch, Running};
use rehearse_protocol::launch;
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Child;

use crate::{ARGS, CHOSEN, follow, language_args, lock};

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

/// A wired iPhone.
#[derive(Debug)]
pub struct Iphone {
    udid: String,
    name: String,
    /// The builds installed by this run, by bundle, with when they were made.
    installed: Mutex<BTreeMap<String, Option<SystemTime>>>,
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
            .map(|w| Iphone { udid: w.udid, name: w.name, installed: Mutex::default(), cables: Mutex::default() })
            .collect()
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
        if !app.permissions.is_empty() {
            return Err(DeviceError(
                "`permissions:` are set on a simulator; a real iPhone asks its person: answer its alert in the flow"
                    .into(),
            ));
        }
        if app.driver == rehearse_flow::AppDriver::Outside {
            return Err(DeviceError("`driver: outside` on a real iPhone comes later; today on simulators".into()));
        }
        self.install(build, device, &l.base).await?;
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
        let output: Arc<Mutex<VecDeque<String>>> = Arc::default();
        if let Some(out) = child.stdout.take() {
            follow(out, output.clone(), None);
        }
        if let Some(err) = child.stderr.take() {
            follow(err, output.clone(), None);
        }
        Ok(Box::new(IphoneRunning { child: Mutex::new(Some(child)), output }))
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
    fn the_runs_address_on_the_cable() {
        let mac: Ipv6Addr = "fd18:f6e4:b0c0::2".parse().unwrap();
        assert_eq!(over_cable("ws://127.0.0.1:52000/", mac, 61000), "ws://[fd18:f6e4:b0c0::2]:61000/");
    }
}
