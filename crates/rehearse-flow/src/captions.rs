//! A guide video's captions (`guide: { captions: … }`): where the words are, and how they are set.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};
use serde_yaml_ng::Value;

/// Written as a place alone (`captions: top`), or as a map of what is to differ from the style's own.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Captions {
    /// Where: `bottom`, `top`, `side`, `none`, or `auto` (beside a phone, else below).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// How: `bar`, `title`, `lower` or `card`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// How large, 1 being the style's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// The step's number, of how many: `4 / 8`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<bool>,
}

impl Captions {
    pub const PLACES: &'static [&'static str] = &["auto", "bottom", "top", "side", "none"];
    pub const STYLES: &'static [&'static str] = &["bar", "title", "lower", "card"];
    /// The least and the greatest `size`.
    pub const SIZES: (f64, f64) = (0.6, 1.6);

    /// These, with what they leave unsaid taken from `under`: a flow that moves its captions keeps
    /// the workspace's way of setting them.
    pub(crate) fn over(&self, under: &Captions) -> Captions {
        Captions {
            at: self.at.clone().or_else(|| under.at.clone()),
            style: self.style.clone().or_else(|| under.style.clone()),
            size: self.size.or(under.size),
            count: self.count.or(under.count),
        }
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if let Some(at) = self.at.as_ref().filter(|a| !Self::PLACES.contains(&a.as_str())) {
            return Err(format!("guide: `captions: {at}` is one of {}", Self::PLACES.join(", ")));
        }
        if let Some(style) = self.style.as_ref().filter(|s| !Self::STYLES.contains(&s.as_str())) {
            return Err(format!("guide: `captions: {{ style: {style} }}` is one of {}", Self::STYLES.join(", ")));
        }
        let (least, most) = Self::SIZES;
        if self.size.is_some_and(|s| !(least..=most).contains(&s)) {
            return Err(format!("guide: `captions: {{ size }}` is {least} to {most}, 1 being the style's own"));
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for Captions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Map {
            at: Option<String>,
            style: Option<String>,
            size: Option<f64>,
            count: Option<bool>,
        }
        match Value::deserialize(d)? {
            Value::String(at) => Ok(Captions { at: Some(at), ..Captions::default() }),
            v @ Value::Mapping(_) => {
                let Map { at, style, size, count } =
                    serde_yaml_ng::from_value(v).map_err(|e| D::Error::custom(format!("`captions`: {e}")))?;
                Ok(Captions { at, style, size, count })
            }
            other => Err(D::Error::custom(format!(
                "`captions` is a place ({}) or a map such as {{ style: title, at: top }}, not {}",
                Self::PLACES.join(", "),
                crate::values::kind(&other)
            ))),
        }
    }
}
