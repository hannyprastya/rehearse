use rehearse_flow::steps::{MatchScreenshot, NotSee, Read, Screenshot, See};
use rehearse_flow::{Selector, Step};
use rehearse_ports::events::{ArtifactKind, Failure};
use rehearse_protocol::ErrorCode;

use crate::picture::{Picture, compare};
use crate::pipeline::{CALL_LIMIT, Done, StepResult, Want};
use crate::run::{FlowRun, fail};
use crate::select;

pub(super) async fn see(run: &mut FlowRun<'_>, step: &Step, a: &See) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let el = run.wait_for(&app, &a.selector, Want::Any, timeout).await?;
    Ok(Done { element: el.as_ref().map(select::describe), ..Done::default() })
}

pub(super) async fn not_see(run: &mut FlowRun<'_>, step: &Step, a: &NotSee) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    run.wait_for(&app, &a.selector, Want::None, timeout).await?;
    Ok(Done::default())
}

pub(super) async fn read(run: &mut FlowRun<'_>, step: &Step, a: &Read) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let el = run
        .wait_for(&app, &a.selector, Want::One, timeout)
        .await?
        .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
    let shown = el.shown().unwrap_or_default().to_string();
    run.capture(&a.into, serde_json::Value::String(shown));
    Ok(Done { element: Some(select::describe(&el)), ..Done::default() })
}

/// The screen as a PNG, or cut to the element `of` finds; and what was found.
async fn picture_of(
    run: &mut FlowRun<'_>,
    step: &Step,
    of: Option<&Selector>,
) -> Result<(Vec<u8>, Option<String>), Failure> {
    let app = run.app_name(step)?;
    let found = match of {
        Some(sel) => {
            let timeout = run.timeout(step);
            let el = run
                .wait_for(&app, sel, Want::One, timeout)
                .await?
                .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
            Some(el)
        }
        None => None,
    };
    let d = run.driver(&app)?;
    let png = run.call(&app, CALL_LIMIT * 2, d.screenshot()).await?;
    let Some(el) = found else { return Ok((png, None)) };
    let bad = |e: String| fail(ErrorCode::Internal, format!("cutting the picture to the element: {e}"));
    let cut = Picture::from_png(&png).map_err(bad)?.crop(el.rect).map_err(bad)?.to_png().map_err(bad)?;
    Ok((cut, Some(select::describe(&el))))
}

pub(super) async fn screenshot(run: &mut FlowRun<'_>, step: &Step, a: &Screenshot, path: &[usize]) -> StepResult {
    let (png, element) = picture_of(run, step, a.of.as_ref()).await?;
    let file = format!("{}/screenshots/{}.png", run.slug, a.name);
    run.artifact(path, file, ArtifactKind::Screenshot, png);
    Ok(Done { element, ..Done::default() })
}

/// The screen, or an element, compared with the picture kept beside the flow
/// (`screenshots/<name>.png`), which the first run keeps.
pub(super) async fn match_screenshot(
    run: &mut FlowRun<'_>,
    step: &Step,
    a: &MatchScreenshot,
    path: &[usize],
) -> StepResult {
    let (png, element) = picture_of(run, step, a.of.as_ref()).await?;
    let folder = run.opts.base.join(&run.file).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let kept_file = folder.join("screenshots").join(format!("{}.png", a.name));
    let shown = format!("screenshots/{}.png", a.name);
    let Ok(kept) = std::fs::read(&kept_file) else {
        // The first run: this picture is the one to match from now on.
        if let Some(dir) = kept_file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| fail(ErrorCode::Internal, format!("{shown}: {e}")))?;
        }
        std::fs::write(&kept_file, &png).map_err(|e| fail(ErrorCode::Internal, format!("{shown}: {e}")))?;
        run.note(path, format!("kept {shown} beside the flow, to match from now on: keep it with the flow"));
        run.artifact(path, format!("{}/screenshots/{}.png", run.slug, a.name), ArtifactKind::Screenshot, png);
        return Ok(Done { element, ..Done::default() });
    };
    let bad = |e: String| fail(ErrorCode::Internal, format!("{shown}: {e}"));
    let kept = Picture::from_png(&kept).map_err(bad)?;
    let now = Picture::from_png(&png).map_err(bad)?;
    run.artifact(path, format!("{}/screenshots/{}.png", run.slug, a.name), ArtifactKind::Screenshot, png);
    let d = compare(&kept, &now)
        .map_err(|e| fail(ErrorCode::CheckFailed, format!("`{}` doesn't match {shown}: {e}", a.name)))?;
    if d.percent > a.tolerance {
        if let Ok(diff) = d.picture.to_png() {
            run.artifact(path, format!("{}/screenshots/{}.diff.png", run.slug, a.name), ArtifactKind::Screenshot, diff);
        }
        return Err(fail(
            ErrorCode::CheckFailed,
            format!(
                "`{}` differs from {shown} in {:.2}% of its pixels (tolerance {}%): the new picture and `{}.diff.png`, the differences in red, are in the results; delete {shown} to keep the new one",
                a.name, d.percent, a.tolerance, a.name
            ),
        ));
    }
    Ok(Done { element, ..Done::default() })
}
