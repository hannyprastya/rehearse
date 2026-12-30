#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A server that speaks OpenAI's speech API, played by one of our own.

mod common;

use std::time::Duration;

use common::{lines, server};
use rehearse_voice::{Provider, Service, Settings, Voice};
use serde_json::json;

fn voice(url: &str, key: Option<&str>) -> Voice {
    Voice {
        from: Provider::OpenAi(Service {
            url: format!("{url}/v1"),
            key: key.map(String::from),
            key_from: key.map(|_| "SPEECH_KEY".into()).unwrap_or_default(),
            model: "kokoro".into(),
        }),
        voice: "af_heart".into(),
        language: Some("en-GB".into()),
        settings: Some(Settings { speed: Some(1.5), ..Settings::default() }),
        wait: Duration::from_millis(5),
    }
}

/// A WAV of so many bytes at 32,000 a second, its size not known when it was begun.
fn wav(bytes: usize) -> Vec<u8> {
    let mut out = b"RIFF\xff\xff\xff\xffWAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend(16_000u32.to_le_bytes());
    out.extend(32_000u32.to_le_bytes());
    out.extend(b"\x02\0\x10\0data\xff\xff\xff\xff");
    out.extend(vec![0; bytes]);
    out
}

#[tokio::test]
async fn a_line_is_asked_for_as_the_api_takes_it_and_is_as_long_as_its_sound() {
    let s = server(|_, _| (200, wav(48_000))).await;
    let dir = tempfile::tempdir().unwrap();
    let said = lines(&[Some("Tap Pay."), None, Some("Tap Pay.")]);
    let v = voice(&s.url, Some("sk-hidden"));
    let first = v.speak(&said, dir.path()).await.unwrap();
    let line = first.lines[0].clone().unwrap();
    assert_eq!((first.sent, line.seconds, line.file.extension().unwrap()), (8, 1.5, "wav".as_ref()));
    {
        let got = s.got.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert!(got[0].head.starts_with("POST /v1/audio/speech "), "{}", got[0].head);
        assert!(got[0].head.contains("authorization: Bearer sk-hidden"), "{}", got[0].head);
        let body = json!({ "model": "kokoro", "voice": "af_heart", "input": "Tap Pay.", "response_format": "wav", "speed": 1.5 });
        assert_eq!(got[0].body, body);
    }
    assert_eq!(v.from.goes_to(), Some(s.url.trim_start_matches("http://").to_string()));
    assert!(!format!("{v:?}").contains("sk-hidden"));
    // Kept, as any line is; another server's voice of the same name is another voice.
    assert_eq!(v.speak(&said, dir.path()).await.unwrap(), rehearse_voice::Spoken { sent: 0, ..first });
    let other = server(|_, _| (200, wav(16_000))).await;
    let line = voice(&other.url, None).speak(&said, dir.path()).await.unwrap().lines[0].clone().unwrap();
    assert_eq!(line.seconds, 0.5);
    // A server that needs no key is sent none.
    assert!(!other.got.lock().unwrap()[0].head.contains("authorization"));
}

#[tokio::test]
async fn what_it_refuses_and_why() {
    for (status, body, says) in [
        (
            401,
            json!({ "error": { "message": "Bad key", "type": "x" } }).to_string(),
            "401 (the key is SPEECH_KEY's): \"Bad key\"",
        ),
        (
            404,
            json!({ "detail": "no such voice" }).to_string(),
            "404 (the voice is af_heart, the model kokoro): \"no such voice\"",
        ),
        (400, json!({ "detail": { "message": "Voice not found" } }).to_string(), "400: \"Voice not found\""),
        (503, "busy".into(), "503: with no reason given"),
        (200, "{}".into(), "something that is no WAV"),
    ] {
        let s = server(move |_, _| (status, body.clone().into_bytes())).await;
        let dir = tempfile::tempdir().unwrap();
        let e = voice(&s.url, Some("sk-hidden")).speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap_err();
        assert!(e.starts_with("the speech server") && e.contains(says) && !e.contains("sk-hidden"), "{e}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing kept");
    }
}
