#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The voice, against a server of our own that answers as ElevenLabs' does.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use rehearse_voice::{Settings, Voice};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Clone)]
struct Got {
    head: String,
    body: Value,
}

struct Server {
    url: String,
    got: Arc<Mutex<Vec<Got>>>,
    /// The most requests it had at one time.
    most: Arc<AtomicUsize>,
}

/// Serves `answer(n, body)`, `n` the request's number from 0.
async fn server(answer: impl Fn(usize, &Value) -> (u16, Value) + Send + Sync + 'static) -> Server {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (got, most, now) =
        (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (all, peak, answer) = (got.clone(), most.clone(), Arc::new(answer));
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (all, peak, now, answer) = (all.clone(), peak.clone(), now.clone(), answer.clone());
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let (head, body) = loop {
                    let mut part = [0; 4096];
                    let n = socket.read(&mut part).await.unwrap();
                    bytes.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let long =
                        head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(String::from));
                    if body.len() >= long.unwrap().parse().unwrap() {
                        break (head.to_string(), serde_json::from_str::<Value>(body).unwrap());
                    }
                };
                peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let n = {
                    let mut all = all.lock().unwrap();
                    all.push(Got { head, body: body.clone() });
                    all.len() - 1
                };
                tokio::time::sleep(Duration::from_millis(30)).await;
                let (status, reply) = answer(n, &body);
                now.fetch_sub(1, Ordering::SeqCst);
                let reply = reply.to_string();
                let head =
                    format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", reply.len());
                let _ = socket.write_all((head + &reply).as_bytes()).await;
            });
        }
    });
    Server { url, got, most }
}

fn spoken(sound: &[u8], ends: &[f64]) -> (u16, Value) {
    let sound = base64::engine::general_purpose::STANDARD.encode(sound);
    (200, json!({ "audio_base64": sound, "alignment": { "characters": [], "character_end_times_seconds": ends } }))
}

fn voice(url: &str) -> Voice {
    Voice {
        url: url.into(),
        key: Some("sk-hidden".into()),
        key_from: "ELEVENLABS_API_KEY".into(),
        voice: "abc123".into(),
        model: "eleven_multilingual_v2".into(),
        language: Some("de".into()),
        settings: Some(Settings { speed: Some(1.1), ..Default::default() }),
        wait: Duration::from_millis(5),
    }
}

fn lines(of: &[Option<&str>]) -> Vec<Option<String>> {
    of.iter().map(|l| l.map(String::from)).collect()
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
    let again = Voice { key: None, ..v.clone() }.speak(&said, &kept).await.unwrap();
    assert_eq!((again.sent, again.lines), (0, first.lines));
    // Another way of speaking is another sound, and a model that takes a language is given it.
    let other = Voice { settings: None, model: "eleven_flash_v2_5".into(), ..v.clone() };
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
            (429, json!({ "detail": { "status": "too_many_concurrent_requests" } }))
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
        let s = server(move |_, _| (status, json!({ "detail": detail }))).await;
        let dir = tempfile::tempdir().unwrap();
        let e = voice(&s.url).speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap_err();
        assert!(e.contains(says), "{e}");
        assert!(!e.contains("sk-hidden"));
        assert_eq!(s.got.lock().unwrap().len(), if status == 429 { 5 } else { 1 });
    }
    let dir = tempfile::tempdir().unwrap();
    let none = Voice { key: None, ..voice("http://127.0.0.1:1") };
    let e = none.speak(&lines(&[Some("a"), Some("b")]), dir.path()).await.unwrap_err();
    assert!(e.starts_with("2 of its lines are not in") && e.contains("there is no ELEVENLABS_API_KEY"), "{e}");
    let e = voice("http://127.0.0.1:1").speak(&lines(&[Some("a")]), dir.path()).await.unwrap_err();
    assert!(e.starts_with("ElevenLabs could not be asked: no connection"), "{e}");
}

#[tokio::test]
async fn a_line_with_no_times_is_as_long_as_its_sound() {
    let s = server(|_, _| {
        let sound = base64::engine::general_purpose::STANDARD.encode(vec![0u8; 32_000]);
        (200, json!({ "audio_base64": sound, "alignment": null, "normalized_alignment": null }))
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let said = voice(&s.url).speak(&lines(&[Some("Tap Pay.")]), dir.path()).await.unwrap();
    assert_eq!(said.lines[0].clone().unwrap().seconds, 2.0);
}
