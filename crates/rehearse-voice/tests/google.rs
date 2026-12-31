#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Google Cloud's text to speech, played by a server of our own.

mod common;

use std::time::Duration;

use base64::Engine;
use common::{lines, server};
use rehearse_voice::{Provider, Service, Settings, Voice};
use serde_json::json;

fn voice(url: &str, name: &str) -> Voice {
    Voice {
        from: Provider::Google(Service {
            url: url.into(),
            key: Some("g-hidden".into()),
            key_from: "GOOGLE_API_KEY".into(),
            model: String::new(),
        }),
        voice: name.into(),
        language: Some("de".into()),
        settings: None,
        wait: Duration::from_millis(5),
    }
}

/// An answer with a WAV of so many bytes at 48,000 a second.
fn sound(bytes: u32) -> Vec<u8> {
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(24_000u32.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(vec![0; bytes as usize]);
    let sound = base64::engine::general_purpose::STANDARD.encode(wav);
    json!({ "audioContent": sound }).to_string().into_bytes()
}

#[tokio::test]
async fn a_line_is_asked_for_as_the_api_takes_it_and_is_as_long_as_its_sound() {
    let s = server(|_, _| (200, sound(72_000))).await;
    let dir = tempfile::tempdir().unwrap();
    let said = lines(&[Some("Tippe auf Zahlen."), None, Some("Tippe auf Zahlen.")]);
    let plain = voice(&s.url, "de-DE-Neural2-F");
    let first = plain.speak(&said, dir.path()).await.unwrap();
    let line = first.lines[0].clone().unwrap();
    assert_eq!((first.sent, line.seconds, line.file.extension().unwrap()), (17, 1.5, "wav".as_ref()));
    assert!(std::fs::read(&line.file).unwrap().starts_with(b"RIFF"));
    // Kept: not asked for again. Another speed is another line.
    assert_eq!(plain.speak(&said, dir.path()).await.unwrap(), rehearse_voice::Spoken { sent: 0, ..first });
    let settings = Some(Settings { speed: Some(1.25), pitch: Some(-2.0), ..Settings::default() });
    Voice { settings, ..plain.clone() }.speak(&said, dir.path()).await.unwrap();
    // A model's voices are named without a language: then it is the guide's.
    let Provider::Google(service) = plain.from.clone() else { panic!() };
    let from = Provider::Google(Service { model: "a-model".into(), ..service });
    Voice { from, voice: "Kore".into(), ..plain.clone() }.speak(&said, dir.path()).await.unwrap();

    let got = s.got.lock().unwrap();
    assert_eq!(got.len(), 3);
    assert!(got[0].head.starts_with("POST /v1/text:synthesize "), "{}", got[0].head);
    // In a header: an address is written down in logs.
    assert!(got[0].head.contains("x-goog-api-key: g-hidden"), "{}", got[0].head);
    let asked =
        |voice, audio| json!({ "input": { "text": "Tippe auf Zahlen." }, "voice": voice, "audioConfig": audio });
    let female = json!({ "languageCode": "de-DE", "name": "de-DE-Neural2-F" });
    assert_eq!(got[0].body, asked(female.clone(), json!({ "audioEncoding": "LINEAR16" })));
    let quicker = json!({ "audioEncoding": "LINEAR16", "speakingRate": 1.25, "pitch": -2.0 });
    assert_eq!(got[1].body, asked(female, quicker));
    let kore = json!({ "languageCode": "de", "name": "Kore", "modelName": "a-model" });
    assert_eq!(got[2].body, asked(kore, json!({ "audioEncoding": "LINEAR16" })));
    assert_eq!(plain.from.goes_to().as_deref(), Some("Google"));
    assert!(!format!("{plain:?}").contains("g-hidden"));
}

#[tokio::test]
async fn a_limit_is_waited_out() {
    let s = server(|n, _| if n < 2 { (429, b"{}".to_vec()) } else { (200, sound(48_000)) }).await;
    let dir = tempfile::tempdir().unwrap();
    let spoken = voice(&s.url, "de-DE-Neural2-F").speak(&lines(&[Some("Hallo.")]), dir.path()).await.unwrap();
    assert_eq!((spoken.lines[0].as_ref().unwrap().seconds, s.got.lock().unwrap().len()), (1.0, 3));
}

#[tokio::test]
async fn what_it_refuses_and_why() {
    let error =
        |code: u16, message: &str| json!({ "error": { "code": code, "message": message, "status": "X" } }).to_string();
    for (status, body, says) in [
        (
            400,
            error(400, "API key not valid."),
            "Google refused, 400 (the key is GOOGLE_API_KEY's): \"API key not valid.\"",
        ),
        (403, error(403, "The API is not enabled."), "403 (the key is GOOGLE_API_KEY's): \"The API is not enabled.\""),
        (
            400,
            error(400, "Voice 'de-DE-Neural2-F' does not exist."),
            "400: \"Voice 'de-DE-Neural2-F' does not exist.\"",
        ),
        (429, error(429, "Quota exceeded."), "429, 5 times: \"Quota exceeded.\""),
        (503, "busy".into(), "503: with no reason given"),
        (200, "{}".into(), "Google answered with no sound"),
        (200, json!({ "audioContent": "bm8gd2F2" }).to_string(), "Google answered with no sound"),
    ] {
        let s = server(move |_, _| (status, body.clone().into_bytes())).await;
        let dir = tempfile::tempdir().unwrap();
        let v = voice(&s.url, "de-DE-Neural2-F");
        let e = v.speak(&lines(&[Some("Hallo.")]), dir.path()).await.unwrap_err();
        assert!(e.contains(says) && !e.contains("g-hidden"), "{says}: {e}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing kept");
    }
}
