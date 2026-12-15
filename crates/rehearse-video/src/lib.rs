//! A page that draws itself by time, rendered to an H.264 MP4.
//!
//! The page sets `window.__ready` (a promise, resolved once its pictures have
//! loaded) and `window.__seek(seconds)`, which draws the frame at that time
//! and nothing else: the same time, the same frame. Each frame is seeked and
//! taken in a headless browser over its debugging protocol, then encoded
//! here (OpenH264) and written into an MP4 (muxide), so rendering needs a
//! browser and nothing else installed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use muxide::api::{MuxerBuilder, VideoCodec};
use openh264::OpenH264API;
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, FrameType};
use openh264::formats::{RgbSliceU8, YUVBuffer};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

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

/// The longest one frame's picture may take.
const SHOT_LIMIT: Duration = Duration::from_secs(10);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// A page in a headless browser, spoken to over its debugging protocol.
struct Page {
    socket: Socket,
    session: String,
    next: u64,
}

impl Page {
    /// Sends a command to the page, and waits for its answer.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let msg = json!({ "id": id, "method": method, "params": params, "sessionId": self.session });
        self.socket.send(Message::text(msg.to_string())).await.map_err(|e| e.to_string())?;
        answer(&mut self.socket, id, method).await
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

/// Reads until the answer to `id` arrives; events on the way are passed over.
async fn answer(socket: &mut Socket, id: u64, method: &str) -> Result<Value, String> {
    loop {
        let msg = tokio::time::timeout(LIMIT, socket.next())
            .await
            .map_err(|_| format!("the browser did not answer `{method}`"))?
            .ok_or("the browser closed its connection")?
            .map_err(|e| e.to_string())?;
        let Message::Text(text) = msg else { continue };
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if v.get("id").and_then(Value::as_u64) != Some(id) {
            continue;
        }
        if let Some(e) = v.get("error") {
            return Err(format!("`{method}`: {}", e.get("message").and_then(Value::as_str).unwrap_or("failed")));
        }
        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
    }
}

/// A file's address for the browser: `file:///D:/x/guide.html`.
pub fn file_url(path: &Path) -> String {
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
        if !width.is_multiple_of(2) || !height.is_multiple_of(2) || width == 0 || height == 0 || fps == 0 {
            return Err("a video's width and height are even, and its frame rate more than 0".into());
        }
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(bitrate(width, height)))
            .max_frame_rate(FrameRate::from_hz(fps as f32));
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| e.to_string())?;
        let muxer = MuxerBuilder::new(out)
            .video(VideoCodec::H264, width, height, f64::from(fps))
            .build()
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self { width, height, encoder, muxer, frames: 0 })
    }

    /// The frame shown from `seconds` on: `width * height * 3` bytes of RGB, row by row.
    pub fn push(&mut self, rgb: &[u8], seconds: f64) -> Result<(), String> {
        let (w, h) = (self.width as usize, self.height as usize);
        if rgb.len() != w * h * 3 {
            return Err(format!("a frame of {} bytes, not {w}x{h} RGB", rgb.len()));
        }
        let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(rgb, (w, h)));
        let bits = self.encoder.encode(&yuv).map_err(|e| e.to_string())?;
        let key = bits.frame_type() == FrameType::IDR;
        let annexb = bits.to_vec();
        if annexb.is_empty() {
            return Ok(());
        }
        self.muxer.write_video(seconds, &annexb, key).map_err(|e| format!("{e:?}"))?;
        self.frames += 1;
        Ok(())
    }

    /// Frames written so far.
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Ends the file: how many bytes it is.
    pub fn finish(self) -> Result<u64, String> {
        Ok(self.muxer.finish_with_stats().map_err(|e| format!("{e:?}"))?.bytes_written)
    }
}
/// How many pages take frames at once: a browser draws a frame on request in
/// about a sixth of a second, so frames are taken side by side and encoded in order.
const PAGES: usize = 6;

/// Renders the page at `page` into an MP4 at `out`, with the browser at `browser`.
pub async fn render(browser: &Path, page: &Path, out: &Path, r: Render) -> Result<Rendered, String> {
    if !r.width.is_multiple_of(2) || !r.height.is_multiple_of(2) || r.fps == 0 {
        return Err("a video's width and height are even, and its frame rate more than 0".into());
    }
    let total = (r.seconds * f64::from(r.fps)).ceil().max(1.0) as u32;
    let times: Vec<f64> = (0..total).map(|i| f64::from(i) / f64::from(r.fps)).collect();
    let out = out.to_path_buf();
    with_browser(browser, r, move |profile| async move {
        let file = std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let mut mp4 = Mp4::new(std::io::BufWriter::new(file), r.width, r.height, r.fps)?;
        let mut frames = taken(&profile, page, r, &times).await?;
        while let Some((i, rgb)) = frames.next_in_order().await? {
            mp4.push(&rgb, times[i])?;
        }
        let written = mp4.frames();
        Ok(Rendered { frames: written, bytes: mp4.finish()? })
    })
    .await
}

/// The frames at these times, as RGB pixels: what `render` would encode.
pub async fn frames_at(browser: &Path, page: &Path, r: Render, times: &[f64]) -> Result<Vec<Vec<u8>>, String> {
    let times = times.to_vec();
    with_browser(browser, r, move |profile| async move {
        let mut frames = taken(&profile, page, r, &times).await?;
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
async fn taken(profile: &Path, page: &Path, r: Render, times: &[f64]) -> Result<Taken, String> {
    let workers = PAGES.min(times.len()).max(1);
    let (tx, rx) = tokio::sync::mpsc::channel(workers * 2);
    for w in 0..workers {
        let mut p = open(profile, page, r).await?;
        let mine: Vec<(usize, f64)> = times.iter().copied().enumerate().skip(w).step_by(workers).collect();
        let tx = tx.clone();
        tokio::spawn(async move {
            for (i, t) in mine {
                let frame = grab(&mut p, r, t).await.map(|rgb| (i, rgb));
                let failed = frame.is_err();
                if tx.send(frame).await.is_err() || failed {
                    return;
                }
            }
        });
    }
    Ok(Taken { rx, waiting: std::collections::BTreeMap::new(), next: 0, total: times.len() })
}

/// Starts the browser headless, does `work` with its profile (where its
/// debugging address is), and puts the browser and its profile away, however `work` ended.
async fn with_browser<T, F, Fut>(browser: &Path, r: Render, work: F) -> Result<T, String>
where
    F: FnOnce(PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let profile = std::env::temp_dir().join(format!(
        "rehearse-render-{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    let mut child = tokio::process::Command::new(browser)
        .args([
            "--headless=new".to_string(),
            "--remote-debugging-port=0".into(),
            format!("--user-data-dir={}", profile.display()),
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
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{} could not start: {e}", browser.display()))?;
    let result = work(profile.clone()).await;
    let _ = child.kill().await;
    let _ = child.wait().await;
    for _ in 0..10 {
        if std::fs::remove_dir_all(&profile).is_ok() || !profile.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    result
}

/// The browser's debugging address, from the file it writes into its profile.
async fn debugging_address(profile: &Path) -> Result<String, String> {
    let file = profile.join("DevToolsActivePort");
    let deadline = tokio::time::Instant::now() + LIMIT;
    while tokio::time::Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            if let (Some(port), Some(path)) = (lines.next(), lines.next()) {
                return Ok(format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err("the browser did not open its debugging port".into())
}

/// Prints the page at `page` to a PDF at `out`, with the browser at `browser`:
/// once it and its pictures have loaded, with its backgrounds, at the page size
/// its CSS asks for (else Letter or A4, as the browser's). Gives its size in bytes.
pub async fn pdf(browser: &Path, page: &Path, out: &Path) -> Result<u64, String> {
    let r = Render { width: 1280, height: 1600, fps: 1, seconds: 0.0 };
    let (page, out) = (page.to_path_buf(), out.to_path_buf());
    with_browser(browser, r, move |profile| async move {
        let mut p = attach(&profile).await?;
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

/// A blank page of our own in the browser.
async fn attach(profile: &Path) -> Result<Page, String> {
    let address = debugging_address(profile).await?;
    let (mut socket, _) = tokio_tungstenite::connect_async(address.as_str()).await.map_err(|e| e.to_string())?;
    let mut next = 1;
    let created = json!({ "id": next, "method": "Target.createTarget", "params": { "url": "about:blank" } });
    socket.send(Message::text(created.to_string())).await.map_err(|e| e.to_string())?;
    let target = answer(&mut socket, next, "Target.createTarget").await?;
    let target_id = target.get("targetId").and_then(Value::as_str).ok_or("no target")?.to_string();
    next += 1;
    let attach =
        json!({ "id": next, "method": "Target.attachToTarget", "params": { "targetId": target_id, "flatten": true } });
    socket.send(Message::text(attach.to_string())).await.map_err(|e| e.to_string())?;
    let attached = answer(&mut socket, next, "Target.attachToTarget").await?;
    let session = attached.get("sessionId").and_then(Value::as_str).ok_or("no session")?.to_string();
    Ok(Page { socket, session, next })
}

/// A page of our own in the browser, sized, loaded and ready.
async fn open(profile: &Path, page: &Path, r: Render) -> Result<Page, String> {
    let mut p = attach(profile).await?;
    p.call(
        "Emulation.setDeviceMetricsOverride",
        json!({ "width": r.width, "height": r.height, "deviceScaleFactor": 1, "mobile": false }),
    )
    .await?;
    // Each page treated as the one in front, and kept awake, though only one can be.
    p.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true })).await?;
    p.call("Page.setWebLifecycleState", json!({ "state": "active" })).await?;
    // `#render`: the page leaves its player's controls out.
    p.call("Page.navigate", json!({ "url": format!("{}#render", file_url(page)) })).await?;
    let deadline = tokio::time::Instant::now() + LIMIT;
    loop {
        let ready = p.eval("typeof window.__ready !== 'undefined' && typeof window.__seek === 'function'").await;
        if ready == Ok(Value::Bool(true)) {
            break;
        }
        if tokio::time::Instant::now() > deadline {
            return Err("the page did not get ready: it sets window.__ready and window.__seek".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    p.eval("Promise.resolve(window.__ready).then(() => true)").await?;
    Ok(p)
}

/// The frame at `t`: seeked, then taken.
async fn grab(p: &mut Page, r: Render, t: f64) -> Result<Vec<u8>, String> {
    p.eval(&format!("window.__seek({t}), true")).await?;
    // JPEG at a high quality: a fraction of a PNG's bytes to make, send and read,
    // and the video's encoding is lossy after it anyway.
    let params = json!({ "format": "jpeg", "quality": 92, "optimizeForSpeed": true });
    // A picture that doesn't come in a few seconds is asked for again, once.
    let shot = match tokio::time::timeout(SHOT_LIMIT, p.call("Page.captureScreenshot", params.clone())).await {
        Ok(r) => r?,
        Err(_) => {
            p.eval(&format!("window.__seek({t}), true")).await?;
            tokio::time::timeout(SHOT_LIMIT, p.call("Page.captureScreenshot", params))
                .await
                .map_err(|_| format!("the browser gave no picture of the frame at {t:.2}s"))??
        }
    };
    let data = shot.get("data").and_then(Value::as_str).ok_or("no picture")?;
    let jpeg = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    rgb_of_jpeg(&jpeg, r.width, r.height)
}

/// Bits a second for a clean picture at this size: about 0.12 a pixel at 30 fps.
fn bitrate(width: u32, height: u32) -> u32 {
    ((u64::from(width) * u64::from(height) * 4).clamp(1_000_000, 16_000_000)) as u32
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
        assert_eq!(file_url(Path::new("D:\\a b\\guide.html")), "file:///D:/a%20b/guide.html");
        assert_eq!(file_url(Path::new("/home/me/guide.html")), "file:///home/me/guide.html");
    }

    #[test]
    fn the_rate_grows_with_the_size_and_stays_in_bounds() {
        assert_eq!(bitrate(1920, 1080), 8_294_400);
        assert_eq!(bitrate(320, 240), 1_000_000);
        assert_eq!(bitrate(7680, 4320), 16_000_000);
    }
}
