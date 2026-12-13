//! Steps that change the device around the app: its location, a journey,
//! how it is held, dark mode, the app's window, its gallery; and through the
//! app's driver, the clipboard and the on-screen keyboard. A device that
//! can't do one says so before anything is tried: `unsupported`, by name.

use std::sync::Arc;
use std::time::Duration;

use rehearse_flow::Step;
use rehearse_flow::steps::{AddMedia, Clipboard, DarkMode, Location, Orientation, Place, Travel, Window};
use rehearse_ports::events::Failure;
use rehearse_ports::{Device, DeviceStep};
use rehearse_protocol::{Action, ErrorCode};

use crate::pipeline::{CALL_LIMIT, Done, StepResult};
use crate::run::{FlowRun, fail};

/// How often a journey says where the device is.
const TRAVEL_TICK: Duration = Duration::from_secs(1);

/// The device a step changes: its app's, when it names one with `on:`;
/// else the flow's own, unless the flow is on several and it can't be told.
fn device_for(run: &FlowRun<'_>, step: &Step, what: DeviceStep) -> Result<Arc<dyn Device>, Failure> {
    let device = match step.on.as_deref() {
        Some(app) => run.device_of(app)?,
        None => {
            if run.placement.as_ref().is_some_and(|p| p.distinct().len() > 1) {
                return Err(fail(
                    ErrorCode::BadFlow,
                    format!(
                        "this flow's apps are on several devices, so `{}` needs `on:` naming an app on the one it is for",
                        what.verb()
                    ),
                ));
            }
            run.device()?
        }
    };
    if !device.device_steps().contains(&what) {
        return Err(fail(ErrorCode::Unsupported, format!("`{}` can't be done on {}", what.verb(), device.platform())));
    }
    Ok(device)
}

fn device_failed(verb: &'static str) -> impl Fn(rehearse_ports::DeviceError) -> Failure {
    move |e| fail(ErrorCode::Internal, format!("`{verb}`: {e}"))
}

pub(super) async fn location(run: &mut FlowRun<'_>, step: &Step, a: &Location) -> StepResult {
    let device = device_for(run, step, DeviceStep::Location)?;
    device.set_location(a.place).await.map_err(device_failed("location"))?;
    Ok(Done::default())
}

/// Where a journey along `route` is at `t`, from 0 to 1: each leg of the
/// route takes the same share of the time, and is crossed in a straight line.
pub(crate) fn along(route: &[Place], t: f64) -> Place {
    let legs = route.len().saturating_sub(1).max(1);
    let at = t.clamp(0.0, 1.0) * legs as f64;
    let leg = (at.floor() as usize).min(legs - 1);
    let (from, to) = (route[leg], route[(leg + 1).min(route.len() - 1)]);
    let f = at - leg as f64;
    Place {
        latitude: from.latitude + (to.latitude - from.latitude) * f,
        longitude: from.longitude + (to.longitude - from.longitude) * f,
    }
}

pub(super) async fn travel(run: &mut FlowRun<'_>, step: &Step, a: &Travel) -> StepResult {
    let device = device_for(run, step, DeviceStep::Location)?;
    let ticks = (a.duration.0.as_secs_f64() / TRAVEL_TICK.as_secs_f64()).ceil().max(1.0) as usize;
    for i in 0..=ticks {
        if i > 0 {
            tokio::time::sleep(a.duration.0 / ticks as u32).await;
        }
        let place = along(&a.route, i as f64 / ticks as f64);
        device.set_location(place).await.map_err(device_failed("travel"))?;
    }
    Ok(Done::default())
}

pub(super) async fn orientation(run: &mut FlowRun<'_>, step: &Step, a: &Orientation) -> StepResult {
    let device = device_for(run, step, DeviceStep::Orientation)?;
    device.set_orientation(*a).await.map_err(device_failed("orientation"))?;
    Ok(Done::default())
}

pub(super) async fn dark_mode(run: &mut FlowRun<'_>, step: &Step, a: &DarkMode) -> StepResult {
    let device = device_for(run, step, DeviceStep::DarkMode)?;
    device.set_dark_mode(a.on).await.map_err(device_failed("darkMode"))?;
    run.vars.set_given("darkMode", if a.on { "true" } else { "false" });
    Ok(Done::default())
}

pub(super) async fn window(run: &mut FlowRun<'_>, step: &Step, a: &Window) -> StepResult {
    let name = run.app_name(step)?;
    let mut on = step.clone();
    on.on = Some(name.clone());
    let device = device_for(run, &on, DeviceStep::Window)?;
    let spec = run
        .flow
        .all_apps()
        .get(&name)
        .map(|s| (*s).clone())
        .ok_or_else(|| fail(ErrorCode::BadFlow, format!("app `{name}` is not one of the flow's")))?;
    let app =
        run.apps.get(&name).ok_or_else(|| fail(ErrorCode::NotConnected, format!("app `{name}` is not running")))?;
    device.resize(&spec, app.running.as_ref(), a.width, a.height).await.map_err(device_failed("window"))?;
    Ok(Done::default())
}

pub(super) async fn add_media(run: &mut FlowRun<'_>, step: &Step, a: &AddMedia) -> StepResult {
    let device = device_for(run, step, DeviceStep::AddMedia)?;
    let mut files = Vec::new();
    for f in &a.files {
        let path = run.opts.base.join(run.resolve(f)?);
        if !path.is_file() {
            return Err(fail(ErrorCode::BadFlow, format!("`addMedia`: no file at {}", path.display())));
        }
        files.push(path);
    }
    device.add_media(&files).await.map_err(device_failed("addMedia"))?;
    Ok(Done::default())
}

pub(super) async fn clipboard(run: &mut FlowRun<'_>, step: &Step, a: &Clipboard) -> StepResult {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    match a {
        Clipboard::Set(text) => {
            let text = run.resolve(text)?;
            run.call(&app, CALL_LIMIT, d.act(Action::SetClipboard { text })).await?;
        }
        Clipboard::Read(name) => {
            let text = run.call(&app, CALL_LIMIT, d.clipboard()).await?;
            run.capture(name, serde_json::Value::String(text.unwrap_or_default()));
        }
    }
    Ok(Done::default())
}

pub(super) async fn hide_keyboard(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT, d.act(Action::HideKeyboard)).await?;
    Ok(Done::default())
}

pub(super) async fn paste(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    let app = run.app_name(step)?;
    let d = run.driver(&app)?;
    run.call(&app, CALL_LIMIT, d.act(Action::Paste)).await?;
    Ok(Done::default())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    fn p(latitude: f64, longitude: f64) -> Place {
        Place { latitude, longitude }
    }

    #[test]
    fn a_journey_crosses_each_leg_in_its_share_of_the_time() {
        let route = [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 20.0)];
        assert_eq!(along(&route, 0.0), p(0.0, 0.0));
        assert_eq!(along(&route, 0.25), p(5.0, 0.0));
        assert_eq!(along(&route, 0.5), p(10.0, 0.0));
        assert_eq!(along(&route, 0.75), p(10.0, 10.0));
        assert_eq!(along(&route, 1.0), p(10.0, 20.0));
        assert_eq!(along(&route, 2.0), p(10.0, 20.0), "past the end is the end");
    }
}
