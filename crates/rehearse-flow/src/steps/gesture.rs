use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use super::shared::{Direction, PointSpec, StepArgs, join, need_selector, split, write};
use crate::{Dur, Selector};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PointArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    point: Option<PointSpec>,
}

fn tap_like(v: Value, verb: &str) -> Result<(Selector, Option<PointSpec>), String> {
    let (selector, a): (Selector, PointArgs) = split(v, &["point"])?;
    if selector.is_empty() && a.point.is_none() {
        return Err(format!("`{verb}` needs a selector, or a `point` on the screen"));
    }
    Ok((selector, a.point))
}

/// A tap on an element, or at a point (on the screen, or within the element).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tap {
    pub selector: Selector,
    pub point: Option<PointSpec>,
}

impl StepArgs for Tap {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, point) = tap_like(v, "tap")?;
        Ok(Tap { selector, point })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.selector, &PointArgs { point: self.point })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DoubleTap {
    pub selector: Selector,
    pub point: Option<PointSpec>,
}

impl StepArgs for DoubleTap {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, point) = tap_like(v, "doubleTap")?;
        Ok(DoubleTap { selector, point })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.selector, &PointArgs { point: self.point })
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LongPressArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    point: Option<PointSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration: Option<Dur>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LongPress {
    pub selector: Selector,
    pub point: Option<PointSpec>,
    pub duration: Option<Dur>,
}

impl StepArgs for LongPress {
    fn parse(v: Value) -> Result<Self, String> {
        let (selector, a): (Selector, LongPressArgs) = split(v, &["point", "duration"])?;
        if selector.is_empty() && a.point.is_none() {
            return Err("`longPress` needs a selector, or a `point` on the screen".into());
        }
        Ok(LongPress { selector, point: a.point, duration: a.duration })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.selector, &LongPressArgs { point: self.point, duration: self.duration })
    }
}

/// A swipe: by direction; from `start` to `end`; or from an element in a direction.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swipe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<PointSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<PointSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Selector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<Dur>,
}

impl StepArgs for Swipe {
    fn parse(v: Value) -> Result<Self, String> {
        // `swipe: left`
        if let Value::String(s) = &v {
            let direction: Direction = serde_yaml_ng::from_value(Value::String(s.clone()))
                .map_err(|_| format!("`{s}` is not a direction: up, down, left or right"))?;
            return Ok(Swipe { direction: Some(direction), ..Default::default() });
        }
        let s: Swipe = super::shared::plain(v)?;
        match (&s.direction, &s.start, &s.end) {
            (Some(_), None, None) => {}
            (None, Some(_), Some(_)) if s.from.is_none() => {}
            (None, Some(_), Some(_)) => return Err("`from` goes with a `direction`, not with `start` and `end`".into()),
            (Some(_), _, _) => return Err("give a `direction`, or `start` and `end`, not both".into()),
            _ => return Err("give a `direction`, or both `start` and `end`".into()),
        }
        if let Some(f) = &s.from {
            f.validate()?;
        }
        Ok(s)
    }
    fn to_value(&self) -> Result<Value, String> {
        if self.start.is_none() && self.from.is_none() && self.duration.is_none() {
            if let Some(d) = self.direction {
                return write(&d);
            }
        }
        write(self)
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    direction: Option<Direction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<Selector>,
}

/// Scrolls once, or until a selector shows. Its own selector, if given,
/// names what to scroll; else the screen's main scrollable.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scroll {
    pub area: Selector,
    pub direction: Direction,
    pub until: Option<Selector>,
}

impl StepArgs for Scroll {
    fn parse(v: Value) -> Result<Self, String> {
        if let Value::String(s) = &v {
            let direction: Direction = serde_yaml_ng::from_value(Value::String(s.clone()))
                .map_err(|_| format!("`{s}` is not a direction: up, down, left or right"))?;
            return Ok(Scroll { direction, ..Default::default() });
        }
        let (area, a): (Selector, ScrollArgs) = split(v, &["direction", "until"])?;
        if let Some(u) = &a.until {
            need_selector(u, "until")?;
            u.validate()?;
        }
        Ok(Scroll { area, direction: a.direction.unwrap_or_default(), until: a.until })
    }
    fn to_value(&self) -> Result<Value, String> {
        join(&self.area, &ScrollArgs { direction: Some(self.direction), until: self.until.clone() })
    }
}
