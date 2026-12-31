//! What a guide run makes once its flows are done, for `rehearse guide` and
//! Studio alike: the video rendered from a video guide's page, the PDF printed
//! from an HTML one.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rehearse_core::FlowSource;
use rehearse_flow::steps::{StepsFile, files_called};
use rehearse_flow::{Flow, GuideLook, Music, OrOff, Speak, Step, VoiceSpec, Workspace, recordings};
use rehearse_results::{GuideFormat, Storyboard};
use rehearse_voice::{Line, Provider, Service};

use crate::recorded::{Played, outdated};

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

/// What `rehearse guide`'s own options say of a video's look, over the flows' and the workspace's.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// `--style`.
    pub style: Option<String>,
    /// `--no-voice`.
    pub no_voice: bool,
}

/// How each flow's video looks and sounds, and what that takes: worked out before the flows run,
/// so what is missing is told before there is anything to wait for.
#[derive(Debug, Clone, Default)]
pub struct Looks {
    /// By the flow's file. The files a look names are whole.
    by_flow: BTreeMap<String, GuideLook>,
    /// The keys of the voices, by their variables' names.
    keys: BTreeMap<String, String>,
    /// Where lines once spoken are kept, and what one's own recordings were made for.
    spoken: PathBuf,
    /// The workspace's folder, which recordings are named from.
    base: PathBuf,
    /// The flows' steps, for a finished guide drawn again: its `show:` is as they have it now.
    steps: BTreeMap<String, Vec<Step>>,
}

impl Looks {
    /// Puts what was asked for into the flows' own `guide:`, and gives the looks they come to.
    /// Fails where one names a file that is not there, or a voice there is no key for.
    pub fn of(
        flows: &mut [FlowSource],
        asked: &Asked,
        ws: &Workspace,
        base: &Path,
        root: &Path,
    ) -> Result<Looks, String> {
        let mut looks = Looks { spoken: root.join(".voice"), base: base.to_path_buf(), ..Looks::default() };
        for f in flows {
            let spec = f.flow.guide.get_or_insert_default();
            if let Some(style) = &asked.style {
                spec.style = Some(style.clone());
                spec.check().map_err(|e| e.replace("guide: `style:", "`--style"))?;
            }
            if asked.no_voice {
                spec.voice = Some(OrOff::Off);
            }
            let ours = ws.guide.as_ref().map(rehearse_flow::GuideSpec::look).unwrap_or_default();
            let look = spec.look().over(&ours).from_folder(base);
            looks.check(&look, base, root).map_err(|e| format!("{}: {e}", f.file))?;
            if let Some(gone) = recorded_files(&f.flow, base).iter().find(|r| !base.join(r).is_file()) {
                return Err(format!(
                    "{}: the recording {gone} (`show: {{ speak: {{ file: … }} }}`) is not there",
                    f.file
                ));
            }
            looks.by_flow.insert(f.file.clone(), look);
        }
        Ok(looks)
    }

    /// How a flow's video looks, by the flow's file.
    pub fn of_flow(&self, file: &str) -> Option<&GuideLook> {
        self.by_flow.get(file)
    }

    /// That what a look names is there.
    fn check(&mut self, look: &GuideLook, base: &Path, root: &Path) -> Result<(), String> {
        if let Some(own) = look.own_style().map(Path::new) {
            if !own.join("style.css").is_file() && !own.join("page.html").is_file() {
                let ours = GuideLook::STYLES.join(", ");
                return Err(format!(
                    "guide: the style {} is none of Rehearse's ({ours}), nor a folder with a style.css",
                    own.display()
                ));
            }
            // It is copied beside each guide: with the guides in it, into itself.
            let whole = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
            if whole(root).starts_with(whole(own)) {
                return Err(format!(
                    "guide: the guides' folder {} is in the style's folder {}: keep one out of the other",
                    root.display(),
                    own.display()
                ));
            }
        }
        let music = look.music.as_ref().and_then(OrOff::on).map(|m| &m.file);
        let picture = look.background.as_ref().filter(|b| !b.starts_with('#'));
        let mut files = vec![
            ("logo", look.logo.as_deref()),
            ("background", picture.map(String::as_str)),
            ("music", music.map(String::as_str)),
        ];
        if let Some(Speak::Recorded(r)) = &look.speak {
            files.extend(r.files().into_iter().map(|f| ("recording", Some(f))));
        }
        for (key, file) in files {
            if let Some(file) = file.filter(|f| !Path::new(f).is_file()) {
                return Err(format!("guide: its {key}, {file}, is not there"));
            }
        }
        if let Some(name) = look.voice.as_ref().and_then(OrOff::on).and_then(VoiceSpec::key_var) {
            match crate::dotenv::key(base, name)? {
                Some(key) => {
                    self.keys.insert(name.to_string(), key);
                }
                // Its lines may all be kept from before, as in CI: known only once they are.
                None if has_lines(&self.spoken) => {}
                None => {
                    return Err(format!(
                        "guide: its `voice` needs a key in {name}: set it in the environment or in .env, or leave \
                         the voice out with --no-voice"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Whether a folder has lines a voice once said.
fn has_lines(folder: &Path) -> bool {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.map(|e| e.path()).any(|p| p.extension().is_some_and(|e| e != "json"))
}

/// The recordings a flow's guide may play: its steps', and those of the steps files it calls.
fn recorded_files(flow: &Flow, base: &Path) -> BTreeSet<String> {
    let of = |steps: &[Step]| -> Vec<String> {
        recordings(steps).iter().flat_map(|r| r.files()).map(String::from).collect()
    };
    let mut files = BTreeSet::from_iter(of(&flow.steps));
    let (mut todo, mut seen) = (files_called(&flow.steps), BTreeSet::new());
    while let Some(called) = todo.pop() {
        // One that can't be read is told of when the flows are checked.
        let text = std::fs::read_to_string(base.join(&called)).unwrap_or_default();
        if let Some(s) = StepsFile::from_yaml(&text).ok().filter(|_| seen.insert(called)) {
            files.extend(of(&s.steps));
            todo.extend(files_called(&s.steps));
        }
    }
    files
}

/// What was made of the guides written.
#[derive(Debug, Default)]
pub struct Made {
    /// Every file, pages first.
    pub files: Vec<PathBuf>,
    /// A video that was to have a sound has none, so there is no video.
    pub failed: bool,
}

/// The guides written under `root` since `started`, each said, with the video or PDF
/// their kind asks for made beside them.
pub async fn finish(root: &Path, started: SystemTime, kind: Kind, looks: &Looks, say: Say<'_>) -> Made {
    let mut pages: Vec<PathBuf> = walk_pages(root)
        .into_iter()
        .filter(|p| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t >= started))
        .collect();
    pages.sort();
    let mut made = Made::default();
    for p in pages {
        say(format!("Guide: {}", p.display()), false);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        made.files.push(p.clone());
        match (kind, name.as_str()) {
            (Kind::Video, "guide.html") => match draw(p.parent().unwrap_or(root), looks, say).await {
                Drawn::Video(files) => made.files.extend(files),
                Drawn::PageAlone => {}
                Drawn::Failed => made.failed = true,
            },
            (Kind::Pdf, "index.html") => made.files.extend(print_pdf(&p, &p.with_extension("pdf"), say).await),
            _ => {}
        }
    }
    made
}

/// The folders under `root`, or `root` itself, with a video guide in them.
pub fn video_guides(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = walk_pages(root)
        .into_iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .filter(|d| d.join("storyboard.json").is_file())
        .collect();
    found.sort();
    found
}

/// The guide pages under a folder.
fn walk_pages(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        if p.join("storyboard.json").is_file() {
            // A video guide: what is in folders beside its page is its style's.
            out.extend(Some(p.join("guide.html")).filter(|page| page.is_file()));
        } else if p.is_dir() {
            if let Ok(d) = std::fs::read_dir(&p) {
                stack.extend(d.flatten().map(|e| e.path()));
            }
        } else if p.file_name().is_some_and(|n| n == "index.md" || n == "index.html" || n == "guide.html") {
            out.push(p);
        }
    }
    out
}

/// What came of drawing a video guide.
#[derive(Debug)]
pub enum Drawn {
    /// `guide.mp4`, and `guide.m4a` when it has a sound.
    Video(Vec<PathBuf>),
    /// There is no browser to render with: the page plays as it is.
    PageAlone,
    Failed,
}

/// Draws a video guide's page anew, as its flow's look says, and renders it to
/// `guide.mp4` beside it in this machine's Chrome or Edge, with its voice and
/// music. Where the sound fails, all is left as it was: a video asked for with
/// a voice is not made without one.
pub async fn draw(dir: &Path, looks: &Looks, say: Say<'_>) -> Drawn {
    let browser = rehearse_platform_desktop::web::find_browser();
    match drawn(browser.as_deref(), dir, looks, say).await {
        Ok(Some(files)) => Drawn::Video(files),
        Ok(None) => Drawn::PageAlone,
        Err(e) => {
            say(format!("no video: {e}"), true);
            Drawn::Failed
        }
    }
}

/// The files made; none where there is no browser to make them with, and only the page is drawn.
async fn drawn(
    browser: Option<&Path>,
    dir: &Path,
    looks: &Looks,
    say: Say<'_>,
) -> Result<Option<Vec<PathBuf>>, String> {
    let mut board = Storyboard::read(dir)?;
    if let Some(steps) = looks.steps.get(&board.file) {
        crate::look::show_as_now(&mut board, steps);
    }
    match looks.of_flow(&board.file) {
        Some(look) => board.set_look(look.clone()),
        // A secret in its file's name, which is masked in all that is written of a run.
        None => return Err(format!("{}: how its flow, {}, looks is not known", dir.display(), board.file)),
    }
    let Some(browser) = browser else {
        board.write(dir).map_err(|e| e.to_string())?;
        say(
            format!(
                "no Chrome, Edge or Chromium here to render the video: {} plays in a browser as it is",
                dir.join("guide.html").display()
            ),
            true,
        );
        return Ok(None);
    };
    let mut speech = recorded(browser, &board, looks, say).await?;
    if let Some(spec) = board.look.voice.as_ref().and_then(OrOff::on) {
        // What is recorded, the voice leaves alone.
        let lines: Vec<_> = board.lines().into_iter().zip(&speech).map(|(l, r)| l.filter(|_| r.is_none())).collect();
        let voice = voice(spec, &board.locale, looks);
        let spoken = voice.speak(&lines, &looks.spoken).await?;
        let said = spoken.lines.iter().flatten().count();
        say(
            match (voice.from.goes_to(), spoken.sent) {
                (None, _) => format!("Voice: {said} lines, in this machine's own voice: nothing sent"),
                (_, 0) => format!("Voice: {said} lines, all from {}: nothing sent", looks.spoken.display()),
                (Some(to), n) => format!("Voice: {said} lines, {n} characters sent to {to}"),
            },
            false,
        );
        speech = speech.into_iter().zip(spoken.lines).map(|(recorded, line)| recorded.or(line)).collect();
    }
    let seconds: Vec<_> = speech.iter().map(|l| l.as_ref().map(|l| l.seconds)).collect();
    board.set_speech(&seconds);
    let speech: Vec<rehearse_video::Speech> = board
        .speech_starts()
        .into_iter()
        .zip(speech)
        .filter_map(|(at, line)| line.zip(at))
        .map(|(line, at)| rehearse_video::Speech { file: line.file, at, seconds: line.seconds })
        .collect();
    let music = board.look.music.as_ref().and_then(OrOff::on);
    let music = music
        .map(|m| rehearse_video::Music { file: PathBuf::from(&m.file), volume: m.volume.unwrap_or(Music::VOLUME) });
    let mut files = Vec::new();
    let mut sound = None;
    board.audio = None;
    if music.is_some() || !speech.is_empty() {
        let mix = rehearse_video::Mix { seconds: board.total, music, speech };
        let mixed = rehearse_video::mix(browser, &mix).await?;
        if mixed.is_opus() {
            let said = "this browser encodes no AAC, so the sound is Opus, which QuickTime and some others don't play";
            say(said.into(), true);
        }
        mixed.write_m4a(&dir.join(AUDIO))?;
        files.push(dir.join(AUDIO));
        board.audio = Some(AUDIO.into());
        sound = Some(mixed);
    } else if dir.join(AUDIO).is_file() {
        // From when it had one.
        std::fs::remove_file(dir.join(AUDIO)).map_err(|e| format!("{}: {e}", dir.join(AUDIO).display()))?;
    }
    board.write(dir).map_err(|e| e.to_string())?;
    let r = rehearse_video::Render { width: board.width, height: board.height, fps: board.fps, seconds: board.total };
    let out = dir.join("guide.mp4");
    let started = std::time::Instant::now();
    say(format!("rendering {} ({:.0}s at {}x{})", out.display(), r.seconds, r.width, r.height), false);
    let chapters = board.chapters().into_iter().map(|(at, title)| rehearse_video::Chapter { at, title });
    let chapters: Vec<_> = chapters.collect();
    let done = rehearse_video::render(browser, &dir.join("guide.html"), &out, r, sound.as_ref(), &chapters)
        .await
        .map_err(|e| format!("it could not be rendered: {e}"))?;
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
    files.push(out);
    Ok(Some(files))
}

/// The sound's file, beside a guide's page.
const AUDIO: &str = "guide.m4a";

/// The guide's own recordings, each in its line's place, and as long as it sounds.
async fn recorded(
    browser: &Path,
    board: &Storyboard,
    looks: &Looks,
    say: Say<'_>,
) -> Result<Vec<Option<Line>>, String> {
    let recordings = board.recordings();
    if matches!(board.look.speak, Some(Speak::Recorded(_))) && board.title_card > 0.0 && recordings[0].is_none() {
        say(format!("the guide has no recording in {} for its title card", board.locale), true);
    }
    let played: Vec<Played> = recordings
        .iter()
        .flatten()
        .map(|r| {
            let file = looks.base.join(&r.file);
            // The same name on any machine: what is kept by it may be checked in.
            let name = file.strip_prefix(&looks.base).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            Played { name, says: r.says.clone(), told: r.told, file }
        })
        .collect();
    if played.is_empty() {
        return Ok(vec![None; recordings.len()]);
    }
    if let Some(p) = played.iter().find(|p| !p.file.is_file()) {
        return Err(format!("the recording {} is not there", p.name));
    }
    let files: Vec<PathBuf> = played.iter().map(|p| p.file.clone()).collect();
    let mut lengths = rehearse_video::lengths(browser, &files).await?.into_iter();
    say(format!("Recordings: {} of your own", played.len()), false);
    for changed in outdated(&looks.spoken, &format!("{}, {}", board.file, board.locale), &played)? {
        say(changed, true);
    }
    let mut files = files.into_iter();
    let line = |r: &Option<_>| r.as_ref().and_then(|_| Some(Line { file: files.next()?, seconds: lengths.next()? }));
    Ok(recordings.iter().map(line).collect())
}

/// The voice a look asks for, in the guide's language.
fn voice(spec: &VoiceSpec, locale: &str, looks: &Looks) -> rehearse_voice::Voice {
    let service = Service {
        url: spec.address().into(),
        key: spec.key_var().and_then(|name| looks.keys.get(name)).cloned(),
        key_from: spec.key_var().unwrap_or_default().into(),
        model: spec.model().into(),
    };
    rehearse_voice::Voice {
        from: match spec.provider() {
            "system" => Provider::System,
            "openai" => Provider::OpenAi(service),
            "google" => Provider::Google(service),
            _ => Provider::ElevenLabs(service),
        },
        voice: spec.voice.as_ref().map(|v| v.in_language(locale)).unwrap_or_default().into(),
        language: Some(locale.into()),
        settings: spec.settings.as_ref().map(|s| rehearse_voice::Settings {
            stability: s.stability,
            similarity_boost: s.similarity,
            style: s.style,
            speed: s.speed,
            pitch: s.pitch,
        }),
        wait: Duration::from_secs(1),
    }
}

/// Draws the video guides in `folder` again from what they were written with, no app run: their
/// flows' `guide:` and their steps' `show:` as they are now, and their words and pictures as they were.
pub async fn render(
    folder: &Path,
    asked: &Asked,
    ws: &Workspace,
    base: &Path,
    root: &Path,
    say: Say<'_>,
) -> Result<bool, String> {
    let guides = video_guides(folder);
    if guides.is_empty() {
        return Err(format!(
            "{}: no video guide there: `rehearse guide --format video` writes one, with its storyboard.json",
            folder.display()
        ));
    }
    let mut paths = Vec::new();
    for dir in &guides {
        let file = base.join(Storyboard::read(dir)?.file);
        if !file.is_file() {
            return Err(format!(
                "{}: its flow, {}, is not there: its `guide:` says how it looks",
                dir.display(),
                file.display()
            ));
        }
        if !paths.contains(&file) {
            paths.push(file);
        }
    }
    let mut flows = crate::prep::all_flows(&paths, ws, base)?;
    let mut looks = Looks::of(&mut flows, asked, ws, base, root)?;
    looks.steps = flows.into_iter().map(|f| (f.file, f.flow.steps)).collect();
    let mut all = true;
    for dir in &guides {
        all &= matches!(draw(dir, &looks, say).await, Drawn::Video(_));
    }
    Ok(all)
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

    #[test]
    fn a_video_guides_pages_are_its_own_and_not_its_styles() {
        let dir = tempfile::tempdir().unwrap();
        let guide = dir.path().join("login/en");
        std::fs::create_dir_all(guide.join("style")).unwrap();
        std::fs::create_dir_all(dir.path().join(".voice")).unwrap();
        for f in ["storyboard.json", "guide.html", "style/index.html"] {
            std::fs::write(guide.join(f), "").unwrap();
        }
        assert_eq!(walk_pages(dir.path()), [guide.join("guide.html")]);
        assert_eq!(video_guides(dir.path()), std::slice::from_ref(&guide));
        assert_eq!(video_guides(&guide), [guide]);
    }

    #[test]
    fn what_a_look_names_is_looked_for_before_the_flows_run() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::create_dir_all(base.join("styles/acme")).unwrap();
        std::fs::write(base.join("styles/acme/style.css"), "").unwrap();
        std::fs::write(base.join("bed.mp3"), "").unwrap();
        std::fs::create_dir_all(base.join("guides")).unwrap();
        std::fs::write(base.join("guides/style.css"), "").unwrap();
        let of = |guide: &str, asked: &Asked| {
            let yaml = format!("name: X\napp: {{ windows: app.exe }}\nguide: {guide}\nsteps:\n  - tap: {{ id: a }}\n");
            let flow = rehearse_flow::Flow::from_yaml(&yaml).unwrap();
            let mut flows = [FlowSource { file: "flows/x.yaml".into(), flow }];
            let ws = Workspace::from_yaml("guide: { music: { file: bed.mp3 } }").unwrap();
            Looks::of(&mut flows, asked, &ws, base, &base.join("guides"))
                .map(|l| (l, flows[0].flow.guide.clone().unwrap()))
        };
        let plain = Asked::default();
        for (guide, says) in [
            ("{ music: { file: gone.mp3 } }", "flows/x.yaml: guide: its music, "),
            ("{ logo: gone.png }", "is not there"),
            ("{ background: gone.jpg }", "guide: its background, "),
            ("{ style: acme }", "is none of Rehearse's (guide, promo), nor a folder with a style.css"),
            ("{ style: guides }", "is in the style's folder"),
            (
                "{ voice: { voice: abc, keyEnv: REHEARSE_TEST_NO_SUCH_KEY } }",
                "needs a key in REHEARSE_TEST_NO_SUCH_KEY",
            ),
        ] {
            let e = of(guide, &plain).unwrap_err();
            assert!(e.contains(says), "{guide}: {e}");
        }
        of("{ music: false, background: '#101426', style: styles/acme }", &plain).unwrap();
        let e = of("{ speak: { file: { en: hello.wav, de: bed.mp3 } } }", &plain).unwrap_err();
        assert!(e.contains("guide: its recording, ") && e.contains("hello.wav, is not there"), "{e}");
        // Asked for on the command line: over the flow's own.
        let voiced = "{ style: styles/acme, voice: { voice: abc, keyEnv: REHEARSE_TEST_NO_SUCH_KEY } }";
        let (looks, spec) = of(voiced, &Asked { style: Some("promo".into()), no_voice: true }).unwrap();
        let look = &looks.by_flow["flows/x.yaml"];
        assert_eq!(look.style.as_deref(), Some("promo"));
        assert!(look.voice.as_ref().unwrap().on().is_none());
        assert_eq!(spec.look().style.as_deref(), Some("promo"), "the run is told too: its page is drawn so");
        let e = of("{}", &Asked { style: Some("../x".into()), ..plain.clone() }).unwrap_err();
        assert!(e.starts_with("`--style ../x`"), "{e}");
        // A key from .env; and none needed where all may be kept from before.
        std::fs::write(base.join(".env"), "REHEARSE_TEST_NO_SUCH_KEY=abc\n").unwrap();
        assert_eq!(of(voiced, &plain).unwrap().0.keys["REHEARSE_TEST_NO_SUCH_KEY"], "abc");
        std::fs::remove_file(base.join(".env")).unwrap();
        std::fs::create_dir_all(base.join("guides/.voice")).unwrap();
        std::fs::write(base.join("guides/.voice/recorded.json"), "{}").unwrap();
        of(voiced, &plain).unwrap_err();
        std::fs::write(base.join("guides/.voice/0123.mp3"), "").unwrap();
        of(voiced, &plain).unwrap();
    }

    #[test]
    fn a_steps_recording_is_looked_for_before_the_flows_run_in_the_files_they_call_too() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        std::fs::write(base.join("pay.wav"), "").unwrap();
        let called = "steps:\n  - tap: { id: b }\n    say: B.\n    show: { speak: { file: { en: b.wav } } }\n  - flow: called.yaml\n";
        std::fs::write(base.join("called.yaml"), called).unwrap();
        let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: a }\n    say: A.\n    show: { speak: { file: pay.wav } }\n  - flow: called.yaml\n";
        let flow = Flow::from_yaml(yaml).unwrap();
        assert_eq!(recorded_files(&flow, base), ["b.wav".to_string(), "pay.wav".to_string()].into());
        let mut flows = [FlowSource { file: "flows/x.yaml".into(), flow }];
        let mut of = || Looks::of(&mut flows, &Asked::default(), &Workspace::default(), base, &base.join("guides"));
        let e = of().unwrap_err();
        assert!(e.starts_with("flows/x.yaml: the recording b.wav (") && e.ends_with("is not there"), "{e}");
        std::fs::write(base.join("b.wav"), "").unwrap();
        of().unwrap();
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
        let made = finish(dir.path(), started, Kind::Markdown, &Looks::default(), &mut |s, _| said.push(s)).await;
        assert!(made.files.is_empty() && said.is_empty(), "{said:?}");
        let made =
            finish(dir.path(), SystemTime::UNIX_EPOCH, Kind::Markdown, &Looks::default(), &mut |s, _| said.push(s))
                .await;
        assert_eq!(made.files, vec![old]);
        assert_eq!(said.len(), 1);
    }
}
