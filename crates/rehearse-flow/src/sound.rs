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

/// Who speaks a guide's words. They go to this provider, and nobody else, when a video is made; with
/// `system`, nowhere.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceSpec {
    /// `elevenlabs` (the default); `google`: Google Cloud's text to speech; `system`: a voice this machine
    /// has; or `openai`: a server that speaks OpenAI's speech API, at `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The voice's name (Google's whole: `de-DE-Neural2-F`), or its id at ElevenLabs, or one per language:
    /// `{ en: …, de: … }`. The machine has one of its own for a language when none is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Words>,
    /// `eleven_multilingual_v2` when none, at ElevenLabs; a server's must be named; at Google only for the
    /// voices of a model, whose names have no language (`Kore`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The environment variable the key is read from: `ELEVENLABS_API_KEY`, `GOOGLE_API_KEY` or
    /// `OPENAI_API_KEY` when none. A server on this machine needs no key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
    /// The API's address. For ElevenLabs and Google, one of their regions: `https://api.elevenlabs.io` and
    /// `https://texttospeech.googleapis.com` when none; for
    /// `openai`, what the server's paths start from, `/v1` included: `http://localhost:8880/v1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<VoiceSettings>,
}

/// How the voice speaks: with none, as is its own. `pitch` is Google's alone, and all the others but
/// `speed` are ElevenLabs'.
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
    /// 1 is the voice's own: 0.7 to 1.2 at ElevenLabs, 0.5 to 2 for the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// In semitones, -20 to 20; 0 is the voice's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
}

impl VoiceSpec {
    pub const PROVIDERS: &'static [&'static str] = &["elevenlabs", "google", "openai", "system"];
    const KEY_ENV: &'static str = "ELEVENLABS_API_KEY";

    /// One of [`Self::PROVIDERS`].
    pub fn provider(&self) -> &str {
        self.provider.as_deref().unwrap_or("elevenlabs")
    }

    /// The API's address: the one given, or the service's own.
    pub fn address(&self) -> &str {
        let own = if self.provider() == "google" {
            "https://texttospeech.googleapis.com"
        } else {
            "https://api.elevenlabs.io"
        };
        self.url.as_deref().unwrap_or(own)
    }

    /// The model asked for; empty where a voice's name says it.
    pub fn model(&self) -> &str {
        let usual = if self.provider() == "elevenlabs" { "eleven_multilingual_v2" } else { "" };
        self.model.as_deref().unwrap_or(usual)
    }

    /// The environment variable the key is read from; none where no key is asked for.
    pub fn key_var(&self) -> Option<&str> {
        let usual = match self.provider() {
            "system" => return None,
            // With http:// it is on this machine: `check` lets no other through.
            "openai" if self.url.as_ref().is_some_and(|u| u.starts_with("http://")) => None,
            "openai" => Some("OPENAI_API_KEY"),
            "google" => Some("GOOGLE_API_KEY"),
            _ => Some(Self::KEY_ENV),
        };
        self.key_env.as_deref().or(usual)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let provider = self.provider();
        if !Self::PROVIDERS.contains(&provider) {
            let all = Self::PROVIDERS.join(", ");
            return Err(format!("guide: `voice: {{ provider: {provider} }}`: the providers are {all}"));
        }
        let names: Vec<&str> = match &self.voice {
            None => Vec::new(),
            Some(Words::Same(v)) => vec![v],
            Some(Words::PerLanguage(by)) => by.values().map(String::as_str).collect(),
        };
        if provider == "elevenlabs" {
            // It goes into the request's address: an id is letters and digits.
            let id = |v: &&str| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if names.is_empty() || !names.iter().all(id) {
                return Err("guide: `voice: { voice: … }` is the voice's id, as ElevenLabs gives it".into());
            }
        }
        // Its language is read from it, where no model is named.
        if provider == "google" {
            let whole = |v: &&str| self.model.is_some() || v.splitn(3, '-').filter(|p| !p.is_empty()).count() == 3;
            if names.is_empty() || !names.iter().all(whole) {
                return Err("guide: `voice: { voice: … }` is the voice's whole name, as Google gives it: \
                            `de-DE-Neural2-F`"
                    .into());
            }
        }
        // A dash first would be an option of the program that speaks.
        if (self.voice.is_some() && names.is_empty()) || names.iter().any(|v| v.trim().is_empty() || v.starts_with('-'))
        {
            return Err("guide: `voice: { voice: … }` is the voice's name, or one per language".into());
        }
        if provider == "openai" {
            for (key, given) in
                [("url", self.url.is_some()), ("model", self.model.is_some()), ("voice", self.voice.is_some())]
            {
                if !given {
                    return Err(format!(
                        "guide: `voice: {{ provider: openai }}` needs `{key}:`: it is a server of your own that speaks \
                         OpenAI's speech API, such as {{ url: http://localhost:8880/v1, model: kokoro, voice: af_heart }}"
                    ));
                }
            }
        }
        if provider == "system" {
            let more =
                [("model", self.model.is_some()), ("url", self.url.is_some()), ("keyEnv", self.key_env.is_some())];
            if let Some((key, _)) = more.iter().find(|(_, given)| *given) {
                return Err(format!("guide: `voice: {{ provider: system }}` is this machine's own: it has no `{key}`"));
            }
        }
        if self.url.as_ref().is_some_and(|u| !crate::workspace::is_safe_address(u)) {
            return Err("guide: the voice's `url` must be https://, or http:// on this machine".into());
        }
        let s = self.settings.clone().unwrap_or_default();
        let theirs = [("stability", s.stability), ("similarity", s.similarity), ("style", s.style)];
        if let Some((key, _)) = theirs.iter().find(|(_, v)| v.is_some() && provider != "elevenlabs") {
            let has = if provider == "google" { "`speed` and `pitch`" } else { "`speed`" };
            return Err(format!("guide: the voice's `{key}` is ElevenLabs' alone: `{provider}` has {has}"));
        }
        if s.pitch.is_some() && provider != "google" {
            return Err(format!("guide: the voice's `pitch` is Google's alone: `{provider}` has none"));
        }
        let (slowest, fastest) = if provider == "elevenlabs" { (0.7, 1.2) } else { (0.5, 2.0) };
        for (key, v, least, most) in [
            ("stability", s.stability, 0.0, 1.0),
            ("similarity", s.similarity, 0.0, 1.0),
            ("style", s.style, 0.0, 1.0),
            ("speed", s.speed, slowest, fastest),
            ("pitch", s.pitch, -20.0, 20.0),
        ] {
            if v.is_some_and(|v| !(least..=most).contains(&v)) {
                return Err(format!("guide: the voice's `{key}` is {least} to {most}"));
            }
        }
        Ok(())
    }
}
