//! Steps that change the device around the app: where it is, how it is
//! held, its colours, its window, its pictures, its clipboard, its keyboard.
//! Each is done where the platform allows, and fails `unsupported`, by name,
//! where it doesn't.

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::app::{empty, nothing};
use super::shared::{StepArgs, plain, variable_name, write};
use crate::{Dur, Text};

/// A place on Earth, in degrees: `"52.37,4.89"`, or `{ latitude, longitude }`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    fn parse(v: Value, verb: &str) -> Result<Place, String> {
        let p = match v {
            Value::String(s) => {
                let (lat, lon) = s.split_once(',').ok_or_else(|| bad_place(verb))?;
                Place {
                    latitude: lat.trim().parse().map_err(|_| bad_place(verb))?,
                    longitude: lon.trim().parse().map_err(|_| bad_place(verb))?,
                }
            }
            other => plain::<Place>(other).map_err(|_| bad_place(verb))?,
        };
        if !(-90.0..=90.0).contains(&p.latitude) || !(-180.0..=180.0).contains(&p.longitude) {
            return Err(format!("`{verb}`: a latitude is -90 to 90, a longitude -180 to 180"));
        }
        Ok(p)
    }

    fn text(&self) -> String {
        format!("{},{}", self.latitude, self.longitude)
    }
}

fn bad_place(verb: &str) -> String {
    format!("`{verb}` takes a place, \"latitude,longitude\" in degrees: \"52.37,4.89\"")
}

/// The device's location: `location: "52.37,4.89"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Location {
    pub place: Place,
}

impl StepArgs for Location {
    fn parse(v: Value) -> Result<Self, String> {
        Ok(Location { place: Place::parse(v, "location")? })
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::String(self.place.text()))
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TravelMap {
    route: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration: Option<Dur>,
}

/// The device moved along a route, place to place, over a time:
/// `travel: { route: ["52.37,4.89", "52.38,4.90"], duration: 10s }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Travel {
    pub route: Vec<Place>,
    pub duration: Dur,
}

impl Travel {
    pub const DEFAULT: std::time::Duration = std::time::Duration::from_secs(10);
}

impl StepArgs for Travel {
    fn parse(v: Value) -> Result<Self, String> {
        let m: TravelMap =
            plain(v).map_err(|e| format!("`travel` takes `route:`, two places or more, and `duration:`: {e}"))?;
        if m.route.len() < 2 {
            return Err("`travel` needs a `route` of two places or more".into());
        }
        let route = m.route.into_iter().map(|p| Place::parse(p, "travel")).collect::<Result<Vec<_>, _>>()?;
        Ok(Travel { route, duration: m.duration.unwrap_or(Dur(Travel::DEFAULT)) })
    }
    fn to_value(&self) -> Result<Value, String> {
        let route = self.route.iter().map(|p| Value::String(p.text())).collect();
        write(&TravelMap { route, duration: Some(self.duration) })
    }
}

/// How the device is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl StepArgs for Orientation {
    fn parse(v: Value) -> Result<Self, String> {
        plain(v).map_err(|_| "`orientation` is `portrait` or `landscape`".to_string())
    }
    fn to_value(&self) -> Result<Value, String> {
        write(self)
    }
}

/// The system's dark mode, on or off: `darkMode: true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DarkMode {
    pub on: bool,
}

impl StepArgs for DarkMode {
    fn parse(v: Value) -> Result<Self, String> {
        match v {
            Value::Bool(on) => Ok(DarkMode { on }),
            _ => Err("`darkMode` is `true` or `false`".into()),
        }
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(Value::Bool(self.on))
    }
}

/// The app's window, this size in logical pixels: `window: { width: 800, height: 600 }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub width: u32,
    pub height: u32,
}

impl StepArgs for Window {
    fn parse(v: Value) -> Result<Self, String> {
        let w: Window = plain(v).map_err(|_| "`window` takes `{ width: 800, height: 600 }`".to_string())?;
        if !(100..=10_000).contains(&w.width) || !(100..=10_000).contains(&w.height) {
            return Err("`window`: a width and a height are 100 to 10000".into());
        }
        Ok(w)
    }
    fn to_value(&self) -> Result<Value, String> {
        write(self)
    }
}

/// Pictures or videos put in the device's gallery, for the app to pick:
/// `addMedia: photos/receipt.jpg`, or a list.
#[derive(Debug, Clone, PartialEq)]
pub struct AddMedia {
    pub files: Vec<Text>,
}

impl StepArgs for AddMedia {
    fn parse(v: Value) -> Result<Self, String> {
        let files: Vec<Text> = match v {
            Value::String(s) => vec![Text(s)],
            other => plain(other).map_err(|_| "`addMedia` takes a file, or a list of them".to_string())?,
        };
        if files.is_empty() || files.iter().any(|f| f.0.trim().is_empty()) {
            return Err("`addMedia` takes a file, or a list of them".into());
        }
        Ok(AddMedia { files })
    }
    fn to_value(&self) -> Result<Value, String> {
        match self.files.as_slice() {
            [one] => Ok(Value::String(one.0.clone())),
            many => write(&many.iter().map(|t| t.0.clone()).collect::<Vec<_>>()),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ClipboardMap {
    #[serde(rename = "as")]
    into: String,
}

/// The clipboard: `clipboard: SAVE-10` puts text on it, as a person copying
/// it would; `clipboard: { as: code }` reads it into a variable.
#[derive(Debug, Clone, PartialEq)]
pub enum Clipboard {
    Set(Text),
    Read(String),
}

impl StepArgs for Clipboard {
    fn parse(v: Value) -> Result<Self, String> {
        match v {
            Value::String(s) => Ok(Clipboard::Set(Text(s))),
            Value::Number(n) => Ok(Clipboard::Set(Text(n.to_string()))),
            other => {
                let m: ClipboardMap = plain(other)
                    .map_err(|_| "`clipboard` takes the text to put on it, or `{ as: name }` to read it".to_string())?;
                variable_name(&m.into)?;
                Ok(Clipboard::Read(m.into))
            }
        }
    }
    fn to_value(&self) -> Result<Value, String> {
        match self {
            Clipboard::Set(t) => Ok(Value::String(t.0.clone())),
            Clipboard::Read(name) => write(&ClipboardMap { into: name.clone() }),
        }
    }
}

/// The on-screen keyboard put away, and the focus with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HideKeyboard;

impl StepArgs for HideKeyboard {
    fn parse(v: Value) -> Result<Self, String> {
        nothing(v, "hideKeyboard").map(|()| HideKeyboard)
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(empty())
    }
}

/// What the clipboard holds, typed into the field that has the focus, as a person pasting would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Paste;

impl StepArgs for Paste {
    fn parse(v: Value) -> Result<Self, String> {
        nothing(v, "paste").map(|()| Paste)
    }
    fn to_value(&self) -> Result<Value, String> {
        Ok(empty())
    }
}
