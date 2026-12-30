//! The repo's own chores. `cargo xtask check` is what CI runs, so passing
//! it at a desk means passing in CI.

use std::collections::BTreeMap;
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// Which of our crates each crate may depend on (normal dependencies; tests
/// may use more). The rule: clients know the core; the core knows the
/// contracts; adapters know the contracts; nothing knows an adapter but the
/// binary that hands adapters to the core.
const ALLOWED: &[(&str, &[&str])] = &[
    ("rehearse-protocol", &[]),
    ("rehearse-flow", &[]),
    ("rehearse-process", &[]),
    ("rehearse-ports", &["rehearse-protocol", "rehearse-flow"]),
    ("rehearse-core", &["rehearse-protocol", "rehearse-flow", "rehearse-ports", "rehearse-process"]),
    ("rehearse-remote", &["rehearse-protocol", "rehearse-ports"]),
    (
        "rehearse-platform-desktop",
        &["rehearse-protocol", "rehearse-flow", "rehearse-ports", "rehearse-process", "rehearse-video"],
    ),
    ("rehearse-platform-android", &["rehearse-protocol", "rehearse-flow", "rehearse-ports", "rehearse-process"]),
    ("rehearse-platform-ios", &["rehearse-protocol", "rehearse-flow", "rehearse-ports", "rehearse-process"]),
    ("rehearse-results", &["rehearse-protocol", "rehearse-ports"]),
    ("rehearse-fake-app", &["rehearse-protocol", "rehearse-ports"]),
    ("rehearse-video", &["rehearse-process"]),
    ("rehearse-voice", &[]),
    // An example app with no Rehearse inside: it may depend on none of it.
    ("plain-windows", &[]),
    ("rehearse-host", &["rehearse-core", "rehearse-flow", "rehearse-ports", "rehearse-process", "rehearse-protocol"]),
    ("rehearse-mcp", &["rehearse-core", "rehearse-flow", "rehearse-ports", "rehearse-protocol"]),
    (
        "rehearse-cli",
        &[
            "rehearse-core",
            "rehearse-protocol",
            "rehearse-process",
            "rehearse-flow",
            "rehearse-ports",
            "rehearse-remote",
            "rehearse-platform-desktop",
            "rehearse-platform-android",
            "rehearse-platform-ios",
            "rehearse-results",
            "rehearse-host",
            "rehearse-mcp",
            "rehearse-video",
            "rehearse-voice",
        ],
    ),
    ("xtask", &[]),
];

fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".into())
}

fn run(what: &str, args: &[&str]) -> Result<()> {
    println!("==> {what}");
    let status =
        Command::new(cargo()).args(args).status().with_context(|| format!("running cargo {}", args.join(" ")))?;
    if !status.success() {
        bail!("{what} failed");
    }
    Ok(())
}

/// Every one of our crates' normal dependencies on another of ours, checked against [`ALLOWED`].
fn dependency_rule() -> Result<()> {
    println!("==> the dependency rule");
    let out = Command::new(cargo()).args(["metadata", "--format-version", "1", "--no-deps"]).output()?;
    if !out.status.success() {
        bail!("cargo metadata failed");
    }
    let meta: Value = serde_json::from_slice(&out.stdout)?;
    let allowed: BTreeMap<&str, &[&str]> = ALLOWED.iter().copied().collect();
    let mut broken = Vec::new();
    for p in meta["packages"].as_array().context("no packages")? {
        let name = p["name"].as_str().unwrap_or_default();
        let Some(may) = allowed.get(name) else {
            broken.push(format!("{name} is not in xtask's ALLOWED table: say what it may depend on"));
            continue;
        };
        for d in p["dependencies"].as_array().into_iter().flatten() {
            let dep = d["name"].as_str().unwrap_or_default();
            let normal = d["kind"].is_null();
            if normal && dep.starts_with("rehearse-") && !may.contains(&dep) {
                broken.push(format!("{name} depends on {dep}, which the architecture does not allow"));
            }
        }
    }
    if !broken.is_empty() {
        for b in &broken {
            eprintln!("  {b}");
        }
        bail!("the dependency rule is broken");
    }
    Ok(())
}

/// The repo's root: xtask lives one folder down.
fn root() -> std::path::PathBuf {
    let here = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.parent().map(std::path::Path::to_path_buf).unwrap_or(here)
}

/// Runs Flutter's `flutter` or `dart`, found on the PATH (on Windows, as
/// the `.bat` files Flutter ships), in `dir` (from the root).
fn flutter(what: &str, tool: &str, dir: &str, args: &[&str]) -> Result<()> {
    println!("==> {what}");
    let program = if cfg!(windows) { format!("{tool}.bat") } else { tool.to_string() };
    let status = Command::new(&program)
        .args(args)
        .current_dir(root().join(dir))
        .status()
        .with_context(|| format!("running {program}: is Flutter installed, with its bin folder on the PATH?"))?;
    if !status.success() {
        bail!("{what} failed");
    }
    Ok(())
}

/// This machine's desktop, as `flutter build` names it.
fn desktop() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        _ => "linux",
    }
}

/// The Dart driver: its analysis and unit tests, then the example app built
/// for this desktop with the driver in it, and Rehearse's flows run on it.
fn driver() -> Result<()> {
    const PACKAGE: &str = "packages/flutter_driver";
    const EXAMPLE: &str = "packages/flutter_driver/example";
    // On a fresh clone (CI, a new machine) nothing is fetched yet.
    flutter("the driver's packages", "flutter", PACKAGE, &["pub", "get"])?;
    flutter("the example's packages", "flutter", EXAMPLE, &["pub", "get"])?;
    flutter("the driver's formatting", "dart", PACKAGE, &["format", "--set-exit-if-changed", "--output=none", "."])?;
    flutter("the driver's analysis", "flutter", PACKAGE, &["analyze"])?;
    flutter("the driver's unit tests", "flutter", PACKAGE, &["test"])?;
    flutter("the example's analysis", "flutter", EXAMPLE, &["analyze"])?;
    let build = ["build", desktop(), "-t", "lib/main_rehearse.dart"];
    flutter("the example, built with the driver", "flutter", EXAMPLE, &build)?;
    flutter(
        "the example, built for the web with the driver",
        "flutter",
        EXAMPLE,
        // The engine from the build itself: from Google's CDN, each launch would wait on the internet.
        &["build", "web", "--no-web-resources-cdn", "-t", "lib/main_rehearse.dart"],
    )?;
    let browser = ["test", "-p", "rehearse-platform-desktop", "--lib", "--", "--ignored", "browser_"];
    run("the browser's driver, on a page of its own", &browser)?;
    let android = android_device();
    let mut tests = vec!["test", "-p", "rehearse-cli", "--test", "flutter", "--", "--ignored"];
    if android {
        // The same app under another package, for the flow with two apps on one phone.
        let second = [
            "build",
            "apk",
            "--release",
            "-t",
            "lib/main_rehearse.dart",
            "--android-project-arg=appId=dev.rehearse.rehearse_example.second",
        ];
        flutter("the example's second APK, under another package", "flutter", EXAMPLE, &second)?;
        let apks = root().join(EXAMPLE).join("build/app/outputs/flutter-apk");
        std::fs::copy(apks.join("app-release.apk"), apks.join("app-second.apk"))?;
        let apk = ["build", "apk", "--release", "-t", "lib/main_rehearse.dart"];
        flutter("the example's APK, built with the driver", "flutter", EXAMPLE, &apk)?;
    } else {
        tests.extend(["--skip", "android"]);
    }
    let simulator = simulator_booted();
    if simulator {
        let app = ["build", "ios", "--simulator", "--debug", "-t", "lib/main_rehearse.dart"];
        flutter("the example, built for the iOS simulator with the driver", "flutter", EXAMPLE, &app)?;
    } else {
        tests.extend(["--skip", "ios"]);
    }
    // A wired iPhone is a person's, never a runner's: its test runs when named,
    // `cargo test -p rehearse-cli --test flutter -- --ignored iphone`.
    tests.extend(["--skip", "iphone"]);
    run("the example's flows, end to end", &tests)?;
    if !android {
        println!("note: no Android device or emulator is attached, so the Android flows were not run");
    }
    if cfg!(target_os = "macos") && !simulator {
        println!("note: no iOS simulator is booted, so the iOS flows were not run");
    }
    Ok(())
}

/// The example products: their servers and apps built, and their flows run
/// with the built `rehearse`: the shop on this desktop, the team on an
/// attached Android device (skipped, and said, when there is none).
fn examples() -> Result<()> {
    run("rehearse", &["build", "-p", "rehearse-cli", "--quiet"])?;
    for s in ["examples/shop/server", "examples/team/server"] {
        let out = format!("build/server{}", std::env::consts::EXE_SUFFIX);
        std::fs::create_dir_all(root().join(s).join("build"))?;
        flutter(&format!("{s}, built"), "dart", s, &["compile", "exe", "bin/server.dart", "-o", &out])?;
    }
    const TILL: &str = "examples/shop/till";
    flutter("the till's packages", "flutter", TILL, &["pub", "get"])?;
    flutter("the till's analysis", "flutter", TILL, &["analyze"])?;
    flutter("the till, built with the driver", "flutter", TILL, &["build", desktop(), "-t", "lib/main_rehearse.dart"])?;
    rehearse_in("examples/shop", &["test", "--platform", desktop()])?;
    // A page built without Flutter, through the browser's outside driver: it needs only Chrome or Edge.
    rehearse_in("examples/web", &["test", "--platform", "web"])?;
    // Apps with nothing of Rehearse inside, through the platform's outside driver.
    if cfg!(windows) {
        run("the plain Win32 app, built", &["build", "-p", "plain-windows", "--quiet"])?;
        rehearse_in("examples/plain", &["test", "--platform", "windows"])?;
    }
    if cfg!(target_os = "macos") {
        plain_macos()?;
        rehearse_in("examples/plain", &["test", "--platform", "macos"])?;
    }
    if simulator_booted() {
        plain_ios()?;
        rehearse_in("examples/plain", &["test", "--platform", "ios"])?;
    } else if cfg!(target_os = "macos") {
        println!("note: no iOS simulator is booted, so the plain SwiftUI app's flow was not run");
    }

    if !android_device() {
        println!(
            "note: no Android device or emulator is attached, so the team's and the plain Android app's flows were not run"
        );
        return Ok(());
    }
    const TEAM: &str = "examples/team/app";
    flutter("the team apps' packages", "flutter", TEAM, &["pub", "get"])?;
    flutter("the team apps' analysis", "flutter", TEAM, &["analyze"])?;
    let apks = root().join(TEAM).join("build/app/outputs/flutter-apk");
    for (who, label) in [("staff", "Staff"), ("manager", "Manager")] {
        let entry = format!("lib/{who}_rehearse.dart");
        let id = format!("--android-project-arg=appId=dev.rehearse.examples.team.{who}");
        let label = format!("--android-project-arg=appLabel={label}");
        let build = ["build", "apk", "--release", "-t", entry.as_str(), id.as_str(), label.as_str()];
        flutter(&format!("the {who} app, built with the driver"), "flutter", TEAM, &build)?;
        std::fs::copy(apks.join("app-release.apk"), apks.join(format!("app-{who}.apk")))?;
    }
    plain_android()?;
    rehearse_in("examples/plain", &["test", "--platform", "android"])?;
    rehearse_in("examples/team", &["test", "--platform", "android"])
}

/// The plain Android app's APK.
fn plain_android() -> Result<()> {
    gradle("the plain Android app, built", "examples/plain/android", "assembleDebug")
}

/// Studio's page, checked, tested and built from `studio/` into `studio/dist`,
/// which is committed and goes into the binary: building Rehearse needs no Node.
fn studio() -> Result<()> {
    let pnpm = if cfg!(windows) { "pnpm.cmd" } else { "pnpm" };
    for (what, args) in [
        ("Studio's packages", &["install", "--frozen-lockfile"][..]),
        ("Studio's types", &["typecheck"]),
        ("Studio's tests", &["test"]),
        ("Studio's page, built", &["build"]),
    ] {
        println!("==> {what}");
        let status = Command::new(pnpm)
            .args(args)
            .current_dir(root().join("studio"))
            .status()
            .with_context(|| format!("running {pnpm}: is Node installed, with pnpm?"))?;
        if !status.success() {
            bail!("{what} failed");
        }
    }
    Ok(())
}

/// The helper Rehearse carries for Android devices, built again from its
/// source (`crates/rehearse-platform-android/helper`) into the `helper.apk`
/// beside it, which is committed: building Rehearse needs no Java.
fn helper() -> Result<()> {
    const DIR: &str = "crates/rehearse-platform-android/helper";
    gradle("the Android helper, built", DIR, "assembleRelease")?;
    let built = root().join(DIR).join("build/outputs/apk/release/helper-release.apk");
    let kept = root().join("crates/rehearse-platform-android/helper.apk");
    std::fs::copy(&built, &kept).with_context(|| format!("copying {}", built.display()))?;
    println!("{} ({} bytes): commit it", kept.display(), std::fs::metadata(&kept)?.len());
    Ok(())
}

/// A Gradle task in a project with its own wrapper, with the JDK and SDK
/// Flutter uses when the environment names none.
fn gradle(what: &str, dir: &str, task: &str) -> Result<()> {
    println!("==> {what}");
    let dir = root().join(dir);
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(dir.join("gradlew.bat")).args([task, "-q"]);
        c
    } else {
        let mut c = Command::new("./gradlew");
        c.args([task, "-q"]);
        c
    };
    cmd.current_dir(&dir);
    if std::env::var_os("JAVA_HOME").is_none() {
        let tool = if cfg!(windows) { "flutter.bat" } else { "flutter" };
        if let Ok(out) = Command::new(tool).args(["config", "--list"]).output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(jdk) = text.lines().find_map(|l| l.trim().strip_prefix("jdk-dir:")) {
                cmd.env("JAVA_HOME", jdk.trim());
            }
        }
    }
    if std::env::var_os("ANDROID_HOME").is_none() {
        if let Some(sdk) =
            std::env::var_os("LOCALAPPDATA").map(|l| std::path::PathBuf::from(l).join("Android").join("Sdk"))
        {
            cmd.env("ANDROID_HOME", sdk);
        }
    }
    let status = cmd.status().with_context(|| format!("running Gradle in {}", dir.display()))?;
    if !status.success() {
        bail!("{what} failed");
    }
    Ok(())
}

/// The built `rehearse`, run in a folder of the repo.
fn rehearse_in(dir: &str, args: &[&str]) -> Result<()> {
    println!("==> rehearse {} in {dir}", args.join(" "));
    let exe = root().join("target").join("debug").join(format!("rehearse{}", std::env::consts::EXE_SUFFIX));
    let status = Command::new(exe).args(args).current_dir(root().join(dir)).status()?;
    if !status.success() {
        bail!("the flows in {dir} failed");
    }
    Ok(())
}

/// The plain SwiftUI app for this Mac: one file, compiled into an app bundle and signed to run, with no Xcode project.
fn plain_macos() -> Result<()> {
    println!("==> the plain macOS app, built");
    let dir = root().join("examples/plain/macos");
    let app = dir.join("build/Plain.app");
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(app.join("Contents/MacOS"))?;
    let target = format!("{}-apple-macos14.0", std::env::consts::ARCH.replace("aarch64", "arm64"));
    let built = Command::new("xcrun")
        .args(["swiftc", "-parse-as-library", "-target", &target, "Plain.swift", "-o"])
        .arg(app.join("Contents/MacOS/Plain"))
        .current_dir(&dir)
        .status()
        .context("running xcrun: are Xcode's command line tools installed?")?;
    if !built.success() {
        bail!("building the plain macOS app failed");
    }
    std::fs::copy(dir.join("Info.plist"), app.join("Contents/Info.plist"))?;
    let signed = Command::new("codesign").args(["--sign", "-", "--force"]).arg(&app).status()?;
    if !signed.success() {
        bail!("signing the plain macOS app failed");
    }
    Ok(())
}

/// Whether an iOS simulator is booted: only a Mac has them.
/// The plain SwiftUI app, built for this Mac's simulators: one file, compiled and signed to run there, with no Xcode project.
fn plain_ios() -> Result<()> {
    println!("==> the plain SwiftUI app, built");
    let dir = root().join("examples/plain/ios");
    let app = dir.join("build/Plain.app");
    let _ = std::fs::remove_dir_all(&app);
    std::fs::create_dir_all(&app)?;
    let target = format!("{}-apple-ios17.0-simulator", std::env::consts::ARCH.replace("aarch64", "arm64"));
    let built = Command::new("xcrun")
        .args(["-sdk", "iphonesimulator", "swiftc", "-parse-as-library", "-target", &target, "Plain.swift", "-o"])
        .arg(app.join("Plain"))
        .current_dir(&dir)
        .status()
        .context("running xcrun: is Xcode installed?")?;
    if !built.success() {
        bail!("building the plain SwiftUI app failed");
    }
    std::fs::copy(dir.join("Info.plist"), app.join("Info.plist"))?;
    let signed = Command::new("codesign").args(["--sign", "-", "--force"]).arg(&app).status()?;
    if !signed.success() {
        bail!("signing the plain SwiftUI app failed");
    }
    Ok(())
}

fn simulator_booted() -> bool {
    cfg!(target_os = "macos")
        && Command::new("xcrun").args(["simctl", "list", "devices", "booted", "--json"]).output().is_ok_and(|o| {
            let list: Value = serde_json::from_slice(&o.stdout).unwrap_or_default();
            list["devices"].as_object().is_some_and(|runtimes| {
                runtimes
                    .iter()
                    .any(|(name, devices)| name.contains("iOS") && devices.as_array().is_some_and(|d| !d.is_empty()))
            })
        })
}

/// Whether `adb` (from the Android SDK, or on the PATH) has a device ready.
fn android_device() -> bool {
    let exe = format!("adb{}", std::env::consts::EXE_SUFFIX);
    let mut candidates: Vec<std::path::PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(std::path::PathBuf::from)
        .map(|p| if p.ends_with("Local") { p.join("Android").join("Sdk") } else { p })
        .map(|sdk| sdk.join("platform-tools").join(&exe))
        .collect();
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        for sdk in [home.join("Library/Android/sdk"), home.join("Android/Sdk")] {
            candidates.push(sdk.join("platform-tools").join(&exe));
        }
    }
    candidates.push(exe.into());
    candidates.iter().any(|adb| {
        Command::new(adb).arg("devices").output().is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout).lines().skip(1).any(|l| l.split_whitespace().nth(1) == Some("device"))
        })
    })
}

fn check() -> Result<()> {
    run("formatting", &["fmt", "--all", "--check"])?;
    dependency_rule()?;
    run("lints", &["clippy", "--workspace", "--all-targets", "--quiet", "--", "-D", "warnings"])?;
    // The end-to-end tests start the fake app as a program, so build every binary first.
    run("build", &["build", "--workspace", "--quiet"])?;
    run("tests", &["test", "--workspace", "--quiet"])?;
    schemas(false)?;
    Ok(())
}

/// The JSON Schemas in `schema/`, made by the built `rehearse`: written with
/// `write`, else compared, so a committed schema is never stale.
fn schemas(write: bool) -> Result<()> {
    println!("==> the schemas");
    let exe = root().join("target").join("debug").join(format!("rehearse{}", std::env::consts::EXE_SUFFIX));
    // Always: a binary from before the last change would write the schemas the code made then.
    run("build", &["build", "-p", "rehearse-cli", "--quiet"])?;
    let dir = root().join("schema");
    std::fs::create_dir_all(&dir)?;
    let mut stale = Vec::new();
    for which in ["flow", "steps", "workspace", "environment"] {
        let out = Command::new(&exe).args(["schema", which]).output()?;
        if !out.status.success() {
            bail!("rehearse schema {which} failed");
        }
        let file = dir.join(format!("{which}.schema.json"));
        if write {
            std::fs::write(&file, &out.stdout)?;
        } else if std::fs::read(&file).ok().as_deref() != Some(out.stdout.as_slice()) {
            stale.push(file.display().to_string());
        }
    }
    if !stale.is_empty() {
        bail!(
            "these schemas differ from what the code makes: run `cargo xtask schema` and commit them: {}",
            stale.join(", ")
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "check" => check(),
        "deps" => dependency_rule(),
        "driver" => driver(),
        "schema" => schemas(true),
        "examples" => examples(),
        "helper" => helper(),
        "studio" => studio(),
        _ => {
            eprintln!(
                "usage: cargo xtask <check | deps | driver | examples | helper | schema | studio>\n  check   formatting, the dependency rule, lints, build, tests, and that schema/ is up to date\n  deps    the dependency rule alone\n  driver    the Dart driver, and the example app's flows end to end (needs Flutter)\n  examples  the examples built, and their flows run (needs Flutter)\n  helper    the Android helper built again into helper.apk (needs a JDK and the Android SDK)\n  schema    writes schema/*.json from the code\n  studio    Studio's page checked, and built again into studio/dist (needs Node and pnpm)"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => {
            println!("all good");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("xtask: {e:#}");
            ExitCode::FAILURE
        }
    }
}
