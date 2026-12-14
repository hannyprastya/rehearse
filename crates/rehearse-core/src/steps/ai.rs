//! `ai:` steps: the model the workspace names judges the screen, from its
//! picture and its elements. What was asked, the picture sent and the answer
//! go into the results beside the step. `--no-ai` skips them.

use rehearse_flow::Step;
use rehearse_flow::steps::Ai;
use rehearse_ports::events::{ArtifactKind, Failure};
use rehearse_protocol::{ErrorCode, Tree};
use serde_json::{Value, json};

use crate::ai::{Question, SYSTEM, ask};
use crate::picture::Picture;
use crate::pipeline::{CALL_LIMIT, Done, StepResult, path_text};
use crate::run::{FlowRun, fail};
use crate::select;

/// The question for each form, and the JSON its answer must be.
fn question(a: &Ai, words: &str) -> Question {
    let reason =
        json!({ "type": "string", "description": "Why, in a sentence a tester can check against the picture" });
    match a {
        Ai::See(_) => Question {
            system: SYSTEM.into(),
            text: format!("Is this true of the screen? {words}"),
            schema: json!({
                "type": "object",
                "properties": { "holds": { "type": "boolean" }, "reason": reason },
                "required": ["holds", "reason"],
                "additionalProperties": false,
            }),
        },
        Ai::NoDefects => Question {
            system: SYSTEM.into(),
            text: "Does the screen show a defect a person would notice: text cut off or running out of its \
                   space, elements overlapping, text too small or faint to read, untranslated or placeholder text \
                   (a key such as `home.title`, or words in another language than the rest), or a broken image? \
                   List each; an empty list when there is none."
                .into(),
            schema: json!({
                "type": "object",
                "properties": {
                    "defects": { "type": "array", "items": {
                        "type": "object",
                        "properties": { "what": { "type": "string" } },
                        "required": ["what"],
                        "additionalProperties": false,
                    } },
                    "reason": reason,
                },
                "required": ["defects", "reason"],
                "additionalProperties": false,
            }),
        },
        Ai::Read { .. } => Question {
            system: SYSTEM.into(),
            text: format!("Read this off the screen: {words}. If it is not there, say it is not found."),
            schema: json!({
                "type": "object",
                "properties": { "found": { "type": "boolean" }, "value": { "type": "string" }, "reason": reason },
                "required": ["found", "value", "reason"],
                "additionalProperties": false,
            }),
        },
    }
}

/// What the answer means for the step: passed (with a value read), or why not.
pub(crate) fn verdict(a: &Ai, answer: &Value) -> Result<Option<String>, String> {
    let reason = answer.get("reason").and_then(Value::as_str).unwrap_or("no reason given");
    match a {
        Ai::See(t) => match answer.get("holds").and_then(Value::as_bool) {
            Some(true) => Ok(None),
            Some(false) => Err(format!("the model finds it not true that {}: {reason}", t.0)),
            None => Err("the model's answer says neither yes nor no".into()),
        },
        Ai::NoDefects => {
            let defects: Vec<&str> = answer
                .get("defects")
                .and_then(Value::as_array)
                .map(|d| d.iter().filter_map(|x| x.get("what").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            if defects.is_empty() { Ok(None) } else { Err(format!("the model sees defects: {}", defects.join("; "))) }
        }
        Ai::Read { what, .. } => match (answer.get("found").and_then(Value::as_bool), answer.get("value")) {
            (Some(true), Some(Value::String(v))) => Ok(Some(v.clone())),
            _ => Err(format!("the model finds no {} on the screen: {reason}", what.0)),
        },
    }
}

/// The app's picture as a model may see it: every element whose words hold a secret painted over.
pub(crate) async fn covered_picture(run: &FlowRun<'_>, app: &str, tree: &Tree) -> Result<Vec<u8>, Failure> {
    let d = run.driver(app)?;
    let png = run.call(app, CALL_LIMIT * 2, d.screenshot()).await?;
    let secrets = run.bus.secrets();
    let bad = |e: String| fail(ErrorCode::Internal, format!("the picture for the model: {e}"));
    let mut pic = Picture::from_png(&png).map_err(bad)?;
    for e in &tree.elements {
        let text = [e.label.as_deref(), e.value.as_deref()];
        if text.iter().flatten().any(|t| secrets.iter().any(|s| !s.is_empty() && t.contains(s.as_str()))) {
            pic.fill(e.rect, [40, 40, 40, 255]);
        }
    }
    pic.to_png().map_err(bad)
}

pub(super) async fn ai(run: &mut FlowRun<'_>, step: &Step, a: &Ai, path: &[usize]) -> StepResult {
    if run.opts.no_ai {
        return Ok(Done { skipped: true, ..Done::default() });
    }
    let spec = run.opts.workspace.ai.clone().unwrap_or_default();
    let key = crate::ai::key(&spec).map_err(|e| fail(ErrorCode::BadFlow, e))?;
    let words = match a {
        Ai::See(t) | Ai::Read { what: t, .. } => run.resolve(t)?,
        Ai::NoDefects => String::new(),
    };

    // The screen as the model sees it: its picture, secrets covered, and its elements, secrets masked.
    let app = run.app_name(step)?;
    let tree = run.tree(&app).await?;
    let png = covered_picture(run, &app, &tree).await?;
    let elements: Vec<String> = tree
        .elements
        .iter()
        .filter(|e| !e.hidden)
        .map(|e| select::describe(&crate::view::masked(e, &|s| run.bus.mask_text(s))))
        .collect();
    let elements = run.bus.mask_text(&elements.join("\n"));

    let q = question(a, &words);
    let base = format!("{}/ai/{}", run.slug, path_text(path));
    run.artifact(path, format!("{base}.png"), ArtifactKind::Screenshot, png.clone());
    let (model, answer) = ask(&spec, key.as_deref(), &png, &elements, &q)
        .await
        .map_err(|e| fail(ErrorCode::HttpFailed, format!("`ai`: {e}")))?;
    let record = json!({ "model": model, "question": q.text, "elements": elements, "answer": answer });
    run.artifact(
        path,
        format!("{base}.json"),
        ArtifactKind::Step,
        serde_json::to_vec_pretty(&record).unwrap_or_default(),
    );
    let reason = answer.get("reason").and_then(Value::as_str).unwrap_or("").to_string();
    run.note(path, format!("{model}: {reason}"));
    match verdict(a, &answer) {
        Ok(Some(value)) => {
            if let Ai::Read { into, .. } = a {
                run.capture(into, Value::String(value));
            }
            Ok(Done::default())
        }
        Ok(None) => Ok(Done::default()),
        Err(why) => Err(fail(ErrorCode::CheckFailed, why)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use rehearse_flow::Text;

    #[test]
    fn an_answer_passes_or_fails_the_step_as_its_form_says() {
        let see = Ai::See(Text("two items".into()));
        assert_eq!(verdict(&see, &json!({ "holds": true, "reason": "r" })).unwrap(), None);
        assert!(verdict(&see, &json!({ "holds": false, "reason": "one item" })).unwrap_err().contains("one item"));
        assert_eq!(verdict(&Ai::NoDefects, &json!({ "defects": [], "reason": "r" })).unwrap(), None);
        let cut = json!({ "defects": [{ "what": "Pay is cut off" }], "reason": "r" });
        assert!(verdict(&Ai::NoDefects, &cut).unwrap_err().contains("Pay is cut off"));
        let read = Ai::Read { what: Text("the order number".into()), into: "order".into() };
        let found = json!({ "found": true, "value": "A-42", "reason": "r" });
        assert_eq!(verdict(&read, &found).unwrap().as_deref(), Some("A-42"));
        assert!(verdict(&read, &json!({ "found": false, "value": "", "reason": "none" })).is_err());
    }

    #[test]
    fn each_form_asks_for_a_reason() {
        for a in [Ai::See(Text("x".into())), Ai::NoDefects, Ai::Read { what: Text("y".into()), into: "v".into() }] {
            let q = question(&a, "x");
            assert!(q.schema["required"].as_array().unwrap().iter().any(|r| r == "reason"));
        }
    }
}
