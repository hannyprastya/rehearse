#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The voice, against a server of our own that answers as ElevenLabs' does.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use base64::Engine as _;
use common::{lines, server};
use rehearse_voice::{Provider, Service, Settings, Voice};
use serde_json::{Value, json};

/// A service's answer in JSON.
fn json(status: u16, body: Value) -> (u16, Vec<u8>) {
    (status, body.to_string().into_bytes())
}

fn spoken(sound: &[u8], ends: &[f64]) -> (u16, Vec<u8>) {
    let sound = base64::engine::general_purpose::STANDARD.encode(sound);
    json(200, json!({ "audio_base64": sound, "alignment": { "characters": [], "character_end_times_seconds": ends } }))
}

fn service(url: &str) -> Service {
    Service {
        url: url.into(),
        key: Some("sk-hidden".into()),
        key_from: "ELEVENLABS_API_KEY".into(),
        model: "eleven_multilingual_v2".into(),
    }
}

fn voice(url: &str) -> Voice {
    of(service(url))
}

fn of(service: Service) -> Voice {
    Voice {
        from: Provider::ElevenLabs(service),
        voice: "abc123".into(),
        language: Some("de-AT".into()),
        settings: Some(Settings { speed: Some(1.1), ..Default::default() }),
        wait: Duration::from_millis(5),
    }
}

#[tokio::test]
async fn each_line_is_asked_for_once_and_kept() {
    let s = server(|_, body| {
        let text = body["text"].as_str().unwrap();
        spoken(text.as_bytes(), &[0.1, text.len() as f64 / 10.0])
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join(".voice");
    let said = lines(&[Some("Tap Pay."), None, Some("Enter your PIN."), Some("Tap Pay.")]);
    let v = voice(&s.url);
    let first = v.speak(&said, &kept).await.unwrap();
    assert_eq!(first.sent, 23, "the same words twice are asked for, and paid for, once");
    let line = first.lines[2].clone().unwrap();
    assert_eq!((std::fs::read(&line.file).unwrap(), line.seconds), (b"Enter your PIN.".to_vec(), 1.5));
    assert_eq!((first.lines[0].clone(), first.lines[1].clone()), (first.lines[3].clone(), None));
    {
        let got = s.got.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert!(
            got[0].head.starts_with("POST /v1/text-to-speech/abc123/with-timestamps?output_format=mp3_44100_128 "),
            "{}",
            got[0].head
        );
        assert!(got[0].head.contains("xi-api-key: sk-hidden"));
        // This model takes no language; and nothing goes but what the sound comes from.
        let pay = got.iter().find(|g| g.body["text"] == "Tap Pay.").unwrap();
        assert_eq!(
            pay.body,
            json!({ "text": "Tap Pay.", "model_id": "eleven_multilingual_v2", "voice_settings": { "speed": 1.1 } })
        );
    }
    // Once more: all from the folder, with no key at all.
    let again = of(Service { key: None, ..service(&s.url) }).speak(&said, &kept).await.unwrap();
    assert_eq!((again.sent, again.lines), (0, first.lines));
    // Another way of speaking is another sound, and a model that takes a language is given it.
    let other = Voice { settings: None, ..of(Service { model: "eleven_flash_v2_5".into(), ..service(&s.url) }) };
    other.speak(&said[..1], &kept).await.unwrap();
    let last = s.got.lock().unwrap().last().unwrap().body.clone();
    assert_eq!(last, json!({ "text": "Tap Pay.", "model_id": "eleven_flash_v2_5", "language_code": "de" }));
    // What is kept says what it is of, and holds no key.
    for f in std::fs::read_dir(&kept).unwrap().flatten() {
        assert!(!String::from_utf8_lossy(&std::fs::read(f.path()).unwrap()).contains("sk-hidden"));
    }
    assert!(!format!("{v:?}").contains("sk-hidden"));
}

#[tokio::test]
async fn a_line_kept_for_other_words_is_not_taken_for_this_one() {
    let s = server(|n, _| spoken(format!("sound {n}").as_bytes(), &[1.0])).await;
    let dir = tempfile::tempdir().unwrap();
    let v = voice(&s.url);
    let line = v.speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap().lines[0].clone().unwrap();
    // As two requests of one name would leave it.
    let beside = line.file.with_extension("json");
    let other = std::fs::read_to_string(&beside).unwrap().replace("Tap Pay.", "Tap Cancel.");
    std::fs::write(&beside, other).unwrap();
    let now = v.speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap();
    assert_eq!(now.sent, 8);
    assert_eq!(std::fs::read(&now.lines[0].clone().unwrap().file).unwrap(), b"sound 1");
}

#[tokio::test]
async fn a_busy_service_is_asked_again_and_never_by_more_than_two() {
    let s = server(|n, _| {
        if n < 3 {
            json(429, json!({ "detail": { "status": "too_many_concurrent_requests" } }))
        } else {
            spoken(b"x", &[1.0])
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let many: Vec<Option<String>> = (0..7).map(|i| Some(format!("Line {i}."))).collect();
    let all = voice(&s.url).speak(&many, dir.path()).await.unwrap();
    assert_eq!(all.lines.iter().flatten().count(), 7);
    assert_eq!(s.most.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn what_it_refuses_and_why() {
    for (status, detail, says) in [
        (
            401,
            json!({ "status": "invalid_api_key", "message": "Invalid API key" }),
            "401 (the key is ELEVENLABS_API_KEY's): \"Invalid API key\"",
        ),
        (
            422,
            json!([{ "loc": ["body", "model_id"], "msg": "no such model", "type": "value_error" }]),
            "422: \"model_id: no such model\"",
        ),
        (404, json!({ "message": "A voice was not found" }), "the voice is abc123"),
        (429, json!("Busy"), "429, 5 times: \"Busy\""),
        (400, Value::Null, "with no reason given"),
    ] {
        let s = server(move |_, _| json(status, json!({ "detail": detail }))).await;
        let dir = tempfile::tempdir().unwrap();
        let e = voice(&s.url).speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap_err();
        assert!(e.contains(says), "{e}");
        assert!(!e.contains("sk-hidden"));
        assert_eq!(s.got.lock().unwrap().len(), if status == 429 { 5 } else { 1 });
    }
    let dir = tempfile::tempdir().unwrap();
    let none = of(Service { key: None, ..service("http://127.0.0.1:1") });
    let e = none.speak(&lines(&[Some("a"), Some("b")]), dir.path()).await.unwrap_err();
    assert!(e.starts_with("2 of its lines are not in") && e.contains("there is no ELEVENLABS_API_KEY"), "{e}");
    let e = voice("http://127.0.0.1:1").speak(&lines(&[Some("a")]), dir.path()).await.unwrap_err();
    assert!(e.starts_with("ElevenLabs could not be asked: no connection"), "{e}");
}

#[tokio::test]
async fn a_line_with_no_times_is_as_long_as_its_sound() {
    let s = server(|_, _| {
        let sound = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 32_000]);
        json(200, json!({ "audio_base64": sound, "alignment": null, "normalized_alignment": null }))
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let said = voice(&s.url).speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap();
    assert_eq!(said.lines[0].clone().unwrap().seconds, 2.0);
}
