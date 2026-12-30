#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The voice of the machine the test runs on: run with `--ignored` where it has an English one.

mod common;

use std::time::Duration;

use common::lines;
use rehearse_voice::{Provider, Settings, Voice};

fn voice(name: &str, language: &str, speed: Option<f64>) -> Voice {
    Voice {
        from: Provider::System,
        voice: name.into(),
        language: Some(language.into()),
        settings: Some(Settings { speed, ..Settings::default() }),
        wait: Duration::ZERO,
    }
}

#[tokio::test]
#[ignore = "needs a voice on this machine"]
async fn this_machine_says_a_line_and_sends_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("a folder/.voice");
    // Words a shell would run, and some it could not write down.
    let said = lines(&[Some("Tap 'Pay'; $(exit 3) \"now\" & café — 10%."), None, Some("Tap Pay.")]);
    let v = voice("", "en-GB", None);
    let spoken = v.speak(&said, &kept).await.unwrap();
    assert_eq!((spoken.sent, spoken.lines[1].clone(), v.from.goes_to()), (0, None, None));
    let [long, _, short] = &spoken.lines[..] else { panic!() };
    let (long, short) = (long.clone().unwrap(), short.clone().unwrap());
    assert!(long.seconds > short.seconds && short.seconds > 0.4 && short.seconds < 4.0, "{long:?} {short:?}");
    let names: Vec<_> = std::fs::read_dir(&kept).unwrap().flatten().map(|f| f.path()).collect();
    assert!(names.len() == 4 && names.iter().all(|n| n.extension().unwrap() != "part"), "{names:?}");
    // Faster is shorter, and another line.
    let fast = voice("", "en-GB", Some(1.5)).speak(&said[2..], &kept).await.unwrap().lines[0].clone().unwrap();
    assert!(fast.seconds < short.seconds * 0.95, "{fast:?} {short:?}");
    let e = voice("Nobody at all", "en-GB", None).speak(&said[2..], &kept).await.unwrap_err();
    assert!(e.starts_with("the machine's voice: "), "{e}");
    eprintln!("{e}");
}
