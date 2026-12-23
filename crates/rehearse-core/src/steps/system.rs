//! `system:` steps: what the operating system shows, through the device's
//! outside driver. A held step runs as it would on an app, on the app the
//! core calls `system`; `pin` is the device's own.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use rehearse_flow::Step;
use rehearse_flow::steps::{Dialog, System};
use rehearse_protocol::ErrorCode;

use crate::pipeline::{Done, StepResult};
use crate::run::{FlowRun, fail};

/// The Wait button of Android's app-not-responding dialog.
pub(crate) const ANR_WAIT: &str = "android:id/aerr_wait";

/// How long, past the step's own time, a device may take over its PIN: its lock screen comes and goes
/// in its own time on a slow machine, and the device gives up by itself.
const UNLOCK_LIMIT: Duration = Duration::from_secs(60);

pub(super) fn system<'a>(
    run: &'a mut FlowRun<'_>,
    step: &'a Step,
    s: &'a System,
    path: &'a [usize],
) -> Pin<Box<dyn Future<Output = StepResult> + Send + 'a>> {
    Box::pin(async move {
        match s {
            System::Pin(given) => {
                // Which device: refused, as any `system:` step is, when it can't be told.
                run.system_for(step.on.as_deref())?;
                let pin = match given {
                    Some(t) => run.resolve(t)?,
                    None => run.pin_for(step.on.as_deref()).ok_or_else(|| {
                        fail(
                            ErrorCode::BadFlow,
                            "`system: pin` types the PIN the flow's `devices:` declares, and it declares none: \
                             add `devices: { phone: { pin: \"1234\" } }`, or type one: `system: { pin: \"1234\" }`",
                        )
                    })?,
                };
                let device = match step.on.as_deref() {
                    Some(app) => run.device_of(app)?,
                    None => run.device()?,
                };
                let limit = run.timeout(step) + UNLOCK_LIMIT;
                match tokio::time::timeout(limit, device.enter_pin(&pin)).await {
                    Err(_) => {
                        Err(fail(ErrorCode::Internal, format!("entering the PIN took over {}s", limit.as_secs())))
                    }
                    Ok(Err(e)) => Err(fail(ErrorCode::Internal, format!("entering the PIN: {}", e.0))),
                    Ok(Ok(())) => Ok(Done::default()),
                }
            }
            System::Step(inner) => {
                let mut inner = (**inner).clone();
                inner.on = Some(run.system_for(step.on.as_deref())?);
                inner.timeout = step.timeout;
                super::execute(run, &inner, path).await
            }
            System::Dismiss(Dialog::Anr) => {
                // Android's "isn't responding" dialog: Wait, so the app goes on.
                let selector =
                    rehearse_flow::Selector { id: Some(rehearse_flow::Text(ANR_WAIT.into())), ..Default::default() };
                let tap = rehearse_flow::steps::Tap { selector, point: None };
                let mut inner = Step::new(rehearse_flow::StepKind::Tap(tap));
                inner.on = Some(run.system_for(step.on.as_deref())?);
                inner.timeout = step.timeout;
                super::execute(run, &inner, path).await.map_err(|f| match f.code {
                    ErrorCode::NoMatch => fail(ErrorCode::NoMatch, "no app-not-responding dialog showed"),
                    _ => f,
                })
            }
        }
    })
}
