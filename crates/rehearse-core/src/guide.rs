//! A guide run (`rehearse guide`): before each step that goes in the guide,
//! a picture of what the reader is about to touch, ringed, and the step's
//! words. The results' guide writer makes the pages from them.

use std::sync::Arc;

use rehearse_flow::steps::{Direction, System};
use rehearse_flow::{Say, Selector, Step, StepKind};
use rehearse_ports::Event;
use rehearse_ports::events::{Artifact, ArtifactKind, Failure};
use rehearse_protocol::{Element, ErrorCode, Rect};

use crate::picture::Picture;
use crate::pipeline::{CALL_LIMIT, Want, needs_app};
use crate::run::{FlowRun, fail, is_system};

/// The ring's colour and width, in the screen's pixels.
const RING: [u8; 4] = [230, 30, 60, 255];
const RING_WIDTH: u32 = 6;
/// With `--crop`, how much of the screen around the element a picture keeps.
const MARGIN: f64 = 220.0;

/// With a video, how many pixels a picture's longer side should have: enough to be shown close up.
const FINE: f64 = 2560.0;

/// A video guide's step whose after-picture is still to take: where it acts, and the screen before it.
#[derive(Debug)]
pub struct Before {
    app: String,
    path: Vec<usize>,
    picture: Picture,
}

/// A picture for the guide, its secrets covered.
struct Shown {
    picture: Picture,
    /// Its pixels for each of the screen's, which elements' rectangles are in.
    scale: f64,
    /// The system kept the screen out of it.
    blank: bool,
}

/// A rectangle of the screen, in the pixels of a picture `scale` times as fine.
fn scaled(r: Rect, scale: f64) -> Rect {
    Rect { x: r.x * scale, y: r.y * scale, width: r.width * scale, height: r.height * scale }
}

impl FlowRun<'_> {
    /// The language the guide is written in: the run's, else the first app's.
    fn guide_locale(&self) -> String {
        self.opts
            .locale
            .clone()
            .or_else(|| {
                self.apps.iter().find(|(n, _)| !is_system(n)).and_then(|(_, a)| a.driver.hello().locale.clone())
            })
            .unwrap_or_else(|| "en".into())
    }

    /// The guide's heading, once the apps are up.
    pub(crate) fn guide_start(&mut self) {
        if self.opts.guide.is_none() {
            return;
        }
        let spec = self.flow.guide.clone().unwrap_or_default();
        let title = spec.title.clone().unwrap_or_else(|| self.flow.name.clone());
        let intro = spec.intro.clone().and_then(|i| self.vars.resolve(&rehearse_flow::Text(i)).ok());
        let locale = self.guide_locale();
        let workspace = self.opts.workspace.guide.as_ref().map(rehearse_flow::GuideSpec::look).unwrap_or_default();
        let mut look = spec.look().over(&workspace);
        // A logo is named from the workspace's folder; the writer copies it beside the guide.
        look.logo = look.logo.map(|l| self.opts.base.join(l).to_string_lossy().into_owned());
        self.bus.emit(Event::GuideStarted { flow: self.index, title, intro, locale, look });
    }

    /// The step's page of the guide, when it has one: found, pictured,
    /// described. A step whose element can't be found fails here, as it would.
    pub(crate) async fn guide_step(&mut self, step: &Step, path: &[usize]) -> Result<(), Failure> {
        let Some(opts) = self.opts.guide else { return Ok(()) };
        if step.say.is_none() && !(opts.all_steps && made_words(step, "", "").is_some()) {
            return Ok(());
        }
        let app = if needs_app(&step.kind) { Some(self.app_name(step)?) } else { None };
        let mut found: Option<Element> = None;
        if let (Some(app), Some(sel)) = (&app, first_selector(step)) {
            let sel = self.resolve_selector(&sel)?;
            let timeout = self.timeout(step);
            found = self.wait_for(app, &sel, Want::One, timeout).await?;
        }
        let shown = found.as_ref().map(element_words).unwrap_or_default();
        let words = self.guide_words(step, app.as_deref(), &shown)?;
        let typed = match &step.kind {
            StepKind::SetText(a) => Some(self.resolve(&a.to)?),
            StepKind::Type(a) => Some(self.resolve(&a.text)?),
            _ => None,
        };

        let mut picture = None;
        let mut note = None;
        let mut scale = 1.0;
        if let Some(app) = &app {
            // For a video the screen as it is: the animation draws its own highlight.
            let marks = if opts.video { None } else { found.as_ref() };
            let taken = match self.guide_picture(app).await {
                Ok(shown) => Self::guide_marked(shown, marks, opts.crop && !opts.video),
                Err(e) => Err(e),
            };
            match taken {
                Ok((png, shown)) => {
                    picture = Some(self.guide_artifact(path, "", png));
                    scale = shown.scale;
                    if shown.blank {
                        note = Some("The system keeps this screen out of pictures, so it shows black here.".into());
                    }
                    if opts.video {
                        self.guide_after =
                            Some(Before { app: app.clone(), path: path.to_vec(), picture: shown.picture });
                    }
                }
                Err(e) => note = Some(format!("No picture: {}", e.message)),
            }
        }
        let several = self.flow.all_apps().len() > 1;
        let on = app.clone().filter(|a| several && !is_system(a));
        self.bus.emit(Event::GuideStep {
            flow: self.index,
            step: path.to_vec(),
            app: on,
            words,
            picture,
            note,
            rect: found.as_ref().map(|e| scaled(e.rect, scale)),
            verb: step.kind.verb().to_string(),
            typed,
        });
        Ok(())
    }

    /// For a video, the screen once the step has acted: the new screen the
    /// animation fades to. Only after a step the guide pictured before.
    pub(crate) async fn guide_after(&mut self, path: &[usize]) {
        let Some(before) = self.guide_after.take() else { return };
        if before.path != path {
            return;
        }
        let _ = self.settle(&before.app, std::time::Duration::from_secs(3)).await;
        let Ok(shown) = self.guide_picture(&before.app).await else { return };
        // A screen of another size (a phone turned, a window made larger) is another screen.
        let changed = crate::picture::compare(&before.picture, &shown.picture).map_or(100.0, |d| d.percent);
        let Ok(png) = shown.picture.to_png() else { return };
        let picture = self.guide_artifact(path, "-after", png);
        self.bus.emit(Event::GuideAfter { flow: self.index, step: path.to_vec(), picture, changed });
    }

    /// Hands a step's picture to the results: its name there.
    fn guide_artifact(&mut self, path: &[usize], which: &str, png: Vec<u8>) -> String {
        let n = path.iter().map(|p| format!("{p:02}")).collect::<Vec<_>>().join("-");
        let file = format!("{}/guide/{n}{which}.png", self.slug);
        self.bus.emit(Event::Artifact {
            flow: self.index,
            step: Some(path.to_vec()),
            artifact: Artifact { path: file.clone(), kind: ArtifactKind::Guide, bytes: Arc::new(png) },
        });
        file
    }

    /// The step's words: its `say:` (in the guide's language, `${label}` the
    /// element's words), else words made from the step.
    fn guide_words(&mut self, step: &Step, app: Option<&str>, shown: &str) -> Result<String, Failure> {
        let locale = self.guide_locale();
        let raw = match &step.say {
            Some(Say::Words(w)) => w.clone(),
            Some(Say::PerLanguage(by)) => {
                let lang = locale.split(['-', '_']).next().unwrap_or(&locale).to_string();
                by.get(&locale)
                    .or_else(|| by.get(&lang))
                    .or_else(|| by.get("en"))
                    .or_else(|| by.values().next())
                    .cloned()
                    .unwrap_or_default()
            }
            Some(Say::Key(key)) => {
                let texts = app.and_then(|a| self.match_cx(a).0);
                texts.and_then(|t| t.words(key, Some(&locale)).map(String::from)).ok_or_else(|| {
                    fail(
                        ErrorCode::BadFlow,
                        format!("`say: {{ t: {key} }}`: the app's translation files have no `{key}`"),
                    )
                })?
            }
            None => {
                let typed = match &step.kind {
                    StepKind::SetText(a) => self.resolve(&a.to)?,
                    StepKind::Type(a) => self.resolve(&a.text)?,
                    StepKind::ChooseFile(a) => {
                        let mut names = Vec::new();
                        for f in &a.files {
                            let f = self.resolve(f)?;
                            names.push(f.rsplit('/').next().unwrap_or(&f).to_string());
                        }
                        names.join(", ")
                    }
                    _ => String::new(),
                };
                return Ok(made_words(step, shown, &typed).unwrap_or_default());
            }
        };
        // `${label}` is the element's words while the step's words are made.
        let kept = self.vars.remove("label");
        self.vars.set("label", serde_json::Value::String(shown.to_string()));
        let words = self.resolve(&rehearse_flow::Text(raw));
        self.vars.remove("label");
        if let Some(v) = kept {
            self.vars.set("label", v);
        }
        words
    }

    /// The screen as the reader sees it, its secrets covered; for a video, finer than the screen
    /// where the driver can draw it so.
    async fn guide_picture(&mut self, app: &str) -> Result<Shown, Failure> {
        let video = self.opts.guide.is_some_and(|g| g.video);
        let secrets: Vec<String> = self.bus.secrets().to_vec();
        // Where the secrets are now: the tree a step last read may be from before it acted. With no
        // tree there is no telling what to cover, so there is no picture either.
        let covers: Vec<Rect> = if secrets.is_empty() {
            Vec::new()
        } else {
            let tree = self.tree(app).await?;
            let shows = |e: &&Element| {
                let text = [e.label.as_deref(), e.value.as_deref()];
                text.iter().flatten().any(|t| secrets.iter().any(|s| t.contains(s.as_str())))
            };
            tree.elements.iter().filter(shows).map(|e| e.rect).collect()
        };
        let d = self.driver(app)?;
        let screen = d.hello().screen;
        let finer = (FINE / screen.width.max(screen.height).max(1.0)).round().clamp(1.0, 3.0);
        let shot = self.call(app, CALL_LIMIT * 2, d.screenshot_at(if video { finer } else { 1.0 })).await?;
        let mut picture = Picture::from_png(&shot.png).map_err(not_pictured)?;
        let blank = picture.is_blank();
        for r in covers {
            picture.fill(scaled(r, shot.scale), [40, 40, 40, 255]);
        }
        Ok(Shown { picture, scale: shot.scale, blank })
    }

    /// The picture as its PNG: the element ringed, and with `crop` cut to it.
    fn guide_marked(mut shown: Shown, el: Option<&Element>, crop: bool) -> Result<(Vec<u8>, Shown), Failure> {
        if let Some(el) = el {
            let at = scaled(el.rect, shown.scale);
            shown.picture.ring(at, RING_WIDTH, RING);
            if crop {
                shown.picture = shown.picture.around(at, MARGIN).map_err(not_pictured)?;
            }
        }
        Ok((shown.picture.to_png().map_err(not_pictured)?, shown))
    }
}

fn not_pictured(e: String) -> Failure {
    fail(ErrorCode::Internal, format!("the guide's picture: {e}"))
}

/// The selector a step looks for its element with, if any. A scroll's is the area it scrolls,
/// when it names one; never what it scrolls until, which is not there before it has scrolled
/// (a list that builds only the rows it shows, as Flutter's do, has no such element yet).
fn first_selector(step: &Step) -> Option<Selector> {
    if let StepKind::Scroll(s) = &step.kind {
        return (!s.area.is_empty()).then(|| s.area.clone());
    }
    let mut kind = step.kind.clone();
    kind.selectors_mut().into_iter().find(|s| !s.is_empty()).map(|s| s.clone())
}

/// An element's words, as the app showed them: its label, else its value, else what it is.
fn element_words(e: &Element) -> String {
    e.label
        .clone()
        .filter(|l| !l.trim().is_empty())
        .or_else(|| e.value.clone().filter(|v| !v.trim().is_empty()))
        .map(|w| w.lines().collect::<Vec<_>>().join(" "))
        .or_else(|| e.role.clone().map(|r| format!("the {r}")))
        .unwrap_or_default()
}

/// Words for a step with no `say:`, for `--all-steps`: none for a check or a
/// wait, which is not the reader's to do.
pub(crate) fn made_words(step: &Step, shown: &str, typed: &str) -> Option<String> {
    let it = |s: &str| if s.is_empty() { "it".to_string() } else { format!("**{s}**") };
    let way = |d: Direction| format!("{d:?}").to_lowercase();
    Some(match &step.kind {
        StepKind::Tap(_) => format!("Tap {}.", it(shown)),
        StepKind::DoubleTap(_) => format!("Double-tap {}.", it(shown)),
        StepKind::LongPress(_) => format!("Press and hold {}.", it(shown)),
        StepKind::SetText(_) => format!("Enter **{typed}** in {}.", it(shown)),
        StepKind::ChooseFile(_) => format!("Choose **{typed}** with {}.", it(shown)),
        StepKind::Type(_) => format!("Type **{typed}**."),
        StepKind::Key(k) => format!("Press **{}**.", k.key),
        StepKind::Scroll(s) => format!("Scroll {}.", way(s.direction)),
        StepKind::Swipe(s) => format!("Swipe {}.", s.direction.map(way).unwrap_or_else(|| "across".into())),
        StepKind::Back(_) => "Go back.".into(),
        StepKind::Paste(_) => format!("Paste into {}.", it(shown)),
        StepKind::System(System::Pin(_)) => "Enter the device's PIN.".into(),
        StepKind::System(System::Step(inner)) => return made_words(inner, shown, typed),
        _ => return None,
    })
}
