//! A guide run (`rehearse guide`): before each step that goes in the guide,
//! a picture of what the reader is about to touch, ringed, and the step's
//! words. The results' guide writer makes the pages from them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rehearse_flow::steps::{Direction, System};
use rehearse_flow::{Say, Selector, Speak, Step, StepKind};
use rehearse_ports::Event;
use rehearse_ports::events::{Artifact, ArtifactKind, Failure, GuideShow};
use rehearse_protocol::{Element, ErrorCode, Rect, Tree};

use crate::picture::{Picture, compare, remains, shaded};
use crate::pipeline::{CALL_LIMIT, Want, needs_app};
use crate::run::{FlowRun, fail, is_system};
use crate::select::{MatchCx, find};

/// The ring's colour and width, in the screen's pixels.
const RING: [u8; 4] = [230, 30, 60, 255];
const RING_WIDTH: u32 = 6;
/// With `--crop`, how much of the screen around the element a picture keeps.
const MARGIN: f64 = 220.0;

/// With a video, how many pixels a picture's longer side should have at least: enough to be shown
/// close up. For one that is larger itself, as many as it has.
const FINE: u32 = 2560;
/// The finest a picture is taken, for each of the screen's pixels.
const FINEST: f64 = 3.0;

/// How long what a picture must cover may move before there is no picture of it.
const STILL_IN: Duration = Duration::from_secs(3);

/// What a guide run keeps from step to step.
#[derive(Debug, Default)]
pub struct State {
    /// A video guide's step whose after-picture is still to take.
    pub after: Option<Before>,
    /// What no picture may show, as the flow and the workspace say, and whether it was ever there.
    blur: Vec<Blur>,
    /// Each app's last picture as it was, with what was covered in it: while a dialog is open, a
    /// tree may not have what is behind it, which is still seen through its shade.
    last: HashMap<String, Last>,
    /// The longer side of the video's own size.
    size: u32,
}

#[derive(Debug)]
struct Last {
    picture: Picture,
    /// Its pixels for each of the screen's.
    scale: f64,
    hidden: Vec<Hidden>,
}

/// A step whose after-picture is still to take: where it acts, and the screen before it.
#[derive(Debug)]
pub struct Before {
    app: String,
    path: Vec<usize>,
    shown: Shown,
    /// The step's own blur.
    blur: Vec<Blur>,
    /// What the guide is to say of the step, and its picture, while something the step blurs is on
    /// none of its pictures yet: one that may show it uncovered goes nowhere.
    held: Option<(Vec<u8>, Box<Event>)>,
}

/// A `blur:` selector, and whether it has covered anything yet.
#[derive(Debug, Clone)]
struct Blur {
    of: Selector,
    covered: bool,
}

/// An element a picture must not show.
#[derive(Debug, Clone, PartialEq)]
struct Hidden {
    /// In the picture's pixels.
    at: Rect,
    how: Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cover {
    Secret,
    Blur,
    /// Blurred for this step alone.
    StepBlur,
}

/// A picture for the guide, its secrets covered.
#[derive(Debug)]
struct Shown {
    picture: Picture,
    /// Its pixels for each of the screen's, which elements' rectangles are in.
    scale: f64,
    /// The system kept the screen out of it.
    blank: bool,
    /// For a video, what is on the screen, by its elements' ids, else their words.
    holds: HashSet<String>,
}

impl Shown {
    /// Whether `next` is another screen, and not this one with a part changed: most of what is here is
    /// gone. A dialog opened or closed over the same screen is no other, though its elements are.
    fn left_for(&self, next: &Shown) -> bool {
        let least = self.holds.len().min(next.holds.len());
        let gone = if least == 0 {
            // A screen with no elements to go by: by its picture.
            compare(&self.picture, &next.picture).map_or(true, |d| d.percent > 50.0)
        } else {
            self.holds.intersection(&next.holds).count() * 2 < least
        };
        gone && !shaded(&self.picture, &next.picture) && !shaded(&next.picture, &self.picture)
    }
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
        // The files a look names are from the workspace's folder; the writer copies them beside the guide.
        let look = spec.look().over(&workspace).from_folder(&self.opts.base);
        // Both blurs hold: a flow's own must not uncover what the workspace says to cover.
        let ours = self.opts.workspace.guide.as_ref().map(|g| g.blur.clone()).unwrap_or_default();
        let mut blur: Vec<Blur> = Vec::new();
        for of in ours.into_iter().chain(spec.blur) {
            if !blur.iter().any(|b| b.of == of) {
                blur.push(Blur { of, covered: false });
            }
        }
        let (width, height) = look.pixels();
        self.guide = State { blur, size: width.max(height), ..State::default() };
        self.bus.emit(Event::GuideStarted { flow: self.index, title, intro, locale, look: Box::new(look) });
    }

    /// Once the flow's steps have passed: what the guide was to cover and never did. A person who
    /// wrote it counts on it, and it may be a slip in an id.
    pub(crate) fn guide_end(&mut self) {
        for b in std::mem::take(&mut self.guide.blur).into_iter().filter(|b| !b.covered) {
            let said = format!("the guide's `blur: {}` was on no screen, so it covered nothing", b.of.describe());
            self.flow_log(rehearse_protocol::LogLevel::Warning, said);
        }
    }

    /// The step's page of the guide, when it has one: found, pictured,
    /// described. A step whose element can't be found fails here, as it would.
    pub(crate) async fn guide_step(&mut self, step: &Step, path: &[usize]) -> Result<(), Failure> {
        let Some(opts) = self.opts.guide else { return Ok(()) };
        let app = if needs_app(&step.kind) { Some(self.app_name(step)?) } else { None };
        // What the step before blurred for itself alone.
        self.guide.last.values_mut().for_each(|l| l.hidden.retain(|h| h.how != Cover::StepBlur));
        if step.say.is_none() && !(opts.all_steps && made_words(step, "", "").is_some()) {
            // Not in the guide; but it may open a dialog over what the next picture must not show.
            if let Some(app) = app.filter(|_| self.guide_hides()) {
                let _ = self.guide_picture(&app, &mut []).await;
            }
            return Ok(());
        }
        let show = step.show.clone().unwrap_or_default();
        let mut found: Option<Element> = None;
        if let (Some(app), Some(sel)) = (&app, first_selector(step)) {
            let sel = self.resolve_selector(&sel)?;
            let timeout = self.timeout(step);
            found = self.wait_for(app, &sel, Want::One, timeout).await?;
            // A page scrolls by itself to what is tapped or typed in: now, so the picture has it.
            let acts = matches!(
                step.kind,
                StepKind::Tap(_)
                    | StepKind::DoubleTap(_)
                    | StepKind::LongPress(_)
                    | StepKind::SetText(_)
                    | StepKind::ChooseFile(_)
            );
            if let Some(e) = found.as_ref().filter(|_| acts) {
                // What is wrong with it, the step itself will say.
                if self.driver(app)?.reveal(e.node).await.unwrap_or(false) {
                    found = self.wait_for(app, &sel, Want::One, timeout).await?;
                }
            }
        }
        let mut blur: Vec<Blur> = show.blur.into_iter().map(|of| Blur { of, covered: false }).collect();
        let mut shown = found.as_ref().map(element_words).unwrap_or_default();
        let mut typed = self.guide_typed(step)?;
        if let Some(app) = &app {
            if self.guide_blurs(app, found.as_ref(), &blur).await? {
                // What its picture doesn't show, its words don't say.
                shown = found.as_ref().and_then(element_role).unwrap_or_default();
                typed = typed.map(|_| "***".into());
            }
        }
        let words = self.guide_words(step, app.as_deref(), &shown, typed.as_deref().unwrap_or_default())?;

        let points =
            [("callout", show.callout.is_some()), ("dim", show.dim), ("zoom", show.zoom.is_some_and(|z| z > 1.0))];
        if let Some((key, _)) = points.iter().find(|(_, asked)| *asked && found.is_none()) {
            let verb = step.kind.verb();
            return Err(fail(
                ErrorCode::BadFlow,
                format!("`show: {key}` points at the element a step touches, and this `{verb}` names none"),
            ));
        }
        let mut showing = GuideShow {
            zoom: show.zoom,
            hold: show.hold.map(|h| h.0.as_secs_f64()),
            dim: show.dim,
            ..GuideShow::default()
        };
        if let Some(say) = &show.callout {
            showing.callout = Some(self.guide_say("show: callout", say, app.as_deref(), &shown)?);
        }
        showing.speak = match &show.speak {
            None => None,
            Some(Speak::Nothing) => Some(String::new()),
            Some(Speak::Words(say)) => Some(self.guide_say("show: speak", say, app.as_deref(), &shown)?),
            Some(Speak::Recorded(r)) => match &r.words {
                Some(say) => Some(self.guide_say("show: speak: words", say, app.as_deref(), &shown)?),
                None => None,
            },
        };
        if let Some(speak @ Speak::Recorded(_)) = &show.speak {
            let locale = self.guide_locale();
            showing.recording = speak.recording(&locale).map(String::from);
            if showing.recording.is_none() && opts.video {
                let said = format!("the guide has no recording in {locale} for “{words}”");
                self.flow_log(rehearse_protocol::LogLevel::Warning, said);
            }
        }

        let mut taken = None;
        let mut note = None;
        if app.is_none() {
            all_covered(&blur)?;
        }
        if let Some(app) = &app {
            // For a video the screen as it is: the animation draws its own highlight.
            let marks = if opts.video { None } else { found.as_ref() };
            let marked = match self.guide_picture(app, &mut blur).await {
                Ok(shown) => Self::guide_marked(shown, marks, opts.crop && !opts.video),
                Err(e) => Err(e),
            };
            match marked {
                Ok((png, shown)) => {
                    // For a video, the screen after may be the one that has it.
                    if !opts.video {
                        all_covered(&blur)?;
                    }
                    if shown.blank {
                        note = Some("The system keeps this screen out of pictures, so it shows black here.".into());
                    }
                    taken = Some((app.clone(), png, shown));
                }
                // A selector that can't be looked for is the flow's to put right, not a picture gone wrong.
                Err(e) if matches!(e.code, ErrorCode::BadFlow | ErrorCode::ScriptError) => return Err(e),
                Err(e) => note = Some(format!("No picture: {}", e.message)),
            }
        }
        let several = self.flow.all_apps().len() > 1;
        let on = app.clone().filter(|a| several && !is_system(a));
        let scale = taken.as_ref().map_or(1.0, |(_, _, shown)| shown.scale);
        let told = Event::GuideStep {
            flow: self.index,
            step: path.to_vec(),
            app: on,
            words,
            picture: None,
            note,
            rect: found.as_ref().map(|e| scaled(e.rect, scale)),
            verb: step.kind.verb().to_string(),
            typed: typed.filter(|_| matches!(step.kind, StepKind::SetText(_) | StepKind::Type(_))),
            show: showing,
        };
        let Some((app, png, shown)) = taken else {
            self.guide_tell(path, None, told);
            return Ok(());
        };
        let held = if all_covered(&blur).is_ok() {
            self.guide_tell(path, Some(png), told);
            None
        } else {
            Some((png, Box::new(told)))
        };
        if opts.video {
            self.guide.after = Some(Before { app, path: path.to_vec(), shown, blur, held });
        }
        Ok(())
    }

    /// Tells the guide of a step, with its picture when it has one.
    fn guide_tell(&mut self, path: &[usize], png: Option<Vec<u8>>, mut step: Event) {
        let named = png.map(|png| self.guide_artifact(path, "", png));
        if let Event::GuideStep { picture, rect, .. } = &mut step {
            // A place in a picture there is none of is no place.
            *rect = rect.filter(|_| named.is_some());
            *picture = named;
        }
        self.bus.emit(step);
    }

    /// For a video, the screen once the step has acted: the new screen the
    /// animation fades to. Only after a step the guide pictured before.
    /// Fails when neither picture had what the step's `blur` names. A step that did not act has no
    /// screen after, and what it blurs may still be on the one before.
    pub(crate) async fn guide_after(&mut self, path: &[usize], acted: bool) -> Result<(), Failure> {
        let Some(mut before) = self.guide.after.take().filter(|b| b.path == path) else { return Ok(()) };
        if !acted {
            if let Some((_, step)) = before.held {
                self.guide_tell(path, None, *step);
            }
            return Ok(());
        }
        let _ = self.settle(&before.app, Duration::from_secs(3)).await;
        let shown = self.guide_picture(&before.app, &mut before.blur).await;
        let covered = all_covered(&before.blur);
        if let Some((png, step)) = before.held {
            self.guide_tell(path, covered.is_ok().then_some(png), *step);
        }
        covered?;
        let Ok(shown) = shown else { return Ok(()) };
        let new_screen = before.shown.left_for(&shown);
        let area = compare(&before.shown.picture, &shown.picture).ok().and_then(|d| d.area);
        let Ok(png) = shown.picture.to_png() else { return Ok(()) };
        let picture = self.guide_artifact(path, "-after", png);
        self.bus.emit(Event::GuideAfter { flow: self.index, step: path.to_vec(), picture, new_screen, area });
        Ok(())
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
    fn guide_words(&mut self, step: &Step, app: Option<&str>, shown: &str, typed: &str) -> Result<String, Failure> {
        match &step.say {
            Some(say) => self.guide_say("say", say, app, shown),
            None => Ok(made_words(step, shown, typed).unwrap_or_default()),
        }
    }

    /// What a step types, or the names of the files it chooses.
    fn guide_typed(&mut self, step: &Step) -> Result<Option<String>, Failure> {
        Ok(match &step.kind {
            StepKind::SetText(a) => Some(self.resolve(&a.to)?),
            StepKind::Type(a) => Some(self.resolve(&a.text)?),
            StepKind::ChooseFile(a) => {
                let mut names = Vec::new();
                for f in &a.files {
                    let f = self.resolve(f)?;
                    names.push(f.rsplit('/').next().unwrap_or(&f).to_string());
                }
                Some(names.join(", "))
            }
            _ => None,
        })
    }

    /// Whether a `blur` covers the element a step touches (with none, the field it types in), or some
    /// of the words it has: a row's may be made of those in it.
    async fn guide_blurs(&mut self, app: &str, el: Option<&Element>, step: &[Blur]) -> Result<bool, Failure> {
        if self.guide.blur.is_empty() && step.is_empty() {
            return Ok(false);
        }
        let tree = self.guide_tree(app, true).await?;
        let Some(el) = el.or_else(|| tree.elements.iter().find(|e| e.states.focused == Some(true))) else {
            return Ok(false);
        };
        let hidden = self.guide_hidden(app, &tree, &mut step.to_vec(), 1.0)?;
        let under = |e: &Element| hidden.iter().any(|h| h.how != Cover::Secret && encloses(h.at, e.rect));
        let words = |e: &Element| [e.label.clone(), e.value.clone()].into_iter().flatten().collect::<Vec<_>>();
        let theirs = words(el);
        Ok(under(el)
            || tree
                .elements
                .iter()
                .filter(|e| under(e) && meet(el.rect, e.rect))
                .flat_map(words)
                .any(|w| !w.trim().is_empty() && theirs.iter().any(|t| t.contains(w.trim()))))
    }

    /// Words a step's `key` gives, in the guide's language, `${label}` the element's own.
    fn guide_say(&mut self, key: &str, say: &Say, app: Option<&str>, shown: &str) -> Result<String, Failure> {
        let locale = self.guide_locale();
        let raw = match say {
            Say::Words(w) => w.clone(),
            Say::PerLanguage(by) => rehearse_flow::pick_language(by, &locale).unwrap_or_default().to_string(),
            Say::Key(t) => {
                let texts = app.and_then(|a| self.match_cx(a).0);
                texts.and_then(|all| all.words(t, Some(&locale)).map(String::from)).ok_or_else(|| {
                    fail(
                        ErrorCode::BadFlow,
                        format!("`{key}: {{ t: {t} }}`: the app's translation files have no `{t}`"),
                    )
                })?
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

    /// Whether the guide's pictures have something to cover, on any step.
    fn guide_hides(&self) -> bool {
        !self.guide.blur.is_empty() || !self.bus.secrets().is_empty()
    }

    /// The screen as the reader sees it, its secrets covered and its `blur`s, those of the whole
    /// guide and those of the step, blurred; for a video, finer than the screen where the driver
    /// can draw it so.
    async fn guide_picture(&mut self, app: &str, blur: &mut [Blur]) -> Result<Shown, Failure> {
        let video = self.opts.guide.is_some_and(|g| g.video);
        let hides = self.guide_hides() || !blur.is_empty();
        // What is on the screen now: the tree a step last read may be from before it acted.
        let mut tree = match self.guide_tree(app, video || hides).await {
            // With no tree there is no telling what to cover, so there is no picture either.
            Err(e) if hides => return Err(e),
            tree => tree.unwrap_or_default(),
        };
        let d = self.driver(app)?;
        let screen = d.hello().screen;
        let fine = f64::from(FINE.max(self.guide.size));
        let finer = (fine / screen.width.max(screen.height).max(1.0)).round().clamp(1.0, FINEST);
        let until = tokio::time::Instant::now() + STILL_IN;
        let (shot, mut hidden) = loop {
            let shot = self.call(app, CALL_LIMIT * 2, d.screenshot_at(if video { finer } else { 1.0 })).await?;
            if !hides {
                break (shot, Vec::new());
            }
            // What is to be covered may be moving, and be pictured where no tree has it: only where it
            // was the same before the picture and after it is it known to be there in it.
            let since = self.guide_tree(app, true).await?;
            let hidden = self.guide_hidden(app, &tree, blur, shot.scale)?;
            let still = hidden == self.guide_hidden(app, &since, blur, shot.scale)?;
            tree = since;
            if still {
                break (shot, hidden);
            }
            if tokio::time::Instant::now() >= until {
                return Err(not_pictured("what it is to cover kept moving".into()));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let holds = tree
            .elements
            .iter()
            .filter(|e| !e.hidden)
            .filter_map(|e| e.id.clone().or_else(|| e.label.clone()))
            .collect();
        let mut picture = Picture::from_png(&shot.png).map_err(not_pictured)?;
        let blank = picture.is_blank();
        if hides {
            // What the last picture had covered and still shows, the tree saying nothing of it: a page
            // behind a dialog. By how it looks, for the dialog may have an element of the same name.
            if let Some(last) = self.guide.last.get(app) {
                for h in &last.hidden {
                    let at = scaled(h.at, shot.scale / last.scale);
                    let known = hidden.iter().any(|x| x.how == h.how && encloses(x.at, at));
                    if !known && remains(&last.picture, &picture, h.at) {
                        hidden.push(Hidden { at, how: h.how });
                    }
                }
            }
            let last = Last { picture: picture.clone(), scale: shot.scale, hidden: hidden.clone() };
            self.guide.last.insert(app.to_string(), last);
            for h in hidden.iter().filter(|h| h.how != Cover::Secret) {
                picture.blur(h.at, shot.scale);
            }
            for h in hidden.iter().filter(|h| h.how == Cover::Secret) {
                picture.fill(h.at, [40, 40, 40, 255]);
            }
        }
        Ok(Shown { picture, scale: shot.scale, blank, holds })
    }

    async fn guide_tree(&mut self, app: &str, needed: bool) -> Result<Tree, Failure> {
        if needed { self.tree(app).await } else { Ok(Tree::default()) }
    }

    /// What of a tree a picture must not show, in the picture's pixels.
    fn guide_hidden(&mut self, app: &str, tree: &Tree, step: &mut [Blur], scale: f64) -> Result<Vec<Hidden>, Failure> {
        let secrets = self.bus.secrets();
        let shows = |e: &&Element| {
            let text = [e.label.as_deref(), e.value.as_deref(), e.hint.as_deref()];
            text.iter().flatten().any(|t| secrets.iter().any(|s| t.contains(s.as_str())))
        };
        let covered = |how: Cover, at: Rect| Hidden { at: scaled(at, scale), how };
        let mut out: Vec<Hidden> = tree.elements.iter().filter(shows).map(|e| covered(Cover::Secret, e.rect)).collect();
        let (texts, locale) = self.match_cx(app);
        let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
        let mut whole = self.guide.blur.clone();
        for (list, how) in [(&mut whole[..], Cover::Blur), (step, Cover::StepBlur)] {
            for b in list {
                let sel = self.resolve_selector(&b.of)?;
                for e in
                    find(tree, &sel, cx, false).map_err(|e| fail(ErrorCode::BadFlow, format!("`blur`: {}", e.0)))?
                {
                    b.covered = true;
                    // A little more than the element: words may reach past its edges.
                    let r = e.rect;
                    let at = Rect { x: r.x - 2.0, y: r.y - 2.0, width: r.width + 4.0, height: r.height + 4.0 };
                    out.push(covered(how, at));
                }
            }
        }
        self.guide.blur = whole;
        Ok(out)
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

/// Whether `inner` is within `outer`, but for a hair.
fn encloses(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x - 1.0
        && inner.y >= outer.y - 1.0
        && inner.x + inner.width <= outer.x + outer.width + 1.0
        && inner.y + inner.height <= outer.y + outer.height + 1.0
}

/// Whether two rectangles have a part in common.
fn meet(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// A step's `blur` that names nothing on its pictures would leave in what it was written to cover.
fn all_covered(blur: &[Blur]) -> Result<(), Failure> {
    match blur.iter().find(|b| !b.covered) {
        None => Ok(()),
        Some(b) => {
            let sel = b.of.describe();
            Err(fail(
                ErrorCode::NoMatch,
                format!("`blur: {sel}` is on none of the step's pictures: nothing was covered"),
            ))
        }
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
        .or_else(|| element_role(e))
        .unwrap_or_default()
}

/// What an element is, for one with no words to say.
fn element_role(e: &Element) -> Option<String> {
    e.role.as_ref().map(|r| format!("the {r}"))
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
