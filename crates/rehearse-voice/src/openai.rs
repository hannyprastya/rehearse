//! A server that speaks OpenAI's speech API (`POST /v1/audio/speech`): one's own, most often, as
//! Kokoro-FastAPI, LocalAI and Speaches are.

use serde_json::Value;

use crate::{Answer, Asked, Service, wav, words};

pub(crate) fn request(client: &reqwest::Client, s: &Service, asked: &Asked) -> reqwest::RequestBuilder {
    let url = format!("{}/audio/speech", s.url.trim_end_matches('/'));
    // A WAV says how long it is; an MP3 made as it is sent does not.
    let mut body = serde_json::json!({
        "model": asked.model, "voice": asked.voice, "input": asked.text, "response_format": "wav",
    });
    if asked.speed() != 1.0 {
        body["speed"] = asked.speed().into();
    }
    let request = client.post(url).header("content-type", "application/json").body(body.to_string());
    match &s.key {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

pub(crate) fn answer(body: Vec<u8>) -> Result<Answer, String> {
    let seconds = wav::seconds(&body).filter(|s| *s > 0.0);
    let seconds = seconds.ok_or("the speech server answered with something that is no WAV")?;
    Ok(Answer { sound: body, seconds })
}

/// What it says is wrong: OpenAI's `{ error: { message } }`, or as servers written with FastAPI do, `{ detail }`.
pub(crate) fn why(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    words(&body["error"]).or_else(|| words(&body["detail"]))
}
