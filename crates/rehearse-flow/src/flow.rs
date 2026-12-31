use std::collections::BTreeMap;

use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::{Captions, Dur, FlowError, Music, OrOff, Speak, Step, StepKind, Text, VoiceSpec};

/// A program and its arguments, with no shell between them. Where the
/// operating systems must differ: `{ windows: […], unix: […] }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Command {
    Same(Vec<Text>),
    PerOs {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        windows: Option<Vec<Text>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unix: Option<Vec<Text>>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PerOs {
    #[serde(default)]
    windows: Option<Vec<Text>>,
    #[serde(default)]
    unix: Option<Vec<Text>>,
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match Value::deserialize(d)? {
            v @ Value::Sequence(_) => serde_yaml_ng::from_value(v).map(Command::Same).map_err(D::Error::custom),
            v @ Value::Mapping(_) => {
                let p: PerOs = serde_yaml_ng::from_value(v).map_err(D::Error::custom)?;
                Ok(Command::PerOs { windows: p.windows, unix: p.unix })
            }
            Value::String(s) => Err(D::Error::custom(format!(
                "a command is a list, not a line: write `[{}]`. No shell reads it; for a shell's features, name the shell: [sh, -c, \"…\"]",
                s.split_whitespace().collect::<Vec<_>>().join(", ")
            ))),
            _ => Err(D::Error::custom("a command is a list: the program, then its arguments")),
        }
    }
}
impl Default for Command {
    fn default() -> Self {
        Command::Same(Vec::new())
    }
}

impl Command {
    pub fn validate(&self) -> Result<(), String> {
        let lists: Vec<&Vec<Text>> = match self {
            Command::Same(l) => vec![l],
            Command::PerOs { windows, unix } => {
                if windows.is_none() && unix.is_none() {
                    return Err("a command per OS needs `windows`, `unix`, or both".into());
                }
                windows.iter().chain(unix.iter()).collect()
            }
        };
        for l in lists {
            if l.first().is_none_or(|p| p.as_str().trim().is_empty()) {
                return Err(
                    "a command is a list: the program, then its arguments, such as [server, --seed, demo]".into()
                );
            }
        }
        Ok(())
    }

    /// The list for this OS, if the command has one.
    pub fn for_this_os(&self) -> Option<&[Text]> {
        match self {
            Command::Same(l) => Some(l),
            Command::PerOs { windows, unix } => {
                if cfg!(windows) {
                    windows.as_deref()
                } else {
                    unix.as_deref()
                }
            }
        }
    }
}

/// When a started command counts as ready.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// An address that answers with a status below 400.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http: Option<Text>,
    /// A port on this machine that accepts a connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// A line in the command's output that contains this text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Dur>,
}

/// One entry of `setup:`: a command run to its end, or one left running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupCommand {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Command>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Ready>,
}

impl SetupCommand {
    pub(crate) fn validate(&self) -> Result<(), String> {
        match (&self.run, &self.start) {
            (Some(c), None) => {
                if self.ready.is_some() {
                    return Err("`ready` goes with `start`: a `run` is ready when it ends".into());
                }
                c.validate()
            }
            (None, Some(c)) => {
                c.validate()?;
                if let Some(r) = &self.ready {
                    if r.http.is_none() && r.port.is_none() && r.line.is_none() {
                        return Err("`ready` needs `http`, `port` or `line`".into());
                    }
                    if let Some(h) = &r.http {
                        let s = h.as_str();
                        if !(s.starts_with("http://") || s.starts_with("${")) {
                            return Err(format!("`ready: http` checks an http:// address on this machine, not `{s}`"));
                        }
                    }
                }
                Ok(())
            }
            (Some(_), Some(_)) => Err("a setup entry is a `run` or a `start`, not both".into()),
            (None, None) => Err("a setup entry needs `run` or `start`".into()),
        }
    }
}

/// An Android app's build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndroidBuild {
    pub apk: String,
    pub package: String,
}

/// An iOS app's builds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosBuild {
    /// The `.app` folder, built for the simulator.
    pub app: String,
    /// Its bundle identifier.
    pub bundle: String,
    /// The `.app` folder built for real iPhones (`build/ios/iphoneos/Runner.app`), signed by Xcode for
    /// the one on this Mac's cable: with it, the flow can run there too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

/// An app: its build per platform, and how to start it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AppSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android: Option<AndroidBuild>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios: Option<IosBuild>,
    /// A web build: the folder `flutter build web` made (with its `index.html`), or an address it is served at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
    /// The app's own arguments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<Text>,
    /// The app's translation files (ARB or JSON), as a pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texts: Option<String>,
    /// Folders holding a desktop app's stored data, per OS, cleared before each flow.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data: BTreeMap<String, Vec<String>>,
    /// Which device, by its name in `devices:`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Whose phone it is on, where one device stands for several people's: an Android user, by name,
    /// made for the flow when the device has none. Without it, the device's first user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Keep the app's stored data from one flow to the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_state: bool,
    /// What the app may do before it asks, set after it is installed and
    /// cleared: `{ camera: allow, location: deny }`. A permission not listed
    /// is as a fresh install leaves it, so the app asks.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub permissions: BTreeMap<String, Permission>,
    /// Who drives the app: its own `rehearse_driver` (the default), or an
    /// outside driver that reads and touches it as a person would, for an app
    /// without one: any web page, a native Windows or Android app.
    #[serde(default, skip_serializing_if = "AppDriver::is_inside")]
    pub driver: AppDriver,
}

/// Who drives an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppDriver {
    /// `rehearse_driver`, compiled into the app.
    #[default]
    Rehearse,
    /// The platform's outside driver: the browser's, UI Automation on Windows, UIAutomator on Android.
    Outside,
}

impl AppDriver {
    pub fn is_inside(&self) -> bool {
        *self == AppDriver::Rehearse
    }
}

/// An answer given up front to a permission the app would ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    /// Granted, so the app is never asked.
    Allow,
    /// Refused for good, so asking shows nothing and the app hears no.
    Deny,
    /// Not granted, so the app asks and the system's dialog shows.
    Ask,
}

impl AppSpec {
    pub fn platforms(&self) -> Vec<&'static str> {
        let mut p = Vec::new();
        if self.windows.is_some() {
            p.push("windows");
        }
        if self.macos.is_some() {
            p.push("macos");
        }
        if self.linux.is_some() {
            p.push("linux");
        }
        if self.android.is_some() {
            p.push("android");
        }
        if self.ios.is_some() {
            p.push("ios");
        }
        if self.web.is_some() {
            p.push("web");
        }
        p
    }

    /// The app with every `${…}` in where its builds are put through `resolve`, so one environment's
    /// address or build is another's. Not `data:`, whose folders are deleted: those are only what is written.
    pub fn resolved<E>(&self, resolve: impl Fn(&str) -> Result<String, E>) -> Result<AppSpec, E> {
        let one = |s: &Option<String>| s.as_deref().map(&resolve).transpose();
        let android = match &self.android {
            Some(a) => Some(AndroidBuild { apk: resolve(&a.apk)?, package: resolve(&a.package)? }),
            None => None,
        };
        let ios = match &self.ios {
            Some(i) => Some(IosBuild {
                app: resolve(&i.app)?,
                bundle: resolve(&i.bundle)?,
                device: i.device.as_deref().map(&resolve).transpose()?,
            }),
            None => None,
        };
        Ok(AppSpec {
            windows: one(&self.windows)?,
            macos: one(&self.macos)?,
            linux: one(&self.linux)?,
            web: one(&self.web)?,
            android,
            ios,
            ..self.clone()
        })
    }

    pub(crate) fn check_data(&self) -> Result<(), String> {
        match self.data.values().flatten().find(|d| d.contains("${")) {
            Some(d) => Err(format!("`data` folders are deleted, so `{d}` is written out in full, with no `${{…}}`")),
            None => Ok(()),
        }
    }

    /// The desktop executable for a platform.
    pub fn desktop_build(&self, platform: &str) -> Option<&str> {
        match platform {
            "windows" => self.windows.as_deref(),
            "macos" => self.macos.as_deref(),
            "linux" => self.linux.as_deref(),
            _ => None,
        }
    }
}

/// Whether a name can be an Android user's here: a word, and not a number, which is how
/// Android tells its users apart and differs from one device to the next.
fn check_user(name: &str) -> Result<(), String> {
    let word =
        !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    if !word || name.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("`user: {name}` is a name of letters, digits, `-` and `_`, such as `staff`, not a number"));
    }
    Ok(())
}

/// A device a flow names.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSpec {
    /// The screen lock the runner sets, and puts back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<String>,
    /// Where the device is: `windows`, `macos`, `linux`, `android` or `ios`, so apps on
    /// different devices can share a flow (a desktop and a phone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// A flow, as read from its file, with its apps' own blocks.
pub type Flow = FlowOf<AppSpec>;

/// A flow whose apps are each an `A`: their blocks in a [`Flow`]; as a file writes them, either
/// that or a name ([`AppAsWritten`]).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "A: Deserialize<'de>"))]
pub struct FlowOf<A> {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Facts about the flow for the results: `{ team: payments, ticket: PAY-12 }`, in `junit.xml`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
    /// A video of the screen for the whole flow, in the results.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub video: bool,
    /// The guide `rehearse guide` writes from the flow: its title and first words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guide: Option<GuideSpec>,
    /// The one app, when the flow has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<A>,
    /// Several apps, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub apps: BTreeMap<String, A>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<String, DeviceSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<SetupCommand>,
    /// Accounts `http` steps sign in as, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub accounts: BTreeMap<String, crate::steps::Account>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vars: BTreeMap<String, Value>,
    /// Ports of this machine an Android device should reach.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reverse: Vec<u16>,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teardown: Vec<Step>,
    /// The apps the file only names, by their name in the flow: the workspace's name for each, and its
    /// block as it was then. [`Flow::to_yaml`] writes the name again.
    #[serde(skip)]
    named: BTreeMap<String, (String, AppSpec)>,
}

/// An app in a flow's file: its block, or the name of one in the workspace's `apps:`.
enum AppAsWritten {
    Named(String),
    Block(Box<AppSpec>),
}

impl<'de> Deserialize<'de> for AppAsWritten {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Either;
        impl<'de> Visitor<'de> for Either {
            type Value = AppAsWritten;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an app's block, or the name of an app in rehearse.yaml's `apps:`")
            }
            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<AppAsWritten, E> {
                Ok(AppAsWritten::Named(name.to_string()))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<AppAsWritten, A::Error> {
                AppSpec::deserialize(MapAccessDeserializer::new(map)).map(|a| AppAsWritten::Block(Box::new(a)))
            }
        }
        d.deserialize_any(Either)
    }
}

impl FlowOf<AppAsWritten> {
    /// The flow, with the workspace's own app in place of each name.
    fn with_apps_of(self, ws: &crate::Workspace) -> Result<Flow, FlowError> {
        let mut named = BTreeMap::new();
        let mut app = |in_flow: &str, a: AppAsWritten| match a {
            AppAsWritten::Block(spec) => Ok(*spec),
            AppAsWritten::Named(name) => {
                let spec = ws.apps.get(&name).cloned().ok_or_else(|| {
                    let known: Vec<&str> = ws.apps.keys().map(String::as_str).collect();
                    FlowError::new(if known.is_empty() {
                        format!("app `{name}` names a workspace app, and rehearse.yaml has no `apps:`")
                    } else {
                        format!("app `{name}` is not in rehearse.yaml's `apps:`, which has: {}", known.join(", "))
                    })
                })?;
                named.insert(in_flow.to_string(), (name, spec.clone()));
                Ok(spec)
            }
        };
        Ok(Flow {
            app: self.app.map(|a| app(SINGLE_APP, a)).transpose()?,
            apps: (self.apps.into_iter())
                .map(|(name, a)| app(&name, a).map(|spec| (name, spec)))
                .collect::<Result<_, FlowError>>()?,
            named,
            name: self.name,
            tags: self.tags,
            properties: self.properties,
            video: self.video,
            guide: self.guide,
            devices: self.devices,
            setup: self.setup,
            accounts: self.accounts,
            vars: self.vars,
            reverse: self.reverse,
            steps: self.steps,
            teardown: self.teardown,
        })
    }
}

/// The name a flow's single `app:` goes by.
pub const SINGLE_APP: &str = "app";

/// What `system:` steps go to: the device's outside driver. No app may take the name.
pub const SYSTEM: &str = "system";

impl Flow {
    /// Whether an app started for one of these flows serves the other as well: the same apps,
    /// devices, setup, accounts, variables and ports. Their names, tags and steps may differ.
    pub fn same_setup(&self, other: &Flow) -> bool {
        self.app == other.app
            && self.apps == other.apps
            && self.devices == other.devices
            && self.setup == other.setup
            && self.accounts == other.accounts
            && self.vars == other.vars
            && self.reverse == other.reverse
    }

    /// Reads and checks a flow.
    pub fn from_yaml(text: &str) -> Result<Flow, FlowError> {
        let flow: Flow = serde_yaml_ng::from_str(text).map_err(|e| FlowError::from_yaml(&e))?;
        flow.checked(text)
    }

    /// Reads and checks a flow whose apps may be named from the workspace:
    /// `app: till` stands for the workspace's `apps: { till: … }`.
    pub fn from_yaml_in(text: &str, ws: &crate::Workspace) -> Result<Flow, FlowError> {
        // Read from the text itself, names and all, so errors keep their line numbers.
        let written: FlowOf<AppAsWritten> = serde_yaml_ng::from_str(text).map_err(|e| FlowError::from_yaml(&e))?;
        written.with_apps_of(ws)?.checked(text)
    }

    /// The flow, once it is checked as a whole: what is wrong with a step has that step's line in the text.
    fn checked(self, text: &str) -> Result<Flow, FlowError> {
        self.validate_all_but_steps().map_err(FlowError::new)?;
        self.validate_steps().map_err(|f| FlowError::in_step(text, (f.list, f.n), f.message))?;
        Ok(self)
    }

    /// The flow as YAML. An app its file named from the workspace is named again; one changed since is
    /// written out.
    pub fn to_yaml(&self) -> Result<String, FlowError> {
        let written = |e: serde_yaml_ng::Error| FlowError::new(e.to_string());
        let mut flow = serde_yaml_ng::to_value(self).map_err(written)?;
        for (in_flow, (name, spec)) in &self.named {
            let (now, place) = match &self.app {
                Some(app) => (Some(app), flow.get_mut("app")),
                None => (self.apps.get(in_flow), flow.get_mut("apps").and_then(|apps| apps.get_mut(in_flow))),
            };
            if let (true, Some(place)) = (now == Some(spec), place) {
                *place = Value::String(name.clone());
            }
        }
        serde_yaml_ng::to_string(&flow).map_err(written)
    }

    /// The flow's apps by name: `app:` is named `app`.
    pub fn all_apps(&self) -> BTreeMap<String, &AppSpec> {
        let mut out: BTreeMap<String, &AppSpec> = self.apps.iter().map(|(k, v)| (k.clone(), v)).collect();
        if let Some(a) = &self.app {
            out.insert(SINGLE_APP.into(), a);
        }
        out
    }

    /// What serde can't check.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_all_but_steps()?;
        self.validate_steps().map_err(|f| f.message)
    }

    fn validate_all_but_steps(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a flow needs a `name`".into());
        }
        if self.app.is_some() && !self.apps.is_empty() {
            return Err("a flow has `app` (one app) or `apps` (several by name), not both".into());
        }
        let apps = self.all_apps();
        for (name, d) in &self.devices {
            if let Some(p) = &d.platform {
                if !crate::Workspace::PLATFORMS.contains(&p.as_str()) {
                    return Err(format!(
                        "device `{name}`: `platform: {p}` is not a platform: {}",
                        crate::Workspace::PLATFORMS.join(", ")
                    ));
                }
            }
            if let Some(pin) = &d.pin {
                if !(4..=16).contains(&pin.len()) || !pin.chars().all(|c| c.is_ascii_digit()) {
                    return Err(format!("device `{name}`: a PIN is 4 to 16 digits, in quotes: `pin: \"1234\"`"));
                }
            }
        }
        if apps.contains_key(SYSTEM) {
            return Err(format!("`{SYSTEM}` names the device's own screens in a flow, so no app can be called that"));
        }
        for (name, app) in &apps {
            if app.platforms().is_empty() {
                return Err(format!(
                    "app `{name}` has no build: give `windows`, `macos`, `linux`, `android`, `ios` or `web`"
                ));
            }
            if let Some(d) = &app.device {
                if !self.devices.contains_key(d) {
                    return Err(format!("app `{name}` names device `{d}`, which `devices:` does not list"));
                }
            }
            if let Some(u) = &app.user {
                check_user(u).map_err(|e| format!("app `{name}`: {e}"))?;
                if app.android.is_none() {
                    return Err(format!(
                        "app `{name}`: `user: {u}` is an Android user, and the app has no `android` build: elsewhere, \
                         two people are two apps, or two devices"
                    ));
                }
            }
            app.check_data().map_err(|e| format!("app `{name}`: {e}"))?;
            for os in app.data.keys() {
                if !["windows", "macos", "linux"].contains(&os.as_str()) {
                    return Err(format!(
                        "app `{name}`: `data` is listed per desktop OS (windows, macos, linux), not `{os}`"
                    ));
                }
            }
        }
        // The same person's same app, twice on one phone, is one app.
        let people: Vec<(&String, &AppSpec)> =
            apps.iter().filter(|(_, a)| a.platforms() == ["android"]).map(|(n, a)| (n, *a)).collect();
        for (i, (name, a)) in people.iter().enumerate() {
            let same = |b: &AppSpec| {
                a.device == b.device
                    && a.user == b.user
                    && a.android.as_ref().map(|x| &x.package) == b.android.as_ref().map(|x| &x.package)
            };
            if let Some((other, _)) = people[i + 1..].iter().find(|(_, b)| same(b)) {
                return Err(format!(
                    "apps `{name}` and `{other}` are the same package on one device for the same person: give one a \
                     `user:` (another person's phone, on the same device), or a `device:` of its own"
                ));
            }
        }
        for (i, s) in self.setup.iter().enumerate() {
            s.validate().map_err(|e| format!("setup entry {}: {e}", i + 1))?;
        }
        for name in self.vars.keys() {
            crate::steps::check_variable_name(name)?;
        }
        if let Some(g) = &self.guide {
            g.check()?;
        }
        if self.steps.is_empty() {
            return Err("a flow needs at least one step".into());
        }
        Ok(())
    }

    fn validate_steps(&self) -> Result<(), StepFault> {
        let apps = self.all_apps();
        for (list, steps) in [("steps", &self.steps), ("teardown", &self.teardown)] {
            for (n, s) in steps.iter().enumerate() {
                let above = Above { on: None, platforms: crate::Workspace::PLATFORMS.to_vec(), unknown: false };
                self.check_steps_under(s, n + 1, list, &apps, &above).map_err(|message| StepFault {
                    list,
                    n,
                    message,
                })?;
            }
        }
        Ok(())
    }

    /// Checks a step and those it holds, which take its `on:` unless they name an app themselves, and
    /// run only where it does.
    fn check_steps_under(
        &self,
        step: &Step,
        n: usize,
        where_: &str,
        apps: &BTreeMap<String, &AppSpec>,
        above: &Above<'_>,
    ) -> Result<(), String> {
        check_step(step, n, where_, apps, apps.len() > 1, above.on)?;
        let here = above.within(step);
        self.check_platforms(step, n, where_, apps, &here)?;
        for inner in step.kind.inner_steps() {
            self.check_steps_under(inner, n, where_, apps, &here)?;
        }
        Ok(())
    }

    /// Refuses a step that no build of its app can do: it would fail wherever the flow runs. Not one
    /// that is `optional`, whose failure is no more than a warning.
    fn check_platforms(
        &self,
        step: &Step,
        n: usize,
        where_: &str,
        apps: &BTreeMap<String, &AppSpec>,
        here: &Above<'_>,
    ) -> Result<(), String> {
        let Some(only) = step.kind.only_on() else { return Ok(()) };
        if here.unknown || step.optional {
            return Ok(());
        }
        // A step of the device's that names no app is for the one device the apps are on.
        let mut runs_on: Vec<&str> = Vec::new();
        for (_, app) in apps.iter().filter(|(name, _)| here.on.is_none_or(|on| on == *name)) {
            let device = app.device.as_ref().and_then(|d| self.devices.get(d)).and_then(|d| d.platform.as_deref());
            runs_on.extend(app.platforms().into_iter().filter(|p| device.is_none_or(|d| d == *p)));
        }
        runs_on.retain(|p| here.platforms.contains(p));
        runs_on.dedup();
        if runs_on.is_empty() || runs_on.iter().any(|p| only.contains(p)) {
            return Ok(());
        }
        let verb = step.kind.verb();
        Err(format!(
            "{where_} {n} ({verb}): `{verb}` can't be done on {}, only on {}",
            runs_on.join(" or "),
            only.join(", ")
        ))
    }
}

/// What is wrong with a step in its flow, and which one it is, from 0, of `steps` or `teardown`.
struct StepFault {
    list: &'static str,
    n: usize,
    message: String,
}

/// What a step has from those it is in.
#[derive(Clone)]
struct Above<'a> {
    /// The app they name.
    on: Option<&'a str>,
    /// The platforms their conditions leave.
    platforms: Vec<&'static str>,
    /// Whether one runs only where a `${…}` says, which may well be about the platform.
    unknown: bool,
}

impl<'a> Above<'a> {
    /// The same for the steps this one holds, and for itself.
    fn within(&self, step: &'a Step) -> Above<'a> {
        let mut here = self.clone();
        here.on = step.on.as_deref().or(self.on);
        let looped = match &step.kind {
            StepKind::Repeat(r) => r.while_.as_ref(),
            _ => None,
        };
        for c in step.when.iter().chain(looped) {
            here.platforms.retain(|p| c.platform.as_deref().is_none_or(|only| only == *p));
            here.unknown |= c.expression.is_some();
        }
        here
    }
}

fn check_step(
    step: &Step,
    n: usize,
    where_: &str,
    apps: &BTreeMap<String, &AppSpec>,
    multi: bool,
    inherited: Option<&str>,
) -> Result<(), String> {
    let needs_app = !matches!(
        step.kind,
        StepKind::Wait(_)
            | StepKind::Run(_)
            | StepKind::Repeat(_)
            | StepKind::Retry(_)
            | StepKind::FlowStep(_)
            | StepKind::Http(_)
            | StepKind::Script(_)
            | StepKind::Eval(_)
            | StepKind::Check(_)
            | StepKind::System(_)
            | StepKind::Location(_)
            | StepKind::Travel(_)
            | StepKind::Orientation(_)
            | StepKind::DarkMode(_)
            | StepKind::AddMedia(_)
    );
    match &step.on {
        Some(on) if !apps.contains_key(on) => {
            let names: Vec<&str> = apps.keys().map(String::as_str).collect();
            Err(format!(
                "{where_} {n} ({}): `on: {on}` names no app; the apps are: {}",
                step.kind.verb(),
                names.join(", ")
            ))
        }
        None if multi && needs_app && inherited.is_none() => Err(format!(
            "{where_} {n} ({}): this flow has several apps, so the step needs `on:` to say which",
            step.kind.verb()
        )),
        None if apps.is_empty() && needs_app => {
            Err(format!("{where_} {n} ({}): the step needs an app, and the flow has no `app:`", step.kind.verb()))
        }
        _ => Ok(()),
    }
}

/// Words in every language, or per language: `{ en: All set, de: Fertig }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, expecting = "words, or words per language: { en: ..., de: ... }")]
pub enum Words {
    Same(String),
    PerLanguage(BTreeMap<String, String>),
}

impl Words {
    /// The words for `locale` (`de-DE`): its own, else its language's, else English, else the first there are.
    pub fn in_language(&self, locale: &str) -> &str {
        match self {
            Words::Same(w) => w,
            Words::PerLanguage(by) => pick_language(by, locale).unwrap_or_default(),
        }
    }
}

/// The words for a locale, from those per language.
pub fn pick_language<'w>(by: &'w BTreeMap<String, String>, locale: &str) -> Option<&'w str> {
    let lang = locale.split(['-', '_']).next().unwrap_or(locale);
    by.get(locale).or_else(|| by.get(lang)).or_else(|| by.get("en")).or_else(|| by.values().next()).map(String::as_str)
}

/// The keys of a video's look, in one place: a flow's or workspace's `guide:` ([`GuideSpec`]), what the
/// two come to ([`GuideLook`]), and how one goes over the other.
macro_rules! look {
    ($($(#[$doc:meta])* $name:ident: $of:ty,)*) => {
        /// A guide's title and opening, from a flow's `guide:`, and how its video
        /// looks; in the workspace's `guide:`, the look every guide starts from.
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct GuideSpec {
            /// Its heading; the flow's name when none.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub title: Option<String>,
            /// Markdown before the first step.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub intro: Option<String>,
            /// What none of its pictures shows, on any screen. A flow's and the workspace's both hold.
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            pub blur: Vec<crate::Selector>,
            $($(#[$doc])* #[serde(default, skip_serializing_if = "Option::is_none")] pub $name: Option<$of>,)*
        }

        /// How a video guide looks. Each is chosen by the flow, else the workspace, else as said.
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct GuideLook {
            $($(#[$doc])* #[serde(default, skip_serializing_if = "Option::is_none")] pub $name: Option<$of>,)*
        }

        impl GuideSpec {
            /// How its video looks (see [`GuideLook`]).
            pub fn look(&self) -> GuideLook {
                GuideLook { $($name: self.$name.clone(),)* }
            }
        }

        impl GuideLook {
            /// This look, with what it leaves unsaid taken from `under`.
            pub fn over(&self, under: &GuideLook) -> GuideLook {
                let mut look = GuideLook { $($name: self.$name.clone().or_else(|| under.$name.clone()),)* };
                if let (Some(ours), Some(theirs)) = (&self.captions, &under.captions) {
                    look.captions = Some(ours.over(theirs));
                }
                look
            }
        }
    };
}

look! {
    /// The design: `guide` (calm, the default), `promo` (lively), or a folder of the workspace with a `style.css`.
    style: String,
    /// Around the screen: `phone`, `browser`, `window`, `none`, or `auto` (the platform's).
    frame: String,
    /// What touches: `finger`, `cursor`, `none`, or `auto` (a finger on a phone).
    pointer: String,
    /// `light` or `dark`; the style's own when none.
    theme: String,
    /// The highlight's and the captions' colour: `#4f46e5`.
    accent: String,
    /// Behind it all: a colour (`#101426`), or a picture from the workspace's folder.
    background: String,
    /// A font family for the words.
    font: String,
    /// Where the words are, and how they are set.
    captions: Captions,
    /// `1080p` (the default), `720p`, `1440p`, `2160p`, `square` or `vertical`.
    size: String,
    /// Frames a second: 30 (the default) or 60.
    fps: u32,
    /// Seconds a step holds; with none, by its words.
    pace: f64,
    /// The title card before the steps: on unless `false`.
    title_card: bool,
    /// The end card after them: on unless `false`.
    end_card: bool,
    /// The end card's words; "Done" in English when none.
    done: Words,
    /// A picture for the title card, from the workspace's folder.
    logo: String,
    /// Music under it all.
    music: OrOff<Music>,
    /// Who speaks the words.
    voice: OrOff<VoiceSpec>,
    /// What is heard over the title card, in place of the title and the intro.
    speak: Speak,
}

impl GuideSpec {
    /// What it holds that makes no sense, said for a person.
    pub fn check(&self) -> Result<(), String> {
        let one_of = |v: &Option<String>, key: &str, ok: &[&str]| match v {
            Some(x) if !ok.contains(&x.as_str()) => Err(format!("guide: `{key}: {x}` is one of {}", ok.join(", "))),
            _ => Ok(()),
        };
        one_of(&self.frame, "frame", &["auto", "phone", "browser", "window", "none"])?;
        one_of(&self.pointer, "pointer", &["auto", "finger", "cursor", "none"])?;
        one_of(&self.theme, "theme", &["light", "dark"])?;
        self.captions.as_ref().map_or(Ok(()), Captions::check)?;
        one_of(&self.size, "size", &GuideLook::SIZES.map(|(name, _)| name))?;
        if let Some(a) = self.accent.as_ref().filter(|a| !is_colour(a)) {
            return Err(format!("guide: `accent: {a}` is a colour such as \"#4f46e5\""));
        }
        if let Some(b) = self.background.as_ref().filter(|b| b.starts_with('#') && !is_colour(b)) {
            return Err(format!("guide: `background: {b}` is a colour such as \"#101426\", or a picture's file"));
        }
        if let Some(s) = &self.style {
            let up = std::path::Path::new(s).components().any(|c| !matches!(c, std::path::Component::Normal(_)));
            if s.is_empty() || up {
                return Err(format!(
                    "guide: `style: {s}` is {}, or a folder inside the workspace, such as styles/acme",
                    GuideLook::STYLES.join(", ")
                ));
            }
        }
        if self.fps.is_some_and(|f| f != 30 && f != 60) {
            return Err("guide: `fps` is 30 or 60".into());
        }
        if self.pace.is_some_and(|p| !(1.0..=30.0).contains(&p)) {
            return Err("guide: `pace` is seconds a step, 1 to 30".into());
        }
        self.music.as_ref().and_then(OrOff::on).map_or(Ok(()), Music::check)?;
        self.voice.as_ref().and_then(OrOff::on).map_or(Ok(()), VoiceSpec::check)?;
        self.speak.as_ref().map_or(Ok(()), Speak::check_opening)?;
        crate::show::check_blur(&self.blur).map_err(|e| format!("guide: {e}"))
    }
}

/// `#rrggbb`.
fn is_colour(s: &str) -> bool {
    s.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

impl GuideLook {
    /// The designs Rehearse has.
    pub const STYLES: &'static [&'static str] = &["guide", "promo"];
    /// The sizes a video may have, in pixels, the first when none is chosen.
    pub const SIZES: [(&'static str, (u32, u32)); 6] = [
        ("1080p", (1920, 1080)),
        ("720p", (1280, 720)),
        ("1440p", (2560, 1440)),
        ("2160p", (3840, 2160)),
        ("square", (1080, 1080)),
        ("vertical", (1080, 1920)),
    ];

    /// The video's width and height.
    pub fn pixels(&self) -> (u32, u32) {
        let of = |(name, _): &&(&str, _)| Some(*name) == self.size.as_deref();
        Self::SIZES.iter().find(of).unwrap_or(&Self::SIZES[0]).1
    }

    pub fn is_empty(&self) -> bool {
        *self == GuideLook::default()
    }

    /// The folder of a style of one's own, when it is one.
    pub fn own_style(&self) -> Option<&str> {
        self.style.as_deref().filter(|s| !Self::STYLES.contains(s))
    }

    /// The look with its files' names whole: each is given from the workspace's folder, `base`.
    pub fn from_folder(mut self, base: &std::path::Path) -> GuideLook {
        let whole = |name: String| base.join(name).to_string_lossy().into_owned();
        if self.own_style().is_some() {
            self.style = self.style.map(whole);
        }
        self.background = self.background.map(|b| if b.starts_with('#') { b } else { whole(b) });
        self.logo = self.logo.map(whole);
        if let Some(OrOff::On(m)) = &mut self.music {
            m.file = whole(std::mem::take(&mut m.file));
        }
        self.speak = self.speak.map(|s| match s {
            Speak::Recorded(r) => Speak::Recorded(r.renamed(whole)),
            words => words,
        });
        self
    }
}
