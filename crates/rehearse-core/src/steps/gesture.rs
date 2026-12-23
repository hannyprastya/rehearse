use std::time::Duration;

use tokio::time::Instant;

use rehearse_flow::steps::{Direction, DoubleTap, LongPress, PointSpec, Scroll, Swipe, Tap};
use rehearse_flow::{Selector, Step};
use rehearse_ports::events::Failure;
use rehearse_protocol::{Action, Direction as Dir, ErrorCode, NodeId, Point, Rect};

use crate::pipeline::{CALL_LIMIT, Done, StepResult, Want};
use crate::run::{FlowRun, fail};
use crate::select::{MatchCx, Nearest};

/// Touches the one element a selector names, or a point of it, or with no selector a point of the
/// screen: its centre, when none is given.
async fn touch(
    run: &mut FlowRun<'_>,
    step: &Step,
    sel: &Selector,
    point: Option<PointSpec>,
    action: impl Fn(Option<NodeId>, Option<Point>) -> Action + Send + Sync,
) -> StepResult {
    let app = run.app_name(step)?;
    let at = |p: PointSpec, r: Rect| {
        let (x, y) = p.resolve(r.x, r.y, r.width, r.height);
        Some(Point { x, y })
    };
    if sel.is_empty() {
        let size = run.driver(&app)?.hello().screen;
        let screen = Rect { x: 0.0, y: 0.0, width: size.width, height: size.height };
        let p = point.map_or(Some(screen.center()), |p| at(p, screen));
        run.act(&app, action(None, p)).await?;
        return Ok(Done::default());
    }
    let timeout = run.timeout(step);
    let el = run
        .act_on(&app, step, sel, timeout, |el| match point {
            None => action(Some(el.node), None),
            Some(p) => action(None, at(p, el.rect)),
        })
        .await?;
    Ok(Done { element: Some(run.describe(&el)), ..Done::default() })
}

pub(super) async fn tap(run: &mut FlowRun<'_>, step: &Step, a: &Tap) -> StepResult {
    touch(run, step, &a.selector, a.point, |node, point| Action::Tap { node, point }).await
}

pub(super) async fn double_tap(run: &mut FlowRun<'_>, step: &Step, a: &DoubleTap) -> StepResult {
    touch(run, step, &a.selector, a.point, |node, point| Action::DoubleTap { node, point }).await
}

pub(super) async fn long_press(run: &mut FlowRun<'_>, step: &Step, a: &LongPress) -> StepResult {
    let duration_ms = a.duration.map(|d| d.0.as_millis() as u64);
    touch(run, step, &a.selector, a.point, |node, point| Action::LongPress { node, point, duration_ms }).await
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
    let duration_ms = a.duration.map(|d| d.0.as_millis() as u64).unwrap_or(400);
    let (from, to) = match (a.direction, a.start, a.end) {
        (Some(dir), _, _) => {
            if let Some(sel) = &a.from {
                let timeout = run.timeout(step);
                let el = run
                    .act_on(&app, step, sel, timeout, |el| {
                        let (from, to) = swipe_points(dir, Some(el.rect.center()), size.width, size.height);
                        Action::Swipe { node: Some(el.node), from, to, duration_ms }
                    })
                    .await?;
                return Ok(Done { element: Some(run.describe(&el)), ..Done::default() });
            }
            swipe_points(dir, None, size.width, size.height)
        }
        (None, Some(s), Some(e)) => {
            let s = s.resolve(0.0, 0.0, size.width, size.height);
            let e = e.resolve(0.0, 0.0, size.width, size.height);
            (Point { x: s.0, y: s.1 }, Point { x: e.0, y: e.1 })
        }
        _ => return Err(fail(ErrorCode::BadFlow, "a swipe needs a direction, or start and end")),
    };
    run.act(&app, Action::Swipe { node: None, from, to, duration_ms }).await?;
    Ok(Done::default())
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

/// Scrolls once: the area the step names, else the screen. The area is found the first time, and
/// again when it was replaced since (`stale_ref`), as a list built anew by its own scrolling.
async fn scroll_once(
    run: &mut FlowRun<'_>,
    app: &str,
    step: &Step,
    a: &Scroll,
    area: &mut Option<NodeId>,
    timeout: Duration,
) -> Result<(), Failure> {
    let action = |node| Action::Scroll { node, direction: dir(a.direction) };
    if a.area.is_empty() {
        return run.act(app, action(None)).await;
    }
    if area.is_some() {
        match run.act(app, action(*area)).await {
            Err(f) if f.code == ErrorCode::StaleRef && a.area.reference.is_none() => {}
            done => return done,
        }
    }
    *area = Some(run.act_on(app, step, &a.area, timeout, |e| action(Some(e.node))).await?.node);
    Ok(())
}

pub(super) async fn scroll(run: &mut FlowRun<'_>, step: &Step, a: &Scroll) -> StepResult {
    let app = run.app_name(step)?;
    let timeout = run.timeout(step);
    let mut area = None;
    let Some(until) = &a.until else {
        scroll_once(run, &app, step, a, &mut area, timeout).await?;
        return Ok(Done::default());
    };
    if !a.area.is_empty() {
        area = run.wait_for(&app, &a.area, Want::One, timeout).await?.map(|e| e.node);
    }
    let deadline = Instant::now() + timeout;
    // With its variables in, for what comes near it.
    let wanted = run.resolve_selector(until)?;
    let (texts, locale) = run.match_cx(&app);
    let cx = MatchCx { texts: texts.as_ref(), locale: locale.as_deref() };
    let mut nearest = Nearest::default();
    let mut last = None;
    let mut still = 0;
    loop {
        // Look once (a zero wait), then scroll.
        match run.wait_for(&app, until, Want::Any, Duration::ZERO).await {
            Ok(Some(el)) => return Ok(Done { element: Some(run.describe(&el)), ..Done::default() }),
            Ok(None) => {}
            Err(f) if f.code == ErrorCode::NoMatch => {}
            Err(f) => return Err(f),
        }
        let tree = run.tree(&app).await?;
        nearest.add(&tree, &wanted, cx, &|e| run.describe(e));
        let sig = signature(&tree);
        if last.as_ref() == Some(&sig) {
            still += 1;
            if still >= 2 {
                let way = format!("{:?}", a.direction).to_lowercase();
                return Err(Failure {
                    code: ErrorCode::NoMatch,
                    message: format!("scrolled {way} to the end, and `{}` never showed", until.describe()),
                    nearest: nearest.into_words(),
                    said: Vec::new(),
                });
            }
        } else {
            still = 0;
        }
        last = Some(sig);
        if Instant::now() >= deadline {
            return Err(Failure {
                code: ErrorCode::NoMatch,
                message: format!("`{}` did not show within the step's timeout of scrolling", until.describe()),
                nearest: nearest.into_words(),
                said: Vec::new(),
            });
        }
        let left = deadline.saturating_duration_since(Instant::now());
        scroll_once(run, &app, step, a, &mut area, left).await?;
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
