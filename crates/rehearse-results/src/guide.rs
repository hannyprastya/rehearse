//! `rehearse guide`'s pages: for each flow that passed, its guide in Markdown
//! (`guides/<flow>/<locale>/index.md`) or HTML, and its pictures, numbered in
//! order (`01.png`…), so a guide checked into a docs folder changes only where
//! the screens did. A flow that failed writes no guide.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rehearse_ports::events::{ArtifactKind, FlowStatus, GuideLook, GuideShow};
use rehearse_ports::{Event, Sink};
use rehearse_protocol::Rect;

use crate::storyboard::{Scene, Storyboard, VERSION, esc, inline, plain};

/// Which pages: Markdown, or one HTML page per flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideFormat {
    Markdown,
    Html,
    /// An animated page (`guide.html`) that plays as a video, and its storyboard
    /// (`storyboard.json`), which `rehearse guide` renders into `guide.mp4`.
    Video,
}

#[derive(Debug, Default)]
struct Draft {
    file: String,
    title: String,
    intro: Option<String>,
    locale: String,
    /// How its video looks, as the flow and workspace said.
    look: GuideLook,
    platform: Option<String>,
    steps: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    step: Vec<usize>,
    app: Option<String>,
    words: String,
    picture: Option<String>,
    note: Option<String>,
    rect: Option<Rect>,
    verb: String,
    typed: Option<String>,
    show: GuideShow,
    after: Option<String>,
    new_screen: bool,
    area: Option<Rect>,
}

/// Writes guides as their flows pass. Says what it wrote in `written`.
#[derive(Debug)]
pub struct GuideSink {
    root: PathBuf,
    format: GuideFormat,
    drafts: BTreeMap<usize, Draft>,
    pictures: HashMap<String, Arc<Vec<u8>>>,
    /// The pages written, and the flows that failed, for the run's last lines.
    pub written: Vec<PathBuf>,
}

impl GuideSink {
    pub fn new(root: &Path, format: GuideFormat) -> Self {
        Self {
            root: root.to_path_buf(),
            format,
            drafts: BTreeMap::new(),
            pictures: HashMap::new(),
            written: Vec::new(),
        }
    }

    fn write(&mut self, d: Draft) -> std::io::Result<()> {
        let stem = Path::new(&d.file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dir = self.root.join(stem).join(&d.locale);
        std::fs::create_dir_all(&dir)?;
        // What an earlier, longer guide left goes: only this guide's files stay.
        for e in std::fs::read_dir(&dir)?.flatten() {
            let p = e.path();
            let kinds = ["png", "md", "html", "mp4", "json", "pdf", "m4a", "vtt"];
            let ours = |of: Option<&std::ffi::OsStr>, names: &[&str]| names.iter().any(|n| of == Some(n.as_ref()));
            if ours(p.extension(), &kinds)
                || ours(p.file_stem(), &["logo", "background"])
                || ours(p.file_name(), &["chapters.txt"])
            {
                std::fs::remove_file(p)?;
            }
        }
        if self.format == GuideFormat::Video {
            return self.write_video(&d, &dir);
        }
        let mut shown = Vec::new();
        let mut n = 0;
        for page in &d.steps {
            let file = match page.picture.as_ref().and_then(|p| self.pictures.get(p)) {
                Some(bytes) => {
                    n += 1;
                    let name = format!("{n:02}.png");
                    std::fs::write(dir.join(&name), bytes.as_slice())?;
                    Some(name)
                }
                None => None,
            };
            shown.push(file);
        }
        let (name, text) = match self.format {
            GuideFormat::Markdown => ("index.md", markdown(&d, &shown)),
            GuideFormat::Html | GuideFormat::Video => ("index.html", html(&d, &shown)),
        };
        let page = dir.join(name);
        std::fs::write(&page, text)?;
        self.written.push(page);
        Ok(())
    }
}

impl GuideSink {
    /// `guide.html` (the page, playable), `storyboard.json`, and the pictures:
    /// `01.png` before step 1, `01-after.png` once it has acted.
    fn write_video(&mut self, d: &Draft, dir: &Path) -> std::io::Result<()> {
        let mut steps = Vec::new();
        for (i, page) in d.steps.iter().enumerate() {
            let keep = |from: &Option<String>, name: String| -> std::io::Result<Option<Kept>> {
                match from.as_ref().and_then(|p| self.pictures.get(p)) {
                    Some(bytes) => {
                        std::fs::write(dir.join(&name), bytes.as_slice())?;
                        Ok(Some((name, png_size(bytes))))
                    }
                    None => Ok(None),
                }
            };
            let before = keep(&page.picture, format!("{:02}.png", i + 1))?;
            let after = keep(&page.after, format!("{:02}-after.png", i + 1))?;
            let words = inline(&page.words);
            steps.push(Scene {
                n: i + 1,
                text: plain(&words),
                words,
                app: whose(&d.steps, i).map(esc),
                note: page.note.as_deref().map(esc),
                size: before.as_ref().and_then(|(_, s)| *s),
                before: before.map(|(n, _)| n),
                after: after.map(|(n, _)| n),
                rect: page.rect,
                verb: page.verb.clone(),
                taps: presses(&page.verb),
                // A secret typed shows as dots, as a person would see it.
                typed: page.typed.as_ref().map(|t| if t.contains("***") { "••••".into() } else { t.clone() }),
                new_screen: page.new_screen,
                area: page.area,
                zoom: page.show.zoom,
                hold: page.show.hold,
                callout: page.show.callout.as_deref().map(inline),
                dim: page.show.dim,
                speak: page.show.speak.as_deref().map(|s| plain(&inline(s))),
                recording: page.show.recording.clone(),
                ..Scene::default()
            });
        }
        let mut board = Storyboard {
            version: VERSION.into(),
            file: d.file.clone(),
            title: d.title.clone(),
            intro: d.intro.as_deref().map(inline),
            locale: d.locale.clone(),
            platform: d.platform.clone(),
            steps,
            ..Storyboard::default()
        };
        board.set_look(d.look.clone());
        board.write(dir)?;
        self.written.push(dir.join("guide.html"));
        Ok(())
    }
}

/// A PNG's size, from its header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

/// A picture written beside the guide: its file's name, and its size when known.
type Kept = (String, Option<(u32, u32)>);

/// The steps a pointer presses: they get a press and a ripple.
fn presses(verb: &str) -> bool {
    matches!(verb, "tap" | "doubleTap" | "longPress" | "setText" | "chooseFile" | "paste" | "system")
}

/// "On **manager**:" before a step when the app changes from the step before's.
fn whose(steps: &[Page], i: usize) -> Option<&str> {
    let app = steps[i].app.as_deref()?;
    let before = i.checked_sub(1).and_then(|j| steps[j].app.as_deref());
    (before != Some(app)).then_some(app)
}

fn markdown(d: &Draft, pictures: &[Option<String>]) -> String {
    let mut s = format!("# {}\n\n", d.title);
    if let Some(i) = &d.intro {
        s.push_str(&format!("{i}\n\n"));
    }
    for (i, page) in d.steps.iter().enumerate() {
        let on = whose(&d.steps, i).map(|a| format!("On **{a}**: ")).unwrap_or_default();
        s.push_str(&format!("{}. {on}{}\n", i + 1, page.words));
        if let Some(p) = &pictures[i] {
            s.push_str(&format!("\n   ![Step {}]({p})\n", i + 1));
        }
        if let Some(note) = &page.note {
            s.push_str(&format!("\n   *{note}*\n"));
        }
        s.push('\n');
    }
    s
}

fn html(d: &Draft, pictures: &[Option<String>]) -> String {
    let mut s = format!(
        "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>{}</title><style>\
         body{{font:16px/1.5 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#1d1d1f}}\
         li{{margin:0 0 2rem}}img{{display:block;max-width:100%;max-height:70vh;margin:.75rem 0;border:1px solid #ddd;border-radius:8px}}\
         .note{{color:#666;font-style:italic}}\
         @page{{margin:14mm}}@media print{{body{{margin:0;max-width:none}}li{{break-inside:avoid}}img{{max-height:150mm}}}}\
         </style><h1>{}</h1>",
        esc(&d.locale),
        esc(&d.title),
        esc(&d.title)
    );
    if let Some(i) = &d.intro {
        s.push_str(&format!("<p>{}</p>", inline(i)));
    }
    s.push_str("<ol>");
    for (i, page) in d.steps.iter().enumerate() {
        let on = whose(&d.steps, i).map(|a| format!("On <strong>{}</strong>: ", esc(a))).unwrap_or_default();
        s.push_str(&format!("<li>{on}{}", inline(&page.words)));
        if let Some(p) = &pictures[i] {
            s.push_str(&format!("<img src=\"{}\" alt=\"Step {}\">", esc(p), i + 1));
        }
        if let Some(note) = &page.note {
            s.push_str(&format!("<p class=\"note\">{}</p>", esc(note)));
        }
        s.push_str("</li>");
    }
    s.push_str("</ol></html>\n");
    s
}

impl Sink for GuideSink {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        match e {
            Event::FlowStarted { flow, file, .. } => {
                self.drafts.insert(*flow, Draft { file: file.clone(), ..Draft::default() });
            }
            Event::GuideStarted { flow, title, intro, locale, look } => {
                if let Some(d) = self.drafts.get_mut(flow) {
                    d.title = title.clone();
                    d.intro = intro.clone();
                    d.locale = locale.clone();
                    d.look = (**look).clone();
                }
            }
            Event::AppConnected { flow, platform, .. } => {
                if let Some(d) = self.drafts.get_mut(flow) {
                    d.platform.get_or_insert_with(|| platform.clone());
                }
            }
            Event::Artifact { artifact, .. } if artifact.kind == ArtifactKind::Guide => {
                self.pictures.insert(artifact.path.clone(), artifact.bytes.clone());
            }
            Event::GuideStep { flow, step, app, words, picture, note, rect, verb, typed, show } => {
                if let Some(d) = self.drafts.get_mut(flow) {
                    d.steps.push(Page {
                        step: step.clone(),
                        app: app.clone(),
                        words: words.clone(),
                        picture: picture.clone(),
                        note: note.clone(),
                        rect: *rect,
                        verb: verb.clone(),
                        typed: typed.clone(),
                        show: show.clone(),
                        after: None,
                        new_screen: false,
                        area: None,
                    });
                }
            }
            Event::GuideAfter { flow, step, picture, new_screen, area } => {
                if let Some(p) =
                    self.drafts.get_mut(flow).and_then(|d| d.steps.iter_mut().rev().find(|p| &p.step == step))
                {
                    p.after = Some(picture.clone());
                    (p.new_screen, p.area) = (*new_screen, *area);
                }
            }
            Event::FlowFinished { flow, status, .. } => {
                if let Some(d) = self.drafts.remove(flow) {
                    // Only a flow that passed is a guide a reader can follow; one with no steps for the guide is none.
                    if *status == FlowStatus::Passed && !d.steps.is_empty() && !d.locale.is_empty() {
                        self.write(d)?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rehearse_ports::events::Artifact;

    fn events(status: FlowStatus) -> Vec<Event> {
        let shot = |n: &str| Event::Artifact {
            flow: 1,
            step: Some(vec![1]),
            artifact: Artifact {
                path: format!("01-x/guide/{n}.png"),
                kind: ArtifactKind::Guide,
                bytes: Arc::new(b"png".to_vec()),
            },
        };
        let step = |app: Option<&str>, words: &str, picture: Option<&str>| Event::GuideStep {
            flow: 1,
            step: vec![1],
            app: app.map(String::from),
            words: words.into(),
            picture: picture.map(|p| format!("01-x/guide/{p}.png")),
            note: None,
            rect: None,
            verb: "tap".into(),
            typed: None,
            show: GuideShow::default(),
        };
        vec![
            Event::FlowStarted {
                flow: 1,
                name: "Sign in".into(),
                file: "flows/sign-in.yaml".into(),
                time: "t".into(),
                properties: Default::default(),
                attempt: 1,
            },
            Event::GuideStarted {
                flow: 1,
                title: "Signing in".into(),
                intro: Some("You need your PIN.".into()),
                locale: "en".into(),
                look: Default::default(),
            },
            shot("01"),
            step(Some("manager"), "Tap **Invite someone**.", Some("01")),
            shot("02"),
            step(Some("manager"), "Read the code <b>.", Some("02")),
            step(Some("staff"), "Enter it.", None),
            Event::FlowFinished { flow: 1, status, duration_ms: 1, failure: None },
        ]
    }

    #[test]
    fn a_passing_flow_is_a_guide_with_numbered_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = GuideSink::new(dir.path(), GuideFormat::Markdown);
        std::fs::create_dir_all(dir.path().join("sign-in/en")).unwrap();
        for stale in ["09.png", "background.jpg", "chapters.txt", "guide.m4a", "notes.txt"] {
            std::fs::write(dir.path().join("sign-in/en").join(stale), "stale").unwrap();
        }
        for e in events(FlowStatus::Passed) {
            sink.event(&e).unwrap();
        }
        let page = std::fs::read_to_string(dir.path().join("sign-in/en/index.md")).unwrap();
        assert!(page.starts_with("# Signing in\n\nYou need your PIN.\n\n"), "{page}");
        assert!(page.contains("1. On **manager**: Tap **Invite someone**.\n\n   ![Step 1](01.png)"), "{page}");
        assert!(page.contains("2. Read the code <b>.\n"), "the same app is not said again: {page}");
        assert!(page.contains("3. On **staff**: Enter it.\n"), "{page}");
        assert!(dir.path().join("sign-in/en/02.png").is_file());
        for stale in ["09.png", "background.jpg", "chapters.txt", "guide.m4a"] {
            assert!(!dir.path().join("sign-in/en").join(stale).exists(), "an older guide's {stale} is gone");
        }
        assert!(dir.path().join("sign-in/en/notes.txt").is_file(), "a file of the reader's own is not");
    }

    #[test]
    fn as_html_its_words_escaped() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = GuideSink::new(dir.path(), GuideFormat::Html);
        for e in events(FlowStatus::Passed) {
            sink.event(&e).unwrap();
        }
        let page = std::fs::read_to_string(dir.path().join("sign-in/en/index.html")).unwrap();
        assert!(page.contains("Tap <strong>Invite someone</strong>."), "{page}");
        assert!(page.contains("Read the code &lt;b&gt;."), "{page}");
        assert!(page.contains("<img src=\"01.png\" alt=\"Step 1\">"), "{page}");
        // Printed to a PDF, a step and its picture stay on one page.
        assert!(page.contains("@media print{") && page.contains("li{break-inside:avoid}"), "{page}");
    }

    #[test]
    fn a_pdf_left_by_an_earlier_guide_goes() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("sign-in/en/index.pdf");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "%PDF-").unwrap();
        let mut sink = GuideSink::new(dir.path(), GuideFormat::Markdown);
        for e in events(FlowStatus::Passed) {
            sink.event(&e).unwrap();
        }
        assert!(!old.exists());
    }

    #[test]
    fn a_failing_flow_writes_no_guide() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = GuideSink::new(dir.path(), GuideFormat::Markdown);
        for e in events(FlowStatus::Failed) {
            sink.event(&e).unwrap();
        }
        assert!(!dir.path().join("sign-in").exists());
        assert!(sink.written.is_empty());
    }

    #[test]
    fn as_a_video_a_page_and_its_storyboard() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = GuideSink::new(dir.path(), GuideFormat::Video);
        let png = |w: u32, h: u32| {
            let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            b.extend(w.to_be_bytes());
            b.extend(h.to_be_bytes());
            Arc::new(b)
        };
        let shot = |path: &str| Event::Artifact {
            flow: 1,
            step: Some(vec![1]),
            artifact: Artifact { path: path.into(), kind: ArtifactKind::Guide, bytes: png(1080, 2400) },
        };
        let look =
            serde_json::from_value(serde_json::json!({ "size": "vertical", "titleCard": false, "accent": "#ff0055" }))
                .unwrap();
        for e in [
            Event::FlowStarted {
                flow: 1,
                name: "x".into(),
                file: "flows/sign-in.yaml".into(),
                time: "t".into(),
                properties: Default::default(),
                attempt: 1,
            },
            Event::GuideStarted {
                flow: 1,
                title: "Signing in".into(),
                intro: None,
                locale: "en".into(),
                look: Box::new(look),
            },
            shot("r/guide/01.png"),
            Event::GuideStep {
                flow: 1,
                step: vec![1],
                app: None,
                words: "Enter your PIN </script>.".into(),
                picture: Some("r/guide/01.png".into()),
                note: None,
                rect: Some(rehearse_protocol::Rect { x: 40.0, y: 300.0, width: 1000.0, height: 120.0 }),
                verb: "setText".into(),
                typed: Some("***".into()),
                show: GuideShow {
                    zoom: Some(2.0),
                    hold: Some(1.5),
                    callout: Some("The **4** digits <b>".into()),
                    dim: true,
                    speak: Some("Now, **enter** it.".into()),
                    recording: Some("audio/pin.wav".into()),
                },
            },
            shot("r/guide/01-after.png"),
            Event::GuideAfter {
                flow: 1,
                step: vec![1],
                picture: "r/guide/01-after.png".into(),
                new_screen: true,
                area: None,
            },
            Event::FlowFinished { flow: 1, status: FlowStatus::Passed, duration_ms: 1, failure: None },
        ] {
            sink.event(&e).unwrap();
        }
        let at = dir.path().join("sign-in/en");
        assert!(at.join("01.png").is_file() && at.join("01-after.png").is_file());
        let board: serde_json::Value =
            serde_json::from_slice(&std::fs::read(at.join("storyboard.json")).unwrap()).unwrap();
        assert_eq!((board["width"].as_u64(), board["height"].as_u64()), (Some(1080), Some(1920)), "vertical");
        let step = &board["steps"][0];
        assert_eq!(step["start"].as_f64(), Some(0.0), "no title card");
        assert_eq!(step["typed"], "••••", "a secret types as dots");
        assert_eq!(step["after"], "01-after.png");
        assert_eq!((&step["zoom"], &step["hold"], &step["dim"]), (&2.0.into(), &1.5.into(), &true.into()));
        assert_eq!(step["callout"], "The <strong>4</strong> digits &lt;b&gt;");
        assert_eq!(step["speak"], "Now, enter it.", "words alone for a voice");
        assert_eq!(step["recording"], "audio/pin.wav");
        assert_eq!(step["taps"], true);
        assert_eq!(step["size"], serde_json::json!([1080, 2400]));
        assert!(board["total"].as_f64().unwrap() > step["dur"].as_f64().unwrap(), "the end card after it");
        let page = std::fs::read_to_string(at.join("guide.html")).unwrap();
        assert!(page.contains("\"accent\":\"#ff0055\""), "the look inlined");
        // A step's words are escaped HTML, and the storyboard's `</` would be `<\/`: neither closes the script.
        assert!(
            !page.contains("</script>.") && page.contains("&lt;/script&gt;."),
            "a step's words can't close the script"
        );
        assert!(page.contains("window.__seek") && page.contains("data-composition-id=\"guide\""));
    }
}
