//! A page that draws itself by time, rendered to an H.264 MP4.
//!
//! The page sets `window.__ready` (a promise, resolved once its pictures have
//! loaded) and `window.__seek(seconds)`, which draws the frame at that time
//! and nothing else: the same time, the same frame. Each frame is seeked and
//! taken in a headless browser over its debugging protocol, then encoded
//! here (OpenH264) and written into an MP4 (muxide), so rendering needs a
//! browser and nothing else installed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use muxide::api::{MuxerBuilder, VideoCodec};
use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, QpRange, RateControlMode, VuiConfig,
};
use openh264::formats::YUVBuffer;
use rehearse_process::Devtools;
use serde_json::{Value, json};

mod chapters;
mod sound;

pub use chapters::Chapter;
pub use sound::{Mix, Music, Sound, Speech, lengths, mix};

/// A file or a folder there is only while something is made: it goes with this, also where the making is given
/// up midway and nothing after it is run.
pub(crate) struct Passing(pub(crate) PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let gone = |p: &Path| (if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }).is_ok();
        if !self.0.exists() || gone(&self.0) {
            return;
        }
        // A browser that was just stopped holds its files a moment longer.
        let path = std::mem::take(&mut self.0);
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(200));
                if !path.exists() || gone(&path) {
                    return;
                }
            }
        });
    }
}

/// How the video is made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Render {
    /// Its size in pixels; both even.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// How long it is.
    pub seconds: f64,
}

/// What came out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rendered {
    pub frames: u32,
    pub bytes: u64,
}

/// The longest a browser may take to start, or a page to get ready.
const LIMIT: Duration = Duration::from_secs(60);

/// How long a page that is loaded may take to set `__ready` and `__seek`.
const LOADED: Duration = Duration::from_secs(5);

/// The longest one frame's picture may take.
const SHOT_LIMIT: Duration = Duration::from_secs(10);

/// How many new pages a frame is asked of when the one it was asked of gives none.
const NEW_PAGES: usize = 2;

/// A page in a headless browser, spoken to over its debugging protocol: a
/// session of its own on the one connection the browser has.
struct Page {
    devtools: Arc<Devtools>,
    session: String,
    /// Its own name in the browser, to close it by.
    target: String,
}

impl Page {
    /// Sends a command to the page, and waits for its answer.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.devtools.call(Some(&self.session), method, params, LIMIT).await
    }

    /// Runs `expression` in the page, awaiting it when it is a promise.
    async fn eval(&mut self, expression: &str) -> Result<Value, String> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expression, "awaitPromise": true, "returnByValue": true }))
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            let text = e.pointer("/exception/description").or_else(|| e.get("text")).cloned().unwrap_or_default();
            return Err(format!("the page failed: {}", text.as_str().unwrap_or("an exception")));
        }
        Ok(r.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }
}

/// A file's address for the browser: `file:///D:/x/guide.html`.
pub fn file_url(path: &Path) -> String {
    // One from this folder is whole: the browser has no folder to read it from.
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let p = path.to_string_lossy().replace('\\', "/");
    let p = p.trim_start_matches("//?/");
    let encoded: String = p
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '#' => "%23".to_string(),
            '?' => "%3F".to_string(),
            '%' => "%25".to_string(),
            c => c.to_string(),
        })
        .collect();
    if encoded.starts_with('/') { format!("file://{encoded}") } else { format!("file:///{encoded}") }
}

/// An H.264 MP4 made frame by frame: RGB pixels in, each at its time.
pub struct Mp4<W: std::io::Write> {
    width: u32,
    height: u32,
    encoder: Encoder,
    muxer: muxide::api::Muxer<W>,
    frames: u32,
    /// The sound still to write, each packet by its time, the next one last.
    sound: Vec<(f64, Vec<u8>)>,
}

impl<W: std::io::Write> std::fmt::Debug for Mp4<W> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mp4")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("frames", &self.frames)
            .finish()
    }
}

impl<W: std::io::Write> Mp4<W> {
    /// A video `width` by `height` (both even), about `fps` frames a second, written to `out`.
    pub fn new(out: W, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        Self::with_sound(out, width, height, fps, None)
    }

    /// The same, with a sound beside the picture.
    pub fn with_sound(out: W, width: u32, height: u32, fps: u32, sound: Option<&Sound>) -> Result<Self, String> {
        if !width.is_multiple_of(2) || !height.is_multiple_of(2) || width == 0 || height == 0 || fps == 0 {
            return Err("a video's width and height are even, and its frame rate more than 0".into());
        }
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(bitrate(width, height, fps)))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            // Every frame given is kept, however hard it is to fit.
            .skip_frames(false)
            .rate_control_mode(RateControlMode::Bufferbased)
            // Never coarser than a sharp picture needs. The encoder's mode for screens is no better at
            // them: it goes no finer than 26, where small text is soft.
            .qp(QpRange::new(12, 24))
            .adaptive_quantization(false)
            .background_detection(false)
            .complexity(Complexity::High)
            // Says how `i420` made the colours, so no player has to guess.
            .vui(VuiConfig::bt709());
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| e.to_string())?;
        let mut builder = MuxerBuilder::new(out).video(VideoCodec::H264, width, height, f64::from(fps));
        if let Some(s) = sound {
            let (codec, rate, channels) = s.codec();
            builder = builder.audio(codec, rate, channels);
        }
        let muxer = builder.build().map_err(|e| format!("{e:?}"))?;
        let sound = sound.map(|s| s.packets().iter().rev().cloned().collect()).unwrap_or_default();
        Ok(Self { width, height, encoder, muxer, frames: 0, sound })
    }

    /// The frame shown from `seconds` on: `width * height * 3` bytes of RGB, row by row.
    pub fn push(&mut self, rgb: &[u8], seconds: f64) -> Result<(), String> {
        let (w, h) = (self.width as usize, self.height as usize);
        if rgb.len() != w * h * 3 {
            return Err(format!("a frame of {} bytes, not {w}x{h} RGB", rgb.len()));
        }
        let yuv = YUVBuffer::from_vec(i420(rgb, w, h), w, h);
        let bits = self.encoder.encode(&yuv).map_err(|e| e.to_string())?;
        let key = bits.frame_type() == FrameType::IDR;
        let annexb = bits.to_vec();
        if annexb.is_empty() {
            return Ok(());
        }
        self.muxer.write_video(seconds, &annexb, key).map_err(|e| format!("{e:?}"))?;
        self.frames += 1;
        self.sound_until(seconds)
    }

    /// Writes the sound up to a time: beside the picture it goes with, so a player reads both at once.
    fn sound_until(&mut self, seconds: f64) -> Result<(), String> {
        while let Some((at, packet)) = self.sound.pop_if(|(at, _)| *at <= seconds) {
            self.muxer.write_audio(at, &packet).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    /// Frames written so far.
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Ends the file: how many bytes it is.
    pub fn finish(mut self) -> Result<u64, String> {
        self.sound_until(f64::INFINITY)?;
        Ok(self.muxer.finish_with_stats().map_err(|e| format!("{e:?}"))?.bytes_written)
    }
}

/// How many pages take frames at once: a browser draws a frame on request in
/// about a sixth of a second, so frames are taken side by side and encoded in order.
const PAGES: usize = 6;

/// Renders the page at `page` into an MP4 at `out`, with the browser at `browser`, `sound` if there is any,
/// and `chapters` a player can go to. `out` is written once the video is whole: when it can't be made, what was there stays.
pub async fn render(
    browser: &Path,
    page: &Path,
    out: &Path,
    r: Render,
    sound: Option<&Sound>,
    chapters: &[Chapter],
) -> Result<Rendered, String> {
    if !r.width.is_multiple_of(2) || !r.height.is_multiple_of(2) || r.fps == 0 {
        return Err("a video's width and height are even, and its frame rate more than 0".into());
    }
    let total = (r.seconds * f64::from(r.fps)).ceil().max(1.0) as u32;
    let times: Vec<f64> = (0..total).map(|i| f64::from(i) / f64::from(r.fps)).collect();
    let part = Passing(out.with_extension("mp4.part"));
    let to = part.0.clone();
    with_browser(browser, r, move |devtools| async move {
        let file = std::fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut mp4 = Mp4::with_sound(std::io::BufWriter::new(file), r.width, r.height, r.fps, sound)?;
        let mut frames = taken(&devtools, page, r, &times).await?;
        while let Some((i, rgb)) = frames.next_in_order().await? {
            mp4.push(&rgb, times[i])?;
        }
        let written = mp4.frames();
        mp4.finish()?;
        Ok(Rendered { frames: written, bytes: chapters::add(&to, chapters, r.seconds)? })
    })
    .await
    .and_then(|r| std::fs::rename(&part.0, out).map(|()| r).map_err(|e| format!("{}: {e}", out.display())))
}

/// The frames at these times, as RGB pixels: what `render` would encode.
pub async fn frames_at(browser: &Path, page: &Path, r: Render, times: &[f64]) -> Result<Vec<Vec<u8>>, String> {
    let times = times.to_vec();
    with_browser(browser, r, move |devtools| async move {
        let mut frames = taken(&devtools, page, r, &times).await?;
        let mut out = Vec::new();
        while let Some((_, rgb)) = frames.next_in_order().await? {
            out.push(rgb);
        }
        Ok(out)
    })
    .await
}

/// Frames taken by several pages at once, handed on in order.
struct Taken {
    rx: tokio::sync::mpsc::Receiver<Result<(usize, Vec<u8>), String>>,
    waiting: std::collections::BTreeMap<usize, Vec<u8>>,
    next: usize,
    total: usize,
}

impl Taken {
    async fn next_in_order(&mut self) -> Result<Option<(usize, Vec<u8>)>, String> {
        if self.next >= self.total {
            return Ok(None);
        }
        loop {
            if let Some(rgb) = self.waiting.remove(&self.next) {
                self.next += 1;
                return Ok(Some((self.next - 1, rgb)));
            }
            match self.rx.recv().await {
                Some(Ok((i, rgb))) => {
                    self.waiting.insert(i, rgb);
                }
                Some(Err(e)) => return Err(e),
                None => return Err("a page stopped before its frames were taken".into()),
            }
        }
    }
}

/// Opens pages, each taking every PAGES-th frame, a few frames ahead at most.
async fn taken(devtools: &Arc<Devtools>, page: &Path, r: Render, times: &[f64]) -> Result<Taken, String> {
    let workers = PAGES.min(times.len()).max(1);
    let (tx, rx) = tokio::sync::mpsc::channel(workers * 2);
    for w in 0..workers {
        let mut p = open(devtools, page, r).await?;
        let mine: Vec<(usize, f64)> = times.iter().copied().enumerate().skip(w).step_by(workers).collect();
        let (tx, devtools, page) = (tx.clone(), devtools.clone(), page.to_path_buf());
        tokio::spawn(async move {
            for (i, t) in mine {
                let mut frame = grab(&mut p, r, t).await;
                for _ in 0..NEW_PAGES {
                    if !matches!(frame, Ok(None)) {
                        break;
                    }
                    // One that has stopped gives no picture however often it is asked: another does.
                    let _ =
                        devtools.call(None, "Target.closeTarget", json!({ "targetId": p.target }), SHOT_LIMIT).await;
                    frame = match open(&devtools, &page, r).await {
                        Ok(new) => {
                            p = new;
                            grab(&mut p, r, t).await
                        }
                        Err(e) => Err(e),
                    };
                }
                let frame = frame
                    .and_then(|f| f.ok_or_else(|| format!("the browser gave no picture of the frame at {t:.2}s")))
                    .map(|rgb| (i, rgb));
                let failed = frame.is_err();
                if tx.send(frame).await.is_err() || failed {
                    return;
                }
            }
        });
    }
    Ok(Taken { rx, waiting: std::collections::BTreeMap::new(), next: 0, total: times.len() })
}

/// Starts the browser headless, its debugging protocol on two pipes, does `work`
/// with the connection, and puts the browser and its profile away, however `work` ended.
async fn with_browser<T, F, Fut>(browser: &Path, r: Render, work: F) -> Result<T, String>
where
    F: FnOnce(Arc<Devtools>) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let profile = std::env::temp_dir().join(format!(
        "rehearse-render-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    let profile = Passing(profile);
    let mut command = tokio::process::Command::new(browser);
    command
        .args([
            "--headless=new".to_string(),
            format!("--user-data-dir={}", profile.0.display()),
            format!("--window-size={},{}", r.width, r.height),
            "--force-device-scale-factor=1".into(),
            "--hide-scrollbars".into(),
            "--allow-file-access-from-files".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-extensions".into(),
            "--disable-background-timer-throttling".into(),
            "--disable-renderer-backgrounding".into(),
            "--disable-backgrounding-occluded-windows".into(),
            // Many pages asking at once is no flood, and none of them sleeps in the background.
            "--disable-ipc-flooding-protection".into(),
            "--disable-features=IntensiveWakeUpThrottling,CalculateNativeWinOcclusion,BackForwardCache".into(),
            "about:blank".into(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let (mut child, devtools) = rehearse_process::spawn_browser(&mut command)
        .map_err(|e| format!("{} could not start: {e}", browser.display()))?;
    let result = work(Arc::new(devtools)).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    for _ in 0..10 {
        if std::fs::remove_dir_all(&profile.0).is_ok() || !profile.0.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    result
}

/// Prints the page at `page` to a PDF at `out`, with the browser at `browser`:
/// once it and its pictures have loaded, with its backgrounds, at the page size
/// its CSS asks for (else Letter or A4, as the browser's). Gives its size in bytes.
pub async fn pdf(browser: &Path, page: &Path, out: &Path) -> Result<u64, String> {
    let r = Render { width: 1280, height: 1600, fps: 1, seconds: 0.0 };
    let (page, out) = (page.to_path_buf(), out.to_path_buf());
    with_browser(browser, r, move |devtools| async move {
        let mut p = attach(&devtools).await?;
        p.call("Page.navigate", json!({ "url": file_url(&page) })).await?;
        let deadline = tokio::time::Instant::now() + LIMIT;
        let loaded = "document.readyState === 'complete' && [...document.images].every(i => i.complete)";
        while p.eval(loaded).await != Ok(Value::Bool(true)) {
            if tokio::time::Instant::now() > deadline {
                return Err(format!("{} did not load", page.display()));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let printed = p.call("Page.printToPDF", json!({ "printBackground": true, "preferCSSPageSize": true })).await?;
        let data = printed.get("data").and_then(Value::as_str).ok_or("the browser printed nothing")?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
        std::fs::write(&out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
        Ok(bytes.len() as u64)
    })
    .await
}

/// A blank page of our own in the browser, with a session of its own.
async fn attach(devtools: &Arc<Devtools>) -> Result<Page, String> {
    let created = devtools.call(None, "Target.createTarget", json!({ "url": "about:blank" }), LIMIT).await?;
    let target_id = created.get("targetId").and_then(Value::as_str).ok_or("no target")?.to_string();
    let attached =
        devtools.call(None, "Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), LIMIT).await?;
    let session = attached.get("sessionId").and_then(Value::as_str).ok_or("no session")?.to_string();
    Ok(Page { devtools: devtools.clone(), session, target: target_id })
}

/// A page of our own in the browser, sized, loaded and ready.
async fn open(devtools: &Arc<Devtools>, page: &Path, r: Render) -> Result<Page, String> {
    let mut p = attach(devtools).await?;
    p.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": r.width, "height": r.height, "deviceScaleFactor": 1, "mobile": false }),
    )
    .await?;
    // Each page treated as the one in front, and kept awake, though only one can be.
    p.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
    p.call("Page.setWebLifecycleState", json!({ "state": "active" })).await?;
    // What its scripts fail with, for whoever writes a page of their own.
    let hear = "addEventListener('error', (e) => { window.__failed ??= `${e.message} (line ${e.lineno})`; }, true);";
    p.call("Page.enable", json!({})).await?;
    p.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": hear })).await?;
    // `#render`: the page leaves its player's controls out.
    p.call("Page.navigate", json!({ "url": format!("{}#render", file_url(page)) })).await?;
    let deadline = tokio::time::Instant::now() + LIMIT;
    let mut loaded = None;
    loop {
        let ready = p
            .eval(
                "typeof window.__ready !== 'undefined' && typeof window.__seek === 'function' ? 'ready' \
                 : document.readyState === 'complete' && location.protocol !== 'about:' ? 'loaded' : ''",
            )
            .await
            .unwrap_or_default();
        if ready == "ready" {
            break;
        }
        let now = tokio::time::Instant::now();
        if ready == "loaded" && now > *loaded.get_or_insert(now) + LOADED || now > deadline {
            let failed = p.eval("window.__failed || ''").await.unwrap_or_default();
            let failed = failed.as_str().filter(|f| !f.is_empty()).map(|f| format!(": {f}")).unwrap_or_default();
            return Err(format!(
                "the page did not get ready, which it says by window.__ready and window.__seek{failed}"
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    p.eval("Promise.resolve(window.__ready).then(() => true)").await?;
    Ok(p)
}

/// The frame at `t`: seeked, then taken. None when the page gives no picture in good time.
async fn grab(p: &mut Page, r: Render, t: f64) -> Result<Option<Vec<u8>>, String> {
    // JPEG at its best quality: a fraction of a PNG's bytes to make, send and read,
    // and the video's encoding is lossy after it anyway.
    let params = json!({ "format": "jpeg", "quality": 100, "optimizeForSpeed": true });
    let shot = async {
        p.eval(&format!("window.__seek({t}), true")).await?;
        p.call("Page.captureScreenshot", params).await
    };
    let Ok(shot) = tokio::time::timeout(SHOT_LIMIT, shot).await else { return Ok(None) };
    let shot = shot?;
    let data = shot.get("data").and_then(Value::as_str).ok_or("no picture")?;
    let jpeg = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    rgb_of_jpeg(&jpeg, r.width, r.height).map(Some)
}

/// Bits a second for a clean picture at this size: about 0.16 a pixel at 30 fps, and half as much
/// again for the frames beyond them, which differ less from one to the next.
fn bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let at_30 = u64::from(width) * u64::from(height) * 5;
    let more = at_30 * u64::from(fps.saturating_sub(30)) / 60;
    (at_30 + more).clamp(1_000_000, 64_000_000) as u32
}

/// RGB as the light and colour planes a video is made of (I420): BT.709 in limited range, as HD
/// video is, each four pixels sharing the mean of their colours. Both sides are even.
fn i420(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    // The standard's factors times 65536; each colour row adds up to 0, so a grey has no tint.
    const Y: [i32; 3] = [11966, 40254, 4064];
    const U: [i32; 3] = [-6596, -22189, 28785];
    const V: [i32; 3] = [28784, -26145, -2639];
    let of = |m: [i32; 3], r: i32, g: i32, b: i32| m[0] * r + m[1] * g + m[2] * b;
    let mut out = vec![0; w * h * 3 / 2];
    let (light, colour) = out.split_at_mut(w * h);
    let (us, vs) = colour.split_at_mut(w * h / 4);
    for (row, line) in rgb.chunks_exact(w * 3).zip(light.chunks_exact_mut(w)) {
        for (p, y) in row.as_chunks::<3>().0.iter().zip(line) {
            *y = (((of(Y, p[0].into(), p[1].into(), p[2].into()) + 32768) >> 16) + 16) as u8;
        }
    }
    for (n, two) in rgb.chunks_exact(w * 6).enumerate() {
        let (top, under) = two.split_at(w * 3);
        for (x, (a, b)) in top.as_chunks::<6>().0.iter().zip(under.as_chunks::<6>().0).enumerate() {
            let sum = |c: usize| i32::from(a[c]) + i32::from(a[c + 3]) + i32::from(b[c]) + i32::from(b[c + 3]);
            let (r, g, b) = (sum(0), sum(1), sum(2));
            us[n * w / 2 + x] = (((of(U, r, g, b) + (1 << 17)) >> 18) + 128) as u8;
            vs[n * w / 2 + x] = (((of(V, r, g, b) + (1 << 17)) >> 18) + 128) as u8;
        }
    }
    out
}

/// A JPEG's pixels as RGB, row by row, at the size asked for.
fn rgb_of_jpeg(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut d = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
    let pixels = d.decode().map_err(|e| e.to_string())?;
    let info = d.info().ok_or("a picture with no size")?;
    if (u32::from(info.width), u32::from(info.height)) != (width, height) {
        return Err(format!("the browser drew {}x{}, not {width}x{height}", info.width, info.height));
    }
    Ok(match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels,
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&g| [g, g, g]).collect(),
        other => return Err(format!("a picture in {other:?}")),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_files_address() {
        let (path, url) = if cfg!(windows) {
            ("D:\\a b\\guide.html", "file:///D:/a%20b/guide.html")
        } else {
            ("/home/a b/guide.html", "file:///home/a%20b/guide.html")
        };
        assert_eq!(file_url(Path::new(path)), url);
        let here = file_url(&std::env::current_dir().unwrap());
        assert_eq!(file_url(Path::new("guides/x.html")), format!("{here}/guides/x.html"), "from this folder");
    }

    #[test]
    fn colours_are_those_of_hd_video() {
        // BT.709, limited range: what a player takes an HD video to be.
        let one = |rgb: [u8; 3]| {
            let y = i420(&rgb.repeat(4), 2, 2);
            (y[0], y[4], y[5])
        };
        assert_eq!(one([255, 255, 255]), (235, 128, 128));
        assert_eq!(one([0, 0, 0]), (16, 128, 128));
        assert_eq!(one([255, 0, 0]), (63, 102, 240));
        assert_eq!(one([0, 255, 0]), (173, 42, 26));
        assert_eq!(one([0, 0, 255]), (32, 240, 118));
    }

    #[test]
    fn four_pixels_share_the_mean_of_their_colours() {
        let two = [[255, 0, 0], [0, 0, 255], [255, 0, 0], [0, 0, 255]].concat();
        let y = i420(&two, 2, 2);
        assert_eq!(&y[..4], &[63, 32, 63, 32], "each its own light");
        assert_eq!((y[4], y[5]), (171, 179));
    }

    #[test]
    fn small_text_stays_sharp() {
        use openh264::formats::YUVSource;
        let (w, h) = (640usize, 360usize);
        // Strokes a pixel or two wide in rows, as small words are.
        let ink = |x: usize, y: usize| y % 18 < 11 && (x * 7 + (x / 9) * 5 + (y / 4) * 3) % 11 < 4;
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| [if ink(i % w, i / w) { 30 } else { 250 }; 3]).collect();
        let mut mp4 = Mp4::new(Vec::new(), w as u32, h as u32, 30).unwrap();
        let mut decoder = openh264::decoder::Decoder::new().unwrap();
        let yuv = i420(&rgb, w, h);
        let mut off = f64::MAX;
        for _ in 0..8 {
            let bits = mp4.encoder.encode(&YUVBuffer::from_vec(yuv.clone(), w, h)).unwrap().to_vec();
            let Some(seen) = decoder.decode(&bits).unwrap() else { continue };
            let stride = seen.strides().0;
            let rows = (0..h).flat_map(|y| seen.y()[y * stride..y * stride + w].iter().zip(&yuv[y * w..y * w + w]));
            off = rows.map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2)).sum::<f64>() / (w * h) as f64;
        }
        assert!(off < 3.0, "a mean square of {off:.1} off, of 255");
    }

    #[test]
    fn the_rate_grows_with_the_size_and_stays_in_bounds() {
        assert_eq!(bitrate(1920, 1080, 30), 10_368_000);
        assert_eq!(bitrate(1920, 1080, 60), 15_552_000);
        assert_eq!(bitrate(320, 240, 10), 1_000_000);
        assert_eq!(bitrate(3840, 2160, 60), 62_208_000);
        assert_eq!(bitrate(7680, 4320, 30), 64_000_000);
    }
}
