//! Rehearse's helper on an Android device (`helper/`, built into
//! `helper.apk` and carried in this crate): the screen's tree in
//! milliseconds, real touches (a double tap among them) and typing in any
//! language, through the system's own UiAutomation.
//!
//! It is installed when a device needs it, started with `am instrument`, and
//! removed when the flow ends, as the device's other changes are. It listens
//! on an abstract Unix socket that only the shell may connect to, which is
//! how `adb` arrives; the forward to it on this machine's loopback is
//! guarded by a token made for the run, the first line every connection sends.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::Child;

use crate::undo::Undo;
use crate::{AndroidDevice, DeviceError, lock};

/// The helper's package, and the built APK this crate carries.
pub(crate) const PACKAGE: &str = "dev.rehearse.helper";
static APK: &[u8] = include_bytes!("../helper.apk");

/// Where it is pushed before it is installed.
const ON_DEVICE: &str = "/data/local/tmp/rehearse-helper.apk";
/// The longest one request may take.
const LIMIT: Duration = Duration::from_secs(20);

/// The helpers running, by device: one for each, shared by its drivers.
static RUNNING: LazyLock<Mutex<HashMap<String, Weak<Helper>>>> = LazyLock::new(Default::default);

#[derive(Debug)]
pub(crate) struct Helper {
    conn: tokio::sync::Mutex<(BufReader<OwnedReadHalf>, OwnedWriteHalf)>,
    next: AtomicU64,
    /// `am instrument`, which runs it: when it ends, so has the helper.
    instrument: Mutex<Option<Child>>,
    /// The forward to it from this machine, removed with it.
    forward: (std::path::PathBuf, String, u16),
}

impl Drop for Helper {
    fn drop(&mut self) {
        let (adb, serial, port) = &self.forward;
        let _ = std::process::Command::new(adb)
            .args(["-s", serial, "forward", "--remove", &format!("tcp:{port}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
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

impl Helper {
    /// The device's helper: the one running, else one installed and started now.
    pub(crate) async fn get(device: &AndroidDevice, undo: &Undo) -> Result<Arc<Helper>, String> {
        if let Some(h) = lock(&RUNNING).get(&device.serial).and_then(Weak::upgrade) {
            if h.alive() {
                return Ok(h);
            }
        }
        let h = Arc::new(Self::start(device, undo).await?);
        lock(&RUNNING).insert(device.serial.clone(), Arc::downgrade(&h));
        Ok(h)
    }

    fn alive(&self) -> bool {
        lock(&self.instrument).as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)))
    }

    async fn start(device: &AndroidDevice, undo: &Undo) -> Result<Self, String> {
        let e = |e: DeviceError| e.0;
        // Installed for this flow, and removed with its other changes.
        let local = std::env::temp_dir().join(format!("rehearse-helper-{}.apk", std::process::id()));
        std::fs::write(&local, APK).map_err(|e| format!("{}: {e}", local.display()))?;
        let pushed = device.adb(&["push", &local.to_string_lossy(), ON_DEVICE]).await;
        let _ = std::fs::remove_file(&local);
        pushed.map_err(e)?;
        let gone = format!("pm uninstall {PACKAGE}");
        undo.remove(&gone);
        undo.push(gone);
        let installed =
            device.shell(&format!("pm install -r -t --user 0 {ON_DEVICE}; rm -f {ON_DEVICE}")).await.map_err(e)?;
        if !installed.contains("Success") {
            return Err(format!("installing the helper: {}", installed.trim()));
        }
        let token = token();
        let socket = format!("rehearse-helper-{}", &token[..12]);
        let args: Vec<String> = [
            "-s",
            &device.serial,
            "shell",
            "am",
            "instrument",
            "-w",
            // The first user's, who is never stopped: it sees whoever is in front.
            "--user",
            "0",
            "-e",
            "socket",
            &socket,
            "-e",
            "token",
            &token,
            &format!("{PACKAGE}/.Helper"),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let child = rehearse_process::command(&device.adb.program, &args, &std::env::temp_dir())
            .spawn()
            .map_err(|e| format!("starting the helper: {e}"))?;
        let instrument = Mutex::new(Some(child));
        let port: u16 = device
            .adb(&["forward", "tcp:0", &format!("localabstract:{socket}")])
            .await
            .map_err(e)?
            .trim()
            .parse()
            .map_err(|_| "adb gave no port for the helper".to_string())?;
        // Until it answers: the forward takes a connection before the helper listens.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(stream) = TcpStream::connect(("127.0.0.1", port)).await {
                let (r, mut w) = stream.into_split();
                let mut reader = BufReader::new(r);
                let hello = format!("{token}\n{}\n", json!({ "id": 0, "op": "ping" }));
                if w.write_all(hello.as_bytes()).await.is_ok() {
                    let mut line = String::new();
                    let read = tokio::time::timeout(Duration::from_secs(2), reader.read_line(&mut line)).await;
                    if matches!(read, Ok(Ok(n)) if n > 0) {
                        return Ok(Self {
                            conn: tokio::sync::Mutex::new((reader, w)),
                            next: AtomicU64::new(1),
                            instrument,
                            forward: (device.adb.program.clone(), device.serial.clone(), port),
                        });
                    }
                }
            }
            if tokio::time::Instant::now() > deadline {
                return Err("the helper did not start".into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// One request, and its answer.
    pub(crate) async fn call(&self, op: &str, mut args: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        args["id"] = json!(id);
        args["op"] = json!(op);
        let mut conn = self.conn.lock().await;
        let (reader, writer) = &mut *conn;
        let exchange = async {
            writer.write_all(format!("{args}\n").as_bytes()).await.map_err(|e| e.to_string())?;
            let mut line = String::new();
            if reader.read_line(&mut line).await.map_err(|e| e.to_string())? == 0 {
                return Err("the helper closed its connection".to_string());
            }
            let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            match v.get("error").and_then(Value::as_str) {
                Some(err) => Err(format!("the helper: {err}")),
                None => Ok(v),
            }
        };
        tokio::time::timeout(LIMIT, exchange).await.map_err(|_| format!("the helper did not answer `{op}`"))?
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_small_and_an_apk() {
        assert_eq!(&APK[..2], b"PK", "a zip, as an APK is");
        assert!(APK.len() < 64 * 1024, "{} bytes", APK.len());
    }

    #[test]
    fn tokens_differ() {
        let (a, b) = (token(), token());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
