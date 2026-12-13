//! `rehearse devices start`: an Android emulator booted, made first when
//! there is none, from the SDK `adb` came from.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{Adb, parse_devices};

/// The longest a boot may take.
const BOOT_LIMIT: Duration = Duration::from_secs(240);

/// The name a made emulator gets.
pub const MADE: &str = "rehearse";

/// The SDK's folder: the one `adb`'s `platform-tools` is in.
fn sdk(adb: &Adb) -> Option<PathBuf> {
    adb.program.parent()?.parent().map(Path::to_path_buf)
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The emulators (AVDs) the SDK has, by name.
pub fn list(adb: &Adb) -> Result<Vec<String>, String> {
    let emulator = emulator_program(adb)?;
    let out = std::process::Command::new(&emulator)
        .arg("-list-avds")
        .output()
        .map_err(|e| format!("can't run {}: {e}", emulator.display()))?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("INFO") && !l.contains('|'))
        .map(String::from)
        .collect())
}

fn emulator_program(adb: &Adb) -> Result<PathBuf, String> {
    let sdk = sdk(adb).ok_or("can't tell where the Android SDK is from adb's place")?;
    let p = sdk.join("emulator").join(exe("emulator"));
    if p.is_file() {
        Ok(p)
    } else {
        Err(format!("the Android SDK at {} has no emulator: install it with `sdkmanager emulator`", sdk.display()))
    }
}

/// The newest system image installed, as `avdmanager` names it:
/// `system-images;android-35;google_apis;x86_64`.
pub fn newest_image(sdk: &Path) -> Option<String> {
    let abi = if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" };
    let mut found = Vec::new();
    for api in std::fs::read_dir(sdk.join("system-images")).ok()?.flatten() {
        let api_name = api.file_name().to_string_lossy().into_owned();
        let level: u32 = api_name.strip_prefix("android-").and_then(|n| n.parse().ok()).unwrap_or(0);
        for kind in std::fs::read_dir(api.path()).into_iter().flatten().flatten() {
            let kind_name = kind.file_name().to_string_lossy().into_owned();
            if kind.path().join(abi).is_dir() {
                // A Google APIs image before a bare one: apps expect Google's services.
                let rank = u32::from(kind_name.starts_with("google_apis"));
                found.push((level, rank, format!("system-images;{api_name};{kind_name};{abi}")));
            }
        }
    }
    found.sort();
    found.pop().map(|(_, _, name)| name)
}

/// Makes an emulator named [`MADE`] from the newest image installed.
fn create(adb: &Adb) -> Result<String, String> {
    let sdk = sdk(adb).ok_or("can't tell where the Android SDK is")?;
    let image = newest_image(&sdk).ok_or_else(|| {
        format!(
            "the Android SDK at {} has no system image to make an emulator from: install one, such as \
             `sdkmanager \"system-images;android-35;google_apis;x86_64\"`",
            sdk.display()
        )
    })?;
    let tool = if cfg!(windows) { "avdmanager.bat" } else { "avdmanager" };
    let avdmanager = sdk.join("cmdline-tools").join("latest").join("bin").join(tool);
    if !avdmanager.is_file() {
        return Err(format!("no avdmanager at {}: install the SDK's command-line tools", avdmanager.display()));
    }
    let mut child = std::process::Command::new(&avdmanager)
        .args(["create", "avd", "--name", MADE, "--package", &image, "--device", "pixel_7"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("can't run {}: {e}", avdmanager.display()))?;
    // It asks whether to make a custom hardware profile: no.
    if let Some(mut input) = child.stdin.take() {
        use std::io::Write;
        let _ = input.write_all(b"no\n");
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("avdmanager could not make the emulator: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(MADE.to_string())
}

/// Boots the emulator `name` (else the first there is; with `make`, one made
/// when there is none), with no window when `headless`, and waits until
/// Android has started. Gives its serial. Its output goes to `log`.
pub async fn start(
    name: Option<&str>,
    make: bool,
    headless: bool,
    read_only: bool,
    log: &Path,
) -> Result<String, String> {
    let adb = Adb::find().ok_or("no adb: install the Android SDK's platform-tools")?;
    let avds = list(&adb)?;
    let name = match name {
        Some(n) if avds.iter().any(|a| a == n) => n.to_string(),
        Some(n) => {
            return Err(format!(
                "no emulator `{n}`: there {}",
                if avds.is_empty() { "are none".to_string() } else { format!("are {}", avds.join(", ")) }
            ));
        }
        None => match avds.first() {
            Some(a) => a.clone(),
            None if make => create(&adb)?,
            None => return Err("the Android SDK has no emulator: `rehearse devices start --create` makes one".into()),
        },
    };
    let before = parse_devices(&adb.run(None, &["devices"]).await.map_err(|e| e.0)?);
    let mut args = vec!["-avd".to_string(), name.clone(), "-no-boot-anim".into(), "-no-snapshot-save".into()];
    if headless {
        args.extend(["-no-window".into(), "-no-audio".into()]);
    }
    // Several copies of one emulator run side by side only when each keeps nothing.
    if read_only {
        args.push("-read-only".into());
    }
    let file = std::fs::File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
    let emulator = emulator_program(&adb)?;
    rehearse_process::spawn_detached(&emulator, &args, &std::env::temp_dir(), &file)
        .map_err(|e| format!("can't start the emulator: {e}"))?;

    let deadline = tokio::time::Instant::now() + BOOT_LIMIT;
    let mut serial = None;
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if serial.is_none() {
            let now = parse_devices(&adb.run(None, &["devices"]).await.unwrap_or_default());
            serial = now.into_iter().find(|s| s.starts_with("emulator-") && !before.contains(s));
        }
        if let Some(s) = &serial {
            let booted = adb.run(Some(s), &["shell", "getprop", "sys.boot_completed"]).await.unwrap_or_default();
            if booted.trim() == "1" {
                return Ok(s.clone());
            }
        }
    }
    Err(format!(
        "emulator `{name}` did not finish starting within {}s: its output is in {}",
        BOOT_LIMIT.as_secs(),
        log.display()
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_image_and_google_apis_first() {
        let sdk = tempfile::tempdir().unwrap();
        let abi = if cfg!(target_arch = "aarch64") { "arm64-v8a" } else { "x86_64" };
        for (api, kind) in [("android-33", "google_apis"), ("android-35", "default"), ("android-35", "google_apis")] {
            std::fs::create_dir_all(sdk.path().join("system-images").join(api).join(kind).join(abi)).unwrap();
        }
        assert_eq!(newest_image(sdk.path()).unwrap(), format!("system-images;android-35;google_apis;{abi}"));
        assert_eq!(newest_image(&sdk.path().join("none")), None);
    }
}
