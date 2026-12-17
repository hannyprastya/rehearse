//! A wired iPhone's video: its screen as QuickTime takes it, through a small program of
//! Rehearse's (`screen/IphoneScreen.swift`) built with this Mac's Swift on first use and kept
//! in this user's caches, as the runner is. It writes an MP4 until it is interrupted.
//!
//! macOS gives an iPhone's screen as a camera of sorts: the app Rehearse runs in needs the
//! camera allowed (System Settings, Privacy & Security, Camera), and macOS asks once.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use rehearse_ports::{DeviceError, Recording};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Child;

use crate::changes::Changes;

const SOURCE: &str = include_str!("../screen/IphoneScreen.swift");
/// How long the first frame may take: macOS shows the iPhone's screen some seconds after it is asked to.
const STARTING: Duration = Duration::from_secs(30);

/// One build at a time in this process.
static BUILD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The name of a build of the program with this Swift: another Swift, or another program, builds anew.
pub fn build_name(swift: &str) -> String {
    // FNV-1a: the same on every machine and every Rust.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in SOURCE.bytes().chain(swift.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn cache() -> PathBuf {
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join("Library/Caches/rehearse/iphone-screen"))
        .unwrap_or_else(|| std::env::temp_dir().join("rehearse-iphone-screen"))
}

/// The program, built now if this Swift has not built it.
async fn built() -> Result<PathBuf, DeviceError> {
    let _one = BUILD.lock().await;
    let version = tokio::process::Command::new("xcrun")
        .args(["swiftc", "--version"])
        .output()
        .await
        .map_err(|e| DeviceError(format!("can't run swiftc, which comes with Xcode: {e}")))?;
    let dir = cache().join(build_name(&String::from_utf8_lossy(&version.stdout)));
    let program = dir.join("iphone-screen");
    if program.is_file() {
        return Ok(program);
    }
    std::fs::create_dir_all(&dir).map_err(|e| DeviceError(format!("{}: {e}", dir.display())))?;
    let source = dir.join("IphoneScreen.swift");
    std::fs::write(&source, SOURCE).map_err(|e| DeviceError(format!("{}: {e}", source.display())))?;
    // Made aside and moved into place whole: another run may look for it meanwhile.
    let making = dir.join(format!("iphone-screen-{}", std::process::id()));
    let out = tokio::process::Command::new("xcrun")
        .arg("swiftc")
        .arg("-O")
        .arg(&source)
        .arg("-o")
        .arg(&making)
        .output()
        .await
        .map_err(|e| DeviceError(format!("can't run swiftc, which comes with Xcode: {e}")))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&making);
        let said = String::from_utf8_lossy(&out.stderr);
        let errors: Vec<&str> = said.lines().filter(|l| l.contains("error")).take(10).collect();
        return Err(DeviceError(format!("building the iPhone's screen recorder failed: {}", errors.join("\n"))));
    }
    std::fs::rename(&making, &program).map_err(|e| DeviceError(format!("{}: {e}", program.display())))?;
    Ok(program)
}

#[derive(Debug)]
pub(crate) struct IphoneRecording {
    child: Child,
    file: PathBuf,
    changes: Changes,
}

impl IphoneRecording {
    /// The names its record goes by: first the recording ended, then its file removed.
    const KEPT: [&str; 2] = ["video", "video file"];

    /// Starts recording the screen of the iPhone with this name.
    pub(crate) async fn start(name: &str, changes: Changes) -> Result<Self, DeviceError> {
        // A recording a killed run left: ended first, as its record says.
        for command in changes.left(&Self::KEPT) {
            let _ = crate::put_back(&command).await;
        }
        let program = built().await?;
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let file = std::env::temp_dir().join(format!("rehearse-iphone-video-{}-{stamp}.mp4", std::process::id()));
        let path = file.to_string_lossy().into_owned();
        changes.keep(Self::KEPT[0], &["pkill", "-INT", "-f", &format!("iphone-screen.*{path}")]);
        changes.keep(Self::KEPT[1], &["rm", "-f", &path]);
        let args = [name.to_string(), path.clone()];
        let mut child = rehearse_process::command(&program, &args, &std::env::temp_dir())
            .spawn()
            .map_err(|e| DeviceError(format!("can't run {}: {e}", program.display())))?;
        let Some(err) = child.stderr.take() else { return Err(DeviceError("no output from the recorder".into())) };
        let mut lines = BufReader::new(err).lines();
        let started = tokio::time::timeout(STARTING, async {
            let mut said = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.contains("Recording started") {
                    return Ok(());
                }
                said.push(line);
            }
            Err(DeviceError(format!("the iPhone's video ended as it started: {}", said.join(" "))))
        })
        .await
        .map_err(|_| DeviceError(format!("the iPhone's screen gave no picture within {}s", STARTING.as_secs())))
        .and_then(|r| r);
        if let Err(e) = started {
            rehearse_process::kill_tree(&mut child).await;
            let _ = std::fs::remove_file(&file);
            changes.forget(&Self::KEPT);
            return Err(e);
        }
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Self { child, file, changes })
    }
}

#[async_trait]
impl Recording for IphoneRecording {
    async fn finish(mut self: Box<Self>) -> Result<Vec<Vec<u8>>, DeviceError> {
        if let Some(pid) = self.child.id() {
            // An interrupt, not a kill: the recorder then writes out the end of the file.
            let _ = tokio::process::Command::new("kill").args(["-INT", &pid.to_string()]).status().await;
        }
        let ended = tokio::time::timeout(Duration::from_secs(20), self.child.wait()).await;
        if ended.is_err() {
            rehearse_process::kill_tree(&mut self.child).await;
        }
        let video = std::fs::read(&self.file);
        let _ = std::fs::remove_file(&self.file);
        self.changes.forget(&Self::KEPT);
        if ended.is_err() {
            return Err(DeviceError("the iPhone's recording did not stop".into()));
        }
        video.map(|v| vec![v]).map_err(|e| DeviceError(format!("no video was written: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_named_for_its_swift() {
        let a = build_name("swift-driver version: 1.120 Apple Swift version 6.2");
        assert_eq!(a.len(), 16);
        assert_ne!(a, build_name("Apple Swift version 6.3"));
        assert!(SOURCE.contains("Recording started"), "what start waits for");
    }
}
