//! What is heard in place of a guide's own words (`speak:`): other words, nothing, or a recording of
//! one's own.

use std::collections::BTreeMap;

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_yaml_ng::{Mapping, Value};

use crate::{Say, Step, Words, pick_language};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Speak {
    /// `false`: nothing.
    Nothing,
    /// The voice says these.
    Words(Say),
    /// `{ file: audio/pay.wav }`: played as it is, with a voice or without one.
    Recorded(Recording),
}

/// A recording of one's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    /// A sound file from the workspace's folder, or one per language: MP3, M4A, WAV, OGG or FLAC.
    pub file: Words,
    /// What it says, for the subtitles, where that is not what the guide shows.
    pub words: Option<Say>,
}

impl Speak {
    const TAKES: &'static str = "`speak` is words, a recording (`{ file: audio/pay.wav }`), or false for silence";

    pub(crate) fn from_value(v: Value) -> Result<Speak, String> {
        match v {
            Value::Bool(false) => Ok(Speak::Nothing),
            Value::Bool(true) => Err(Self::TAKES.into()),
            Value::Mapping(m) if m.contains_key("file") => Recording::from_map(m).map(Speak::Recorded),
            v => Say::of("speak", v).map(Speak::Words),
        }
    }

    pub(crate) fn to_value(&self) -> Value {
        match self {
            Speak::Nothing => false.into(),
            Speak::Words(w) => w.to_value(),
            Speak::Recorded(r) => {
                let mut m = Mapping::new();
                m.insert(
                    "file".into(),
                    match &r.file {
                        Words::Same(f) => f.clone().into(),
                        Words::PerLanguage(by) => Say::PerLanguage(by.clone()).to_value(),
                    },
                );
                if let Some(w) = &r.words {
                    m.insert("words".into(), w.to_value());
                }
                Value::Mapping(m)
            }
        }
    }

    /// The recording for a language: the one file there is, or that language's own. Another
    /// language's is no recording of these words.
    pub fn recording(&self, locale: &str) -> Option<&str> {
        let Speak::Recorded(r) = self else { return None };
        match &r.file {
            Words::Same(f) => Some(f),
            Words::PerLanguage(by) => {
                let language = locale.split(['-', '_']).next().unwrap_or(locale);
                by.get(locale).or_else(|| by.get(language)).map(String::as_str)
            }
        }
    }

    /// The words it gives in a language, none of them for silence; `None` where it leaves them as the
    /// guide shows them. Words from the app's own translations are not known here.
    pub fn words_in(&self, locale: &str) -> Option<&str> {
        let say = match self {
            Speak::Nothing => return Some(""),
            Speak::Words(say) => Some(say),
            Speak::Recorded(r) => r.words.as_ref(),
        };
        match say? {
            Say::Words(w) => Some(w),
            Say::PerLanguage(by) => pick_language(by, locale),
            Say::Key(_) => None,
        }
    }

    /// For a guide's opening, which is said with no app at hand: what needs one is told.
    pub(crate) fn check_opening(&self) -> Result<(), String> {
        let say = match self {
            Speak::Words(say) => Some(say),
            Speak::Recorded(r) => r.words.as_ref(),
            Speak::Nothing => None,
        };
        let all: Vec<&String> = match say {
            Some(Say::Key(_)) => return Err("guide: `speak` is words as they are, not `{ t: key }`".into()),
            Some(Say::Words(w)) => vec![w],
            Some(Say::PerLanguage(by)) => by.values().collect(),
            None => Vec::new(),
        };
        if all.iter().any(|w| w.contains("${")) {
            return Err("guide: `speak` is words as they are, with no `${…}` in them".into());
        }
        Ok(())
    }
}

impl Recording {
    fn from_map(m: Mapping) -> Result<Recording, String> {
        let (mut file, mut words) = (None, None);
        for (k, v) in m {
            match k.as_str().unwrap_or_default() {
                "file" => {
                    let given: Words = serde_yaml_ng::from_value(v).map_err(|e| format!("`speak: {{ file }}`: {e}"))?;
                    let empty = match &given {
                        Words::Same(f) => f.trim().is_empty(),
                        Words::PerLanguage(by) => by.is_empty() || by.values().any(|f| f.trim().is_empty()),
                    };
                    if empty {
                        return Err("`speak: { file }` is a sound file, or one per language: { en: …, de: … }".into());
                    }
                    file = Some(given);
                }
                "words" => words = Some(Say::of("words", v)?),
                other => return Err(format!("a recording has no `{other}`: it has file, words")),
            }
        }
        Ok(Recording { file: file.ok_or(Speak::TAKES)?, words })
    }

    /// Its files, in every language.
    pub fn files(&self) -> Vec<&str> {
        match &self.file {
            Words::Same(f) => vec![f],
            Words::PerLanguage(by) => by.values().map(String::as_str).collect(),
        }
    }

    /// The same, each file's name as `of` makes it.
    pub(crate) fn renamed(self, of: impl Fn(String) -> String) -> Recording {
        let file = match self.file {
            Words::Same(f) => Words::Same(of(f)),
            Words::PerLanguage(by) => {
                Words::PerLanguage(by.into_iter().map(|(l, f)| (l, of(f))).collect::<BTreeMap<_, _>>())
            }
        };
        Recording { file, ..self }
    }
}

/// The recordings these steps play, and those in them at any depth (not in the files they call).
pub fn recordings(steps: &[Step]) -> Vec<&Recording> {
    let mut out = Vec::new();
    for s in steps {
        if let Some(Speak::Recorded(r)) = s.show.as_ref().and_then(|show| show.speak.as_ref()) {
            out.push(r);
        }
        out.extend(recordings(s.kind.inner_steps()));
    }
    out
}

impl Serialize for Speak {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Speak {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Speak::from_value(Value::deserialize(d)?).map_err(D::Error::custom)
    }
}
