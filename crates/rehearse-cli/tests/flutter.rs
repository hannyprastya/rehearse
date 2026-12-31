#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `rehearse` driving a real Flutter app: the example in
//! `packages/flutter_driver/example`, built for this desktop with the Dart
//! driver in it. These need Flutter, so they are ignored by `cargo test`;
//! `cargo xtask driver` builds the app and runs them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/flutter_driver/example").canonicalize().unwrap()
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
    let mut c = Command::new(env!("CARGO_BIN_EXE_rehearse"));
    c.args(args).current_dir(dir);
    // The example's flows run on a real iPhone too: a wired one beside a booted simulator would
    // make the choice unclear, and these tests are the simulator's.
    if std::env::var_os("REHEARSE_SIMULATOR").is_none() {
        if let Some(udid) = booted_simulator() {
            c.env("REHEARSE_SIMULATOR", udid);
        }
    }
    c.output().unwrap()
}

/// The first iOS simulator booted, if this is a Mac with one.
fn booted_simulator() -> Option<String> {
    let out = Command::new("xcrun").args(["simctl", "list", "devices", "booted", "--json"]).output().ok()?;
    let booted = rehearse_platform_ios::parse_booted(&String::from_utf8_lossy(&out.stdout));
    booted.into_iter().next().map(|b| b.udid)
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// That each of `n` flows passed, and how many of them ran twice: no test here gives `retries:`, so
/// one does only when its device's connection dropped, as a CI emulator's does now and then (#156).
fn all_passed(o: &Output, n: usize) -> usize {
    let said = text(o);
    let again = said.matches("passed on try 2: flaky").count();
    let flaky = if again > 0 { format!(" ({again} flaky)") } else { String::new() };
    assert!(said.contains(&format!("{n} passed{flaky}, 0 failed")), "{said}");
    if again > 0 {
        eprintln!("note: {again} of {n} flows ran again, the device's connection having dropped:\n{said}");
    }
    again
}

/// A flow's folder in the results: its second try's, when it ran again.
fn last_try(run_dir: &Path, slug: &str) -> PathBuf {
    let second = run_dir.join(format!("{slug}-try2"));
    if second.is_dir() { second } else { run_dir.join(slug) }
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
    let _desktop = desktop();
    let _clipboard = clipboard();
    build();
    the_example_flows_pass_on(platform());
}

#[test]
#[ignore = "needs the example app built for the web, and Chrome or Edge: cargo xtask driver"]
fn web_the_example_flows_pass() {
    let _desktop = desktop();
    let _clipboard = clipboard();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the web flows were not run");
        return;
    }
    assert!(example().join("build/web/index.html").is_file(), "the web build is missing: run `cargo xtask driver`");
    the_example_flows_pass_on("web");
}

#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_the_example_flows_pass() {
    let _clipboard = clipboard();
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

#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_page_built_without_flutter_passes_through_the_outside_driver() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the plain web page's flow was not run");
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/web").canonicalize().unwrap();
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(&dir, &["test", "--platform", "web", "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("5 passed, 0 failed"), "{}", text(&o));
    let run_dir = only_run(out.path());
    let run: serde_json::Value = serde_json::from_slice(&std::fs::read(run_dir.join("run.json")).unwrap()).unwrap();
    assert_eq!(run["flows"][0]["apps"][0]["driver"], "browser", "the outside driver, not one inside the page");
    // What the page itself printed: it signed in, and its request failed offline and went through online.
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    for said in ["signed in", "Offline", "Synced"] {
        assert!(events.contains(&format!("\"message\":\"{said}\"")), "the page said {said}");
    }
    // The settings flow: an option chosen by its words reached the page as a change.
    assert!(events.contains("\"message\":\"language de\""), "the page heard its list change");
}

/// A workspace of one plain page and its flows, each only its steps, for the browser's outside driver.
fn plain_page(html: &str, flows: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rehearse.yaml"), "name: page\nflows: [flows/*.yaml]\n").unwrap();
    for folder in ["site", "flows"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
    }
    std::fs::write(dir.path().join("site/index.html"), html).unwrap();
    for (name, steps) in flows {
        let yaml = format!("name: {name}\napp: {{ web: site, driver: outside }}\nsteps:\n{steps}");
        std::fs::write(dir.path().join("flows").join(format!("{name}.yaml")), yaml).unwrap();
    }
    dir
}

/// The tests of the web run one at a time, each its flows in turn: a CI runner that starts several
/// browsers at once leaves them no time to answer, or to load Flutter's engine (#159).
static BROWSERS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn browser() -> std::sync::MutexGuard<'static, ()> {
    BROWSERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs a plain page's flows, which must all fail; what `rehearse` said of each, by its name.
fn fail_on_the_page(dir: &Path, flows: usize) -> std::collections::BTreeMap<String, String> {
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(dir, &["test", "--platform", "web", "--output", out.path().to_str().unwrap()]);
    let said = text(&o);
    assert_eq!(o.status.code(), Some(1), "{said}");
    assert!(said.contains(&format!("0 passed, {flows} failed")), "{said}");
    // Each flow's part starts with its name and file: `kept  (flows/kept.yaml)`.
    let parts = said.split("  (flows/").skip(1).filter_map(|p| p.split_once(".yaml)"));
    parts.map(|(name, rest)| (name.to_string(), rest.to_string())).collect()
}

#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_page_that_keeps_its_date_is_told_from_a_date_of_the_wrong_form() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the date field's flows were not run");
        return;
    }
    let page = r#"<!doctype html><title>dates</title>
        <label>Fixed <input type="date" data-testid="fixed" value="2026-07-13"></label>
        <script>
          const f = document.querySelector('[data-testid=fixed]');
          f.addEventListener('input', () => { f.value = '2026-07-13'; });
          addEventListener('beforeunload', e => e.preventDefault());
        </script>"#;
    let dir = plain_page(
        page,
        &[
            ("form", "  - setText: { id: fixed, to: 31 December }\n"),
            ("kept", "  - setText: { id: fixed, to: \"2026-12-31\" }\n"),
            (
                "asked",
                "  - tap: { id: fixed }\n  - openLink: /#there\n  - openLink: /?again\n  \
                 - see: { id: fixed }\n    timeout: 1s\n    optional: true\n  - swipe: { direction: up }\n",
            ),
        ],
    );
    let said = fail_on_the_page(dir.path(), 3);
    let (form, kept, asked) = (&said["form"], &said["kept"], &said["asked"]);
    assert!(form.contains("takes its value as `2027-01-31`, and `31 December` is not one"), "{form}");
    assert!(kept.contains("the page put \"2026-07-13\" back"), "{kept}");
    assert!(!kept.contains("is not one"), "the date's form was right: {kept}");
    // A link ends at the browser's question, and steps meant for the page then name it.
    assert!(asked.contains("ok        3 openLink") && asked.contains("warn      4 see"), "{asked}");
    assert!(asked.contains("a dialog of the page is open in front of it"), "{asked}");
    assert!(asked.contains("the page's leave-this-page dialog \"\" is open"), "{asked}");
}

#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_page_that_cannot_be_given_a_file_says_why() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the file field's flows were not run");
        return;
    }
    let page = r#"<!doctype html><title>files</title>
        <label>Upload <input type="file" data-testid="file"></label>
        <button data-testid="nothing">Nothing</button>"#;
    let choose = |id: &str, file: &str| format!("  - chooseFile: {{ id: {id}, file: {file} }}\n");
    let cases = [
        ("several", choose("file", "[a.csv, b.csv]"), "its field takes one file, and the step gives it 2"),
        ("nothing", choose("nothing", "a.csv"), "a tap on it opened no file chooser"),
        ("typed", "  - setText: { id: file, to: a.csv }\n".to_string(), "a file field takes no typing"),
    ];
    let flows: Vec<(&str, &str)> = cases.iter().map(|(name, steps, _)| (*name, steps.as_str())).collect();
    let dir = plain_page(page, &flows);
    for f in ["a.csv", "b.csv"] {
        std::fs::write(dir.path().join(f), "x").unwrap();
    }
    let said = fail_on_the_page(dir.path(), cases.len());
    for (name, _, why) in &cases {
        assert!(said[*name].contains(why), "{name}: {}", said[*name]);
    }
}

/// A button that opens no chooser and a field that takes one file, said as for a page; and the app can
/// still be given a file after either. (`flows/web/03-choose-file.yaml` is what goes well.)
#[test]
#[ignore = "needs the example app built for the web, and Chrome or Edge: cargo xtask driver"]
fn web_a_flutter_app_that_cannot_be_given_a_file_says_why() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the app's file button was not tried");
        return;
    }
    let site = example().join("build/web");
    assert!(site.join("index.html").is_file(), "the web build is missing: run `cargo xtask driver`");
    let steps = "  - chooseFile: { id: sync, file: a.csv }\n    optional: true\n  \
                 - chooseFile: { id: chooseFile, file: [a.csv, b.csv] }\n    optional: true\n  \
                 - chooseFile: { id: chooseFile, file: a.csv }\n  \
                 - see: { id: picked, text: \"Chose a.csv: x\" }\n";
    let dir = plain_page("", &[]);
    let web = site.to_string_lossy().replace('\\', "/");
    let yaml = format!("name: files\napp: {{ web: \"{web}\" }}\nsteps:\n{SIGN_IN}{steps}");
    std::fs::write(dir.path().join("flows/files.yaml"), yaml).unwrap();
    for f in ["a.csv", "b.csv"] {
        std::fs::write(dir.path().join(f), "x").unwrap();
    }
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(dir.path(), &["test", "--platform", "web", "--output", out.path().to_str().unwrap()]);
    let said = text(&o);
    assert_eq!(o.status.code(), Some(0), "{said}");
    for why in ["a tap on it opened no file chooser", "its field takes one file, and the step gives it 2"] {
        assert!(said.contains(why), "{why}: {said}");
    }
}

/// As a person does in Studio, and an agent in its shell: the menu's item is tapped, the file asked for is
/// given, and the flow gets the one step that does both. The item is gone by then, so it is not tapped again.
#[test]
#[ignore = "needs the example app built for the web, and Chrome or Edge: cargo xtask driver"]
fn web_a_sessions_tap_that_opens_a_file_chooser_is_given_the_file_next() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so a session's file chooser was not tried");
        return;
    }
    let site = example().join("build/web");
    assert!(site.join("index.html").is_file(), "the web build is missing: run `cargo xtask driver`");
    let ws = plain_page("", &[]);
    let dir = ws.path();
    std::fs::write(dir.join("a.csv"), "x").unwrap();
    let web = site.to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.join("flows/start.yaml"),
        format!("name: start\napp: {{ web: \"{web}\" }}\nsteps:\n  - wait: 1ms\n"),
    )
    .unwrap();
    let o = rehearse(dir, &["session", "start", "flows/start.yaml", "--platform", "web"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let does = |step: &str| {
        let o = rehearse(dir, &["do", step]);
        assert_eq!(o.status.code(), Some(0), "{step}: {}", text(&o));
        text(&o)
    };
    does("setText: { id: pin, to: \"1234\" }");
    let plain = does("tap: { id: signIn }");
    assert!(!plain.contains("file chooser"), "{plain}");
    does("tap: { id: more }");
    let item = ref_of(&text(&rehearse(dir, &["tree"])), "\"Import\"");
    let tapped = does(&format!("tap: {{ ref: {item} }}"));
    assert!(tapped.contains("it opened a file chooser, which waits for its file"), "{tapped}");
    does("chooseFile: { text: Import, file: a.csv }");
    does("see: { id: picked, text: \"Chose a.csv: x\" }");
    // One that is not wanted is closed by going on, and the app hears so.
    assert!(does("tap: { id: chooseFile }").contains("file chooser"));
    does("see: { id: picked, text: Nothing chosen }");

    let o = rehearse(dir, &["steps", "--out", "flows/recorded.yaml"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let recorded = std::fs::read_to_string(dir.join("flows/recorded.yaml")).unwrap();
    assert!(recorded.contains("chooseFile") && !recorded.contains("ref:"), "{recorded}");
    assert_eq!(recorded.matches("Import").count(), 1, "the tap is the step's own: {recorded}");
    std::fs::remove_file(dir.join("flows/start.yaml")).unwrap();
    let o = rehearse(dir, &["test", "flows/recorded.yaml", "--platform", "web"]);
    assert_eq!(o.status.code(), Some(0), "{}\n{recorded}", text(&o));
}

#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_page_of_each_of_two_apps_goes_to_its_own_link() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the flows with two pages were not run");
        return;
    }
    let dir = plain_page("<!doctype html><title>index</title><h1>Page index</h1>", &[]);
    std::fs::write(dir.path().join("site/one.html"), "<!doctype html><title>one</title><h1>Page one</h1>").unwrap();
    // Equal in all but their names; and apps start in the order of those, so `budi` has the newest page.
    let flow = |name: &str, steps: &str| {
        let app = "{ web: site, driver: outside }";
        let yaml = format!("name: {name}\napps: {{ ani: {app}, budi: {app} }}\nsteps:\n{steps}");
        std::fs::write(dir.path().join("flows").join(format!("{name}.yaml")), yaml).unwrap();
    };
    flow(
        "each",
        "  - { on: ani, openLink: /one.html }\n  - { on: ani, see: { text: Page one } }\n  \
         - { on: budi, see: { text: Page index } }\n  \
         - { on: ani, launch: }\n  - { on: budi, openLink: /one.html }\n  \
         - { on: budi, see: { text: Page one } }\n  - { on: ani, see: { text: Page index } }\n",
    );
    flow("stopped", "  - { on: ani, stop: }\n  - { on: ani, openLink: /one.html }\n");
    let out = tempfile::tempdir().unwrap();
    let said = text(&rehearse(dir.path(), &["test", "--platform", "web", "--output", out.path().to_str().unwrap()]));
    assert!(said.contains("1 passed, 1 failed"), "{said}");
    assert!(said.contains("the app has no page open"), "{said}");
}

/// This machine's theme is one for every app on it: a test that changes it
/// runs alone, and the other desktop tests side by side.
static DESKTOP: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// The simulator's and the iPhone's runs one at a time: each looks for records and runners left
/// over, which the other's would be.
static IOS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn desktop() -> std::sync::RwLockReadGuard<'static, ()> {
    DESKTOP.read().unwrap_or_else(|e| e.into_inner())
}

/// The clipboard is one for this machine, and an Android emulator shares it:
/// the flows that set and paste it (06-device, android/07-device) run one at
/// a time. Taken before [`device`], never after, so the two can't deadlock.
static CLIPBOARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn clipboard() -> std::sync::MutexGuard<'static, ()> {
    CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner())
}

/// A shell line on the attached Android device, as `rehearse` runs it.
fn on_device(line: &str) -> String {
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // The device the run used: `$ANDROID_SERIAL`, else the first attached, as `rehearse` picks.
    let serial = std::env::var("ANDROID_SERIAL")
        .ok()
        .or_else(|| rt.block_on(adb.devices()).ok().and_then(|d| d.into_iter().next()));
    rt.block_on(adb.run(serial.as_deref(), &["shell", line])).unwrap_or_else(|e| e.0)
}

/// Whether the shell may feed test locations: a new emulator says `deny`,
/// another device `default`, or nothing, which is the same.
fn mock_locations() -> &'static str {
    let out = on_device("appops get com.android.shell android:mock_location");
    ["allow", "ignore", "deny"].into_iter().find(|m| out.contains(&format!(": {m}"))).unwrap_or("default")
}

#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_the_systems_own_screens_are_answered() {
    let _clipboard = clipboard();
    let _device = device();
    let apk = example().join("build/app/outputs/flutter-apk/app-release.apk");
    assert!(apk.is_file(), "{} is not built: run `cargo xtask driver` with a device attached", apk.display());
    let mocking = mock_locations();
    // Its screen off, as one left alone is: the first launch wakes it, or its app would draw nothing.
    on_device("input keyevent KEYCODE_SLEEP");
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(
        &example(),
        &["test", "--platform", "android", "flows/android", "--output", out.path().to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    all_passed(&o, 10);

    let run_dir = only_run(out.path());
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    // Two apps on one phone: each brought forward, so no step waited on an app drawing nothing.
    // Only in that flow, the fifth: elsewhere a slow device's screen may well be still moving.
    let two_apps: Vec<&str> = events.lines().filter(|l| l.contains("\"type\":\"stepFinished\",\"flow\":5,")).collect();
    assert!(two_apps.len() >= 6, "the flow's steps: {two_apps:?}");
    let waited: Vec<&&str> = two_apps.iter().filter(|l| l.contains("\"unsettled\":true")).collect();
    assert!(waited.is_empty(), "a step ran on an app that was not in front: {waited:?}");
    // Steps on the app itself: a deep link reached it, and a permission taken away mid-flow held across a launch.
    assert!(events.contains("Opened rehearse-example://orders/42"), "the deep link reached the app");
    assert!(events.matches("\"message\":\"camera: denied\"").count() >= 2, "denied up front, and denied mid-flow");
    // What the person chose on the system's screens reached the app.
    assert!(events.contains("\"message\":\"camera: allowed\""), "the dialog's Allow was tapped");
    assert!(events.contains("\"message\":\"camera: denied\""), "refused up front, the app heard no");
    assert!(events.contains("\"message\":\"request: approved\""), "the device's PIN approved the request");
    // The device's PIN is in no result.
    for f in ["events.jsonl", "run.json", "report.html", "junit.xml"] {
        let body = std::fs::read_to_string(run_dir.join(f)).unwrap();
        assert!(!holds_text(&body, "2580"), "the device's PIN is in {f}");
    }
    // Evidence: the flow's video, and a picture cut to one element.
    let evidence = last_try(&run_dir, "08-a-video-a-picture-of-one-element-and-a-p");
    let video = std::fs::read(evidence.join("video.mp4")).unwrap();
    assert_eq!(&video[4..8], b"ftyp", "an MP4");
    assert!(evidence.join("screenshots/pin-field.png").is_file());
    // The picture of a system step is the device's whole screen.
    let camera = last_try(&run_dir, "01-the-app-asks-for-the-camera-and-the-pers");
    let png = std::fs::read(camera.join("screenshots/dialog.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    // The device is as it was: no screen lock, the network on.
    assert!(on_device("locksettings verify 2>&1").contains("verified successfully"), "the run's PIN was taken off");
    assert_eq!(on_device("cmd connectivity airplane-mode").trim(), "disabled");
    // And as the device steps found it: not dark, the screen its own size, no picture added.
    assert!(on_device("cmd uimode night").contains("Night mode: no"), "dark mode put back");
    assert!(!on_device("wm size").contains("Override"), "the screen size put back");
    assert!(on_device("ls /sdcard/Pictures/Rehearse 2>&1").contains("No such file"), "the picture taken away");
    // The location: the test providers gone, and the shell not left able to make more.
    assert!(!on_device("dumpsys location").contains("[mock]"), "the test providers removed");
    assert_eq!(mock_locations(), mocking, "mock locations as they were");
}

#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_a_web_view_in_split_screen_is_joined_where_it_is() {
    let _device = device();
    let apk = example().join("build/app/outputs/flutter-apk/app-release.apk");
    assert!(apk.is_file(), "{} is not built: run `cargo xtask driver` with a device attached", apk.display());
    if !on_device("dumpsys activity service SystemUIService WMShell help").contains("moveToSideStage") {
        eprintln!("note: this device's shell can't put an app in split screen, so that flow was not run");
        return;
    }
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let serial = std::env::var("ANDROID_SERIAL")
        .ok()
        .or_else(|| rt.block_on(adb.devices()).ok().and_then(|d| d.into_iter().next()))
        .expect("a device");
    // The app goes to split screen's lower half, beside Settings, once it has started.
    on_device("am start -W -n com.android.settings/.Settings");
    let split = "T=$(am stack list | grep 'rehearse_example/' | grep 'visible=true' | head -n 1 \
                 | sed 's/.*taskId=\\([0-9]*\\).*/\\1/'); \
                 dumpsys activity service SystemUIService WMShell splitscreen moveToSideStage $T 1 > /dev/null";
    let json = |s: &str| serde_json::to_string(s).unwrap();
    let flow = format!(
        "name: a web view in split screen\n\
         app:\n  android: {{ apk: {}, package: dev.rehearse.rehearse_example }}\n\
         steps:\n\
         \x20 - run: [{}, -s, {}, shell, {}]\n\
         \x20 - wait: 1s\n\
         \x20 - setText: {{ id: pin, to: \"1234\" }}\n\
         \x20 - tap: {{ id: signIn }}\n\
         \x20 - see: {{ text: Welcome back }}\n\
         \x20 - tap: {{ id: openWeb }}\n\
         \x20 - see: {{ text: Inside the web view }}\n\
         \x20 - tap: {{ text: Press inside, role: button }}\n\
         \x20 - see: {{ id: webSaid, text: \"Web view said: clicked\" }}\n",
        json(&apk.to_string_lossy()),
        json(&adb.program().to_string_lossy()),
        json(&serial),
        json(split),
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("rehearse.yaml"), "flows: [flows/*.yaml]\nscreenshots: all\n").unwrap();
    std::fs::create_dir(dir.path().join("flows")).unwrap();
    std::fs::write(dir.path().join("flows/split.yaml"), flow).unwrap();
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(dir.path(), &["test", "--platform", "android", "--output", out.path().to_str().unwrap()]);
    on_device("input keyevent KEYCODE_HOME");
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    // It was in split screen: the app's last picture, with the page in it, is shorter than the screen.
    let screen: f64 =
        on_device("wm size").rsplit('x').next().and_then(|h| h.trim().parse().ok()).expect("the screen's height");
    let steps = last_try(&only_run(out.path()), "01-a-web-view-in-split-screen").join("steps");
    let last = std::fs::read_dir(&steps).unwrap().map(|e| e.unwrap().path()).max().unwrap();
    let png = std::fs::read(&last).unwrap();
    let height = f64::from(u32::from_be_bytes(png[20..24].try_into().unwrap()));
    assert!(height < screen * 0.75, "{} is {height} pixels high, the screen {screen}", last.display());
}

/// Both iOS runs in one test: they share the simulator, and a run clears the app the other drives.
#[test]
#[ignore = "needs the example built for the simulator, and one booted: cargo xtask driver"]
fn ios_the_example_flows_pass_and_the_simulator_is_put_back() {
    // Its own clipboard, but the Simulator app keeps it and this machine's the same.
    let _clipboard = clipboard();
    let _alone = IOS.lock().unwrap_or_else(|e| e.into_inner());
    let app = example().join("build/ios/iphonesimulator/Runner.app");
    assert!(app.is_dir(), "{} is not built: run `cargo xtask driver` with a simulator booted", app.display());
    the_example_flows_pass_on("ios");

    let out = tempfile::tempdir().unwrap();
    let o = rehearse(&example(), &["test", "--platform", "ios", "flows/ios", "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    // The device's flow, then the system's alert and the web view through the outside driver, then
    // the flow a real iPhone runs too, then links into the app.
    assert!(text(&o).contains("5 passed, 0 failed"), "{}", text(&o));
    let video = std::fs::read(only_run(out.path()).join("01-a-simulator-darkened-and-moved-and-the-a/video.mp4"));
    assert_eq!(&video.unwrap()[4..8], b"ftyp", "an MP4");
    // Nothing is left to put back: the flow itself saw that it started out light.
    let left = std::fs::read_dir(rehearse_process::state_dir())
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.path().extension().is_some_and(|x| x == "simulator"));
    assert!(!left, "no record left");
    // The runner ended with its flows, and xcodebuild with it.
    let runner = std::process::Command::new("pgrep")
        .args(["-f", "xctestrun.*RehearseRunner|RehearseRunner.*xctestrun"])
        .output();
    assert!(!runner.unwrap().status.success(), "no runner left running");
}

/// The first wired iPhone, if this is a Mac with one.
fn wired_iphone() -> Option<String> {
    let file = tempfile::NamedTempFile::new().ok()?;
    Command::new("xcrun")
        .args(["devicectl", "list", "devices", "--quiet", "--json-output"])
        .arg(file.path())
        .output()
        .ok()?;
    let json = std::fs::read_to_string(file.path()).ok()?;
    rehearse_platform_ios::parse_wired(&json).into_iter().next().map(|w| w.udid)
}

/// On a real iPhone: the example's flows, then those of iOS a real iPhone runs, through the
/// outside driver (the system's alert, the web view, dark mode and a place), with its video,
/// and the camera, which only a real iPhone has.
#[test]
#[ignore = "needs a wired iPhone, unlocked, and the example built for it: \
            FLUTTER_XCODE_DEVELOPMENT_TEAM=… flutter build ios --release -t lib/main_rehearse.dart"]
fn iphone_the_example_flows_pass_and_the_outside_driver_with_them() {
    let _alone = IOS.lock().unwrap_or_else(|e| e.into_inner());
    let iphone = wired_iphone().expect("a wired iPhone, paired, with Developer Mode on");
    let app = example().join("build/ios/iphoneos/Runner.app");
    assert!(app.is_dir(), "{} is not built for an iPhone", app.display());
    let out = tempfile::tempdir().unwrap();
    let flows = [
        "flows/01-sign-in.yaml",
        "flows/02-keyboard.yaml",
        "flows/03-gestures.yaml",
        "flows/04-offline.yaml",
        "flows/05-app-error.yaml",
        "flows/06-device.yaml",
        "flows/ios/02-permission-asked.yaml",
        "flows/ios/03-web-view.yaml",
        "flows/ios/04-iphone.yaml",
        "flows/iphone/01-camera.yaml",
    ];
    let o = Command::new(env!("CARGO_BIN_EXE_rehearse"))
        .args(["test", "--platform", "ios", "--output", out.path().to_str().unwrap()])
        .args(flows)
        .current_dir(example())
        .env("REHEARSE_SIMULATOR", &iphone)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("10 passed, 0 failed"), "{}", text(&o));
    let video = std::fs::read(only_run(out.path()).join("09-an-iphone-darkened-and-moved-with-its-vi/video.mp4"));
    assert_eq!(&video.unwrap()[4..8], b"ftyp", "an MP4");
    // The runner ended with its flows, and xcodebuild with it; the recorder too.
    let left = std::process::Command::new("pgrep").args(["-f", "RehearseRunner.*xctestrun|iphone-screen"]).output();
    assert!(!left.unwrap().status.success(), "nothing left running");
}

#[cfg(windows)]
#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn windows_dark_mode_a_video_and_the_systems_file_dialog() {
    let _alone = DESKTOP.write().unwrap_or_else(|e| e.into_inner());
    let theme = || rehearse_process::apps_theme().unwrap();
    let before = theme();
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(
        &example(),
        &["test", "--platform", "windows", "flows/windows", "--output", out.path().to_str().unwrap()],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("2 passed, 0 failed"), "{}", text(&o));
    // The app heard the theme change (the flow saw it say Dark, then Light), and it was put back.
    assert_eq!(theme(), before, "the theme as it was");
    assert!(!rehearse_process::state_dir().join("this-machine.theme").exists(), "no record left");
    // A video of the window, for the whole flow.
    let run_dir = only_run(out.path());
    let video = std::fs::read(run_dir.join("01-dark-mode-and-a-video-of-the-window/video.mp4")).unwrap();
    assert_eq!(&video[4..8], b"ftyp", "an MP4");
    assert!(video.len() > 20_000, "frames in it: {} bytes", video.len());
    // The system's file dialog, answered by `system:` steps: its picture is the dialog over the app.
    let dialog = std::fs::read(run_dir.join("02-a-file-chosen-in-the-system-s-dialog/screenshots/dialog.png")).unwrap();
    assert_eq!(&dialog[..8], b"\x89PNG\r\n\x1a\n");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs the example app built with Flutter, and this Mac unlocked: cargo xtask driver"]
fn macos_dark_mode_and_a_video() {
    let _alone = DESKTOP.write().unwrap_or_else(|e| e.into_inner());
    let theme = || rehearse_process::apps_theme().unwrap();
    let before = theme();
    let out = tempfile::tempdir().unwrap();
    let o =
        rehearse(&example(), &["test", "--platform", "macos", "flows/macos", "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "{}", text(&o));
    // The app heard the appearance change (the flow saw it say Dark, then Light), and it was put back.
    assert_eq!(theme(), before, "the appearance as it was");
    assert!(!rehearse_process::state_dir().join("this-machine.theme").exists(), "no record left");
    // A video of the window, for the whole flow.
    let run_dir = only_run(out.path());
    let video = std::fs::read(run_dir.join("01-dark-mode-and-a-video-of-the-window/video.mp4")).unwrap();
    assert_eq!(&video[4..8], b"ftyp", "an MP4");
    assert!(video.len() > 20_000, "frames in it: {} bytes", video.len());
}

/// Every flow of the example passes on `platform`, and the results hold what the app did.
fn the_example_flows_pass_on(platform: &str) {
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(&example(), &["test", "--platform", platform, "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let again = all_passed(&o, 6);

    let run_dir = only_run(out.path());
    let run: serde_json::Value = serde_json::from_slice(&std::fs::read(run_dir.join("run.json")).unwrap()).unwrap();
    let app = &run["flows"][0]["apps"][0];
    assert_eq!(app["driver"], "rehearse_driver");
    assert_eq!(app["platform"], platform);

    // What the app printed sits beside the step it came during, once.
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    let signed_in = events.lines().filter(|l| l.contains("\"message\":\"signed in\"")).count();
    assert!((6..=6 + again).contains(&signed_in), "one per try, not echoed from the console too: {signed_in}");

    // Offline cut the app's real HTTP off, and online gave it back.
    assert!(events.contains("sync failed: offline"), "the app's request failed while offline");
    assert!(events.contains("\"message\":\"synced\""), "and went through once online");

    // The uncaught error was heard, with its stack, and did not fail the flow.
    let error =
        events.lines().find(|l| l.contains("the Break button was pressed") && l.contains("\"level\":\"error\""));
    assert!(error.is_some_and(|l| l.contains("main.dart")), "the error and its stack: {error:?}");

    // A screenshot of what the app drew, at the screen's size.
    let png = std::fs::read(last_try(&run_dir, "01-sign-in").join("screenshots/home.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap());
    assert!(width >= 300 && height >= 300, "a whole window, not a sliver: {width}x{height}");
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn a_wrong_selector_names_what_the_real_app_shows() {
    let _desktop = desktop();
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
    let _desktop = desktop();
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
    let _desktop = desktop();
    // No runner to dial: the driver stays off, and the app runs as usual.
    let mut child = Command::new(build()).env_remove("REHEARSE_URL").spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let still_running = child.try_wait().unwrap().is_none();
    child.kill().ok();
    child.wait().ok();
    assert!(still_running, "the app exited on its own");
}

/// The ref the tree gives the element whose line holds `marker`.
fn ref_of(tree: &str, marker: &str) -> String {
    let line = tree.lines().find(|l| l.contains(marker)).unwrap_or_else(|| panic!("no `{marker}` in:\n{tree}"));
    line.split_whitespace().next().unwrap().to_string()
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn a_session_from_the_shell_explores_the_real_app_and_its_flow_replays() {
    let _desktop = desktop();
    let ws = workspace("screenshots: failures\n", &[("start", "  - wait: 1ms\n")]);
    let dir = ws.path();
    let o = rehearse(dir, &["session", "start", "flows/start.yaml"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("started on"), "{}", text(&o));

    let tree = text(&rehearse(dir, &["tree"]));
    let pin = ref_of(&tree, "id=pin");
    let sign_in = ref_of(&tree, "id=signIn");
    let o = rehearse(dir, &["setText", &pin, "1234"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains(&format!("~ {pin} textField")), "a changed element is marked: {}", text(&o));
    let o = rehearse(dir, &["tap", &sign_in]);
    assert!(text(&o).contains("Welcome back"), "{}", text(&o));
    let o = rehearse(dir, &["do", "see: { text: Nobody here }", "--json"]);
    assert_eq!(o.status.code(), Some(1), "a failed step exits 1: {}", text(&o));
    let report: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(report["failure"]["code"], "no_match");
    let o = rehearse(dir, &["screenshot", "--out", "shot.png"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert_eq!(&std::fs::read(dir.join("shot.png")).unwrap()[..4], b"\x89PNG");

    let o = rehearse(dir, &["steps", "--out", "flows/recorded.yaml"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let recorded = std::fs::read_to_string(dir.join("flows/recorded.yaml")).unwrap();
    assert!(
        recorded.contains("id: pin") && recorded.contains("id: signIn") && !recorded.contains("ref:"),
        "{recorded}"
    );

    // The recorded flow, from a fresh start; the session is stopped first, and says so.
    let o = rehearse(dir, &["test", "flows/recorded.yaml"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("first, so the flows start fresh"), "{}", text(&o));
    assert!(text(&rehearse(dir, &["session", "list"])).contains("No session is running"));
}

/// A client speaking MCP to `rehearse mcp`, a line each way.
struct Mcp {
    child: std::process::Child,
    out: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    next: u64,
}

impl Mcp {
    fn start(dir: &Path) -> Mcp {
        use std::io::BufRead;
        let mut child = Command::new(env!("CARGO_BIN_EXE_rehearse"))
            .arg("mcp")
            .current_dir(dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        Mcp { child, out, next: 0 }
    }
    fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        use std::io::Write;
        self.next += 1;
        let msg = serde_json::json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params });
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        let line = self.out.next().unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn tool(&mut self, name: &str, args: serde_json::Value) -> (bool, String, serde_json::Value) {
        let v = self.request("tools/call", serde_json::json!({ "name": name, "arguments": args }));
        let r = v["result"].clone();
        let text = r["content"][0]["text"].as_str().unwrap_or_default().to_string();
        (r["isError"].as_bool().unwrap_or(false), text, r)
    }
}

#[test]
#[ignore = "needs the example app built with Flutter: cargo xtask driver"]
fn an_agent_over_mcp_explores_the_real_app_and_its_flow_replays() {
    let _desktop = desktop();
    let ws = workspace("screenshots: failures\n", &[("start", "  - wait: 1ms\n")]);
    let mut c = Mcp::start(ws.path());
    let init = c.request("initialize", serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }));
    assert_eq!(init["result"]["serverInfo"]["name"], "rehearse");

    let (err, started, _) = c.tool("start_app", serde_json::json!({ "flow": "flows/start.yaml" }));
    assert!(!err, "{started}");
    let pin = ref_of(&started, "id=pin");
    let (err, out, _) =
        c.tool("step", serde_json::json!({ "step": format!("setText: {{ ref: {pin}, to: \"1234\" }}") }));
    assert!(!err, "{out}");
    let (err, out, _) = c.tool("step", serde_json::json!({ "step": "tap: { id: signIn }" }));
    assert!(!err && out.contains("Welcome back"), "{out}");
    let (_, _, shot) = c.tool("screenshot", serde_json::json!({}));
    assert_eq!(shot["content"][0]["type"], "image", "{shot}");
    let (err, flow, _) = c.tool("steps_so_far", serde_json::json!({}));
    assert!(!err && flow.contains("id: pin"), "{flow}");
    std::fs::write(ws.path().join("flows/recorded.yaml"), &flow).unwrap();
    let (err, out, _) = c.tool("run_flow", serde_json::json!({ "path": "flows/recorded.yaml" }));
    assert!(!err && out.contains("1 passed, 0 failed"), "{out}");

    drop(c.child.stdin.take());
    let status = c.child.wait().unwrap();
    assert!(status.success(), "the server ends when its input does");
}

/// The PIN is set and the screen open, and it locks again before the app starts: a phone left alone while
/// the flow's `setup:` ran, or a person's lock screen that comes up long after they do.
#[test]
#[ignore = "needs the example's APK and an Android device or emulator: cargo xtask driver"]
fn android_a_screen_that_locks_before_the_app_starts_is_opened_with_the_flows_pin() {
    let _device = device();
    let apk = example().join("build/app/outputs/flutter-apk/app-release.apk");
    assert!(apk.is_file(), "{} is not built: run `cargo xtask driver` with a device attached", apk.display());
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let dir = tempfile::tempdir().unwrap();
    // JSON is YAML too.
    let flow = serde_json::json!({
        "name": "locked",
        "devices": { "phone": { "pin": "2580" } },
        "app": {
            "android": { "apk": apk, "package": "dev.rehearse.rehearse_example" },
            "device": "phone",
            "driver": "outside",
        },
        "setup": [{ "run": [adb.program(), "shell", "input keyevent KEYCODE_SLEEP"] }],
        "steps": [{ "see": { "id": "pin" } }],
    });
    std::fs::write(dir.path().join("rehearse.yaml"), "name: locked\nflows: [flows/*.yaml]\n").unwrap();
    std::fs::create_dir(dir.path().join("flows")).unwrap();
    std::fs::write(dir.path().join("flows/locked.yaml"), flow.to_string()).unwrap();
    let out = dir.path().join("out");
    let o = rehearse(dir.path(), &["test", "--platform", "android", "--output", out.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    // The lock the run set is taken off again.
    assert!(on_device("locksettings verify").contains("verified successfully"));
}

#[test]
#[ignore = "needs the example's APK and two Android devices or emulators: cargo xtask driver"]
fn android_two_people_on_two_phones() {
    let _device = device();
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let serials = rt.block_on(adb.devices()).unwrap_or_default();
    let [first, second, ..] = serials.as_slice() else {
        eprintln!("note: one Android device attached, so the flow on two phones was not run");
        return;
    };
    let out = tempfile::tempdir().unwrap();
    let (cashier, manager) = (format!("cashier={first}"), format!("manager={second}"));
    let output = out.path().to_str().unwrap();
    let o = rehearse(
        &example(),
        &["test", "flows/two-devices", "--device", &cashier, "--device", &manager, "--output", output],
    );
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed, 0 failed"), "{}", text(&o));
    // Without saying which phone is which, the run asks and starts nothing.
    let o = rehearse(&example(), &["test", "flows/two-devices", "--output", output]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("could be any of"), "{}", text(&o));
}

#[test]
#[ignore = "needs the example's APK and two Android devices or emulators: cargo xtask driver"]
fn android_a_suite_split_across_two_phones() {
    let _clipboard = clipboard();
    let _device = device();
    let adb = rehearse_platform_android::Adb::find().expect("adb");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    if rt.block_on(adb.devices()).unwrap_or_default().len() < 2 {
        eprintln!("note: one Android device attached, so the suite was not split");
        return;
    }
    let out = tempfile::tempdir().unwrap();
    let output = out.path().to_str().unwrap();
    let o = rehearse(&example(), &["test", "--shards", "2", "flows/android", "--output", output]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let run_dir = only_run(out.path());
    let mut flows = 0;
    for shard in ["shard-1", "shard-2"] {
        let run: serde_json::Value =
            serde_json::from_slice(&std::fs::read(run_dir.join(shard).join("run.json")).unwrap()).unwrap();
        let n = run["flows"].as_array().unwrap().len();
        assert!(n > 0, "{shard} ran flows");
        flows += n;
    }
    assert_eq!(flows, 9, "every flow once, between the two");
}

/// Whether `body` holds `secret` as text: not as part of a longer number, nor
/// as a JSON number or a time (`"durationMs":2580`, `2580ms`), which a step's
/// duration can happen to be.
fn holds_text(body: &str, secret: &str) -> bool {
    body.match_indices(secret).any(|(i, _)| {
        let before = &body[..i];
        let after = &body[i + secret.len()..];
        let digit = |c: char| c.is_ascii_digit();
        // A point counts only between digits: one after the secret can end a sentence.
        let longer = before.ends_with(digit)
            || after.starts_with(digit)
            || before.strip_suffix('.').is_some_and(|b| b.ends_with(digit))
            || after.strip_prefix('.').is_some_and(|a| a.starts_with(digit));
        let time =
            after.trim_start().strip_prefix("ms").is_some_and(|a| !a.starts_with(|c: char| c.is_ascii_alphanumeric()));
        !(longer || time || before.trim_end().ends_with("\":"))
    })
}

#[test]
fn a_secret_is_found_as_text_and_not_as_a_duration() {
    assert!(holds_text("{\"message\":\"typed 2580\"}", "2580"));
    assert!(holds_text("value=\"2580\"", "2580"));
    assert!(holds_text("typed 2580. Then Enter", "2580"), "at a sentence's end");
    assert!(!holds_text("took 1.2580s, or 2580.5", "2580"));
    assert!(!holds_text("{\"durationMs\":2580,\"x\":1}", "2580"));
    assert!(!holds_text("took 2580ms", "2580"));
    assert!(!holds_text("took 2580 ms", "2580"));
    assert!(!holds_text("{\n  \"durationMs\": 2580\n}", "2580"), "run.json has a space after the colon");
    assert!(!holds_text("125801", "2580"));
}

#[test]
#[ignore = "needs the example app built for the web, and Chrome or Edge: cargo xtask driver"]
fn web_a_platform_views_page_is_read_tapped_and_drawn() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the web's platform view was not tried");
        return;
    }
    assert!(example().join("build/web/index.html").is_file(), "the web build is missing: run `cargo xtask driver`");
    let out = tempfile::tempdir().unwrap();
    let o = rehearse(&example(), &["test", "--platform", "web", "flows/web", "--output", out.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let run_dir = only_run(out.path());
    // The button inside was the page's own, found through the browser: its `id` is the element's.
    let events = std::fs::read_to_string(run_dir.join("events.jsonl")).unwrap();
    assert!(events.contains(r#"button \"Press inside\" id=inside"#), "the page's button, joined under the view");
    // The step's picture shows the view's page (white), where Flutter drew nothing, inside the app's
    // own bar, which the example draws dark in either theme (a runner's is light, a Mac's often dark).
    let png = std::fs::read(run_dir.join("01-a-button-inside-a-platform-view-pressed/steps/005.png")).unwrap();
    let p = rehearse_core::picture::Picture::from_png(&png).unwrap();
    let at = |x: u32, y: u32| p.rgba[((y * p.width + x) * 4) as usize];
    assert!(at(p.width / 2, p.height * 3 / 4) > 200, "the view's page is in the picture");
    assert!(at(p.width / 2, 2) < 100, "and the app's own bar around it");
}

/// A video guide's pictures of a page are drawn finer than its screen, and what a step touches is
/// where the storyboard says, in their own pixels: on a page that is scrolled too.
#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_video_guides_pictures_are_finer_and_its_marks_fit_them() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the page's guide was not made");
        return;
    }
    let page = r#"<!doctype html><title>far down</title><body style="margin:0;height:4000px">
        <button data-testid="go" aria-label="Go" style="position:absolute;left:120px;top:2600px;width:200px;height:60px;border:0;background:#f00"></button>"#;
    let dir = plain_page(page, &[("go", "  - tap: { id: go }\n    say: Press it.\n")]);
    let yaml = "name: page\nflows: [flows/*.yaml]\nguide: { size: 720p, titleCard: false, endCard: false, pace: 1 }\n";
    std::fs::write(dir.path().join("rehearse.yaml"), yaml).unwrap();
    let o = rehearse(dir.path(), &["guide", "--platform", "web", "--format", "video", "--locale", "en"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let guide = dir.path().join("guides/go/en");
    let board: serde_json::Value =
        serde_json::from_slice(&std::fs::read(guide.join("storyboard.json")).unwrap()).unwrap();
    let step = &board["steps"][0];
    let n = |v: &serde_json::Value| v.as_f64().unwrap();
    let (rect, wide) = (&step["rect"], n(&step["size"][0]));
    let finer = n(&rect["width"]) / 200.0;
    assert!(finer > 1.4, "drawn finer than the screen: {step}");
    let mut png = png::Decoder::new(std::io::Cursor::new(std::fs::read(guide.join("01.png")).unwrap()));
    png.set_transformations(png::Transformations::normalize_to_color8());
    let mut png = png.read_info().unwrap();
    let mut pixels = vec![0; png.output_buffer_size().unwrap()];
    let shape = png.next_frame(&mut pixels).unwrap();
    assert_eq!(f64::from(shape.width), wide);
    let at = |x: f64, y: f64| {
        let i = y as usize * shape.line_size + x as usize * shape.color_type.samples();
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let (x, y, w, h) = (n(&rect["x"]), n(&rect["y"]), n(&rect["width"]), n(&rect["height"]));
    for (dx, dy, red) in
        [(0.5, 0.5, true), (0.02, 0.05, true), (0.98, 0.95, true), (-0.02, 0.5, false), (0.5, 1.08, false)]
    {
        let seen = at(x + w * dx, y + h * dy);
        assert_eq!(seen == [255, 0, 0], red, "{dx} {dy}: {seen:?}, {rect}");
    }
}

/// A page's `confirm()` holds it still: no picture can be taken of it, so the last one stands for it,
/// what the guide blurs covered in it still, though all there is to read then is the dialog.
#[test]
#[ignore = "needs Chrome or Edge: cargo xtask driver"]
fn web_a_guides_blur_stays_while_the_page_has_a_dialog_open() {
    let _desktop = desktop();
    let _browser = browser();
    if rehearse_platform_desktop::web::find_browser().is_none() {
        eprintln!("note: no Chrome, Edge or Chromium here, so the page's guide was not made");
        return;
    }
    let page = r#"<!doctype html><title>asks</title><body style="margin:0">
        <div data-testid="name" style="position:absolute;left:40px;top:40px;width:300px;height:60px;background:#f00">Ada</div>
        <button data-testid="ask" aria-label="Ask" style="position:absolute;left:40px;top:200px;width:200px;height:60px"
          onclick="confirm('Sure?')"></button>"#;
    let steps = "  - tap: { id: ask }\n    say: Ask.\n  - tap: { id: dialog.ok }\n    say: Say yes.\n";
    let dir = plain_page(page, &[("ask", steps)]);
    let yaml = "name: page\nflows: [flows/*.yaml]\nguide: { size: 720p, titleCard: false, endCard: false, pace: 1, blur: [{ id: name }] }\n";
    std::fs::write(dir.path().join("rehearse.yaml"), yaml).unwrap();
    let o = rehearse(dir.path(), &["guide", "--platform", "web", "--format", "video", "--locale", "en"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let guide = dir.path().join("guides/ask/en");
    let first = rehearse_core::picture::Picture::from_png(&std::fs::read(guide.join("01.png")).unwrap()).unwrap();
    for name in ["01.png", "01-after.png", "02.png", "02-after.png"] {
        let png = std::fs::read(guide.join(name)).unwrap_or_else(|e| panic!("{name}: {e}: {}", text(&o)));
        let p = rehearse_core::picture::Picture::from_png(&png).unwrap();
        assert_eq!(p.width, first.width, "{name} is as fine as the others");
        let red = p.rgba.chunks(4).filter(|p| p[..3] == [255, 0, 0]).count();
        assert_eq!(red, 0, "{name}: nothing of the name's box as it was");
    }
}
