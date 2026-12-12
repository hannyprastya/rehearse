use std::time::Duration;

use tokio::time::Instant;

use rehearse_flow::steps::{Direction, DoubleTap, LongPress, PointSpec, Scroll, Swipe, Tap};
use rehearse_flow::{Selector, Step};
use rehearse_protocol::{Action, Direction as Dir, ErrorCode, NodeId, Point};

use crate::pipeline::{CALL_LIMIT, Done, StepResult, Want};
use crate::run::{FlowRun, fail};
use crate::select;

/// Where a tap-like step lands: a node, or a point.
async fn target(
    run: &mut FlowRun<'_>,
    step: &Step,
    sel: &Selector,
    point: Option<PointSpec>,
) -> Result<(Option<NodeId>, Option<Point>, Option<String>), rehearse_ports::events::Failure> {
    let app = run.app_name(step)?;
    if sel.is_empty() {
        let size = run.driver(&app)?.hello().screen;
        let p = point
            .map(|p| p.resolve(0.0, 0.0, size.width, size.height))
            .unwrap_or((size.width / 2.0, size.height / 2.0));
        return Ok((None, Some(Point { x: p.0, y: p.1 }), None));
    }
    let timeout = run.timeout(step);
    let el = run
        .wait_for(&app, sel, Want::One, timeout)
        .await?
        .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
    let described = Some(select::describe(&el));
    match point {
        None => Ok((Some(el.node), None, described)),
        Some(p) => {
            let r = el.rect;
            let (x, y) = p.resolve(r.x, r.y, r.width, r.height);
            Ok((None, Some(Point { x, y }), described))
        }
    }
}

async fn act(run: &mut FlowRun<'_>, step: &Step, action: Action) -> Result<(), rehearse_ports::events::Failure> {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT * 2, d.act(action)).await
}

pub(super) async fn tap(run: &mut FlowRun<'_>, step: &Step, a: &Tap) -> StepResult {
    let (node, point, element) = target(run, step, &a.selector, a.point).await?;
    act(run, step, Action::Tap { node, point }).await?;
    Ok(Done { element, ..Done::default() })
}

pub(super) async fn double_tap(run: &mut FlowRun<'_>, step: &Step, a: &DoubleTap) -> StepResult {
    let (node, point, element) = target(run, step, &a.selector, a.point).await?;
    act(run, step, Action::DoubleTap { node, point }).await?;
    Ok(Done { element, ..Done::default() })
}

pub(super) async fn long_press(run: &mut FlowRun<'_>, step: &Step, a: &LongPress) -> StepResult {
    let (node, point, element) = target(run, step, &a.selector, a.point).await?;
    let duration_ms = a.duration.map(|d| d.0.as_millis() as u64);
    act(run, step, Action::LongPress { node, point, duration_ms }).await?;
    Ok(Done { element, ..Done::default() })
}

/// A swipe's two points, from what the step says and the screen's size.
fn swipe_points(direction: Direction, from: Option<Point>, width: f64, height: f64) -> (Point, Point) {
    let start = from.unwrap_or(match direction {
        Direction::Up => Point { x: width * 0.5, y: height * 0.7 },
        Direction::Down => Point { x: width * 0.5, y: height * 0.3 },
        Direction::Left => Point { x: width * 0.8, y: height * 0.5 },
        Direction::Right => Point { x: width * 0.2, y: height * 0.5 },
    });
    let (dx, dy) = match direction {
        Direction::Up => (0.0, -0.4 * height),
        Direction::Down => (0.0, 0.4 * height),
        Direction::Left => (-0.6 * width, 0.0),
        Direction::Right => (0.6 * width, 0.0),
    };
    let end = Point { x: (start.x + dx).clamp(0.0, width), y: (start.y + dy).clamp(0.0, height) };
    (start, end)
}

pub(super) async fn swipe(run: &mut FlowRun<'_>, step: &Step, a: &Swipe) -> StepResult {
    let app = run.app_name(step)?;
    let size = run.driver(&app)?.hello().screen;
    let mut element = None;
    let (from, to) = match (a.direction, a.start, a.end) {
        (Some(dir), _, _) => {
            let from = match &a.from {
                Some(sel) => {
                    let timeout = run.timeout(step);
                    let el = run
                        .wait_for(&app, sel, Want::One, timeout)
                        .await?
                        .ok_or_else(|| fail(ErrorCode::NoMatch, "nothing matched"))?;
                    element = Some(select::describe(&el));
                    Some(el.rect.center())
                }
                None => None,
            };
            swipe_points(dir, from, size.width, size.height)
        }
        (None, Some(s), Some(e)) => {
            let s = s.resolve(0.0, 0.0, size.width, size.height);
            let e = e.resolve(0.0, 0.0, size.width, size.height);
            (Point { x: s.0, y: s.1 }, Point { x: e.0, y: e.1 })
        }
        _ => return Err(fail(ErrorCode::BadFlow, "a swipe needs a direction, or start and end")),
    };
    let duration_ms = a.duration.map(|d| d.0.as_millis() as u64).unwrap_or(400);
    act(run, step, Action::Swipe { from, to, duration_ms }).await?;
    Ok(Done { element, ..Done::default() })
}

fn dir(d: Direction) -> Dir {
    match d {
        Direction::Up => Dir::Up,
        Direction::Down => Dir::Down,
        Direction::Left => Dir::Left,
        Direction::Right => Dir::Right,
    }
}

/// What is on screen, to tell when scrolling has stopped moving anything.
fn signature(t: &rehearse_protocol::Tree) -> Vec<(u64, i64, i64, bool)> {
    t.elements.iter().map(|e| (e.node.0, e.rect.x as i64, e.rect.y as i64, e.hidden)).collect()
}

pub(super) async fn scroll(run: &mut FlowRun<'_>, step: &Step, a: &Scroll) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let node =
        if a.area.is_empty() { None } else { run.wait_for(&app, &a.area, Want::One, timeout).await?.map(|e| e.node) };
    let action = Action::Scroll { node, direction: dir(a.direction) };
    let Some(until) = &a.until else {
        act(run, step, action).await?;
        return Ok(Done::default());
    };
    let deadline = Instant::now() + timeout;
    let mut last = None;
    let mut still = 0;
    loop {
        // Look once (a zero wait), then scroll.
        if let Ok(Some(el)) = run.wait_for(&app, until, Want::Any, Duration::ZERO).await {
            return Ok(Done { element: Some(select::describe(&el)), ..Done::default() });
        }
        let tree = run.tree(&app).await?;
        let sig = signature(&tree);
        if last.as_ref() == Some(&sig) {
            still += 1;
            if still >= 2 {
                return Err(fail(
                    ErrorCode::NoMatch,
                    format!("scrolled {:?} to the end, and `{}` never showed", a.direction, until.describe())
                        .to_lowercase(),
                ));
            }
        } else {
            still = 0;
        }
        last = Some(sig);
        if Instant::now() >= deadline {
            return Err(fail(
                ErrorCode::NoMatch,
                format!("`{}` did not show within the step's timeout of scrolling", until.describe()),
            ));
        }
        act(run, step, action.clone()).await?;
        let d = run.driver(&app)?;
        let budget = run.opts.workspace.timeouts.settle.0;
        let _ = run.call(&app, budget + CALL_LIMIT, d.settle(budget)).await?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn swipes_stay_on_screen() {
        let (s, e) = swipe_points(Direction::Up, None, 400.0, 600.0);
        assert!(s.y > e.y && e.y >= 0.0);
        let (s, e) = swipe_points(Direction::Left, Some(Point { x: 50.0, y: 100.0 }), 400.0, 600.0);
        assert_eq!(s, Point { x: 50.0, y: 100.0 });
        assert_eq!(e.x, 0.0, "clamped to the screen's edge");
    }
}
