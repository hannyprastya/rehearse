#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A page that draws itself by time, rendered for real in this machine's
//! browser: run with `--ignored` where Chrome or Edge is installed.

use std::path::PathBuf;

use base64::Engine as _;
use rehearse_video::{Render, render};

fn browser() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = std::env::var_os("REHEARSE_BROWSER").map(PathBuf::from).into_iter().collect();
    for base in ["C:/Program Files", "C:/Program Files (x86)"] {
        c.push(PathBuf::from(base).join("Google/Chrome/Application/chrome.exe"));
        c.push(PathBuf::from(base).join("Microsoft/Edge/Application/msedge.exe"));
    }
    c.push("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into());
    c.push("/usr/bin/google-chrome".into());
    c.push("/usr/bin/chromium".into());
    c.into_iter().find(|p| p.is_file())
}

const PAGE: &str = r#"<!doctype html><html><body style="margin:0;background:#f4f1ec">
<div id="box" style="position:absolute;top:100px;width:120px;height:120px;border-radius:24px;background:#e61e3c"></div>
<script>
window.__seek = (t) => { document.getElementById('box').style.left = (40 + t * 200) + 'px'; };
window.__ready = Promise.resolve();
</script></body></html>"#;

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_page_drawn_by_time_becomes_an_mp4() {
    let Some(browser) = browser() else {
        eprintln!("note: no Chrome or Edge, so nothing was rendered");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).unwrap();
    let out = dir.path().join("out.mp4");
    let started = std::time::Instant::now();
    let r = render(&browser, &page, &out, Render { width: 640, height: 360, fps: 30, seconds: 4.0 }, None, &[])
        .await
        .unwrap();
    eprintln!("{r:?} in {:?}", started.elapsed());
    assert_eq!(r.frames, 120);
    let mp4 = std::fs::read(&out).unwrap();
    assert_eq!(&mp4[4..8], b"ftyp", "an MP4");
    assert!(r.bytes > 1000);
}

/// Where a browser keeps its things while it draws.
fn profiles() -> Vec<PathBuf> {
    // Not there before the first.
    let all = std::fs::read_dir(rehearse_process::state_dir().with_file_name("browsers"));
    let all = all.into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("render-")).collect()
}

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_video_given_up_midway_leaves_the_one_there_was_and_nothing_else() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).unwrap();
    let out = dir.path().join("out.mp4");
    std::fs::write(&out, "the last one").unwrap();
    let before = profiles();
    let long = Render { width: 640, height: 360, fps: 30, seconds: 600.0 };
    let drawing = tokio::spawn(async move { render(&browser, &page, &out, long, None, &[]).await });
    let part = dir.path().join("out.mp4.part");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !part.exists() {
        assert!(std::time::Instant::now() < deadline && !drawing.is_finished(), "nothing was drawn");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let mut during = profiles();
    during.retain(|p| !before.contains(p));
    assert!(!during.is_empty());
    drawing.abort();
    assert!(drawing.await.unwrap_err().is_cancelled());
    let mut left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
    left.sort();
    assert_eq!(left, ["out.mp4", "page.html"]);
    assert_eq!(std::fs::read(dir.path().join("out.mp4")).unwrap(), b"the last one");
    // Other tests' go when they are done.
    while during.iter().any(|p| p.exists()) {
        assert!(std::time::Instant::now() < deadline, "{during:?}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// The largest size a guide's video has, at the most frames a second: a browser plays it at that size.
#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_video_at_2160p_and_60_frames_a_second_plays_at_its_size() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let drawn = dir.path().join("drawn.html");
    std::fs::write(&drawn, PAGE).unwrap();
    let size = Render { width: 3840, height: 2160, fps: 60, seconds: 0.5 };
    let r = render(&browser, &drawn, &dir.path().join("large.mp4"), size, None, &[]).await.unwrap();
    assert_eq!(r.frames, 30);
    let page = dir.path().join("page.html");
    // A black box a tenth of the size the browser finds the video to have.
    let html = r#"<!doctype html><body style="margin:0;background:#fff"><div id="b" style="background:#000"></div><video id="v" src="large.mp4" muted style="display:none"></video>
<script>const v = document.getElementById("v"), b = document.getElementById("b"); window.__seek = () => {};
window.__ready = new Promise((ok) => { v.onseeked = () => { b.style.width = v.videoWidth / 10 + "px"; b.style.height = v.videoHeight / 10 + "px"; ok(); }; v.onloadeddata = () => { v.currentTime = 0.4; }; });</script>"#;
    std::fs::write(&page, html).unwrap();
    let shown = Render { width: 640, height: 360, fps: 30, seconds: 1.0 };
    let frame = rehearse_video::frames_at(&browser, &page, shown, &[0.0]).await.unwrap().remove(0);
    let dark = |x: usize, y: usize| frame[(y * 640 + x) * 3] < 60;
    assert!(dark(380, 212) && !dark(388, 212) && !dark(380, 220), "it plays, 3840 by 2160");
}

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn each_frame_shows_exactly_its_time() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.html");
    std::fs::write(&page, PAGE).unwrap();
    let r = Render { width: 640, height: 360, fps: 30, seconds: 1.0 };
    // The box spans 40 + 200t to 160 + 200t, from y 100 to 220.
    let frames = rehearse_video::frames_at(&browser, &page, r, &[0.0, 1.0, 0.5, 0.0]).await.unwrap();
    // Red, give or take the JPEG's noise.
    let red = |f: &Vec<u8>, x: usize, y: usize| {
        let p = &f[(y * 640 + x) * 3..][..3];
        p.iter().zip([0xe6u8, 0x1e, 0x3c]).all(|(a, b)| a.abs_diff(b) <= 8)
    };
    assert!(red(&frames[0], 100, 160), "t=0: the box at 40-160");
    assert!(!red(&frames[0], 300, 160));
    assert!(red(&frames[1], 300, 160), "t=1: the box at 240-360");
    assert!(!red(&frames[1], 100, 160));
    assert!(red(&frames[2], 200, 160), "t=0.5: the box at 140-260");
    assert_eq!(frames[3], frames[0], "the same time, the same frame");
}

#[test]
fn frames_in_make_an_mp4() {
    let mut out = Vec::new();
    let mut mp4 = rehearse_video::Mp4::new(&mut out, 64, 48, 10).unwrap();
    for i in 0..20u8 {
        let rgb: Vec<u8> = (0..64 * 48).flat_map(|_| [i * 10, 100, 200 - i * 5]).collect();
        mp4.push(&rgb, f64::from(i) / 10.0).unwrap();
    }
    assert!(mp4.push(&[0; 10], 2.0).is_err(), "a frame of the wrong size");
    assert_eq!(mp4.frames(), 20);
    let bytes = mp4.finish().unwrap();
    assert_eq!(bytes as usize, out.len());
    assert_eq!(&out[4..8], b"ftyp");
    assert!(rehearse_video::Mp4::new(Vec::new(), 63, 48, 10).is_err(), "an odd width");
}

/// A video of one plain colour, shown again by a browser: the colour that went in comes out.
#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_player_shows_the_colours_that_went_in() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let red = [0xe6u8, 0x1e, 0x3c];
    let file = std::fs::File::create(dir.path().join("red.mp4")).unwrap();
    let mut mp4 = rehearse_video::Mp4::new(file, 1280, 720, 30).unwrap();
    for i in 0..30 {
        mp4.push(&red.repeat(1280 * 720), f64::from(i) / 30.0).unwrap();
    }
    mp4.finish().unwrap();
    let page = dir.path().join("page.html");
    let html = r#"<!doctype html><body style="margin:0"><video id="v" src="red.mp4" muted style="width:640px;height:360px"></video>
<script>const v = document.getElementById("v"); window.__seek = () => {};
window.__ready = new Promise((ok) => { v.onseeked = () => requestAnimationFrame(() => requestAnimationFrame(ok)); v.onloadeddata = () => { v.currentTime = 0.5; }; });</script>"#;
    std::fs::write(&page, html).unwrap();
    let r = Render { width: 640, height: 360, fps: 30, seconds: 1.0 };
    let frame = rehearse_video::frames_at(&browser, &page, r, &[0.0]).await.unwrap().remove(0);
    let shown = &frame[(180 * 640 + 320) * 3..][..3];
    assert!(shown.iter().zip(red).all(|(a, b)| a.abs_diff(b) <= 4), "{shown:?}, not {red:?}");
}

/// A tone as a WAV: `hz`, for `seconds`, as loud as `volume`.
fn wav(hz: f64, seconds: f64, volume: f64) -> Vec<u8> {
    let rate = 44_100u32;
    let samples: Vec<u8> = (0..(seconds * f64::from(rate)) as u32)
        .flat_map(|i| {
            let v = (f64::from(i) / f64::from(rate) * hz * std::f64::consts::TAU).sin() * volume;
            ((v * 32_767.0) as i16).to_le_bytes()
        })
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend((36 + samples.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        out.extend(v.to_le_bytes());
    }
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    for v in [2u16, 16] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend((samples.len() as u32).to_le_bytes());
    out.extend(samples);
    out
}

/// Draws how loud two tones are at a time, in the sound of a file: 220 Hz on the left, 880 on the right.
const HEARS: &str = r#"<!doctype html><body style="margin:0;display:flex;height:100vh"><i style="flex:1"></i><i style="flex:1"></i><script>
let side, rate;
const loud = (hz, t) => { let a = 0, b = 0; const n = rate / 10, from = Math.round(t * rate);
  for (let i = 0; i < n; i++) { const v = side[from + i] || 0, w = 2 * Math.PI * hz * i / rate; a += v * Math.cos(w); b += v * Math.sin(w); }
  return Math.round(Math.hypot(a, b) * 2 / n * 255); };
window.__seek = (t) => [220, 880].forEach((hz, i) => { const v = loud(hz, t); document.querySelectorAll('i')[i].style.background = `rgb(${v},${v},${v})`; });
window.__ready = (async () => { const ctx = new OfflineAudioContext(2, 48000, 48000);
  const all = await ctx.decodeAudioData(await (await fetch('FILE')).arrayBuffer()); side = all.getChannelData(1); rate = all.sampleRate; })();
</script>"#;

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn how_long_a_sound_is_and_a_file_that_is_none() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    std::fs::write(at("one.wav"), wav(440.0, 1.5, 0.5)).unwrap();
    std::fs::write(at("two.wav"), wav(440.0, 0.25, 0.5)).unwrap();
    let lengths = rehearse_video::lengths(&browser, &[at("one.wav"), at("two.wav")]).await.unwrap();
    assert!((lengths[0] - 1.5).abs() < 0.01 && (lengths[1] - 0.25).abs() < 0.01, "{lengths:?}");
    std::fs::write(at("words.wav"), "not a sound").unwrap();
    let e = rehearse_video::lengths(&browser, &[at("one.wav"), at("words.wav")]).await.unwrap_err();
    assert!(e.contains("words.wav is not a sound the browser can play"), "{e}");
    let e = rehearse_video::lengths(&browser, &[at("gone.wav")]).await.unwrap_err();
    assert!(e.contains("gone.wav: no such file"), "{e}");
}

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_video_sounds_as_it_was_mixed_the_music_lower_under_speech() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    // Music shorter than the video, a folder's name with a space and an accent.
    std::fs::create_dir(at("the café's")).unwrap();
    std::fs::write(at("the café's/bed.wav"), wav(220.0, 1.0, 1.0)).unwrap();
    std::fs::write(at("line.wav"), wav(880.0, 1.0, 0.5)).unwrap();
    let what = rehearse_video::Mix {
        seconds: 6.0,
        music: Some(rehearse_video::Music { file: at("the café's/bed.wav"), volume: 0.4 }),
        speech: vec![rehearse_video::Speech { file: at("line.wav"), at: 2.0, seconds: 1.0 }],
    };
    let sound = rehearse_video::mix(&browser, &what).await.unwrap();
    std::fs::write(at("page.html"), PAGE).unwrap();
    let r = Render { width: 320, height: 180, fps: 10, seconds: 6.0 };
    // With chapters in it, a browser still finds its picture and its sound.
    let chapters = [(0.0, "Start"), (2.0, "The line"), (3.5, "After it")]
        .map(|(at, title)| rehearse_video::Chapter { at, title: title.into() });
    let made = render(&browser, &at("page.html"), &at("out.mp4"), r, Some(&sound), &chapters).await.unwrap();
    assert_eq!(made.bytes, std::fs::metadata(at("out.mp4")).unwrap().len());
    sound.write_m4a(&at("out.m4a")).unwrap();
    for file in ["out.mp4", "out.m4a"] {
        std::fs::write(at("hears.html"), HEARS.replace("FILE", file)).unwrap();
        let times = [0.0, 1.3, 2.4, 4.0, 5.85];
        let frames = rehearse_video::frames_at(&browser, &at("hears.html"), r, &times).await.unwrap();
        let heard: Vec<(u8, u8)> = frames.iter().map(|f| (f[(90 * 320 + 80) * 3], f[(90 * 320 + 240) * 3])).collect();
        let [start, before, during, after, end] = heard[..] else { panic!() };
        let near = |a: u8, b: u8| a.abs_diff(b) <= 12;
        assert!(near(before.0, 102) && near(after.0, 102), "the music at 0.4 and played again: {file} {heard:?}");
        assert!(
            near(during.0, 31) && near(during.1, 127),
            "lower under the line, which is as it was: {file} {heard:?}"
        );
        assert!(before.1 < 8 && after.1 < 8, "the line at its time alone: {file} {heard:?}");
        assert!(start.0 < 30 && end.0 < 30, "in and out softly: {file} {heard:?}");
    }
    // A page that can't be drawn leaves the video there was, and no half of one.
    std::fs::write(at("broken.html"), "<script>let a; let a;</script>").unwrap();
    let was = std::fs::read(at("out.mp4")).unwrap();
    let e = render(&browser, &at("broken.html"), &at("out.mp4"), r, None, &[]).await.unwrap_err();
    assert!(e.contains("Identifier 'a' has already been declared"), "the page's own error is told: {e}");
    assert_eq!(std::fs::read(at("out.mp4")).unwrap(), was);
    assert!(!at("out.mp4.part").exists());
    // What is no sound is said by its name.
    std::fs::write(at("line.wav"), "no sound").unwrap();
    let what = rehearse_video::Mix {
        music: what.music.map(|m| rehearse_video::Music { file: at("line.wav"), ..m }),
        speech: vec![],
        ..what
    };
    let e = rehearse_video::mix(&browser, &what).await.unwrap_err();
    assert!(e.ends_with("line.wav is not a sound the browser can play"), "{e}");
}

#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_page_with_its_picture_prints_to_a_pdf() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    // A picture beside the page, as a guide's are: a 1x1 PNG.
    let png = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==")
        .unwrap();
    std::fs::write(dir.path().join("01.png"), &png).unwrap();
    let page = dir.path().join("index.html");
    std::fs::write(&page, "<!doctype html><h1>Sign in</h1><p>Type your name.</p><img src=\"01.png\">").unwrap();
    let out = dir.path().join("index.pdf");
    let bytes = rehearse_video::pdf(&browser, &page, &out).await.unwrap();
    let pdf = std::fs::read(&out).unwrap();
    assert_eq!(&pdf[..5], b"%PDF-");
    assert_eq!(bytes as usize, pdf.len());
}

/// A page that hangs gives no more pictures however often it is asked: its frames are another's.
#[tokio::test]
#[ignore = "needs Chrome or Edge on this machine"]
async fn a_page_that_hangs_is_put_in_for() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("page.html");
    // The first page to come to 0.5 s never draws again; the browser's storage tells it from the next.
    let hangs =
        "if (t === 0.5 && !localStorage.hung) { localStorage.hung = 1; requestAnimationFrame(() => { for (;;); }); }";
    std::fs::write(&page, PAGE.replace("window.__seek = (t) => {", &format!("window.__seek = (t) => {{ {hangs}")))
        .unwrap();
    let r = Render { width: 640, height: 360, fps: 30, seconds: 1.0 };
    let times: Vec<f64> = (0..=10).map(|i| f64::from(i) / 10.0).collect();
    let frames = rehearse_video::frames_at(&browser, &page, r, &times).await.unwrap();
    assert_eq!(frames.len(), 11);
    let whole = dir.path().join("whole.html");
    std::fs::write(&whole, PAGE).unwrap();
    assert!(frames == rehearse_video::frames_at(&browser, &whole, r, &times).await.unwrap(), "each its own time's");
}
