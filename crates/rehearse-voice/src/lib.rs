//! A guide's words, spoken: ElevenLabs' text to speech, line by line.
//!
//! What is sent is a line's words, the voice's id and how it speaks; and the
//! key, in the request's header alone. Each line that comes back is kept in a
//! folder, by everything that was asked: the same line of the same voice is
//! paid for once, and with the folder at hand no key is needed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// How many lines are asked for at once: the least any of ElevenLabs' plans allows.
const AT_ONCE: usize = 2;
/// How often a line is asked for while the service is too busy for it.
const TRIES: u32 = 5;
/// 128 kbit/s, as `output_format` asks: a line's length, when its answer has none.
const BYTES_A_SECOND: f64 = 16_000.0;

/// Whose voice, and how it speaks.
#[derive(Clone)]
pub struct Voice {
    /// The API's address, with no slash at its end.
    pub url: String,
    /// With none, only lines kept from before can be had.
    pub key: Option<String>,
    /// Where the key is read from, for what is said when there is none.
    pub key_from: String,
    /// The voice's id.
    pub voice: String,
    pub model: String,
    /// The words' language (`de`), for the models that take one.
    pub language: Option<String>,
    /// With none, the voice's own.
    pub settings: Option<Settings>,
    /// How long to wait before asking again; twice that the next time.
    pub wait: Duration,
}

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voice")
            .field("url", &self.url)
            .field("key", &self.key.as_ref().map(|_| "***"))
            .field("voice", &self.voice)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// How the voice speaks. What is left out is ElevenLabs' default.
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
}

/// A line, spoken.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// An MP3.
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Asked {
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

    fn body(&self) -> Value {
        let mut body = serde_json::json!({ "text": self.text, "model_id": self.model });
        if let Some(l) = &self.language {
            body["language_code"] = l.as_str().into();
        }
        if let Some(s) = &self.settings {
            body["voice_settings"] = serde_json::to_value(s).unwrap_or_default();
        }
        body
    }

    /// The line as kept in the folder, when it is this very one.
    fn kept(&self, folder: &Path) -> Option<Line> {
        let file = folder.join(self.name()).with_extension("mp3");
        let beside = std::fs::read(file.with_extension("json")).ok()?;
        let kept: Kept = serde_json::from_slice(&beside).ok()?;
        (kept.asked == *self && file.is_file()).then_some(Line { file, seconds: kept.seconds })
    }

    fn keep(self, folder: &Path, answer: &Answer) -> Result<Line, String> {
        let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(folder).map_err(|e| at(folder, e))?;
        let file = folder.join(self.name()).with_extension("mp3");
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
        // Models before these take no language, and refuse one.
        let takes = ["v2_5", "v3"].iter().any(|m| self.model.contains(m));
        Asked {
            voice: self.voice.clone(),
            model: self.model.clone(),
            language: self.language.clone().filter(|_| takes),
            settings: self.settings,
            text: text.to_string(),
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
            let Some(key) = self.key.clone() else {
                return Err(format!(
                    "{} of its lines are not in {} yet, and there is no {}: set it in the environment, or in .env",
                    missing.len(),
                    folder.display(),
                    self.key_from
                ));
            };
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| format!("no HTTP client: {e}"))?;
            let turn = Arc::new(Semaphore::new(AT_ONCE));
            let mut asking = JoinSet::new();
            for asked in missing {
                let (client, turn, voice, key) = (client.clone(), turn.clone(), self.clone(), key.clone());
                asking.spawn(async move {
                    let _turn = turn.acquire_owned().await;
                    voice.ask(&client, &key, &asked).await.map(|answer| (asked, answer))
                });
            }
            while let Some(done) = asking.join_next().await {
                let (asked, answer) = done.map_err(|e| e.to_string())??;
                sent += asked.text.chars().count();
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

    /// Asks for one line, again while the service has no room for it.
    async fn ask(&self, client: &reqwest::Client, key: &str, asked: &Asked) -> Result<Answer, String> {
        let url = format!(
            "{}/v1/text-to-speech/{}/with-timestamps?output_format=mp3_44100_128",
            self.url.trim_end_matches('/'),
            asked.voice
        );
        let mut wait = self.wait;
        for left in (0..TRIES).rev() {
            let reply = client
                .post(&url)
                .header("xi-api-key", key)
                .header("content-type", "application/json")
                .body(asked.body().to_string())
                .send()
                .await
                .map_err(|e| format!("ElevenLabs could not be asked: {}", causes(&e)))?;
            let status = reply.status().as_u16();
            let body = reply.bytes().await.map_err(|e| format!("ElevenLabs' answer broke off: {}", causes(&e)))?;
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            if status == 200 {
                return answer(&body);
            }
            if left > 0 && (status == 429 || status >= 500) {
                tokio::time::sleep(wait).await;
                wait *= 2;
                continue;
            }
            return Err(self.refused(status, &body));
        }
        Err("ElevenLabs gave no answer".into())
    }

    fn refused(&self, status: u16, body: &Value) -> String {
        let why = why(&body["detail"]).map_or_else(|| "with no reason given".into(), |w| format!("\"{w}\""));
        let more = match status {
            401 => format!(" (the key is {}'s)", self.key_from),
            404 => format!(" (the voice is {}, the model {})", self.voice, self.model),
            429 => format!(", {TRIES} times"),
            _ => String::new(),
        };
        format!("ElevenLabs refused, {status}{more}: {why}")
    }
}

/// The sound in an answer, and how long its words take.
fn answer(body: &Value) -> Result<Answer, String> {
    let sound = body["audio_base64"].as_str().unwrap_or_default();
    let sound = base64::engine::general_purpose::STANDARD.decode(sound).unwrap_or_default();
    if sound.is_empty() {
        return Err("ElevenLabs answered with no sound".into());
    }
    let last = |of: &str| body[of]["character_end_times_seconds"].as_array().and_then(|t| t.last()?.as_f64());
    let seconds = last("alignment")
        .or_else(|| last("normalized_alignment"))
        .filter(|s| *s > 0.0)
        .unwrap_or(sound.len() as f64 / BYTES_A_SECOND);
    Ok(Answer { sound, seconds })
}

/// What ElevenLabs says is wrong: words, `{ message }`, or a list of `{ loc, msg }`.
fn why(detail: &Value) -> Option<String> {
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
