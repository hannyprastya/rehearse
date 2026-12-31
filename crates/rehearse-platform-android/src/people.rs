//! The people of a device: Android's users, whose apps a flow may run side
//! by side (`user: staff`). Which is whose, bringing one to the front as a
//! person picking up their phone does, and the lock screen's PIN pad.
//!
//! Each user has their own copy of an app: its data, its permissions, its
//! process. So every line about an app names its user, and never all of them:
//! starting one person's app must not stop another's.
//!
//! A switch leaves the apps of the one who goes behind running, as they were,
//! once the system knows each one's colours (`settle_colours`): until then it themes itself
//! anew at every switch, and Android starts the activities of every app again
//! for it, which puts an app back on its first page. Their screen is locked
//! each time it comes back.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rehearse_flow::AppSpec;
use rehearse_ports::{DeviceError, Driver};
use rehearse_protocol::{Action, Point, Tree};

use crate::{AndroidDevice, keyguard_showing, lock, shell_quote, system};

/// How long a user may take to come to the front: the first time, Android starts all that is theirs.
const SWITCH_LIMIT: Duration = Duration::from_secs(60);
/// How long the lock screen may take to come up after a switch where there may be none to come, and
/// how long one with no lock may take to go.
const LOCK_SCREEN: Duration = Duration::from_secs(6);
/// The same after a switch in a flow with a PIN, where each person has a lock, so theirs does come. A
/// person is in front seconds before it: 5 to 15 on an emulator with two cores.
const LOCKED_SCREEN: Duration = Duration::from_secs(45);
/// How long its pad may take to show, and the screen to open once it has its PIN. Waited out only
/// on a machine too busy to keep up, where a second try over the first would only add to it.
pub(crate) const UNLOCKING: Duration = Duration::from_secs(25);
/// How long an app may take to be seen again once its person is back in front.
const SEEN_AGAIN: Duration = Duration::from_secs(30);
/// The lock screen's keys, by their ids.
const KEY: &str = "com.android.systemui:id/key";
const PIN_ENTRY: &str = "com.android.systemui:id/pinEntry";
const DELETE: &str = "com.android.systemui:id/delete_button";

/// Who a flow is about on a device, until [`AndroidDevice::forget_people`].
#[derive(Debug, Default)]
pub(crate) struct People {
    /// The users the flow's apps name, by name.
    named: BTreeMap<String, u32>,
    /// Whose the apps are that name none: the device's first user's in a flow that names some,
    /// else whoever is in front, as ever.
    unnamed: Option<u32>,
    /// Who was in front before the flow.
    before: Option<u32>,
    /// The lock's PIN, each person's alike.
    pin: Option<String>,
    /// The packages the flow started: a dialog about any other is in its way.
    packages: BTreeSet<String>,
}

/// The users `pm list users` lists, the first user first: their ids and names.
pub fn parse_users(out: &str) -> Vec<(u32, String)> {
    out.lines()
        .filter_map(|l| {
            let mut parts = l.split_once("UserInfo{")?.1.splitn(3, ':');
            Some((parts.next()?.parse().ok()?, parts.next()?.to_string()))
        })
        .collect()
}

/// The id of the user `pm create-user` made.
pub fn created_user(out: &str) -> Option<u32> {
    out.split_once("created user id ")?.1.split_whitespace().next()?.parse().ok()
}

/// Whether the system knows a user's colours, from what its `ThemeOverlayController` dumps:
/// `mSystemColors={0=[WallpaperColors: …], 10=[…]}`. None when it says nothing of any.
pub fn knows_colours(dump: &str, user: u32) -> Option<bool> {
    let line = dump.lines().find_map(|l| l.trim().strip_prefix("mSystemColors={"))?;
    Some(line.starts_with(&format!("{user}=")) || line.contains(&format!(", {user}=")))
}

/// The line that removes a user by name, and fails when they stay. By name, since it is written down
/// before the user is made, when no one knows their id. Asked until they are gone: for a moment after
/// a switch away from them Android still holds them to be in front, and removes no such user.
pub fn remove_user_line(name: &str) -> String {
    let ids = format!("pm list users | sed -nE 's/.*UserInfo\\{{([0-9]+):{name}:.*/\\1/p'");
    format!(
        "for u in $({ids}); do for i in $(seq 60); do pm remove-user $u >/dev/null 2>&1; \
         pm list users | grep -q \"UserInfo{{$u:\" || break; sleep 0.5; done; \
         if pm list users | grep -q \"UserInfo{{$u:\"; then echo \"user {name} is still there\"; exit 1; fi; done"
    )
}

/// The line that brings a user back to the front, waits until they are there, and puts away their
/// lock screen, whose lock is off by then: Android removes no user who is in front.
pub fn switch_back_line(user: u32) -> String {
    format!(
        "[ \"$(am get-current-user)\" = {user} ] || {{ am switch-user {user}; \
         for i in $(seq 300); do [ \"$(am get-current-user)\" = {user} ] && break; sleep 0.1; done; }}; \
         sleep 1; input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard"
    )
}

/// The line that says a package's processes, each with whose it is: `pidof` finds every user's.
pub fn processes_line(package: &str) -> String {
    format!("for p in $(pidof {}); do echo \"$p $(stat -c %u /proc/$p)\"; done; true", shell_quote(package))
}

/// A user's process, from what [`processes_line`] printed: Android gives each user's apps the
/// ids from a hundred thousand times their own.
pub fn process_of(out: &str, user: u32) -> Option<u32> {
    out.lines().find_map(|l| {
        let mut parts = l.split_whitespace();
        let pid = parts.next()?.parse().ok()?;
        match parts.next().and_then(|uid| uid.parse::<u32>().ok()) {
            Some(uid) if uid / 100_000 != user => None,
            // A device whose `stat` says nothing has one user, or did not let it be told.
            _ => Some(pid),
        }
    })
}

/// Where to tap to type a PIN on the lock screen's pad, as it is on the screen: first what a failed
/// try left, deleted and no more than that (on an emulator just started, Delete on an empty pad closes it).
/// None when the pad, whole, is not there.
pub fn pin_taps(tree: &Tree, pin: &str) -> Option<Vec<Point>> {
    let at =
        |id: &str| tree.elements.iter().find(|e| e.id.as_deref() == Some(id) && !e.hidden).map(|e| e.rect.center());
    let left = tree.elements.iter().find(|e| e.id.as_deref() == Some(PIN_ENTRY));
    let left = left.and_then(|e| e.shown()).map_or(0, |t| t.chars().count().min(16));
    let mut taps = Vec::new();
    if left > 0 {
        taps.extend(vec![at(DELETE)?; left]);
    }
    for digit in pin.chars() {
        taps.push(at(&format!("{KEY}{digit}"))?);
    }
    taps.push(at(&format!("{KEY}_enter"))?);
    Some(taps)
}

impl AndroidDevice {
    /// Who is in front now.
    pub(crate) async fn front_user(&self) -> Result<u32, DeviceError> {
        let out = self.shell("am get-current-user").await?;
        out.trim().parse().map_err(|_| DeviceError(format!("the device's current user is unknown: {}", out.trim())))
    }

    /// Whether the flow is about several people here.
    pub(crate) fn several_people(&self) -> bool {
        !lock(&self.people).named.is_empty()
    }

    /// Whose an app is.
    pub(crate) async fn user_of(&self, app: &AppSpec) -> Result<u32, DeviceError> {
        if let Some(name) = &app.user {
            let named = lock(&self.people).named.get(name).copied();
            return named.ok_or_else(|| DeviceError(format!("{} was not readied for the user `{name}`", self.serial)));
        }
        let known = lock(&self.people).unnamed;
        match known {
            Some(u) => Ok(u),
            None => {
                let u = self.front_user().await?;
                lock(&self.people).unnamed = Some(u);
                Ok(u)
            }
        }
    }

    /// Everyone the flow is about here: whose the apps are that name no one, then those named.
    pub(crate) async fn everyone(&self) -> Result<Vec<u32>, DeviceError> {
        let mut all = vec![self.user_of(&AppSpec::default()).await?];
        all.extend(lock(&self.people).named.values().copied());
        all.dedup();
        Ok(all)
    }

    /// The users named, made where there are none, and everything written down to put back.
    pub(crate) async fn ready_people(&self, names: &[String]) -> Result<(), DeviceError> {
        let before = self.front_user().await?;
        let there = parse_users(&self.shell("pm list users").await?);
        let first = there.first().map_or(0, |(id, _)| *id);
        let id_of = |n: &String| there.iter().find(|(_, name)| name == n).map(|(id, _)| *id);
        // Undone last first: the one who was in front comes back, then those made go.
        for name in names.iter().filter(|n| id_of(n).is_none()) {
            let gone = remove_user_line(name);
            if !self.undo.has(&gone) {
                self.undo.push(gone);
            }
        }
        let back = switch_back_line(before);
        if !self.undo.has(&back) {
            self.undo.push(back);
        }
        {
            let mut p = lock(&self.people);
            p.unnamed = Some(first);
            p.before.get_or_insert(before);
        }
        for name in names {
            let id = match id_of(name) {
                Some(id) => id,
                None => self.make_user(name).await?,
            };
            lock(&self.people).named.insert(name.clone(), id);
            self.settle_colours(id).await?;
        }
        // Before any app starts: the first time back, the system may theme itself once more.
        self.to_front(first).await?;
        self.wait_for_theme().await;
        // Their lock screen came up with them. One with no PIN is put away now, not after the flow's PIN is
        // set under it, which it would not know of. One with a PIN stays, until the flow's is tried.
        let _ = self.shell("wm dismiss-keyguard").await;
        self.wait_for_lock_screen(false, LOCK_SCREEN).await;
        Ok(())
    }

    /// Has the system learn a user's colours, which it puts off until the screen goes off while
    /// they are in front: one that has not themes itself again at every switch to them and back.
    async fn settle_colours(&self, user: u32) -> Result<(), DeviceError> {
        const ASK: &str = "dumpsys activity service com.android.systemui ThemeOverlayController 2>/dev/null";
        let known = async || knows_colours(&self.shell(ASK).await.unwrap_or_default(), user);
        // Older than these colours (Android 12), or with no word of them: nothing to settle.
        if known().await != Some(false) {
            return Ok(());
        }
        self.to_front(user).await?;
        for wait in [2, 4, 6] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            self.shell("input keyevent KEYCODE_SLEEP").await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
            self.shell("input keyevent KEYCODE_WAKEUP").await?;
            tokio::time::sleep(Duration::from_millis(500)).await;
            if known().await != Some(false) {
                self.wait_for_theme().await;
                break;
            }
        }
        // Still not known, the flow goes on: an app may then start again at a switch, and says so by its first page.
        Ok(())
    }

    /// Waits, 10s at most, until the system has been done theming itself for a second and a half.
    async fn wait_for_theme(&self) {
        const ASK: &str = "dumpsys activity activities 2>/dev/null | grep -oE ' as\\.[0-9]+' | head -n 1";
        let mut last = self.shell(ASK).await.unwrap_or_default();
        let mut still = 0;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let now = self.shell(ASK).await.unwrap_or_default();
            still = if now == last { still + 1 } else { 0 };
            last = now;
            if still == 3 {
                return;
            }
        }
    }

    async fn make_user(&self, name: &str) -> Result<u32, DeviceError> {
        let out = match self.shell(&format!("pm create-user {}", shell_quote(name))).await {
            Ok(out) => out,
            Err(e) => e.0,
        };
        let Some(id) = created_user(&out) else {
            let most = self.shell("pm get-max-users").await.unwrap_or_default();
            return Err(DeviceError(format!(
                "{} made no user `{name}`: {} ({}; `adb shell pm list users` lists those it has)",
                self.serial,
                out.trim().lines().last().unwrap_or("it said nothing"),
                most.trim().to_lowercase()
            )));
        };
        // A user is met by the phone's own set-up first, and until it is done Home does nothing.
        self.shell(&format!("settings put --user {id} secure user_setup_complete 1")).await?;
        Ok(id)
    }

    pub(crate) fn keep_pin(&self, pin: &str) {
        lock(&self.people).pin = Some(pin.to_string());
    }

    /// Whether the flow gave the device a PIN.
    pub(crate) fn has_a_pin(&self) -> bool {
        lock(&self.people).pin.is_some()
    }

    /// Whether this is the PIN the flow gave the device, which opens its lock.
    pub(crate) fn is_the_flows(&self, pin: &str) -> bool {
        lock(&self.people).pin.as_deref() == Some(pin)
    }

    pub(crate) fn started_package(&self, package: &str) {
        lock(&self.people).packages.insert(package.to_string());
    }

    /// Whether a dialog about this package is in the flow's way: it started others, and not this one.
    pub(crate) fn in_the_way(&self, package: &str) -> bool {
        let p = lock(&self.people);
        !p.packages.is_empty() && !p.packages.contains(package)
    }

    /// Whoever was in front before the flow, back there and unlocked while the PIN is known;
    /// and the flow's people forgotten.
    pub(crate) async fn forget_people(&self) {
        let before = lock(&self.people).before;
        if let Some(user) = before {
            let _ = self.bring_user(user).await;
        }
        let people = std::mem::take(&mut *lock(&self.people));
        // A user's id is not used again, and one made is gone.
        lock(&self.installed).retain(|(_, user), _| !people.named.values().any(|n| n == user));
    }

    /// Brings a user to the front and unlocks their screen. Nothing when they are there.
    pub(crate) async fn bring_user(&self, user: u32) -> Result<(), DeviceError> {
        if !self.to_front(user).await? {
            return Ok(());
        }
        self.wait_for_lock_screen(true, self.lock_screen_within(user).await?).await;
        self.unlock().await
    }

    /// How long to wait for a user's lock screen, which comes up after they do. Until then nothing says
    /// that they are locked, not even `dumpsys trust`: taken for unlocked, they would be behind their PIN
    /// pad for the steps to come. So where one is sure to come, it is waited for as long as it may take.
    async fn lock_screen_within(&self, user: u32) -> Result<Duration, DeviceError> {
        let has_a_lock = self.has_a_pin() && self.everyone().await?.contains(&user);
        Ok(if has_a_lock { LOCKED_SCREEN } else { LOCK_SCREEN })
    }

    /// Brings a user to the front, their screen as it comes. Whether another was there.
    async fn to_front(&self, user: u32) -> Result<bool, DeviceError> {
        if self.front_user().await? == user {
            return Ok(false);
        }
        self.shell(&format!("am switch-user {user}")).await?;
        let until = tokio::time::Instant::now() + SWITCH_LIMIT;
        while self.front_user().await? != user {
            if tokio::time::Instant::now() > until {
                return Err(DeviceError(format!(
                    "{}: user {user} did not come to the front within {}s",
                    self.serial,
                    SWITCH_LIMIT.as_secs()
                )));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok(true)
    }

    /// Waits until the lock screen is up, or gone. Whether it came to that.
    async fn wait_for_lock_screen(&self, up: bool, limit: Duration) -> bool {
        let until = tokio::time::Instant::now() + limit;
        while tokio::time::Instant::now() < until {
            if keyguard_showing(&self.shell("dumpsys window").await.unwrap_or_default()) == up {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        false
    }

    /// Waits until the outside driver sees the app in front, once its person has come back. Android has the
    /// apps of whoever goes behind leave the windows it tells of, and they come back one by one: the app is
    /// on the screen, drawn, seconds before, and that time is not the step's. One that does not come is left
    /// to the step, which says what it sees in its place.
    pub(crate) async fn wait_until_seen(&self) {
        let Ok(helper) = crate::helper::Helper::get(self, &self.undo).await else { return };
        let until = tokio::time::Instant::now() + SEEN_AGAIN;
        while tokio::time::Instant::now() < until {
            match helper.call("shows", serde_json::json!({})).await {
                Ok(answer) if answer.get("shown").and_then(serde_json::Value::as_bool) == Some(false) => {}
                _ => return,
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    /// Unlocks the screen of whoever is in front, as they would: woken, and the PIN tapped.
    pub(crate) async fn unlock(&self) -> Result<(), DeviceError> {
        let pin = lock(&self.people).pin.clone();
        for _ in 0..3 {
            self.shell("input keyevent KEYCODE_WAKEUP").await?;
            if !keyguard_showing(&self.shell("dumpsys window").await?) {
                return Ok(());
            }
            // One with no PIN goes; one with a PIN shows its pad.
            let _ = self.shell("wm dismiss-keyguard").await;
            let gone = match &pin {
                Some(pin) => self.tap_pin(pin, UNLOCKING).await? && self.wait_for_lock_screen(false, UNLOCKING).await,
                None => self.wait_for_lock_screen(false, LOCK_SCREEN).await,
            };
            if gone {
                return Ok(());
            }
            // The next try meets a lock screen that came up anew.
            self.shell("input keyevent KEYCODE_SLEEP").await?;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Err(DeviceError(match pin {
            Some(_) => format!("{}: the flow's PIN did not unlock the screen", self.serial),
            None => format!(
                "{}: the screen is locked: give the flow its PIN (`devices: {{ phone: {{ pin: \"1234\" }} }}`), or \
                 remove the lock",
                self.serial
            ),
        }))
    }

    /// Taps a PIN on the lock screen's pad, once the pad is there. False when it doesn't come, or goes first.
    /// Tapped, not typed: what `input text` types can miss the pad of a user who is not the first.
    pub(crate) async fn tap_pin(&self, pin: &str, limit: Duration) -> Result<bool, DeviceError> {
        let screen =
            system::SystemDriver::new(self.clone(), self.undo.clone()).await.map_err(|e| DeviceError(e.message))?;
        let until = tokio::time::Instant::now() + limit;
        // The pad slides up: its keys are tapped once they have stopped.
        let mut before: Option<Vec<Point>> = None;
        loop {
            let now = screen.tree().await.ok().and_then(|t| pin_taps(&t, pin));
            match (before, now) {
                (Some(b), Some(taps)) if b == taps => {
                    for point in taps {
                        let tap = Action::Tap { node: None, point: Some(point) };
                        screen.act(tap).await.map_err(|e| DeviceError(e.message))?;
                    }
                    return Ok(true);
                }
                (_, now) => before = now,
            }
            if tokio::time::Instant::now() > until {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_users_there_are() {
        let out =
            "Users:\n\tUserInfo{0:Owner:4c13} running\n\tUserInfo{10:staff:410} running\n\tUserInfo{11:x y:400}\n";
        let all = parse_users(out);
        assert_eq!(all, [(0, "Owner".to_string()), (10, "staff".into()), (11, "x y".into())]);
        assert!(parse_users("Error: no such service").is_empty());
        assert_eq!(created_user("Success: created user id 12\n"), Some(12));
        assert_eq!(created_user("Error: couldn't create User.\n"), None);
    }

    #[tokio::test]
    async fn a_lock_screen_that_is_sure_to_come_is_waited_for() {
        let device = AndroidDevice::new(crate::Adb::new("no-adb".into()), "x".into());
        {
            let mut p = lock(&device.people);
            p.unnamed = Some(0);
            p.named.insert("staff".into(), 10);
        }
        assert_eq!(device.lock_screen_within(10).await.unwrap(), LOCK_SCREEN, "no PIN, so there may be none");
        device.keep_pin("2580");
        assert_eq!(device.lock_screen_within(10).await.unwrap(), LOCKED_SCREEN);
        assert_eq!(device.lock_screen_within(0).await.unwrap(), LOCKED_SCREEN);
        assert_eq!(
            device.lock_screen_within(11).await.unwrap(),
            LOCK_SCREEN,
            "not the flow's: their lock is not known"
        );
    }

    #[test]
    fn whose_colours_the_system_knows() {
        let dump = "    ThemeOverlayController:\n    mSystemColors={0=[WallpaperColors: ff343e65 h: 6], 10=[WallpaperColors: ff343e65 h: 6]}\n";
        assert_eq!(knows_colours(dump, 0), Some(true));
        assert_eq!(knows_colours(dump, 10), Some(true));
        assert_eq!(knows_colours(dump, 1), Some(false));
        assert_eq!(knows_colours("No services match", 0), None);
    }

    #[test]
    fn a_process_is_told_by_whose_it_is() {
        // The newest first, as `pidof` gives them.
        let out = "9570 10207\n9113 1010207\n";
        assert_eq!(process_of(out, 0), Some(9570));
        assert_eq!(process_of(out, 10), Some(9113));
        assert_eq!(process_of("9570 10207\n", 10), None, "another's is not theirs");
        assert_eq!(process_of("9570 \n", 0), Some(9570));
        assert_eq!(process_of("", 0), None);
        assert!(processes_line("dev.x").starts_with("for p in $(pidof 'dev.x');"));
    }

    #[test]
    fn what_puts_the_people_back() {
        let gone = remove_user_line("staff");
        assert!(gone.contains(r"s/.*UserInfo\{([0-9]+):staff:.*/\1/p"), "{gone}");
        assert!(gone.contains("pm remove-user $u") && gone.contains("\"UserInfo{$u:\""), "{gone}");
        let back = switch_back_line(0);
        assert!(back.starts_with("[ \"$(am get-current-user)\" = 0 ] || { am switch-user 0;"), "{back}");
        assert!(!gone.contains('\n') && !back.contains('\n'), "the record holds a line each");
    }

    fn pad(entry: &str) -> Tree {
        let mut dump = String::from("<hierarchy>");
        let mut node = |id: &str, text: &str, x: u32| {
            dump.push_str(&format!(
                "<node class=\"android.widget.Button\" resource-id=\"com.android.systemui:id/{id}\" text=\"{text}\" \
                 bounds=\"[{x},100][{},120]\" />",
                x + 20
            ));
        };
        node("pinEntry", entry, 500);
        node("delete_button", "", 600);
        for d in 0..10 {
            node(&format!("key{d}"), "", d * 20);
        }
        node("key_enter", "", 300);
        dump.push_str("</hierarchy>");
        Tree { elements: crate::parse_dump(&dump).unwrap(), settled: false, origin: None }
    }

    #[test]
    fn a_pin_is_tapped_key_by_key_and_what_is_left_of_another_deleted_first() {
        let xs = |t: &Tree, pin: &str| pin_taps(t, pin).map(|p| p.iter().map(|p| p.x as u32).collect::<Vec<_>>());
        assert_eq!(xs(&pad(""), "2580").unwrap(), [50, 110, 170, 10, 310]);
        assert_eq!(xs(&pad("••"), "11").unwrap(), [610, 610, 30, 30, 310]);
        assert_eq!(xs(&Tree::default(), "2580"), None, "no pad, nothing tapped");
    }
}
