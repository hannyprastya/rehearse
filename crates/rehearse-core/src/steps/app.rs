//! Steps on the app itself: starting it again, stopping it, its stored data,
//! a link into it, the back button, its permissions.

use std::time::Duration;

use rehearse_flow::steps::{Launch, OpenLink, Permissions};
use rehearse_flow::{AppSpec, Step};
use rehearse_ports::events::Failure;
use rehearse_protocol::{Action, ErrorCode};
use tokio::time::Instant;

use crate::pipeline::{CALL_LIMIT, Done, StepResult};
use crate::run::{FlowRun, fail};

/// The app a step is on, and how the flow describes it.
fn spec_of(run: &FlowRun<'_>, step: &Step) -> Result<(String, AppSpec), Failure> {
    let name = run.app_name(step)?;
    let spec = run
        .specs
        .get(&name)
        .cloned()
        .ok_or_else(|| fail(ErrorCode::BadFlow, format!("app `{name}` is not one of the flow's")))?;
    Ok((name, spec))
}

fn device_failed(what: &str, name: &str) -> impl Fn(rehearse_ports::DeviceError) -> Failure + use<> {
    let (what, name) = (what.to_string(), name.to_string());
    move |e| fail(ErrorCode::SetupFailed, format!("{what} app `{name}`: {e}"))
}

/// Stops the app if it runs, and says why in its place, so a later step on it is told.
async fn stop_app(run: &mut FlowRun<'_>, name: &str, why: &str) -> Result<(), Failure> {
    if let Some(app) = run.apps.get_mut(name) {
        if app.stopped.is_none() {
            app.running.stop().await.map_err(device_failed("stopping", name))?;
            app.stopped = Some(why.to_string());
        }
    }
    run.engine.hub.forget(name).await;
    Ok(())
}

pub(super) async fn launch(run: &mut FlowRun<'_>, step: &Step, a: &Launch) -> StepResult {
    start(run, step, a, None).await
}

/// Starts the app again, from a link when one is given.
async fn start(run: &mut FlowRun<'_>, step: &Step, a: &Launch, link: Option<String>) -> StepResult {
    let (name, mut spec) = spec_of(run, step)?;
    // What a `permissions` step answered stands over the app block's, for the rest of the flow.
    if let Some(given) = run.permissions.get(&name) {
        spec.permissions.extend(given.clone());
    }
    stop_app(run, &name, "was stopped").await?;
    let args = match &a.args {
        Some(given) => run.resolve_all(given)?,
        // Where steps may not start programs, they may not change what one is started with either,
        // by way of a variable its arguments are made of.
        None if !run.opts.allow_commands => run.first_args.get(&name).cloned().unwrap_or_default(),
        None => run.resolve_all(&spec.args)?,
    };
    let device = run.device_of(&name)?;
    run.launch_one(&device, &name, &spec, a.clear_state, args, link).await?;
    Ok(Done::default())
}

pub(super) async fn stop(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    let (name, _) = spec_of(run, step)?;
    stop_app(run, &name, "was stopped by a `stop` step").await?;
    Ok(Done::default())
}

pub(super) async fn kill(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    let (name, spec) = spec_of(run, step)?;
    let device = run.device_of(&name)?;
    if let Some(app) = run.apps.get_mut(&name) {
        if app.stopped.is_none() {
            device.kill_app(&spec, app.running.as_ref()).await.map_err(device_failed("ending", &name))?;
            app.stopped = Some("was ended by a `kill` step".into());
        }
    }
    run.engine.hub.forget(&name).await;
    Ok(Done::default())
}

pub(super) async fn clear_state(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    let (name, spec) = spec_of(run, step)?;
    stop_app(run, &name, "was stopped to clear its data").await?;
    let device = run.device_of(&name)?;
    device.clear_state(&spec, &run.opts.base).await.map_err(device_failed("clearing the data of", &name))?;
    Ok(Done::default())
}

pub(super) async fn open_link(run: &mut FlowRun<'_>, step: &Step, a: &OpenLink) -> StepResult {
    let (name, spec) = spec_of(run, step)?;
    let link = run.resolve(&a.link)?;
    let device = run.device_of(&name)?;
    // On the web a link with no scheme is a page of the app's own site (`/orders/42`): the browser
    // goes there, and starts nothing. The browser's driver holds it to the page's own origin.
    let in_the_app = device.platform() == "web"
        && reqwest::Url::parse(&link).is_err()
        && !link.starts_with("//")
        && !link.contains('\\');
    if !in_the_app {
        run.link_allowed(&link)?;
    }
    // An app that a step ended is started by its link, as it is for a person, and dials in anew.
    if device.starts_from_links() && run.apps.get(&name).is_some_and(|app| app.stopped.is_some()) {
        return start(run, step, &Launch::default(), Some(link)).await;
    }
    let running = run.apps.get(&name).filter(|a| a.stopped.is_none()).map(|a| a.running.as_ref());
    device
        .open_link(&spec, running, &link)
        .await
        .map_err(|e| fail(ErrorCode::Unsupported, format!("opening {link}: {e}")))?;
    run.now_in_front(&name);
    Ok(Done::default())
}

impl FlowRun<'_> {
    /// A desktop's opener starts whatever it is given: a program by its path, or the one a scheme belongs
    /// to. So where steps may not start programs, a link is a web address on a host that may be
    /// reached, or has a scheme the workspace's (or the flow file's) own addresses have.
    fn link_allowed(&self, link: &str) -> Result<(), Failure> {
        if self.opts.allow_commands {
            return Ok(());
        }
        let scheme = |s: &str| reqwest::Url::parse(s).ok().map(|u| u.scheme().to_string());
        match scheme(link).as_deref() {
            Some("http" | "https") => self.host_allowed(link),
            Some(s)
                if s != "file"
                    && crate::run::named_hosts(self.opts, self.flow)
                        .iter()
                        .any(|n| scheme(n).as_deref() == Some(s)) =>
            {
                Ok(())
            }
            _ => Err(fail(
                ErrorCode::Unsupported,
                format!(
                    "this session may not open `{link}`: only web addresses on the hosts the workspace names, and links \
                     whose scheme it names, as in rehearse.yaml's `vars: {{ link: \"myapp://\" }}`; or start `rehearse mcp` \
                     with --allow-commands"
                ),
            )),
        }
    }
}

pub(super) async fn back(run: &mut FlowRun<'_>, step: &Step) -> StepResult {
    // The back key of the device the step's app is on.
    let app = run.app_name(step).ok();
    let key = run.system_for(app.as_deref())?;
    // Refused before the device's outside driver is started for it, which takes half a minute on iOS.
    let device = match &app {
        Some(app) => run.device_of(app)?,
        None => run.device()?,
    };
    if step.kind.only_on().is_some_and(|p| !p.contains(&device.platform())) {
        return Err(fail(
            ErrorCode::Unsupported,
            format!(
                "`back` can't be done on {}: only Android has a back button. Tap the app's own, or give the step \
                 `when: {{ platform: android }}`",
                device.platform()
            ),
        ));
    }
    run.ensure_system(&key).await?;
    let d = run.driver(&key)?;
    run.call(&key, CALL_LIMIT * 2, d.act(Action::Key { key: "back".into() })).await?;
    Ok(Done::default())
}

/// How long an app may take to go once its permissions changed. On a simulator its process is gone
/// within a second, and its connection closes some five seconds after it stops answering.
const GOES_WITHIN: Duration = Duration::from_secs(8);
/// How often it is asked meanwhile, and how many answers in a row say that it stays.
const ASKED_EVERY: Duration = Duration::from_millis(200);
const STAYS_AFTER: u32 = 5;

/// Whether an app that ran has ended, as phones end one whose permissions change. One that
/// answers a few times in a row stays; one that does not is watched until it is gone.
async fn went(run: &FlowRun<'_>, name: &str) -> bool {
    let Some(app) = run.apps.get(name).filter(|a| a.stopped.is_none()) else { return false };
    let deadline = Instant::now() + GOES_WITHIN;
    let mut answers = 0;
    while answers < STAYS_AFTER && Instant::now() < deadline {
        if app.running.exited().await.is_some() || !app.driver.is_connected() {
            return true;
        }
        match tokio::time::timeout(ASKED_EVERY * 5, app.driver.ping()).await {
            Ok(Ok(())) => answers += 1,
            Ok(Err(_)) | Err(_) => answers = 0,
        }
        tokio::time::sleep(ASKED_EVERY).await;
    }
    // One that never answered, and is still there, is hung: the next step on it says so.
    app.running.exited().await.is_some() || !app.driver.is_connected()
}

pub(super) async fn permissions(run: &mut FlowRun<'_>, step: &Step, path: &[usize], a: &Permissions) -> StepResult {
    let (name, spec) = spec_of(run, step)?;
    let device = run.device_of(&name)?;
    device
        .set_permissions(&spec, &a.answers)
        .await
        .map_err(|e| fail(ErrorCode::Unsupported, format!("app `{name}`'s permissions: {e}")))?;
    run.permissions.entry(name.clone()).or_default().extend(a.answers.clone());
    if went(run, &name).await {
        stop_app(run, &name, "was ended by the change of its permissions").await?;
        run.note(
            path,
            format!(
                "the change of its permissions ended app `{name}`, as the system does: a `launch` step starts it \
                 again, with these answers"
            ),
        );
    }
    Ok(Done::default())
}
