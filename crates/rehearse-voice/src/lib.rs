//! A guide's words, spoken, line by line: by ElevenLabs, by Google, by a server that speaks OpenAI's
//! speech API, or by a voice this machine has, which sends nothing anywhere.
//!
//! What is sent is a line's words, the voice's name and how it speaks; and the
//! key, in the request's header alone. Each line that comes back is kept in a
//! folder, by everything that was asked: the same line of the same voice is
//! made once, and with the folder at hand neither the key nor the voice is needed.

mod elevenlabs;
mod google;
mod openai;
mod system;
mod wav;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// How many lines are asked for at once: the least any of ElevenLabs' plans allows.
const AT_ONCE: usize = 2;
/// How often a line is asked for while the service is too busy for it.
const TRIES: u32 = 5;
/// Whose voice, and how it speaks.
#[derive(Debug, Clone)]
pub struct Voice {
    pub from: Provider,
    /// Its name, or its id; empty for the machine's own for the language.
    pub voice: String,
    /// The words' language, as the guide's is given (`de`, `en-GB`).
    pub language: Option<String>,
    /// With none, the voice's own.
    pub settings: Option<Settings>,
    /// How long to wait before asking a service again; twice that the next time.
    pub wait: Duration,
}

/// Who speaks.
#[derive(Debug, Clone)]
pub enum Provider {
    ElevenLabs(Service),
    /// Google Cloud's text to speech. Its model is most often none: the voice's name says it.
    Google(Service),
    /// A server that speaks OpenAI's speech API; its address has the `/v1` in it.
    OpenAi(Service),
    /// This machine, with a voice it has.
    System,
}

/// A service, and what it takes to ask it.
#[derive(Clone)]
pub struct Service {
    /// The API's address.
    pub url: String,
    /// With none, only lines kept from before can be had; unless it needs none.
    pub key: Option<String>,
    /// Where the key is read from, for what is said when there is none; empty when none is needed.
    pub key_from: String,
    pub model: String,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service")
            .field("url", &self.url)
            .field("key", &self.key.as_ref().map(|_| "***"))
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl Provider {
    /// Where the words go; nowhere, when this machine says them.
    pub fn goes_to(&self) -> Option<String> {
        match self {
            Provider::ElevenLabs(_) => Some("ElevenLabs".into()),
            Provider::Google(_) => Some("Google".into()),
            Provider::OpenAi(s) => {
                let host = s.url.split_once("://").map_or(s.url.as_str(), |(_, rest)| rest);
                Some(host.split('/').next().unwrap_or(host).to_string())
            }
            Provider::System => None,
        }
    }
}

/// How the voice speaks. What is left out is as the voice has it; `pitch` is Google's alone, and all the
/// others but `speed` are ElevenLabs'.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stability: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity_boost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// In semitones, up or down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<f64>,
}

/// A line, spoken.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// An MP3 or a WAV.
    pub file: PathBuf,
    /// How long its words take.
    pub seconds: f64,
}

/// What [`Voice::speak`] made.
#[derive(Debug, Clone, PartialEq)]
pub struct Spoken {
    /// Each line given, in order.
    pub lines: Vec<Option<Line>>,
    /// How many characters were sent; none for lines kept from before.
    pub sent: usize,
}

/// All that a line's sound comes from, kept beside it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
struct Asked {
    /// Whose voice it is; ElevenLabs' when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<String>,
    voice: String,
    model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings: Option<Settings>,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    asked: Asked,
    seconds: f64,
}

/// A short name for some bytes, the same on any machine (FNV-1a).
pub fn name_of(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    format!("{hash:016x}")
}

impl Asked {
    /// Its name in the folder: the same for the same request, on any machine.
    fn name(&self) -> String {
        // Two requests with one name are told apart by what is kept beside the sound.
        name_of(&serde_json::to_vec(self).unwrap_or_default())
    }

    /// 1 is the voice's own.
    fn speed(&self) -> f64 {
        self.settings.and_then(|s| s.speed).unwrap_or(1.0)
    }

    /// The sound's file in the folder: ElevenLabs gives an MP3, the others a WAV.
    fn file(&self, folder: &Path) -> PathBuf {
        folder.join(self.name()).with_extension(if self.from.is_some() { "wav" } else { "mp3" })
    }

    /// The line as kept in the folder, when it is this very one.
    fn kept(&self, folder: &Path) -> Option<Line> {
        let file = self.file(folder);
        let beside = std::fs::read(file.with_extension("json")).ok()?;
        let kept: Kept = serde_json::from_slice(&beside).ok()?;
        (kept.asked == *self && file.is_file()).then_some(Line { file, seconds: kept.seconds })
    }

    fn keep(self, folder: &Path, answer: &Answer) -> Result<Line, String> {
        let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(folder).map_err(|e| at(folder, e))?;
        let file = self.file(folder);
        let beside = file.with_extension("json");
        // What says it is there goes first and comes last: a run stopped between leaves no half line.
        if beside.exists() {
            std::fs::remove_file(&beside).map_err(|e| at(&beside, e))?;
        }
        std::fs::write(&file, &answer.sound).map_err(|e| at(&file, e))?;
        let seconds = answer.seconds;
        let kept = serde_json::to_vec_pretty(&Kept { asked: self, seconds }).map_err(|e| e.to_string())?;
        std::fs::write(&beside, kept).map_err(|e| at(&beside, e))?;
        Ok(Line { file, seconds })
    }
}

#[derive(Debug)]
struct Answer {
    sound: Vec<u8>,
    seconds: f64,
}

impl Voice {
    fn asked(&self, text: &str) -> Asked {
        let asked = Asked {
            voice: self.voice.clone(),
            language: self.language.clone(),
            settings: self.settings,
            text: text.to_string(),
            ..Asked::default()
        };
        match &self.from {
            Provider::ElevenLabs(s) => {
                // Models before these take no language, and refuse one.
                let takes = ["v2_5", "v3"].iter().any(|m| s.model.contains(m));
                let short = |l: String| l.split(['-', '_']).next().unwrap_or_default().to_lowercase();
                Asked { model: s.model.clone(), language: asked.language.filter(|_| takes).map(short), ..asked }
            }
            Provider::Google(s) => Asked {
                from: Some("google".into()),
                model: s.model.clone(),
                language: google::language_of(&self.voice).or(asked.language),
                ..asked
            },
            // Two servers may each have a voice of one name.
            Provider::OpenAi(s) => Asked { from: Some(s.url.clone()), model: s.model.clone(), language: None, ..asked },
            Provider::System => Asked { from: Some("system".into()), ..asked },
        }
    }

    /// Has each line spoken, or takes it from `folder`, where all are kept. Fails when one can't be
    /// had; those that could are kept for the next time.
    pub async fn speak(&self, lines: &[Option<String>], folder: &Path) -> Result<Spoken, String> {
        // Words said twice are asked for once.
        let wanted: BTreeSet<&str> = lines.iter().flatten().map(String::as_str).collect();
        let missing: Vec<Asked> =
            wanted.into_iter().map(|t| self.asked(t)).filter(|a| a.kept(folder).is_none()).collect();
        let mut sent = 0;
        if !missing.is_empty() {
            if let Provider::ElevenLabs(s) | Provider::Google(s) | Provider::OpenAi(s) = &self.from {
                if s.key.is_none() && !s.key_from.is_empty() {
                    return Err(format!(
                        "{} of its lines are not in {} yet, and there is no {}: set it in the environment, or in .env",
                        missing.len(),
                        folder.display(),
                        s.key_from
                    ));
                }
            }
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| format!("no HTTP client: {e}"))?;
            let turn = Arc::new(Semaphore::new(AT_ONCE));
            let mut asking = JoinSet::new();
            for asked in missing {
                let (client, turn, voice, folder) = (client.clone(), turn.clone(), self.clone(), folder.to_path_buf());
                asking.spawn(async move {
                    let _turn = turn.acquire_owned().await;
                    voice.ask(&client, &asked, &folder).await.map(|answer| (asked, answer))
                });
            }
            while let Some(done) = asking.join_next().await {
                let (asked, answer) = done.map_err(|e| e.to_string())??;
                if !matches!(self.from, Provider::System) {
                    sent += asked.text.chars().count();
                }
                asked.keep(folder, &answer)?;
            }
        }
        let line = |l: &Option<String>| match l {
            None => Ok(None),
            Some(t) => {
                self.asked(t).kept(folder).map(Some).ok_or_else(|| format!("{}: a line is gone", folder.display()))
            }
        };
        Ok(Spoken { lines: lines.iter().map(line).collect::<Result<_, _>>()?, sent })
    }

    /// Asks for one line, again while a service has no room for it.
    async fn ask(&self, client: &reqwest::Client, asked: &Asked, folder: &Path) -> Result<Answer, String> {
        let (service, who) = match &self.from {
            Provider::System => return said_here(asked, folder).await,
            Provider::ElevenLabs(s) => (s, "ElevenLabs".to_string()),
            Provider::Google(s) => (s, "Google".to_string()),
            Provider::OpenAi(s) => (s, format!("the speech server at {}", s.url)),
        };
        let mut wait = self.wait;
        for left in (0..TRIES).rev() {
            let request = match &self.from {
                Provider::ElevenLabs(_) => elevenlabs::request(client, service, asked),
                Provider::Google(_) => google::request(client, service, asked),
                _ => openai::request(client, service, asked),
            };
            let reply = request.send().await.map_err(|e| format!("{who} could not be asked: {}", causes(&e)))?;
            let status = reply.status().as_u16();
            let body = reply.bytes().await.map_err(|e| format!("{who}: its answer broke off: {}", causes(&e)))?;
            if status == 200 {
                return match &self.from {
                    Provider::ElevenLabs(_) => elevenlabs::answer(&body),
                    Provider::Google(_) => google::answer(&body),
                    _ => openai::answer(body.to_vec()),
                };
            }
            if left > 0 && (status == 429 || status >= 500) {
                tokio::time::sleep(wait).await;
                wait *= 2;
                continue;
            }
            let why = match &self.from {
                Provider::ElevenLabs(_) => elevenlabs::why(&body),
                Provider::Google(_) => google::why(&body),
                _ => openai::why(&body),
            };
            // Google says 400 of a key that is none, and 403 of one that may not ask this.
            let of_the_key = status == 401
                || matches!(self.from, Provider::Google(_))
                    && (status == 403 || why.as_ref().is_some_and(|w| w.contains("API key")));
            let why = why.map_or_else(|| "with no reason given".into(), |w| format!("\"{w}\""));
            let more = match status {
                _ if of_the_key && !service.key_from.is_empty() => format!(" (the key is {}'s)", service.key_from),
                404 => format!(" (the voice is {}, the model {})", self.voice, service.model),
                429 => format!(", {TRIES} times"),
                _ => String::new(),
            };
            return Err(format!("{who} refused, {status}{more}: {why}"));
        }
        Err(format!("{who} gave no answer"))
    }
}

/// A line said by this machine, by way of a file beside those kept.
async fn said_here(asked: &Asked, folder: &Path) -> Result<Answer, String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let folder = std::path::absolute(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let out = folder.join(format!("{}.part", asked.name()));
    let spoken = system::speak(asked, &out).await;
    let sound = std::fs::read(&out);
    let _ = std::fs::remove_file(&out);
    spoken?;
    let sound = sound.map_err(|e| format!("the machine's voice gave no sound: {e}"))?;
    let seconds = wav::seconds(&sound).filter(|s| *s > 0.0).ok_or("the machine's voice gave no sound")?;
    Ok(Answer { sound, seconds })
}

/// What a service says is wrong: words, `{ message }`, or a list of `{ loc, msg }`.
fn words(detail: &Value) -> Option<String> {
    if let Some(all) = detail.as_array() {
        let each = all.iter().filter_map(|d| {
            let at = d["loc"].as_array().and_then(|l| l.last()).and_then(Value::as_str);
            let msg = d["msg"].as_str()?;
            Some(at.map_or_else(|| msg.to_string(), |at| format!("{at}: {msg}")))
        });
        return Some(each.collect::<Vec<_>>().join("; ")).filter(|w| !w.is_empty());
    }
    detail.as_str().or_else(|| detail["message"].as_str()).map(String::from)
}

/// An error and what it came from, without the address asked.
fn causes(e: &reqwest::Error) -> String {
    let mut said = vec![if e.is_timeout() { "it took too long".to_string() } else { "no connection".to_string() }];
    let mut from = std::error::Error::source(e);
    while let Some(e) = from {
        said.push(e.to_string());
        from = e.source();
    }
    said.dedup();
    said.join(": ")
}
