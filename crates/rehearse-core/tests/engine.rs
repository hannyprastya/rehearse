#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The engine against fakes: every verb, every way a flow can end.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rehearse_core::{Bus, Engine, FlowSource, RunOptions};
use rehearse_flow::{Flow, Workspace};
use rehearse_ports::Hub;
use rehearse_ports::events::{ArtifactKind, FlowStatus, StepStatus};
use rehearse_ports::fake::{ContractApp, FakeApp, FakeDevice, FakeDriver, FakeHub, Faults, fake_hello};
use rehearse_ports::{DriverError, Event, Sink};
use rehearse_protocol::{Ability, Action, Element, ErrorCode, NodeId, Rect};

#[derive(Debug, Default, Clone)]
struct Collect(Arc<Mutex<Vec<Event>>>);

impl Sink for Collect {
    fn event(&mut self, e: &Event) -> std::io::Result<()> {
        self.0.lock().unwrap().push(e.clone());
        Ok(())
    }
}

impl Collect {
    fn events(&self) -> Vec<Event> {
        self.0.lock().unwrap().clone()
    }
    fn steps(&self) -> Vec<(Vec<usize>, String, StepStatus, Option<ErrorCode>)> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::StepFinished { step, verb, status, failure, .. } => {
                    Some((step, verb, status, failure.map(|f| f.code)))
                }
                _ => None,
            })
            .collect()
    }
    fn flow_status(&self) -> Vec<FlowStatus> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::FlowFinished { status, .. } => Some(status),
                _ => None,
            })
            .collect()
    }
    fn failure_message(&self) -> String {
        self.events()
            .into_iter()
            .rev()
            .find_map(|e| match e {
                Event::FlowFinished { failure: Some(f), .. } => {
                    Some(format!("{}: {} {:?}", f.code, f.message, f.nearest))
                }
                _ => None,
            })
            .unwrap_or_default()
    }
    fn artifacts(&self) -> Vec<(String, ArtifactKind, Vec<u8>)> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Artifact { artifact, .. } => {
                    Some((artifact.path.clone(), artifact.kind, artifact.bytes.to_vec()))
                }
                _ => None,
            })
            .collect()
    }
}

/// Whether a text has these digits as a number of their own: within a clock's or a seed's they come by chance.
fn has_number(text: &str, digits: &str) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    text.match_indices(digits)
        .any(|(i, _)| !digit(text[..i].chars().next_back()) && !digit(text[i + digits.len()..].chars().next()))
}

struct Rig {
    engine: Engine,
    device: Arc<FakeDevice>,
    drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>>,
}

/// An engine whose device launches the contract app for any name, unless `make` says otherwise.
fn rig_with(make: impl Fn(&str) -> Option<Arc<FakeDriver>> + Send + Sync + 'static) -> Rig {
    let hub = FakeHub::new();
    let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
    let d2 = drivers.clone();
    let device = Arc::new(FakeDevice::new("windows", hub.clone(), move |name| {
        let d = make(name)?;
        d2.lock().unwrap().insert(name.into(), d.clone());
        Some(d)
    }));
    let engine = Engine::new(hub, vec![device.clone()]);
    Rig { engine, device, drivers }
}

fn rig() -> Rig {
    rig_with(|_| Some(FakeDriver::new(ContractApp::new())))
}

fn options() -> RunOptions {
    let mut ws = Workspace::default();
    ws.timeouts.step = rehearse_flow::Dur(Duration::from_secs(2));
    ws.screenshots = rehearse_flow::Screenshots::Failures;
    RunOptions::new(ws, std::env::temp_dir())
}

async fn run(rig: &Rig, yaml: &str, opts: &RunOptions) -> Collect {
    run_many(rig, &[yaml], opts).await
}

async fn run_many(rig: &Rig, yamls: &[&str], opts: &RunOptions) -> Collect {
    let c = Collect::default();
    let mut bus = Bus::new(vec![Box::new(c.clone())]);
    let flows: Vec<FlowSource> = yamls
        .iter()
        .map(|y| FlowSource {
            file: "flow.yaml".into(),
            flow: Flow::from_yaml(y).unwrap_or_else(|e| panic!("{e}\n{y}")),
        })
        .collect();
    rig.engine.run_flows(&flows, opts, &mut bus).await;
    c
}

const HEAD: &str = "name: Contract\napp: { windows: app.exe }\n";

fn flow(steps: &str) -> String {
    format!("{HEAD}steps:\n{steps}")
}

/// A flow whose app has a phone's build too, for the steps no desktop does.
fn phone_too(steps: &str) -> String {
    format!("{BOTH}{steps}")
}

const SIGN_IN: &str = "  - setText: { id: pin, to: \"1234\" }\n  - tap: { id: signIn }\n";

#[tokio::test]
async fn a_whole_flow_passes() {
    let r = rig();
    let yaml = flow(&format!(
        "{SIGN_IN}  - see: {{ text: Welcome back }}\n  - read: {{ id: greeting, as: hi }}\n  - notSee: {{ id: signIn }}\n  - scroll: {{ until: {{ text: Item 25 }} }}\n  - tap: {{ text: Item 25 }}\n  - network: offline\n  - tap: {{ id: sync }}\n  - see: {{ text: Offline }}\n  - network: online\n  - tap: {{ id: sync }}\n  - see: {{ id: syncState, text: Synced }}\n  - screenshot: home\n  - swipe: down\n  - wait: 10ms\n  - tap: {{ id: signOut }}\n  - setText: {{ id: pin, to: \"12\" }}\n  - tap: {{ id: pin }}\n  - type: \"34\"\n  - key: enter\n  - see: {{ text: Signed in }}\n"
    ));
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let steps = c.steps();
    assert_eq!(steps.len(), 22);
    assert!(steps.iter().all(|s| s.2 == StepStatus::Passed), "{steps:?}");
    let arts = c.artifacts();
    assert!(
        arts.iter().any(|(p, k, _)| p == "01-contract/screenshots/home.png" && *k == ArtifactKind::Screenshot),
        "{arts:?}"
    );
    assert_eq!(r.device.log(), ["clear app.exe", "launch app", "stop app"]);
    let d = r.drivers.lock().unwrap()["app"].clone();
    let acts = d.actions();
    assert!(acts.iter().any(|a| matches!(a, Action::Scroll { .. })), "scroll until scrolled");
    assert!(acts.iter().any(|a| matches!(a, Action::Swipe { .. })));
}

#[tokio::test]
async fn the_flow_started_and_connected_events_say_who() {
    let r = rig();
    let c = run(&r, &flow("  - see: { id: pin }\n"), &options()).await;
    let ev = c.events();
    assert!(matches!(&ev[0], Event::RunStarted { .. }));
    assert!(
        ev.iter().any(|e| matches!(e, Event::AppConnected { app, driver, .. } if app == "app" && driver == "fake"))
    );
    assert!(matches!(ev.last(), Some(Event::RunFinished { passed: 1, failed: 0, .. })));
}

#[tokio::test(start_paused = true)]
async fn nothing_matches_names_the_nearest_and_writes_a_bundle() {
    let r = rig();
    let c = run(&r, &flow("  - tap: { text: Sign inn }\n    timeout: 1s\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("no_match: nothing matches `text=\"Sign inn\"` after 1s"), "{msg}");
    assert!(msg.contains("button \\\"Sign in\\\" id=signIn"), "{msg}");
    let paths: Vec<String> = c.artifacts().into_iter().map(|a| a.0).collect();
    for f in ["step.json", "log.txt", "tree.json", "screen.png"] {
        assert!(paths.contains(&format!("01-contract/failures/001/{f}")), "{f} missing from {paths:?}");
    }
}

#[tokio::test]
async fn several_matches_ask_for_an_index() {
    let r = rig();
    let c = run(&r, &flow(&format!("{SIGN_IN}  - tap: {{ text: \"/Item .*/\" }}\n")), &options()).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("several_match") && msg.contains("add an `index`"), "{msg}");
    let c = run(&r, &flow(&format!("{SIGN_IN}  - tap: {{ text: \"/Item .*/\", index: 3 }}\n")), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test(start_paused = true)]
async fn optional_steps_warn_and_the_flow_goes_on() {
    let r = rig();
    let c = run(
        &r,
        &flow("  - tap: { id: nope }\n    optional: true\n    timeout: 500ms\n  - see: { id: pin }\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed]);
    let steps = c.steps();
    assert_eq!(steps[0].2, StepStatus::Warned);
    assert_eq!(steps[1].2, StepStatus::Passed);
}

#[tokio::test]
async fn when_skips_steps() {
    let r = rig();
    let c = run(
        &r,
        &flow("  - tap: { id: nope }\n    when: { platform: android }\n  - tap: { id: nope }\n    when: { see: { id: signOut } }\n  - tap: { id: signIn }\n    when: { see: { id: signIn }, platform: windows }\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let s: Vec<StepStatus> = c.steps().into_iter().map(|s| s.2).collect();
    assert_eq!(s, [StepStatus::Skipped, StepStatus::Skipped, StepStatus::Passed]);
}

#[tokio::test]
async fn repeat_while_and_times() {
    let r = rig();
    let c = run(
        &r,
        &flow(&format!(
            "{SIGN_IN}  - repeat:\n      while: {{ notSee: {{ text: Item 20 }} }}\n      times: 10\n      steps:\n        - scroll: down\n  - see: {{ text: Item 20 }}\n  - repeat:\n      times: 3\n      steps:\n        - tap: {{ id: sync }}\n"
        )),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let d = r.drivers.lock().unwrap()["app"].clone();
    let scrolls = d.actions().iter().filter(|a| matches!(a, Action::Scroll { .. })).count();
    assert_eq!(scrolls, 3, "stopped scrolling once Item 20 showed");
    let inner: Vec<Vec<usize>> = c.steps().into_iter().map(|s| s.0).filter(|p| p.len() == 3 && p[0] == 5).collect();
    assert_eq!(inner, [vec![5, 1, 1], vec![5, 2, 1], vec![5, 3, 1]], "steps inside are numbered by round");
}

/// A button that does its job on the second tap.
#[derive(Debug, Default)]
struct Flaky {
    taps: u32,
}

impl FakeApp for Flaky {
    fn tree(&self) -> Vec<Element> {
        let mut v = vec![Element {
            node: NodeId(1),
            id: Some("go".into()),
            label: Some("Go".into()),
            actions: vec!["tap".into()],
            rect: Rect { x: 0.0, y: 0.0, width: 100.0, height: 40.0 },
            ..Default::default()
        }];
        if self.taps >= 2 {
            v.push(Element {
                node: NodeId(2),
                label: Some("Done".into()),
                rect: Rect { x: 0.0, y: 50.0, width: 100.0, height: 40.0 },
                ..Default::default()
            });
        }
        v
    }
    fn act(&mut self, _: &Action) -> Result<(), DriverError> {
        self.taps += 1;
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn retry_tries_again() {
    let r = rig_with(|_| Some(FakeDriver::new(Flaky::default())));
    let c = run(&r, &flow("  - retry:\n      times: 2\n      steps:\n        - tap: { id: go }\n        - see: { text: Done }\n          timeout: 300ms\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let s = c.steps();
    assert!(
        s.iter().any(|x| x.0 == [1, 1, 2] && x.2 == StepStatus::Failed),
        "the first attempt's failure is kept: {s:?}"
    );
    assert!(s.iter().any(|x| x.0 == [1, 2, 2] && x.2 == StepStatus::Passed));
}

#[tokio::test(start_paused = true)]
async fn an_app_that_crashes_ends_the_flow_as_crashed() {
    let r = rig();
    let device = r.device.clone();
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { crashed: true, ..Default::default() });
        }
        device.exit("app");
    });
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 1s\n  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Crashed], "{}", c.failure_message());
    let msg = c.failure_message();
    // Caught while the wait went on (its connection gone), or at the next step (its process ended).
    assert!(msg.contains("went while the step waited") || msg.contains("process ended"), "{msg}");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_stops_answering_is_hung() {
    let r = rig();
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { hung: true, ..Default::default() });
        }
    });
    let c = run(
        &r,
        &flow("  - see: { id: pin }\n  - wait: 1s\n  - tap: { id: signIn }\n  - see: { id: pin }\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Hung], "{}", c.failure_message());
    assert!(c.failure_message().contains("stopped answering"));
}

#[tokio::test(start_paused = true)]
async fn a_screen_that_never_settles_goes_on_marked_unsettled() {
    let r = rig_with(|_| {
        let d = FakeDriver::new(ContractApp::new());
        d.set_faults(Faults { never_settles: true, ..Default::default() });
        Some(d)
    });
    let c = run(
        &r,
        &flow(
            "  - see: { id: pin }
  - tap: { id: signIn }
",
        ),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let unsettled = c.events().iter().filter(|e| matches!(e, Event::StepFinished { unsettled: true, .. })).count();
    assert_eq!(unsettled, 2, "both steps went on, marked");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_never_connects_says_what_to_check() {
    let r = rig_with(|_| None);
    let c = run(&r, &flow("  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    let m = c.failure_message();
    assert!(m.starts_with("not_connected") && m.contains("main_rehearse.dart"), "{m}");
    assert_eq!(r.device.log(), ["clear app.exe", "launch app", "stop app"], "the app is stopped even so");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_never_connects_is_quoted() {
    let hub = FakeHub::new();
    let lines =
        ["first", "", "opened #REHEARSE_TOKEN=$TOKEN", "a", "b", "c", "d", "e\n f", "g", "no such file: x.wasm"];
    let device = Arc::new(FakeDevice::new("windows", hub.clone(), |_| None).printing(&lines));
    let token = hub.endpoint().token;
    let r = Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers: Default::default() };
    let c = run(&r, &flow("  - see: { id: pin }\n"), &options()).await;
    let m = c.failure_message();
    assert!(m.starts_with("not_connected") && !m.contains("x.wasm"), "the app's words are not the message: {m}");
    let said_last = c.events().iter().find_map(|e| match e {
        Event::FlowFinished { failure: Some(f), .. } => Some(f.said.clone()),
        _ => None,
    });
    let said_last = said_last.unwrap();
    assert_eq!(said_last.last().unwrap(), "no such file: x.wasm");
    assert!(said_last.len() == 8 && said_last.contains(&"e f".to_string()), "a line each: {said_last:?}");
    let said = serde_json::to_string(&c.events()).unwrap();
    assert!(said.contains("first") && !said.contains(&token), "all of it in the log, but for the token: {said}");
}

#[tokio::test(start_paused = true)]
async fn a_secret_address_an_app_said_is_masked_before_it_is_cut() {
    let hub = FakeHub::new();
    let lines = ["can't reach https://hooks.example/T0/s3cret?key=1", "nor https://ada:pw@b.example/x?sig=2"];
    let device = Arc::new(FakeDevice::new("windows", hub.clone(), |_| None).printing(&lines));
    let r = Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers: Default::default() };
    let mut o = options();
    o.workspace.secrets = vec!["hook".into()];
    let vars = "vars: { hook: \"https://hooks.example/T0/s3cret?key=1\" }\n";
    let c = run(&r, &flow("  - see: { id: pin }\n").replacen("steps:", &format!("{vars}steps:"), 1), &o).await;
    let said = serde_json::to_string(&c.events()).unwrap();
    assert!(said.contains("can't reach ***") && said.contains("nor https://…@b.example/x…"), "{said}");
    assert!(!said.contains("s3cret") && !said.contains("ada:pw") && !said.contains("sig="), "{said}");
}

#[tokio::test]
async fn a_failed_start_does_not_tell_the_runs_token() {
    let hub = FakeHub::new();
    let device = FakeDevice::new("windows", hub.clone(), |_| None).failing("`start --token '$TOKEN'` failed: no");
    let device = Arc::new(device);
    let r = Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers: Default::default() };
    let c = run(
        &r,
        &flow(
            "  - see: { id: pin }
",
        ),
        &options(),
    )
    .await;
    assert!(
        c.failure_message().contains("could not start: `start --token '***'` failed: no"),
        "{}",
        c.failure_message()
    );
    assert!(!serde_json::to_string(&c.events()).unwrap().contains("fake-token"));
}

#[tokio::test(start_paused = true)]
async fn an_app_that_exits_before_connecting() {
    let r = rig_with(|_| None);
    let device = r.device.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        device.exit("app");
    });
    let c = run(&r, &flow("  - see: { id: pin }\n"), &options()).await;
    assert!(c.failure_message().contains("ended before it connected"), "{}", c.failure_message());
}

#[tokio::test]
async fn nothing_can_run_the_flow() {
    let r = rig();
    let c =
        run(&r, "name: x\napp: { android: { apk: a.apk, package: a.b } }\nsteps:\n  - see: { id: pin }\n", &options())
            .await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    assert!(
        c.failure_message().contains("`app` has builds for android; this machine offers windows"),
        "{}",
        c.failure_message()
    );
    let mut o = options();
    o.platform = Some("linux".into());
    let c = run(&r, &flow("  - see: { id: pin }\n"), &o).await;
    assert!(c.failure_message().contains("nothing here can run this flow on linux"), "{}", c.failure_message());
}

#[tokio::test]
async fn a_failing_setup_command_stops_the_flow_before_the_app() {
    let r = rig();
    let fail = if cfg!(windows) { "[cmd, /c, exit 2]" } else { "[sh, -c, \"exit 2\"]" };
    let c = run(&r, &format!("{HEAD}setup:\n  - run: {fail}\nsteps:\n  - see: {{ id: pin }}\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    assert!(c.failure_message().starts_with("setup_failed: setup entry 1"), "{}", c.failure_message());
    assert!(r.device.log().is_empty(), "no app was started");
}

#[tokio::test]
async fn setup_start_waits_for_ready_and_is_stopped_at_the_end() {
    let r = rig();
    let start = if cfg!(windows) {
        "[cmd, /c, \"echo up && ping -n 30 127.0.0.1 > nul\"]"
    } else {
        "[sh, -c, \"echo up; sleep 30\"]"
    };
    let c = run(
        &r,
        &format!("{HEAD}setup:\n  - start: {start}\n    ready: {{ line: up }}\nsteps:\n  - see: {{ id: pin }}\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test]
async fn variables_flow_from_read_and_run_into_steps() {
    let r = rig();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("cfg.json"), r#"{ "pin": "1234" }"#).unwrap();
    let json = if cfg!(windows) { "[cmd, /c, type, cfg.json]" } else { "[cat, cfg.json]" };
    let yaml = format!(
        "{HEAD}vars:\n  label: Sign in\nsteps:\n  - run: {{ command: {json}, as: cfg }}\n  - setText: {{ id: pin, to: \"${{cfg.pin}}\" }}\n  - tap: {{ text: \"${{label}}\" }}\n  - read: {{ text: \"/Item 1/\", as: first }}\n  - see: {{ text: \"${{first}}\" }}\n"
    );
    let mut o = options();
    o.base = dir.path().to_path_buf();
    let c = run(&r, &yaml, &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test]
async fn an_unknown_variable_fails_its_step_by_name() {
    let r = rig();
    let c = run(&r, &flow("  - setText: { id: pin, to: \"${pinn}\" }\n"), &options()).await;
    assert!(c.failure_message().starts_with("script_error: `pinn` is not a variable"), "{}", c.failure_message());
}

#[tokio::test(start_paused = true)]
async fn secrets_are_masked_in_every_result() {
    let r = rig();
    let mut o = options();
    o.workspace.secrets = vec!["pin".into()];
    let yaml = format!(
        "{HEAD}vars:\n  pin: \"9876\"\nsteps:\n  - setText: {{ id: pin, to: \"${{pin}}\" }}\n  - see: {{ text: nope }}\n    timeout: 200ms\n"
    );
    let c = run(&r, &yaml, &o).await;
    let tree = c.artifacts().into_iter().find(|a| a.0.ends_with("tree.json")).unwrap();
    let text = String::from_utf8(tree.2).unwrap();
    assert!(!text.contains("9876") && text.contains("***"), "{text}");
    let all = serde_json::to_string(&c.events()).unwrap();
    assert!(!has_number(&all, "9876"), "a secret reached an event");
}

#[tokio::test]
async fn env_is_read_only_when_allowed() {
    let r = rig();
    let mut o = options();
    o.env.insert("PIN".into(), Some("1234".into()));
    let c = run(
        &r,
        &flow("  - setText: { id: pin, to: \"${env.PIN}\" }\n  - setText: { id: pin, to: \"${env.PATH}\" }\n"),
        &o,
    )
    .await;
    assert!(c.failure_message().contains("`PATH` is not listed under `env:`"), "{}", c.failure_message());
    assert_eq!(c.steps()[0].2, StepStatus::Passed);
}

#[tokio::test]
async fn a_driver_without_an_ability_fails_unsupported() {
    let r = rig_with(|_| {
        let mut h = fake_hello("windows");
        h.abilities.retain(|a| *a != Ability::Network);
        Some(FakeDriver::with_hello(ContractApp::new(), h))
    });
    let c = run(&r, &flow("  - network: offline\n"), &options()).await;
    assert!(
        c.failure_message().starts_with("unsupported: app `app`'s driver (fake on windows) can't network"),
        "{}",
        c.failure_message()
    );
}

#[tokio::test]
async fn teardown_runs_after_a_failure() {
    let r = rig();
    let c = run(
        &r,
        &format!("{HEAD}steps:\n  - see: {{ id: nope }}\n    timeout: 100ms\nteardown:\n  - tap: {{ id: signIn }}\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let s = c.steps();
    assert_eq!(s.last().unwrap().0, [2], "teardown is numbered after the steps");
    assert_eq!(s.last().unwrap().2, StepStatus::Passed);
}

#[tokio::test]
async fn stop_after_the_first_failure_when_asked() {
    let r = rig();
    let bad = flow("  - see: { id: nope }\n    timeout: 100ms\n");
    let good = flow("  - see: { id: pin }\n");
    let c = run_many(&r, &[&bad, &good], &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed, FlowStatus::Passed]);
    let mut o = options();
    o.workspace.continue_on_failure = false;
    let c = run_many(&r, &[&bad, &good], &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
}

#[tokio::test]
async fn several_apps_each_get_their_steps() {
    let r = rig();
    let yaml = "name: Two\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n  - on: a\n    setText: { id: pin, to: \"1234\" }\n  - on: a\n    tap: { id: signIn }\n  - on: b\n    see: { id: signIn }\n  - on: a\n    read: { id: greeting, as: g }\n  - on: b\n    setText: { id: pin, to: \"${g}\" }\n";
    let c = run(&r, yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let drivers = r.drivers.lock().unwrap();
    assert_eq!(drivers["a"].actions().len(), 2);
    assert!(matches!(&drivers["b"].actions()[0], Action::SetText { text, .. } if text == "Signed in\nWelcome back"));
}

#[tokio::test]
async fn translation_keys_select_by_the_apps_words() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app_en.arb"), r#"{ "signIn": "Sign in", "item": "Item {n}" }"#).unwrap();
    let r = rig();
    let mut o = options();
    o.base = dir.path().to_path_buf();
    let yaml = "name: t\napp: { windows: a.exe, texts: \"*.arb\" }\nsteps:\n  - setText: { id: pin, to: \"1234\" }\n  - tap: { t: signIn }\n  - tap: { t: item, index: 0 }\n";
    let c = run(&r, yaml, &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test]
async fn app_errors_fail_the_step_when_the_workspace_says_so() {
    #[derive(Debug, Default)]
    struct Thrower(ContractApp);
    impl FakeApp for Thrower {
        fn tree(&self) -> Vec<Element> {
            self.0.tree()
        }
        fn act(&mut self, a: &Action) -> Result<(), DriverError> {
            self.0.act(a)
        }
    }
    let r = rig_with(|_| Some(FakeDriver::new(Thrower::default())));
    let drivers = r.drivers.clone();
    let mut o = options();
    o.workspace.fail_on_app_error = true;
    // The error arrives while the second step runs.
    tokio::spawn(async move {
        loop {
            let d = drivers.lock().unwrap().get("app").cloned();
            if let Some(d) = d {
                tokio::time::sleep(Duration::from_millis(300)).await;
                d.error("Bad state: no element");
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 1s\n"), &o).await;
    assert!(c.failure_message().starts_with("app_error: the app threw: \"Bad state"), "{}", c.failure_message());
}

#[tokio::test]
async fn the_ports_a_flow_names_are_opened_to_the_device_before_its_apps_and_closed_after() {
    let r = rig();
    let yaml = format!("{HEAD}reverse: [9000, 8080, 9000]\nsteps:\n{SIGN_IN}");
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let log = r.device.log.lock().unwrap().clone();
    let at =
        |what: &str| log.iter().position(|l| l.starts_with(what)).unwrap_or_else(|| panic!("no `{what}` in {log:?}"));
    assert_eq!(log[at("open")], "open [8080, 9000]", "each port once, in order");
    assert!(at("open") < at("launch app"));
    assert_eq!(log.last().unwrap(), "close [8080, 9000]", "closed last, after the app stopped: {log:?}");
}

#[tokio::test]
async fn a_flow_that_names_no_ports_opens_none() {
    let r = rig();
    let c = run(&r, &flow(SIGN_IN), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(!r.device.log.lock().unwrap().iter().any(|l| l.starts_with("open") || l.starts_with("close")));
}

/// A desktop and a phone, each launching the contract app; and a flow with builds for both.
fn desktop_and_phone() -> (Engine, Arc<FakeDevice>, Arc<FakeDevice>) {
    let hub = FakeHub::new();
    let make = |_: &str| Some(FakeDriver::new(ContractApp::new()));
    let desktop = Arc::new(FakeDevice::new("windows", hub.clone(), make));
    let phone = Arc::new(FakeDevice::new("android", hub.clone(), make));
    (Engine::new(hub, vec![desktop.clone(), phone.clone()]), desktop, phone)
}

const BOTH: &str = "name: Both\napp:\n  windows: app.exe\n  android: { apk: app.apk, package: dev.x }\nsteps:\n";

async fn run_on(engine: &Engine, yaml: &str, opts: &RunOptions) -> Collect {
    let c = Collect::default();
    let mut bus = Bus::new(vec![Box::new(c.clone())]);
    let flows = [FlowSource { file: "flow.yaml".into(), flow: Flow::from_yaml(yaml).unwrap() }];
    engine.run_flows(&flows, opts, &mut bus).await;
    c
}

#[tokio::test]
async fn with_two_platforms_that_fit_and_none_chosen_the_run_asks_and_starts_nothing() {
    let (engine, desktop, phone) = desktop_and_phone();
    let c = run_on(&engine, &format!("{BOTH}{SIGN_IN}"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    let m = c.failure_message();
    assert!(m.starts_with("bad_flow"), "{m}");
    assert!(m.contains("can run on windows and android here: choose one with --platform"), "{m}");
    assert!(desktop.log.lock().unwrap().is_empty() && phone.log.lock().unwrap().is_empty(), "nothing started");
}

#[tokio::test]
async fn a_chosen_platform_settles_it() {
    let (engine, desktop, phone) = desktop_and_phone();
    let mut opts = options();
    opts.platform = Some("android".into());
    let c = run_on(&engine, &format!("{BOTH}{SIGN_IN}"), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(desktop.log.lock().unwrap().is_empty());
    assert!(phone.log.lock().unwrap().iter().any(|l| l.starts_with("launch app")));
}

#[tokio::test]
async fn one_platform_that_fits_needs_no_choice() {
    let (engine, _, phone) = desktop_and_phone();
    let yaml = format!("name: Phone\napp: {{ android: {{ apk: a.apk, package: dev.x }} }}\nsteps:\n{SIGN_IN}");
    let c = run_on(&engine, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(phone.log.lock().unwrap().iter().any(|l| l.starts_with("launch app")));
}

/// A rig whose device has an outside driver: another contract app, standing
/// for what the system shows.
fn rig_with_system() -> (Rig, Arc<FakeDriver>) {
    rig_with_system_on("windows")
}

fn rig_with_system_on(platform: &str) -> (Rig, Arc<FakeDriver>) {
    let hub = FakeHub::new();
    let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
    let d2 = drivers.clone();
    let system = FakeDriver::new(ContractApp::new());
    let device = Arc::new(
        FakeDevice::new(platform, hub.clone(), move |name| {
            let d = FakeDriver::new(ContractApp::new());
            d2.lock().unwrap().insert(name.into(), d.clone());
            Some(d)
        })
        .with_system(system.clone()),
    );
    let engine = Engine::new(hub, vec![device.clone()]);
    (Rig { engine, device, drivers }, system)
}

const PHONE: &str = "name: Contract\ndevices: { phone: { pin: \"4321\" } }\napp: { windows: app.exe, device: phone }\n";

#[tokio::test]
async fn system_steps_go_to_the_devices_outside_driver_not_the_app() {
    let (r, system) = rig_with_system();
    let yaml = format!(
        "{PHONE}steps:\n  - system: {{ setText: {{ id: pin, to: \"1234\" }} }}\n  - system: {{ tap: {{ id: signIn }} }}\n  - system: {{ see: {{ text: Welcome back }} }}\n  - system: {{ network: offline }}\n  - system: {{ screenshot: dialog }}\n  - see: {{ id: signIn }}\n"
    );
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(system.actions().iter().any(|a| matches!(a, Action::Tap { .. })), "the system was tapped");
    let app = r.drivers.lock().unwrap()["app"].clone();
    assert!(app.actions().is_empty(), "the app was not touched: {:?}", app.actions());
    let started: Vec<Option<String>> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::StepStarted { app, .. } => Some(app),
            _ => None,
        })
        .collect();
    assert_eq!(started[0].as_deref(), Some("system"));
    assert_eq!(started[5].as_deref(), Some("app"));
    assert!(c.artifacts().iter().any(|a| a.0 == "01-contract/screenshots/dialog.png"));
}

#[tokio::test]
async fn the_devices_pin_is_set_typed_masked_and_put_back() {
    let (r, _system) = rig_with_system();
    let yaml = format!("{PHONE}steps:\n  - system: pin\n  - system: {{ pin: \"0000\" }}\n  - see: {{ id: signIn }}\n");
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(
        r.device.log(),
        ["lock 4321", "close alerts", "clear app.exe", "launch app", "pin 4321", "pin 0000", "stop app", "unlock"],
        "locked before the app starts, unlocked after it stops"
    );
    let all = serde_json::to_string(&c.events()).unwrap();
    assert!(!has_number(&all, "4321"), "the device's PIN reached an event");
}

#[tokio::test]
async fn system_pin_needs_a_pin_from_the_flow() {
    let (r, _system) = rig_with_system();
    let c = run(&r, &flow("  - system: pin\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("bad_flow:") && msg.contains("devices: { phone: { pin:"), "{msg}");
}

#[tokio::test]
async fn a_device_without_an_outside_driver_says_so() {
    let r = rig();
    let c = run(&r, &flow("  - system: { tap: { text: Allow } }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("unsupported:") && msg.contains("no outside driver"), "{msg}");
}

#[tokio::test(start_paused = true)]
async fn a_failed_system_step_keeps_the_systems_tree() {
    let (r, _system) = rig_with_system();
    let c = run(&r, &flow("  - system: { tap: { text: Sign inn } }\n    timeout: 1s\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("no_match:") && msg.contains("Sign in"), "the nearest come from the system: {msg}");
    let tree = c.artifacts().into_iter().find(|a| a.0 == "01-contract/failures/001/tree.json").unwrap();
    assert!(String::from_utf8(tree.2).unwrap().contains("signIn"));
}

#[tokio::test(start_paused = true)]
async fn the_systems_screens_may_be_slow_without_counting_as_hung() {
    let (r, system) = rig_with_system();
    system.set_faults(Faults { slow: Some(Duration::from_secs(7)), ..Faults::default() });
    let c = run(&r, &flow("  - system: { tap: { id: signIn } }\n    timeout: 20s\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());

    system.set_faults(Faults { hung: true, ..Faults::default() });
    let c = run(&r, &flow("  - system: { tap: { id: signIn } }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("internal:") && msg.contains("device's screens gave no answer in 30s"), "{msg}");
}

// Sessions: the same run, one step at a time.

fn session_source(yaml: &str) -> FlowSource {
    FlowSource { file: "flow.yaml".into(), flow: Flow::from_yaml(yaml).unwrap() }
}

fn step(yaml: &str) -> rehearse_flow::Step {
    serde_yaml_ng::from_str(yaml).unwrap_or_else(|e| panic!("{e}: {yaml}"))
}

#[tokio::test]
async fn a_session_takes_steps_one_at_a_time_and_names_elements_by_ref() {
    let r = rig();
    let c = Collect::default();
    let bus = Bus::new(vec![Box::new(c.clone())]);
    let s = r.engine.start_session(session_source(&flow("  - wait: 1ms\n")), options(), bus).await.unwrap();
    assert_eq!(s.info().apps, ["app"]);

    let lines = s.tree(None).await.unwrap();
    let pin = lines.iter().find(|l| l.contains("id=pin")).unwrap();
    let pin_ref = pin.split_whitespace().next().unwrap().to_string();
    let sign_in =
        lines.iter().find(|l| l.contains("id=signIn")).unwrap().split_whitespace().next().unwrap().to_string();

    let typed = s.step(step(&format!("setText: {{ ref: {pin_ref}, to: \"1234\" }}"))).await.unwrap();
    assert_eq!(typed.status, StepStatus::Passed, "{typed:?}");
    let tapped = s.step(step(&format!("tap: {{ ref: {sign_in} }}"))).await.unwrap();
    assert_eq!(tapped.status, StepStatus::Passed, "{tapped:?}");
    assert!(tapped.changes.iter().any(|l| l.starts_with("+ ") && l.contains("Welcome back")), "{:?}", tapped.changes);
    assert!(tapped.changes.iter().any(|l| l.starts_with("- ") && l.contains("id=signIn")), "{:?}", tapped.changes);

    // The sign-in button is gone, so its ref no longer names anything on screen.
    let stale = s.step(step(&format!("tap: {{ ref: {sign_in} }}"))).await.unwrap();
    assert_eq!(stale.status, StepStatus::Failed);
    assert_eq!(stale.failure.unwrap().code, ErrorCode::StaleRef);
    // A failed step leaves the session running.
    let seen = s.step(step("see: { text: Welcome back }")).await.unwrap();
    assert_eq!(seen.status, StepStatus::Passed);

    let flow_yaml = s.steps().await.unwrap();
    let recorded = Flow::from_yaml(&flow_yaml).unwrap_or_else(|e| panic!("{e}\n{flow_yaml}"));
    assert_eq!(recorded.steps.len(), 3, "the failed step is not recorded:\n{flow_yaml}");
    assert!(
        flow_yaml.contains("id: pin") && flow_yaml.contains("id: signIn"),
        "refs written as selectors:\n{flow_yaml}"
    );
    assert!(!flow_yaml.contains("ref:"), "{flow_yaml}");

    s.stop().await;
    assert!(!s.is_alive());
    assert_eq!(r.device.log(), ["clear app.exe", "launch app", "stop app"]);
    assert!(matches!(c.events().last(), Some(Event::RunFinished { .. })), "the results are written at the end");
}

#[tokio::test]
async fn a_recorded_session_types_what_it_read_as_the_variable() {
    let r = rig();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    s.step(step("setText: { id: pin, to: \"1234\" }")).await.unwrap();
    let read = s.step(step("read: { id: pin, as: code }")).await.unwrap();
    assert_eq!(read.status, StepStatus::Passed, "{read:?}");
    s.step(step("setText: { id: pin, to: \"\" }")).await.unwrap();
    s.step(step("setText: { id: pin, to: \"1234\" }")).await.unwrap();
    let yaml = s.steps().await.unwrap();
    assert!(
        yaml.contains("to: '${code}'") || yaml.contains("to: \"${code}\"") || yaml.contains("to: ${code}"),
        "{yaml}"
    );
    assert_eq!(
        yaml.matches("code").count(),
        2,
        "the first 1234 was typed before anything was read:
{yaml}"
    );
    s.stop().await;
}

#[tokio::test]
async fn a_session_that_cannot_start_says_why_and_leaves_nothing_running() {
    let r = rig_with(|_| None);
    let mut o = options();
    o.workspace.timeouts.launch = rehearse_flow::Dur(Duration::from_millis(300));
    let e =
        r.engine.start_session(session_source(&flow("  - wait: 1ms\n")), o, Bus::new(Vec::new())).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::NotConnected);
    assert_eq!(r.device.log(), ["clear app.exe", "launch app", "stop app"]);
}

#[tokio::test]
async fn dropping_a_session_ends_it_as_stop_would() {
    let r = rig();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    drop(s);
    for _ in 0..50 {
        if r.device.log().contains(&"stop app".to_string()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(r.device.log(), ["clear app.exe", "launch app", "stop app"]);
}

#[tokio::test]
async fn a_session_shows_the_systems_screens_and_the_device_picture() {
    let (r, _system) = rig_with_system();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    let lines = s.tree(Some("system".into())).await.unwrap();
    assert!(lines.iter().any(|l| l.contains("id=signIn")), "{lines:?}");
    let r1 = lines.iter().find(|l| l.contains("id=signIn")).unwrap().split_whitespace().next().unwrap().to_string();
    let wrong_app = s.step(step(&format!("tap: {{ ref: {r1} }}"))).await.unwrap();
    assert_eq!(wrong_app.failure.unwrap().code, ErrorCode::BadFlow, "a system ref used on the app");
    let ok = s.step(step(&format!("system: {{ tap: {{ ref: {r1} }} }}"))).await.unwrap();
    assert_eq!(ok.status, StepStatus::Passed, "{ok:?}");
    let png = s.screenshot(None, true).await.unwrap();
    assert!(!png.is_empty());
    let yaml = s.steps().await.unwrap();
    assert!(yaml.contains("system:") && yaml.contains("id: signIn"), "{yaml}");
    s.stop().await;
}

#[tokio::test]
async fn a_session_shows_a_screen_as_data_with_steps_that_fit_each_element() {
    let r = rig();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    let look = s.inspect(None, None).await.unwrap().unwrap();
    assert!(look.picture.is_some() && look.app == "app");
    let pin = look.elements.iter().find(|e| e.id.as_deref() == Some("pin")).unwrap();
    let steps: Vec<serde_json::Value> = pin.steps.iter().map(|f| serde_json::to_value(&f.step).unwrap()).collect();
    assert_eq!(steps[0], serde_json::json!({ "setText": { "id": "pin", "to": "" } }));
    assert_eq!(pin.steps[0].needs, Some("to"));
    assert_eq!(steps[1], serde_json::json!({ "tap": { "id": "pin" } }));
    for e in &look.elements {
        for f in &e.steps {
            // Every step offered is one a flow can hold.
            let back: rehearse_flow::Step =
                serde_json::from_value(serde_json::to_value(&f.step).unwrap()).unwrap_or_else(|e| panic!("{e}: {f:?}"));
            assert_eq!(back, f.step);
        }
    }
    assert!(s.inspect(None, Some(look.seen.clone())).await.unwrap().is_none(), "nothing changed since");
    let taken = s.step(step(&format!("setText: {{ ref: {}, to: \"1234\" }}", pin.reference))).await.unwrap();
    assert_eq!(
        serde_json::to_value(taken.written.as_ref().unwrap()).unwrap(),
        serde_json::json!({ "setText": { "id": "pin", "to": "1234" } })
    );
    assert!(!serde_json::to_string(&taken).unwrap().contains("written"), "not in the answer other clients get");
    assert!(s.inspect(None, Some(look.seen)).await.unwrap().is_some(), "the field changed");

    let kept = s.written(step(&format!("see: {{ ref: {} }}", pin.reference))).await.unwrap();
    assert_eq!(serde_json::to_value(&kept).unwrap(), serde_json::json!({ "see": { "id": "pin" } }));
    assert_eq!(s.written(step("see: { ref: e99 }")).await.unwrap_err().code, ErrorCode::StaleRef);
    s.stop().await;
}

#[tokio::test]
async fn the_systems_screen_as_data_offers_system_steps() {
    let (r, _system) = rig_with_system();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    let look = s.inspect(Some("system".into()), None).await.unwrap().unwrap();
    let button = look.elements.iter().find(|e| e.id.as_deref() == Some("signIn")).unwrap();
    assert_eq!(
        serde_json::to_value(&button.steps[0].step).unwrap(),
        serde_json::json!({ "system": { "tap": { "id": "signIn" } } })
    );
    s.stop().await;
}

#[tokio::test]
async fn a_sessions_secrets_are_masked_for_a_client_and_for_a_model() {
    let r = rig();
    let mut o = options();
    o.workspace.secrets = vec!["pin".into()];
    let yaml = format!("vars: {{ pin: \"4711\", greeting: \"pin is 4711\" }}\n{}", flow("  - wait: 1ms\n"));
    let s = r.engine.start_session(session_source(&yaml), o, Bus::new(Vec::new())).await.unwrap();
    let vars = s.vars().await.unwrap();
    assert_eq!(vars["pin"], "***");
    assert_eq!(vars["greeting"], "pin is ***");
    s.step(step("setText: { id: pin, to: \"${pin}\" }")).await.unwrap();
    let missed = s.step(step("tap: { text: \"Pay ${pin}\" }\ntimeout: 10ms")).await.unwrap().failure.unwrap();
    assert!(missed.message.contains("Pay ***") && !missed.message.contains("4711"), "{}", missed.message);
    let shown = s.for_model(None, vec!["to: 4711".into()]).await.unwrap();
    assert!(!shown.elements.contains("4711") && shown.elements.contains("***"), "{}", shown.elements);
    assert_eq!(shown.texts, ["to: ***"]);
    assert!(shown.variables.contains(&"pin".to_string()));

    let no = s.step_for_model(step("run: [x]")).await.unwrap_err();
    assert_eq!(no.code, ErrorCode::Unsupported);
    let over = s.step_for_model(step("read: { id: signIn, as: greeting }")).await.unwrap_err();
    assert!(over.message.contains("already a variable"), "{over:?}");
    for _ in 0..2 {
        let own = s.step_for_model(step("read: { id: signIn, as: button }")).await.unwrap();
        assert_eq!(own.status, StepStatus::Passed, "its own, as often as it likes");
    }
    assert_eq!(s.vars().await.unwrap()["greeting"], "pin is ***");
    s.step(step("read: { id: signIn, as: button }")).await.unwrap();
    assert!(s.step_for_model(step("read: { id: signIn, as: button }")).await.is_err(), "a person's now");
    s.stop().await;
}

// Steps files, called with `flow:` and `retry: { file }`.

fn options_in(dir: &std::path::Path) -> RunOptions {
    let mut o = options();
    o.base = dir.to_path_buf();
    o
}

#[tokio::test]
async fn a_flow_calls_a_steps_file_with_its_own_values_or_the_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("shared")).unwrap();
    std::fs::write(
        dir.path().join("shared/sign-in.yaml"),
        "name: sign in\nvars: { pin: \"1234\" }\nsteps:\n  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n",
    )
    .unwrap();
    let r = rig();
    // The file's default PIN signs in; then a caller's own value wins, and the wrong PIN keeps the sign-in screen.
    let yaml = flow(
        "  - flow: shared/sign-in.yaml\n  - see: { text: Welcome back }\n  - tap: { id: signOut }\n  - flow: { file: shared/sign-in.yaml, vars: { pin: \"0000\" } }\n  - see: { id: signIn }\n",
    );
    let c = run(&r, &yaml, &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let steps: Vec<(Vec<usize>, String)> = c.steps().into_iter().map(|s| (s.0, s.1)).collect();
    assert!(
        steps.contains(&(vec![1, 1], "setText".to_string())),
        "the file's steps are numbered under the flow step: {steps:?}"
    );
    assert!(steps.contains(&(vec![4, 2], "tap".to_string())), "{steps:?}");
}

#[tokio::test(start_paused = true)]
async fn retry_runs_a_steps_file_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("look.yaml"), "steps:\n  - see: { text: Nobody }\n    timeout: 100ms\n").unwrap();
    let r = rig();
    let c = run(&r, &flow("  - retry: { times: 2, file: look.yaml }\n"), &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let tries = c.steps().iter().filter(|s| s.1 == "see").count();
    assert_eq!(tries, 3, "once, then twice more");
}

#[tokio::test]
async fn steps_files_that_call_each_other_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.yaml"), "steps:\n  - flow: b.yaml\n").unwrap();
    std::fs::write(dir.path().join("b.yaml"), "steps:\n  - flow: a.yaml\n").unwrap();
    let r = rig();
    let c = run(&r, &flow("  - flow: a.yaml\n"), &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.contains("loop: a.yaml → b.yaml → a.yaml"), "{msg}");
}

#[tokio::test]
async fn a_missing_steps_file_says_which() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    let c = run(&r, &flow("  - flow: nowhere.yaml\n"), &options_in(dir.path())).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("bad_flow:") && msg.contains("nowhere.yaml"), "{msg}");
}

#[tokio::test]
async fn the_workspaces_setup_and_ports_come_before_the_flows_own() {
    let r = rig();
    let mut o = options();
    o.workspace.reverse = vec![7000];
    // The workspace's setup fails: it ran first, as entry 1, and the flow's never ran.
    let fail = if cfg!(windows) { "[cmd, /c, exit 3]" } else { "[sh, -c, \"exit 3\"]" };
    o.workspace.setup = serde_yaml_ng::from_str(&format!("- run: {fail}\n")).unwrap();
    let ok = if cfg!(windows) { "[cmd, /c, exit 0]" } else { "[sh, -c, \"exit 0\"]" };
    let c = run(&r, &format!("{HEAD}setup:\n  - run: {ok}\nsteps:\n  - see: {{ id: pin }}\n"), &o).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("setup_failed: setup entry 1"), "{msg}");
    let setups = c.events().into_iter().filter(|e| matches!(e, Event::SetupStarted { .. })).count();
    assert_eq!(setups, 1, "the flow's own setup did not start");

    o.workspace.setup.clear();
    let c = run(&r, &format!("{HEAD}reverse: [9000]\nsteps:\n  - see: {{ id: pin }}\n"), &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(r.device.log().contains(&"open [7000, 9000]".to_string()), "{:?}", r.device.log());
}

// Steps on the app itself.

#[tokio::test]
async fn an_app_is_stopped_launched_again_killed_and_cleared_by_steps() {
    let r = rig();
    let yaml = phone_too(&format!(
        "{SIGN_IN}  - stop:\n  - launch:\n  - see: {{ id: pin }}\n  - kill:\n  - launch: {{ args: [\"--demo\"] }}\n  - clearState:\n  - launch: {{ clearState: true }}\n  - openLink: \"myapp://orders/42\"\n  - permissions: {{ camera: deny }}\n  - see: {{ id: pin }}\n"
    ));
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(
        r.device.log(),
        [
            "clear app.exe",
            "launch app",
            "stop app",
            "launch app",
            "kill",
            "stop app",
            "launch app --demo",
            "stop app",
            "clear app.exe",
            "clear app.exe",
            "launch app",
            "link myapp://orders/42",
            "permissions camera=deny",
            "stop app"
        ]
    );
}

#[tokio::test]
async fn a_link_starts_an_app_a_step_ended_on_a_phone() {
    let (r, _) = rig_with_system_on("android");
    let yaml = phone_too(&format!(
        "{SIGN_IN}  - openLink: \"myapp://orders/41\"\n  - kill:\n  - openLink: \"myapp://orders/42\"\n  - see: {{ id: pin }}\n  - stop:\n  - openLink: \"myapp://orders/43\"\n  - see: {{ id: pin }}\n"
    ));
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(
        r.device.log(),
        [
            "clear ?",
            "launch app",
            "link myapp://orders/41",
            "kill",
            "stop app",
            "launch app from myapp://orders/42",
            "stop app",
            "launch app from myapp://orders/43",
            "stop app"
        ]
    );
}

#[tokio::test]
async fn a_link_starts_no_app_where_the_device_cannot_hand_it_the_run() {
    let r = rig();
    let c = run(&r, &flow("  - kill:\n  - openLink: \"myapp://orders/42\"\n  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(msg.starts_with("not_connected:") && msg.contains("was ended by a `kill` step"), "{msg}");
    assert!(r.device.log().contains(&"link myapp://orders/42".to_string()), "{:?}", r.device.log());
}

#[tokio::test]
async fn alerts_left_by_an_earlier_flow_are_closed_before_one_that_looks_at_the_systems_screens() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("allow.yaml"), "steps:\n  - system: { see: { id: pin } }\n").unwrap();
    for (steps, closed) in [
        ("  - system: { see: { id: pin } }\n", true),
        ("  - repeat: { times: 1, steps: [{ system: { see: { id: pin } } }] }\n", true),
        ("  - flow: allow.yaml\n", true),
        ("  - see: { id: pin }\n", false),
    ] {
        let (r, _) = rig_with_system();
        let c = run(&r, &flow(steps), &options_in(dir.path())).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        let log = r.device.log();
        let at = |what: &str| log.iter().position(|l| l == what);
        assert_eq!(at("close alerts").is_some(), closed, "{steps}{log:?}");
        assert!(!closed || at("close alerts") < at("launch app"), "{log:?}");
    }
}

#[tokio::test]
async fn a_step_on_an_app_a_step_stopped_says_to_launch_it() {
    let r = rig();
    let c = run(&r, &flow("  - stop:\n  - tap: { id: signIn }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let msg = c.failure_message();
    assert!(
        msg.starts_with("not_connected:") && msg.contains("was stopped by a `stop` step") && msg.contains("`launch`"),
        "{msg}"
    );
}

#[tokio::test]
async fn back_needs_a_device_with_its_own_screens() {
    // Where there is no back button, it is refused for that, before any outside driver is asked for.
    let r = rig();
    let c = run(&r, &phone_too("  - back:\n"), &options()).await;
    let m = c.failure_message();
    assert!(m.starts_with("unsupported: `back` can't be done on windows: only Android has a back button"), "{m}");
    let (r, system) = rig_with_system_on("android");
    let c = run(&r, &phone_too("  - back:\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(system.actions().iter().any(|a| matches!(a, Action::Key { key } if key == "back")));
}

// The `http` step, against a small backend on this machine.

/// A backend: `POST /login` answers a token, `POST /cookie-login` sets a cookie,
/// `GET /sales` and `GET /me` need them, `GET /later` is done on the third ask, and
/// `GET /basic` answers the manager's `Basic` header.
async fn backend() -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let asked = asked.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let mut got = 0;
                // Read the head, then as much body as it says.
                loop {
                    let n = s.read(&mut buf[got..]).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got += n;
                    let text = String::from_utf8_lossy(&buf[..got]).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let len = text
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if got >= end + 4 + len {
                            break;
                        }
                    }
                }
                let req = String::from_utf8_lossy(&buf[..got]).to_string();
                let first = req.lines().next().unwrap_or_default().to_string();
                let lower = req.to_lowercase();
                let (status, extra, body) = if first.starts_with("POST /login") {
                    if req.contains("\"password\":\"s3cret-pw\"") {
                        ("200 OK", "", r#"{"token":"tok-123456"}"#.to_string())
                    } else {
                        ("403 Forbidden", "", r#"{"error":"bad password"}"#.to_string())
                    }
                } else if first.starts_with("POST /cookie-login") {
                    ("200 OK", "set-cookie: sid=cookie-987; Path=/; HttpOnly\r\n", "{}".to_string())
                } else if first.starts_with("GET /sales") {
                    if lower.contains("authorization: bearer tok-123456") {
                        (
                            "200 OK",
                            "",
                            r#"{"items":[{"id":7,"by":"manager","total":12.5},{"id":8,"by":"staff"}]}"#.to_string(),
                        )
                    } else {
                        ("401 Unauthorized", "", r#"{"error":"sign in"}"#.to_string())
                    }
                } else if first.starts_with("GET /me") {
                    if lower.contains("cookie: sid=cookie-987") {
                        ("200 OK", "", r#"{"name":"Ann"}"#.to_string())
                    } else {
                        ("401 Unauthorized", "", "{}".to_string())
                    }
                } else if first.starts_with("POST /upload") {
                    // What arrived, echoed: the content type and the body.
                    let kind = req
                        .lines()
                        .find_map(|l| l.to_lowercase().strip_prefix("content-type:").map(|v| v.trim().to_string()))
                        .unwrap_or_default();
                    let body = req.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
                    ("200 OK", "", serde_json::json!({ "type": kind, "body": body }).to_string())
                } else if first.starts_with("GET /basic") {
                    // An app logging the header it sent: the account's user and password, in base64.
                    ("200 OK", "", r#"{"sent":"Basic bWFuYWdlcjpzM2NyZXQtcHc="}"#.to_string())
                } else if first.starts_with("GET /later") {
                    let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    ("200 OK", "", format!(r#"{{"done":{}}}"#, n >= 3))
                } else {
                    ("404 Not Found", "", "nothing here".to_string())
                };
                let out = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(out.as_bytes()).await;
            });
        }
    });
    port
}

fn http_flow(port: u16, steps: &str) -> String {
    format!(
        "{HEAD}vars:\n  server: http://127.0.0.1:{port}\naccounts:\n  manager: {{ post: \"${{server}}/login\", body: {{ user: manager, password: s3cret-pw }}, token: $.token }}\n  ann: {{ post: \"${{server}}/cookie-login\" }}\nsteps:\n{steps}"
    )
}

#[tokio::test]
async fn http_checks_the_backend_signed_in_and_saves_what_it_found() {
    let port = backend().await;
    let r = rig();
    let yaml = http_flow(
        port,
        "  - http:\n      get: \"${server}/sales\"\n      account: manager\n      expect:\n        - status: 200\n        - { path: $.items, count: 2 }\n        - { path: \"$.items[0].by\", equals: manager }\n        - { path: \"$.items[0].total\", equals: 12.5 }\n        - { path: \"$.items[1].id\", matches: \"[0-9]+\" }\n        - { path: $.missing, exists: false }\n      save: { saleId: \"$.items[0].id\" }\n  - http: { get: \"${server}/sales?id=${saleId}\", account: manager, expect: [ { status: 200 } ] }\n  - http: { get: \"${server}/me\", account: ann, expect: [ { path: $.name, equals: Ann } ] }\n  - http: { get: \"${server}/later\", within: 5s, expect: [ { path: $.done, equals: true } ] }\n",
    );
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let all = serde_json::to_string(&c.events()).unwrap();
    for secret in ["tok-123456", "s3cret-pw", "cookie-987"] {
        assert!(!all.contains(secret), "`{secret}` reached an event");
    }
    assert!(all.contains("/sales?id=7"), "the saved id was used: a log line names the request");
    assert_eq!(all.matches("/later → 200").count(), 3, "asked until done: twice not, then done");
}

#[tokio::test]
async fn an_accounts_basic_header_is_masked_where_an_answer_shows_it() {
    let port = backend().await;
    let r = rig();
    let yaml =
        http_flow(port, "  - http: { get: \"${server}/basic\", account: manager, expect: [ { status: 500 } ] }\n");
    let c = run(&r, &yaml, &options()).await;
    let msg = c.failure_message();
    assert!(msg.contains("Basic ***"), "the answer is in the message, its header masked: {msg}");
    let all = serde_json::to_string(&c.events()).unwrap();
    assert!(!all.contains("bWFuYWdlcjpzM2NyZXQtcHc"), "the base64 of `manager:s3cret-pw` reached an event");
}

#[tokio::test]
async fn a_failed_http_check_says_what_was_wanted_and_what_came() {
    let port = backend().await;
    let r = rig();
    let yaml = http_flow(
        port,
        "  - http: { get: \"${server}/sales\", expect: [ { status: 200 }, { path: $.items, count: 3 } ] }\n",
    );
    let c = run(&r, &yaml, &options()).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("http_failed: GET http://127.0.0.1"), "{msg}");
    assert!(
        msg.contains("status: wanted 200, got 401") && msg.contains("the answer: 401 {\"error\":\"sign in\"}"),
        "{msg}"
    );

    let bad = http_flow(port, "  - http: { get: \"${server}/sales\", account: nobody }\n");
    let c = run(&r, &bad, &options()).await;
    assert!(c.failure_message().contains("no account is called `nobody`"), "{}", c.failure_message());

    let wrong_pw = format!(
        "{HEAD}accounts:\n  m: {{ post: \"http://127.0.0.1:{port}/login\", body: {{ password: nope-nope }}, token: $.token }}\nsteps:\n  - http: {{ get: \"http://127.0.0.1:{port}/sales\", account: m }}\n"
    );
    let c = run(&r, &wrong_pw, &options()).await;
    let msg = c.failure_message();
    assert!(msg.contains("could not sign in") && msg.contains("403") && !msg.contains("nope-nope"), "{msg}");
}

#[tokio::test]
async fn over_mcp_a_request_reaches_only_this_machine_and_hosts_the_files_name() {
    let r = rig();
    let mut o = options();
    o.allow_commands = false;
    let c = run(&r, &flow("  - http: { get: \"https://example.invalid/x\" }\n"), &o).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("unsupported:") && msg.contains("example.invalid"), "{msg}");
    // Named in the flow's file: let through (and then fails to connect, which is another matter).
    let named = format!(
        "{HEAD}vars:\n  api: https://example.invalid\nsteps:\n  - http: {{ get: \"${{api}}/x\", timeout: 2s }}\n"
    );
    let c = run(&r, &named, &o).await;
    assert!(c.failure_message().starts_with("http_failed:"), "{}", c.failure_message());
}

// While a step waits, the apps are watched.

#[tokio::test(start_paused = true)]
async fn an_app_that_hangs_while_a_step_waits_is_told_at_once() {
    let r = rig();
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { hung: true, ..Default::default() });
        }
    });
    let started = tokio::time::Instant::now();
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 60s\n  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Hung], "{}", c.failure_message());
    assert!(c.failure_message().contains("while the step waited"), "{}", c.failure_message());
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "told within seconds, not after the minute: {:?}",
        started.elapsed()
    );
    let steps = c.steps();
    assert_eq!(steps[1].1, "wait");
    assert_eq!(steps[1].3, Some(ErrorCode::AppHung), "the wait itself fails");
}

#[tokio::test(start_paused = true)]
async fn an_app_whose_connection_goes_while_a_step_waits_is_crashed() {
    let r = rig();
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { crashed: true, ..Default::default() });
        }
    });
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 60s\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Crashed], "{}", c.failure_message());
}

#[tokio::test(start_paused = true)]
async fn a_wait_with_healthy_apps_just_waits() {
    let r = rig();
    let c = run(&r, &flow("  - wait: 5s\n  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test]
async fn the_steps_app_is_brought_forward_only_when_another_is_in_front() {
    let r = rig();
    let yaml = "name: Two\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n  - on: b\n    see: { id: pin }\n  - on: a\n    see: { id: pin }\n  - on: a\n    tap: { id: signIn }\n  - on: b\n    see: { id: pin }\n  - system: { key: home }\n    optional: true\n";
    let c = run(&r, yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let fronts: Vec<String> = r.device.log().into_iter().filter(|l| l.starts_with("front")).collect();
    // b started last, so it was in front: a comes forward once, then b once.
    assert_eq!(fronts, ["front a.exe", "front b.exe"]);
}

// JavaScript: `${…}` expressions, `script`, `eval`, `check`.

#[tokio::test]
async fn scripts_build_output_that_later_steps_use() {
    let dir = tempfile::tempdir().unwrap();
    let port = backend().await;
    std::fs::write(
        dir.path().join("order.js"),
        "var a = http.get(server + '/sales', { headers: { authorization: 'Bearer tok-123456' } });\n\
         output.items = a.body.items;\n\
         console.log('found', output.items.length, 'sales');\n",
    )
    .unwrap();
    let r = rig();
    let yaml = format!(
        "{HEAD}vars:\n  server: http://127.0.0.1:{port}\n  pin: 1234\nsteps:\n  - script: order.js\n  - eval: ${{output.total = output.items.length}}\n  - check: ${{output.total == 2 && output.items[0].by === 'manager'}}\n  - setText: {{ id: pin, to: \"${{String(pin).split('').join('')}}\" }}\n  - tap: {{ id: signIn }}\n  - see: {{ text: \"${{['Welcome', 'back'].join(' ')}}\" }}\n"
    );
    let c = run(&r, &yaml, &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let logs: Vec<String> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Log { message, .. } => Some(message),
            _ => None,
        })
        .collect();
    assert!(logs.contains(&"found 2 sales".to_string()), "console.log reaches the step's log: {logs:?}");
}

#[tokio::test]
async fn a_check_that_does_not_hold_says_what_it_was() {
    let r = rig();
    let c = run(&r, &format!("{HEAD}vars:\n  n: 3\nsteps:\n  - check: ${{n > 5}}\n"), &options()).await;
    let msg = c.failure_message();
    assert!(msg.starts_with("check_failed: `n > 5` is not true: it is false"), "{msg}");
    let c = run(&r, &flow("  - eval: ${nobody.x}\n"), &options()).await;
    assert!(c.failure_message().contains("ReferenceError: nobody is not defined"), "{}", c.failure_message());
}

#[tokio::test]
async fn a_script_past_its_limit_fails_its_step() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("spin.js"), "while (true) {}").unwrap();
    let r = rig();
    let mut o = options_in(dir.path());
    o.workspace.timeouts.script = rehearse_flow::Dur(Duration::from_millis(300));
    let started = std::time::Instant::now();
    let c = run(&r, &flow("  - script: spin.js\n"), &o).await;
    assert!(c.failure_message().contains("past its limit"), "{}", c.failure_message());
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A till on the desktop and a team app on a phone, in one flow.
const TWO_DEVICES: &str = "name: Till and phone
devices:
  desk: {}
  phone: { pin: \"1111\" }
apps:
  till: { windows: till.exe, device: desk }
  team: { android: { apk: team.apk, package: dev.team }, device: phone }
reverse: [8080]
steps:
  - { on: till, setText: { id: pin, to: \"1234\" } }
  - { on: till, tap: { id: signIn } }
  - { on: team, setText: { id: pin, to: \"1234\" } }
  - { on: team, tap: { id: signIn } }
  - { on: team, see: { text: Welcome back } }
";

#[tokio::test]
async fn apps_on_two_devices_each_run_on_their_own() {
    let (engine, desktop, phone) = desktop_and_phone();
    let c = run_on(&engine, TWO_DEVICES, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let (d, p) = (desktop.log(), phone.log());
    assert!(d.iter().any(|l| l == "launch till") && !d.iter().any(|l| l == "launch team"), "{d:?}");
    assert!(p.iter().any(|l| l == "launch team") && !p.iter().any(|l| l == "launch till"), "{p:?}");
    // Each device readied as its own entry says, its ports opened, and all put back.
    assert!(p.contains(&"lock 1111".to_string()) && p.contains(&"unlock".to_string()), "{p:?}");
    assert!(!d.iter().any(|l| l.starts_with("lock")), "{d:?}");
    for log in [&d, &p] {
        assert!(log.contains(&"open [8080]".to_string()) && log.contains(&"close [8080]".to_string()), "{log:?}");
        // One app on each: neither is brought forward.
        assert!(!log.iter().any(|l| l.starts_with("front")), "{log:?}");
    }
}

#[tokio::test]
async fn a_system_step_goes_to_the_device_its_app_is_on() {
    let hub = FakeHub::new();
    let make = |_: &str| Some(FakeDriver::new(ContractApp::new()));
    let desk_screens = FakeDriver::new(ContractApp::new());
    let phone_screens = FakeDriver::new(ContractApp::new());
    let desktop = Arc::new(FakeDevice::new("windows", hub.clone(), make).with_system(desk_screens.clone()));
    let phone = Arc::new(FakeDevice::new("android", hub.clone(), make).with_system(phone_screens.clone()));
    let engine = Engine::new(hub, vec![desktop.clone(), phone.clone()]);
    let yaml = TWO_DEVICES.replace(
        "steps:\n",
        "steps:\n  - { on: team, system: pin }\n  - { on: team, system: { tap: { id: signIn } } }\n  - { on: till, system: { key: escape } }\n",
    );
    let c = run_on(&engine, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(phone.log().contains(&"pin 1111".to_string()), "the PIN of the phone's entry, typed on the phone");
    let taps = |d: &FakeDriver| d.actions().iter().filter(|a| matches!(a, Action::Tap { .. })).count();
    assert_eq!(taps(&phone_screens), 1, "`on: team` sends it to the phone's screens");
    assert_eq!(taps(&desk_screens), 0);
    // `on: till` sends it to the desktop.
    assert!(desk_screens.actions().iter().any(|a| matches!(a, Action::Key { key } if key == "escape")));
}

#[tokio::test]
async fn two_phones_that_could_each_be_one_device_are_never_guessed_between() {
    let hub = FakeHub::new();
    let make = |_: &str| Some(FakeDriver::new(ContractApp::new()));
    let a = Arc::new(FakeDevice::new("android", hub.clone(), make).with_serial("emulator-5554"));
    let b = Arc::new(FakeDevice::new("android", hub.clone(), make).with_serial("emulator-5556"));
    let engine = Engine::new(hub, vec![a.clone(), b.clone()]);
    let yaml = "name: Two phones
devices: { cashier: {}, manager: {} }
apps:
  till: { android: { apk: t.apk, package: dev.till }, device: cashier }
  team: { android: { apk: m.apk, package: dev.team }, device: manager }
steps:
  - { on: till, tap: { id: signIn } }
  - { on: team, tap: { id: signIn } }
";
    // Nor for a flow that names no device at all.
    let plain = "name: One phone
app: { android: { apk: t.apk, package: dev.till } }
steps:
  - tap: { id: signIn }
";
    let c = run_on(&engine, plain, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    assert!(c.failure_message().contains("any of emulator-5554, emulator-5556"), "{}", c.failure_message());
    let c = run_on(&engine, yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    let m = c.failure_message();
    assert!(m.contains("could be any of emulator-5554, emulator-5556: choose with --device cashier=SERIAL"), "{m}");
    assert!(a.log().is_empty() && b.log().is_empty(), "nothing started");

    let mut opts = options();
    opts.devices.insert("cashier".into(), "emulator-5556".into());
    opts.devices.insert("manager".into(), "emulator-5554".into());
    let c = run_on(&engine, yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(b.log().iter().any(|l| l == "launch till") && a.log().iter().any(|l| l == "launch team"));
}

#[tokio::test]
async fn a_variable_chooses_only_for_the_apps_whose_device_nobody_named() {
    let hub = FakeHub::new();
    let make = |_: &str| Some(FakeDriver::new(ContractApp::new()));
    let phone =
        |serial: &str, chosen| FakeDevice::new("android", hub.clone(), make).with_serial(serial).with_chosen(chosen);
    let a = Arc::new(phone("emulator-5554", true));
    let b = Arc::new(phone("emulator-5556", false));
    let engine = Engine::new(hub.clone(), vec![a.clone(), b.clone()]);
    let launched = |d: &FakeDevice, app: &str| d.log().iter().any(|l| *l == format!("launch {app}"));
    // A flow that names no device runs on the one the variable names, without asking.
    let plain = "name: One phone
app: { android: { apk: t.apk, package: dev.till } }
steps:
  - tap: { id: signIn }
";
    let c = run_on(&engine, plain, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(launched(&a, "app") && b.log().is_empty(), "{:?}", b.log());
    // `--device manager=…` names the other; the cashier's, which nobody named, is the variable's.
    let two = "name: Two phones
devices: { cashier: {}, manager: {} }
apps:
  till: { android: { apk: t.apk, package: dev.till }, device: cashier }
  team: { android: { apk: m.apk, package: dev.team }, device: manager }
steps:
  - { on: till, tap: { id: signIn } }
  - { on: team, tap: { id: signIn } }
";
    let mut opts = options();
    opts.devices.insert("manager".into(), "emulator-5556".into());
    let c = run_on(&engine, two, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(launched(&a, "till") && launched(&b, "team"), "{:?} {:?}", a.log(), b.log());
    // One that names nothing here is no reason to take another: it is said.
    let engine = Engine::new(hub.clone(), vec![b.clone()]);
    let c = run_on(&engine, plain, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    let m = c.failure_message();
    assert!(m.contains("FAKE_SERIAL names none of those attached that can: emulator-5556"), "{m}");
}

#[tokio::test]
async fn a_device_entrys_platform_chooses_between_builds() {
    let (engine, desktop, phone) = desktop_and_phone();
    // The till has builds for both; its entry says the phone, the team app is on the desktop.
    let yaml = "name: Both
devices: { pos: { platform: android }, office: {} }
apps:
  till: { windows: till.exe, android: { apk: t.apk, package: dev.till }, device: pos }
  team: { windows: team.exe, device: office }
steps:
  - { on: till, tap: { id: signIn } }
  - { on: team, tap: { id: signIn } }
";
    let c = run_on(&engine, yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(phone.log().iter().any(|l| l == "launch till"), "{:?}", phone.log());
    assert!(desktop.log().iter().any(|l| l == "launch team"), "{:?}", desktop.log());
}

#[tokio::test]
async fn a_system_step_with_no_on_in_a_flow_on_two_devices_asks_which() {
    let (engine, _, _) = desktop_and_phone();
    let yaml = TWO_DEVICES.replace("steps:\n", "steps:\n  - { system: { key: escape } }\n");
    let c = run_on(&engine, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let m = c.failure_message();
    assert!(m.contains("a `system:` step needs `on:`"), "{m}");
}

#[tokio::test(start_paused = true)]
async fn an_app_that_stops_answering_is_named_with_the_dialog_the_system_shows() {
    let r = rig();
    *r.device.dialog.lock().unwrap() = Some("Android shows that dev.x isn't responding".into());
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(3)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { hung: true, ..Default::default() });
        }
    });
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 60s\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Hung], "{}", c.failure_message());
    let m = c.failure_message();
    assert!(m.contains("stopped answering") && m.ends_with("; Android shows that dev.x isn't responding []"), "{m}");
}

#[tokio::test]
async fn system_pin_on_an_app_that_names_no_device_types_the_flows_one_pin() {
    let (r, _) = rig_with_system();
    let yaml = "name: Two apps\ndevices: { phone: { pin: \"2580\" } }\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n  - { on: a, system: pin }\n";
    let c = run(&r, yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(r.device.log().contains(&"pin 2580".to_string()), "{:?}", r.device.log());
}

fn rig_doing(steps: &[rehearse_ports::DeviceStep]) -> Rig {
    let hub = FakeHub::new();
    let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
    let d2 = drivers.clone();
    let device = Arc::new(
        FakeDevice::new("windows", hub.clone(), move |name| {
            let d = FakeDriver::new(ContractApp::new());
            d2.lock().unwrap().insert(name.into(), d.clone());
            Some(d)
        })
        .with_steps(steps),
    );
    let engine = Engine::new(hub, vec![device.clone()]);
    Rig { engine, device, drivers }
}

#[tokio::test(start_paused = true)]
async fn device_steps_change_the_device_and_say_so() {
    use rehearse_ports::DeviceStep as D;
    let r = rig_doing(&[D::Location, D::Orientation, D::DarkMode, D::Window, D::AddMedia]);
    let media = std::env::temp_dir().join("rehearse-media-test.jpg");
    std::fs::write(&media, b"jpeg").unwrap();
    let steps = format!(
        "  - check: \"${{rehearse.darkMode == false}}\"\n  - location: \"52.37,4.89\"\n  - travel: {{ route: [\"0,0\", \"10,0\"], duration: 2s }}\n  - orientation: landscape\n  - darkMode: true\n  - check: \"${{rehearse.darkMode}}\"\n  - window: {{ width: 800, height: 600 }}\n  - addMedia: {}\n",
        media.file_name().unwrap().to_string_lossy()
    );
    let c = run(&r, &phone_too(&steps), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let log = r.device.log();
    let has = |l: &str| log.iter().any(|x| x == l);
    assert!(has("location 52.37,4.89") && has("orientation landscape") && has("dark on"), "{log:?}");
    assert!(has("resize 800x600") && has("media rehearse-media-test.jpg"), "{log:?}");
    // The journey: a place each second, from the start to the end.
    let journey: Vec<&String> = log.iter().filter(|l| l.starts_with("location ") && !l.contains("52.37")).collect();
    assert_eq!(journey, ["location 0,0", "location 5,0", "location 10,0"], "{log:?}");
}

#[tokio::test]
async fn a_device_step_the_device_cant_do_is_unsupported_by_name() {
    let r = rig();
    let c = run(&r, &phone_too("  - orientation: landscape\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    assert!(
        c.failure_message().starts_with("unsupported: `orientation` can't be done on windows"),
        "{}",
        c.failure_message()
    );
}

#[tokio::test]
async fn the_clipboard_is_set_and_read_and_the_keyboard_put_away() {
    let r = rig();
    let c = run(
        &r,
        &flow("  - setText: { id: pin, to: \"1234\" }\n  - clipboard: SAVE-10\n  - clipboard: { as: copied }\n  - check: \"${copied == 'SAVE-10'}\"\n  - hideKeyboard:\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let actions = r.drivers.lock().unwrap()["app"].actions();
    assert!(actions.contains(&Action::SetClipboard { text: "SAVE-10".into() }), "{actions:?}");
    assert!(actions.contains(&Action::HideKeyboard), "{actions:?}");
}

/// A flow whose app is a web page.
fn on_the_web(steps: &str) -> String {
    format!("name: F\napp: {{ web: site, driver: outside }}\nsteps:\n{steps}")
}

/// A browser, whose page is the contract's app, and a workspace with files to choose.
fn browser_and_files() -> (Rig, tempfile::TempDir) {
    let hub = FakeHub::new();
    let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
    let d2 = drivers.clone();
    let device = Arc::new(FakeDevice::new("web", hub.clone(), move |name| {
        let d = FakeDriver::new(ContractApp::new());
        d2.lock().unwrap().insert(name.into(), d.clone());
        Some(d)
    }));
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("fixtures")).unwrap();
    for f in ["fixtures/a.csv", "fixtures/b.csv", ".env", ".env.staging"] {
        std::fs::write(dir.path().join(f), "x").unwrap();
    }
    (Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers }, dir)
}

#[tokio::test]
async fn files_of_the_workspace_are_chosen_by_their_whole_path() {
    let (r, dir) = browser_and_files();
    let steps = "  - eval: \"${output.second = 'fixtures/b.csv'}\"\n  - chooseFile: { id: signIn, file: fixtures/a.csv }\n  - chooseFile: { id: signIn, file: [fixtures/a.csv, \"${output.second}\"] }\n";
    let c = run(&r, &on_the_web(steps), &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let whole = |f: &str| std::path::absolute(dir.path().join("fixtures").join(f)).unwrap();
    let chosen = r.drivers.lock().unwrap()["app"].chosen();
    assert_eq!(chosen, [vec![whole("a.csv")], vec![whole("a.csv"), whole("b.csv")]]);
}

/// An app with its own driver on the web: its driver taps, and the browser's gives the files.
#[tokio::test]
async fn an_app_with_its_own_driver_on_the_web_is_given_files_through_its_browser() {
    // As the Flutter driver says hello: it can't choose files, and names no such action.
    let mut hello = fake_hello("web");
    hello.actions.retain(|a| a != "chooseFile");
    let (app, outside) = (FakeDriver::with_hello(ContractApp::new(), hello), FakeDriver::new(ContractApp::new()));
    let (hub, page) = (FakeHub::new(), app.clone());
    let device = FakeDevice::new("web", hub.clone(), move |_| Some(page.clone())).with_system(outside.clone());
    outside.set_opens_chooser(true);
    let engine = Engine::new(hub, vec![Arc::new(device)]);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.csv"), "x").unwrap();
    let yaml = "name: F\napp: { web: site }\nsteps:\n  - chooseFile: { id: signIn, file: a.csv }\n";
    let c = run_on(&engine, yaml, &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(outside.chosen(), [vec![std::path::absolute(dir.path().join("a.csv")).unwrap()]]);
    assert!(matches!(app.actions()[..], [Action::Tap { node: Some(_), .. }]), "{:?}", app.actions());
}

/// A session on a page whose taps open file choosers, its driver, and the folder of its files.
async fn a_session_of_choosers() -> (rehearse_core::Session, Arc<FakeDriver>, tempfile::TempDir) {
    let (r, dir) = browser_and_files();
    let s = r
        .engine
        .start_session(session_source(&on_the_web("  - wait: 1ms\n")), options_in(dir.path()), Bus::new(Vec::new()))
        .await
        .unwrap();
    let page = r.drivers.lock().unwrap()["app"].clone();
    page.set_opens_chooser(true);
    (s, page, dir)
}

/// The tap's answer names the step that gives the chooser its files. Taken next, it answers the one that
/// is open: a menu's item is gone once it was tapped, and could not be tapped again.
#[tokio::test]
async fn a_sessions_tap_that_opens_a_file_chooser_names_the_step_to_take_in_its_place() {
    let (s, page, dir) = a_session_of_choosers().await;
    let tapped = s.step(step("tap: { id: signIn }")).await.unwrap();
    assert_eq!(tapped.status, StepStatus::Passed, "{tapped:?}");
    let answer = serde_json::to_value(&tapped).unwrap();
    assert_eq!(
        answer["instead"],
        serde_json::json!({ "step": { "chooseFile": { "id": "signIn", "file": "" } }, "needs": "file" })
    );
    let taps = page.actions().len();

    // A file that isn't there leaves the chooser open, for the one that is.
    let missing = s.step(step("chooseFile: { id: signIn, file: fixtures/none.csv }")).await.unwrap();
    assert_eq!(missing.status, StepStatus::Failed);
    let given = s.step(step("chooseFile: { id: signIn, file: fixtures/a.csv }")).await.unwrap();
    assert_eq!(given.status, StepStatus::Passed, "{given:?}");
    assert!(given.instead.is_none() && given.element == tapped.element, "{given:?}");
    assert_eq!(page.actions().len(), taps, "nothing was tapped again");
    assert_eq!(page.chosen(), [vec![std::path::absolute(dir.path().join("fixtures/a.csv")).unwrap()]]);

    // The flow gets the one step, which does both.
    let flow = Flow::from_yaml(&s.steps().await.unwrap()).unwrap();
    let verbs: Vec<&str> = flow.steps.iter().map(|s| s.kind.verb()).collect();
    assert_eq!(verbs, ["chooseFile"]);
    s.stop().await;
}

/// As the tap named its element: by its ref, which nothing on screen has any more, or by what a flow writes.
#[tokio::test]
async fn an_open_chooser_is_answered_by_the_ref_that_was_tapped_too() {
    let (s, page, _dir) = a_session_of_choosers().await;
    // With its PIN typed, the button goes as it is tapped.
    s.step(step("setText: { id: pin, to: \"1234\" }")).await.unwrap();
    let lines = s.tree(None).await.unwrap();
    let e = lines.iter().find(|l| l.contains("id=signIn")).unwrap().split_whitespace().next().unwrap().to_string();
    s.step(step(&format!("tap: {{ ref: {e} }}"))).await.unwrap();
    assert!(!s.tree(None).await.unwrap().iter().any(|l| l.contains("id=signIn")));
    let taps = page.actions().len();
    let given = s.step(step(&format!("chooseFile: {{ ref: {e}, file: fixtures/a.csv }}"))).await.unwrap();
    assert_eq!(given.status, StepStatus::Passed, "{given:?}");
    assert_eq!((page.actions().len(), page.chosen().len()), (taps, 1));
    let flow = s.steps().await.unwrap();
    assert!(flow.contains("id: signIn") && !flow.contains("ref:"), "{flow}");
    s.stop().await;
}

#[tokio::test]
async fn a_step_that_is_not_the_choosers_closes_it_as_a_person_who_cancels() {
    let (s, page, dir) = a_session_of_choosers().await;
    s.step(step("tap: { id: signIn }")).await.unwrap();
    assert!(s.tree(None).await.is_ok() && page.chosen().is_empty(), "a look leaves it open");
    let other = s.step(step("see: { id: pin }")).await.unwrap();
    assert_eq!(other.status, StepStatus::Passed, "{other:?}");
    assert_eq!(page.chosen(), [Vec::<std::path::PathBuf>::new()], "closed, with no file");
    // From then on the step taps, as it does in a flow.
    let taps = page.actions().len();
    s.step(step("chooseFile: { id: signIn, file: fixtures/a.csv }")).await.unwrap();
    assert_eq!(page.chosen()[1], [std::path::absolute(dir.path().join("fixtures/a.csv")).unwrap()]);
    assert_eq!(page.actions().len(), taps, "by the fake's own way of choosing");
    let verbs: Vec<String> =
        Flow::from_yaml(&s.steps().await.unwrap()).unwrap().steps.iter().map(|s| s.kind.verb().to_string()).collect();
    assert_eq!(verbs, ["tap", "see", "chooseFile"], "what was tapped and cancelled is what was done");
    s.stop().await;
}

/// A step that gave its file to nothing is not in the tap's place, though it may fail and be passed over.
#[tokio::test]
async fn a_tap_stays_in_the_flow_until_its_chooser_was_answered() {
    let (s, page, _dir) = a_session_of_choosers().await;
    s.step(step("tap: { id: signIn }")).await.unwrap();
    let missing = "chooseFile: { id: signIn, file: fixtures/none.csv }\noptional: true";
    let passed_over = s.step(step(missing)).await.unwrap();
    assert_eq!(passed_over.status, StepStatus::Warned, "{passed_over:?}");
    let verbs = |yaml: String| -> Vec<String> {
        Flow::from_yaml(&yaml).unwrap().steps.iter().map(|s| s.kind.verb().to_string()).collect()
    };
    assert_eq!(verbs(s.steps().await.unwrap()), ["tap", "chooseFile"]);
    assert!(page.chosen().is_empty(), "still open");
    s.stop().await;
}

/// A tap that failed is not the flow's, and nor is a step in its place.
#[tokio::test]
async fn a_tap_that_failed_names_no_step_for_the_chooser_it_opened() {
    let (r, dir) = browser_and_files();
    let mut o = options_in(dir.path());
    o.workspace.fail_on_app_error = true;
    let s =
        r.engine.start_session(session_source(&on_the_web("  - wait: 1ms\n")), o, Bus::new(Vec::new())).await.unwrap();
    let page = r.drivers.lock().unwrap()["app"].clone();
    page.set_opens_chooser(true);
    page.error("Bad state");
    let tapped = s.step(step("tap: { id: signIn }")).await.unwrap();
    assert_eq!(tapped.status, StepStatus::Failed, "{tapped:?}");
    assert!(tapped.instead.is_none(), "{tapped:?}");
    assert_eq!(page.chosen(), [Vec::<std::path::PathBuf>::new()], "its chooser is closed");
    s.stop().await;
}

/// A run's taps open what they open: only a session has someone to ask for the file.
#[tokio::test]
async fn a_flows_tap_holds_no_chooser_back_and_a_sessions_other_taps_say_nothing_of_one() {
    let (r, dir) = browser_and_files();
    let c = run(&r, &on_the_web("  - tap: { id: signIn }\n"), &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(r.drivers.lock().unwrap()["app"].watched(), 0);

    let (s, page, _dir) = a_session_of_choosers().await;
    page.set_opens_chooser(false);
    let tapped = s.step(step("tap: { id: signIn }")).await.unwrap();
    assert!(tapped.instead.is_none() && page.watched() == 1, "{tapped:?}");
    assert!(!serde_json::to_string(&tapped).unwrap().contains("instead"));
    s.step(step("see: { id: pin }")).await.unwrap();
    assert!(page.chosen().is_empty(), "there was none to close");
    s.stop().await;
}

#[tokio::test]
async fn a_file_outside_the_workspace_or_that_is_not_there_is_never_chosen() {
    let (r, dir) = browser_and_files();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let whole = outside.path().to_string_lossy().replace('\\', "/");
    for (named, why) in [
        ("../secret.txt", "stays inside it"),
        (whole.as_str(), "stays inside it"),
        ("fixtures", "no file at"),
        ("fixtures/c.csv", "no file at"),
    ] {
        let step = format!("  - chooseFile: {{ id: signIn, file: \"{named}\" }}\n");
        let c = run(&r, &on_the_web(&step), &options_in(dir.path())).await;
        let said = c.failure_message();
        assert!(said.starts_with("bad_flow: `chooseFile`") && said.contains(why), "{named}: {said}");
    }
    assert!(r.drivers.lock().unwrap()["app"].chosen().is_empty());
}

#[tokio::test]
async fn an_agents_session_gives_a_page_no_environment_and_nothing_a_link_leads_to() {
    let (r, dir) = browser_and_files();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("key.txt"), "x").unwrap();
    let mut refused = vec![".env", ".env.staging"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("linked")).unwrap();
        refused.push("linked/key.txt");
    }
    // A junction, which needs no rights as a symbolic link does.
    #[cfg(windows)]
    if std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(dir.path().join("linked"))
        .arg(elsewhere.path())
        .output()
        .is_ok_and(|o| o.status.success())
    {
        refused.push("linked/key.txt");
    }
    let mut o = options_in(dir.path());
    o.allow_commands = false;
    for named in refused {
        let step = on_the_web(&format!("  - chooseFile: {{ id: signIn, file: {named} }}\n"));
        let c = run(&r, &step, &o).await;
        assert!(c.failure_message().starts_with("unsupported: this session may not give"), "{}", c.failure_message());
        assert!(r.drivers.lock().unwrap()["app"].chosen().is_empty(), "{named}");
        // A person's own flow may.
        let c = run(&r, &step, &options_in(dir.path())).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    }
    let c = run(&r, &on_the_web("  - chooseFile: { id: signIn, file: fixtures/a.csv }\n"), &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[test]
fn a_file_is_chosen_only_on_the_web() {
    let e = Flow::from_yaml(&flow("  - chooseFile: { id: upload, file: a.csv }\n")).unwrap_err().to_string();
    assert!(e.contains("`chooseFile` can't be done on") && e.contains("only on web"), "{e}");
}

#[tokio::test]
async fn random_data_comes_again_from_the_runs_seed() {
    let r = rig();
    let yaml = flow(
        "  - eval: \"${output.email = random.email()}\"\n  - eval: \"${output.again = random.email()}\"\n  - eval: \"${output.n = random.number(8)}\"\n  - eval: \"${output.phone = random.phone()}\"\n  - eval: \"${output.id = random.uuid()}\"\n  - check: \"${output.email != output.again}\"\n  - check: \"${/^[1-9][0-9]{7}$/.test(output.n)}\"\n  - check: \"${output.phone.startsWith('+120255501') && output.phone.length == 12}\"\n  - check: \"${/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(output.id)}\"\n  - check: \"${output.email.endsWith('@example.com')}\"\n  - eval: \"${console.log(output.email + ' ' + output.n)}\"\n",
    );
    let drawn = |c: &Collect| {
        c.events()
            .into_iter()
            .find_map(|e| match e {
                Event::Log { message, .. } if message.contains("@example.com") => Some(message),
                _ => None,
            })
            .unwrap()
    };
    let mut opts = options();
    opts.seed = 42;
    let first = run(&r, &yaml, &opts).await;
    assert_eq!(first.flow_status(), [FlowStatus::Passed], "{}", first.failure_message());
    let again = run(&r, &yaml, &opts).await;
    assert_eq!(drawn(&first), drawn(&again), "the same seed, the same data");
    opts.seed = 43;
    let other = run(&r, &yaml, &opts).await;
    assert_ne!(drawn(&first), drawn(&other), "another seed, other data");
    assert!(
        first.events().iter().any(|e| matches!(e, Event::RunStarted { seed: 42, .. })),
        "the seed is in the results"
    );
}

#[tokio::test]
async fn a_script_posts_a_multipart_body_with_a_file_from_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("photos")).unwrap();
    std::fs::write(dir.path().join("photos/receipt.txt"), "RECEIPT-BYTES").unwrap();
    std::fs::write(
        dir.path().join("upload.js"),
        "var a = http.post(server + '/upload', null, { multipart: { note: 'for the manager', photo: { file: 'photos/receipt.txt', type: 'text/plain' } } });\n\
         output.type = a.body.type;\n\
         output.body = a.body.body;\n\
         output.typed = /content-type: text\\/plain/i.test(a.body.body);\n\
         var refused = '';\n\
         try { http.post(server + '/upload', null, { multipart: { f: { file: '../outside.txt' } } }); } catch (e) { refused = String(e); }\n\
         output.refused = refused;\n",
    )
    .unwrap();
    let port = backend().await;
    let r = rig();
    let yaml = format!(
        "{HEAD}vars:\n  server: http://127.0.0.1:{port}\nsteps:\n  - script: upload.js\n  - check: ${{output.type.startsWith('multipart/form-data; boundary=')}}\n  - check: ${{output.body.includes('name=\"note\"') && output.body.includes('for the manager')}}\n  - check: ${{output.body.includes('filename=\"receipt.txt\"') && output.body.includes('RECEIPT-BYTES')}}\n  - check: ${{output.typed}}\n  - check: ${{output.refused.includes('stays inside it')}}\n"
    );
    let c = run(&r, &yaml, &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

/// A 400x600 screen whose pixels say where they are, and a shade to tell two apart.
fn screen_png(shade: u8) -> Vec<u8> {
    use rehearse_core::picture::Picture;
    let (w, h) = (400u32, 600u32);
    let rgba = (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x % 256) as u8, (y % 256) as u8, shade, 255])).collect();
    Picture { width: w, height: h, rgba }.to_png().unwrap()
}

/// A rig whose apps show `screen_png(shade)`, the shade read at each launch.
fn rig_showing(shade: Arc<Mutex<u8>>) -> Rig {
    rig_with(move |_| {
        let d = FakeDriver::new(ContractApp::new());
        d.set_screen(screen_png(*shade.lock().unwrap()));
        Some(d)
    })
}

#[tokio::test]
async fn a_screenshot_of_one_element_is_cut_to_it() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let c = run(&r, &flow("  - screenshot: { name: button, of: { id: signIn } }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let (_, _, png) = c.artifacts().into_iter().find(|(p, _, _)| p.ends_with("screenshots/button.png")).unwrap();
    let p = rehearse_core::picture::Picture::from_png(&png).unwrap();
    assert_eq!((p.width, p.height), (360, 48), "the sign-in button's size");
    assert_eq!(&p.rgba[..4], &[20, 180, 0, 255], "from its top-left corner");
}

#[tokio::test]
async fn a_screen_is_matched_with_the_picture_kept_beside_the_flow() {
    let dir = tempfile::tempdir().unwrap();
    let shade = Arc::new(Mutex::new(0u8));
    let r = rig_showing(shade.clone());
    let opts = options_in(dir.path());
    let yaml = flow("  - see: { id: pin }\n  - matchScreenshot: home\n");
    // The first run keeps the picture.
    let c = run(&r, &yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(dir.path().join("screenshots/home.png").is_file(), "kept beside the flow");
    // The same screen matches.
    let c = run(&r, &yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    // Another fails, saying by how much, with the differences in red.
    *shade.lock().unwrap() = 200;
    let c = run(&r, &yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    let m = c.failure_message();
    assert!(m.starts_with("check_failed: `home` differs from screenshots/home.png in 100.00% of its pixels"), "{m}");
    assert!(c.artifacts().iter().any(|(p, _, _)| p.ends_with("screenshots/home.diff.png")));
}

#[tokio::test]
async fn a_flows_video_is_in_its_results_or_its_log_says_why_not() {
    let hub = FakeHub::new();
    let device =
        Arc::new(FakeDevice::new("android", hub.clone(), |_| Some(FakeDriver::new(ContractApp::new()))).recording());
    let engine = Engine::new(hub, vec![device.clone()]);
    let yaml =
        format!("name: Filmed\nvideo: true\napp: {{ android: {{ apk: a.apk, package: dev.x }} }}\nsteps:\n{SIGN_IN}");
    let c = run_on(&engine, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let video = c.artifacts().into_iter().find(|(p, k, _)| *k == ArtifactKind::Video && p.ends_with("/video.mp4"));
    assert_eq!(video.map(|(_, _, b)| b), Some(b"fake-mp4".to_vec()));

    // A device that can't record: the flow goes on, and its log says so.
    let r = rig();
    let mut opts = options();
    opts.video = true;
    let c = run(&r, &flow(SIGN_IN), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let said = c
        .events()
        .into_iter()
        .any(|e| matches!(e, Event::Log { message, .. } if message.starts_with("no video from windows")));
    assert!(said, "the log says why there is no video");
}

fn guide_events(c: &Collect) -> Vec<(String, Option<String>)> {
    c.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideStep { words, picture, .. } => Some((words, picture)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_guide_run_pictures_each_step_it_says_ringed_and_its_secrets_covered() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions::default());
    opts.workspace.secrets = vec!["pin".into()];
    let yaml = "name: Sign in\nguide: { title: Signing in, intro: You need your PIN. }\napp: { windows: app.exe }\nvars: { pin: \"1234\" }\nsteps:\n  - setText: { id: pin, to: \"${pin}\" }\n    say: Enter your PIN, ${pin}.\n  - tap: { id: signIn }\n    say: { en: \"Tap **${label}**.\", de: \"Tippen Sie auf **${label}**.\" }\n  - see: { text: Welcome back }\n";
    let c = run(&r, yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let started = c.events().into_iter().find_map(|e| match e {
        Event::GuideStarted { title, intro, locale, .. } => Some((title, intro, locale)),
        _ => None,
    });
    assert_eq!(started, Some(("Signing in".into(), Some("You need your PIN.".into()), "en".into())));
    let steps = guide_events(&c);
    assert_eq!(steps.len(), 2, "the check is not the reader's: {steps:?}");
    assert_eq!(steps[0].0, "Enter your PIN, ***.", "a secret is masked in the words");
    assert_eq!(steps[1].0, "Tap **Sign in**.", "the element's own words, in the guide's language");
    // The button is ringed, and the PIN's field, holding the secret by then, covered.
    let (_, _, png) =
        c.artifacts().into_iter().find(|(p, k, _)| *k == ArtifactKind::Guide && p.ends_with("guide/02.png")).unwrap();
    let pic = rehearse_core::picture::Picture::from_png(&png).unwrap();
    let at = |x: u32, y: u32| pic.rgba[((y * pic.width + x) * 4) as usize..][..4].to_vec();
    assert_eq!(at(17, 177), [230, 30, 60, 255], "the ring, just outside the button");
    assert_eq!(at(25, 105), [40, 40, 40, 255], "the field showing the PIN, covered");
    assert_eq!(at(25, 300), [25, 44, 0, 255], "the rest as it was");
}

#[tokio::test]
async fn with_all_steps_a_step_without_words_gets_some_made() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions { all_steps: true, crop: true, video: false });
    let c = run(&r, &flow(SIGN_IN), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let words: Vec<String> = guide_events(&c).into_iter().map(|(w, _)| w).collect();
    assert_eq!(words, ["Enter **1234** in **PIN**.", "Tap **Sign in**."]);
    let (_, _, png) = c.artifacts().into_iter().find(|(_, k, _)| *k == ArtifactKind::Guide).unwrap();
    let pic = rehearse_core::picture::Picture::from_png(&png).unwrap();
    assert!(pic.width < 400 || pic.height < 600, "cut to the area around the field");
}

#[tokio::test]
async fn a_guide_shows_a_scroll_before_what_it_scrolls_to_is_there() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions { all_steps: true, crop: false, video: false });
    let steps = format!("{SIGN_IN}  - scroll: {{ until: {{ text: Item 25 }} }}\n  - tap: {{ text: Item 25 }}\n");
    let c = run(&r, &flow(&steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    // The scroll's page rings nothing: what it scrolls to is not there until it has scrolled, and a
    // list that builds only the rows it shows (Flutter's) has no such element to wait for.
    let scroll = c.events().into_iter().find_map(|e| match e {
        Event::GuideStep { words, rect, .. } if words == "Scroll down." => Some(rect),
        _ => None,
    });
    assert_eq!(scroll, Some(None), "a page for the scroll, with nothing ringed");
    let words: Vec<String> = guide_events(&c).into_iter().map(|(w, _)| w).collect();
    assert!(words.contains(&"Tap **Item 25**.".to_string()), "{words:?}");
}

#[tokio::test]
async fn a_paste_types_what_the_clipboard_holds() {
    let r = rig();
    let c = run(
        &r,
        &flow("  - setText: { id: pin, to: \"12\" }\n  - clipboard: \"34\"\n  - paste:\n  - see: { id: pin, value: \"1234\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n"),
        &options(),
    )
    .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(r.drivers.lock().unwrap()["app"].actions().contains(&Action::Paste));
}

#[tokio::test]
async fn a_video_guide_keeps_the_screen_as_it_is_and_the_screen_after() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions { all_steps: true, crop: false, video: true });
    let c = run(&r, &flow(SIGN_IN), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    type Shown = (Vec<usize>, Option<rehearse_protocol::Rect>, String, Option<String>);
    let steps: Vec<Shown> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideStep { step, rect, verb, typed, .. } => Some((step, rect, verb, typed)),
            _ => None,
        })
        .collect();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0].2, "setText");
    assert_eq!(steps[0].3.as_deref(), Some("1234"), "what the step types");
    assert_eq!(steps[1].1.map(|r| (r.x, r.y)), Some((20.0, 180.0)), "the sign-in button's place");
    let afters: Vec<(Vec<usize>, bool)> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideAfter { step, new_screen, .. } => Some((step, new_screen)),
            _ => None,
        })
        .collect();
    assert_eq!(
        afters,
        [(vec![1], false), (vec![2], true)],
        "a picture after each step, and whether it is another screen"
    );
    // As it is: no ring drawn round the button.
    let (_, _, png) =
        c.artifacts().into_iter().find(|(p, k, _)| *k == ArtifactKind::Guide && p.ends_with("guide/02.png")).unwrap();
    let pic = rehearse_core::picture::Picture::from_png(&png).unwrap();
    let at = |x: u32, y: u32| pic.rgba[((y * pic.width + x) * 4) as usize..][..4].to_vec();
    assert_eq!(at(17, 177), [17, 177, 0, 255], "the screen's own pixel, not a ring");
}

#[tokio::test]
async fn a_video_guides_finer_pictures_cover_the_secret_the_step_has_just_typed() {
    let r = rig_with(|_| {
        let d = FakeDriver::new(ContractApp::new());
        let twice = (0..1200u32).flat_map(|y| (0..800u32).flat_map(move |x| [(x / 4) as u8, (y / 8) as u8, 90, 255]));
        let png = rehearse_core::picture::Picture { width: 800, height: 1200, rgba: twice.collect() }.to_png().unwrap();
        d.set_finer(png, 2.0);
        Some(d)
    });
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions { all_steps: true, crop: false, video: true });
    opts.workspace.secrets = vec!["pin".into()];
    let yaml = "name: Sign in\napp: { windows: app.exe }\nvars: { pin: \"1234\" }\nsteps:\n  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n";
    let c = run(&r, yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let picture = |name: &str| {
        let (_, _, png) = c.artifacts().into_iter().find(|(p, _, _)| p.ends_with(name)).unwrap();
        rehearse_core::picture::Picture::from_png(&png).unwrap()
    };
    let at =
        |p: &rehearse_core::picture::Picture, x: u32, y: u32| p.rgba[((y * p.width + x) * 4) as usize..][..4].to_vec();
    let before = picture("guide/01.png");
    assert_eq!((before.width, before.height), (800, 1200), "drawn finer than the screen");
    assert_eq!(at(&before, 50, 210), [12, 26, 90, 255], "nothing typed yet, nothing covered");
    // The field is at (20, 100) on the screen, so at (40, 200) in the picture.
    assert_eq!(at(&picture("guide/01-after.png"), 50, 210), [40, 40, 40, 255], "the PIN just typed, covered");
    assert_eq!(
        at(&picture("guide/02.png"), 25, 105),
        [6, 13, 90, 255],
        "where it would be on the screen, left as it was"
    );
    let rects: Vec<_> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideStep { rect, .. } => rect.map(|r| (r.x, r.y)),
            _ => None,
        })
        .collect();
    assert_eq!(rects[1], (40.0, 360.0), "the button, in the picture's pixels");
}

/// The picture a guide's step has, and a colour in it.
fn guide_picture(c: &Collect, name: &str) -> rehearse_core::picture::Picture {
    let (_, _, png) = c.artifacts().into_iter().find(|(p, _, _)| p.ends_with(name)).unwrap();
    rehearse_core::picture::Picture::from_png(&png).unwrap()
}

fn colour(p: &rehearse_core::picture::Picture, x: u32, y: u32) -> Vec<u8> {
    p.rgba[((y * p.width + x) * 4) as usize..][..4].to_vec()
}

fn guided(all_steps: bool, video: bool) -> RunOptions {
    let mut opts = options();
    opts.guide = Some(rehearse_core::GuideOptions { all_steps, crop: false, video });
    opts
}

#[tokio::test]
async fn a_blur_covers_its_elements_in_every_guides_pictures() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    // The guide's blur on each step; the step's own on its step alone.
    let yaml = "name: X\nguide: { blur: [{ text: Remember me }] }\napp: { windows: app.exe }\nsteps:\n  - setText: { id: pin, to: \"1234\" }\n    say: Enter it.\n    show: { blur: [{ id: pin }] }\n  - tap: { id: signIn }\n    say: Tap it.\n";
    let c = run(&r, yaml, &guided(false, false)).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let (first, second) = (guide_picture(&c, "guide/01.png"), guide_picture(&c, "guide/02.png"));
    let plain = |x: u32, y: u32| vec![(x % 256) as u8, (y % 256) as u8, 0, 255];
    for at in [(60, 110), (200, 120)] {
        assert_ne!(colour(&first, at.0, at.1), plain(at.0, at.1), "the PIN's field, on its step");
        assert_eq!(colour(&second, at.0, at.1), plain(at.0, at.1), "and no other");
    }
    for p in [&first, &second] {
        assert_ne!(colour(p, 60, 256), plain(60, 256), "the box's, on each");
        assert_eq!(colour(p, 60, 500), plain(60, 500), "the rest as it was");
    }
    assert!(!c.events().iter().any(|e| matches!(e, Event::Log { message, .. } if message.contains("blur"))));
}

#[tokio::test]
async fn a_steps_blur_that_covers_nothing_fails_it_and_a_guides_is_told() {
    let yaml = |guide: &str, blur: &str| {
        format!(
            "name: X\nguide: {{ {guide} }}\napp: {{ windows: app.exe }}\nsteps:\n  - setText: {{ id: pin, to: \"1234\" }}\n    say: Enter it.\n  - tap: {{ id: signIn }}\n    say: Tap it.\n    show: {{ blur: [{{ id: {blur} }}] }}\n"
        )
    };
    for video in [false, true] {
        let c = run(&rig_showing(Arc::new(Mutex::new(0))), &yaml("title: T", "pim"), &guided(false, video)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Failed]);
        assert!(
            c.failure_message().contains("`blur: id=pim` is on none of the step's pictures"),
            "{}",
            c.failure_message()
        );
    }
    // What only the screen after shows is found there: a video has a picture of it.
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &yaml("title: T", "greeting"), &guided(false, true)).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    // For the whole guide: told, as a page it is on may not be in this one.
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &yaml("blur: [{ id: custmer }]", "pin"), &guided(false, false))
        .await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let told = c.events().into_iter().find_map(|e| match e {
        Event::Log { message, level: rehearse_protocol::LogLevel::Warning, .. } => Some(message),
        _ => None,
    });
    assert_eq!(told.as_deref(), Some("the guide's `blur: id=custmer` was on no screen, so it covered nothing"));
    // Without a guide, a run has no pictures to blur, and nothing to say.
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &yaml("title: T", "pim"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

/// A page with a customer's name, and a dialog over it: while it is open the tree has only the
/// dialog's elements, as Flutter's has, though the page is seen through its shade.
#[derive(Debug)]
struct OverPage {
    open: bool,
    driver: Arc<std::sync::OnceLock<Arc<FakeDriver>>>,
}

impl OverPage {
    fn screen(open: bool) -> Vec<u8> {
        let rgba = (0..300u32).flat_map(|y| {
            (0..400u32).flat_map(move |x| {
                let name = (20..220).contains(&x) && (20..44).contains(&y) && (x / 2 * 7 + y / 2 * 13) % 11 < 4;
                let v: u8 = if name { 20 } else { 250 };
                let over = open && (100..300).contains(&x) && (120..240).contains(&y);
                let v = if over {
                    255
                } else if open {
                    (f64::from(v) * 0.46) as u8
                } else {
                    v
                };
                [v, v, v, 255]
            })
        });
        rehearse_core::picture::Picture { width: 400, height: 300, rgba: rgba.collect() }.to_png().unwrap()
    }
}

impl rehearse_ports::fake::FakeApp for OverPage {
    fn tree(&self) -> Vec<rehearse_protocol::Element> {
        let el = |node: u64, id: &str, label: &str, r: (f64, f64, f64, f64)| rehearse_protocol::Element {
            node: rehearse_protocol::NodeId(node),
            id: Some(id.into()),
            label: Some(label.into()),
            rect: rehearse_protocol::Rect { x: r.0, y: r.1, width: r.2, height: r.3 },
            ..Default::default()
        };
        if self.open {
            vec![el(3, "ok", "OK", (200.0, 200.0, 60.0, 30.0))]
        } else {
            vec![
                el(1, "name", "Ada Lovelace", (20.0, 20.0, 200.0, 24.0)),
                el(2, "ask", "Ask", (20.0, 100.0, 60.0, 30.0)),
            ]
        }
    }
    fn act(&mut self, _: &Action) -> Result<(), rehearse_ports::DriverError> {
        self.open = !self.open;
        if let Some(d) = self.driver.get() {
            d.set_screen(Self::screen(self.open));
        }
        Ok(())
    }
}

#[tokio::test]
async fn what_a_dialog_shades_is_covered_though_the_tree_has_it_no_more() {
    let rig = || {
        rig_with(|_| {
            let own = Arc::new(std::sync::OnceLock::new());
            let d = FakeDriver::new(OverPage { open: false, driver: own.clone() });
            d.set_screen(OverPage::screen(false));
            own.set(d.clone()).ok()?;
            Some(d)
        })
    };
    let steps = "steps:\n  - tap: { id: ask }\n  - tap: { id: ok }\n    say: Tap OK.\n";
    let blur = format!("name: X\nguide: {{ blur: [{{ id: name }}] }}\napp: {{ windows: app.exe }}\n{steps}");
    let secret = format!("name: X\napp: {{ windows: app.exe }}\nvars: {{ who: Ada Lovelace }}\n{steps}");
    for (yaml, secrets) in [(&blur, vec![]), (&secret, vec!["who".to_string()])] {
        for video in [false, true] {
            // The step that opened the dialog is not in the guide: what the page had is known all the same.
            let mut opts = guided(false, video);
            opts.workspace.secrets.clone_from(&secrets);
            let c = run(&rig(), yaml, &opts).await;
            assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
            let p = guide_picture(&c, "guide/02.png");
            let open = rehearse_core::picture::Picture::from_png(&OverPage::screen(true)).unwrap();
            let same = (20..220).filter(|x| colour(&p, *x, 32) == colour(&open, *x, 32)).count();
            assert!(same < 60, "the name read through the shade: {same} of 200 pixels as they were");
            assert_eq!(colour(&p, 150, 180), [255, 255, 255, 255], "the dialog itself as it is");
        }
    }
}

/// A page with a customer's name that has no id, at a fineness of its own, and a dialog over it that
/// may say the name too.
#[derive(Debug)]
struct Customer {
    open: bool,
    /// The dialog's title is the name, too.
    again: bool,
    /// The pictures' pixels for each of the screen's: the page's, and with the dialog open.
    fine: (u32, u32),
    driver: Arc<std::sync::OnceLock<Arc<FakeDriver>>>,
}

impl Customer {
    fn screen(open: bool, fine: u32) -> Vec<u8> {
        let rgba = (0..300 * fine).flat_map(|y| {
            (0..400 * fine).flat_map(move |x| {
                let (x, y) = (x / fine, y / fine);
                let name = (20..220).contains(&x) && (20..44).contains(&y) && (x / 2 * 7 + y / 2 * 13) % 11 < 4;
                let over = open && (100..300).contains(&x) && (120..240).contains(&y);
                let v: f64 = if name { 20.0 } else { 250.0 };
                let v = if over { 255 } else { (v * if open { 0.46 } else { 1.0 }) as u8 };
                [v, v, v, 255]
            })
        });
        let (width, height) = (400 * fine, 300 * fine);
        rehearse_core::picture::Picture { width, height, rgba: rgba.collect() }.to_png().unwrap()
    }

    fn rig(again: bool, fine: (u32, u32)) -> Rig {
        rig_with(move |_| {
            let own = Arc::new(std::sync::OnceLock::new());
            let d = FakeDriver::new(Customer { open: false, again, fine, driver: own.clone() });
            d.set_finer(Self::screen(false, fine.0), f64::from(fine.0));
            own.set(d.clone()).ok()?;
            Some(d)
        })
    }
}

fn element(node: u64, id: Option<&str>, label: &str, r: (f64, f64, f64, f64)) -> rehearse_protocol::Element {
    rehearse_protocol::Element {
        node: rehearse_protocol::NodeId(node),
        id: id.map(String::from),
        role: Some("button".into()),
        label: Some(label.into()),
        rect: rehearse_protocol::Rect { x: r.0, y: r.1, width: r.2, height: r.3 },
        ..Default::default()
    }
}

impl rehearse_ports::fake::FakeApp for Customer {
    fn tree(&self) -> Vec<rehearse_protocol::Element> {
        let mut all = if self.open {
            vec![element(3, Some("ok"), "OK", (200.0, 200.0, 60.0, 30.0))]
        } else {
            vec![
                element(1, None, "Ada Lovelace", (20.0, 20.0, 200.0, 24.0)),
                element(2, Some("ask"), "Ask", (20.0, 100.0, 60.0, 30.0)),
            ]
        };
        if self.open && self.again {
            all.push(element(4, None, "Ada Lovelace", (110.0, 130.0, 100.0, 20.0)));
        }
        all
    }
    fn act(&mut self, _: &Action) -> Result<(), rehearse_ports::DriverError> {
        self.open = !self.open;
        let fine = if self.open { self.fine.1 } else { self.fine.0 };
        if let Some(d) = self.driver.get() {
            d.set_finer(Self::screen(self.open, fine), f64::from(fine));
        }
        Ok(())
    }
}

#[tokio::test]
async fn what_a_dialog_shades_is_covered_at_any_fineness_and_though_the_dialog_says_it_too() {
    let yaml = "name: X\nguide: { blur: [{ text: Ada Lovelace }] }\napp: { windows: app.exe }\nsteps:\n  - tap: { id: ask }\n    say: Ask.\n  - tap: { id: ok }\n    say: Tap OK.\n";
    for (again, fine) in [(false, (2, 1)), (false, (1, 2)), (false, (3, 1)), (true, (2, 2)), (true, (2, 1))] {
        let c = run(&Customer::rig(again, fine), yaml, &guided(false, true)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        for name in ["guide/01-after.png", "guide/02.png"] {
            let p = guide_picture(&c, name);
            let open = rehearse_core::picture::Picture::from_png(&Customer::screen(true, fine.1)).unwrap();
            assert_eq!(p.width, open.width);
            let f = fine.1;
            let same = (20 * f..220 * f).filter(|x| colour(&p, *x, 32 * f) == colour(&open, *x, 32 * f)).count();
            assert!(same < 60 * f as usize, "{again} {fine:?} {name}: {same} pixels of the name as they were");
            assert_eq!(colour(&p, 250 * f, 230 * f), [255, 255, 255, 255], "the dialog itself as it is");
        }
        // Closed again, the page is as it was, and nothing more of it covered.
        let after = guide_picture(&c, "guide/02-after.png");
        assert_eq!(colour(&after, 300 * fine.0, 200 * fine.0), [250, 250, 250, 255]);
    }
}

/// A name that moves down the screen each time the screen is read, until it has been read `reads` times.
#[derive(Debug)]
struct Sliding {
    read: std::sync::atomic::AtomicU32,
    reads: u32,
}

impl rehearse_ports::fake::FakeApp for Sliding {
    fn tree(&self) -> Vec<rehearse_protocol::Element> {
        let n = self.read.fetch_add(1, std::sync::atomic::Ordering::SeqCst).min(self.reads);
        vec![
            element(1, Some("name"), "Ada", (20.0, 20.0 + 40.0 * f64::from(n % 10), 100.0, 20.0)),
            element(2, Some("ok"), "OK", (300.0, 20.0, 60.0, 30.0)),
        ]
    }
    fn act(&mut self, _: &Action) -> Result<(), rehearse_ports::DriverError> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn what_a_picture_must_cover_stands_still_for_it_or_there_is_no_picture() {
    let sliding = |reads: u32| {
        rig_with(move |_| {
            let d = FakeDriver::new(Sliding { read: 0.into(), reads });
            d.set_screen(screen_png(0));
            Some(d)
        })
    };
    let yaml = "name: X\nguide: { blur: [{ id: name }] }\napp: { windows: app.exe }\nsteps:\n  - tap: { id: ok }\n    say: Tap OK.\n";
    let plain = |x: u32, y: u32| vec![(x % 256) as u8, (y % 256) as u8, 0, 255];
    let c = run(&sliding(7), yaml, &guided(false, false)).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let p = guide_picture(&c, "guide/01.png");
    let covered: Vec<u32> = (0..10).filter(|n| colour(&p, 60, 30 + 40 * n) != plain(60, 30 + 40 * n)).collect();
    assert_eq!(covered, [7], "covered where it came to rest: the picture is from then");
    for video in [false, true] {
        let c = run(&sliding(u32::MAX), yaml, &guided(false, video)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        assert!(!c.artifacts().iter().any(|(_, k, _)| *k == ArtifactKind::Guide), "no picture of what never rests");
        let note = c.events().into_iter().find_map(|e| match e {
            Event::GuideStep { note, rect, .. } => Some((note, rect)),
            _ => None,
        });
        let (note, rect) = note.unwrap();
        assert!(note.as_deref().is_some_and(|n| n.contains("kept moving")), "{note:?}");
        assert_eq!(rect, None, "no place in a picture there is none of");
    }
}

/// A list's row, its words made of those in it, as Flutter merges them, and a field.
#[derive(Debug)]
struct Rows {
    /// Nothing done to it works.
    refuses: bool,
}

impl rehearse_ports::fake::FakeApp for Rows {
    fn tree(&self) -> Vec<rehearse_protocol::Element> {
        let mut field = element(3, Some("field"), "Customer", (20.0, 200.0, 200.0, 40.0));
        field.states.focused = Some(true);
        field.hint = Some("Such as Grace Hopper".into());
        vec![
            element(1, Some("row"), "Ada Lovelace, 3 orders", (20.0, 20.0, 300.0, 60.0)),
            element(2, Some("name"), "Ada Lovelace", (30.0, 30.0, 120.0, 20.0)),
            field,
            element(4, Some("other"), "Ada Lovelace", (20.0, 400.0, 200.0, 40.0)),
        ]
    }
    fn act(&mut self, _: &Action) -> Result<(), rehearse_ports::DriverError> {
        match self.refuses {
            false => Ok(()),
            true => Err(rehearse_ports::DriverError::new(ErrorCode::Internal, "it can't be done")),
        }
    }
}

fn rows(refuses: bool) -> Rig {
    rig_with(move |_| {
        let d = FakeDriver::new(Rows { refuses });
        d.set_screen(screen_png(0));
        Some(d)
    })
}

#[tokio::test]
async fn the_words_of_what_a_guide_blurs_are_in_none_of_its_own() {
    let yaml = "name: X\nguide: { blur: [{ id: name }, { id: field }] }\napp: { windows: app.exe }\nsteps:\n  - tap: { id: name }\n  - tap: { id: row }\n    say: \"Open **${label}**.\"\n    show: { callout: \"${label}\", speak: \"Now ${label}.\" }\n  - setText: { id: field, to: Grace }\n  - type: Hopper\n  - tap: { id: other }\n";
    for video in [false, true] {
        let c = run(&rows(false), yaml, &guided(true, video)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        let steps: Vec<Event> = c.events().into_iter().filter(|e| matches!(e, Event::GuideStep { .. })).collect();
        assert_eq!(steps.len(), 5);
        for e in &steps[..4] {
            let all = serde_json::to_string(e).unwrap();
            assert!(!["Ada", "Lovelace", "Grace", "Hopper"].iter().any(|w| all.contains(w)), "{all}");
        }
        let words = |i: usize| match &steps[i] {
            Event::GuideStep { words, typed, .. } => (words.clone(), typed.clone()),
            _ => unreachable!(),
        };
        assert_eq!(words(0).0, "Tap **the button**.");
        assert_eq!(words(1).0, "Open **the button**.");
        assert_eq!(words(2), ("Enter ******* in **the button**.".into(), Some("***".into())));
        assert_eq!(words(4).0, "Tap **Ada Lovelace**.", "the same words elsewhere, which its picture shows");
    }
}

#[tokio::test]
async fn a_looks_files_keep_their_names_though_a_secret_is_in_them() {
    let mut opts = guided(false, true);
    opts.workspace.secrets = vec!["pass".into()];
    let yaml = "name: demo of X\nguide: { logo: demo/logo.png }\napp: { windows: app.exe }\nvars: { pass: demo }\nsteps:\n  - tap: { id: row }\n    say: Open it.\n";
    let c = run(&rows(false), yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let started = c.events().into_iter().find(|e| matches!(e, Event::GuideStarted { .. })).unwrap();
    let told = serde_json::to_string(&started).unwrap();
    assert!(told.contains("*** of X") && !told.contains("demo"), "what others are told has neither: {told}");
    let Event::GuideStarted { look, .. } = started else { unreachable!() };
    assert!(look.logo.is_some_and(|l| l.ends_with("demo/logo.png")), "the guide's writer finds it");
}

#[tokio::test]
async fn a_secret_in_a_fields_hint_is_covered() {
    let yaml = "name: X\napp: { windows: app.exe }\nvars: { who: Grace Hopper }\nsteps:\n  - tap: { id: row }\n    say: Open it.\n";
    let mut opts = guided(false, false);
    opts.workspace.secrets = vec!["who".into()];
    let c = run(&rows(false), yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert_eq!(colour(&guide_picture(&c, "guide/01.png"), 60, 220), [40, 40, 40, 255]);
}

#[tokio::test]
async fn a_picture_whose_blur_was_never_found_is_in_no_guide_though_the_step_is_optional() {
    // The step acts, and its blur is on neither picture; or it can't act, and so it is not known.
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: other }\n    optional: true\n    timeout: 300ms\n    say: Tap it.\n    show: { blur: [{ id: custmer }] }\n";
    for refuses in [false, true] {
        let c = run(&rows(refuses), yaml, &guided(false, true)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        let guide: Vec<String> =
            c.artifacts().into_iter().filter(|(_, k, _)| *k == ArtifactKind::Guide).map(|(p, _, _)| p).collect();
        assert_eq!(guide, Vec::<String>::new(), "nothing shows what was to be blurred");
        let told = c.events().into_iter().find_map(|e| match e {
            Event::GuideStep { words, picture, .. } => Some((words, picture)),
            _ => None,
        });
        assert_eq!(told, Some(("Tap it.".into(), None)), "its words are the guide's still");
    }
    // Found on the screen after, both pictures are there.
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: signIn }\n    optional: true\n    say: Tap it.\n    show: { blur: [{ id: greeting }] }\n";
    let yaml = yaml.replace("steps:\n", "steps:\n  - setText: { id: pin, to: \"1234\" }\n");
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &yaml, &guided(false, true)).await;
    guide_picture(&c, "guide/02.png");
    guide_picture(&c, "guide/02-after.png");
}

#[tokio::test]
async fn what_is_further_down_a_page_is_scrolled_to_before_its_picture() {
    let marks = |below: f64| async move {
        let r = rig_with(move |_| {
            let d = FakeDriver::new(ContractApp::new());
            d.set_screen(screen_png(0));
            d.set_below(below);
            Some(d)
        });
        let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - see: { id: pin }\n    say: Look.\n  - setText: { id: pin, to: \"1234\" }\n    say: Enter it.\n";
        let c = run(&r, yaml, &guided(false, true)).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
        let rects = c.events().into_iter().filter_map(|e| match e {
            Event::GuideStep { rect, .. } => rect.map(|r| r.y),
            _ => None,
        });
        rects.collect::<Vec<_>>()
    };
    let here = marks(0.0).await;
    let there = marks(5000.0).await;
    assert_eq!(there[1], here[1], "what it types in is marked where it is by then");
    assert_eq!(there[0], here[0] + 5000.0, "a step that only looks moves nothing");
}

#[tokio::test]
async fn how_a_step_is_shown_goes_with_it_its_words_made_from_the_element() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let yaml = "name: X\napp: { windows: app.exe }\nvars: { shop: Acme }\nsteps:\n  - setText: { id: pin, to: \"1234\" }\n    say: Enter it.\n    show: { zoom: false, hold: 1500ms, speak: false }\n  - tap: { id: signIn }\n    say: Tap it.\n    show: { zoom: 2, dim: true, callout: { en: \"**${label}** at ${shop}\", de: Los }, speak: \"Now ${label}.\" }\n";
    let c = run(&r, yaml, &guided(false, true)).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let shows: Vec<rehearse_ports::events::GuideShow> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideStep { show, .. } => Some(show),
            _ => None,
        })
        .collect();
    assert_eq!((shows[0].zoom, shows[0].hold, shows[0].speak.as_deref()), (Some(1.0), Some(1.5), Some("")));
    assert_eq!((shows[1].zoom, shows[1].dim), (Some(2.0), true));
    assert_eq!(shows[1].callout.as_deref(), Some("**Sign in** at Acme"));
    assert_eq!(shows[1].speak.as_deref(), Some("Now Sign in."));
    // A recording, in the guide's language; where there is none, that is said, and nothing plays.
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: signIn }\n    say: Tap it.\n    show: { speak: { file: { en: en/tap.wav }, words: \"Now ${label}.\" } }\n  - tap: { id: signIn }\n    say: Again.\n    show: { speak: { file: { xx: xx/tap.wav } } }\n";
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), yaml, &guided(false, true)).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let told: Vec<(Option<String>, Option<String>)> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::GuideStep { show, .. } => Some((show.recording, show.speak)),
            _ => None,
        })
        .collect();
    assert_eq!(told, [(Some("en/tap.wav".into()), Some("Now Sign in.".into())), (None, None)]);
    let said = c.events().into_iter().any(
        |e| matches!(e, Event::Log { message, .. } if message.starts_with("the guide has no recording in ") && message.ends_with("for “Again.”")),
    );
    assert!(said, "{:?}", c.events());
    // A callout points at the step's element: a step with none has nothing for it.
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - scroll: { direction: down }\n    say: Scroll.\n    show: { callout: Here }\n";
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), yaml, &guided(false, true)).await;
    assert!(
        c.failure_message()
            .contains("`show: callout` points at the element a step touches, and this `scroll` names none"),
        "{}",
        c.failure_message()
    );
}

#[tokio::test(start_paused = true)]
async fn a_crashed_apps_failure_has_the_devices_own_picture() {
    let (r, system) = rig_with_system();
    system.set_screen(screen_png(77));
    let device = r.device.clone();
    let drivers = r.drivers.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(d) = drivers.lock().unwrap().get("app") {
            d.set_faults(Faults { crashed: true, ..Default::default() });
        }
        device.exit("app");
    });
    let c = run(&r, &flow("  - see: { id: pin }\n  - wait: 1s\n  - see: { id: pin }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Crashed], "{}", c.failure_message());
    let arts = c.artifacts();
    let device_png = arts.iter().find(|(p, k, _)| *k == ArtifactKind::Screenshot && p.ends_with("/device.png"));
    assert_eq!(
        device_png.map(|(_, _, b)| b.clone()),
        Some(screen_png(77)),
        "the device's picture, from its outside driver"
    );
    assert!(!arts.iter().any(|(p, _, _)| p.ends_with("/screen.png")), "none asked of the app that has gone");
}

#[tokio::test]
async fn an_app_with_an_outside_driver_is_driven_through_it_and_never_waited_for() {
    let r = rig();
    // Its driver comes with its launch: none dials in, and the flow doesn't wait for one.
    let f = String::from(
        "name: Outside\napp: { windows: app.exe, driver: outside }\nsteps:\n  - setText: { id: pin, to: \"1234\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n",
    );
    let c = run(&r, &f, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

/// A stand-in for the model's provider on this machine: answers each form of
/// `ai:` as the test wants, and keeps each request it was sent.
async fn fake_model() -> (String, Arc<Mutex<Vec<(String, serde_json::Value)>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Default::default();
    let kept = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 65536];
            // Headers, then the body their content-length says.
            let (head, body) = loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len: usize = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len {
                        break (
                            text[..end].to_string(),
                            String::from_utf8_lossy(&buf[end + 4..end + 4 + len]).to_string(),
                        );
                    }
                }
            };
            let req: serde_json::Value = serde_json::from_str(&body).unwrap();
            // Anthropic's Messages API, an OpenAI-compatible Chat Completions server, or Gemini's API.
            let openai = head.contains("/chat/completions");
            let google = head.contains(":generateContent");
            let question = if google {
                req["contents"][0]["parts"][1]["text"].as_str().unwrap_or("").to_string()
            } else {
                let user = if openai { &req["messages"][1] } else { &req["messages"][0] };
                user["content"][1]["text"].as_str().unwrap_or("").to_string()
            };
            let answer = if question.contains("Is this true") {
                serde_json::json!({ "holds": !question.contains("red"), "reason": "the greeting is there" })
            } else if question.contains("defect") {
                serde_json::json!({ "defects": [], "reason": "all fits" })
            } else {
                serde_json::json!({ "found": true, "value": "A-42", "reason": "top right" })
            };
            kept.lock().unwrap().push((head, req));
            let reply = if openai {
                serde_json::json!({ "choices": [{ "message": { "content": answer.to_string() } }] }).to_string()
            } else if google {
                serde_json::json!({ "candidates": [{ "finishReason": "STOP", "content": { "role": "model", "parts": [
                    { "text": "Reading the corner", "thought": true },
                    { "text": answer.to_string() },
                ] } }] })
                .to_string()
            } else {
                serde_json::json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": answer.to_string() }] })
                    .to_string()
            };
            let out = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            s.write_all(out.as_bytes()).await.unwrap();
        }
    });
    (url, seen)
}

#[tokio::test]
async fn ai_steps_ask_the_workspaces_model_about_the_screen_and_keep_what_it_said() {
    let r = rig_showing(Arc::new(Mutex::new(0)));
    let (url, seen) = fake_model().await;
    let mut opts = options();
    // PATH: a variable that is always set, standing in for the key's.
    opts.workspace.ai =
        Some(rehearse_flow::AiSpec { url: Some(url), key_env: Some("PATH".into()), ..Default::default() });
    let steps = format!(
        "{SIGN_IN}  - ai: {{ see: the home screen greets the person }}\n  - ai: {{ noDefects: true }}\n  - ai: {{ read: the order number, as: order }}\n  - check: ${{order == \"A-42\"}}\n"
    );
    let c = run(&r, &flow(&steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3, "one request a step");
    let (head, req) = &seen[0];
    assert!(head.to_lowercase().contains(&format!("x-api-key: {}", std::env::var("PATH").unwrap()).to_lowercase()));
    assert_eq!(req["model"], "claude-opus-5-5");
    assert_eq!(req["messages"][0]["content"][0]["type"], "image");
    let text = req["messages"][0]["content"][1]["text"].as_str().unwrap();
    assert!(text.contains("<elements>") && text.contains("id=greeting"), "the screen's elements go with the picture");
    assert_eq!(req["output_config"]["format"]["type"], "json_schema");
    // Kept beside the step: the picture sent, and what was asked and answered.
    let arts = c.artifacts();
    assert!(arts.iter().any(|(p, k, _)| *k == ArtifactKind::Screenshot && p.ends_with("/ai/003.png")));
    let (_, _, json) = arts.iter().find(|(p, _, _)| p.ends_with("/ai/003.json")).unwrap();
    let kept: serde_json::Value = serde_json::from_slice(json).unwrap();
    assert_eq!(kept["answer"]["holds"], true);
    assert!(kept["question"].as_str().unwrap().contains("greets the person"));
}

#[tokio::test]
async fn an_ai_step_the_model_says_no_to_fails_and_no_ai_skips_it() {
    let (url, _) = fake_model().await;
    let mut opts = options();
    opts.workspace.ai =
        Some(rehearse_flow::AiSpec { url: Some(url), key_env: Some("PATH".into()), ..Default::default() });
    let steps = "  - ai: { see: the sign-in button is red }\n";
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &flow(steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    assert!(c.failure_message().contains("does not see \"the sign-in button is red\""), "{}", c.failure_message());

    opts.no_ai = true;
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &flow(steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "skipped: {}", c.failure_message());

    // No key: it says where the key goes, and how to skip.
    opts.no_ai = false;
    opts.workspace.ai =
        Some(rehearse_flow::AiSpec { key_env: Some("REHEARSE_NO_SUCH_KEY_X".into()), ..Default::default() });
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &flow(steps), &opts).await;
    assert!(c.failure_message().contains("$REHEARSE_NO_SUCH_KEY_X") && c.failure_message().contains("--no-ai"));
}

#[tokio::test]
async fn ai_steps_ask_an_openai_compatible_server_on_this_machine_with_no_key() {
    let (url, seen) = fake_model().await;
    let mut opts = options();
    opts.workspace.ai = Some(rehearse_flow::AiSpec {
        provider: Some("openai".into()),
        model: Some("local-vision".into()),
        url: Some(format!("{url}/v1")),
        ..Default::default()
    });
    let steps =
        format!("{SIGN_IN}  - ai: {{ read: the order number, as: order }}\n  - check: ${{order == \"A-42\"}}\n");
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &flow(&steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let seen = seen.lock().unwrap();
    let (head, req) = &seen[0];
    assert!(head.starts_with("POST /v1/chat/completions"), "{head}");
    assert!(!head.to_lowercase().contains("authorization"), "no key for a server on this machine");
    assert_eq!(req["model"], "local-vision");
    assert!(
        req["messages"][1]["content"][0]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png;base64,")
    );
}

#[tokio::test]
async fn ai_steps_ask_geminis_api_with_its_key_in_its_header() {
    let (url, seen) = fake_model().await;
    let mut opts = options();
    opts.workspace.ai = Some(rehearse_flow::AiSpec {
        provider: Some("google".into()),
        model: Some("gemini-test".into()),
        url: Some(format!("{url}/v1beta")),
        key: Some("g-key".to_string().into()),
        key_env: Some("REHEARSE_NO_SUCH_KEY_G".into()),
    });
    let steps =
        format!("{SIGN_IN}  - ai: {{ read: the order number, as: order }}\n  - check: ${{order == \"A-42\"}}\n");
    let c = run(&rig_showing(Arc::new(Mutex::new(0))), &flow(&steps), &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let seen = seen.lock().unwrap();
    let (head, req) = &seen[0];
    assert!(head.starts_with("POST /v1beta/models/gemini-test:generateContent"), "{head}");
    assert!(head.to_lowercase().contains("x-goog-api-key: g-key"), "{head}");
    assert_eq!(req["contents"][0]["parts"][0]["inlineData"]["mimeType"], "image/png");
    assert_eq!(req["generationConfig"]["responseMimeType"], "application/json");
}

// Environments.

#[tokio::test]
async fn a_build_and_its_secrets_are_the_environments() {
    let ws = "vars: { exe: shared.exe }\nsecrets: [pin]\nenvironments:\n  dev: { vars: { exe: dev.exe, pin: \"1234\" } }\n  stg: { vars: { exe: stg.exe, pin: \"0000\" } }\n";
    let yaml = "name: x\napp: { windows: \"${exe}\" }\nsteps:\n  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n    when: ${rehearse.environment == 'dev'}\n";
    for (name, exe, pin) in [("dev", "clear dev.exe", "1234"), ("stg", "clear stg.exe", "0000")] {
        let r = rig();
        let mut o = options();
        o.workspace = Workspace::from_yaml(ws).unwrap().in_environment(name).unwrap();
        let c = run(&r, yaml, &o).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{name}: {}", c.failure_message());
        assert_eq!(r.device.log()[0], exe);
        assert!(
            matches!(&c.events()[0], Event::RunStarted { environment: Some(e), .. } if e == name),
            "{:?}",
            c.events()[0]
        );
        // In the events' words only: a duration or a seed may spell "0000" by chance.
        let mut said = Vec::new();
        words(&serde_json::to_value(c.events()).unwrap(), &mut said);
        assert!(!said.iter().any(|w| w.contains(pin)), "{name}: a secret of the environment's is masked: {said:?}");
    }
}

/// Every text in `v`, however deep: what a person or a program would read as words.
fn words(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(a) => a.iter().for_each(|v| words(v, out)),
        serde_json::Value::Object(o) => o.iter().for_each(|(k, v)| {
            out.push(k.clone());
            words(v, out);
        }),
        _ => {}
    }
}

#[tokio::test]
async fn a_build_named_by_a_variable_nobody_gave_starts_nothing() {
    let r = rig();
    let c = run(&r, "name: x\napp: { windows: \"${exe}\" }\nsteps:\n  - wait: 1ms\n", &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    assert!(r.device.log().is_empty(), "{:?}", r.device.log());
}

#[tokio::test]
async fn a_variable_given_needs_nothing_its_files_value_is_made_of() {
    let r = rig();
    let mut o = options();
    o.workspace = Workspace::from_yaml("env: [NOT_SET]\nvars: { pin: \"${env.NOT_SET}\", both: \"${pin}!\" }").unwrap();
    let yaml = flow("  - setText: { id: pin, to: \"${pin}\" }\n  - check: \"${both === '1234!'}\"\n");
    let c = run(&r, &yaml, &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error], "nothing stands in for it");
    o.vars.insert("pin".into(), "1234".into());
    let c = run(&r, &yaml, &o).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

#[tokio::test]
async fn a_secret_kept_stays_one_and_is_no_models() {
    let r = rig();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    s.step_for_model(step("read: { id: signIn, as: pw }")).await.unwrap();
    s.keep("pw".into(), "4711".into()).await.unwrap();
    assert!(s.step_for_model(step("read: { id: signIn, as: pw }")).await.is_err(), "a person's now");
    s.step(step("setText: { id: pin, to: \"9999\" }")).await.unwrap();
    s.step(step("read: { id: pin, as: pw }")).await.unwrap();
    assert_eq!(s.vars().await.unwrap()["pw"], "***", "whatever it holds later");
    assert!(!s.for_model(None, Vec::new()).await.unwrap().elements.contains("9999"));
    s.stop().await;
}

// Two people on one phone: `user:`.

const PEOPLE: &str = "name: People\ndevices: { phone: { pin: \"2580\" } }\napps:\n  owner: { android: { apk: a.apk, package: dev.x }, device: phone }\n  staff: { android: { apk: a.apk, package: dev.x }, device: phone, user: staff }\nsteps:\n";

fn phone_with_system() -> (Engine, Arc<FakeDevice>) {
    let hub = FakeHub::new();
    let make = |_: &str| Some(FakeDriver::new(ContractApp::new()));
    let system = FakeDriver::new(ContractApp::new());
    let phone = Arc::new(FakeDevice::new("android", hub.clone(), make).with_system(system));
    (Engine::new(hub, vec![phone.clone()]), phone)
}

#[tokio::test]
async fn a_persons_app_is_brought_with_them_and_only_when_another_is_there() {
    let (engine, phone) = phone_with_system();
    let steps = "  - { on: staff, see: { id: pin } }\n  - { on: owner, see: { id: pin } }\n  - { on: owner, see: { id: signIn } }\n  - { on: staff, see: { id: pin } }\n";
    let c = run_on(&engine, &format!("{PEOPLE}{steps}"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let log = phone.log();
    let at = |what: &str| log.iter().position(|l| l == what).unwrap_or_else(|| panic!("{what}: {log:?}"));
    assert!(at("users staff") < at("lock 2580"), "the people first, so that each has the lock: {log:?}");
    assert!(at("launch owner") < at("launch staff"), "the first user's apps first: {log:?}");
    let fronts: Vec<&String> = log.iter().filter(|l| l.starts_with("front") || l.starts_with("person")).collect();
    // staff's app started last, so they were in front.
    assert_eq!(fronts, ["front dev.x", "front dev.x of staff"], "{log:?}");
}

#[tokio::test]
async fn a_system_step_is_done_in_its_persons_hands_and_leaves_their_screen_as_it_is() {
    let (engine, phone) = phone_with_system();
    // The prompt over the owner's app is answered, and their app is not started over it.
    let steps = "  - { on: owner, system: { see: { id: pin } } }\n  - { on: owner, system: pin }\n  - { on: owner, see: { id: pin } }\n  - { on: staff, system: { see: { id: pin } }, when: { see: { id: pin } } }\n";
    let c = run_on(&engine, &format!("{PEOPLE}{steps}"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let log: Vec<String> =
        phone.log().into_iter().filter(|l| ["front", "person", "pin"].iter().any(|p| l.starts_with(p))).collect();
    assert_eq!(log, ["person first", "pin 2580", "person staff"]);
}

#[tokio::test]
async fn a_persons_app_is_started_and_linked_to_in_their_hands() {
    let (engine, phone) = phone_with_system();
    let steps = "  - { on: owner, openLink: \"x://1\" }\n  - { on: staff, launch: }\n  - { on: owner, stop: }\n  - { on: staff, see: { id: pin } }\n";
    let c = run_on(&engine, &format!("{PEOPLE}{steps}"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    let log = phone.log();
    let from = log.iter().position(|l| l == "launch staff").unwrap() + 1;
    let after: Vec<&str> = log[from..].iter().map(String::as_str).collect();
    let wanted = ["person first", "link x://1", "person staff", "stop staff", "launch staff", "stop owner"];
    assert_eq!(after[..6], wanted, "{log:?}");
    assert!(!after.iter().any(|l| l.starts_with("front")), "stopping the owner's app brings no one: {after:?}");
}

#[tokio::test]
async fn a_device_with_no_users_says_so_before_anything_starts() {
    let (engine, desktop, _) = desktop_and_phone();
    let yaml = "name: x\napp: { windows: a.exe, android: { apk: a.apk, package: dev.x }, user: staff }\nsteps:\n  - see: { id: pin }\n";
    let mut opts = options();
    opts.platform = Some("windows".into());
    let c = run_on(&engine, yaml, &opts).await;
    assert_eq!(c.flow_status(), [FlowStatus::Error]);
    assert!(c.failure_message().contains("has no users"), "{}", c.failure_message());
    assert!(!desktop.log().iter().any(|l| l.starts_with("launch")), "{:?}", desktop.log());
}

#[tokio::test]
async fn a_condition_read_from_outside_looks_at_its_own_app() {
    let (engine, phone) = phone_with_system();
    let yaml = PEOPLE.replace("device: phone", "device: phone, driver: outside");
    // staff is in front; the condition is about the owner's screen.
    let steps = "  - { on: owner, wait: 1ms, when: { see: { id: pin } } }\n";
    let c = run_on(&engine, &format!("{yaml}{steps}"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(phone.log().iter().any(|l| l == "front dev.x"), "{:?}", phone.log());
}

#[tokio::test]
async fn steps_held_at_any_depth_take_the_calling_steps_app() {
    let r = rig();
    let dir = tempfile::tempdir().unwrap();
    let steps = "steps:\n  - retry:\n      times: 1\n      steps:\n        - setText: { id: pin, to: \"1234\" }\n        - repeat:\n            times: 1\n            steps:\n              - tap: { id: signIn }\n  - retry: { times: 1, file: look.yaml }\n";
    std::fs::write(dir.path().join("sign-in.yaml"), steps).unwrap();
    std::fs::write(dir.path().join("look.yaml"), "steps:\n  - see: { text: Welcome back }\n").unwrap();
    let two = "name: Two\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n";
    let yaml = format!(
        "{two}  - {{ on: b, flow: sign-in.yaml }}\n  - on: a\n    retry: {{ times: 1, steps: [{{ see: {{ id: pin }} }}] }}\n"
    );
    let c = run(&r, &yaml, &options_in(dir.path())).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
}

// Retries: a flow that failed runs again from a fresh start.

fn retrying(n: u32) -> RunOptions {
    let mut o = options();
    o.workspace.retries = n;
    o.workspace.timeouts.launch = rehearse_flow::Dur(Duration::from_millis(300));
    o
}

fn attempts(c: &Collect) -> Vec<u32> {
    c.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::FlowStarted { attempt, .. } => Some(attempt),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_flow_that_fails_then_passes_is_counted_passed_and_flaky() {
    // The app doesn't connect the first time, as on a busy machine; it does the second.
    let launches = Arc::new(Mutex::new(0));
    let seen = launches.clone();
    let r = rig_with(move |_| {
        let mut n = seen.lock().unwrap();
        *n += 1;
        (*n > 1).then(|| FakeDriver::new(ContractApp::new()))
    });
    let c = run(&r, &flow(SIGN_IN), &retrying(2)).await;
    assert_eq!(attempts(&c), [1, 2], "one more try, and no third once it passed");
    assert_eq!(c.flow_status(), [FlowStatus::Error, FlowStatus::Passed]);
    assert!(
        matches!(c.events().last(), Some(Event::RunFinished { passed: 1, failed: 0, flaky: 1, .. })),
        "{:?}",
        c.events().last()
    );
    assert_eq!(*launches.lock().unwrap(), 2, "each try from a fresh start");
}

#[tokio::test]
async fn a_real_fault_fails_every_try_and_a_guide_runs_once() {
    let r = rig();
    let c = run(&r, &flow("  - tap: { id: nowhere }\n"), &retrying(1)).await;
    assert_eq!(attempts(&c), [1, 2]);
    assert_eq!(c.flow_status(), [FlowStatus::Failed, FlowStatus::Failed]);
    assert!(matches!(c.events().last(), Some(Event::RunFinished { passed: 0, failed: 1, flaky: 0, .. })));
    let shots: Vec<String> = c
        .events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Artifact { artifact, .. } => Some(artifact.path),
            _ => None,
        })
        .collect();
    assert!(shots.iter().any(|p| p.starts_with("01-contract/")), "{shots:?}");
    assert!(shots.iter().any(|p| p.starts_with("01-contract-try2/")), "each try's files apart: {shots:?}");

    let mut once = retrying(3);
    once.guide = Some(rehearse_core::GuideOptions::default());
    let c = run(&r, &flow("  - tap: { id: nowhere }\n"), &once).await;
    assert_eq!(attempts(&c), [1], "a guide is written from one run");

    // Nothing passes by default: a flow runs once.
    let c = run(&r, &flow("  - tap: { id: nowhere }\n"), &options()).await;
    assert_eq!(attempts(&c), [1]);
}

/// A device whose connection drops at its first `drops` launches, taking the app's with it when `cut`.
fn rig_dropping(drops: u64, cut: bool) -> Rig {
    let hub = FakeHub::new();
    let (dropped, count) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let device = Arc::new(
        FakeDevice::new("windows", hub.clone(), {
            let dropped = dropped.clone();
            move |_| {
                let d = FakeDriver::new(ContractApp::new());
                if count.fetch_add(1, Ordering::SeqCst) < drops {
                    dropped.fetch_add(1, Ordering::SeqCst);
                    d.set_faults(Faults { crashed: cut, ..Default::default() });
                }
                Some(d)
            }
        })
        .dropping(dropped),
    );
    Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers: Default::default() }
}

#[tokio::test]
async fn a_flow_cut_off_by_its_devices_connection_runs_again_once() {
    // With no `retries:` at all.
    let c = run(&rig_dropping(1, true), &flow(SIGN_IN), &options()).await;
    assert_eq!(attempts(&c), [1, 2]);
    assert_eq!(c.flow_status(), [FlowStatus::Crashed, FlowStatus::Passed]);
    assert!(matches!(c.events().last(), Some(Event::RunFinished { passed: 1, failed: 0, flaky: 1, .. })));
    let why = c.failure_message();
    assert!(why.contains("the connection to the device dropped"), "{why}");

    let c = run(&rig_dropping(9, true), &flow(SIGN_IN), &options()).await;
    assert_eq!(attempts(&c), [1, 2], "once, though it dropped again");
    assert_eq!(c.flow_status(), [FlowStatus::Crashed, FlowStatus::Crashed]);

    // It takes none of the tries that `retries:` gives.
    let c = run(&rig_dropping(1, true), &flow("  - tap: { id: nowhere }\n"), &retrying(1)).await;
    assert_eq!(attempts(&c), [1, 2, 3]);
    assert_eq!(c.flow_status(), [FlowStatus::Crashed, FlowStatus::Failed, FlowStatus::Failed]);

    let mut guide = options();
    guide.guide = Some(rehearse_core::GuideOptions::default());
    let c = run(&rig_dropping(1, true), &flow(SIGN_IN), &guide).await;
    assert_eq!(attempts(&c), [1], "a guide is written from one run");
}

#[tokio::test]
async fn a_flow_that_failed_of_itself_does_not_run_again() {
    // The connection dropped and came back, and the app was reached all along: what the flow found is so.
    let c = run(&rig_dropping(1, false), &flow("  - tap: { id: nowhere }\n"), &options()).await;
    assert_eq!(attempts(&c), [1]);
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);

    // An app that crashed, its device's connection whole.
    let r = rig_with(|_| {
        let d = FakeDriver::new(ContractApp::new());
        d.set_faults(Faults { crashed: true, ..Default::default() });
        Some(d)
    });
    let c = run(&r, &flow(SIGN_IN), &options()).await;
    assert_eq!(attempts(&c), [1]);
    assert_eq!(c.flow_status(), [FlowStatus::Crashed]);
    assert!(!c.failure_message().contains("dropped"));
}

/// The contract app with its elements replaced under the runner: each of the next `times` actions
/// on an element finds it gone, in its place the same one under a new node.
#[derive(Debug)]
struct Replaced {
    app: ContractApp,
    times: u32,
    /// What is added to the contract app's own nodes now.
    shift: u64,
    /// Every scroll replaces them too, as a list built anew.
    by_scrolling: bool,
}

impl Replaced {
    fn new(times: u32) -> Self {
        Replaced { app: ContractApp::new(), times, shift: 0, by_scrolling: false }
    }
}

impl FakeApp for Replaced {
    fn tree(&self) -> Vec<Element> {
        let moved = |n: NodeId| NodeId(n.0 + self.shift);
        let mut elements = self.app.tree();
        for e in &mut elements {
            e.node = moved(e.node);
            e.parent = e.parent.map(moved);
        }
        elements
    }

    fn act(&mut self, action: &Action) -> Result<(), DriverError> {
        let mut action = action.clone();
        let node = match &mut action {
            Action::Tap { node, .. }
            | Action::DoubleTap { node, .. }
            | Action::LongPress { node, .. }
            | Action::Swipe { node, .. }
            | Action::Scroll { node, .. } => node.as_mut(),
            Action::SetText { node, .. } => Some(node),
            _ => None,
        };
        if let Some(n) = node {
            if self.times > 0 {
                self.times -= 1;
                self.shift += 1000;
            }
            if n.0 < self.shift {
                return Err(DriverError::new(ErrorCode::StaleRef, format!("node {} is no longer on screen", n.0)));
            }
            n.0 -= self.shift;
        }
        self.app.act(&action)?;
        if self.by_scrolling && matches!(action, Action::Scroll { .. }) {
            self.shift += 1000;
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn an_element_replaced_before_the_step_acts_is_looked_for_again() {
    let first = |step: &str| flow(&format!("  - {step}\n"));
    for yaml in [
        first("setText: { id: pin, to: \"1234\" }"),
        first("tap: { id: signIn }"),
        first("doubleTap: { id: signIn }"),
        first("longPress: { id: signIn }"),
        first("scroll: { id: pin }"),
        first("swipe: { from: { id: signIn }, direction: left }"),
    ] {
        let r = rig_with(|_| Some(FakeDriver::new(Replaced::new(2))));
        let c = run(&r, &yaml, &options()).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{yaml}\n{}", c.failure_message());
    }

    // The list it scrolls, replaced between one page and the next.
    let r = rig_with(|_| Some(FakeDriver::new(Replaced { by_scrolling: true, ..Replaced::new(0) })));
    let yaml = flow(&format!("{SIGN_IN}  - scroll: {{ id: items, until: {{ text: Item 25 }} }}\n"));
    let c = run(&r, &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());

    // One replaced every time is stale once the step's time is up, and not before.
    let r = rig_with(|_| Some(FakeDriver::new(Replaced::new(u32::MAX))));
    let started = tokio::time::Instant::now();
    let c = run(&r, &first("tap: { id: signIn }"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    assert!(c.failure_message().starts_with("stale_ref:"), "{}", c.failure_message());
    assert!(started.elapsed() >= Duration::from_secs(2), "{:?}", started.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_ref_whose_element_was_replaced_fails_at_once() {
    let r = rig_with(|_| Some(FakeDriver::new(Replaced::new(1))));
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    let lines = s.tree(None).await.unwrap();
    let sign_in = lines.iter().find(|l| l.contains("id=signIn")).unwrap().split_whitespace().next().unwrap();
    let started = tokio::time::Instant::now();
    let tapped = s.step(step(&format!("tap: {{ ref: {sign_in} }}"))).await.unwrap();
    assert_eq!(tapped.failure.unwrap().code, ErrorCode::StaleRef);
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    s.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_scroll_that_finds_nothing_says_what_it_wanted_and_what_came_nearest() {
    let failure = |c: &Collect| {
        c.events().into_iter().find_map(|e| match e {
            Event::StepFinished { failure: Some(f), .. } => Some(f),
            _ => None,
        })
    };
    // Item 7 went by on the first screen; the last one shows items 23 to 30.
    let r = rig();
    let c = run(&r, &flow(&format!("{SIGN_IN}  - scroll: {{ until: {{ text: Item 7x }} }}\n")), &options()).await;
    let f = failure(&c).unwrap();
    assert_eq!(f.code, ErrorCode::NoMatch);
    assert_eq!(f.message, "scrolled down to the end, and `text=\"Item 7x\"` never showed");
    assert_eq!(f.nearest[0], "button \"Item 7\"", "{:?}", f.nearest);
    assert_eq!(f.nearest.len(), 3);

    // Its time up before the end of the list.
    let r = rig_with(|_| {
        let d = FakeDriver::new(ContractApp::new());
        d.set_faults(Faults { slow: Some(Duration::from_millis(400)), ..Faults::default() });
        Some(d)
    });
    let c = run(&r, &flow(&format!("{SIGN_IN}  - scroll: {{ until: {{ text: Item 7x }} }}\n")), &options()).await;
    let f = failure(&c).unwrap();
    assert!(f.message.contains("`text=\"Item 7x\"` did not show within"), "{}", f.message);
    assert_eq!(f.nearest[0], "button \"Item 7\"", "{:?}", f.nearest);
}

#[tokio::test(start_paused = true)]
async fn a_scroll_that_cannot_look_says_why_rather_than_scroll_on() {
    let r = rig();
    let c =
        run(&r, &flow(&format!("{SIGN_IN}  - scroll: {{ until: {{ text: \"${{nobody}}\" }} }}\n")), &options()).await;
    assert!(c.failure_message().starts_with("script_error:"), "{}", c.failure_message());
    let acts = r.drivers.lock().unwrap()["app"].actions();
    assert!(!acts.iter().any(|a| matches!(a, Action::Scroll { .. })), "{acts:?}");
}

#[tokio::test]
async fn a_ref_from_before_the_app_started_again_is_stale() {
    let r = rig();
    let s = r
        .engine
        .start_session(session_source(&flow("  - wait: 1ms\n")), options(), Bus::new(Vec::new()))
        .await
        .unwrap();
    let named = |lines: Vec<String>, what: &str| {
        let line = lines.into_iter().find(|l| l.contains(what)).unwrap();
        line.split_whitespace().next().unwrap().to_string()
    };
    // Named by its role alone, as an element with no id is: only the start tells the two apart.
    let before = named(s.tree(None).await.unwrap(), "Remember me");
    assert_eq!(s.step(step("launch:")).await.unwrap().status, StepStatus::Passed);

    let tapped = s.step(step(&format!("tap: {{ ref: {before} }}"))).await.unwrap();
    assert_eq!(tapped.failure.expect("the ref is from before").code, ErrorCode::StaleRef);
    let after = named(s.tree(None).await.unwrap(), "Remember me");
    let number = |r: &str| r[1..].parse::<u32>().unwrap();
    assert!(number(&after) > number(&before), "{before}, then {after}: a name is never given twice");
    assert_eq!(s.step(step(&format!("tap: {{ ref: {after} }}"))).await.unwrap().status, StepStatus::Passed);
    s.stop().await;
}

#[tokio::test]
async fn a_secret_too_long_to_be_told_whole_is_not_told_in_part() {
    let secret = "correct-horse-battery-staple-and-then-some";
    let r = rig();
    let mut o = options();
    o.workspace.secrets = vec!["pass".into()];
    let steps =
        "  - setText: { id: pin, to: \"${pass}\" }\n  - tap: { id: pin }\n  - tap: { id: pim }\n    timeout: 10ms\n";
    let c = run(&r, &format!("vars: {{ pass: {secret} }}\n{}", flow(steps)), &o).await;
    let events = serde_json::to_string(&c.events()).unwrap();
    assert!(events.contains("value=\\\"***"), "the field's element is told, its value masked: {events}");
    assert!(!events.contains("correct-horse"), "{events}");
}

/// A rig whose device ends an app when its permissions change, this long after.
fn rig_ending_on_permissions(after: Duration) -> Rig {
    let hub = FakeHub::new();
    let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
    let d2 = drivers.clone();
    let device = Arc::new(
        FakeDevice::new("windows", hub.clone(), move |name| {
            let d = FakeDriver::new(ContractApp::new());
            d2.lock().unwrap().insert(name.into(), d.clone());
            Some(d)
        })
        .ending_on_permissions(after),
    );
    let engine = Engine::new(hub, vec![device.clone()]);
    Rig { engine, device, drivers }
}

#[tokio::test(start_paused = true)]
async fn an_app_its_permissions_ended_is_said_to_be_and_launches_again() {
    for after in [Duration::ZERO, Duration::from_secs(5)] {
        let r = rig_ending_on_permissions(after);
        let c = run(&r, &phone_too("  - permissions: { camera: deny }\n  - tap: { id: signIn }\n"), &options()).await;
        assert_eq!(c.steps().iter().map(|s| s.2).collect::<Vec<_>>(), [StepStatus::Passed, StepStatus::Failed]);
        let msg = c.failure_message();
        assert!(
            msg.starts_with("not_connected:") && msg.contains("was ended by the change of its permissions"),
            "{msg}"
        );
        assert!(msg.contains("A `launch` step starts it again"), "{msg}");
        let told = c.events().into_iter().any(|e| {
            matches!(e, Event::Log { step: Some(s), message, .. } if s == [1] && message.contains("ended app `app`"))
        });
        assert!(told, "the step that ended it says so");

        let r = rig_ending_on_permissions(after);
        let again = phone_too("  - permissions: { camera: deny }\n  - launch:\n  - tap: { id: signIn }\n");
        let c = run(&r, &again, &options()).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_its_permissions_left_running_is_hardly_waited_for() {
    let r = rig();
    let started = tokio::time::Instant::now();
    let c = run(&r, &phone_too("  - permissions: { camera: deny }\n  - tap: { id: signIn }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    // Stopped already: there is nothing to wait for, and why it stopped stays as it was.
    let r = rig();
    let c = run(&r, &phone_too("  - stop:\n  - permissions: { camera: deny }\n  - tap: { id: signIn }\n"), &options())
        .await;
    assert!(c.failure_message().contains("was stopped by a `stop` step"), "{}", c.failure_message());
}

/// A sheet that comes in some looks after the flow starts, and takes no touch until it is still. The
/// tree has it where it was at that look, as an outside driver's has.
#[derive(Debug, Default)]
struct Sheet {
    looks: std::sync::atomic::AtomicUsize,
    /// It never stops moving, once it is there.
    restless: bool,
    still: bool,
    chosen: bool,
}

impl Sheet {
    /// The look at which the sheet begins to come in.
    const COMES_AT: usize = 3;

    fn came(&self) -> bool {
        self.looks.load(std::sync::atomic::Ordering::SeqCst) >= Self::COMES_AT
    }
}

impl FakeApp for Sheet {
    fn tree(&self) -> Vec<Element> {
        self.looks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if !self.came() {
            return Vec::new();
        }
        let y = if self.still { 100.0 } else { 500.0 };
        vec![Element {
            node: NodeId(1),
            id: Some(if self.chosen { "chosen" } else { "photo" }.into()),
            role: Some("image".into()),
            rect: rehearse_protocol::Rect { x: 0.0, y, width: 100.0, height: 100.0 },
            actions: vec!["tap".into()],
            ..Default::default()
        }]
    }

    fn act(&mut self, _: &Action) -> Result<(), DriverError> {
        self.chosen |= self.still;
        Ok(())
    }

    fn comes_to_rest(&mut self) -> bool {
        self.still = self.came() && !self.restless;
        self.still || !self.came()
    }
}

#[tokio::test(start_paused = true)]
async fn what_had_to_be_waited_for_outside_the_app_is_touched_once_the_screen_is_still() {
    let sheet = |restless| {
        let hub = FakeHub::new();
        let system = FakeDriver::new(Sheet { restless, ..Sheet::default() });
        let drivers: Arc<Mutex<BTreeMap<String, Arc<FakeDriver>>>> = Default::default();
        let device = Arc::new(
            FakeDevice::new("windows", hub.clone(), |_| Some(FakeDriver::new(ContractApp::new()))).with_system(system),
        );
        Rig { engine: Engine::new(hub, vec![device.clone()]), device, drivers }
    };
    let yaml = flow("  - system: { tap: { id: photo } }\n  - system: { see: { id: chosen } }\n");
    let moving = |c: &Collect| {
        c.events().into_iter().any(|e| matches!(e, Event::StepFinished { step, unsettled: true, .. } if step == [1]))
    };
    let c = run(&sheet(false), &yaml, &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(!moving(&c));

    // One that never is still is touched all the same, and the step says so.
    let c = run(&sheet(true), &flow("  - system: { tap: { id: photo } }\n"), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Passed], "{}", c.failure_message());
    assert!(moving(&c), "the step says that the screen was still moving");
}

#[tokio::test(start_paused = true)]
async fn typing_waits_for_a_field_to_take_the_focus() {
    let unfocused = |n: u32| {
        rig_with(move |_| {
            let d = FakeDriver::new(ContractApp::new());
            d.set_faults(Faults { unfocused: n, ..Faults::default() });
            Some(d)
        })
    };
    let steps = "  - setText: { id: pin, to: \"12\" }\n  - clipboard: \"34\"\n";
    for (step, left) in [("paste:", "1234"), ("type: \"5\"", "125"), ("erase: 1", "1")] {
        let yaml = flow(&format!("{steps}  - {step}\n  - see: {{ id: pin, value: \"{left}\" }}\n"));
        let c = run(&unfocused(3), &yaml, &options()).await;
        assert_eq!(c.flow_status(), [FlowStatus::Passed], "{step}: {}", c.failure_message());
    }
    let started = tokio::time::Instant::now();
    let c = run(&unfocused(u32::MAX), &flow(&format!("{steps}  - paste:\n    timeout: 3s\n")), &options()).await;
    assert_eq!(c.flow_status(), [FlowStatus::Failed]);
    assert!(
        c.failure_message().starts_with("no_match: no text field has the focus after 3s"),
        "{}",
        c.failure_message()
    );
    assert!(started.elapsed() >= Duration::from_secs(3), "{:?}", started.elapsed());
}
