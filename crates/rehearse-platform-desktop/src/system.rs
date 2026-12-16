//! The Windows outside driver: what the system shows over a desktop app (a
//! file dialog, a message box, a credential prompt), seen through UI
//! Automation, as a screen reader sees it. It reads the visible windows of
//! the apps the flow started, and the windows those own; it acts through
//! the elements' own patterns where they have one (invoke, toggle, select,
//! set a value), so a step does not move the person's mouse, and with the
//! mouse and keyboard where they don't.
//!
//! It answers the same calls as an app's driver, with fewer abilities: no
//! settling (the core polls its tree instead), no long press, no swipe.

#[cfg(any(windows, test))]
use rehearse_ports::DriverError;
#[cfg(any(windows, test))]
use rehearse_protocol::ErrorCode;

/// UI Automation's control types, as the roles every driver reports.
#[cfg(any(windows, test))]
pub(crate) fn role_of(control_type: i32) -> &'static str {
    match control_type {
        50000 | 50031 => "button",
        50004 => "textField",
        50002 => "checkbox",
        50013 => "radio",
        50015 => "slider",
        50006 => "image",
        50020 => "text",
        50005 => "link",
        50003 => "comboBox",
        50008 | 50023 | 50028 | 50036 => "list",
        50007 | 50024 | 50029 => "listItem",
        50011 => "menuItem",
        50019 => "tab",
        50032 => "window",
        _ => "group",
    }
}

/// A key or chord a flow names (`enter`, `ctrl+a`), as the keystrokes sent:
/// `{ENTER}`, `{CTRL}(a)`.
#[cfg(any(windows, test))]
pub(crate) fn keys_for(key: &str) -> Result<String, DriverError> {
    let parts: Vec<String> = key.split('+').map(|p| p.trim().to_lowercase()).collect();
    let name = |p: &str| -> Result<String, DriverError> {
        Ok(match p {
            "enter" | "return" => "{ENTER}".into(),
            "tab" => "{TAB}".into(),
            "escape" | "esc" => "{ESC}".into(),
            "backspace" => "{BACK}".into(),
            "delete" | "del" => "{DEL}".into(),
            "space" => "{SPACE}".into(),
            "home" => "{HOME}".into(),
            "end" => "{END}".into(),
            "pageup" => "{PGUP}".into(),
            "pagedown" => "{PGDN}".into(),
            "up" => "{UP}".into(),
            "down" => "{DOWN}".into(),
            "left" => "{LEFT}".into(),
            "right" => "{RIGHT}".into(),
            "ctrl" | "control" => "{CTRL}".into(),
            "shift" => "{SHIFT}".into(),
            "alt" => "{ALT}".into(),
            "meta" | "win" | "cmd" => "{WIN}".into(),
            f if f.len() <= 3
                && f.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=24).contains(&n)) =>
            {
                format!("{{{}}}", f.to_uppercase())
            }
            c if c.chars().count() == 1 && c.chars().all(|c| c.is_ascii_alphanumeric()) => c.to_string(),
            other => {
                return Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!(
                        "`{other}` is not a key Windows' screens take: enter, tab, escape, backspace, delete, \
                         space, home, end, pageUp, pageDown, up, down, left, right, f1 to f24, a letter or a \
                         digit, and chords such as ctrl+a or alt+f4"
                    ),
                ));
            }
        })
    };
    let (last, held) = parts.split_last().ok_or_else(|| DriverError::new(ErrorCode::BadFlow, "an empty key"))?;
    let mut out: String = held.iter().map(|p| name(p)).collect::<Result<_, _>>()?;
    let last = name(last)?;
    if held.is_empty() {
        out.push_str(&last);
    } else {
        out.push_str(&format!("({last})"));
    }
    Ok(out)
}

/// Keeps a picture's pixels inside these rectangles (left, top, right,
/// bottom, in its own pixels) and blacks out the rest: the screen beyond the
/// app's windows is no business of the results.
#[cfg(any(windows, test))]
pub(crate) fn keep_only(rgb: &mut [u8], width: u32, height: u32, rects: &[(i32, i32, i32, i32)]) {
    let (w, h) = (width as i32, height as i32);
    for y in 0..h {
        let spans: Vec<(i32, i32)> =
            rects.iter().filter(|r| y >= r.1 && y < r.3).map(|r| (r.0.clamp(0, w), r.2.clamp(0, w))).collect();
        for x in 0..w {
            if !spans.iter().any(|&(a, b)| x >= a && x < b) {
                let i = ((y * w + x) * 3) as usize;
                rgb[i..i + 3].fill(0);
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use uia::WindowsSystem;

#[cfg(windows)]
mod uia {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use rehearse_ports::{Driver, DriverError};
    use rehearse_protocol::{
        Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, NodeId, PROTOCOL, Rect, Size, States, Tree,
    };
    use tokio::sync::broadcast;
    use uiautomation::inputs::{Keyboard, Mouse};
    use uiautomation::patterns::{
        UIExpandCollapsePattern, UIInvokePattern, UIScrollPattern, UISelectionItemPattern, UITogglePattern,
        UIValuePattern,
    };
    use uiautomation::types::{ExpandCollapseState, Handle, Point, ScrollAmount, ToggleState};
    use uiautomation::{UIAutomation, UIElement};

    use super::{keep_only, keys_for, role_of};
    use crate::lock;

    /// The most elements one tree holds, and how deep it goes.
    const MOST: usize = 3000;
    const DEEPEST: usize = 40;

    #[derive(Debug)]
    pub(crate) struct WindowsSystem {
        hello: Hello,
        /// The processes of the apps the flow started: whose windows it reads.
        started: Arc<Mutex<Vec<u32>>>,
        /// The screen's top-left corner, in screen coordinates (left of or
        /// above the main monitor, with several): the tree's origin.
        origin: (i32, i32),
        /// The rectangles of the last tree's elements, by node: an element
        /// acted on must still be where it was.
        last: Mutex<Vec<Rect>>,
        events: broadcast::Sender<DriverEvent>,
    }

    fn failed(e: impl std::fmt::Display) -> DriverError {
        DriverError::new(ErrorCode::Internal, format!("UI Automation: {e}"))
    }

    /// Runs `f` on a thread of its own with UI Automation ready: its objects
    /// stay on the thread that made them.
    async fn on_uia<T: Send + 'static>(
        f: impl FnOnce(&UIAutomation) -> Result<T, DriverError> + Send + 'static,
    ) -> Result<T, DriverError> {
        tokio::task::spawn_blocking(move || {
            let automation = UIAutomation::new().map_err(failed)?;
            f(&automation)
        })
        .await
        .map_err(failed)?
    }

    /// Every element of these windows, front window first, in tree order,
    /// with the element itself to act on.
    fn walk(
        automation: &UIAutomation,
        pids: &[u32],
        origin: (i32, i32),
    ) -> Result<Vec<(Element, UIElement)>, DriverError> {
        let walker = automation.get_control_view_walker().map_err(failed)?;
        let mut out: Vec<(Element, UIElement)> = Vec::new();
        let windows = rehearse_process::windows_of(pids);
        // A dialog is also its owner's child: each is read once, as a window of its own.
        let tops: Vec<isize> = windows.iter().map(|w| w.handle).collect();
        let own = |el: &UIElement| el.get_native_window_handle().map(isize::from).ok().filter(|h| *h != 0);
        for w in windows {
            let Ok(root) = automation.element_from_handle(Handle::from(w.handle)) else { continue };
            let mut stack: Vec<(UIElement, Option<NodeId>, usize)> = vec![(root, None, 0)];
            while let Some((el, parent, depth)) = stack.pop() {
                if out.len() >= MOST {
                    break;
                }
                let node = NodeId(out.len() as u64 + 1);
                out.push((element_of(&el, node, parent, origin), el.clone()));
                if depth >= DEEPEST {
                    continue;
                }
                let mut children = Vec::new();
                let mut child = walker.get_first_child(&el).ok();
                while let Some(c) = child {
                    child = walker.get_next_sibling(&c).ok();
                    if !own(&c).is_some_and(|h| h != w.handle && tops.contains(&h)) {
                        children.push(c);
                    }
                }
                // Last pushed is taken first: children go on in reverse, so they come out in order.
                for c in children.into_iter().rev() {
                    stack.push((c, Some(node), depth + 1));
                }
            }
        }
        Ok(out)
    }

    fn element_of(el: &UIElement, node: NodeId, parent: Option<NodeId>, origin: (i32, i32)) -> Element {
        let non_empty = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let role = role_of(el.get_control_type().map(|c| c as i32).unwrap_or(0));
        let rect = el
            .get_bounding_rectangle()
            .map(|r| Rect {
                x: f64::from(r.get_left() - origin.0),
                y: f64::from(r.get_top() - origin.1),
                width: f64::from(r.get_width()),
                height: f64::from(r.get_height()),
            })
            .unwrap_or_default();
        let password = el.is_password().unwrap_or(false);
        let value_pattern = el.get_pattern::<UIValuePattern>().ok();
        let value = if password { None } else { non_empty(value_pattern.as_ref().and_then(|p| p.get_value().ok())) };
        let writable = value_pattern.as_ref().is_some_and(|p| !p.is_readonly().unwrap_or(true));
        let toggle = el.get_pattern::<UITogglePattern>().ok();
        let selection = el.get_pattern::<UISelectionItemPattern>().ok();
        let invokable = el.get_pattern::<UIInvokePattern>().is_ok();
        let expandable = el.get_pattern::<UIExpandCollapsePattern>().is_ok();
        let scrollable = el.get_pattern::<UIScrollPattern>().is_ok();
        let mut actions = Vec::new();
        if invokable || toggle.is_some() || selection.is_some() || expandable || role == "button" || writable {
            actions.push("tap".to_string());
            actions.push("doubleTap".to_string());
        }
        if writable {
            actions.push("setText".to_string());
        }
        if scrollable {
            actions.push("scroll".to_string());
        }
        let offscreen = el.is_offscreen().unwrap_or(false);
        Element {
            node,
            parent,
            id: non_empty(el.get_automation_id().ok()),
            role: Some(role.to_string()),
            label: non_empty(el.get_name().ok()),
            value,
            hint: non_empty(el.get_help_text().ok()),
            states: States {
                enabled: el.is_enabled().ok(),
                checked: toggle.and_then(|t| t.get_toggle_state().ok()).map(|s| s == ToggleState::On),
                focused: el.has_keyboard_focus().ok(),
                selected: selection.and_then(|s| s.is_selected().ok()),
                obscured: password.then_some(true),
            },
            rect,
            hidden: offscreen || rect.width <= 0.0 || rect.height <= 0.0,
            actions,
        }
    }

    impl WindowsSystem {
        pub(crate) fn new(started: Arc<Mutex<Vec<u32>>>) -> Result<Self, DriverError> {
            rehearse_process::see_real_pixels();
            let (shot, origin) = rehearse_process::capture_screen().map_err(failed)?;
            let hello = Hello {
                driver: "uiautomation".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocols: vec![PROTOCOL.into()],
                platform: "windows".into(),
                locale: None,
                screen: Size { width: f64::from(shot.width), height: f64::from(shot.height), scale: 1.0 },
                abilities: vec![Ability::Tree, Ability::Act, Ability::Screenshot],
                actions: ["tap", "doubleTap", "setText", "type", "erase", "scroll", "key"].map(String::from).to_vec(),
            };
            let (events, _) = broadcast::channel(16);
            Ok(Self { hello, started, origin, last: Mutex::new(Vec::new()), events })
        }

        fn pids(&self) -> Vec<u32> {
            lock(&self.started).clone()
        }

        /// The element `node` of the tree as it is now, if it is still where the last tree saw it.
        async fn act_on<T: Send + 'static>(
            &self,
            node: NodeId,
            f: impl FnOnce(&UIAutomation, &UIElement, &[(Element, UIElement)]) -> Result<T, DriverError> + Send + 'static,
        ) -> Result<T, DriverError> {
            let was = lock(&self.last).get((node.0 as usize).wrapping_sub(1)).copied();
            let (pids, origin) = (self.pids(), self.origin);
            on_uia(move |a| {
                let now = walk(a, &pids, origin)?;
                let i = (node.0 as usize).wrapping_sub(1);
                match (now.get(i), was) {
                    (Some((e, el)), Some(r)) if e.rect == r => f(a, el, &now),
                    _ => Err(DriverError::new(
                        ErrorCode::StaleRef,
                        "that element is no longer on screen: the screen changed",
                    )),
                }
            })
            .await
        }

        /// Keystrokes to the app: its window brought in front, and each key sent
        /// only while one of its windows is still there.
        async fn keys(&self, keys: Keys) -> Result<(), DriverError> {
            let pids = self.pids();
            on_uia(move |a| {
                app_in_front(a, &pids)?;
                // Only when nothing of the app's has the keyboard: else that keeps it.
                let focused = a.get_focused_element().and_then(|f| f.get_process_id()).ok();
                if !focused.is_some_and(|p| pids.contains(&p)) {
                    if let Some(w) = rehearse_process::windows_of(&pids).first() {
                        if let Ok(el) = a.element_from_handle(Handle::from(w.handle)) {
                            let _ = el.set_focus();
                        }
                    }
                }
                send(&keys, &pids)
            })
            .await
        }

        fn at(&self, p: rehearse_protocol::Point) -> Point {
            Point::new(p.x.round() as i32 + self.origin.0, p.y.round() as i32 + self.origin.1)
        }
    }

    /// What goes to the keyboard.
    enum Keys {
        /// Words, each character as typed.
        Text(String),
        /// Backspaces.
        Back(u32),
        /// One key or chord, in the keyboard's own spelling (`{CTRL}(a)`).
        Chord(String),
    }

    /// Whether the window in front is one of the app's: the only window keys may go to.
    fn app_has_front(pids: &[u32]) -> bool {
        let Some(front) = rehearse_process::foreground_window() else { return false };
        rehearse_process::windows_of(pids).iter().any(|w| w.handle == front)
    }

    const NOT_IN_FRONT: &str = "an outside driver on a desktop types into the window in front, so it needs \
        the desktop to itself while it types; the in-app driver (`rehearse_driver`) types into the app alone";

    /// Puts one of the app's windows in front, or fails: keys sent with another
    /// program's window in front would go to that program (a terminal, say), and
    /// the step would pass with nothing typed into the app.
    fn app_in_front(a: &UIAutomation, pids: &[u32]) -> Result<(), DriverError> {
        if app_has_front(pids) {
            return Ok(());
        }
        let Some(w) = rehearse_process::windows_of(pids).first().copied() else {
            return Err(DriverError::new(ErrorCode::Unsupported, "the app shows no window to type into"));
        };
        rehearse_process::bring_to_front(w.handle);
        if !app_has_front(pids) {
            // UI Automation's focus may move the front where the call above may not.
            if let Ok(el) = a.element_from_handle(Handle::from(w.handle)) {
                let _ = el.set_focus();
            }
        }
        if !app_has_front(pids) {
            return Err(DriverError::new(
                ErrorCode::Unsupported,
                format!(
                    "another program's window is in front, and Windows would not bring the app's forward: \
                     nothing was typed. {NOT_IN_FRONT}"
                ),
            ));
        }
        Ok(())
    }

    /// Sends `keys` one at a time, each only while the app's window is in front.
    fn send(keys: &Keys, pids: &[u32]) -> Result<(), DriverError> {
        let k = Keyboard::new().interval(10);
        let units: Vec<(String, bool)> = match keys {
            Keys::Text(t) => t.chars().map(|c| (c.to_string(), true)).collect(),
            Keys::Back(n) => (0..*n).map(|_| ("{BACK}".to_string(), false)).collect(),
            Keys::Chord(c) => vec![(c.clone(), false)],
        };
        for (i, (unit, text)) in units.iter().enumerate() {
            if !app_has_front(pids) {
                return Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!(
                        "another program's window came in front after {i} of {} keys: the rest were not sent. \
                         {NOT_IN_FRONT}",
                        units.len()
                    ),
                ));
            }
            if *text { k.send_text(unit) } else { k.send_keys(unit) }.map_err(failed)?;
        }
        Ok(())
    }

    /// A tap as a person means it, through the element's own pattern when it
    /// has one, else a click at its centre.
    fn press(el: &UIElement) -> Result<(), DriverError> {
        if let Ok(p) = el.get_pattern::<UIInvokePattern>() {
            return p.invoke().map_err(failed);
        }
        if let Ok(p) = el.get_pattern::<UITogglePattern>() {
            return p.toggle().map_err(failed);
        }
        if let Ok(p) = el.get_pattern::<UISelectionItemPattern>() {
            return p.select().map_err(failed);
        }
        if let Ok(p) = el.get_pattern::<UIExpandCollapsePattern>() {
            return match p.get_state() {
                Ok(ExpandCollapseState::Expanded) => p.collapse(),
                _ => p.expand(),
            }
            .map_err(failed);
        }
        el.click().map_err(failed)
    }

    #[async_trait]
    impl Driver for WindowsSystem {
        fn hello(&self) -> &Hello {
            &self.hello
        }

        async fn tree(&self) -> Result<Tree, DriverError> {
            let (pids, origin) = (self.pids(), self.origin);
            let elements: Vec<Element> =
                on_uia(move |a| Ok(walk(a, &pids, origin)?.into_iter().map(|(e, _)| e).collect())).await?;
            *lock(&self.last) = elements.iter().map(|e| e.rect).collect();
            Ok(Tree { elements, settled: false, origin: None })
        }

        async fn act(&self, action: Action) -> Result<(), DriverError> {
            match action {
                Action::Tap { node: Some(node), .. } => self.act_on(node, |_, el, _| press(el)).await,
                Action::Tap { node: None, point: Some(p) } => {
                    let at = self.at(p);
                    on_uia(move |_| Mouse::new().move_time(0).click(&at).map_err(failed)).await
                }
                Action::DoubleTap { node: Some(node), .. } => {
                    self.act_on(node, |_, el, _| el.double_click().map_err(failed)).await
                }
                Action::DoubleTap { node: None, point: Some(p) } => {
                    let at = self.at(p);
                    on_uia(move |_| Mouse::new().move_time(0).double_click(&at).map_err(failed)).await
                }
                Action::SetText { node, text } => {
                    let pids = self.pids();
                    self.act_on(node, move |a, el, _| {
                        if let Ok(p) = el.get_pattern::<UIValuePattern>() {
                            if !p.is_readonly().unwrap_or(true) && p.set_value(&text).is_ok() {
                                // A field that took the value says so; one that only claims it is typed into below.
                                let hidden = el.is_password().unwrap_or(false);
                                if hidden || p.get_value().is_ok_and(|v| v == text) {
                                    return Ok(());
                                }
                            }
                        }
                        // No value to set, or one the field won't take (Flutter's offer the pattern
                        // and refuse it): focused, its words selected, and typed over.
                        app_in_front(a, &pids)?;
                        el.set_focus().map_err(failed)?;
                        send(&Keys::Chord("{CTRL}(a){DEL}".into()), &pids)?;
                        send(&Keys::Text(text), &pids)
                    })
                    .await
                }
                Action::Type { text } => self.keys(Keys::Text(text)).await,
                Action::Erase { count } => self.keys(Keys::Back(count.clamp(1, 500))).await,
                Action::Key { key } => self.keys(Keys::Chord(keys_for(&key)?)).await,
                Action::Scroll { node, direction } => {
                    let amounts = match direction {
                        Direction::Down => (ScrollAmount::NoAmount, ScrollAmount::LargeIncrement),
                        Direction::Up => (ScrollAmount::NoAmount, ScrollAmount::LargeDecrement),
                        Direction::Right => (ScrollAmount::LargeIncrement, ScrollAmount::NoAmount),
                        Direction::Left => (ScrollAmount::LargeDecrement, ScrollAmount::NoAmount),
                    };
                    let scroll = move |els: &[(Element, UIElement)], from: Option<usize>| {
                        // The element, else the nearest of its containers that scrolls; with none named, the first that does.
                        let mut at = from;
                        while let Some(i) = at {
                            if let Ok(p) = els[i].1.get_pattern::<UIScrollPattern>() {
                                return p.scroll(amounts.0, amounts.1).map_err(failed);
                            }
                            at = els[i].0.parent.map(|n| n.0 as usize - 1);
                        }
                        if from.is_none() {
                            if let Some(p) = els.iter().find_map(|(_, el)| el.get_pattern::<UIScrollPattern>().ok()) {
                                return p.scroll(amounts.0, amounts.1).map_err(failed);
                            }
                        }
                        Err(DriverError::new(ErrorCode::Unsupported, "nothing there scrolls"))
                    };
                    match node {
                        Some(n) => self.act_on(n, move |_, _, els| scroll(els, Some(n.0 as usize - 1))).await,
                        None => {
                            let (pids, origin) = (self.pids(), self.origin);
                            on_uia(move |a| scroll(&walk(a, &pids, origin)?, None)).await
                        }
                    }
                }
                Action::HideKeyboard | Action::SetClipboard { .. } | Action::Paste => Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!("`{}` is the app's: give the step its app with `on:`, not `system:`", action.name()),
                )),
                other => Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!("`{}` can't be done on Windows' own screens", other.name()),
                )),
            }
        }

        async fn settle(&self, _budget: Duration) -> Result<bool, DriverError> {
            Ok(true)
        }

        /// The screen as it shows, the app's windows and their dialogs only: the rest black.
        async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
            let pids = self.pids();
            tokio::task::spawn_blocking(move || {
                let (mut shot, origin) = rehearse_process::capture_screen().map_err(failed)?;
                let rects: Vec<(i32, i32, i32, i32)> = rehearse_process::windows_of(&pids)
                    .iter()
                    .map(|w| (w.rect.0 - origin.0, w.rect.1 - origin.1, w.rect.2 - origin.0, w.rect.3 - origin.1))
                    .collect();
                keep_only(&mut shot.rgb, shot.width, shot.height, &rects);
                let mut png = Vec::new();
                let mut e = png::Encoder::new(&mut png, shot.width, shot.height);
                e.set_color(png::ColorType::Rgb);
                e.set_depth(png::BitDepth::Eight);
                e.write_header().and_then(|mut w| w.write_image_data(&shot.rgb)).map_err(failed)?;
                Ok(png)
            })
            .await
            .map_err(failed)?
        }

        async fn set_network(&self, _online: bool) -> Result<(), DriverError> {
            Err(DriverError::new(
                ErrorCode::Unsupported,
                "this machine's network is not Rehearse's to cut: `network: offline` on the app cuts the app's own",
            ))
        }

        async fn ping(&self) -> Result<(), DriverError> {
            Ok(())
        }

        fn events(&self) -> broadcast::Receiver<DriverEvent> {
            self.events.subscribe()
        }

        fn is_connected(&self) -> bool {
            true
        }
    }

    /// Real windows on this desktop, which the tests bring in front and type into: run alone, with `--ignored`.
    #[cfg(test)]
    #[allow(clippy::unwrap_used, clippy::panic)]
    mod desktop {
        use std::path::PathBuf;

        use super::*;

        /// A program started for a test, ended when the test is.
        struct Started(std::process::Child);

        impl Drop for Started {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        fn start(exe: &PathBuf) -> (Started, rehearse_process::Window) {
            assert!(exe.is_file(), "{} is not built", exe.display());
            let child = Started(std::process::Command::new(exe).spawn().unwrap());
            for _ in 0..100 {
                if let Some(w) = rehearse_process::windows_of(&[child.0.id()]).first().copied() {
                    return (child, w);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            panic!("{} showed no window", exe.display());
        }

        fn root() -> PathBuf {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
        }

        /// The value of a window's first text field, read by UI Automation.
        fn field_value(window: isize) -> String {
            let a = UIAutomation::new().unwrap();
            let root = a.element_from_handle(Handle::from(window)).unwrap();
            let field = a
                .create_matcher()
                .from(root)
                .control_type(uiautomation::types::ControlType::Edit)
                .timeout(2000)
                .find_first()
                .unwrap();
            field.get_pattern::<UIValuePattern>().unwrap().get_value().unwrap()
        }

        fn focus_field(window: isize) {
            let a = UIAutomation::new().unwrap();
            let root = a.element_from_handle(Handle::from(window)).unwrap();
            let field = a
                .create_matcher()
                .from(root)
                .control_type(uiautomation::types::ControlType::Edit)
                .timeout(2000)
                .find_first()
                .unwrap();
            field.set_focus().unwrap();
        }

        #[tokio::test]
        #[ignore = "brings windows in front and types: needs `cargo build -p plain-windows`, and the desktop to itself"]
        async fn keys_reach_the_app_and_never_another_window_in_front() {
            let exe = root().join("target/debug/plain-windows.exe");
            let (app, app_window) = start(&exe);
            let (_other, other_window) = start(&exe);
            focus_field(app_window.handle);
            // The other program in front, its own field with the keyboard: where keys would have gone.
            focus_field(other_window.handle);
            assert!(rehearse_process::bring_to_front(other_window.handle), "the other window would not come in front");
            let sys = WindowsSystem::new(Arc::new(Mutex::new(vec![app.0.id()]))).unwrap();
            let typed = sys.act(Action::Type { text: "12".into() }).await;
            assert_eq!(field_value(other_window.handle), "", "keys went to the window in front: {typed:?}");
            match typed {
                Ok(()) => {
                    assert_eq!(rehearse_process::foreground_window(), Some(app_window.handle), "the app came in front")
                }
                Err(e) => {
                    assert!(e.message.contains("another program's window is in front"), "{}", e.message);
                    return;
                }
            }
            // A plain Win32 window doesn't give its field the keyboard back when it comes in front,
            // so a flow taps the field first; with the field focused, the keys are the field's.
            focus_field(app_window.handle);
            sys.act(Action::Type { text: "34".into() }).await.unwrap();
            assert_eq!(field_value(app_window.handle), "34", "the app's field took the keys");
            assert_eq!(field_value(other_window.handle), "", "and the other window none");
        }

        #[tokio::test]
        #[ignore = "starts the example app's Windows build and types: needs `cargo xtask driver`, and the desktop to itself"]
        async fn set_text_types_where_a_flutter_field_refuses_its_value() {
            let exe =
                root().join("packages/rehearse_driver/example/build/windows/x64/runner/Release/rehearse_example.exe");
            let (app, _) = start(&exe);
            let sys = WindowsSystem::new(Arc::new(Mutex::new(vec![app.0.id()]))).unwrap();
            // Flutter draws its first frame a moment after the window shows.
            let mut field = None;
            for _ in 0..50 {
                let tree = sys.tree().await.unwrap();
                field = tree.elements.into_iter().find(|e| e.role.as_deref() == Some("textField"));
                if field.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let field = field.expect("the example shows a text field");
            // The example's PIN: four digits, which the field takes and shows.
            sys.act(Action::SetText { node: field.node, text: "1234".into() }).await.unwrap();
            let mut now = None;
            for _ in 0..20 {
                let tree = sys.tree().await.unwrap();
                now = tree.elements.iter().find(|e| e.rect == field.rect).and_then(|e| e.value.clone());
                if now.as_deref() == Some("1234") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert_eq!(now.as_deref(), Some("1234"), "the field shows what was set");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_chords() {
        assert_eq!(keys_for("enter").unwrap(), "{ENTER}");
        assert_eq!(keys_for("Escape").unwrap(), "{ESC}");
        assert_eq!(keys_for("ctrl+a").unwrap(), "{CTRL}(a)");
        assert_eq!(keys_for("alt+f4").unwrap(), "{ALT}({F4})");
        assert_eq!(keys_for("ctrl+shift+s").unwrap(), "{CTRL}{SHIFT}(s)");
        assert_eq!(keys_for("lock").unwrap_err().code, ErrorCode::Unsupported);
    }

    #[test]
    fn roles_from_control_types() {
        assert_eq!(role_of(50000), "button");
        assert_eq!(role_of(50004), "textField");
        assert_eq!(role_of(50003), "comboBox");
        assert_eq!(role_of(50032), "window");
        assert_eq!(role_of(1), "group");
    }

    #[test]
    fn only_the_apps_windows_are_kept_in_the_picture() {
        // 4x2, all white; one window covers x 1..3 of the top row.
        let mut rgb = vec![255u8; 4 * 2 * 3];
        keep_only(&mut rgb, 4, 2, &[(1, 0, 3, 1)]);
        let px = |x: usize, y: usize| rgb[(y * 4 + x) * 3];
        assert_eq!([px(0, 0), px(1, 0), px(2, 0), px(3, 0)], [0, 255, 255, 0]);
        assert_eq!([px(0, 1), px(1, 1), px(2, 1), px(3, 1)], [0, 0, 0, 0]);
    }
}
