use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

use crate::{Selector, Step};

/// What every step's arguments can do: be read from a flow, and be written back.
pub trait StepArgs: Sized {
    fn parse(v: Value) -> Result<Self, String>;
    fn to_value(&self) -> Result<Value, String>;
    /// The steps this one holds.
    fn inner_steps(&self) -> &[Step] {
        &[]
    }
}

/// Reads a map that holds a selector and a step's own arguments, telling
/// them apart by name: a step's arguments are never selector keys.
pub(crate) fn split<A: DeserializeOwned>(v: Value, arg_keys: &[&str]) -> Result<(Selector, A), String> {
    let Value::Mapping(map) = v else {
        return Err(format!("expected a map, such as `{{ id: pay }}`, not {}", crate::values::kind(&v)));
    };
    let mut args = Mapping::new();
    let mut sel = Mapping::new();
    for (k, v) in map {
        let Some(key) = k.as_str() else { return Err("keys are words".into()) };
        if arg_keys.contains(&key) {
            args.insert(k, v);
        } else if Selector::KEYS.contains(&key) {
            sel.insert(k, v);
        } else {
            let also = if arg_keys.is_empty() {
                String::new()
            } else {
                format!(" This step also takes: {}.", arg_keys.join(", "))
            };
            return Err(format!("`{key}` is not a selector key.{also} Selector keys: {}", Selector::KEYS.join(", ")));
        }
    }
    let selector: Selector = serde_yaml_ng::from_value(Value::Mapping(sel)).map_err(|e| e.to_string())?;
    selector.validate()?;
    let args: A = serde_yaml_ng::from_value(Value::Mapping(args)).map_err(|e| e.to_string())?;
    Ok((selector, args))
}

/// Writes a selector and arguments back as one map.
pub(crate) fn join(selector: &Selector, args: &impl Serialize) -> Result<Value, String> {
    let mut out = match serde_yaml_ng::to_value(selector).map_err(|e| e.to_string())? {
        Value::Mapping(m) => m,
        _ => Mapping::new(),
    };
    if let Value::Mapping(m) = serde_yaml_ng::to_value(args).map_err(|e| e.to_string())? {
        out.extend(m);
    }
    Ok(Value::Mapping(out))
}

pub(crate) fn plain<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_yaml_ng::from_value(v).map_err(|e| e.to_string())
}

pub(crate) fn write<T: Serialize>(t: &T) -> Result<Value, String> {
    serde_yaml_ng::to_value(t).map_err(|e| e.to_string())
}

pub(crate) fn need_selector(s: &Selector, verb: &str) -> Result<(), String> {
    if s.is_empty() { Err(format!("`{verb}` needs a selector, such as `{verb}: {{ id: pay }}`")) } else { Ok(()) }
}

/// A variable's name, as `as:` and `save:` give it.
pub(crate) fn variable_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(format!("`{name}` can't be a variable's name: use letters, digits and _, starting with a letter"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Up,
    #[default]
    Down,
    Left,
    Right,
}

/// One coordinate of a point: pixels, or a share of the screen or element.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coord {
    Px(f64),
    Percent(f64),
}

/// A point: `"50%,50%"`, or pixels: `"100,200"`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointSpec {
    pub x: Coord,
    pub y: Coord,
}

impl PointSpec {
    pub fn parse(s: &str) -> Result<Self, String> {
        let bad = || format!("`{s}` is not a point: write it as \"50%,50%\" or \"100,200\"");
        let (x, y) = s.split_once(',').ok_or_else(bad)?;
        let coord = |c: &str| -> Result<Coord, String> {
            let c = c.trim();
            if let Some(p) = c.strip_suffix('%') {
                let n: f64 = p.trim().parse().map_err(|_| bad())?;
                if !(0.0..=100.0).contains(&n) {
                    return Err(format!("`{c}` is outside 0% to 100%"));
                }
                Ok(Coord::Percent(n))
            } else {
                let n: f64 = c.parse().map_err(|_| bad())?;
                if n < 0.0 {
                    return Err(format!("`{c}` is off the screen"));
                }
                Ok(Coord::Px(n))
            }
        };
        Ok(PointSpec { x: coord(x)?, y: coord(y)? })
    }

    /// The point inside a rectangle (x, y, width, height).
    pub fn resolve(&self, x: f64, y: f64, width: f64, height: f64) -> (f64, f64) {
        let one = |c: Coord, origin: f64, size: f64| match c {
            Coord::Px(p) => origin + p,
            Coord::Percent(p) => origin + size * p / 100.0,
        };
        (one(self.x, x, width), one(self.y, y, height))
    }
}

impl std::fmt::Display for PointSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let one = |c: Coord| match c {
            Coord::Px(p) => format!("{p}"),
            Coord::Percent(p) => format!("{p}%"),
        };
        write!(f, "{},{}", one(self.x), one(self.y))
    }
}

impl Serialize for PointSpec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PointSpec {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        PointSpec::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// For steps that take a selector and nothing else.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NoArgs {}
