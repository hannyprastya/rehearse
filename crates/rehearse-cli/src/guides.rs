//! What a guide run makes once its flows are done, for `rehearse guide` and
//! Studio alike: the video rendered from a video guide's page, the PDF printed
//! from an HTML one.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rehearse_results::GuideFormat;

/// The kinds of guide there are, as `--format` names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    Html,
    /// An animated page, and `guide.mp4` rendered from it.
    Video,
    /// The HTML page, and `index.pdf` printed from it.
    Pdf,
}

impl Kind {
    pub fn parse(format: &str) -> Result<Kind, String> {
        Ok(match format {
            "md" | "markdown" => Kind::Markdown,
            "html" => Kind::Html,
            "video" => Kind::Video,
            "pdf" => Kind::Pdf,
            other => return Err(format!("--format {other}: md, html, video or pdf")),
        })
    }

    /// The pages written while the flows run.
    pub fn pages(self) -> GuideFormat {
        match self {
            Kind::Markdown => GuideFormat::Markdown,
            Kind::Html | Kind::Pdf => GuideFormat::Html,
            Kind::Video => GuideFormat::Video,
        }
    }
}

/// A line of what was made, and whether it tells of something that went wrong.
pub type Say<'a> = &'a mut (dyn FnMut(String, bool) + Send);

/// The guides written under `root` since `started`, each said, with the video or PDF
/// their kind asks for made beside them. Gives every file made, pages first.
pub async fn finish(root: &Path, started: SystemTime, kind: Kind, say: Say<'_>) -> Vec<PathBuf> {
    let mut pages: Vec<PathBuf> = walk_pages(root)
        .into_iter()
        .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t >= started))
        .collect();
    pages.sort();
    let mut made = Vec::new();
    for p in pages {
        say(format!("Guide: {}", p.display()), false);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        made.push(p.clone());
        let extra = match (kind, name.as_str()) {
            (Kind::Video, "guide.html") => render_video(&p, say).await,
            (Kind::Pdf, "index.html") => print_pdf(&p, &p.with_extension("pdf"), say).await,
            _ => None,
        };
        made.extend(extra);
    }
    made
}

/// The guide pages under a folder.
fn walk_pages(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            if let Ok(d) = std::fs::read_dir(&p) {
                stack.extend(d.flatten().map(|e| e.path()));
            }
        } else if p.file_name().is_some_and(|n| n == "index.md" || n == "index.html" || n == "guide.html") {
            out.push(p);
        }
    }
    out
}

/// Renders a video guide's page to `guide.mp4` beside it, in this machine's
/// Chrome or Edge, at the size and length its storyboard gives.
async fn render_video(page: &Path, say: Say<'_>) -> Option<PathBuf> {
    let dir = page.parent()?;
    let board: serde_json::Value = match std::fs::read(dir.join("storyboard.json")).map(|b| serde_json::from_slice(&b))
    {
        Ok(Ok(v)) => v,
        _ => {
            say(format!("no storyboard beside {}: no video", page.display()), true);
            return None;
        }
    };
    let Some(browser) = rehearse_platform_desktop::web::find_browser() else {
        say(
            format!(
                "no Chrome, Edge or Chromium here to render the video: {} plays in a browser as it is",
                page.display()
            ),
            true,
        );
        return None;
    };
    let num = |k: &str, d: f64| board.get(k).and_then(serde_json::Value::as_f64).unwrap_or(d);
    let r = rehearse_video::Render {
        width: num("width", 1920.0) as u32,
        height: num("height", 1080.0) as u32,
        fps: num("fps", 30.0) as u32,
        seconds: num("total", 1.0),
    };
    let out = dir.join("guide.mp4");
    let started = std::time::Instant::now();
    say(format!("rendering {} ({:.0}s at {}x{})", out.display(), r.seconds, r.width, r.height), false);
    match rehearse_video::render(&browser, page, &out, r).await {
        Ok(done) => {
            say(
                format!(
                    "Video: {} ({} frames, {:.1} MB, rendered in {:.0}s)",
                    out.display(),
                    done.frames,
                    done.bytes as f64 / 1_048_576.0,
                    started.elapsed().as_secs_f64()
                ),
                false,
            );
            Some(out)
        }
        Err(e) => {
            say(format!("the video could not be rendered: {e}"), true);
            None
        }
    }
}

/// Prints a page to a PDF, in this machine's Chrome or Edge.
pub async fn print_pdf(page: &Path, out: &Path, say: Say<'_>) -> Option<PathBuf> {
    let Some(browser) = rehearse_platform_desktop::web::find_browser() else {
        say(format!("no Chrome, Edge or Chromium here to print a PDF: {} opens in a browser", page.display()), true);
        return None;
    };
    match rehearse_video::pdf(&browser, page, out).await {
        Ok(bytes) => {
            say(format!("PDF: {} ({:.1} MB)", out.display(), bytes as f64 / 1_048_576.0), false);
            Some(out.to_path_buf())
        }
        Err(e) => {
            say(format!("{} could not be printed: {e}", page.display()), true);
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn each_format_and_its_pages() {
        assert_eq!(Kind::parse("markdown").unwrap().pages(), GuideFormat::Markdown);
        assert_eq!(Kind::parse("pdf").unwrap().pages(), GuideFormat::Html);
        assert_eq!(Kind::parse("video").unwrap().pages(), GuideFormat::Video);
        assert!(Kind::parse("docx").unwrap_err().contains("md, html, video or pdf"));
    }

    #[tokio::test]
    async fn only_the_pages_written_since_are_said() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("login/en/index.md");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "old").unwrap();
        std::fs::write(dir.path().join("login/en/01.png"), "").unwrap();
        let started = SystemTime::now() + std::time::Duration::from_secs(1);
        let mut said = Vec::new();
        let made = finish(dir.path(), started, Kind::Markdown, &mut |s, _| said.push(s)).await;
        assert!(made.is_empty() && said.is_empty(), "{said:?}");
        let made = finish(dir.path(), SystemTime::UNIX_EPOCH, Kind::Markdown, &mut |s, _| said.push(s)).await;
        assert_eq!(made, vec![old]);
        assert_eq!(said.len(), 1);
    }
}
