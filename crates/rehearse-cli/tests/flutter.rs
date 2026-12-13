#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `rehearse` driving a real Flutter app: the example in
//! `packages/rehearse_driver/example`, built for this desktop with the Dart
//! driver in it. These need Flutter, so they are ignored by `cargo test`;
//! `cargo xtask driver` builds the app and runs them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/rehearse_driver/example").canonicalize().unwrap()
}

/// The example's build for this desktop, as the flows name it.
fn build() -> PathBuf {
    let relative = match std::env::consts::OS {
        "windows" => "build/windows/x64/runner/Release/rehearse_example.exe",
        "macos" => "build/macos/Build/Products/Release/rehearse_example.app/Contents/MacOS/rehearse_example",
        _ => "build/linux/x64/release/bundle/rehearse_example",
    };
    let path = example().join(relative);
    assert!(path.is_file(), "{} is not built: run `cargo xtask driver`", path.display());
    path
}

fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

fn rehearse(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearse")).args(args).current_dir(dir).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn only_run(output: &Path) -> PathBuf {
    let mut runs: Vec<PathBuf> = std::fs::read_dir(output).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(runs.len(), 1);
    runs.pop().unwrap()
}

/// A workspace of its own, with flows that name the example's build by its full path.
fn workspace(settings: &str, flows: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rehearse.yaml"), settings).unwrap();
    std::fs::create_dir(dir.path().join("flows")).unwrap();
    let app = build().to_string_lossy().replace('\\', "/");
    for (name, steps) in flows {
        let yaml = format!("name: {name}\napp: {{ {}: \"{app}\" }}\nsteps:\n{steps}", platform());
        std::fs::write(dir.path().join("flows").join(format!("{name}.yaml")), yaml).unwrap();
    }
    dir
}

const SIGN_IN: &str =
    "  - setText: { id: pin, to: \"1234\" }\n  - tap: { id: signIn }\n  - see: { text: Welcome back }\n";

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn the_example_flows_pass() {
    build();
    the_example_flows_pass_on(platform());
}

#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_the_example_flows_pass() {
    let _device = device();
    let apk = example().join("build/app/outputs/flutter-apk/app-release.apk");
    assert!(apk.is_file(), "{} is not built: run `cargo xtask driver` with a device attached", apk.display());
    the_example_flows_pass_on("android");
}

/// One Android device runs one test at a time: two runs would each stop the
/// app the other started. Cargo runs tests side by side, so each Android test
/// holds this while it runs.
static DEVICE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn device() -> std::sync::MutexGuard<'static, ()> {
    DEVICE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A shell line on the attached Android device, as `rehearse` runs it.
fn on_device(line: &str) -> String {
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(adb.run(std::env::var("ANDROID_SERIAL").ok().as_deref(), &["shell", line])).unwrap_or_else(|e| e.0)
}

#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_the_systems_own_screens_are_answered() {
    let _device = device();
    let apk = example().join("build/app/outputs/flutter-apk/app-release.apk");
    assert!(apk.is_file(), "{} is not built: run `cargo xtask driver` with a device attached", apk.display());
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(
        &example(),
        &["test", "--platform", "android", "flows/android", "--output", out.path().to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("3 passed, 0 failed"), "{}", text(&o));

    let run_dir = only_run(out.path());
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    // What the person chose on the system's screens reached the app.
    assert!(events.contains("\"message\":\"camera: allowed\""), "the dialog's Allow was tapped");
    assert!(events.contains("\"message\":\"camera: denied\""), "refused up front, the app heard no");
    assert!(events.contains("\"message\":\"request: approved\""), "the device's PIN approved the request");
    // The device's PIN is in no result.
    for f in ["events.jsonl", "run.json", "report.html", "junit.xml"] {
        let body = std::fs::read_to_string(run_dir.join(f)).unwrap();
        assert!(!body.contains("2580"), "the device's PIN is in {f}");
    }
    // The picture of a system step is the device's whole screen.
    let png =
        std::fs::read(run_dir.join("01-the-app-asks-for-the-camera-and-the-pers/screenshots/dialog.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    // The device is as it was: no screen lock, the network on.
    assert!(on_device("locksettings verify 2>&1").contains("verified successfully"), "the run's PIN was taken off");
    assert_eq!(on_device("cmd connectivity airplane-mode").trim(), "disabled");
}

/// Every flow of the example passes on `platform`, and the results hold what the app did.
fn the_example_flows_pass_on(platform: &str) {
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(&example(), &["test", "--platform", platform, "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("5 passed, 0 failed"), "{}", text(&o));

    let run_dir = only_run(out.path());
    let run: serde_json::Value = serde_json::from_slice(&std::fs::read(run_dir.join("run.json")).unwrap()).unwrap();
    let app = &run["flows"][0]["apps"][0];
    assert_eq!(app["driver"], "rehearse_driver");
    assert_eq!(app["platform"], platform);

    // What the app printed sits beside the step it came during, once.
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    let signed_in = events.lines().filter(|l| l.contains("\"message\":\"signed in\"")).count();
    assert_eq!(signed_in, 5, "one per flow, not echoed from the console too");

    // Offline cut the app's real HTTP off, and online gave it back.
    assert!(events.contains("sync failed: offline"), "the app's request failed while offline");
    assert!(events.contains("\"message\":\"synced\""), "and went through once online");

    // The uncaught error was heard, with its stack, and did not fail the flow.
    let error =
        events.lines().find(|l| l.contains("the Break button was pressed") && l.contains("\"level\":\"error\""));
    assert!(error.is_some_and(|l| l.contains("main.dart")), "the error and its stack: {error:?}");

    // A screenshot of what the app drew, at the screen's size.
    let png = std::fs::read(run_dir.join("01-sign-in/screenshots/home.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert!(width >= 300 && height >= 300, "a whole window, not a sliver: {width}x{height}");
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn a_wrong_selector_names_what_the_real_app_shows() {
    let ws = workspace("timeouts: { step: 2s }\nscreenshots: none\n", &[("typo", "  - tap: { text: Sign inn }\n")]);
    let o = rehearse(ws.path(), &["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("no_match"), "{out}");
    assert!(out.contains("nearest: button \"Sign in\" id=signIn"), "{out}");
    let bundle = only_run(&ws.path().join("rehearse-results")).join("01-typo/failures/001");
    for f in ["step.json", "tree.json", "screen.png"] {
        assert!(bundle.join(f).is_file(), "{f} missing from the bundle");
    }
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn an_uncaught_error_fails_the_step_when_the_workspace_says_so() {
    let steps = format!("{SIGN_IN}  - tap: {{ id: break }}\n");
    let ws = workspace("failOnAppError: true\nscreenshots: none\n", &[("strict", &steps)]);
    let o = rehearse(ws.path(), &["test"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = text(&o);
    assert!(out.contains("app_error"), "{out}");
    assert!(out.contains("the Break button was pressed"), "{out}");
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn started_by_hand_the_app_runs_without_the_driver() {
    // No runner to dial: the driver stays off, and the app runs as usual.
    let mut child = Command::new(build()).env_remove("REHEARSE_URL").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let still_running = child.try_wait().unwrap().is_none();
    child.kill().ok();
    child.wait().ok();
    assert!(still_running, "the app exited on its own");
}
