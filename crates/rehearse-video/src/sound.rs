//! A video's sound: speech over music, mixed and encoded in the browser that
//! draws its frames, so nothing more has to be installed for it.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use muxide::api::{AacProfile, AudioCodec, MuxerBuilder};
use serde_json::{Value, json};

use crate::{Render, attach, file_url, with_browser};

/// Samples a second, and channels.
const RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// The page that mixes: `mix(what)` gives the encoded sound's packets.
const MIXER: &str = include_str!("mixer.html");

/// What a video sounds like.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mix {
    /// As long as the video.
    pub seconds: f64,
    /// Played from the start, again when it ends first, lower while something is said, and faded out.
    pub music: Option<Music>,
    pub speech: Vec<Speech>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Music {
    pub file: PathBuf,
    /// 0 to 1.
    pub volume: f64,
}

/// Something said, from `at` on, for `seconds`.
#[derive(Debug, Clone, PartialEq)]
pub struct Speech {
    pub file: PathBuf,
    pub at: f64,
    pub seconds: f64,
}

/// The mixed sound, encoded: AAC, or Opus where the browser has no AAC encoder.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    opus: bool,
    /// Each with its time in seconds, in order.
    packets: Vec<(f64, Vec<u8>)>,
}

impl Sound {
    /// Opus in an MP4 is not played everywhere: QuickTime and older players have none of it.
    pub fn is_opus(&self) -> bool {
        self.opus
    }

    pub(crate) fn codec(&self) -> (AudioCodec, u32, u16) {
        (if self.opus { AudioCodec::Opus } else { AudioCodec::Aac(AacProfile::Lc) }, RATE, CHANNELS)
    }

    pub(crate) fn packets(&self) -> &[(f64, Vec<u8>)] {
        &self.packets
    }

    /// The sound alone, as an M4A.
    pub fn write_m4a(&self, out: &Path) -> Result<(), String> {
        let file = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let (codec, rate, channels) = self.codec();
        let mut muxer = MuxerBuilder::new(std::io::BufWriter::new(file))
            .audio(codec, rate, channels)
            .build()
            .map_err(|e| format!("{e:?}"))?;
        for (at, packet) in &self.packets {
            muxer.write_audio(*at, packet).map_err(|e| format!("{e:?}"))?;
        }
        muxer.finish().map_err(|e| format!("{e:?}"))
    }
}

/// Mixes and encodes a video's sound with the browser at `browser`.
pub async fn mix(browser: &Path, what: &Mix) -> Result<Sound, String> {
    let url = |p: &Path| {
        if !p.is_file() {
            return Err(format!("{}: no such file", p.display()));
        }
        Ok::<_, String>(file_url(p))
    };
    let speech = what
        .speech
        .iter()
        .map(|s| Ok(json!({ "url": url(&s.file)?, "at": s.at, "seconds": s.seconds })))
        .collect::<Result<Vec<Value>, String>>()?;
    let music = match &what.music {
        Some(m) => json!({ "url": url(&m.file)?, "volume": m.volume, "name": m.file.display().to_string() }),
        None => Value::Null,
    };
    let what = json!({ "seconds": what.seconds, "rate": RATE, "channels": CHANNELS, "music": music, "speech": speech });
    // A page from a file may read files; one of its own, as the guide's folder may be anyone's to look in.
    let page = std::env::temp_dir().join(format!(
        "rehearse-mixer-{}-{}.html",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    ));
    std::fs::write(&page, MIXER).map_err(|e| format!("{}: {e}", page.display()))?;
    let r = Render { width: 320, height: 240, fps: 1, seconds: 0.0 };
    let at = page.clone();
    let mixed = with_browser(browser, r, move |devtools| async move {
        let mut p = attach(&devtools).await?;
        p.call("Page.navigate", json!({ "url": file_url(&at) })).await?;
        let deadline = tokio::time::Instant::now() + crate::LIMIT;
        while p.eval("typeof window.mix").await != Ok(Value::String("function".into())) {
            if tokio::time::Instant::now() > deadline {
                return Err("the browser did not get ready to mix the sound".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        p.eval(&format!("window.mix({what})")).await
    })
    .await;
    let _ = std::fs::remove_file(&page);
    // The browser's words without its stack.
    let first =
        |e: String| e.lines().next().unwrap_or_default().trim_start_matches("the page failed: Error: ").to_string();
    let mixed = mixed.map_err(first)?;
    let packets = mixed["packets"].as_array().ok_or("the browser encoded no sound")?;
    let packets = packets
        .iter()
        .map(|p| {
            let bytes = base64::engine::general_purpose::STANDARD.decode(p[1].as_str()?).ok()?;
            Some((p[0].as_f64()?.max(0.0), bytes))
        })
        .collect::<Option<Vec<_>>>()
        .filter(|p| !p.is_empty())
        .ok_or("the browser encoded no sound")?;
    Ok(Sound { opus: mixed["codec"] == "opus", packets })
}
