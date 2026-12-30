//! A video guide's storyboard: every scene with its words, pictures and
//! timing, as `storyboard.json` holds it, and the page (`guide.html`) that
//! draws it. The page is made of an engine, which draws any moment of the
//! storyboard, and a style, which says what it looks like: one of
//! Rehearse's, or a folder of the project's own.
//!
//! The storyboard is a file people and other pages read: fields are added to
//! `rehearse-storyboard/1`, and not taken away.

use std::path::{Path, PathBuf};

use rehearse_ports::events::{GuideLook, GuideShow};
use rehearse_protocol::Rect;
use serde::{Deserialize, Serialize};

use crate::busy::busy;

pub const VERSION: &str = "rehearse-storyboard/1";

const PAGE: &str = include_str!("video/page.html");
const ENGINE: &str = include_str!("video/engine.js");
const BASE: &str = include_str!("video/base.css");
const GUIDE: &str = include_str!("video/guide.css");
const PROMO: &str = include_str!("video/promo.css");
const CAPTIONS: &str = include_str!("video/captions.css");

/// The folder beside the page that holds a copy of the project's own style.
const OWN_STYLE: &str = "style";

/// How long a title card holds at least, and at most; and an end card.
const TITLE_CARD: (f64, f64) = (2.2, 4.5);
const END_CARD: f64 = 2.0;
/// The camera and the pointer on their way to the element.
const ARRIVE: f64 = 0.9;
/// From the press to what it does.
const PRESS: f64 = 0.25;
/// The screen after, coming in.
const CHANGE: f64 = 0.36;
/// The screen after, looked at.
const SEE: f64 = 0.8;
/// A voice starts this long into its scene, and is done this long before its end.
const SPEAK: (f64, f64) = (0.3, 0.5);

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storyboard {
    pub version: String,
    /// The flow it was made from, whose `guide:` says how it looks.
    #[serde(default)]
    pub file: String,
    pub title: String,
    /// HTML, as every `words` here is.
    #[serde(default)]
    pub intro: Option<String>,
    /// The language it is in.
    pub locale: String,
    /// The platform the flow ran on: `windows`, `android`…
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub look: GuideLook,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// The end card's words.
    #[serde(default)]
    pub done: String,
    /// Seconds: how long the title card holds (0: none), the end card, and the whole.
    pub title_card: f64,
    pub end_card: f64,
    pub total: f64,
    /// The sound's file beside the page, with a voice or music.
    #[serde(default)]
    pub audio: Option<String>,
    /// The title card's words, spoken.
    #[serde(default)]
    pub title_speech: Option<Speech>,
    pub steps: Vec<Scene>,
}

/// When a voice says a scene's words, in seconds from the scene's start, and how long it takes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Speech {
    pub at: f64,
    pub seconds: f64,
}

impl Speech {
    fn end(self) -> f64 {
        self.at + self.seconds
    }
}

/// A step of the guide. Its times are in seconds: `start` from the video's, the others from its own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub n: usize,
    /// Its place in the flow: `[3]` is the flow's third step, `[3, 2]` the second inside that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step: Vec<usize>,
    /// HTML.
    pub words: String,
    /// The same words with no marks.
    #[serde(default)]
    pub text: String,
    /// Whose app it is on, where that changes.
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// The screen's pictures, before the step and once it has acted.
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
    /// The pictures' width and height.
    #[serde(default)]
    pub size: Option<(u32, u32)>,
    /// What the step touches, in the picture's pixels.
    #[serde(default)]
    pub rect: Option<Rect>,
    #[serde(default)]
    pub verb: String,
    /// It is pressed: the pointer does so, at `act`.
    #[serde(default)]
    pub taps: bool,
    #[serde(default)]
    pub typed: Option<String>,
    /// The step led to another screen; else it changed a part of this one: `area`, in the picture's pixels.
    #[serde(default)]
    pub new_screen: bool,
    #[serde(default)]
    pub area: Option<Rect>,
    /// How close it looks at `rect`, 1 (the whole screen) to 3; as the style does by itself when none.
    #[serde(default)]
    pub zoom: Option<f64>,
    /// How long the screen after stays; a second or less when none.
    #[serde(default)]
    pub hold: Option<f64>,
    /// HTML, beside `rect`.
    #[serde(default)]
    pub callout: Option<String>,
    /// With a callout: how much there is to see in each part of `before`, a string for each row of
    /// them, a digit for each part. 0 is empty, 9 as full as text.
    #[serde(default)]
    pub busy: Option<Vec<String>>,
    /// All but `rect` darkened.
    #[serde(default)]
    pub dim: bool,
    /// What is heard in place of `text`; nothing, when empty.
    #[serde(default)]
    pub speak: Option<String>,
    /// A recording that says it: a file of the workspace's.
    #[serde(default)]
    pub recording: Option<String>,
    #[serde(default)]
    pub speech: Option<Speech>,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub dur: f64,
    /// When what it touches is pointed out: outlined, with its callout.
    #[serde(default)]
    pub focus: f64,
    /// When the step acts.
    #[serde(default)]
    pub act: f64,
    /// When what it types starts and ends being typed.
    #[serde(default)]
    pub typing: Option<(f64, f64)>,
    /// When the screen after starts to show.
    #[serde(default)]
    pub change: Option<f64>,
}

/// A recording of one's own, played in place of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// As the YAML names it.
    pub file: String,
    /// What it says, and whether the YAML says so; else it is what the guide shows.
    pub says: String,
    pub told: bool,
}

impl Storyboard {
    /// Takes a look, and times every scene for it.
    pub fn set_look(&mut self, look: GuideLook) {
        (self.width, self.height) = look.pixels();
        self.fps = look.fps.unwrap_or(30);
        let english = self.locale.split(['-', '_']).next() == Some("en");
        self.done = match &look.done {
            Some(words) => words.in_language(&self.locale).to_string(),
            None if english => "Done".into(),
            // No words of ours in a language we have none in: the tick alone.
            None => String::new(),
        };
        self.look = look;
        self.time();
    }

    /// What is heard, by a voice or in a recording: the title card's words, then each step's. None
    /// where nothing is.
    pub fn lines(&self) -> Vec<Option<String>> {
        let title = (self.title_card > 0.0).then(|| {
            if let Some(words) = self.look.speak.as_ref().and_then(|s| s.words_in(&self.locale)) {
                return plain(&inline(words));
            }
            let end = if self.title.ends_with(['.', '?', '!']) { "" } else { "." };
            let intro = self.intro.as_deref().map(plain).unwrap_or_default();
            format!("{}{end} {intro}", self.title)
        });
        let steps = self.steps.iter().map(|s| s.speak.clone().unwrap_or_else(|| s.text.clone()));
        std::iter::once(title).chain(steps.map(Some)).map(|l| l.as_deref().and_then(spoken)).collect()
    }

    /// The recordings that say some of [`Self::lines`], each in its line's place.
    pub fn recordings(&self) -> Vec<Option<Recorded>> {
        let speak = self.look.speak.as_ref().filter(|_| self.title_card > 0.0);
        let title = speak.and_then(|s| Some((s.recording(&self.locale)?, s.words_in(&self.locale).is_some())));
        let steps = self.steps.iter().map(|s| Some((s.recording.as_deref()?, s.speak.is_some())));
        let recorded = std::iter::once(title).chain(steps).zip(self.lines());
        recorded
            .map(|(r, says)| r.map(|(file, told)| Recorded { file: file.into(), says: says.unwrap_or_default(), told }))
            .collect()
    }

    /// Takes how long each of [`Self::lines`] takes to say, and times the scenes by it. With none, no voice.
    pub fn set_speech(&mut self, seconds: &[Option<f64>]) {
        let speech = |i: usize| seconds.get(i).copied().flatten().map(|s| Speech { at: SPEAK.0, seconds: ms(s) });
        self.title_speech = speech(0);
        for (i, s) in self.steps.iter_mut().enumerate() {
            s.speech = speech(i + 1);
        }
        self.time();
    }

    /// When each of [`Self::lines`] starts in the video, for those that are spoken.
    pub fn speech_starts(&self) -> Vec<Option<f64>> {
        let steps = self.steps.iter().map(|s| s.speech.map(|v| ms(s.start + v.at)));
        std::iter::once(self.title_speech.map(|v| v.at)).chain(steps).collect()
    }

    /// The words as subtitles (WebVTT): with a voice as it says them, else as they are shown.
    fn subtitles(&self) -> String {
        let at = |t: f64| {
            let ms = (t * 1000.0).round() as u64;
            format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
        };
        let said = self.lines();
        let title = self.title_speech.map(|v| (v.at, v.end(), said.first().cloned().flatten()));
        let steps = self.steps.iter().enumerate().map(|(i, s)| match s.speech {
            Some(v) => (s.start + v.at, s.start + v.end(), said.get(i + 1).cloned().flatten()),
            None => (s.start, s.start + s.dur, Some(s.text.clone())),
        });
        let mut out = String::from("WEBVTT\n");
        for (from, to, words) in title.into_iter().chain(steps) {
            let words = words.unwrap_or_default();
            let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
            if !line.is_empty() {
                let line = line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                out.push_str(&format!("\n{} --> {}\n{line}\n", at(from), at(to)));
            }
        }
        out
    }

    /// The title card and each step: when it starts, and its words in a line.
    pub fn chapters(&self) -> Vec<(f64, String)> {
        let title = (self.title_card > 0.0).then_some((0.0, &self.title));
        let steps = self.steps.iter().map(|s| (s.start, &s.text));
        let line = |words: &str| words.split_whitespace().collect::<Vec<_>>().join(" ");
        title.into_iter().chain(steps).map(|(t, words)| (t, line(words))).collect()
    }

    /// [`Self::chapters`] as video sites take them, a line each.
    fn chapter_lines(&self) -> String {
        let at = |t: f64| match t as u64 {
            s if s >= 3600 => format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
            s => format!("{}:{:02}", s / 60, s % 60),
        };
        self.chapters().into_iter().map(|(t, words)| format!("{} {words}\n", at(t))).collect()
    }

    /// Times every scene: each long enough to read, to follow, to see what it did, and to say its words.
    pub fn time(&mut self) {
        let chars = |s: &str| s.chars().count() as f64;
        self.title_card = if self.look.title_card == Some(false) {
            0.0
        } else {
            let read = chars(&self.title) + self.intro.as_deref().map_or(0.0, |i| chars(&plain(i)));
            let spoken = self.title_speech.map_or(0.0, |v| v.end() + SPEAK.1);
            ms((1.2 + read * 0.035).clamp(TITLE_CARD.0, TITLE_CARD.1).max(spoken))
        };
        self.end_card = if self.look.end_card == Some(false) { 0.6 } else { END_CARD };
        let mut t = self.title_card;
        for s in &mut self.steps {
            s.start = t;
            s.time(self.look.pace);
            t = ms(t + s.dur);
        }
        self.total = ms(t + self.end_card);
    }

    /// Writes `storyboard.json` and `guide.html` into `dir`, with the files the look names copied
    /// beside them. The look given to [`Self::set_look`] names those files whole.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        self.write_with(dir, dir)
    }

    /// As [`Self::write`], for a guide whose pictures stay in `pictures`.
    pub fn write_with(&self, dir: &Path, pictures: &Path) -> std::io::Result<()> {
        let mut board = self.clone();
        let beside = |from: &str, name: &str| -> std::io::Result<String> {
            let from = Path::new(from);
            let name = format!("{name}.{}", from.extension().and_then(|e| e.to_str()).unwrap_or("png"));
            let to = dir.join(&name);
            if !same_file(from, &to) {
                copy_file(from, &to)?;
            }
            Ok(name)
        };
        // What it sounds like is in its sound's file, and is chosen anew each time it is drawn.
        (board.look.music, board.look.voice, board.look.speak) = (None, None, None);
        if let Some(logo) = &self.look.logo {
            board.look.logo = Some(beside(logo, "logo")?);
        }
        if let Some(b) = self.look.background.as_ref().filter(|b| !b.starts_with('#')) {
            board.look.background = Some(beside(b, "background")?);
        }
        for s in &mut board.steps {
            let picture = s.callout.as_ref().and(s.before.as_ref()).and_then(|p| std::fs::read(pictures.join(p)).ok());
            s.busy = picture.and_then(|p| busy(&p));
        }
        let mut page = PAGE.to_string();
        let mut style = format!("<style>\n{BASE}\n{GUIDE}\n{CAPTIONS}</style>");
        match self.look.own_style().map(Path::new) {
            Some(own) => {
                if !own.join("style.css").is_file() && !own.join("page.html").is_file() {
                    return Err(std::io::Error::other(format!(
                        "guide: the style's folder {} has no style.css (nor a page.html)",
                        own.display()
                    )));
                }
                if !same_file(own, &dir.join(OWN_STYLE)) {
                    copy_folder(own, &dir.join(OWN_STYLE), &mut Vec::new())?;
                }
                if own.join("style.css").is_file() {
                    // Linked, not inlined: the fonts and pictures it names are beside it.
                    style.push_str(&format!("\n<link rel=\"stylesheet\" href=\"{OWN_STYLE}/style.css\">"));
                }
                if own.join("page.html").is_file() {
                    page = std::fs::read_to_string(own.join("page.html"))?;
                }
                board.look.style = Some(OWN_STYLE.into());
            }
            None if self.look.style.as_deref() == Some("promo") => {
                style = format!("<style>\n{BASE}\n{PROMO}\n{CAPTIONS}</style>");
            }
            None => {}
        }
        std::fs::write(dir.join("storyboard.json"), serde_json::to_vec_pretty(&board)?)?;
        std::fs::write(dir.join("guide.vtt"), self.subtitles())?;
        std::fs::write(dir.join("chapters.txt"), self.chapter_lines())?;
        // Inlined, so the page needs nothing beside it but its pictures; `</` can't close the script.
        let json = serde_json::to_string(&board)?.replace("</", "<\\/");
        let page = fill(
            &page,
            &[
                ("STORYBOARD", &json),
                ("TITLE", &esc(&self.title)),
                ("LANG", &esc(&self.locale)),
                ("STYLE", &style),
                ("ENGINE", ENGINE),
            ],
        );
        std::fs::write(dir.join("guide.html"), page)
    }

    /// Reads the storyboard in a guide's folder, the files its look names being those beside it.
    pub fn read(dir: &Path) -> Result<Storyboard, String> {
        let file = dir.join("storyboard.json");
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        if v.get("version").and_then(serde_json::Value::as_str) != Some(VERSION) {
            return Err(format!(
                "{} is not one this Rehearse can draw ({VERSION}): run the flow's guide again",
                file.display()
            ));
        }
        let mut board: Storyboard = serde_json::from_value(v).map_err(|e| format!("{}: {e}", file.display()))?;
        board.look = board.look.from_folder(dir);
        Ok(board)
    }
}

/// A line's words for a voice: what stands for a secret left out, and nothing when there is nothing to say.
fn spoken(words: &str) -> Option<String> {
    let mut line = String::new();
    for word in words.replace(['•', '*'], "").split_whitespace() {
        if !word.starts_with([',', '.', ';', ':', '!', '?']) {
            line.push(' ');
        } else if line.ends_with([',', ';', ':']) {
            // `PIN, •••.` is `PIN.`
            line.pop();
        }
        line.push_str(word);
    }
    let line = line.trim().to_string();
    line.chars().any(char::is_alphanumeric).then_some(line)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl Scene {
    /// Takes what the step's `show:` says.
    pub fn set_show(&mut self, show: &GuideShow) {
        self.zoom = show.zoom;
        self.hold = show.hold;
        self.callout = show.callout.as_deref().map(inline);
        self.dim = show.dim;
        self.speak = show.speak.as_deref().map(|s| plain(&inline(s)));
        self.recording = show.recording.clone();
    }

    /// Each part takes the time it needs, and no more for a scene that is longer.
    fn time(&mut self, pace: Option<f64>) {
        let read = 0.6 + self.text.chars().count() as f64 * 0.04;
        let arrive = if self.rect.is_some() { ARRIVE } else { 0.4 };
        self.act = (read * 0.6).min(2.2).max(arrive);
        if let Some(v) = self.speech {
            // Heard what to do before it is done.
            self.act = self.act.max(v.at + v.seconds * 0.6);
        }
        self.focus = (self.act - 0.45).max(0.0);
        if let Some(callout) = &self.callout {
            // The step's words, then the callout's, then it acts.
            self.focus = self.act;
            self.act += 0.6 + plain(callout).chars().count() as f64 * 0.04;
        }
        let mut then = self.act + PRESS;
        self.typing = self.typed.as_ref().map(|t| {
            let long = (t.chars().count() as f64 * 0.055).clamp(0.4, 1.7);
            (then, then + long)
        });
        if let Some((_, end)) = self.typing {
            then = end + 0.1;
        }
        self.change = self.after.as_ref().map(|_| then);
        let shown = if self.after.is_some() { then + CHANGE } else { then };
        self.dur = (shown + self.hold.unwrap_or(SEE)).max(read + 0.3);
        if let Some(pace) = pace {
            // Shorter than its parts need: all of them quicker, the last still seen.
            let quick = ((pace - 0.4).max(0.3) / shown).min(1.0);
            self.act *= quick;
            self.focus *= quick;
            self.typing = self.typing.map(|(a, b)| (a * quick, b * quick));
            self.change = self.change.map(|c| c * quick);
            // Its own `hold` is asked for: it holds beside any pace.
            self.dur = pace.max(shown * quick + self.hold.unwrap_or_default());
        }
        // Whatever else, what is said is said to its end.
        self.dur = self.dur.max(self.speech.map_or(0.0, |v| v.end() + SPEAK.1));
        (self.focus, self.act, self.dur) = (ms(self.focus), ms(self.act), ms(self.dur));
        self.typing = self.typing.map(|(a, b)| (ms(a), ms(b)));
        self.change = self.change.map(ms);
    }
}

/// To the millisecond: what a storyboard's file says, and no digit beyond.
fn ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// The placeholders of a page, `__NAME__`, each put in once and nothing in what is put in looked at again.
fn fill(page: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(page.len() + values.iter().map(|(_, v)| v.len()).sum::<usize>());
    let mut rest = page;
    while let Some(i) = rest.find("__") {
        let here = &rest[i + 2..];
        let known = values.iter().find(|(n, _)| here.strip_prefix(n).is_some_and(|r| r.starts_with("__")));
        match known {
            Some((name, value)) => {
                out.push_str(&rest[..i]);
                out.push_str(value);
                rest = &here[name.len() + 2..];
            }
            None => {
                out.push_str(&rest[..i + 2]);
                rest = here;
            }
        }
    }
    out.push_str(rest);
    out
}

fn missing(file: &Path, e: &std::io::Error) -> std::io::Error {
    std::io::Error::new(e.kind(), format!("guide: {}: {e}", file.display()))
}

/// A file's bytes put in another, and not its permissions: a read-only one's copy is written again.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::write(to, std::fs::read(from).map_err(|e| missing(from, &e))?)
}

/// A folder's files put in another, over those of the same names, a link's as what it leads to.
/// `within` are the folders this one is in, for a link may lead back to one of them.
fn copy_folder(from: &Path, to: &Path, within: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let real = from.canonicalize().map_err(|e| missing(from, &e))?;
    if within.contains(&real) {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    if to.canonicalize()?.starts_with(&real) {
        return Err(std::io::Error::other(format!(
            "guide: the style's folder {} has the guide itself in it, and would be copied into itself",
            from.display()
        )));
    }
    within.push(real);
    for e in std::fs::read_dir(from).map_err(|e| missing(from, &e))?.flatten() {
        let at = to.join(e.file_name());
        // A link that leads nowhere is no file of the style's.
        let Ok(kind) = std::fs::metadata(e.path()) else { continue };
        if kind.is_dir() {
            copy_folder(&e.path(), &at, within)?;
        } else if kind.is_file() {
            copy_file(&e.path(), &at)?;
        }
    }
    within.pop();
    Ok(())
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The little Markdown a step's words use: `**bold**`.
pub(crate) fn inline(s: &str) -> String {
    let mut out = String::new();
    let e = esc(s);
    let mut rest = e.as_str();
    let mut bold = false;
    while let Some(i) = rest.find('*') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let stars = rest.len() - rest.trim_start_matches('*').len();
        rest = &rest[stars..];
        // A secret's mask is three, and no Markdown: dots, as a person would see it. Those over are
        // the bold's around it, which starts before the mask or, once it has started, ends after it.
        let (masks, marks) = match (stars, stars % 3) {
            (1, _) => {
                out.push('*');
                continue;
            }
            (_, 0) => (stars / 3, 0),
            (_, 1) => (stars / 3 - 1, 2),
            _ => (stars / 3, 1),
        };
        let masks = "•••".repeat(masks);
        match (marks, bold) {
            (0, _) => out.push_str(&masks),
            (1, true) => out.push_str(&format!("{masks}</strong>")),
            (1, false) => out.push_str(&format!("<strong>{masks}")),
            (_, true) => out.push_str(&format!("</strong>{masks}<strong>")),
            (_, false) => out.push_str(&format!("<strong>{masks}</strong>")),
        }
        bold ^= marks == 1;
    }
    out.push_str(rest);
    if bold {
        out.push_str("</strong>");
    }
    out
}

/// The words of [`inline`]'s HTML, with no marks.
pub(crate) fn plain(html: &str) -> String {
    let words = html.replace("<strong>", "").replace("</strong>", "");
    words.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn scene(words: &str) -> Scene {
        Scene {
            words: inline(words),
            text: plain(&inline(words)),
            rect: Some(Rect { x: 0.0, y: 0.0, width: 10.0, height: 10.0 }),
            after: Some("01-after.png".into()),
            taps: true,
            ..Scene::default()
        }
    }

    fn board(steps: Vec<Scene>, look: serde_json::Value) -> Storyboard {
        let mut b = Storyboard {
            version: VERSION.into(),
            file: "flows/a.yaml".into(),
            title: "Signing in".into(),
            locale: "de-DE".into(),
            steps,
            ..Storyboard::default()
        };
        b.set_look(serde_json::from_value(look).unwrap());
        b
    }

    #[test]
    fn a_longer_caption_holds_longer_and_moves_no_slower() {
        let b = board(
            vec![scene("Tap **Pay**."), scene("Offline, sell as usual: the till says how many sales wait to be sent.")],
            serde_json::json!({}),
        );
        let (short, long) = (&b.steps[0], &b.steps[1]);
        assert_eq!(short.act, ARRIVE, "as soon as the pointer is there");
        assert!(long.dur > short.dur && long.act > short.act, "time to read before it happens");
        let press = |s: &Scene| ms(s.change.unwrap() - s.act);
        assert_eq!(press(long), press(short), "the same press");
        assert_eq!(long.start, ms(short.start + short.dur));
        assert_eq!(b.total, ms(long.start + long.dur + b.end_card));
    }

    #[test]
    fn a_short_step_is_over_in_two_and_a_half_seconds() {
        let long = "Tap each product the customer buys, such as Coffee beans 250 g.";
        let b = board(vec![scene("Tap **Pay**."), scene(long)], serde_json::json!({}));
        assert!(b.steps[0].dur <= 2.5, "{}", b.steps[0].dur);
        // No quicker than people read: 25 characters a second.
        assert!(b.steps[1].dur >= long.chars().count() as f64 / 25.0, "{}", b.steps[1].dur);
        assert!(b.title_card <= 4.5);
    }

    #[test]
    fn what_is_typed_is_typed_before_the_screen_changes() {
        let b = board(vec![Scene { typed: Some("1234".into()), ..scene("Enter your PIN.") }], serde_json::json!({}));
        let s = &b.steps[0];
        let (from, to) = s.typing.unwrap();
        assert!(s.act < from && from < to && to < s.change.unwrap() && s.change.unwrap() + CHANGE < s.dur);
    }

    #[test]
    fn a_callout_is_read_before_the_step_acts_and_a_hold_keeps_the_screen_after() {
        let b = board(
            vec![
                scene("Tap **Pay**."),
                Scene { callout: Some(inline("Takes **card** or cash")), ..scene("Tap **Pay**.") },
                Scene { hold: Some(4.0), ..scene("Tap **Pay**.") },
            ],
            serde_json::json!({}),
        );
        let [plain, callout, held] = &b.steps[..] else { panic!() };
        assert!(plain.focus < plain.act && plain.focus > 0.0);
        assert!(callout.act - callout.focus > 1.2, "19 letters: {} to {}", callout.focus, callout.act);
        assert!(callout.focus >= plain.focus, "once the pointer is there");
        assert_eq!(ms(held.dur - held.change.unwrap()), ms(CHANGE + 4.0));
        let b = board(vec![Scene { hold: Some(4.0), ..scene("Tap it.") }], serde_json::json!({ "pace": 2.0 }));
        assert!(b.steps[0].dur > 5.0, "asked for on the step, whatever the pace: {}", b.steps[0].dur);
    }

    #[test]
    fn a_voice_is_never_cut_and_what_it_says_is_done_as_it_says_it() {
        let mut b = board(
            vec![
                scene("Enter your PIN, ***."),
                Scene { speak: Some("Now pay.".into()), ..scene("Tap **Pay**.") },
                Scene { speak: Some(String::new()), ..scene("Tap OK.") },
                scene("***"),
            ],
            serde_json::json!({ "pace": 2.0 }),
        );
        b.intro = Some(inline("You need a **PIN**."));
        let lines = b.lines();
        let says: Vec<Option<&str>> = lines.iter().map(Option::as_deref).collect();
        assert_eq!(
            says,
            [Some("Signing in. You need a PIN."), Some("Enter your PIN."), Some("Now pay."), None, None],
            "a secret's dots are not read out, and a line with nothing else is none"
        );
        b.set_speech(&[Some(9.0), Some(6.0), Some(0.8), None, None]);
        assert_eq!(b.title_card, 9.8, "the title said whole");
        let s = &b.steps[0];
        assert!(s.dur >= 6.8 && s.dur == ms(s.speech.unwrap().end() + 0.5), "longer than the pace asks: {}", s.dur);
        assert_eq!(b.steps[1].dur, 2.0, "said within the pace");
        assert_eq!(b.speech_starts(), [Some(0.3), Some(10.1), Some(ms(b.steps[1].start + 0.3)), None, None]);
        // Without a pace, it acts once most is said.
        b.look.pace = None;
        b.set_speech(&[None, Some(6.0)]);
        assert!(b.steps[0].act >= 3.9 && b.steps[0].act < 6.3, "{}", b.steps[0].act);
        b.set_speech(&[]);
        assert!(b.steps[0].speech.is_none() && b.steps[0].dur < 4.0, "and with no voice, as before");
    }

    #[test]
    fn recordings_stand_in_their_lines_places_with_the_words_they_say() {
        let file = |f: &str| Some(format!("audio/{f}.wav"));
        let mut b = board(
            vec![
                Scene { recording: file("pin"), ..scene("Enter your **PIN**.") },
                Scene { recording: file("pay"), speak: Some("Then pay.".into()), ..scene("Tap **Pay**.") },
                scene("Tap OK."),
            ],
            serde_json::json!({ "speak": { "file": { "de": "audio/hallo.wav", "en": "audio/hello.wav" }, "words": "Hallo." } }),
        );
        let of = |file: &str, says: &str, told| {
            Some(Recorded { file: format!("audio/{file}.wav"), says: says.into(), told })
        };
        assert_eq!(
            b.recordings(),
            [of("hallo", "Hallo.", true), of("pin", "Enter your PIN.", false), of("pay", "Then pay.", true), None]
        );
        // The subtitles have the words of each, while it says them.
        b.set_speech(&[Some(1.0), Some(4.0), Some(1.0), None]);
        let text = b.subtitles();
        assert!(text.contains("\nHallo.\n") && text.contains("\nThen pay.\n") && !text.contains("Tap Pay."), "{text}");
        assert!(b.steps[0].dur >= 4.8, "as long as its recording");
        // No title card, so nothing over it; and silence where that is asked for.
        b.set_look(
            serde_json::from_value(serde_json::json!({ "titleCard": false, "speak": { "file": "a.wav" } })).unwrap(),
        );
        assert_eq!((b.recordings()[0].clone(), b.lines()[0].clone()), (None, None));
        b.set_look(serde_json::from_value(serde_json::json!({ "speak": false })).unwrap());
        assert_eq!(b.lines()[0], None);
        b.set_look(serde_json::from_value(serde_json::json!({ "speak": "Willkommen." })).unwrap());
        assert_eq!((b.lines()[0].as_deref(), b.recordings()[0].clone()), (Some("Willkommen."), None));
    }

    #[test]
    fn subtitles_and_chapters_at_the_scenes_times() {
        let mut b = board(vec![scene("Tap **A & B**."), scene("Tap OK.")], serde_json::json!({}));
        b.title = "Signing in".into();
        let (one, two) = (b.steps[0].clone(), b.steps[1].clone());
        let first = format!("00:00:{:06.3} --> 00:00:{:06.3}\nTap A &amp; B.\n", one.start, two.start);
        assert!(b.subtitles().starts_with(&format!("WEBVTT\n\n{first}\n")), "{}", b.subtitles());
        assert_eq!(
            b.chapter_lines(),
            format!("0:00 Signing in\n0:0{} Tap A & B.\n0:0{} Tap OK.\n", one.start as u32, two.start as u32)
        );
        // With a voice: its words, while it says them.
        b.set_speech(&[Some(2.0), None, Some(1.0)]);
        assert!(b.subtitles().contains("00:00:00.300 --> 00:00:02.300\nSigning in.\n"), "{}", b.subtitles());
        b.steps[1].start = 3725.5;
        assert!(b.chapter_lines().ends_with("1:02:05 Tap OK.\n") && b.subtitles().contains("01:02:05.800 -->"));
    }

    #[test]
    fn a_guide_drawn_again_keeps_the_files_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("styles/acme");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("style.css"), "#stage{--move:2}").unwrap();
        std::fs::write(dir.path().join("our.svg"), "<svg/>").unwrap();
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let look = serde_json::json!({ "style": "styles/acme", "logo": "our.svg", "music": { "file": "bed.mp3" }, "voice": { "voice": "abc" } });
        let mut b = board(vec![scene("Tap it.")], look);
        b.set_look(b.look.clone().from_folder(dir.path()));
        b.write(&out).unwrap();
        let read = Storyboard::read(&out).unwrap();
        assert!(read.look.music.is_none() && read.look.voice.is_none(), "chosen anew each time");
        read.write(&out).unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("style/style.css")).unwrap(),
            "#stage{--move:2}",
            "not over itself"
        );
        assert_eq!(std::fs::read_to_string(out.join("logo.svg")).unwrap(), "<svg/>");
        assert_eq!(Storyboard::read(&out).unwrap(), read);
        assert!(out.join("guide.vtt").is_file() && out.join("chapters.txt").is_file());
    }

    #[test]
    fn a_secrets_mask_is_not_taken_for_bold() {
        assert_eq!(inline("Enter ***, then **Pay**."), "Enter •••, then <strong>Pay</strong>.");
        assert_eq!(inline("Enter *******."), "Enter <strong>•••</strong>.", "a bold secret");
        assert_eq!(inline("**PIN *****, ***** now**"), "<strong>PIN •••</strong>, <strong>••• now</strong>");
        assert_eq!(inline("****** 2 * 3 ****"), "•••••• 2 * 3 <strong></strong>");
        assert_eq!(plain(&inline("Enter *******.")), "Enter •••.");
    }

    #[test]
    fn a_pace_too_short_for_its_parts_quickens_them_all() {
        let b =
            board(vec![Scene { typed: Some("1234".into()), ..scene("Enter it.") }], serde_json::json!({"pace": 1.5}));
        let s = &b.steps[0];
        assert_eq!(s.dur, 1.5);
        assert!(s.change.unwrap() < 1.1 && s.act < s.change.unwrap(), "{s:?}");
        let slow = board(vec![scene("Enter it.")], serde_json::json!({"pace": 9.0}));
        assert_eq!((slow.steps[0].dur, slow.steps[0].act), (9.0, ARRIVE), "longer: it waits, it doesn't crawl");
    }

    #[test]
    fn the_end_cards_words_are_the_guides_language() {
        assert_eq!(board(vec![], serde_json::json!({})).done, "", "none of ours in German");
        let done = serde_json::json!({ "done": { "en": "All set", "de": "Fertig" } });
        assert_eq!(board(vec![], done).done, "Fertig");
        assert_eq!(board(vec![], serde_json::json!({"size": "1440p", "fps": 60})).fps, 60);
        let fourk = board(vec![], serde_json::json!({ "size": "2160p" }));
        assert_eq!((fourk.width, fourk.height), (3840, 2160));
    }

    #[test]
    fn a_callouts_picture_is_told_by_how_full_each_part_is() {
        let dir = tempfile::tempdir().unwrap();
        let callout =
            Scene { callout: Some("Cards too".into()), before: Some("01.png".into()), ..scene("Tap **Pay**.") };
        let plain = Scene { before: Some("01.png".into()), ..scene("Tap **Pay**.") };
        let gone = Scene { before: Some("no.png".into()), ..callout.clone() };
        let mut png = Vec::new();
        let mut writer = png::Encoder::new(&mut png, 96, 48).write_header().unwrap();
        writer.write_image_data(&[200; 96 * 48]).unwrap();
        writer.finish().unwrap();
        std::fs::write(dir.path().join("01.png"), png).unwrap();
        board(vec![callout, plain, gone], serde_json::json!({})).write(dir.path()).unwrap();
        let steps = Storyboard::read(dir.path()).unwrap().steps;
        assert_eq!(steps[0].busy, Some(vec!["0".repeat(48); 24]));
        assert_eq!((&steps[1].busy, &steps[2].busy), (&None, &None), "no callout; no picture");
    }

    #[test]
    fn the_captions_designs_come_after_the_look_and_before_a_style_of_ones_own() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("acme");
        std::fs::create_dir(&own).unwrap();
        std::fs::write(own.join("style.css"), "#caption { border-radius: 0; }").unwrap();
        for look in
            [serde_json::json!({}), serde_json::json!({ "style": "promo" }), serde_json::json!({ "style": own })]
        {
            board(vec![scene("Tap **Pay**.")], look).write(dir.path()).unwrap();
            let page = std::fs::read_to_string(dir.path().join("guide.html")).unwrap();
            let at = |what: &str| page.find(what);
            assert!(at("`guide`: calm").or(at("`promo`: lively")) < at(":where(.set-bar) #caption {"));
            assert!(at("style/style.css").is_none_or(|own| Some(own) > at(":where(.set-bar) #caption {")));
        }
    }

    #[test]
    fn a_placeholder_in_the_words_stays_words() {
        assert_eq!(fill("<h1>__TITLE__</h1>__A__", &[("TITLE", "__A__"), ("A", "x")]), "<h1>__A__</h1>x");
        assert_eq!(fill("window.__seek __", &[("A", "x")]), "window.__seek __");
    }

    #[test]
    fn a_style_of_ones_own_goes_beside_the_page_with_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("styles/acme");
        std::fs::create_dir_all(own.join("fonts")).unwrap();
        std::fs::write(own.join("style.css"), "#stage{--move:2}").unwrap();
        std::fs::write(own.join("fonts/a.woff2"), "font").unwrap();
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let look = serde_json::json!({ "style": "styles/acme" });
        let mut b = board(vec![scene("Tap it.")], look);
        b.set_look(b.look.clone().from_folder(dir.path()));
        b.write(&out).unwrap();
        assert!(out.join("style/fonts/a.woff2").is_file());
        let page = std::fs::read_to_string(out.join("guide.html")).unwrap();
        assert!(page.contains("<link rel=\"stylesheet\" href=\"style/style.css\">"));
        assert!(page.contains("window.__seek"), "Rehearse's own engine draws it");
        // A page of its own takes the place of Rehearse's.
        std::fs::write(own.join("page.html"), "<title>__TITLE__</title><script>const S = __STORYBOARD__;</script>")
            .unwrap();
        b.write(&out).unwrap();
        let page = std::fs::read_to_string(out.join("guide.html")).unwrap();
        assert!(page.starts_with("<title>Signing in</title><script>const S = {\"version\""), "{page}");
        // And it can be read, and drawn, again.
        assert_eq!(Storyboard::read(&out).unwrap().steps, b.steps);
        std::fs::remove_dir_all(&own).unwrap();
        assert!(b.write(&out).unwrap_err().to_string().contains("has no style.css"));
    }

    #[test]
    fn a_looks_files_are_copied_whatever_they_are() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("acme");
        std::fs::create_dir_all(own.join("img")).unwrap();
        std::fs::create_dir_all(own.join("out")).unwrap();
        std::fs::write(own.join("style.css"), "a").unwrap();
        std::fs::write(own.join("img/a.png"), "a").unwrap();
        std::fs::write(dir.path().join("logo.png"), "a").unwrap();
        let read_only = |yes: bool| {
            for f in [own.join("style.css"), dir.path().join("logo.png")] {
                let mut p = std::fs::metadata(&f).unwrap().permissions();
                p.set_readonly(yes);
                std::fs::set_permissions(f, p).unwrap();
            }
        };
        let mut b = board(vec![scene("Tap it.")], serde_json::json!({ "style": "acme", "logo": "logo.png" }));
        b.set_look(b.look.clone().from_folder(dir.path()));
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        // Read-only: written, and written over the time after.
        read_only(true);
        b.write(&out).unwrap();
        b.write(&out).unwrap();
        read_only(false);
        // A guide in its own style's folder: said, not copied into itself without end.
        let e = b.write(&own.join("out")).unwrap_err().to_string();
        assert!(e.contains("has the guide itself in it"), "{e}");
        assert!(!own.join("out/style/out").exists());
        // Links: what they lead to, but for one that leads back.
        #[cfg(unix)]
        {
            std::fs::rename(own.join("style.css"), dir.path().join("shared.css")).unwrap();
            std::os::unix::fs::symlink(dir.path().join("shared.css"), own.join("style.css")).unwrap();
            std::os::unix::fs::symlink(&own, own.join("img/back")).unwrap();
            std::os::unix::fs::symlink(dir.path().join("gone"), own.join("gone.css")).unwrap();
            let out = dir.path().join("linked");
            std::fs::create_dir_all(&out).unwrap();
            b.write(&out).unwrap();
            assert_eq!(std::fs::read_to_string(out.join("style/style.css")).unwrap(), "a");
            assert!(out.join("style/img/a.png").is_file() && !out.join("style/img/back").exists());
        }
    }

    #[test]
    fn a_storyboard_from_before_is_told_as_one() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("storyboard.json"), "{\"width\":1920}").unwrap();
        assert!(Storyboard::read(dir.path()).unwrap_err().contains("run the flow's guide again"));
    }
}
