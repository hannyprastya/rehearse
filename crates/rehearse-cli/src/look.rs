//! A finished video guide with the YAML as it is now: what `rehearse guide --render` draws, and what
//! Studio shows while a look is chosen, before any of it is saved.

use std::path::{Path, PathBuf};

use rehearse_core::FlowSource;
use rehearse_flow::{Flow, GuideSpec, Say, Speak, Step, Workspace, pick_language};
use rehearse_host::studio::{FinishedGuide, Looked, LookedStep};
use rehearse_ports::events::GuideShow;
use rehearse_results::{Scene, Storyboard};
use serde_json::{Value, json};

use crate::guides::{Asked, Looks, video_guides};
use crate::studio::within;

/// What stands for a secret in a guide's words.
const MASK: &str = "•••";

/// Has a guide's steps shown as their flow's `show:` says now. What only a run knows stays as the run
/// left it: the pictures, with what `blur` covers in them, and words that hold a variable, a secret or
/// the app's own translation.
pub fn show_as_now(board: &mut Storyboard, steps: &[Step]) {
    let locale = board.locale.clone();
    for scene in &mut board.steps {
        let Some((_, step)) = step_of(scene, steps) else { continue };
        let show = step.show.clone().unwrap_or_default();
        let (callout, speak) = (scene.callout.take(), scene.speak.take());
        let say = match &show.speak {
            Some(Speak::Words(say)) => Some(say),
            Some(Speak::Recorded(r)) => r.words.as_ref(),
            Some(Speak::Nothing) | None => None,
        };
        let known = |say: Option<&Say>| say.and_then(|s| words(s, &locale)).map(String::from);
        scene.set_show(&GuideShow {
            zoom: show.zoom,
            hold: show.hold.map(|h| h.0.as_secs_f64()),
            callout: known(show.callout.as_ref()),
            dim: show.dim,
            speak: if show.speak == Some(Speak::Nothing) { Some(String::new()) } else { known(say) },
            recording: show.speak.as_ref().and_then(|s| s.recording(&locale)).map(String::from),
        });
        for (asked, now, then) in [(show.callout.as_ref(), &mut scene.callout, callout), (say, &mut scene.speak, speak)]
        {
            let unknown = asked.is_some() && now.is_none();
            let hidden = matches!((&then, &now), (Some(then), Some(now)) if hides(then, now));
            if unknown || hidden {
                *now = then;
            }
        }
    }
}

/// The step a scene was made from, counted from 1, where the flow still has it there: one of its own, not
/// one inside a `repeat` or a steps file.
fn step_of<'s>(scene: &Scene, steps: &'s [Step]) -> Option<(usize, &'s Step)> {
    let [n] = scene.step[..] else { return None };
    let step = steps.get(n.checked_sub(1)?)?;
    (step.kind.verb() == scene.verb).then_some((n, step))
}

/// Words that need no app to be known.
fn words<'s>(say: &'s Say, locale: &str) -> Option<&'s str> {
    let words = match say {
        Say::Words(w) => w,
        Say::PerLanguage(by) => pick_language(by, locale)?,
        Say::Key(_) => return None,
    };
    (!words.contains("${")).then_some(words)
}

/// Whether `then` is `now` with its secrets hidden: the YAML may spell out what the run's secrets are.
fn hides(then: &str, now: &str) -> bool {
    let mut parts = then.split(MASK);
    let Some(mut rest) = parts.next().and_then(|first| now.strip_prefix(first)) else { return false };
    let mut parts = parts.peekable();
    let any = parts.peek().is_some();
    while let Some(part) = parts.next() {
        rest = match parts.peek() {
            None if rest.ends_with(part) => "",
            None => return false,
            Some(_) => match rest.find(part) {
                Some(at) => &rest[at + part.len()..],
                None => return false,
            },
        };
    }
    any
}

/// The finished video guides under `root`, by their folders from there. One this Rehearse can't draw is left out.
pub fn finished(root: &Path) -> Vec<FinishedGuide> {
    let of = |dir: PathBuf| {
        let board = Storyboard::read(&dir).ok()?;
        let path = dir.strip_prefix(root).ok()?.components().map(|c| c.as_os_str().to_string_lossy());
        Some(FinishedGuide {
            path: path.collect::<Vec<_>>().join("/"),
            title: board.title,
            file: board.file,
            locale: board.locale,
            seconds: board.total,
            video: dir.join("guide.mp4").is_file(),
        })
    };
    video_guides(root).into_iter().filter_map(of).collect()
}

/// A guide drawn in a look that may not be saved yet: its page, in a folder that is gone with this.
#[derive(Debug)]
pub struct Draft {
    pub n: usize,
    page: tempfile::TempDir,
    /// The finished guide, which has the pictures.
    guide: PathBuf,
}

impl Draft {
    /// A file of the page's, its own before the finished guide's.
    pub fn file(&self, path: &str) -> Option<PathBuf> {
        [self.page.path(), &self.guide].into_iter().filter_map(|root| within(root, path)).find(|p| p.is_file())
    }

    /// Draws the guide in `dir` as its flow's text has it, and the workspace `ws`: as `rehearse guide
    /// --render` would, but for the sound, which is made with the video.
    pub fn of(
        n: usize,
        dir: &Path,
        flow: Option<&str>,
        ws: &Workspace,
        base: &Path,
        root: &Path,
    ) -> Result<(Draft, Looked), String> {
        let mut board = Storyboard::read(dir)?;
        let file = board.file.clone();
        let text = match flow {
            Some(text) => text.to_string(),
            None => std::fs::read_to_string(base.join(&file)).map_err(|e| format!("{file}: {e}"))?,
        };
        let flow = Flow::from_yaml_in(&text, ws).map_err(|e| format!("{file}: {e}"))?;
        let (own, ours) = (flow.guide.clone().unwrap_or_default(), ws.guide.clone().unwrap_or_default());
        let mut flows = [FlowSource { file: file.clone(), flow }];
        // Nothing is spoken here, so no key is needed.
        let silent = Asked { no_voice: true, ..Asked::default() };
        let looks = Looks::of(&mut flows, &silent, ws, base, root)?;
        let look = looks.of_flow(&file).cloned().unwrap_or_default();
        let steps = &flows[0].flow.steps;
        show_as_now(&mut board, steps);
        board.set_look(look);
        board.audio = None;
        let page = tempfile::tempdir().map_err(|e| format!("no folder to draw it in: {e}"))?;
        board.write_with(page.path(), dir).map_err(|e| e.to_string())?;
        let looked = Looked {
            n,
            look: serde_json::to_value(own.look().over(&ours.look())).unwrap_or_default(),
            own: spec(&own),
            ours: spec(&ours),
            width: board.width,
            height: board.height,
            seconds: board.total,
            steps: board.steps.iter().map(|s| looked_step(s, steps)).collect(),
        };
        Ok((Draft { n, page, guide: dir.to_path_buf() }, looked))
    }
}

fn looked_step(scene: &Scene, steps: &[Step]) -> LookedStep {
    let from = step_of(scene, steps);
    // Its element pointed out, just before it acts; or what it types, all of it typed.
    let at = scene.start + scene.typing.map_or(scene.act - 0.05, |(_, typed)| typed);
    LookedStep {
        n: scene.n,
        words: scene.text.clone(),
        start: scene.start,
        at: (at.max(scene.start) * 1000.0).round() / 1000.0,
        element: scene.rect.is_some(),
        step: from.map(|(n, _)| n),
        show: from.and_then(|(_, s)| serde_json::to_value(s).ok()?.get("show").cloned()).unwrap_or(json!({})),
    }
}

fn spec(spec: &GuideSpec) -> Value {
    serde_json::to_value(spec).unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A guide of a flow with these steps, as a run left it: a tap, then typing.
    fn board() -> Storyboard {
        let scene = |step: &[usize], verb: &str, text: &str| Scene {
            step: step.to_vec(),
            verb: verb.into(),
            words: text.into(),
            text: text.into(),
            rect: Some(rehearse_protocol::Rect { x: 1.0, y: 2.0, width: 30.0, height: 10.0 }),
            before: Some("01.png".into()),
            ..Scene::default()
        };
        let mut b = Storyboard {
            version: "rehearse-storyboard/1".into(),
            file: "flows/pay.yaml".into(),
            title: "Paying".into(),
            locale: "de-DE".into(),
            steps: vec![scene(&[1], "tap", "Tap Pay."), scene(&[2], "setText", "Enter the PIN.")],
            ..Storyboard::default()
        };
        b.set_look(Default::default());
        b
    }

    fn flow(guide: &str, shows: [&str; 2]) -> String {
        let show = |s: &str| if s.is_empty() { String::new() } else { format!("    show: {s}\n") };
        format!(
            "name: Pay\napp: {{ windows: app.exe }}\n{guide}steps:\n  - tap: {{ id: pay }}\n    say: Tap Pay.\n{}  - setText: \
             {{ id: pin, to: '1' }}\n    say: Enter the PIN.\n{}",
            show(shows[0]),
            show(shows[1])
        )
    }

    fn steps(shows: [&str; 2]) -> Vec<Step> {
        Flow::from_yaml(&flow("", shows)).unwrap().steps
    }

    #[test]
    fn a_finished_guides_steps_are_shown_as_the_flow_says_now() {
        let mut b = board();
        b.steps[1].zoom = Some(3.0);
        show_as_now(
            &mut b,
            &steps(["{ zoom: 2, hold: 2s, dim: true, callout: { en: Card, de: '**Karte**' }, speak: false }", ""]),
        );
        let s = &b.steps[0];
        assert_eq!((s.zoom, s.hold, s.dim), (Some(2.0), Some(2.0), true));
        assert_eq!(s.callout.as_deref(), Some("<strong>Karte</strong>"), "in the guide's language");
        assert_eq!(s.speak.as_deref(), Some(""));
        assert_eq!(b.steps[1].zoom, None, "taken out of the flow");
        show_as_now(&mut b, &steps(["{ speak: { file: pay.wav, words: Jetzt zahlen. } }", ""]));
        assert_eq!(b.steps[0].recording.as_deref(), Some("pay.wav"));
        assert_eq!(b.steps[0].speak.as_deref(), Some("Jetzt zahlen."));
        assert_eq!(b.steps[0].callout, None);
    }

    #[test]
    fn what_only_the_run_knew_stays() {
        let mut b = board();
        b.steps[0].callout = Some("Table 7".into());
        b.steps[0].speak = Some("For ••• now.".into());
        b.steps[1].callout = Some("The PIN is •••.".into());
        let now = steps(["{ callout: 'Table ${n}', speak: { t: pay.hint } }", "{ callout: The PIN is 1234. }"]);
        show_as_now(&mut b, &now);
        assert_eq!(b.steps[0].callout.as_deref(), Some("Table 7"), "a variable");
        assert_eq!(b.steps[0].speak.as_deref(), Some("For ••• now."), "the app's own words");
        assert_eq!(b.steps[1].callout.as_deref(), Some("The PIN is •••."), "a secret, masked");
        show_as_now(&mut b, &steps(["", "{ callout: Four digits }"]));
        assert_eq!(b.steps[1].callout.as_deref(), Some("Four digits"), "other words");
    }

    #[test]
    fn a_step_that_moved_in_the_flow_is_left_as_it_was() {
        let mut b = board();
        b.steps[0].zoom = Some(1.5);
        b.steps[1].step = vec![1, 2];
        b.steps[1].zoom = Some(2.5);
        let mut now = steps(["{ zoom: 3 }", "{ zoom: 3 }"]);
        now.swap(0, 1);
        show_as_now(&mut b, &now);
        assert_eq!((b.steps[0].zoom, b.steps[1].zoom), (Some(1.5), Some(2.5)));
    }

    #[test]
    fn a_mask_stands_for_any_words() {
        for (then, now, is) in [
            ("The PIN is •••.", "The PIN is 1234.", true),
            ("••• and •••", "1 and 2", true),
            ("The PIN is •••.", "The code is 1234.", false),
            ("The PIN is •••.", "The PIN is 1234", false),
            ("The same", "The same", false),
            ("•••", "", true),
        ] {
            assert_eq!(hides(then, now), is, "{then} / {now}");
        }
    }

    #[test]
    fn a_look_is_seen_before_it_is_saved_and_changes_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let (root, guide) = (base.join("guides"), base.join("guides/pay/de-DE"));
        std::fs::create_dir_all(&guide).unwrap();
        std::fs::create_dir_all(base.join("flows")).unwrap();
        std::fs::write(guide.join("01.png"), "a picture").unwrap();
        std::fs::write(base.join("flows/pay.yaml"), flow("", ["", ""])).unwrap();
        board().write(&guide).unwrap();
        let before = std::fs::read(guide.join("storyboard.json")).unwrap();

        let all = finished(&root);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].path.as_str(), all[0].file.as_str()), ("pay/de-DE", "flows/pay.yaml"));
        assert!(!all[0].video);

        let ws = Workspace::from_yaml("guide: { theme: dark, accent: '#112233', voice: { voice: abc } }").unwrap();
        let text = flow("guide: { accent: '#445566', size: square }\n", ["{ zoom: 2 }", ""]);
        let (draft, looked) = Draft::of(3, &guide, Some(&text), &ws, base, &root).unwrap();
        assert_eq!((looked.width, looked.height), (1080, 1080));
        assert_eq!(looked.look["accent"], "#445566");
        assert_eq!(looked.look["theme"], "dark", "the workspace's");
        assert_eq!((&looked.own["theme"], &looked.ours["accent"]), (&Value::Null, &json!("#112233")));
        assert_eq!(looked.steps[0].show, json!({ "zoom": 2.0 }));
        assert_eq!((looked.steps[1].step, looked.steps[1].show.clone()), (Some(2), json!({})));
        assert!(looked.steps[1].at > looked.steps[0].at);
        let mut typed = board().steps.remove(1);
        (typed.start, typed.act, typed.typing) = (10.0, 1.0, Some((1.5, 2.25)));
        assert_eq!(looked_step(&typed, &[]).at, 12.25, "with all of it typed");

        let page = std::fs::read_to_string(draft.file("guide.html").unwrap()).unwrap();
        assert!(page.contains("#445566"));
        assert_eq!(std::fs::read(draft.file("01.png").unwrap()).unwrap(), b"a picture", "the finished guide's");
        assert!(draft.file("../../../flows/pay.yaml").is_none() && draft.file("gone.png").is_none());
        assert_eq!(std::fs::read(guide.join("storyboard.json")).unwrap(), before);

        // With no text of its own, the flow as it is saved.
        let (_, looked) = Draft::of(4, &guide, None, &ws, base, &root).unwrap();
        assert_eq!(looked.look["accent"], "#112233");
        let e = Draft::of(5, &guide, Some(&flow("guide: { accent: red }\n", ["", ""])), &ws, base, &root).unwrap_err();
        assert!(e.contains("`accent: red` is a colour such as"), "{e}");
    }
}
