//! `--watch`: waiting until a flow, a steps file, a script or a translation
//! file is saved. Polled, twice a second: no watcher to install, and a save
//! through any editor or tool is seen.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tokio::sync::watch;

/// The kinds of file a flow reads.
const WATCHED: &[&str] = &["yaml", "yml", "js", "arb", "json"];

/// Folders whose files a run writes or tools rebuild: never a flow's.
const SKIPPED: &[&str] =
    &["build", "rehearse-results", "target", "node_modules", "android", "ios", "windows", "linux", "macos", "web"];

/// What is watched: the paths given, else the workspace's folder (or here).
fn roots(paths: &[PathBuf], workspace: Option<&Path>) -> Vec<PathBuf> {
    if !paths.is_empty() {
        return paths.to_vec();
    }
    match workspace.and_then(Path::parent) {
        Some(dir) if !dir.as_os_str().is_empty() => vec![dir.to_path_buf()],
        _ => vec![PathBuf::from(".")],
    }
}

/// Each watched file's last change.
pub fn snapshot(paths: &[PathBuf], workspace: Option<&Path>) -> BTreeMap<PathBuf, SystemTime> {
    let mut out = BTreeMap::new();
    // A folder given is watched whatever its name; those found in it are skipped when hidden or built.
    let mut stack: Vec<(PathBuf, bool)> = roots(paths, workspace).into_iter().map(|p| (p, true)).collect();
    if let Some(w) = workspace {
        stack.push((w.to_path_buf(), true));
    }
    while let Some((p, given)) = stack.pop() {
        if p.is_dir() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !given && (name.starts_with('.') || SKIPPED.contains(&name.as_str())) {
                continue;
            }
            if let Ok(entries) = std::fs::read_dir(&p) {
                stack.extend(entries.flatten().map(|e| (e.path(), false)));
            }
        } else if p.extension().is_some_and(|x| WATCHED.iter().any(|w| x == *w)) {
            if let Ok(t) = std::fs::metadata(&p).and_then(|m| m.modified()) {
                out.insert(p, t);
            }
        }
    }
    out
}

/// Waits until a watched file is saved, added or removed: true; or until
/// the run is stopped: false.
pub async fn changed(paths: &[PathBuf], workspace: Option<&Path>, mut cancel: watch::Receiver<bool>) -> bool {
    let before = snapshot(paths, workspace);
    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            _ = cancel.changed() => return false,
        }
        if *cancel.borrow() {
            return false;
        }
        if snapshot(paths, workspace) != before {
            // A save is often several writes: let it finish.
            tokio::time::sleep(Duration::from_millis(200)).await;
            return true;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn flows_are_watched_and_build_folders_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("flows/shared")).unwrap();
        std::fs::create_dir_all(d.join("build/app")).unwrap();
        std::fs::create_dir_all(d.join("rehearse-results/r1")).unwrap();
        std::fs::write(d.join("flows/a.yaml"), "x").unwrap();
        std::fs::write(d.join("flows/shared/sign-in.yaml"), "x").unwrap();
        std::fs::write(d.join("flows/x.js"), "x").unwrap();
        std::fs::write(d.join("flows/notes.txt"), "x").unwrap();
        std::fs::write(d.join("build/app/out.json"), "x").unwrap();
        std::fs::write(d.join("rehearse-results/r1/run.json"), "x").unwrap();
        let seen: Vec<String> = snapshot(&[d.to_path_buf()], None)
            .keys()
            .map(|p| p.strip_prefix(d).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(seen, ["flows/a.yaml", "flows/shared/sign-in.yaml", "flows/x.js"]);
    }

    #[tokio::test]
    async fn a_save_is_seen_and_a_stop_ends_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let flow = dir.path().join("a.yaml");
        std::fs::write(&flow, "one").unwrap();
        let (stop, cancel) = watch::channel(false);
        let paths = vec![dir.path().to_path_buf()];
        let waiting = tokio::spawn({
            let (paths, cancel) = (paths.clone(), cancel.clone());
            async move { changed(&paths, None, cancel).await }
        });
        tokio::time::sleep(Duration::from_millis(700)).await;
        std::fs::write(dir.path().join("b.yaml"), "a new flow").unwrap();
        assert!(waiting.await.unwrap(), "a new flow is a change");

        let waiting = tokio::spawn(async move { changed(&paths, None, cancel).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.send(true).unwrap();
        assert!(!waiting.await.unwrap(), "stopped, not changed");
    }
}
