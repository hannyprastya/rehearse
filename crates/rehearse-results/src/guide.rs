//! `rehearse guide`'s pages: for each flow that passed, its guide in Markdown
//! (`guides/<flow>/<locale>/index.md`) or HTML, and its pictures, numbered in
//! order (`01.png`…), so a guide checked into a docs folder changes only where
//! the screens did. A flow that failed writes no guide.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rehearse_ports::events::{ArtifactKind, FlowStatus};
use rehearse_ports::{Event, Sink};

/// Which pages: Markdown, or one HTML page per flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideFormat {
    Markdown,
    Html,
}

#[derive(Debug, Default)]
struct Draft {
    file: String,
    title: String,
    intro: Option<String>,
    locale: String,
    steps: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    app: Option<String>,
    words: String,
    picture: Option<String>,
    note: Option<String>,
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
            if p.extension().is_some_and(|x| x == "png" || x == "md" || x == "html") {
                std::fs::remove_file(p)?;
            }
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
            GuideFormat::Html => ("index.html", html(&d, &shown)),
        };
        let page = dir.join(name);
        std::fs::write(&page, text)?;
        self.written.push(page);
        Ok(())
    }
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

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The little Markdown a step's words use: `**bold**` and `*emphasis*`.
fn inline(s: &str) -> String {
    let mut out = String::new();
    let e = esc(s);
    let mut rest = e.as_str();
    let mut bold = false;
    while let Some(i) = rest.find("**") {
        out.push_str(&rest[..i]);
        out.push_str(if bold { "</strong>" } else { "<strong>" });
        bold = !bold;
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    if bold {
        out.push_str("</strong>");
    }
    out
}

fn html(d: &Draft, pictures: &[Option<String>]) -> String {
    let mut s = format!(
        "<!doctype html><html lang=\"{}\"><meta charset=\"utf-8\"><title>{}</title><style>\
         body{{font:16px/1.5 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;color:#1d1d1f}}\
         li{{margin:0 0 2rem}}img{{display:block;max-width:100%;max-height:70vh;margin:.75rem 0;border:1px solid #ddd;border-radius:8px}}\
         .note{{color:#666;font-style:italic}}</style><h1>{}</h1>",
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
            Event::GuideStarted { flow, title, intro, locale } => {
                if let Some(d) = self.drafts.get_mut(flow) {
                    d.title = title.clone();
                    d.intro = intro.clone();
                    d.locale = locale.clone();
                }
            }
            Event::Artifact { artifact, .. } if artifact.kind == ArtifactKind::Guide => {
                self.pictures.insert(artifact.path.clone(), artifact.bytes.clone());
            }
            Event::GuideStep { flow, app, words, picture, note, .. } => {
                if let Some(d) = self.drafts.get_mut(flow) {
                    d.steps.push(Page {
                        app: app.clone(),
                        words: words.clone(),
                        picture: picture.clone(),
                        note: note.clone(),
                    });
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
        };
        vec![
            Event::FlowStarted {
                flow: 1,
                name: "Sign in".into(),
                file: "flows/sign-in.yaml".into(),
                time: "t".into(),
                properties: Default::default(),
            },
            Event::GuideStarted {
                flow: 1,
                title: "Signing in".into(),
                intro: Some("You need your PIN.".into()),
                locale: "en".into(),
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
        std::fs::write(dir.path().join("sign-in/en/09.png"), "stale").unwrap();
        for e in events(FlowStatus::Passed) {
            sink.event(&e).unwrap();
        }
        let page = std::fs::read_to_string(dir.path().join("sign-in/en/index.md")).unwrap();
        assert!(page.starts_with("# Signing in\n\nYou need your PIN.\n\n"), "{page}");
        assert!(page.contains("1. On **manager**: Tap **Invite someone**.\n\n   ![Step 1](01.png)"), "{page}");
        assert!(page.contains("2. Read the code <b>.\n"), "the same app is not said again: {page}");
        assert!(page.contains("3. On **staff**: Enter it.\n"), "{page}");
        assert!(dir.path().join("sign-in/en/02.png").is_file());
        assert!(!dir.path().join("sign-in/en/09.png").exists(), "an older guide's picture is gone");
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
}
