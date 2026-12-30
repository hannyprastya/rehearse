//! A video guide's storyboard: every scene with its words, pictures and
//! timing, as `storyboard.json` holds it, and the page (`guide.html`) that
//! draws it. The page is made of an engine, which draws any moment of the
//! storyboard, and a style, which says what it looks like: one of
//! Rehearse's, or a folder of the project's own.
//!
//! The storyboard is a file people and other pages read: fields are added to
//! `rehearse-storyboard/1`, and not taken away.

use std::path::Path;

use rehearse_ports::events::GuideLook;
use rehearse_protocol::Rect;
use serde::{Deserialize, Serialize};

pub const VERSION: &str = "rehearse-storyboard/1";

const PAGE: &str = include_str!("video/page.html");
const ENGINE: &str = include_str!("video/engine.js");
const BASE: &str = include_str!("video/base.css");
const GUIDE: &str = include_str!("video/guide.css");
const PROMO: &str = include_str!("video/promo.css");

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
    pub steps: Vec<Scene>,
}

/// A step of the guide. Its times are in seconds: `start` from the video's, the others from its own.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    pub n: usize,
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
    /// All but `rect` darkened.
    #[serde(default)]
    pub dim: bool,
    /// What a voice says in place of `text`; nothing, when empty.
    #[serde(default)]
    pub speak: Option<String>,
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

impl Storyboard {
    /// The size a look's `size` names, in pixels.
    pub fn size(look: &GuideLook) -> (u32, u32) {
        match look.size.as_deref() {
            Some("720p") => (1280, 720),
            Some("1440p") => (2560, 1440),
            Some("square") => (1080, 1080),
            Some("vertical") => (1080, 1920),
            _ => (1920, 1080),
        }
    }

    /// Takes a look, and times every scene for it.
    pub fn set_look(&mut self, look: GuideLook) {
        (self.width, self.height) = Self::size(&look);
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

    /// Times every scene: each long enough to read, to follow, and to see what it did.
    pub fn time(&mut self) {
        let chars = |s: &str| s.chars().count() as f64;
        self.title_card = if self.look.title_card == Some(false) {
            0.0
        } else {
            let read = chars(&self.title) + self.intro.as_deref().map_or(0.0, |i| chars(&plain(i)));
            ms((1.2 + read * 0.035).clamp(TITLE_CARD.0, TITLE_CARD.1))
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
        let mut board = self.clone();
        let beside = |from: &str, name: &str| -> std::io::Result<String> {
            let from = Path::new(from);
            let name = format!("{name}.{}", from.extension().and_then(|e| e.to_str()).unwrap_or("png"));
            let to = dir.join(&name);
            if from != to {
                std::fs::copy(from, &to).map_err(|e| missing(from, &e))?;
            }
            Ok(name)
        };
        if let Some(logo) = &self.look.logo {
            board.look.logo = Some(beside(logo, "logo")?);
        }
        if let Some(b) = self.look.background.as_ref().filter(|b| !b.starts_with('#')) {
            board.look.background = Some(beside(b, "background")?);
        }
        let mut page = PAGE.to_string();
        let mut style = format!("<style>\n{BASE}\n{GUIDE}</style>");
        match self.look.own_style().map(Path::new) {
            Some(own) => {
                if !own.join("style.css").is_file() && !own.join("page.html").is_file() {
                    return Err(std::io::Error::other(format!(
                        "guide: the style's folder {} has no style.css (nor a page.html)",
                        own.display()
                    )));
                }
                copy_folder(own, &dir.join(OWN_STYLE))?;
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
                style = format!("<style>\n{BASE}\n{PROMO}</style>");
            }
            None => {}
        }
        std::fs::write(dir.join("storyboard.json"), serde_json::to_vec_pretty(&board)?)?;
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

    /// Reads the storyboard in a guide's folder.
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
        serde_json::from_value(v).map_err(|e| format!("{}: {e}", file.display()))
    }
}

impl Scene {
    /// Each part takes the time it needs, and no more for a scene that is longer.
    fn time(&mut self, pace: Option<f64>) {
        let read = 0.6 + self.text.chars().count() as f64 * 0.04;
        let arrive = if self.rect.is_some() { ARRIVE } else { 0.4 };
        self.act = (read * 0.6).min(2.2).max(arrive);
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

/// A folder's files put in another, over those of the same names.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from).map_err(|e| missing(from, &e))?.flatten() {
        let (kind, at) = (e.file_type()?, to.join(e.file_name()));
        if kind.is_dir() {
            copy_folder(&e.path(), &at)?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), at)?;
        }
    }
    Ok(())
}

pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The little Markdown a step's words use: `**bold**`.
pub(crate) fn inline(s: &str) -> String {
    let mut out = String::new();
    // A secret's mask is no Markdown: dots, as a person would see it.
    let e = esc(s).replace("***", "•••");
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
    fn a_secrets_mask_is_not_taken_for_bold() {
        assert_eq!(inline("Enter ***, then **Pay**."), "Enter •••, then <strong>Pay</strong>.");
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
    fn a_storyboard_from_before_is_told_as_one() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("storyboard.json"), "{\"width\":1920}").unwrap();
        assert!(Storyboard::read(dir.path()).unwrap_err().contains("run the flow's guide again"));
    }
}
