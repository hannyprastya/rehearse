//! Google Cloud's text to speech (`POST /v1/text:synthesize`).

use base64::Engine;
use serde_json::{Value, json};

use crate::{Answer, Asked, Service, wav, words};

/// The language a voice's name begins with, which the API asks for beside it: `de-DE` of `de-DE-Neural2-F`.
/// None for a name with none, as the voices of a `model` have.
pub(crate) fn language_of(voice: &str) -> Option<String> {
    let mut parts = voice.splitn(3, '-');
    let (language, region) = (parts.next()?, parts.next()?);
    parts.next()?;
    Some(format!("{language}-{region}"))
}

pub(crate) fn request(client: &reqwest::Client, s: &Service, asked: &Asked) -> reqwest::RequestBuilder {
    let url = format!("{}/v1/text:synthesize", s.url.trim_end_matches('/'));
    let mut voice = json!({ "languageCode": asked.language, "name": asked.voice });
    if !asked.model.is_empty() {
        voice["modelName"] = asked.model.as_str().into();
    }
    // Given with a WAV's header, which says how long it is.
    let mut audio = json!({ "audioEncoding": "LINEAR16" });
    // Some voices refuse either, whatever it says: what is not asked for is not sent.
    if asked.speed() != 1.0 {
        audio["speakingRate"] = asked.speed().into();
    }
    if let Some(pitch) = asked.settings.and_then(|s| s.pitch) {
        audio["pitch"] = pitch.into();
    }
    let body = json!({ "input": { "text": asked.text }, "voice": voice, "audioConfig": audio });
    client
        .post(url)
        .header("content-type", "application/json")
        .header("x-goog-api-key", s.key.as_deref().unwrap_or_default())
        .body(body.to_string())
}

pub(crate) fn answer(body: &[u8]) -> Result<Answer, String> {
    let none = || "Google answered with no sound".to_string();
    let body: Value = serde_json::from_slice(body).map_err(|_| none())?;
    let sound = body["audioContent"].as_str().ok_or_else(none)?;
    let sound = base64::engine::general_purpose::STANDARD.decode(sound).map_err(|_| none())?;
    let seconds = wav::seconds(&sound).filter(|s| *s > 0.0).ok_or_else(none)?;
    Ok(Answer { sound, seconds })
}

/// What it says is wrong: `{ error: { code, message, status } }`.
pub(crate) fn why(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    words(&body["error"])
}
