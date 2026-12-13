//! `system:` steps: what the operating system shows, through the device's
//! outside driver. A held step runs as it would on an app, on the app the
//! core calls `system`; `pin` is the device's own.

use std::future::Future;
use std::pin::Pin;

use rehearse_flow::steps::System;
use rehearse_flow::{SYSTEM, Step};
use rehearse_protocol::ErrorCode;

use crate::pipeline::{CALL_LIMIT, Done, StepResult};
use crate::run::{FlowRun, fail};

pub(super) fn system<'a>(
    run: &'a mut FlowRun<'_>,
    step: &'a Step,
    s: &'a System,
    path: &'a [usize],
) -> Pin<Box<dyn Future<Output = StepResult> + Send + 'a>> {
    Box::pin(async move {
        match s {
            System::Pin(given) => {
                let pin = match given {
                    Some(t) => run.resolve(t)?,
                    None => run.pin.clone().ok_or_else(|| {
                        fail(
                            ErrorCode::BadFlow,
                            "`system: pin` types the PIN the flow's `devices:` declares, and it declares none: \
                             add `devices: { phone: { pin: \"1234\" } }`, or type one: `system: { pin: \"1234\" }`",
                        )
                    })?,
                };
                let device = run.device()?;
                let limit = run.timeout(step) + CALL_LIMIT;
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
                inner.on = Some(SYSTEM.into());
                inner.timeout = step.timeout;
                super::execute(run, &inner, path).await
            }
        }
    })
}
