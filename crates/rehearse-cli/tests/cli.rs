#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `rehearse` as a person runs it: the real binary, a workspace on disk,
//! and the fake app started as a program that dials in, as a Flutter app
//! with the driver does.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn profile_dir() -> PathBuf {
    let me = std::env::current_exe().unwrap();
    me.ancestors().find(|a| a.file_name().is_some_and(|n| n == "debug" || n == "release")).unwrap().to_path_buf()
}

fn fake_app() -> PathBuf {
    let path = profile_dir().join(format!("rehearse-fake-app{}", std::env::consts::EXE_SUFFIX));
    if !path.is_file() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        assert!(Command::new(cargo).args(["build", "-q", "-p", "rehearse-fake-app"]).status().unwrap().success());
    }
    path
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

struct Ws {
    dir: tempfile::TempDir,
}

impl Ws {
    fn new(workspace: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("rehearse.yaml"), workspace).unwrap();
        std::fs::create_dir(dir.path().join("flows")).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// A flow for the contract app, with the steps given.
    fn flow(&self, file: &str, extra_app: &str, steps: &str) {
        let app = fake_app().to_string_lossy().replace('\\', "/");
        let yaml = format!("name: {file}\napp: {{ {}: \"{app}\"{extra_app} }}\nsteps:\n{steps}", platform());
        std::fs::write(self.path().join("flows").join(format!("{file}.yaml")), yaml).unwrap();
    }

    fn rehearse(&self, args: &[&str]) -> Output {
        self.rehearse_env(args, &[])
    }

    fn rehearse_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_rehearse"));
        c.args(args).current_dir(self.path());
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    /// The one run's folder.
    fn run_dir(&self) -> PathBuf {
        let root = self.path().join("rehearse-results");
        let mut runs: Vec<PathBuf> = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path()).collect();
        runs.sort();
        runs.pop().unwrap()
    }

    fn run_json(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.run_dir().join("run.json")).unwrap()).unwrap()
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const SIGN_IN: &str =
    "  - setText: { id: pin, to: \"1234\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n";

#[test]
fn a_passing_run_writes_every_result() {
    let ws = Ws::new("screenshots: all\n");
    ws.flow("sign-in", "", &format!("{SIGN_IN}  - scroll: {{ until: {{ text: Item 22 }} }}\n  - tap: {{ text: Item 22 }}\n  - screenshot: home\n"));
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("1 passed, 0 failed"), "{out}");
    let dir = ws.run_dir();
    for f in [
        "events.jsonl",
        "run.json",
        "junit.xml",
        "report.html",
        "01-sign-in/screenshots/home.png",
        "01-sign-in/steps/001.png",
    ] {
        assert!(dir.join(f).is_file(), "{f} missing");
    }
    let run = ws.run_json();
    assert_eq!(run["flows"][0]["status"], "passed");
    assert_eq!(run["flows"][0]["apps"][0]["driver"], "rehearse-fake-app");
    assert_eq!(run["flows"][0]["steps"].as_array().unwrap().len(), 6);
    let logs = run["flows"][0]["steps"][1]["logs"].to_string();
    assert!(logs.contains("signed in"), "the app's log lines sit beside the step: {logs}");
}

#[test]
fn a_failing_step_exits_1_and_leaves_its_bundle() {
    let ws = Ws::new("timeouts: { step: 1s }\nscreenshots: none\n");
    ws.flow("typo", "", "  - tap: { text: Sign inn }\n");
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("no_match: nothing matches `text=\"Sign inn\"` after 1s"), "{out}");
    assert!(out.contains("nearest: button \"Sign in\" id=signIn"), "{out}");
    let bundle = ws.run_dir().join("01-typo/failures/001");
    for f in ["step.json", "tree.json", "screen.png", "log.txt"] {
        assert!(bundle.join(f).is_file(), "{f} missing from the bundle");
    }
    let junit = std::fs::read_to_string(ws.run_dir().join("junit.xml")).unwrap();
    assert!(junit.contains("failures=\"1\""));
}

#[test]
fn a_crash_is_reported_as_one() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow("crash", ", args: [\"--crash-on=signIn\"]", SIGN_IN);
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("=> crashed"), "{}", text(&o));
    assert_eq!(ws.run_json()["flows"][0]["status"], "crashed");
}

#[test]
fn a_hung_app_is_reported_as_hung() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow(
        "hang",
        ", args: [\"--hang-on=signIn\"]",
        "  - setText: { id: pin, to: \"1234\" }\n  - tap: { id: signIn }\n  - see: { id: greeting }\n",
    );
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert_eq!(ws.run_json()["flows"][0]["status"], "hung", "{}", text(&o));
}

#[test]
fn a_driver_of_another_version_is_the_machines_fault() {
    let ws = Ws::new("");
    ws.flow("old", ", args: [\"--protocol=rehearse/0\"]", "  - see: { id: pin }\n");
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(3), "{}", text(&o));
    assert!(text(&o).contains("speaks rehearse/0, and this runner speaks rehearse/1"), "{}", text(&o));
}

#[test]
fn a_flow_that_cannot_be_read_exits_2_with_its_line() {
    let ws = Ws::new("");
    std::fs::write(
        ws.path().join("flows/bad.yaml"),
        "name: bad\napp: { windows: x.exe }\nsteps:\n  - tapp: { id: x }\n",
    )
    .unwrap();
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(2));
    let out = text(&o);
    assert!(out.contains("flows/bad.yaml: line") && out.contains("Did you mean `tap`?"), "{out}");
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(2));
    let o = ws.rehearse(&["check", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["ok"], false);
}

#[test]
fn check_passes_good_flows() {
    let ws = Ws::new("");
    ws.flow("a", "", SIGN_IN);
    ws.flow("b", "", SIGN_IN);
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("2 flows checked: no problems."));
}

#[test]
fn what_the_environment_lacks_comes_from_dotenv() {
    let ws = Ws::new("env: [TILL_PIN]\nsecrets: [env.TILL_PIN]\nai: { keyEnv: TILL_KEY }\ntimeouts: { step: 1s }\n");
    ws.flow("pin", "", &SIGN_IN.replace("1234", "${env.TILL_PIN}"));
    let dotenv = ws.path().join(".env");
    std::fs::write(&dotenv, "OTHER=\"not ours\nexport TILL_PIN='1234' # the till's\nTILL_KEY=sk-hidden\n").unwrap();
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let events = std::fs::read_to_string(ws.run_dir().join("events.jsonl")).unwrap();
    assert!(!events.contains("1234") && !events.contains("sk-hidden"), "masked, and the key is nowhere: {events}");

    // What is set in the environment wins, unless it is set to nothing.
    let o = ws.rehearse_env(&["test"], &[("TILL_PIN", "0000")]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let o = ws.rehearse_env(&["test"], &[("TILL_PIN", "")]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    // A line that can't be read is said by its number, never with what it holds.
    std::fs::write(&dotenv, "TILL_PIN=\"hunter2\n").unwrap();
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("line 1: `TILL_PIN` has a quote that is not closed"), "{}", text(&o));
    assert!(!text(&o).contains("hunter2"), "{}", text(&o));
}

#[test]
fn json_prints_every_event() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow("j", "", SIGN_IN);
    let o = ws.rehearse(&["test", "--json"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let lines: Vec<serde_json::Value> =
        String::from_utf8_lossy(&o.stdout).lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.first().unwrap()["type"], "runStarted");
    assert_eq!(lines.last().unwrap()["type"], "runFinished");
    let on_disk = std::fs::read_to_string(ws.run_dir().join("events.jsonl")).unwrap();
    assert_eq!(on_disk.lines().count(), lines.len(), "--json and events.jsonl are the same stream");
}

#[test]
fn secrets_from_the_environment_stay_out_of_the_results() {
    let ws = Ws::new("env: [TILL_PIN]\nsecrets: [env.TILL_PIN]\ntimeouts: { step: 1s }\n");
    ws.flow("secret", "", "  - setText: { id: pin, to: \"${env.TILL_PIN}\" }\n  - see: { text: nope }\n");
    let o = ws.rehearse_env(&["test"], &[("TILL_PIN", "8642")]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!text(&o).contains("8642"));
    let mut found = Vec::new();
    for e in walk(&ws.run_dir()) {
        if e.extension().is_some_and(|x| x == "png") {
            continue;
        }
        if std::fs::read_to_string(&e).unwrap_or_default().contains("8642") {
            found.push(e);
        }
    }
    assert!(found.is_empty(), "the secret is in {found:?}");
    let tree = std::fs::read_to_string(ws.run_dir().join("01-secret/failures/002/tree.json")).unwrap();
    assert!(tree.contains("***"));
}

#[test]
fn an_unlisted_environment_variable_cannot_be_read() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow("env", "", "  - setText: { id: pin, to: \"${env.TILL_PIN}\" }\n");
    let o = ws.rehearse_env(&["test"], &[("TILL_PIN", "8642")]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("`TILL_PIN` is not listed under `env:`"), "{}", text(&o));
}

#[test]
fn vars_and_tags_from_the_command_line() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow(
        "tagged",
        "",
        "  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n",
    );
    std::fs::write(
        ws.path().join("flows/tagged.yaml"),
        std::fs::read_to_string(ws.path().join("flows/tagged.yaml"))
            .unwrap()
            .replace("name: tagged\n", "name: tagged\ntags: [smoke]\n"),
    )
    .unwrap();
    ws.flow("other", "", "  - see: { id: nope }\n");
    let o = ws.rehearse(&["test", "--include-tags", "smoke", "--var", "pin=1234"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "only the tagged flow ran");
    let o = ws.rehearse(&["test", "--var", "1pin=x"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn the_app_is_stopped_at_the_end() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow("stop", "", "  - see: { id: pin }\n");
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    // The fake app exits when the runner closes its connection; if it were
    // still running, the binary could not be rebuilt on Windows and this
    // second run's app would find its name taken. Run again to show it is free.
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn a_platform_that_does_not_exist_is_refused_before_anything_starts() {
    let ws = Ws::new("screenshots: none\n");
    ws.flow("x", "", SIGN_IN);
    let o = ws.rehearse(&["test", "--platform", "amiga"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("--platform amiga: one of windows, macos, linux, android"), "{}", text(&o));
    assert!(!ws.path().join("rehearse-results").exists(), "no run was started");

    let ws = Ws::new("platform: amiga\n");
    ws.flow("x", "", SIGN_IN);
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("`platform: amiga` is not a platform"), "{}", text(&o));
}

#[test]
fn a_steps_file_among_the_flows_is_checked_and_called_not_run_on_its_own() {
    let ws = Ws::new("");
    std::fs::create_dir(ws.path().join("flows/shared")).unwrap();
    std::fs::write(ws.path().join("flows/shared/sign-in.yaml"), format!("name: sign in\nsteps:\n{SIGN_IN}")).unwrap();
    ws.flow("a", "", "  - flow: flows/shared/sign-in.yaml\n  - tap: { id: signOut }\n");
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 flow checked"), "the steps file is not a flow: {}", text(&o));
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "{}", text(&o));
}

#[test]
fn a_called_file_that_is_missing_or_loops_is_found_before_anything_runs() {
    let ws = Ws::new("");
    ws.flow("a", "", "  - flow: nowhere.yaml\n");
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("flows/a.yaml: calls the steps file `nowhere.yaml`"), "{}", text(&o));

    let ws = Ws::new("");
    std::fs::write(ws.path().join("one.yaml"), "steps:\n  - flow: two.yaml\n").unwrap();
    std::fs::write(ws.path().join("two.yaml"), "steps:\n  - retry: { times: 1, file: one.yaml }\n").unwrap();
    ws.flow("a", "", "  - flow: one.yaml\n");
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(2), "nothing starts: {}", text(&o));
    assert!(text(&o).contains("loop: flows/a.yaml → one.yaml → two.yaml → one.yaml"), "{}", text(&o));
}

#[test]
fn flows_name_the_workspaces_app_and_run_in_its_order() {
    let app = fake_app().to_string_lossy().replace('\\', "/");
    let ws = Ws::new(&format!("apps:\n  contract: {{ {}: \"{app}\" }}\norder: [zeta, alpha]\n", platform()));
    for name in ["alpha", "mid", "zeta"] {
        let yaml = format!("name: {name}\napp: contract\nsteps:\n{SIGN_IN}");
        std::fs::write(ws.path().join("flows").join(format!("{name}.yaml")), yaml).unwrap();
    }
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let names: Vec<String> =
        ws.run_json()["flows"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["zeta", "alpha", "mid"], "`order:` first, then the rest as found");
}

#[test]
fn a_plan_runs_its_flows_with_its_settings() {
    let ws = Ws::new(
        "screenshots: none\nvars: { pin: \"0000\" }\nplans:\n  login:\n    flows: [flows/login]\n    vars: { pin: \"1234\" }\n  smoke:\n    flows: [\"flows/**/*.yaml\"]\n    tags: { include: [smoke] }\n",
    );
    std::fs::create_dir(ws.path().join("flows/login")).unwrap();
    let app = fake_app().to_string_lossy().replace('\\', "/");
    let pin = "  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n";
    for (file, tags) in [("login/a", "[smoke]"), ("login/deep", "[]"), ("other", "[]")] {
        let yaml = format!("name: {file}\ntags: {tags}\napp: {{ {}: \"{app}\" }}\nsteps:\n{pin}", platform());
        std::fs::write(ws.path().join("flows").join(format!("{file}.yaml")), yaml).unwrap();
    }

    let o = ws.rehearse(&["check", "--plan", "login"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("2 flows checked"), "{}", text(&o));
    // A plan's flow outside the workspace's `flows` is read by a plain check too.
    std::fs::create_dir(ws.path().join("more")).unwrap();
    std::fs::write(ws.path().join("more/broken.yaml"), "name: x\nsteps: [ { tapp: {} } ]\n").unwrap();
    std::fs::write(
        ws.path().join("rehearse.yaml"),
        std::fs::read_to_string(ws.path().join("rehearse.yaml")).unwrap() + "  more:\n    flows: [more]\n",
    )
    .unwrap();
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("more/broken.yaml"), "{}", text(&o));
    std::fs::remove_dir_all(ws.path().join("more")).unwrap();
    std::fs::write(
        ws.path().join("rehearse.yaml"),
        std::fs::read_to_string(ws.path().join("rehearse.yaml")).unwrap().replace("  more:\n    flows: [more]\n", ""),
    )
    .unwrap();

    // The folder's flows, with the plan's pin over the workspace's.
    let o = ws.rehearse(&["test", "--plan", "login"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("plan: login"), "{}", text(&o));
    assert!(text(&o).contains("2 passed, 0 failed"), "{}", text(&o));
    let run = ws.run_json();
    assert_eq!(run["plan"], "login");
    let files: Vec<&str> = run["flows"].as_array().unwrap().iter().map(|f| f["file"].as_str().unwrap()).collect();
    assert_eq!(files, ["flows/login/a.yaml", "flows/login/deep.yaml"]);
    let junit = std::fs::read_to_string(ws.run_dir().join("junit.xml")).unwrap();
    assert!(junit.contains("<property name=\"plan\" value=\"login\"/>"), "{junit}");

    // `--var` wins over the plan's: a wrong pin, and the flows fail.
    let o = ws.rehearse(&["test", "--plan", "login", "--var", "pin=9999"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));

    // Its tags pick among every flow, in any folder. It has no pin, so the command line gives one.
    let o = ws.rehearse(&["test", "--plan", "smoke", "--var", "pin=1234"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "{}", text(&o));
    assert!(text(&o).contains("2 flows left out, since only flows tagged `smoke` run"), "{}", text(&o));

    let o = ws.rehearse(&["test", "--plan", "nightly"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("no plan `nightly`: this workspace has login, smoke"), "{}", text(&o));
    let o = ws.rehearse(&["test", "--plan", "login", "flows/other.yaml"]);
    assert_eq!(o.status.code(), Some(2), "a plan or paths, never both: {}", text(&o));
}

#[test]
fn check_finds_a_plan_that_matches_nothing_or_names_what_is_not_there() {
    let ws = Ws::new(
        "plans:\n  gone: { flows: [flows/nowhere] }\n  away: { flows: [flows], environment: stg }\n  phones: { flows: [flows], devices: { phone: emulator-5554 } }\n",
    );
    ws.flow("a", "", SIGN_IN);
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("plan `gone`: no flows match flows/nowhere"), "{out}");
    assert!(out.contains("plan `away`: no environment `stg`"), "{out}");
    assert!(out.contains("plan `phones`: none of its flows names a device `phone`"), "{out}");
}

#[test]
fn a_flow_that_failed_runs_again_as_retries_allow() {
    let ws = Ws::new("timeouts: { step: 1s }\nscreenshots: none\nretries: 1\n");
    ws.flow("typo", "", "  - tap: { text: Sign inn }\n");
    let o = ws.rehearse(&["test"]);
    assert_eq!(o.status.code(), Some(1), "a real fault fails every try: {}", text(&o));
    assert!(text(&o).contains("running it again from a fresh start: try 2"), "{}", text(&o));
    let run = ws.run_json();
    assert_eq!(run["flows"].as_array().unwrap().len(), 1, "one flow, with its tries");
    assert_eq!(run["flows"][0]["tries"].as_array().unwrap().len(), 1);
    let junit = std::fs::read_to_string(ws.run_dir().join("junit.xml")).unwrap();
    assert!(junit.contains("<rerunFailure type=\"no_match\""), "{junit}");

    // The command line wins: no second try.
    let o = ws.rehearse(&["test", "--retries", "0"]);
    assert!(!text(&o).contains("try 2"), "{}", text(&o));
}

#[test]
fn check_release_fails_a_build_that_carries_the_driver() {
    let ws = Ws::new("");
    std::fs::create_dir_all(ws.path().join("build/data")).unwrap();
    std::fs::write(ws.path().join("build/data/app.so"), b"\x7fELF...dart snapshot...no such thing here").unwrap();
    let o = ws.rehearse(&["check", "--release", "build"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("no driver in 1 file"), "{}", text(&o));
    std::fs::write(ws.path().join("build/data/app.so"), b"\x7fELF...\x00REHEARSE_TOKEN\x00...").unwrap();
    let o = ws.rehearse(&["check", "--release", "build"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("must never ship") && text(&o).contains("app.so"), "{}", text(&o));
    assert_eq!(ws.rehearse(&["check", "--release", "nowhere"]).status.code(), Some(2));
}

#[test]
fn test_takes_screenshots_and_device_choices() {
    let ws = Ws::new("");
    ws.flow("a", "", SIGN_IN);
    let o = ws.rehearse(&["test", "--screenshots", "sometimes"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("all, failures or none"), "{}", text(&o));
    let o = ws.rehearse(&["test", "--device", "phone"]);
    assert!(text(&o).contains("name=serial"), "{}", text(&o));
    let o = ws.rehearse(&["test", "--device", "phone=emulator-1"]);
    assert!(text(&o).contains("no flow names a device `phone`"), "{}", text(&o));
    let o = ws.rehearse(&["test", "--screenshots", "none"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let shots = walk_count(&ws.run_dir(), "png");
    assert_eq!(shots, 0, "no pictures at all");
}

fn walk_count(dir: &Path, ext: &str) -> usize {
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            n += walk_count(&p, ext);
        } else if p.extension().is_some_and(|x| x == ext) {
            n += 1;
        }
    }
    n
}

/// The same two environments, all in one file or with a file each: they run alike.
#[test]
fn flows_run_in_the_environment_asked_for_however_it_is_written() {
    let app = fake_app().to_string_lossy().replace('\\', "/");
    let shared = format!("environment: dev\napps: {{ shop: {{ {}: \"${{exe}}\" }} }}\n", platform());
    let dev = format!("vars: {{ exe: \"{app}\", pin: \"1234\" }}\n");
    let prod = format!("vars: {{ exe: \"{app}\", pin: \"0000\" }}\ntags: {{ include: [smoke] }}\n");
    let indent = |s: &str| s.lines().map(|l| format!("    {l}\n")).collect::<String>();

    let one = Ws::new(&format!("{shared}environments:\n  dev:\n{}  prod:\n{}", indent(&dev), indent(&prod)));
    let each = Ws::new(&shared);
    std::fs::write(each.path().join("rehearse.dev.yaml"), &dev).unwrap();
    std::fs::write(each.path().join("rehearse.prod.yaml"), &prod).unwrap();

    for ws in [one, each] {
        let steps = "  - setText: { id: pin, to: \"${pin}\" }\n  - tap: { id: signIn }\n";
        let flow = |file: &str, rest: &str| {
            std::fs::write(ws.path().join("flows").join(file), format!("name: {file}\napp: shop\n{rest}")).unwrap();
        };
        flow("in.yaml", &format!("steps:\n{steps}  - see: {{ text: Welcome back }}\n"));
        flow("smoke.yaml", "tags: [smoke]\nsteps:\n  - see: { id: pin }\n");

        let o = ws.rehearse(&["test"]);
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
        assert!(text(&o).contains("2 passed") && text(&o).contains("environment: dev"), "{}", text(&o));
        assert_eq!(ws.run_json()["environment"], "dev");

        let o = ws.rehearse(&["test", "--environment", "prod"]);
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
        assert!(text(&o).contains("1 passed"), "{}", text(&o));
        assert!(text(&o).contains("1 flow left out, since on prod, only flows tagged `smoke` run"), "{}", text(&o));
        assert!(std::fs::read_to_string(ws.run_dir().join("junit.xml")).unwrap().contains("value=\"prod\""));

        // Neither its name nor a tag asked for gets a flow around the environment's rule.
        for args in [&["test", "flows/in.yaml"][..], &["test", "--include-tags", "x", "flows/in.yaml"]] {
            let o = ws.rehearse_env(args, &[("REHEARSE_ENVIRONMENT", "prod")]);
            assert_eq!(o.status.code(), Some(2), "{}", text(&o));
            assert!(text(&o).contains("no flows to run"), "{}", text(&o));
        }
        let o = ws.rehearse(&["test", "-e", "stg"]);
        assert!(text(&o).contains("no environment `stg`: this workspace has dev, prod"), "{}", text(&o));
        let o = ws.rehearse(&["check"]);
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    }
}

#[test]
fn check_finds_a_variable_one_environment_forgot_and_a_name_written_twice() {
    let ws = Ws::new("environments:\n  dev: { vars: { site: a, email: x } }\n  stg: { vars: { site: b } }\n");
    ws.flow("a", "", "  - wait: 1ms\n");
    let o = ws.rehearse(&["check"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("environment `stg` has no `email`, which `dev` has"), "{}", text(&o));
    std::fs::write(ws.path().join("rehearse.stg.yaml"), "vars: {}\n").unwrap();
    let o = ws.rehearse(&["check"]);
    assert!(text(&o).contains("`stg` is in both rehearse.yaml and rehearse.stg.yaml"), "{}", text(&o));
}

/// A program `rehearse` starts that leaves a server behind (adb, finding no
/// server running) must not hold `rehearse`'s own output: whoever reads it to
/// its end (a test's `.output()`, a shell's `| grep`) would wait for the server.
/// An adb server of the test's own, on a port of its own, so the machine's is left alone.
#[test]
fn a_server_a_run_starts_does_not_hold_its_output() {
    let Some(adb) = rehearse_platform_android::Adb::find() else {
        eprintln!("note: no adb here, so a server left behind was not tried");
        return;
    };
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port().to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearse"))
        .arg("devices")
        .env("ANDROID_ADB_SERVER_PORT", &port)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut text);
        let _ = tx.send(text);
    });
    let ended = rx.recv_timeout(std::time::Duration::from_secs(60));
    let _ = child.wait();
    // The server the run started, put away.
    let _ = Command::new(adb.program()).args(["-P", &port, "kill-server"]).output();
    assert!(ended.is_ok(), "`rehearse devices` ended, but its output stayed open while its adb server ran");
}

#[test]
fn a_reader_that_stops_early_ends_the_output_quietly() {
    // More than a pipe holds, so the writer meets the closed end whenever the reader leaves.
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearse"))
        .args(["schema"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let o = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!err.contains("panicked"), "{err}");
    assert!(err.trim().is_empty(), "nothing said: {err}");
    assert_eq!(o.status.code(), Some(141), "as a program a closed pipe ends");
}

#[test]
fn a_session_writing_elsewhere_is_found_without_its_output() {
    let ws = Ws::new("name: t\n");
    ws.flow("s", "", SIGN_IN);
    // This user's state (the index of sessions) in a folder of the test's own.
    let state = tempfile::tempdir().unwrap();
    let home = state.path().to_str().unwrap();
    let env = [("HOME", home), ("LOCALAPPDATA", home), ("XDG_STATE_HOME", home)];
    let elsewhere = tempfile::tempdir().unwrap();
    let o =
        ws.rehearse_env(&["session", "start", "flows/s.yaml", "--output", elsewhere.path().to_str().unwrap()], &env);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let tree = ws.rehearse_env(&["tree"], &env);
    let list = ws.rehearse_env(&["session", "list"], &env);
    let stop = ws.rehearse_env(&["session", "stop"], &env);
    assert!(text(&tree).contains("id=pin"), "{}", text(&tree));
    assert!(text(&list).contains("flows/s.yaml"), "{}", text(&list));
    assert_eq!(stop.status.code(), Some(0), "{}", text(&stop));
    let after = ws.rehearse_env(&["session", "list"], &env);
    assert!(text(&after).contains("No session is running"), "{}", text(&after));
}
