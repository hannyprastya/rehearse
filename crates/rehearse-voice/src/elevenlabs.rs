//! ElevenLabs' text to speech, with the times its words take.

use base64::Engine as _;
use serde_json::Value;

use crate::{Answer, Asked, Service, words};

/// 128 kbit/s, as `output_format` asks: a line's length, when its answer has none.
const BYTES_A_SECOND: f64 = 16_000.0;

pub(crate) fn request(client: &reqwest::Client, s: &Service, asked: &Asked) -> reqwest::RequestBuilder {
    let url = format!(
        "{}/v1/text-to-speech/{}/with-timestamps?output_format=mp3_44100_128",
        s.url.trim_end_matches('/'),
        asked.voice
    );
    let mut body = serde_json::json!({ "text": asked.text, "model_id": asked.model });
    if let Some(l) = &asked.language {
        body["language_code"] = l.as_str().into();
    }
    if let Some(s) = &asked.settings {
        body["voice_settings"] = serde_json::to_value(s).unwrap_or_default();
    }
    let request = client.post(url).header("content-type", "application/json").body(body.to_string());
    match &s.key {
        Some(key) => request.header("xi-api-key", key),
        None => request,
    }
}

/// The sound in an answer, and how long its words take.
pub(crate) fn answer(body: &[u8]) -> Result<Answer, String> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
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

/// What it says is wrong.
pub(crate) fn why(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    words(&body["detail"])
}
