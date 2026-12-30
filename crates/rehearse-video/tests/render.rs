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
    let r = render(&browser, &page, &out, Render { width: 640, height: 360, fps: 30, seconds: 4.0 }).await.unwrap();
    eprintln!("{r:?} in {:?}", started.elapsed());
    assert_eq!(r.frames, 120);
    let mp4 = std::fs::read(&out).unwrap();
    assert_eq!(&mp4[4..8], b"ftyp", "an MP4");
    assert!(r.bytes > 1000);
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
