use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_yaml_ng::Value;

use crate::Words;

/// A setting that may be turned off: `false` in a flow is none, where the workspace has one.
#[derive(Debug, Clone, PartialEq)]
pub enum OrOff<T> {
    Off,
    On(T),
}

impl<T> OrOff<T> {
    pub fn on(&self) -> Option<&T> {
        match self {
            OrOff::Off => None,
            OrOff::On(t) => Some(t),
        }
    }
}

impl<T: Serialize> Serialize for OrOff<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            OrOff::Off => s.serialize_bool(false),
            OrOff::On(t) => t.serialize(s),
        }
    }
}

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for OrOff<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match Value::deserialize(d)? {
            Value::Bool(false) => Ok(OrOff::Off),
            v @ Value::Mapping(_) => serde_yaml_ng::from_value(v).map(OrOff::On).map_err(D::Error::custom),
            other => Err(D::Error::custom(format!("a map, or false for none, not {}", crate::values::kind(&other)))),
        }
    }
}

/// Music under a guide's video.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Music {
    /// A sound file from the workspace's folder: MP3, M4A, WAV, OGG or FLAC. Played again when it ends first.
    pub file: String,
    /// 0 to 1: a quarter when none. Lower by itself while a voice speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
}

impl Music {
    pub const VOLUME: f64 = 0.25;

    pub(crate) fn check(&self) -> Result<(), String> {
        if self.file.trim().is_empty() {
            return Err("guide: `music` needs its `file`".into());
        }
        if self.volume.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
            return Err("guide: music's `volume` is 0 to 1".into());
        }
        Ok(())
    }
}

/// Who speaks a guide's words. They go to this provider, and nobody else, when a video is made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceSpec {
    /// `elevenlabs`, the one there is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The voice's id, or one per language: `{ en: …, de: … }`.
    pub voice: Words,
    /// `eleven_multilingual_v2` when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The environment variable the key is read from: `ELEVENLABS_API_KEY` when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
    /// The API's address, for one of the provider's regions: `https://api.elevenlabs.io` when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<VoiceSettings>,
}

/// How the voice speaks: with none, as is its own; what is left out of these is ElevenLabs' default.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceSettings {
    /// 0 (varied) to 1 (even).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability: Option<f64>,
    /// How close to the voice it was made from, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity: Option<f64>,
    /// How much of the voice's own style, 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
    /// 0.7 to 1.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
}

impl VoiceSpec {
    pub const PROVIDER: &'static str = "elevenlabs";
    pub const MODEL: &'static str = "eleven_multilingual_v2";
    pub const KEY_ENV: &'static str = "ELEVENLABS_API_KEY";
    pub const URL: &'static str = "https://api.elevenlabs.io";

    /// The environment variable the key is read from.
    pub fn key_var(&self) -> &str {
        self.key_env.as_deref().unwrap_or(Self::KEY_ENV)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if let Some(p) = self.provider.as_ref().filter(|p| *p != Self::PROVIDER) {
            return Err(format!("guide: `voice: {{ provider: {p} }}`: the one there is, is {}", Self::PROVIDER));
        }
        // It goes into the request's address: an id is letters and digits.
        let id = |v: &str| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        let ids: Vec<&str> = match &self.voice {
            Words::Same(v) => vec![v],
            Words::PerLanguage(by) => by.values().map(String::as_str).collect(),
        };
        if ids.is_empty() || !ids.iter().all(|v| id(v)) {
            return Err("guide: `voice: { voice: … }` is the voice's id, as ElevenLabs gives it".into());
        }
        if self.url.as_ref().is_some_and(|u| !crate::workspace::is_safe_address(u)) {
            return Err("guide: the voice's `url` must be https://, or http:// on this machine".into());
        }
        let s = self.settings.clone().unwrap_or_default();
        for (key, v, least, most) in [
            ("stability", s.stability, 0.0, 1.0),
            ("similarity", s.similarity, 0.0, 1.0),
            ("style", s.style, 0.0, 1.0),
            ("speed", s.speed, 0.7, 1.2),
        ] {
            if v.is_some_and(|v| !(least..=most).contains(&v)) {
                return Err(format!("guide: the voice's `{key}` is {least} to {most}"));
            }
        }
        Ok(())
    }
}
