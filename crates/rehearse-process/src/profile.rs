//! The profiles Rehearse's browsers are started with: a new one each launch, gone when
//! its browser is. A run that is killed can't remove its own, so the next one does.

use std::fs::{DirBuilder, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file in a profile that its run holds locked: the system lets go of it when the run ends, however it ends.
const HELD: &str = "rehearse.lock";

/// A profile this young may be one its run has made and not locked yet.
const MAKING: Duration = Duration::from_secs(60);

/// Rehearse 1.2 and before locked no file, so only its age says that a profile's run has ended.
const UNMARKED: Duration = Duration::from_secs(24 * 60 * 60);

/// What the folder of a profile that `keepState` keeps starts with.
const KEPT: &str = "kept-";

/// How long between two tries at removing a profile: a browser that was just stopped holds its files a moment longer.
const AGAIN: Duration = Duration::from_millis(200);

/// A browser's profile for one launch, removed with [`Profile::remove`], or when this is dropped.
#[derive(Debug)]
pub struct Profile {
    path: PathBuf,
    held: Option<File>,
}

impl Profile {
    /// Makes a profile for a browser, and clears in the background those that ended runs left.
    pub fn new(name: &str) -> io::Result<Self> {
        let root = profiles()?;
        let all = root.clone();
        // Not waited for: a run that ends first leaves the rest to the next.
        let _ = std::thread::Builder::new().spawn(move || clear_left(&all, since_epoch()));
        Self::in_dir(&root, name)
    }

    fn in_dir(root: &Path, name: &str) -> io::Result<Self> {
        let path = root.join(format!("{}-{}", as_one_part(name), since_epoch().as_nanos()));
        std::fs::create_dir(&path)?;
        let mut profile = Self { path, held: None };
        let held = File::create(profile.path.join(HELD))?;
        // Where files can't be locked, no other run gets the lock either, and so none takes this profile for a left one.
        let _ = held.try_lock();
        profile.held = Some(held);
        Ok(profile)
    }

    /// The profile that lasts from one launch of `name` to the next, for `keepState`.
    pub fn kept(name: &str) -> io::Result<PathBuf> {
        Ok(profiles()?.join(format!("{KEPT}{}", as_one_part(name))))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the profile of a browser that was stopped, waiting up to 2 s for it to let go of its files.
    pub async fn remove(mut self) {
        self.held = None;
        for _ in 0..10 {
            if gone(&self.path) {
                return;
            }
            tokio::time::sleep(AGAIN).await;
        }
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.held = None;
        if gone(&self.path) {
            return;
        }
        let path = std::mem::take(&mut self.path);
        let _ = std::thread::Builder::new().spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(AGAIN);
                if gone(&path) {
                    return;
                }
            }
        });
    }
}

/// The folder the profiles are in: under this user's own state folder, and only theirs to open. In the
/// machine's shared temporary folder another user could make it first, and so own the profiles in it.
fn profiles() -> io::Result<PathBuf> {
    let root = crate::state_dir().with_file_name("browsers");
    let mut made = DirBuilder::new();
    made.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut made, 0o700);
    made.create(&root)?;
    Ok(root)
}

/// An app's name is a flow's to choose: as one part of a path, it names nothing above its folder.
fn as_one_part(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

fn since_epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

/// Removes the profiles in `root` whose runs have ended.
fn clear_left(root: &Path, now: Duration) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|t| t.is_dir()) && is_left(&entry.path(), now) {
            let _ = remove_all(&entry.path());
        }
    }
}

/// Whether the run a profile was made for has ended, by its lock. A kept profile has none, and is never left.
fn is_left(profile: &Path, now: Duration) -> bool {
    let name = profile.file_name().unwrap_or_default().to_string_lossy();
    // The time it was made, in nanoseconds: 19 digits until the year 2286.
    let made = name.rsplit_once('-').map(|(_, t)| t).filter(|t| t.len() == 19).and_then(|t| t.parse().ok());
    let Some(made) = made.map(Duration::from_nanos) else { return false };
    let age = now.saturating_sub(made);
    match File::options().read(true).write(true).open(profile.join(HELD)) {
        Ok(held) => age > MAKING && held.try_lock().is_ok(),
        Err(e) => e.kind() == io::ErrorKind::NotFound && age > UNMARKED && !name.starts_with(KEPT),
    }
}

/// Whether a profile is no longer there, once it has been tried to remove it.
fn gone(profile: &Path) -> bool {
    remove_all(profile).is_ok() || !profile.exists()
}

/// Removes a profile, the file that marks it last: one removed in part is still known as left.
fn remove_all(profile: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(profile)? {
        let entry = entry?;
        if entry.file_name() == HELD {
            continue;
        }
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    std::fs::remove_dir_all(profile)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(60 * 60);

    /// A profile with something in it, as a browser leaves one, made `age` ago; with its run's file or without.
    fn left(root: &Path, name: &str, age: Duration, marked: bool) -> PathBuf {
        let path = root.join(format!("{name}-{}", (since_epoch() - age).as_nanos()));
        std::fs::create_dir_all(path.join("Default")).unwrap();
        std::fs::write(path.join("Default").join("Preferences"), "{}").unwrap();
        if marked {
            std::fs::write(path.join(HELD), "").unwrap();
        }
        path
    }

    #[tokio::test]
    async fn a_profile_goes_with_its_browser_stopped_or_dropped() {
        let root = tempfile::tempdir().unwrap();
        let (stopped, dropped) =
            (Profile::in_dir(root.path(), "till").unwrap(), Profile::in_dir(root.path(), "../shop").unwrap());
        for p in [&stopped, &dropped] {
            assert_eq!(p.path().parent(), Some(root.path()), "its name leads out of the folder");
            std::fs::create_dir(p.path().join("Default")).unwrap();
            std::fs::write(p.path().join("Default").join("Preferences"), "{}").unwrap();
        }
        stopped.remove().await;
        drop(dropped);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    fn what_ended_runs_left_is_cleared_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let killed = left(root.path(), "till", 2 * MAKING, true);
        let of_before = left(root.path(), "till", 25 * HOUR, false);
        // Its run still has it, however old it is.
        let running = left(root.path(), "till", 48 * HOUR, true);
        let held = File::options().write(true).open(running.join(HELD)).unwrap();
        held.try_lock().unwrap();
        let just_made = left(root.path(), "till", Duration::ZERO, true);
        let maybe_running = left(root.path(), "till", HOUR, false);
        let kept = root.path().join("kept-till");
        std::fs::create_dir(&kept).unwrap();
        let kept_like_a_left_one = left(root.path(), "kept-till", 48 * HOUR, false);

        clear_left(root.path(), since_epoch());
        for p in [&killed, &of_before] {
            assert!(!p.exists(), "{} is still there", p.display());
        }
        for p in [&running, &just_made, &maybe_running, &kept, &kept_like_a_left_one] {
            assert!(p.exists(), "{} was removed", p.display());
        }

        drop(held);
        clear_left(root.path(), since_epoch());
        assert!(!running.exists(), "its run has ended since");
    }
}
