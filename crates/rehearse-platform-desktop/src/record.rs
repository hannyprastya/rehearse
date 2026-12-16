//! A flow's video on a desktop: the app's window, taken as it is drawn
//! (covered or not) several times a second, and encoded into an MP4 here.
//! Windows and macOS.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rehearse_ports::{DeviceError, Recording};
use rehearse_process::Shot;

use crate::lock;

/// Frames a second: enough to follow a flow, cheap enough beside it.
const FPS: u32 = 10;
/// The video's longest side: a larger window is scaled down to it.
const MAX_SIDE: u32 = 1600;

/// The bytes the MP4 is written into, kept by the recording.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The thread taking the frames: the MP4 when it ends.
type Taking = std::thread::JoinHandle<Result<Vec<u8>, String>>;

#[derive(Debug)]
pub(crate) struct DesktopRecording {
    stop: Arc<AtomicBool>,
    task: Mutex<Option<Taking>>,
}

impl DesktopRecording {
    /// Starts recording the window of the newest of `apps` that shows one.
    pub(crate) fn start(apps: Arc<Mutex<Vec<u32>>>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let task = std::thread::spawn(move || record(&apps, &stopping));
        Self { stop, task: Mutex::new(Some(task)) }
    }
}

#[async_trait]
impl Recording for DesktopRecording {
    async fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError> {
        self.stop.store(true, Ordering::SeqCst);
        let Some(task) = lock(&self.task).take() else { return Ok(Vec::new()) };
        let bytes = tokio::task::spawn_blocking(move || task.join())
            .await
            .map_err(|e| DeviceError(e.to_string()))?
            .map_err(|_| DeviceError("the recording stopped with a panic".into()))?
            .map_err(DeviceError)?;
        Ok(vec![bytes])
    }
}

/// Takes frames until told to stop; the MP4's bytes.
fn record(apps: &Mutex<Vec<u32>>, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    let buffer = Buffer::default();
    let mut video: Option<(rehearse_video::Mp4<Buffer>, u32, u32)> = None;
    let mut first: Option<Instant> = None;
    let period = Duration::from_secs(1) / FPS;
    let mut next = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now < next {
            std::thread::sleep(next - now);
        }
        // Behind (a slow picture): the frames missed are skipped, not crowded in.
        next = (next + period).max(Instant::now());
        let pids: Vec<u32> = lock(apps).iter().rev().copied().collect();
        let Some(shot) = pids.into_iter().find_map(|pid| capture(pid).ok()) else {
            continue;
        };
        // Black until the app first draws: the video starts with its first picture.
        if video.is_none() && shot.rgb.iter().all(|&b| b == 0) {
            continue;
        }
        let at = first.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        if video.is_none() {
            let (w, h) = canvas(shot.width, shot.height);
            video = Some((rehearse_video::Mp4::new(buffer.clone(), w, h, FPS)?, w, h));
        }
        if let Some((mp4, w, h)) = video.as_mut() {
            mp4.push(&fit(&shot, *w, *h), at)?;
        }
    }
    let Some((mp4, _, _)) = video else {
        return Err("the app showed no window to record".into());
    };
    mp4.finish()?;
    Ok(std::mem::take(&mut *lock(&buffer.0)))
}

/// The app's window as it is drawn now: through the window manager on Windows, the window
/// server on macOS.
fn capture(pid: u32) -> Result<Shot, String> {
    #[cfg(target_os = "macos")]
    {
        crate::ax::capture_window(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        rehearse_process::capture_window(pid)
    }
}

/// The video's size for a window this size: no side past [`MAX_SIDE`], both even.
pub(crate) fn canvas(width: u32, height: u32) -> (u32, u32) {
    let scale = (f64::from(MAX_SIDE) / f64::from(width.max(height))).min(1.0);
    let even = |v: u32| ((f64::from(v) * scale) as u32 & !1).max(2);
    (even(width), even(height))
}

/// The window's picture in a frame `w` by `h`: scaled to fit, centred, on
/// black (the window can change size during the flow; the video can't).
pub(crate) fn fit(shot: &Shot, w: u32, h: u32) -> Vec<u8> {
    let (sw, sh) = (shot.width as usize, shot.height as usize);
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0u8; w * h * 3];
    if sw == 0 || sh == 0 {
        return out;
    }
    let scale = (w as f64 / sw as f64).min(h as f64 / sh as f64);
    let (dw, dh) = (((sw as f64 * scale).round() as usize).min(w), ((sh as f64 * scale).round() as usize).min(h));
    let (ox, oy) = ((w - dw) / 2, (h - dh) / 2);
    for y in 0..dh {
        let src_y = ((y as f64 / scale) as usize).min(sh - 1);
        for x in 0..dw {
            let src_x = ((x as f64 / scale) as usize).min(sw - 1);
            let s = (src_y * sw + src_x) * 3;
            let d = ((oy + y) * w + ox + x) * 3;
            out[d..d + 3].copy_from_slice(&shot.rgb[s..s + 3]);
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_video_is_even_and_no_larger_than_it_need_be() {
        assert_eq!(canvas(801, 601), (800, 600));
        assert_eq!(canvas(3200, 1800), (1600, 900));
        assert_eq!(canvas(1000, 4000), (400, 1600));
    }

    #[test]
    fn a_window_that_changed_size_is_fitted_and_centred() {
        // A red window 2x1, into a 4x4 frame: scaled to 4x2, a black band above and below.
        let shot = Shot { width: 2, height: 1, rgb: vec![255, 0, 0, 255, 0, 0] };
        let f = fit(&shot, 4, 4);
        let px = |x: usize, y: usize| f[(y * 4 + x) * 3..][..3].to_vec();
        assert_eq!(px(0, 0), [0, 0, 0]);
        assert_eq!(px(0, 1), [255, 0, 0]);
        assert_eq!(px(3, 2), [255, 0, 0]);
        assert_eq!(px(3, 3), [0, 0, 0]);
        // The same size: the picture as it is.
        let same = Shot { width: 2, height: 2, rgb: (0..12).collect() };
        assert_eq!(fit(&same, 2, 2), same.rgb);
    }
}
