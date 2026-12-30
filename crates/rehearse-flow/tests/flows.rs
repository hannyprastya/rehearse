#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use rehearse_flow::steps::{Coord, Direction, PointSpec};
use rehearse_flow::{Command, Flow, StepKind};

const FULL: &str = r#"
name: The till sells
tags: [smoke]
app:
  windows: till.exe
  android: { apk: till.apk, package: dev.rehearse.till }
  args: ["--server=${server}"]
  texts: lib/l10n/*.arb
  data: { windows: ["%APPDATA%/till"] }
setup:
  - run: [server, --reset]
    cwd: server
  - start: [server]
    cwd: server
    ready: { http: "${server}/health", timeout: 20s }
vars:
  server: http://localhost:8080
steps:
  - tap: { t: till.signIn }
  - setText: { id: pin, to: 1234 }
  - tap: { text: Coffee beans 250 g, index: 1 }
  - tap: { point: "50%,50%" }
  - doubleTap: { id: logo }
  - longPress: { id: row, duration: 1s }
  - swipe: left
  - swipe: { start: "10,10", end: "100,10", duration: 300ms }
  - swipe: { from: { id: card }, direction: up }
  - scroll: { until: { text: Tea } }
  - scroll: up
  - type: "hello"
  - erase: 4
  - key: ctrl+s
  - see: { t: till.sale.paid, inside: { id: receipt } }
    timeout: 20s
  - notSee: { text: "/Error.*/" }
  - read: { id: total, as: total }
  - screenshot: receipts/after-sale
  - wait: 500ms
  - network: offline
  - network: online
  - run: [tool, --check]
  - run: { command: { windows: [cmd, /c, ver], unix: [uname] }, as: os }
  - repeat:
      times: 3
      while: { see: { id: more } }
      steps:
        - tap: { id: more }
  - retry:
      times: 2
      steps:
        - tap: { id: sync }
    label: Sync, tried again
    optional: true
  - tap: { id: help }
    when: { platform: windows }
  - tap: { id: next }
    when: "${count > 2}"
teardown:
  - tap: { id: signOut }
"#;

#[test]
fn a_full_flow_reads() {
    let flow = Flow::from_yaml(FULL).unwrap();
    assert_eq!(flow.name, "The till sells");
    assert_eq!(flow.steps.len(), 27);
    assert_eq!(flow.setup.len(), 2);
    let verbs: Vec<&str> = flow.steps.iter().map(|s| s.kind.verb()).collect();
    assert_eq!(&verbs[..3], &["tap", "setText", "tap"]);

    let StepKind::SetText(s) = &flow.steps[1].kind else { panic!() };
    assert_eq!(s.to.as_str(), "1234", "a number to type is text");

    let StepKind::Tap(t) = &flow.steps[3].kind else { panic!() };
    assert!(t.selector.is_empty());
    assert_eq!(t.point, Some(PointSpec { x: Coord::Percent(50.0), y: Coord::Percent(50.0) }));

    let StepKind::Swipe(s) = &flow.steps[6].kind else { panic!() };
    assert_eq!(s.direction, Some(Direction::Left));

    let see = &flow.steps[14];
    assert_eq!(see.timeout.unwrap().0.as_secs(), 20);

    let retry = &flow.steps[24];
    assert!(retry.optional);
    assert_eq!(retry.label.as_deref(), Some("Sync, tried again"));
    assert_eq!(retry.kind.inner_steps().len(), 1);

    let StepKind::Run(r) = &flow.steps[22].kind else { panic!() };
    assert!(matches!(r.command, Command::PerOs { .. }));
    assert_eq!(r.into.as_deref(), Some("os"));
}

#[test]
fn a_flow_written_back_reads_the_same() {
    let flow = Flow::from_yaml(FULL).unwrap();
    let yaml = flow.to_yaml().unwrap();
    let again = Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}\n---\n{yaml}"));
    assert_eq!(flow, again);
}

#[test]
fn every_verb_is_listed_once() {
    let mut verbs = StepKind::VERBS.to_vec();
    verbs.sort();
    verbs.dedup();
    assert_eq!(verbs.len(), StepKind::VERBS.len());
}

fn error(yaml: &str) -> String {
    match Flow::from_yaml(yaml) {
        Ok(_) => panic!("expected an error for:\n{yaml}"),
        Err(e) => e.to_string(),
    }
}

fn one_step(step: &str) -> String {
    error(&format!("name: x\napp: {{ windows: a.exe }}\nsteps:\n  - {step}\n"))
}

#[test]
fn a_misspelt_verb_is_named_with_the_nearest() {
    let e = one_step("tapp: { id: pay }");
    assert!(e.contains("`tapp` is not a step. Did you mean `tap`?"), "{e}");
}

#[test]
fn errors_say_where() {
    let e = error("name: x\napp: { windows: a.exe }\nsteps:\n  - tap: { id: pay }\n  - tapp: { id: pay }\n");
    assert!(e.starts_with("line 5, column 5: steps"), "the step's own line, not the first one's: {e}");
    let e = error("name: x\napp: { windows: a.exe }\nsteps:\n  - tap: { id: pay }\n  - back\n");
    assert!(e.starts_with("line 5") && e.contains("a step is a map with one verb") && e.contains("not text"), "{e}");
    let e = error("name: x\napp: { windows: a.exe }\nsteps:\n  - wait: 1ms\nteardown:\n  - wait: 1ms\n  - 7\n");
    assert!(e.starts_with("line 7") && e.contains("a step is a map with one verb"), "{e}");
}

#[test]
fn a_step_has_one_verb() {
    let e = one_step("{ tap: { id: a }, see: { id: b } }");
    assert!(e.contains("has `tap` and `see`"), "{e}");
}

#[test]
fn vars_beside_flow_are_told_where_they_go() {
    for step in ["{ flow: s.yaml, vars: { pin: \"0\" } }", "{ vars: { pin: \"0\" }, flow: s.yaml }"] {
        let e = one_step(step);
        assert!(e.contains("`vars` goes inside `flow`, not beside it: `flow: { file: "), "{e}");
    }
    // The form it gives is one a flow takes.
    let e = one_step("vars: { pin: \"0\" }");
    assert!(e.contains("`vars` is not a step"), "{e}");
}

#[test]
fn a_step_without_a_verb() {
    let e = one_step("{ timeout: 2s }");
    assert!(e.contains("no verb"), "{e}");
}

#[test]
fn an_unknown_selector_key_lists_the_real_ones() {
    let e = one_step("tap: { name: pay }");
    assert!(e.contains("`name` is not a selector key") && e.contains("leftOf"), "{e}");
}

#[test]
fn set_text_needs_to_and_a_selector() {
    assert!(one_step("setText: { id: pin }").contains("needs `to`"));
    assert!(one_step("setText: { to: x }").contains("needs a selector"));
}

#[test]
fn a_bad_regular_expression_is_caught() {
    let e = one_step("see: { text: \"/a(/\" }");
    assert!(e.contains("is not a regular expression"), "{e}");
}

#[test]
fn an_expression_in_a_regular_expression_is_checked_as_the_words_it_puts_in() {
    let ok = "name: x\napp: { windows: a.exe }\nsteps:\n  - see: { text: \"/Cancelled.*${bill}.*/\" }\n";
    assert!(rehearse_flow::Flow::from_yaml(ok).is_ok());
    assert!(one_step("see: { text: \"/a(${bill}/\" }").contains("is not a regular expression"));
}

#[test]
fn ref_stands_alone() {
    let e = one_step("tap: { ref: e1, id: pay }");
    assert!(e.contains("`ref` names one element by itself"), "{e}");
}

#[test]
fn screenshot_names_stay_inside_the_results() {
    for bad in ["../x", "/etc/x", "a/../../b", ".hidden", "a\\\\b", "C:/x"] {
        let e = one_step(&format!("screenshot: \"{bad}\""));
        assert!(e.contains("can't be a screenshot's name"), "{bad}: {e}");
    }
}

#[test]
fn a_length_of_time_needs_its_unit() {
    let e = one_step("wait: 500");
    assert!(e.contains("needs a unit"), "{e}");
}

#[test]
fn retry_and_repeat_have_bounds() {
    assert!(one_step("retry: { times: 0, steps: [ { tap: { id: a } } ] }").contains("1 to 10"));
    assert!(one_step("repeat: { steps: [ { tap: { id: a } } ] }").contains("needs `times`, `while`"));
}

#[test]
fn swipe_takes_a_direction_or_two_points() {
    assert!(one_step("swipe: { start: \"1,1\" }").contains("both `start` and `end`"));
    assert!(one_step("swipe: { direction: up, start: \"1,1\", end: \"2,2\" }").contains("not both"));
    assert!(one_step("swipe: sideways").contains("not a direction"));
}

#[test]
fn keys_are_checked() {
    assert!(one_step("key: hyper+s").contains("not a modifier"));
    assert!(one_step("key: enterr").contains("is not a key"));
    for good in ["enter", "ctrl+shift+s", "f5", "a"] {
        let yaml = format!("name: x\napp: {{ windows: a.exe }}\nsteps:\n  - key: \"{good}\"\n");
        Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{good}: {e}"));
    }
}

#[test]
fn a_command_is_a_list() {
    assert!(one_step("run: \"server --reset\"").contains("write `[server, --reset]`"));
    assert!(one_step("run: []").contains("a command is a list"));
}

#[test]
fn several_apps_need_on() {
    let base = "name: x\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n";
    let e = error(&format!("{base}  - tap: {{ id: x }}\n"));
    assert!(e.contains("needs `on:`"), "{e}");
    let e = error(&format!("{base}  - on: c\n    tap: {{ id: x }}\n"));
    assert!(e.contains("`on: c` names no app; the apps are: a, b"), "{e}");
    Flow::from_yaml(&format!("{base}  - on: a\n    tap: {{ id: x }}\n  - wait: 1s\n")).unwrap();
}

#[test]
fn steps_held_by_others_are_checked_too() {
    let e = error(
        "name: x\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n  - repeat: { times: 2, steps: [ { tap: { id: x } } ] }\n",
    );
    assert!(e.contains("needs `on:`"), "{e}");
}

#[test]
fn the_flows_shape_is_checked() {
    assert!(error("name: x\nsteps: []\n").contains("at least one step"));
    assert!(error("name: x\nsteps:\n  - tap: { id: a }\n").contains("flow has no `app:`"));
    assert!(
        error("name: x\napp: { windows: a }\napps: { b: { windows: b } }\nsteps:\n  - wait: 1s\n").contains("not both")
    );
    assert!(error("name: x\napp: {}\nsteps:\n  - wait: 1s\n").contains("has no build"));
    assert!(
        error("name: x\napp: { windows: a }\nsetup:\n  - run: [a]\n    ready: { port: 1 }\nsteps:\n  - wait: 1s\n")
            .contains("`ready` goes with `start`")
    );
    assert!(
        error("name: x\napp: { windows: a }\nvars: { 1x: 2 }\nsteps:\n  - wait: 1s\n")
            .contains("can't be a variable's name")
    );
    assert!(
        error("name: x\napp: { windows: a }\nsurprise: 1\nsteps:\n  - wait: 1s\n").contains("unknown field `surprise`")
    );
}

const SYSTEM_FLOW: &str = r#"
name: A manager approves with the device's PIN
devices:
  phone: { pin: "1234" }
apps:
  manager: { android: { apk: m.apk, package: dev.m }, device: phone, permissions: { camera: allow, location: deny, notifications: ask } }
  staff: { android: { apk: s.apk, package: dev.s }, device: phone }
steps:
  - on: manager
    tap: { id: approve }
  - system: pin
  - system: { pin: "0000" }
  - system: { tap: { id: "com.android.permissioncontroller:id/permission_allow_button" } }
    timeout: 5s
  - system: { see: { text: Allow } }
  - system: { key: home }
  - system: { network: offline }
  - system: { read: { id: "android:id/message", as: message } }
"#;

#[test]
fn system_steps_read_and_write_back() {
    use rehearse_flow::steps::System;
    use rehearse_flow::{Permission, Text};
    let flow = Flow::from_yaml(SYSTEM_FLOW).unwrap();
    assert_eq!(flow.devices["phone"].pin.as_deref(), Some("1234"));
    assert_eq!(flow.apps["manager"].permissions["location"], Permission::Deny);
    let StepKind::System(pin) = &flow.steps[1].kind else { panic!() };
    assert_eq!(*pin, System::Pin(None));
    let StepKind::System(other) = &flow.steps[2].kind else { panic!() };
    assert_eq!(*other, System::Pin(Some(Text("0000".into()))));
    let StepKind::System(tap) = &flow.steps[3].kind else { panic!() };
    assert_eq!(tap.step().unwrap().kind.verb(), "tap");
    assert_eq!(flow.steps[3].timeout.unwrap().to_string(), "5s");
    assert!(flow.steps[1].on.is_none(), "a system step needs no `on:`, even with several apps");
    let yaml = flow.to_yaml().unwrap();
    assert_eq!(Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}\n---\n{yaml}")), flow);
}

#[test]
fn what_a_system_step_can_hold() {
    let e = one_step("system: { wait: 1s }");
    assert!(e.contains("`wait` can't be a system step"), "{e}");
    let e = one_step("system: { system: pin }");
    assert!(e.contains("`system` can't be a system step"), "{e}");
    let e = one_step("system: { tap: { id: x }, timeout: 5s }");
    assert!(e.contains("go beside `system`, not inside it"), "{e}");
    let e = one_step("system: password");
    assert!(e.contains("`system` holds `pin`"), "{e}");
    let e = one_step("system: { tap: { id: x }, see: { id: y } }");
    assert!(e.contains("has one verb"), "{e}");
}

#[test]
fn devices_and_names_are_checked() {
    let e = error(
        "name: x\ndevices: { phone: { pin: \"12\" } }\napp: { android: { apk: a, package: b } }\nsteps:\n  - wait: 1s\n",
    );
    assert!(e.contains("4 to 16 digits"), "{e}");
    let e = error("name: x\napps: { system: { windows: a.exe } }\nsteps:\n  - wait: 1s\n");
    assert!(e.contains("no app can be called that"), "{e}");
    let e = error(
        "name: x\napp: { android: { apk: a, package: b }, permissions: { camera: maybe } }\nsteps:\n  - wait: 1s\n",
    );
    assert!(e.contains("unknown variant `maybe`"), "{e}");
}

#[test]
fn the_devices_own_keys_are_pressed_only_in_system_steps() {
    let flow = Flow::from_yaml(
        "name: x\napp: { android: { apk: a, package: b } }\nsteps:\n  - system: { key: lock }\n  - system: { key: volumeUp }\n  - system: { key: enter }\n",
    )
    .unwrap();
    assert_eq!(flow.steps.len(), 3);
    let e = one_step("key: lock");
    assert!(e.contains("go in a `system:` step"), "{e}");
}

#[test]
fn flow_steps_read_and_write_back() {
    use rehearse_flow::steps::{FlowStep, files_called};
    let flow = Flow::from_yaml(
        "name: x\napp: { windows: a.exe }\nsteps:\n  - flow: shared/sign-in.yaml\n  - flow: { file: shared/sign-in.yaml, vars: { pin: \"9999\" } }\n  - flow: { steps: [ { tap: { id: a } } ] }\n  - retry: { times: 2, file: shared/flaky.yaml }\n",
    )
    .unwrap();
    let StepKind::FlowStep(FlowStep { file, vars, .. }) = &flow.steps[1].kind else { panic!() };
    assert_eq!(file.as_deref(), Some("shared/sign-in.yaml"));
    assert_eq!(vars["pin"], serde_yaml_ng::Value::String("9999".into()));
    assert_eq!(files_called(&flow.steps), ["shared/sign-in.yaml", "shared/sign-in.yaml", "shared/flaky.yaml"]);
    let yaml = flow.to_yaml().unwrap();
    assert!(yaml.contains("- flow: shared/sign-in.yaml"), "the short form stays short:\n{yaml}");
    assert_eq!(Flow::from_yaml(&yaml).unwrap(), flow);
}

#[test]
fn what_flow_and_retry_take() {
    assert!(one_step("flow: {}").contains("names a steps file"));
    assert!(one_step("flow: { file: a.yaml, steps: [ { wait: 1ms } ] }").contains("not both"));
    assert!(one_step("flow: { file: a.yaml, vars: { 1x: 2 } }").contains("variable's name"));
    assert!(one_step("retry: { times: 2 }").contains("or a steps `file`"));
    assert!(one_step("retry: { times: 2, file: a.yaml, steps: [ { wait: 1ms } ] }").contains("not both"));
}

#[test]
fn a_steps_file_is_told_from_a_flow() {
    use rehearse_flow::steps::StepsFile;
    let steps = "name: sign in\nvars: { pin: \"1234\" }\nsteps:\n  - setText: { id: pin, to: \"${pin}\" }\n";
    assert!(StepsFile::is_steps_file(steps));
    let s = StepsFile::from_yaml(steps).unwrap();
    assert_eq!(s.steps.len(), 1);
    assert!(!StepsFile::is_steps_file("name: x\napp: { windows: a }\nsteps:\n  - wait: 1ms\n"));
    assert!(!StepsFile::is_steps_file("flows: [a]\n"), "a workspace file is neither");
    assert!(StepsFile::from_yaml("steps: []\n").unwrap_err().to_string().contains("at least one step"));
    assert!(StepsFile::from_yaml("steps:\n  - wait: 1ms\napp: x\n").is_err());
}

#[test]
fn a_flow_names_a_workspace_app() {
    let ws = rehearse_flow::Workspace::from_yaml(
        "apps:\n  till: { windows: till.exe, android: { apk: t.apk, package: dev.t } }\n  back: { windows: back.exe }\norder: [sign-in]\nreverse: [9000]\nsetup:\n  - start: [server]\n    ready: { port: 8080 }\n",
    )
    .unwrap();
    let f = Flow::from_yaml_in("name: x\napp: till\nsteps:\n  - wait: 1ms\n", &ws).unwrap();
    assert_eq!(f.app.unwrap().windows.as_deref(), Some("till.exe"));
    let f =
        Flow::from_yaml_in("name: x\napps: { a: till, b: { linux: b } }\nsteps:\n  - on: a\n    tap: { id: x }\n", &ws)
            .unwrap();
    assert_eq!(f.apps["a"].android.as_ref().unwrap().package, "dev.t");
    assert_eq!(f.apps["b"].linux.as_deref(), Some("b"));
    let f =
        Flow::from_yaml("name: x\napp: { ios: { app: Runner.app, bundle: dev.t } }\nsteps:\n  - wait: 1ms\n").unwrap();
    assert_eq!(f.app.as_ref().unwrap().platforms(), ["ios"]);
    assert_eq!(f.app.unwrap().ios.unwrap().bundle, "dev.t");
    let e = Flow::from_yaml_in("name: x\napp: tills\nsteps:\n  - wait: 1ms\n", &ws).unwrap_err().to_string();
    assert!(e.contains("not in rehearse.yaml's `apps:`, which has: back, till"), "{e}");
    let e = Flow::from_yaml_in("name: x\napp: till\nsteps:\n  - wait: 1ms\n", &rehearse_flow::Workspace::default())
        .unwrap_err();
    assert!(e.to_string().contains("has no `apps:`"), "{e}");
    let e =
        Flow::from_yaml_in("name: x\napp: { windows: a.exe }\nsteps:\n  - tapp: {}\n", &ws).unwrap_err().to_string();
    assert!(e.contains("line 4"), "a flow that names nothing keeps its line numbers: {e}");
}

#[test]
fn a_flow_is_written_with_the_names_it_was_read_with() {
    let ws = rehearse_flow::Workspace::from_yaml("apps:\n  till: { windows: till.exe }\n").unwrap();
    let again = |yaml: &str| Flow::from_yaml_in(yaml, &ws).unwrap().to_yaml().unwrap();
    let one = again("name: x\napp: till\nsteps:\n  - wait: 1ms\n");
    assert!(one.contains("app: till\n") && !one.contains("till.exe"), "{one}");
    assert_eq!(again(&one), one, "and read again, it is the same flow");
    let several =
        again("name: x\napps: { manager: till, back: { windows: b.exe } }\nsteps:\n  - { on: back, tap: { id: a } }\n");
    assert!(several.contains("manager: till\n") && several.contains("windows: b.exe"), "{several}");
    // An app written out stays so, and so does one changed since it was read.
    let written = again("name: x\napp: { windows: till.exe }\nsteps:\n  - wait: 1ms\n");
    assert!(written.contains("windows: till.exe"), "{written}");
    let mut changed = Flow::from_yaml_in("name: x\napp: till\nsteps:\n  - wait: 1ms\n", &ws).unwrap();
    changed.app.as_mut().unwrap().keep_state = true;
    let changed = changed.to_yaml().unwrap();
    assert!(changed.contains("keepState: true") && changed.contains("windows: till.exe"), "{changed}");
}

#[test]
fn a_flow_that_names_a_workspace_app_says_where_too() {
    let ws = rehearse_flow::Workspace::from_yaml("apps: { till: { windows: till.exe } }").unwrap();
    let read = |yaml: &str| Flow::from_yaml_in(yaml, &ws).unwrap_err().to_string();
    // The same words and places, whether the app is named or written out.
    for rest in [
        "steps:\n  - wait: 1ms\n  - tapp: { id: a }\n",
        "steps:\n  - tap: { id: a }\n    see: { id: b }\n",
        "steps:\n  - wait: 1ms\nvideo: maybe\n",
        "colour: red\nsteps:\n  - wait: 1ms\n",
        "steps:\n  - wait: 1ms\n    settle: soon\n",
    ] {
        let written = read(&format!("name: x\napp: {{ windows: till.exe }}\n{rest}"));
        assert!(written.starts_with("line "), "{written}");
        assert_eq!(error(&format!("name: x\napp: {{ windows: till.exe }}\n{rest}")), written);
        assert_eq!(read(&format!("name: x\napp: till\n{rest}")), written);
        let several = read(&format!("name: x\napps: {{ a: till }}\n{rest}"));
        assert_eq!(several, written);
    }
    // Beside one that is named, an app written out wrong.
    let e = read("name: x\napps:\n  a: till\n  b: { windowz: b.exe }\nsteps:\n  - wait: 1ms\n");
    assert!(e.starts_with("line 4") && e.contains("windowz"), "{e}");
    let e = read("name: x\napp: [till]\nsteps:\n  - wait: 1ms\n");
    assert!(e.starts_with("line 2"), "{e}");
    let e = Flow::from_yaml("name: x\napp: till\nsteps:\n  - wait: 1ms\n").unwrap_err().to_string();
    assert!(e.starts_with("line 2"), "with no workspace to find it in, a name is no app: {e}");
}

#[test]
fn the_workspaces_apps_and_setup_are_checked() {
    let e = rehearse_flow::Workspace::from_yaml("apps: { a: {} }\n").unwrap_err().to_string();
    assert!(e.contains("app `a` has no build"), "{e}");
    let e =
        rehearse_flow::Workspace::from_yaml("setup:\n  - run: [a]\n    ready: { port: 1 }\n").unwrap_err().to_string();
    assert!(e.contains("setup entry 1"), "{e}");
}

#[test]
fn steps_on_the_app_itself() {
    let flow = Flow::from_yaml(
        "name: x\napp: { android: { apk: a, package: b } }\nsteps:\n  - launch:\n  - launch: { clearState: true, args: [\"--demo\"] }\n  - stop:\n  - kill: {}\n  - clearState:\n  - openLink: \"myapp://orders/42\"\n  - openLink: { link: \"myapp://x\" }\n  - back:\n  - permissions: { camera: deny, location: allow }\n",
    )
    .unwrap();
    let verbs: Vec<&str> = flow.steps.iter().map(|s| s.kind.verb()).collect();
    assert_eq!(
        verbs,
        ["launch", "launch", "stop", "kill", "clearState", "openLink", "openLink", "back", "permissions"]
    );
    let yaml = flow.to_yaml().unwrap();
    assert_eq!(Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}\n{yaml}")), flow);
    assert!(one_step("stop: now").contains("takes nothing"));
    assert!(one_step("openLink: \"\"").contains("needs a link"));
    assert!(one_step("permissions: {}").contains("at least one"));
    assert!(one_step("permissions: { camera: maybe }").contains("unknown variant"));
    assert!(one_step("launch: { clear: true }").contains("unknown field"));
}

#[test]
fn http_steps_and_accounts_read_and_write_back() {
    let flow = Flow::from_yaml(
        "name: x\naccounts:\n  m: { post: http://h/login, body: { user: m }, token: $.token }\n  c: { post: http://h/c }\n  k: { get: http://h/k, token: $.key, header: X-Api-Key }\nsteps:\n  - http:\n      post: http://h/sales\n      account: m\n      headers: { X-Trace: t }\n      body: { item: tea }\n      within: 10s\n      timeout: 5s\n      expect: [ { status: 201 }, { path: $.id, exists: true } ]\n      save: { id: $.id }\n",
    )
    .unwrap();
    assert_eq!(flow.accounts.len(), 3);
    let yaml = flow.to_yaml().unwrap();
    assert_eq!(Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}\n{yaml}")), flow);
}

#[test]
fn what_http_checks() {
    assert!(one_step("http: { expect: [] }").contains("needs a method"));
    assert!(one_step("http: { get: a, post: b }").contains("has one method"));
    assert!(
        one_step("http: { get: a, expect: [ { path: $.x } ] }")
            .contains("needs `equals`, `matches`, `count` or `exists`")
    );
    assert!(one_step("http: { get: a, expect: [ { count: 2 } ] }").contains("need a `path`"));
    assert!(one_step("http: { get: a, expect: [ { path: \"$[\", exists: true } ] }").contains("not a JSONPath"));
    assert!(one_step("http: { get: a, save: { x: \"$$\" } }").contains("not a JSONPath"));
    assert!(one_step("http: { get: a, wat: 1 }").contains("unknown field `wat`"));
    let e = error("name: x\naccounts: { m: { post: a, header: X } }\napp: { windows: a.exe }\nsteps:\n  - wait: 1ms\n");
    assert!(e.contains("give `token` too"), "{e}");
}

#[test]
fn steps_a_flow_step_holds_take_its_app() {
    let base = "name: x\napps:\n  a: { windows: a.exe }\n  b: { windows: b.exe }\nsteps:\n";
    Flow::from_yaml(&format!("{base}  - on: a\n    flow: {{ steps: [ {{ tap: {{ id: x }} }}, {{ repeat: {{ times: 2, steps: [ {{ see: {{ id: y }} }} ] }} }} ] }}\n")).unwrap();
    let e = error(&format!("{base}  - flow: {{ steps: [ {{ tap: {{ id: x }} }} ] }}\n"));
    assert!(e.contains("needs `on:`"), "{e}");
    let e = error(&format!("{base}  - on: a\n    flow: {{ steps: [ {{ on: c, tap: {{ id: x }} }} ] }}\n"));
    assert!(e.contains("`on: c` names no app"), "an app named inside is still checked: {e}");
}

#[test]
fn script_eval_and_check_read_and_write_back() {
    let flow = Flow::from_yaml(
        "name: x\napp: { windows: a.exe }\nsteps:\n  - script: scripts/make.js\n  - script: { file: scripts/make.js, vars: { n: 2 } }\n  - eval: ${output.total = 1}\n  - check: ${output.total == 1}\n  - check: output.total > 0\n",
    )
    .unwrap();
    let yaml = flow.to_yaml().unwrap();
    assert_eq!(Flow::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}\n{yaml}")), flow);
    assert!(one_step("check: \"${}\"").contains("takes an expression"));
    assert!(one_step("script: { file: \"\" }").contains("names a file"));
}

#[test]
fn device_steps_read_and_write_back() {
    let yaml = "name: device\napp: { android: { apk: a.apk, package: dev.x } }\nsteps:\n  - location: \"52.37,4.89\"\n  - travel: { route: [\"52.37,4.89\", { latitude: 52.38, longitude: 4.9 }], duration: 5s }\n  - orientation: landscape\n  - darkMode: true\n  - window: { width: 800, height: 600 }\n  - addMedia: [photos/a.jpg, photos/b.mp4]\n  - clipboard: SAVE-10\n  - clipboard: { as: copied }\n  - hideKeyboard:\n";
    let flow = Flow::from_yaml(yaml).unwrap();
    assert_eq!(flow.steps.len(), 9);
    let again = Flow::from_yaml(&flow.to_yaml().unwrap()).unwrap();
    assert_eq!(again.steps, flow.steps, "written back as read");
    for (bad, says) in [
        ("location: \"91,0\"", "a latitude is -90 to 90"),
        ("travel: { route: [\"1,1\"] }", "two places or more"),
        ("orientation: upside", "`portrait` or `landscape`"),
        ("darkMode: on", "`true` or `false`"),
        ("window: { width: 50, height: 600 }", "100 to 10000"),
        ("clipboard: { as: \"2x\" }", ""),
    ] {
        let e = Flow::from_yaml(&format!("name: x\napp: {{ windows: a.exe }}\nsteps:\n  - {bad}\n"))
            .unwrap_err()
            .to_string();
        assert!(e.contains(says), "{bad}: {e}");
    }
}

#[test]
fn an_app_may_be_anothers_on_the_same_phone() {
    let two = |owner: &str, staff: &str| {
        Flow::from_yaml(&format!(
            "name: x\ndevices: {{ phone: {{ pin: \"2580\" }} }}\napps:\n  owner: {{ android: {{ apk: a.apk, package: dev.x }}, device: phone{owner} }}\n  staff: {{ android: {{ apk: a.apk, package: dev.x }}, device: phone{staff} }}\nsteps:\n  - {{ on: staff, tap: {{ id: a }} }}\n"
        ))
        .map_err(|e| e.to_string())
    };
    let flow = two("", ", user: staff").unwrap();
    assert_eq!(flow.apps["staff"].user.as_deref(), Some("staff"));
    assert_eq!(flow.apps["owner"].user, None);
    let again = Flow::from_yaml(&flow.to_yaml().unwrap()).unwrap();
    assert_eq!(again.apps["staff"].user.as_deref(), Some("staff"), "written back as read");
    // The same person twice is one app, named or not.
    for (a, b) in [("", ""), (", user: staff", ", user: staff")] {
        let e = two(a, b).unwrap_err();
        assert!(e.contains("`owner` and `staff`") && e.contains("`user:`"), "{e}");
    }
    for bad in ["10", "\"a b\"", "\"\"", "\"x;y\""] {
        let e = two("", &format!(", user: {bad}")).unwrap_err();
        assert!(e.contains("a name of letters") || e.contains("invalid type"), "{bad}: {e}");
    }
    let e = Flow::from_yaml("name: x\napp: { windows: a.exe, user: staff }\nsteps:\n  - tap: { id: a }\n").unwrap_err();
    assert!(e.to_string().contains("no `android` build"), "{e}");
}

#[test]
fn flows_with_the_same_apps_and_setup_share_an_app_however_their_steps_differ() {
    let read = |yaml: &str| Flow::from_yaml(yaml).unwrap();
    let a = read("name: a\ntags: [smoke]\napp: { web: http://localhost }\nsteps:\n  - tap: { id: a }\n");
    let b = read("name: b\napp: { web: http://localhost }\nsteps:\n  - see: { id: b }\nteardown:\n  - wait: 1ms\n");
    assert!(a.same_setup(&b));
    let other_app = read("name: c\napp: { web: http://localhost:9000 }\nsteps:\n  - tap: { id: a }\n");
    assert!(!a.same_setup(&other_app));
    let own_vars = read("name: d\napp: { web: http://localhost }\nvars: { pin: \"1\" }\nsteps:\n  - tap: { id: a }\n");
    assert!(!a.same_setup(&own_vars));
}

#[test]
fn a_step_no_build_of_its_app_can_do_is_refused_with_its_line() {
    let head = "name: Two\ndevices: { desk: {}, phone: { platform: ios } }\napps:\n  till: { ios: { app: t.app, bundle: t }, windows: t.exe, device: desk }\n  team: { ios: { app: m.app, bundle: m }, android: { apk: m.apk, package: m }, device: phone }\nsteps:\n  - { on: till, tap: { id: pay } }\n";
    let read = |steps: &str| Flow::from_yaml(&format!("{head}{steps}"));
    let refused = |steps: &str| {
        let e = read(steps).unwrap_err();
        (e.line.unwrap_or_default(), e.message)
    };
    let (line, m) = refused("  - on: till\n    back:\n");
    assert_eq!((line, m.as_str()), (8, "steps 2 (back): `back` can't be done on windows or ios, only on android"));
    // Its device is an iPhone, whatever other builds it has.
    let (line, m) = refused("  - wait: 1s\n\n  - { on: team, orientation: landscape }\n");
    assert_eq!((line, m.as_str()), (10, "steps 3 (orientation): `orientation` can't be done on ios, only on android"));
    // One inside others, which have its app and its platform: the line is that of the step in the list.
    let (line, m) = refused(
        "  - on: till\n    when: { platform: windows }\n    retry:\n      times: 2\n      steps:\n        - permissions: { camera: deny }\n",
    );
    assert_eq!(
        (line, m.as_str()),
        (8, "steps 2 (permissions): `permissions` can't be done on windows, only on android, ios")
    );
    // And one of the teardown's.
    let (line, m) = refused("teardown:\n  - { on: till, wait: 1s }\n  - { on: till, back: }\n");
    assert_eq!((line, m.starts_with("teardown 2 (back)")), (10, true), "{m}");
    // The other faults of a step in its flow have their line as well.
    let (line, m) = refused("  - { on: nobody, tap: { id: pay } }\n");
    assert!(line == 8 && m.contains("`on: nobody` names no app"), "{line} {m}");

    for passes in [
        // One of its builds can.
        "  - { on: till, darkMode: true }\n",
        "  - { on: till, permissions: { camera: deny } }\n",
        // Never run, or not known here to be.
        "  - { on: till, when: { platform: android }, back: }\n",
        "  - { on: till, when: \"${rehearse.platform == 'android'}\", back: }\n",
        "  - { on: till, repeat: { while: { platform: android }, steps: [{ back: }] } }\n",
        // No more than a warning.
        "  - { on: till, optional: true, back: }\n",
    ] {
        read(passes).unwrap_or_else(|e| panic!("{e}\n{passes}"));
    }
}

fn guide(yaml: &str) -> Result<rehearse_flow::GuideSpec, String> {
    let g: rehearse_flow::GuideSpec = serde_yaml_ng::from_str(yaml).map_err(|e| e.to_string())?;
    g.check().map(|()| g)
}

#[test]
fn a_guides_look_and_what_makes_no_sense_in_one() {
    let g = guide("{ style: promo, background: '#101426', captions: side, size: 1440p, fps: 60, endCard: false, done: { en: All set, de: Fertig } }").unwrap();
    assert_eq!(g.done.unwrap().in_language("de-AT"), "Fertig");
    for (yaml, says) in [
        ("fps: 24", "`fps` is 30 or 60"),
        ("captions: left", "`captions: left` is one of auto, bottom"),
        ("captions: { at: left }", "`captions: left` is one of auto, bottom"),
        ("captions: { style: pop }", "`captions: { style: pop }` is one of bar, title, lower, card"),
        ("captions: { size: 3 }", "is 0.6 to 1.6"),
        ("captions: { colour: red }", "unknown field `colour`"),
        ("captions: [top]", "`captions` is a place (auto, bottom, top, side, none) or a map"),
        ("size: 4k", "1440p"),
        ("background: '#123'", "is a colour such as"),
        ("style: ../elsewhere", "a folder inside the workspace"),
        ("style: /etc", "a folder inside the workspace"),
        ("done: [a]", "words per language"),
        ("sparkle: true", "unknown field `sparkle`"),
    ] {
        let e = guide(yaml).unwrap_err();
        assert!(e.contains(says), "{yaml}: {e}");
    }
    // The workspace's is looked at as a flow's is.
    assert!(rehearse_flow::Workspace::from_yaml("guide: { fps: 24 }").unwrap_err().to_string().contains("30 or 60"));
}

#[test]
fn a_flow_that_moves_its_captions_keeps_how_the_workspace_sets_them() {
    let theirs = guide("captions: { style: title, size: 1.2, at: side }").unwrap().look();
    let ours = guide("captions: top").unwrap().look().over(&theirs).captions.unwrap();
    assert_eq!(
        (ours.at.as_deref(), ours.style.as_deref(), ours.size, ours.count),
        (Some("top"), Some("title"), Some(1.2), None)
    );
    let ours = guide("captions: { style: card, count: false }").unwrap().look().over(&theirs).captions.unwrap();
    assert_eq!((ours.at.as_deref(), ours.style.as_deref(), ours.count), (Some("side"), Some("card"), Some(false)));
    assert_eq!(guide("{}").unwrap().look().over(&theirs).captions, theirs.captions);
}

fn shown(show: &str) -> Result<rehearse_flow::Show, String> {
    let yaml = format!(
        "name: X\napp: {{ windows: app.exe }}\nsteps:\n  - tap: {{ id: pay }}\n    say: Tap it.\n    show: {show}\n"
    );
    Flow::from_yaml(&yaml).map_err(|e| e.to_string()).map(|f| f.steps[0].show.clone().unwrap())
}

#[test]
fn how_a_guide_shows_a_step_and_what_makes_no_sense_there() {
    let s = shown(
        "{ zoom: 2.5, hold: 2s, callout: { en: Takes card, de: Nimmt Karten }, dim: true, blur: [{ id: total }], speak: Now pay. }",
    )
    .unwrap();
    assert_eq!((s.zoom, s.hold, s.dim), (Some(2.5), Some(rehearse_flow::Dur(std::time::Duration::from_secs(2))), true));
    assert!(matches!(&s.callout, Some(rehearse_flow::Say::PerLanguage(by)) if by["de"] == "Nimmt Karten"));
    assert_eq!(s.blur[0].describe(), "id=total");
    assert_eq!(s.speak, Some(rehearse_flow::Speak::Words(rehearse_flow::Say::Words("Now pay.".into()))));
    // `false`: no closer than the whole screen, and nothing spoken.
    let s = shown("{ zoom: false, speak: false }").unwrap();
    assert_eq!((s.zoom, s.speak), (Some(1.0), Some(rehearse_flow::Speak::Nothing)));
    for (yaml, says) in [
        ("{ zoom: 4 }", "`zoom` is 1 to 3, or false"),
        ("{ zoom: true }", "`zoom` is 1 to 3, or false"),
        ("{ speak: true }", "`speak` is words, a recording (`{ file: audio/pay.wav }`), or false for silence"),
        ("{ speak: { file: '' } }", "is a sound file, or one per language"),
        ("{ speak: { file: { en: a.wav, de: ' ' } } }", "is a sound file, or one per language"),
        ("{ speak: { file: [a.wav] } }", "`speak: { file }`"),
        ("{ speak: { file: a.wav, volume: 1 } }", "a recording has no `volume`: it has file, words"),
        ("{ hold: 2 }", "needs a unit"),
        ("{ hold: 5m }", "`hold` is at most 60s"),
        ("{ blur: { id: total } }", "`blur` is a list of selectors: [{ id: total }]"),
        ("{ blur: [{}] }", "`blur` has an empty selector"),
        ("{ blur: [{ text: \"/(/\" }] }", "is not a regular expression"),
        ("{ blurr: [] }", "`show` has no `blurr`: it has zoom, hold"),
        ("{}", "`show` is empty"),
        ("big", "`show` is a map of zoom, hold"),
    ] {
        let e = shown(yaml).unwrap_err();
        assert!(e.contains(says), "{yaml}: {e}");
    }
}

#[test]
fn a_recording_is_one_file_or_one_for_each_language() {
    let speak = |yaml: &str| shown(&format!("{{ speak: {yaml} }}")).unwrap().speak.unwrap();
    let one = speak("{ file: audio/pay.wav }");
    assert_eq!((one.recording("de"), one.words_in("de")), (Some("audio/pay.wav"), None));
    let each = speak("{ file: { en: en/pay.wav, pt-BR: br/pay.wav }, words: { en: Then pay., de: Dann zahlen. } }");
    assert_eq!((each.recording("en-GB"), each.recording("pt-BR")), (Some("en/pay.wav"), Some("br/pay.wav")));
    assert_eq!(each.recording("de"), None, "another language's says other words");
    assert_eq!(each.words_in("de"), Some("Dann zahlen."));
    assert_eq!((speak("Now pay.").recording("en"), speak("false").words_in("en")), (None, Some("")));
    // As written, back again.
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: pay }\n    say: Tap it.\n    show: { speak: { file: { en: en/pay.wav }, words: Then pay. } }\n  - repeat:\n      times: 2\n      steps:\n        - tap: { id: more }\n          say: More.\n          show: { speak: { file: more.wav } }\n";
    let steps = Flow::from_yaml(yaml).unwrap().steps;
    let back = serde_yaml_ng::to_string(&steps[0]).unwrap();
    assert_eq!(serde_yaml_ng::from_str::<rehearse_flow::Step>(&back).unwrap(), steps[0], "{back}");
    let files: Vec<&str> = rehearse_flow::recordings(&steps).iter().flat_map(|r| r.files()).collect();
    assert_eq!(files, ["en/pay.wav", "more.wav"], "in steps within steps too");
}

#[test]
fn what_is_heard_over_a_guides_title_card() {
    let look = guide("{ speak: { file: audio/hello.wav, words: Hello. } }").unwrap().look();
    let base = std::path::Path::new("ws");
    let speak = look.from_folder(base).speak.unwrap();
    assert_eq!(speak.recording("en").map(std::path::Path::new), Some(base.join("audio/hello.wav").as_path()));
    assert_eq!(speak.words_in("en"), Some("Hello."));
    assert_eq!(guide("{ speak: false }").unwrap().speak, Some(rehearse_flow::Speak::Nothing));
    for (yaml, says) in [
        ("{ speak: { t: hello } }", "`speak` is words as they are, not `{ t: key }`"),
        ("{ speak: 'Hello ${name}.' }", "with no `${…}` in them"),
        ("{ speak: true }", "`speak` is words, a recording"),
    ] {
        let e = guide(yaml).unwrap_err();
        assert!(e.contains(says), "{yaml}: {e}");
    }
}

#[test]
fn a_step_writes_its_show_as_it_was_given() {
    let yaml = "name: X\napp: { windows: app.exe }\nsteps:\n  - tap: { id: pay }\n    say: Tap it.\n    show: { zoom: false, hold: 1500ms, dim: true, blur: [{ id: total }], speak: false }\n";
    let step = Flow::from_yaml(yaml).unwrap().steps.remove(0);
    let back = serde_yaml_ng::to_string(&step).unwrap();
    assert_eq!(serde_yaml_ng::from_str::<rehearse_flow::Step>(&back).unwrap(), step, "{back}");
    assert!(back.contains("speak: false") && back.contains("zoom: false") && !back.contains("callout"), "{back}");
}

#[test]
fn a_guides_music_and_voice_and_a_flow_that_has_neither() {
    let ours = guide(
        "{ music: { file: audio/bed.mp3, volume: 0.4 }, voice: { voice: { en: abc123, de: def456 }, settings: { speed: 1.1 } } }",
    )
    .unwrap()
    .look();
    let base = std::path::Path::new("ws");
    let look = guide("{ style: promo }").unwrap().look().over(&ours).from_folder(base);
    let music = look.music.as_ref().unwrap().on().unwrap();
    assert_eq!(std::path::Path::new(&music.file), base.join("audio/bed.mp3"));
    let voice = look.voice.as_ref().unwrap().on().unwrap();
    assert_eq!(voice.voice.as_ref().unwrap().in_language("de-AT"), "def456");
    assert_eq!((voice.provider(), voice.key_var()), ("elevenlabs", Some("ELEVENLABS_API_KEY")));
    // Turned off in a flow, where the workspace has them.
    let quiet = guide("{ music: false, voice: false }").unwrap().look().over(&ours);
    assert!(quiet.music.unwrap().on().is_none() && quiet.voice.unwrap().on().is_none());
    for (yaml, says) in [
        ("{ music: { file: a.mp3, volume: 25 } }", "`volume` is 0 to 1"),
        ("{ music: { flie: a.mp3 } }", "unknown field `flie`"),
        ("{ music: a.mp3 }", "a map, or false for none, not text"),
        ("{ music: true }", "a map, or false for none"),
        ("{ voice: { provider: other, voice: a } }", "the providers are elevenlabs, google, openai, system"),
        ("{ voice: { provider: elevenlabs } }", "is the voice's id"),
        ("{ voice: { provider: system, model: x } }", "is this machine's own: it has no `model`"),
        ("{ voice: { provider: system, voice: --version } }", "is the voice's name"),
        (
            "{ voice: { provider: system, settings: { style: 0.5 } } }",
            "`style` is ElevenLabs' alone: `system` has `speed`",
        ),
        ("{ voice: { provider: google } }", "is the voice's whole name, as Google gives it: `de-DE-Neural2-F`"),
        ("{ voice: { provider: google, voice: { en: Kore } } }", "is the voice's whole name, as Google gives it"),
        (
            "{ voice: { provider: google, voice: de-DE-Neural2-F, settings: { stability: 1 } } }",
            "`stability` is ElevenLabs' alone: `google` has `speed` and `pitch`",
        ),
        ("{ voice: { provider: google, voice: de-DE-Neural2-F, settings: { pitch: 21 } } }", "`pitch` is -20 to 20"),
        ("{ voice: { voice: a, settings: { pitch: 1 } } }", "`pitch` is Google's alone: `elevenlabs` has none"),
        ("{ voice: { provider: system, settings: { speed: 3 } } }", "`speed` is 0.5 to 2"),
        ("{ voice: { provider: openai, voice: a, model: m } }", "needs `url:`: it is a server of your own"),
        ("{ voice: { provider: openai, url: http://localhost:1/v1, voice: a } }", "needs `model:`"),
        ("{ voice: { voice: a/../b } }", "is the voice's id"),
        ("{ voice: { voice: {} } }", "is the voice's id"),
        ("{ voice: { voice: a, settings: { speed: 2 } } }", "`speed` is 0.7 to 1.2"),
        ("{ voice: { voice: a, url: http://localhost.example.com } }", "must be https://"),
        ("{ voice: { voice: a, key: secret } }", "unknown field `key`"),
    ] {
        let e = guide(yaml).unwrap_err();
        assert!(e.contains(says), "{yaml}: {e}");
    }
    guide("{ voice: { voice: a, url: http://localhost:8080 } }").unwrap();
    // A key is asked for where a service is, and for a server on this machine when one is named.
    for (voice, key) in [
        ("provider: system", None),
        ("provider: system, voice: { en: Hazel, de: Hedda }, settings: { speed: 1.4 }", None),
        ("provider: openai, url: http://localhost:8880/v1, model: kokoro, voice: af_heart", None),
        ("provider: openai, url: http://localhost:8880/v1, model: kokoro, voice: a, keyEnv: K", Some("K")),
        ("provider: openai, url: https://speech.example.com/v1, model: m, voice: a", Some("OPENAI_API_KEY")),
        ("provider: google, voice: { en: en-GB-Neural2-A, de: de-DE-Neural2-F }", Some("GOOGLE_API_KEY")),
        ("provider: google, voice: Kore, model: m, settings: { speed: 0.5, pitch: -20 }", Some("GOOGLE_API_KEY")),
    ] {
        let look = guide(&format!("{{ voice: {{ {voice} }} }}")).unwrap().look();
        assert_eq!(look.voice.unwrap().on().unwrap().key_var(), key, "{voice}");
    }
}

#[test]
fn a_guides_blur_is_the_workspaces_and_the_flows_together() {
    let g = guide("{ blur: [{ id: customerName }] }").unwrap();
    assert_eq!(g.blur[0].describe(), "id=customerName");
    for (yaml, says) in
        [("{ blur: [{}] }", "`blur` has an empty selector"), ("{ blur: [{ ref: e1 }] }", "`ref` is for a session")]
    {
        assert!(guide(yaml).unwrap_err().contains(says), "{yaml}: {}", guide(yaml).unwrap_err());
    }
    assert!(rehearse_flow::Workspace::from_yaml("guide: { blur: [{}] }").is_err(), "checked in a workspace too");
}

#[test]
fn a_flows_look_goes_over_the_workspaces_and_names_its_files_whole() {
    let flow = guide("{ style: promo, background: '#101426', endCard: true }").unwrap().look();
    let ours =
        guide("{ style: styles/acme, logo: art/logo.svg, background: art/bg.jpg, endCard: false }").unwrap().look();
    let base = std::path::Path::new("ws");
    let look = flow.over(&ours).from_folder(base);
    assert_eq!((look.style.as_deref(), look.background.as_deref()), (Some("promo"), Some("#101426")));
    assert_eq!(
        (look.end_card, look.logo),
        (Some(true), Some(base.join("art/logo.svg").to_string_lossy().into_owned()))
    );
    let look = ours.from_folder(base);
    assert_eq!(look.own_style().map(std::path::Path::new), Some(base.join("styles/acme").as_path()));
    assert_eq!(look.background.as_deref().map(std::path::Path::new), Some(base.join("art/bg.jpg").as_path()));
}
