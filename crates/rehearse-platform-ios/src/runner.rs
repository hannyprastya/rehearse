//! Rehearse's runner on a simulator or a wired iPhone (`runner/`, an XCUITest
//! bundle): the screen's tree, touches and typing for what an app's own
//! driver can't reach, as the Android helper gives them there.
//!
//! It is built from the sources this crate carries, once for each Xcode, in
//! this user's cache folder: an XCTest runner app holds Xcode's own
//! frameworks, tens of megabytes made for that Xcode. For an iPhone it is
//! built again, signed by Xcode for the team that signed the app under test.
//! It is started with `xcodebuild test-without-building`, its one test
//! serving until it is ended. It listens on its device's loopback at a port
//! given in its environment with the run's token, the first line every
//! connection sends: a simulator shares this machine's loopback, and an
//! iPhone's is reached over the cable, through usbmuxd.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Child;

use crate::changes::Changes;
use crate::lock;

/// The runner's sources, by their place in its project.
const SOURCES: &[(&str, &str)] = &[
    ("RehearseRunner.xcodeproj/project.pbxproj", include_str!("../runner/RehearseRunner.xcodeproj/project.pbxproj")),
    (
        "RehearseRunner.xcodeproj/xcshareddata/xcschemes/RehearseRunner.xcscheme",
        include_str!("../runner/RehearseRunner.xcodeproj/xcshareddata/xcschemes/RehearseRunner.xcscheme"),
    ),
    ("RehearseRunner/RehearseRunner.swift", include_str!("../runner/RehearseRunner/RehearseRunner.swift")),
];

/// The app XCTest makes to run the bundle in, as the device knows it.
pub(crate) const BUNDLE: &str = "dev.rehearse.runner.xctrunner";
/// What its record goes by in a device's [`Changes`].
const KEPT: &str = "runner";

/// The longest one request may take: a tree of a busy screen is the slow one.
const LIMIT: Duration = Duration::from_secs(30);
/// How long it may take to answer once started: XCTest's session on a simulator just booted is
/// slow, and an iPhone waits for its person to unlock it.
const STARTING: Duration = Duration::from_secs(180);
/// How long its build may take.
const BUILDING: Duration = Duration::from_secs(600);

/// The runners running, by device: one for each, shared by its drivers.
static RUNNING: LazyLock<Mutex<HashMap<String, Weak<Runner>>>> = LazyLock::new(Default::default);
/// One build at a time in this process.
static BUILD: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(Default::default);

/// Where a runner runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Simulator(String),
    /// A wired iPhone, by its UDID, with the team whose signature the runner takes.
    Iphone {
        udid: String,
        team: String,
    },
}

impl Target {
    fn udid(&self) -> &str {
        match self {
            Target::Simulator(udid) | Target::Iphone { udid, .. } => udid,
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Target::Simulator(_) => "the simulator",
            Target::Iphone { .. } => "the iPhone",
        }
    }

    /// What a build for it is made for, in its name: a build for each team.
    fn kind(&self) -> String {
        match self {
            Target::Simulator(_) => "simulator".into(),
            Target::Iphone { team, .. } => format!("iphone {team}"),
        }
    }

    /// What `xcodebuild build-for-testing` is told beyond the project.
    fn build_args(&self) -> Vec<String> {
        match self {
            Target::Simulator(_) => vec!["-destination".into(), "generic/platform=iOS Simulator".into()],
            // Signed by Xcode, with the team's own profile for any app, as Xcode signs a test of it.
            Target::Iphone { team, .. } => vec![
                "-destination".into(),
                "generic/platform=iOS".into(),
                "-allowProvisioningUpdates".into(),
                format!("DEVELOPMENT_TEAM={team}"),
                "CODE_SIGN_STYLE=Automatic".into(),
                "CODE_SIGN_IDENTITY=Apple Development".into(),
            ],
        }
    }
}

type Reader = BufReader<Box<dyn AsyncRead + Send + Unpin>>;
type Writer = Box<dyn AsyncWrite + Send + Unpin>;

pub(crate) struct Runner {
    target: Target,
    conn: tokio::sync::Mutex<(Reader, Writer)>,
    next: AtomicU64,
    /// `xcodebuild test-without-building`, which runs it.
    xcodebuild: Mutex<Option<Child>>,
    changes: Changes,
    /// Its result bundle, which xcodebuild writes as the test ends: removed with it.
    results: PathBuf,
    /// Where it listens on its device, and the token it takes: to connect again when its connection is
    /// lost (an iPhone's cable is reset as its screen starts to be recorded).
    port: u16,
    token: String,
}

/// What a request came to when it had no answer: the connection lost, or what the runner said.
enum Unanswered {
    Lost(String),
    Said(String),
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runner").field("target", &self.target).field("results", &self.results).finish()
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // The test ends when its app does; xcodebuild with it. On an iPhone, xcodebuild's end ends it.
        if let Target::Simulator(udid) = &self.target {
            let _ = std::process::Command::new("xcrun")
                .args(["simctl", "terminate", udid, BUNDLE])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        if let Some(mut child) = lock(&self.xcodebuild).take() {
            let _ = child.start_kill();
        }
        let _ = std::fs::remove_dir_all(&self.results);
        self.changes.forget(&[KEPT]);
    }
}

/// A token no one can guess: 128 bits from the system's randomness.
fn token() -> String {
    let mut out = String::new();
    for _ in 0..2 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// The name of a build of these sources with this Xcode, for this kind of device: another Xcode,
/// other sources, or another team's iPhones build anew.
pub fn build_name(xcode: &str, kind: &str) -> String {
    // FNV-1a: the same on every machine and every Rust.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, text) in SOURCES {
        for b in path.bytes().chain(text.bytes()).chain(xcode.bytes()).chain(kind.bytes()) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// Where builds are kept: this user's caches.
fn cache() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Caches/rehearse/ios-runner"))
        .unwrap_or_else(|| std::env::temp_dir().join("rehearse-ios-runner"))
}

/// The last lines of a log, to say why something failed.
fn tail(log: &Path) -> String {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(15)..].join("\n")
}

async fn output(program: &str, args: &[&str], cwd: &Path, limit: Duration) -> Result<std::process::Output, String> {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let command = rehearse_process::command(Path::new(program), &args, cwd).output();
    tokio::time::timeout(limit, command)
        .await
        .map_err(|_| format!("`{program}` took over {}s", limit.as_secs()))?
        .map_err(|e| format!("can't run {program}, which comes with Xcode: {e}"))
}

/// The `.xctestrun` a build left.
fn xctestrun(build: &Path) -> Option<PathBuf> {
    std::fs::read_dir(build.join("Build/Products"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "xctestrun"))
}

/// The runner built for this Xcode and this device: the build already made, else one made now.
async fn built(target: &Target) -> Result<PathBuf, String> {
    let _one = BUILD.lock().await;
    let version = output("xcodebuild", &["-version"], &std::env::temp_dir(), Duration::from_secs(60)).await?;
    let xcode = String::from_utf8_lossy(&version.stdout).into_owned();
    let name = build_name(&xcode, &target.kind());
    let dir = cache().join(&name);
    if let Some(found) = xctestrun(&dir) {
        return Ok(found);
    }
    // Made aside and moved into place whole: another run may look for it meanwhile.
    let making = cache().join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&making);
    for (path, text) in SOURCES {
        let file = making.join("src").join(path);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let project = making.join("src/RehearseRunner.xcodeproj");
    let derived = making.join("build");
    let mut args: Vec<String> =
        ["build-for-testing", "-project", &project.to_string_lossy(), "-scheme", "RehearseRunner"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    args.extend(target.build_args());
    args.extend(["-derivedDataPath".into(), derived.to_string_lossy().into_owned(), "-quiet".into()]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = output("xcodebuild", &args, &making, BUILDING).await?;
    if !out.status.success() {
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let _ = std::fs::remove_dir_all(&making);
        let last: Vec<&str> = said.lines().filter(|l| l.contains("error")).take(10).collect();
        let signing = match target {
            Target::Iphone { team, .. } => format!(
                " (it is signed for the iPhone as the app is, by team {team}: Xcode needs that team's account, \
                 in Xcode's Settings, Accounts)"
            ),
            Target::Simulator(_) => String::new(),
        };
        return Err(format!("building Rehearse's runner with Xcode failed{signing}: {}", last.join("\n")));
    }
    // What is kept is the build alone.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&derived, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::remove_dir_all(&making);
    xctestrun(&dir).ok_or_else(|| "Xcode built Rehearse's runner, but left no .xctestrun".to_string())
}

/// A port on this machine's loopback no one listens on now.
fn free_port() -> Result<u16, String> {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    l.local_addr().map(|a| a.port()).map_err(|e| e.to_string())
}

impl Runner {
    /// The device's runner: the one running, else one started now.
    pub(crate) async fn get(target: &Target, changes: &Changes) -> Result<Arc<Runner>, String> {
        if let Some(r) = lock(&RUNNING).get(target.udid()).and_then(Weak::upgrade) {
            if r.alive() && r.target == *target {
                return Ok(r);
            }
        }
        let r = Arc::new(Self::start(target, changes).await?);
        lock(&RUNNING).insert(target.udid().to_string(), Arc::downgrade(&r));
        Ok(r)
    }

    /// A connection to the runner on its device's loopback, the token said and a ping answered.
    async fn dial(target: &Target, port: u16, token: &str) -> Option<(Reader, Writer)> {
        let (mut reader, mut w): (Reader, Writer) = match target {
            Target::Simulator(_) => {
                let (r, w) = TcpStream::connect(("127.0.0.1", port)).await.ok()?.into_split();
                (BufReader::new(Box::new(r)), Box::new(w))
            }
            Target::Iphone { udid, .. } => {
                let (r, w) = crate::usbmux::connect(udid, port).await.ok()?.into_split();
                (BufReader::new(Box::new(r)), Box::new(w))
            }
        };
        let hello = format!("{token}\n{}\n", json!({ "id": 0, "op": "ping" }));
        w.write_all(hello.as_bytes()).await.ok()?;
        let mut line = String::new();
        let read = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line)).await;
        matches!(read, Ok(Ok(n)) if n > 0).then_some((reader, w))
    }

    fn alive(&self) -> bool {
        lock(&self.xcodebuild).as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    async fn start(target: &Target, changes: &Changes) -> Result<Self, String> {
        let udid = target.udid();
        let xctestrun = built(target).await?;
        let token = token();
        let port = free_port()?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let results = std::env::temp_dir().join(format!("rehearse-runner-{udid}-{stamp}"));
        std::fs::create_dir_all(&results).map_err(|e| format!("{}: {e}", results.display()))?;
        let log = results.join("xcodebuild.log");
        let file = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = file.try_clone().map_err(|e| e.to_string())?;
        // Ended with the flow, or by `rehearse devices restore` after a run that was killed: on an
        // iPhone, by ending the xcodebuild that runs it, known by its results' folder.
        match target {
            Target::Simulator(_) => changes.keep(KEPT, &["xcrun", "simctl", "terminate", udid, BUNDLE]),
            Target::Iphone { .. } => changes.keep(KEPT, &["pkill", "-f", &results.to_string_lossy()]),
        }
        let args: Vec<String> = [
            "test-without-building",
            "-xctestrun",
            &xctestrun.to_string_lossy(),
            "-destination",
            &format!("id={udid}"),
            "-resultBundlePath",
            &results.join("results.xcresult").to_string_lossy(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut command = rehearse_process::command(Path::new("xcodebuild"), &args, &results);
        // xcodebuild hands the test what it is given under `TEST_RUNNER_`, never in its arguments.
        command.env("TEST_RUNNER_REHEARSE_PORT", port.to_string()).env("TEST_RUNNER_REHEARSE_TOKEN", &token);
        command.stdout(file).stderr(err);
        let mut child = command.spawn().map_err(|e| format!("can't run xcodebuild, which comes with Xcode: {e}"))?;
        let deadline = tokio::time::Instant::now() + STARTING;
        loop {
            if let Some(conn) = Self::dial(target, port, &token).await {
                return Ok(Self {
                    target: target.clone(),
                    conn: tokio::sync::Mutex::new(conn),
                    next: AtomicU64::new(1),
                    xcodebuild: Mutex::new(Some(child)),
                    changes: changes.clone(),
                    results,
                    port,
                    token,
                });
            }
            let ended = matches!(child.try_wait(), Ok(Some(_)));
            if ended || tokio::time::Instant::now() > deadline {
                rehearse_process::kill_tree(&mut child).await;
                let said = tail(&log);
                let _ = std::fs::remove_dir_all(&results);
                changes.forget(&[KEPT]);
                if said.contains("is locked") || said.contains("to Continue") {
                    return Err(format!(
                        "{} is locked, and XCUITest starts only on one unlocked: unlock it, and keep it so for the \
                         run (Settings, Display & Brightness, Auto-Lock)",
                        target.what()
                    ));
                }
                return Err(format!("Rehearse's runner did not start on {}: {said}", target.what()));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// One request, and its answer.
    pub(crate) async fn call(&self, op: &str, mut args: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        args["id"] = json!(id);
        args["op"] = json!(op);
        let line = format!("{args}\n");
        let mut conn = self.conn.lock().await;
        let asked = tokio::time::timeout(LIMIT, Self::exchange(&mut conn, &line));
        let lost = match asked.await.map_err(|_| format!("the runner did not answer `{op}`"))? {
            Ok(v) => return Ok(v),
            Err(Unanswered::Said(e)) => return Err(e),
            Err(Unanswered::Lost(e)) => e,
        };
        // Its connection lost while it still runs: connected again, and asked again.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            if !self.alive() || tokio::time::Instant::now() > deadline {
                return Err(format!("lost the runner: {lost}"));
            }
            if let Some(again) = Self::dial(&self.target, self.port, &self.token).await {
                *conn = again;
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let asked = tokio::time::timeout(LIMIT, Self::exchange(&mut conn, &line));
        match asked.await.map_err(|_| format!("the runner did not answer `{op}`"))? {
            Ok(v) => Ok(v),
            Err(Unanswered::Said(e) | Unanswered::Lost(e)) => Err(e),
        }
    }

    async fn exchange(conn: &mut (Reader, Writer), line: &str) -> Result<Value, Unanswered> {
        let (reader, writer) = conn;
        writer.write_all(line.as_bytes()).await.map_err(|e| Unanswered::Lost(e.to_string()))?;
        let mut answer = String::new();
        if reader.read_line(&mut answer).await.map_err(|e| Unanswered::Lost(e.to_string()))? == 0 {
            return Err(Unanswered::Lost("the runner closed its connection".to_string()));
        }
        let v: Value = serde_json::from_str(&answer).map_err(|e| Unanswered::Said(e.to_string()))?;
        match v.get("error").and_then(Value::as_str) {
            Some(err) => Err(Unanswered::Said(format!("the runner: {err}"))),
            None => Ok(v),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_named_for_its_xcode() {
        let a = build_name("Xcode 27.0\nBuild version 27A266a\n", "simulator");
        assert_eq!(a.len(), 16);
        assert_eq!(a, build_name("Xcode 27.0\nBuild version 27A266a\n", "simulator"), "the same each time");
        assert_ne!(a, build_name("Xcode 27.1\nBuild version 27B1\n", "simulator"));
        assert_ne!(a, build_name("Xcode 27.0\nBuild version 27A266a\n", "iphone CGV6S2UF6C"), "and its device");
    }

    #[test]
    fn the_sources_are_carried_whole() {
        let swift = SOURCES.iter().find(|(p, _)| p.ends_with(".swift")).unwrap().1;
        assert!(swift.contains("REHEARSE_TOKEN") && swift.contains("func testServe"));
        let project = SOURCES.iter().find(|(p, _)| p.ends_with("project.pbxproj")).unwrap().1;
        assert!(project.contains("dev.rehearse.runner;"), "the bundle XCTest names {BUNDLE} after");
    }

    #[test]
    fn an_iphones_runner_is_signed_by_the_apps_team() {
        let iphone = Target::Iphone { udid: "u".into(), team: "ABCDE12345".into() };
        let args = iphone.build_args();
        assert!(args.contains(&"generic/platform=iOS".to_string()));
        assert!(args.contains(&"DEVELOPMENT_TEAM=ABCDE12345".to_string()));
        assert_eq!(iphone.kind(), "iphone ABCDE12345");
        let sim = Target::Simulator("u".into());
        assert_eq!(sim.build_args(), ["-destination", "generic/platform=iOS Simulator"]);
    }

    #[test]
    fn tokens_differ() {
        let (a, b) = (token(), token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
