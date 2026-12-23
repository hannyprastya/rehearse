//! The macOS outside driver: an app's windows (its sheets and alerts among
//! them) read through the accessibility API, as VoiceOver reads them, and
//! acted on through it where an element offers an action of its own (press,
//! focus, a value), else with the mouse and keyboard. It is the driver of an
//! app with `driver: outside`, and of `system:` steps.
//!
//! The process that runs it needs the Accessibility permission (System
//! Settings › Privacy & Security › Accessibility, for the terminal that runs
//! `rehearse`), and its pictures the Screen Recording one.
//!
//! It answers the same calls as an app's driver, with fewer abilities: no
//! settling (the core polls its tree instead).

#[cfg(any(target_os = "macos", test))]
use rehearse_ports::DriverError;
#[cfg(any(target_os = "macos", test))]
use rehearse_protocol::ErrorCode;

/// An accessibility role (and subrole) as the role every driver reports.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn role_of(role: &str, subrole: &str) -> &'static str {
    match (role, subrole) {
        (_, "AXSwitch") => "switch",
        (_, "AXTabButton") => "tab",
        ("AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXIncrementor", _) => "button",
        ("AXTextField" | "AXTextArea" | "AXSearchField" | "AXSecureTextField", _) => "textField",
        ("AXComboBox" | "AXPopUpButton", _) => "comboBox",
        ("AXCheckBox", _) => "checkbox",
        ("AXRadioButton", _) => "radio",
        ("AXSlider", _) => "slider",
        ("AXImage", _) => "image",
        ("AXStaticText", _) => "text",
        ("AXLink", _) => "link",
        ("AXHeading", _) => "header",
        ("AXList" | "AXTable" | "AXOutline" | "AXScrollArea" | "AXBrowser" | "AXCollection", _) => "list",
        ("AXRow" | "AXCell", _) => "listItem",
        ("AXMenuItem" | "AXMenuBarItem", _) => "menuItem",
        ("AXWindow" | "AXSheet" | "AXDialog", _) => "window",
        _ => "group",
    }
}

/// A key a flow names (`enter`, `cmd+a`), as the Mac's virtual key code and
/// the modifier flags held with it.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn key_of(chord: &str) -> Result<(u16, u64), DriverError> {
    let parts: Vec<String> = chord.split('+').map(|p| p.trim().to_lowercase()).collect();
    let Some((last, held)) = parts.split_last() else {
        return Err(DriverError::new(ErrorCode::BadFlow, "an empty key"));
    };
    let mut flags = 0u64;
    for h in held {
        flags |= match h.as_str() {
            "shift" => 0x2_0000,
            "ctrl" | "control" => 0x4_0000,
            "alt" | "option" | "opt" => 0x8_0000,
            "cmd" | "command" | "meta" => 0x10_0000,
            other => {
                return Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!("`{other}` is not a key held in a chord: shift, ctrl, alt, cmd"),
                ));
            }
        };
    }
    let code = match last.as_str() {
        "enter" | "return" => 36,
        "tab" => 48,
        "space" => 49,
        "backspace" => 51,
        "escape" | "esc" => 53,
        "delete" | "del" => 117,
        "home" => 115,
        "end" => 119,
        "pageup" => 116,
        "pagedown" => 121,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        one if one.chars().count() == 1 => {
            let c = one.chars().next().unwrap_or(' ');
            const LETTERS: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            match LETTERS.find(c).filter(|_| c != '_') {
                Some(i) => i as u16,
                None if c == '`' => 50,
                None => {
                    return Err(DriverError::new(
                        ErrorCode::Unsupported,
                        format!("`{last}` is not a key a Mac's keyboard has"),
                    ));
                }
            }
        }
        other => {
            return Err(DriverError::new(
                ErrorCode::Unsupported,
                format!(
                    "`{other}` is not a key the Mac takes: enter, tab, escape, backspace, delete, space, home, \
                     end, pageUp, pageDown, up, down, left, right, f1 to f12, a letter or a digit, and chords \
                     such as cmd+a"
                ),
            ));
        }
    };
    Ok((code, flags))
}

#[cfg(target_os = "macos")]
pub(crate) use mac::{MacSystem, capture_window, resize};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::string::CFString;
    use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex, CFArrayRef};
    use core_foundation_sys::base::{CFGetTypeID, CFRelease, CFRetain, CFTypeRef};
    use core_foundation_sys::number::{
        CFBooleanGetTypeID, CFBooleanGetValue, CFBooleanRef, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef,
        kCFBooleanTrue, kCFNumberFloat64Type,
    };
    use core_foundation_sys::string::CFStringGetTypeID;
    use rehearse_ports::{Driver, DriverError};
    use rehearse_protocol::{
        Ability, Action, Direction, DriverEvent, Element, ErrorCode, Hello, NodeId, PROTOCOL, Point, Rect, Size,
        States, Tree,
    };
    use tokio::sync::broadcast;

    use super::{key_of, role_of};
    use crate::lock;

    /// The most elements one tree holds, and how deep it goes.
    const MOST: usize = 3000;
    const DEEPEST: usize = 40;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    type AXUIElementRef = *const c_void;
    type CGEventRef = *mut c_void;

    const AX_VALUE_CGPOINT: u32 = 1;
    const AX_VALUE_CGSIZE: u32 = 2;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXIsProcessTrusted() -> bool;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementCopyAttributeValue(el: AXUIElementRef, attr: CFTypeRef, value: *mut CFTypeRef) -> i32;
        fn AXUIElementSetAttributeValue(el: AXUIElementRef, attr: CFTypeRef, value: CFTypeRef) -> i32;
        fn AXUIElementPerformAction(el: AXUIElementRef, action: CFTypeRef) -> i32;
        fn AXUIElementCopyActionNames(el: AXUIElementRef, names: *mut CFArrayRef) -> i32;
        fn AXUIElementSetMessagingTimeout(el: AXUIElementRef, seconds: f32) -> i32;
        fn AXUIElementGetTypeID() -> usize;
        fn AXValueGetTypeID() -> usize;
        fn AXValueGetType(value: CFTypeRef) -> u32;
        fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
        fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGDisplayCopyDisplayMode(display: u32) -> CFTypeRef;
        fn CGDisplayModeGetPixelWidth(mode: CFTypeRef) -> usize;
        fn CGDisplayModeGetWidth(mode: CFTypeRef) -> usize;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
        fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: CGPoint, button: u32) -> CGEventRef;
        fn CGEventCreateKeyboardEvent(source: *const c_void, code: u16, down: bool) -> CGEventRef;
        fn CGEventCreateScrollWheelEvent(source: *const c_void, units: u32, count: u32, wheel1: i32, ...)
        -> CGEventRef;
        fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: usize, text: *const u16);
        fn CGEventSetFlags(event: CGEventRef, flags: u64);
        fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
        fn CGEventSetLocation(event: CGEventRef, at: CGPoint);
        fn CGEventPost(tap: u32, event: CGEventRef);
        fn CGEventPostToPid(pid: i32, event: CGEventRef);
    }

    const MOUSE_DOWN: u32 = 1;
    const MOUSE_UP: u32 = 2;
    const MOUSE_MOVED: u32 = 5;
    const MOUSE_DRAGGED: u32 = 6;
    const CLICK_STATE: u32 = 1;
    const HID_TAP: u32 = 0;
    const SCROLL_PIXELS: u32 = 0;

    /// A Core Foundation object this side holds, let go of when dropped.
    struct Owned(CFTypeRef);

    impl Owned {
        /// One the call that gave it made: ours to release.
        fn created(r: CFTypeRef) -> Option<Self> {
            (!r.is_null()).then_some(Self(r))
        }

        /// One inside another (an array's item): kept, so it outlives the array.
        fn retained(r: CFTypeRef) -> Option<Self> {
            (!r.is_null()).then(|| Self(unsafe { CFRetain(r) }))
        }

        fn type_id(&self) -> usize {
            unsafe { CFGetTypeID(self.0) }
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) }
        }
    }

    fn name(s: &str) -> CFString {
        CFString::new(s)
    }

    /// An element of an app's accessibility tree.
    struct Ax(Owned);

    impl Ax {
        fn app(pid: u32) -> Option<Ax> {
            let el = Owned::created(unsafe { AXUIElementCreateApplication(pid as i32) })?;
            unsafe { AXUIElementSetMessagingTimeout(el.0, 2.0) };
            Some(Ax(el))
        }

        fn get(&self, attr: &str) -> Option<Owned> {
            let mut out: CFTypeRef = std::ptr::null();
            let err = unsafe { AXUIElementCopyAttributeValue(self.0.0, name(attr).as_CFTypeRef(), &mut out) };
            if err == 0 { Owned::created(out) } else { None }
        }

        fn text(&self, attr: &str) -> Option<String> {
            let v = self.get(attr)?;
            text_of(&v).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
        }

        fn flag(&self, attr: &str) -> Option<bool> {
            let v = self.get(attr)?;
            (v.type_id() == unsafe { CFBooleanGetTypeID() }).then(|| unsafe { CFBooleanGetValue(v.0 as CFBooleanRef) })
        }

        fn elements(&self, attr: &str) -> Vec<Ax> {
            let Some(v) = self.get(attr) else { return Vec::new() };
            if v.type_id() != unsafe { CFArrayGetTypeID() } {
                return Vec::new();
            }
            let array = v.0 as CFArrayRef;
            let n = unsafe { CFArrayGetCount(array) };
            (0..n)
                .filter_map(|i| Owned::retained(unsafe { CFArrayGetValueAtIndex(array, i) }))
                .filter(|o| o.type_id() == unsafe { AXUIElementGetTypeID() })
                .map(Ax)
                .collect()
        }

        fn point(&self, attr: &str, kind: u32) -> Option<(f64, f64)> {
            let v = self.get(attr)?;
            if v.type_id() != unsafe { AXValueGetTypeID() } || unsafe { AXValueGetType(v.0) } != kind {
                return None;
            }
            let mut out = CGPoint::default();
            unsafe { AXValueGetValue(v.0, kind, (&raw mut out).cast()) }.then_some((out.x, out.y))
        }

        /// Where it is on the screen, in points.
        fn frame(&self) -> Option<CGRect> {
            let (x, y) = self.point("AXPosition", AX_VALUE_CGPOINT)?;
            let (width, height) = self.point("AXSize", AX_VALUE_CGSIZE)?;
            Some(CGRect { origin: CGPoint { x, y }, size: CGSize { width, height } })
        }

        fn actions(&self) -> Vec<String> {
            let mut out: CFArrayRef = std::ptr::null();
            if unsafe { AXUIElementCopyActionNames(self.0.0, &mut out) } != 0 {
                return Vec::new();
            }
            let Some(array) = Owned::created(out as CFTypeRef) else { return Vec::new() };
            let n = unsafe { CFArrayGetCount(array.0 as CFArrayRef) };
            (0..n)
                .filter_map(|i| Owned::retained(unsafe { CFArrayGetValueAtIndex(array.0 as CFArrayRef, i) }))
                .filter_map(|o| text_of(&o))
                .collect()
        }

        fn set(&self, attr: &str, value: CFTypeRef) -> bool {
            unsafe { AXUIElementSetAttributeValue(self.0.0, name(attr).as_CFTypeRef(), value) == 0 }
        }

        fn set_true(&self, attr: &str) -> bool {
            self.set(attr, unsafe { kCFBooleanTrue } as CFTypeRef)
        }

        fn perform(&self, action: &str) -> bool {
            unsafe { AXUIElementPerformAction(self.0.0, name(action).as_CFTypeRef()) == 0 }
        }
    }

    /// A string, or a number or a yes/no as the words a person reads.
    fn text_of(v: &Owned) -> Option<String> {
        let id = v.type_id();
        if id == unsafe { CFStringGetTypeID() } {
            let s = unsafe { CFType::wrap_under_get_rule(v.0) };
            return s.downcast::<CFString>().map(|s| s.to_string());
        }
        if id == unsafe { CFNumberGetTypeID() } {
            let mut n = 0f64;
            let ok = unsafe { CFNumberGetValue(v.0 as CFNumberRef, kCFNumberFloat64Type, (&raw mut n).cast()) };
            return ok
                .then(|| if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { n.to_string() });
        }
        None
    }

    fn failed(e: impl std::fmt::Display) -> DriverError {
        DriverError::new(ErrorCode::Internal, format!("the accessibility API: {e}"))
    }

    const NOT_TRUSTED: &str = "the accessibility API needs this Mac's permission: System Settings › Privacy & \
        Security › Accessibility, turned on for the terminal (or the app) that runs `rehearse`";

    /// The main display: its size in pixels, and how many pixels a point is.
    fn display() -> (f64, f64, f64) {
        let id = unsafe { CGMainDisplayID() };
        let bounds = unsafe { CGDisplayBounds(id) };
        // A Retina display draws two pixels (or more) to a point: its mode says how many.
        let scale = Owned::created(unsafe { CGDisplayCopyDisplayMode(id) })
            .map(|m| {
                let (pixels, points) = unsafe { (CGDisplayModeGetPixelWidth(m.0), CGDisplayModeGetWidth(m.0)) };
                if points > 0 { pixels as f64 / points as f64 } else { 1.0 }
            })
            .unwrap_or(1.0)
            .max(1.0);
        (bounds.size.width * scale, bounds.size.height * scale, scale)
    }

    /// The windows of these processes that show, back to front: each one's number and its
    /// frame on the screen, in points. A sheet or an alert is a window of its own.
    fn windows_of(pids: &[u32]) -> Vec<(u32, CGRect)> {
        const ON_SCREEN_ONLY: u32 = 1;
        let Some(list) = Owned::created(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0) } as CFTypeRef) else {
            return Vec::new();
        };
        let array = list.0 as CFArrayRef;
        let mut out = Vec::new();
        for i in 0..unsafe { CFArrayGetCount(array) } {
            let info = unsafe { CFArrayGetValueAtIndex(array, i) };
            let number = |dict: CFTypeRef, key: &str| -> Option<f64> {
                let v = unsafe {
                    core_foundation_sys::dictionary::CFDictionaryGetValue(dict as _, name(key).as_CFTypeRef())
                };
                let v = Owned::retained(v)?;
                (v.type_id() == unsafe { CFNumberGetTypeID() }).then(|| {
                    let mut n = 0f64;
                    unsafe { CFNumberGetValue(v.0 as CFNumberRef, kCFNumberFloat64Type, (&raw mut n).cast()) };
                    n
                })
            };
            let owner = number(info, "kCGWindowOwnerPID").map(|p| p as u32);
            if !owner.is_some_and(|p| pids.contains(&p)) {
                continue;
            }
            let Some(id) = number(info, "kCGWindowNumber") else { continue };
            let bounds = unsafe {
                core_foundation_sys::dictionary::CFDictionaryGetValue(info as _, name("kCGWindowBounds").as_CFTypeRef())
            };
            if bounds.is_null() {
                continue;
            }
            let (Some(x), Some(y), Some(width), Some(height)) =
                (number(bounds, "X"), number(bounds, "Y"), number(bounds, "Width"), number(bounds, "Height"))
            else {
                continue;
            };
            out.push((id as u32, CGRect { origin: CGPoint { x, y }, size: CGSize { width, height } }));
        }
        // The list is front to back: painted the other way, the front one ends on top.
        out.reverse();
        out
    }

    /// One element read, with what it offers, and the element itself to act on.
    struct Seen {
        element: Element,
        ax: Ax,
        ax_actions: Vec<String>,
    }

    /// Every element of these apps' windows, front window first, in tree order. A group that
    /// holds nothing of its own (no words, no id, nothing to do) is left out, its children
    /// taken into its parent, as the in-app drivers leave such nodes out.
    fn walk(pids: &[u32], scale: f64) -> Vec<Seen> {
        let mut out: Vec<Seen> = Vec::new();
        for &pid in pids {
            let Some(app) = Ax::app(pid) else { continue };
            let mut stack: Vec<(Ax, Option<NodeId>, usize)> =
                app.elements("AXWindows").into_iter().rev().map(|w| (w, None, 0)).collect();
            while let Some((el, parent, depth)) = stack.pop() {
                if out.len() >= MOST {
                    return out;
                }
                let seen = see(&el, NodeId(out.len() as u64 + 1), parent, scale);
                let children = if depth < DEEPEST { el.elements("AXChildren") } else { Vec::new() };
                let me = match seen {
                    Some((element, ax_actions)) => {
                        let node = element.node;
                        out.push(Seen { element, ax: el, ax_actions });
                        Some(node)
                    }
                    None => parent,
                };
                for c in children.into_iter().rev() {
                    stack.push((c, me, depth + 1));
                }
            }
        }
        out
    }

    /// An element as every driver reports it; none for a group that holds nothing of its own.
    fn see(el: &Ax, node: NodeId, parent: Option<NodeId>, scale: f64) -> Option<(Element, Vec<String>)> {
        let ax_role = el.text("AXRole").unwrap_or_default();
        let subrole = el.text("AXSubrole").unwrap_or_default();
        let role = role_of(&ax_role, &subrole);
        // An id the app gave; not one a framework made up from its own types (SwiftUI's windows).
        let id = el.text("AXIdentifier").filter(|i| !i.starts_with('_') && !i.contains('<'));
        let secret = ax_role == "AXSecureTextField" || subrole == "AXSecureTextField";
        let field = matches!(role, "textField" | "comboBox" | "slider");
        let raw_value = if secret { None } else { el.text("AXValue") };
        let label = el
            .text("AXTitle")
            .or_else(|| el.text("AXDescription"))
            .or_else(|| if role == "text" { raw_value.clone() } else { None })
            // A window's own buttons have no words but what they are: "close button".
            .or_else(|| if role == "button" { el.text("AXRoleDescription") } else { None });
        let value = match role {
            _ if field => raw_value,
            "checkbox" | "switch" | "radio" | "text" | "window" | "group" | "list" | "listItem" => None,
            _ => raw_value,
        };
        let actions = el.actions();
        let pressable = actions.iter().any(|a| a == "AXPress" || a == "AXPick" || a == "AXConfirm");
        if role == "group" && label.is_none() && value.is_none() && id.is_none() && !pressable {
            return None;
        }
        let rect = el
            .frame()
            .map(|f| Rect {
                x: f.origin.x * scale,
                y: f.origin.y * scale,
                width: f.size.width * scale,
                height: f.size.height * scale,
            })
            .unwrap_or_default();
        let checked = match role {
            "checkbox" | "switch" | "radio" => el.text("AXValue").map(|v| v == "1"),
            _ => None,
        };
        let mut acts = Vec::new();
        if pressable || matches!(role, "button" | "textField" | "comboBox" | "checkbox" | "switch" | "radio" | "link") {
            acts.extend(["tap", "doubleTap", "longPress"].map(String::from));
        }
        if role == "textField" {
            acts.push("setText".into());
        }
        if ax_role == "AXScrollArea" {
            acts.push("scroll".into());
        }
        let element = Element {
            node,
            parent,
            id,
            role: Some(role.to_string()),
            label,
            value,
            hint: el.text("AXPlaceholderValue").or_else(|| el.text("AXHelp")),
            states: States {
                enabled: el.flag("AXEnabled"),
                checked,
                focused: el.flag("AXFocused").filter(|f| *f),
                selected: el.flag("AXSelected").filter(|s| *s),
                obscured: secret.then_some(true),
            },
            rect,
            hidden: rect.width <= 0.0 || rect.height <= 0.0,
            actions: acts,
        };
        Some((element, actions))
    }

    /// Runs `f` on a thread of its own: the accessibility API's calls wait on the app.
    async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> Result<T, DriverError> + Send + 'static,
    ) -> Result<T, DriverError> {
        tokio::task::spawn_blocking(f).await.map_err(failed)?
    }

    fn post(event: CGEventRef, to: Option<u32>) {
        if event.is_null() {
            return;
        }
        unsafe {
            match to {
                Some(pid) => CGEventPostToPid(pid as i32, event),
                None => CGEventPost(HID_TAP, event),
            }
            CFRelease(event as CFTypeRef);
        }
    }

    fn mouse(kind: u32, at: CGPoint, clicks: i64) {
        let e = unsafe { CGEventCreateMouseEvent(std::ptr::null(), kind, at, 0) };
        if !e.is_null() && clicks > 0 {
            unsafe { CGEventSetIntegerValueField(e, CLICK_STATE, clicks) };
        }
        post(e, None);
    }

    fn click(at: CGPoint, times: i64) {
        mouse(MOUSE_MOVED, at, 0);
        for n in 1..=times {
            mouse(MOUSE_DOWN, at, n);
            mouse(MOUSE_UP, at, n);
        }
    }

    fn key(pid: u32, code: u16, flags: u64) {
        for down in [true, false] {
            let e = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), code, down) };
            if !e.is_null() {
                unsafe { CGEventSetFlags(e, flags) };
            }
            post(e, Some(pid));
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Words as typed, a character at a time, in any language: each key event carries its text.
    fn type_text(pid: u32, text: &str) {
        for c in text.chars() {
            let units: Vec<u16> = c.encode_utf16(&mut [0; 2]).to_vec();
            for down in [true, false] {
                let e = unsafe { CGEventCreateKeyboardEvent(std::ptr::null(), 0, down) };
                if !e.is_null() {
                    unsafe { CGEventKeyboardSetUnicodeString(e, units.len(), units.as_ptr()) };
                }
                post(e, Some(pid));
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// The app in front, so what is typed is its own; or why it would not come.
    fn to_front(pids: &[u32]) -> Result<u32, DriverError> {
        let pid = *pids.first().ok_or_else(|| DriverError::new(ErrorCode::Unsupported, "no app is running"))?;
        let app = Ax::app(pid).ok_or_else(|| failed("the app is gone"))?;
        if app.flag("AXFrontmost") != Some(true) {
            app.set_true("AXFrontmost");
            for _ in 0..20 {
                if app.flag("AXFrontmost") == Some(true) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // Its windows are drawn in front a moment after it is: before then a click would
            // land on whatever covered them.
            std::thread::sleep(Duration::from_millis(250));
        }
        if app.flag("AXFrontmost") != Some(true) {
            return Err(DriverError::new(
                ErrorCode::Unsupported,
                "the app would not come in front, so nothing was done: keys, and clicks where the app has no \
                 action of its own, go to what is in front",
            ));
        }
        Ok(pid)
    }

    /// Sets a window's size, in points: the app's main window (else its first).
    pub(crate) fn resize(pid: u32, width: u32, height: u32) -> Result<(), String> {
        if !unsafe { AXIsProcessTrusted() } {
            return Err(NOT_TRUSTED.into());
        }
        let app = Ax::app(pid).ok_or("the app is gone")?;
        let window = app
            .get("AXMainWindow")
            .filter(|w| w.type_id() == unsafe { AXUIElementGetTypeID() })
            .map(Ax)
            .or_else(|| app.elements("AXWindows").into_iter().next())
            .ok_or("the app shows no window")?;
        let size = CGSize { width: f64::from(width), height: f64::from(height) };
        let value = Owned::created(unsafe { AXValueCreate(AX_VALUE_CGSIZE, (&raw const size).cast()) })
            .ok_or("can't make the size")?;
        if !window.set("AXSize", value.0) {
            return Err("the window would not take that size".into());
        }
        Ok(())
    }

    #[derive(Debug)]
    pub(crate) struct MacSystem {
        hello: Hello,
        /// The processes of the apps the flow started: whose windows it reads.
        started: Arc<Mutex<Vec<u32>>>,
        /// Pixels to a point, on the main display.
        scale: f64,
        /// The rectangles of the last tree's elements, by node: an element acted on must still be where it was.
        last: Mutex<Vec<Rect>>,
        events: broadcast::Sender<DriverEvent>,
    }

    impl MacSystem {
        pub(crate) fn new(started: Arc<Mutex<Vec<u32>>>) -> Result<Self, DriverError> {
            if !unsafe { AXIsProcessTrusted() } {
                return Err(DriverError::new(ErrorCode::Unsupported, NOT_TRUSTED));
            }
            let (width, height, scale) = display();
            let hello = Hello {
                driver: "accessibility".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocols: vec![PROTOCOL.into()],
                platform: "macos".into(),
                locale: None,
                screen: Size { width, height, scale },
                abilities: vec![Ability::Tree, Ability::Act, Ability::Screenshot],
                actions: ["tap", "doubleTap", "longPress", "swipe", "setText", "type", "erase", "scroll", "key"]
                    .map(String::from)
                    .to_vec(),
            };
            let (events, _) = broadcast::channel(16);
            Ok(Self { hello, started, scale, last: Mutex::new(Vec::new()), events })
        }

        fn pids(&self) -> Vec<u32> {
            lock(&self.started).clone()
        }

        /// A point the protocol gives (the screen's pixels), as the screen's points.
        fn at(&self, p: Point) -> CGPoint {
            CGPoint { x: p.x / self.scale, y: p.y / self.scale }
        }

        /// The element `node` of the tree as it is now, if it is still where the last tree saw it.
        async fn act_on<T: Send + 'static>(
            &self,
            node: NodeId,
            f: impl FnOnce(&Seen, &[Seen], f64) -> Result<T, DriverError> + Send + 'static,
        ) -> Result<T, DriverError> {
            let was = lock(&self.last).get((node.0 as usize).wrapping_sub(1)).copied();
            let (pids, scale) = (self.pids(), self.scale);
            blocking(move || {
                let now = walk(&pids, scale);
                let i = (node.0 as usize).wrapping_sub(1);
                match (now.get(i), was) {
                    (Some(s), Some(r)) if s.element.rect == r => f(s, &now, scale),
                    _ => Err(DriverError::new(
                        ErrorCode::StaleRef,
                        "that element is no longer on screen: the screen changed",
                    )),
                }
            })
            .await
        }
    }

    /// Where an element's middle is, in the screen's points.
    fn middle(s: &Seen, scale: f64) -> CGPoint {
        let r = s.element.rect;
        CGPoint { x: (r.x + r.width / 2.0) / scale, y: (r.y + r.height / 2.0) / scale }
    }

    /// A tap as a person means it: the element's own press where it has one, a field focused,
    /// else a click at its middle.
    fn press(s: &Seen, scale: f64, pids: &[u32]) -> Result<(), DriverError> {
        if s.ax_actions.iter().any(|a| a == "AXPress") && s.ax.perform("AXPress") {
            return Ok(());
        }
        if s.element.role.as_deref() == Some("textField") && s.ax.set_true("AXFocused") {
            return Ok(());
        }
        to_front(pids)?;
        click(middle(s, scale), 1);
        Ok(())
    }

    #[async_trait]
    impl Driver for MacSystem {
        fn hello(&self) -> &Hello {
            &self.hello
        }

        async fn tree(&self) -> Result<Tree, DriverError> {
            let (pids, scale) = (self.pids(), self.scale);
            let elements: Vec<Element> =
                blocking(move || Ok(walk(&pids, scale).into_iter().map(|s| s.element).collect())).await?;
            *lock(&self.last) = elements.iter().map(|e| e.rect).collect();
            Ok(Tree { elements, settled: false, origin: None })
        }

        async fn act(&self, action: Action) -> Result<(), DriverError> {
            let pids = self.pids();
            match action {
                Action::Tap { node: Some(node), .. } => {
                    self.act_on(node, move |s, _, scale| press(s, scale, &pids)).await
                }
                Action::Tap { node: None, point: Some(p) } => {
                    let at = self.at(p);
                    blocking(move || {
                        to_front(&pids)?;
                        click(at, 1);
                        Ok(())
                    })
                    .await
                }
                Action::DoubleTap { node, point } => {
                    let at = match (node, point) {
                        (_, Some(p)) => self.at(p),
                        (Some(n), None) => self.act_on(n, |s, _, scale| Ok(middle(s, scale))).await?,
                        (None, None) => return Err(DriverError::new(ErrorCode::BadFlow, "a tap needs an element")),
                    };
                    blocking(move || {
                        to_front(&pids)?;
                        click(at, 2);
                        Ok(())
                    })
                    .await
                }
                Action::LongPress { node, point, duration_ms } => {
                    let at = match (node, point) {
                        (_, Some(p)) => self.at(p),
                        (Some(n), None) => self.act_on(n, |s, _, scale| Ok(middle(s, scale))).await?,
                        (None, None) => return Err(DriverError::new(ErrorCode::BadFlow, "a press needs an element")),
                    };
                    let hold = Duration::from_millis(duration_ms.unwrap_or(1000));
                    blocking(move || {
                        to_front(&pids)?;
                        mouse(MOUSE_MOVED, at, 0);
                        mouse(MOUSE_DOWN, at, 1);
                        std::thread::sleep(hold);
                        mouse(MOUSE_UP, at, 1);
                        Ok(())
                    })
                    .await
                }
                Action::Swipe { from, to, duration_ms, .. } => {
                    let (from, to) = (self.at(from), self.at(to));
                    blocking(move || {
                        to_front(&pids)?;
                        mouse(MOUSE_MOVED, from, 0);
                        mouse(MOUSE_DOWN, from, 1);
                        let steps: u32 = 10;
                        for i in 1..=steps {
                            let f = f64::from(i) / f64::from(steps);
                            let at = CGPoint { x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f };
                            std::thread::sleep(Duration::from_millis(duration_ms / u64::from(steps)));
                            mouse(MOUSE_DRAGGED, at, 1);
                        }
                        mouse(MOUSE_UP, to, 1);
                        Ok(())
                    })
                    .await
                }
                Action::SetText { node, text } => {
                    self.act_on(node, move |s, _, scale| {
                        let pid = to_front(&pids)?;
                        if !s.ax.set_true("AXFocused") {
                            click(middle(s, scale), 1);
                        }
                        std::thread::sleep(Duration::from_millis(50));
                        // Its words selected and typed over, as a person replaces them.
                        let (a, cmd) = key_of("cmd+a")?;
                        key(pid, a, cmd);
                        let (delete, _) = key_of("backspace")?;
                        key(pid, delete, 0);
                        type_text(pid, &text);
                        Ok(())
                    })
                    .await
                }
                Action::Type { text } => {
                    blocking(move || {
                        let pid = to_front(&pids)?;
                        type_text(pid, &text);
                        Ok(())
                    })
                    .await
                }
                Action::Erase { count } => {
                    blocking(move || {
                        let pid = to_front(&pids)?;
                        let (delete, _) = key_of("backspace")?;
                        for _ in 0..count.clamp(1, 500) {
                            key(pid, delete, 0);
                        }
                        Ok(())
                    })
                    .await
                }
                Action::Key { key: chord } => {
                    let (code, flags) = key_of(&chord)?;
                    blocking(move || {
                        let pid = to_front(&pids)?;
                        key(pid, code, flags);
                        Ok(())
                    })
                    .await
                }
                Action::Scroll { node, direction } => {
                    let (dx, dy) = match direction {
                        Direction::Down => (0.0, 1.0),
                        Direction::Up => (0.0, -1.0),
                        Direction::Right => (1.0, 0.0),
                        Direction::Left => (-1.0, 0.0),
                    };
                    let wheel = move |s: &Seen, scale: f64| {
                        let r = s.element.rect;
                        let (w, h) = (r.width / scale * 0.8, r.height / scale * 0.8);
                        // The wheel turns the other way to the page: down moves what shows up.
                        let e = unsafe {
                            CGEventCreateScrollWheelEvent(
                                std::ptr::null(),
                                SCROLL_PIXELS,
                                2,
                                (-dy * h) as i32,
                                (-dx * w) as i32,
                            )
                        };
                        if !e.is_null() {
                            unsafe { CGEventSetLocation(e, middle(s, scale)) };
                        }
                        post(e, None);
                    };
                    let scrolls = |s: &Seen| s.element.actions.iter().any(|a| a == "scroll");
                    match node {
                        Some(n) => {
                            self.act_on(n, move |s, all, scale| {
                                // The element, else the nearest of its containers that scrolls.
                                let mut at = Some(s);
                                while let Some(x) = at {
                                    if scrolls(x) {
                                        wheel(x, scale);
                                        return Ok(());
                                    }
                                    at = x.element.parent.and_then(|p| all.get(p.0 as usize - 1));
                                }
                                Err(DriverError::new(ErrorCode::Unsupported, "nothing there scrolls"))
                            })
                            .await
                        }
                        None => {
                            let scale = self.scale;
                            blocking(move || {
                                let all = walk(&pids, scale);
                                let largest = all
                                    .iter()
                                    .filter(|s| scrolls(s))
                                    .max_by(|a, b| {
                                        let area = |s: &Seen| s.element.rect.width * s.element.rect.height;
                                        area(a).total_cmp(&area(b))
                                    })
                                    .ok_or_else(|| DriverError::new(ErrorCode::Unsupported, "nothing there scrolls"))?;
                                wheel(largest, scale);
                                Ok(())
                            })
                            .await
                        }
                    }
                }
                Action::HideKeyboard => Ok(()),
                other => Err(DriverError::new(
                    ErrorCode::Unsupported,
                    format!("`{}` can't be done through the Mac's accessibility API", other.name()),
                )),
            }
        }

        async fn settle(&self, _budget: Duration) -> Result<bool, DriverError> {
            Ok(true)
        }

        /// The main display as it shows, the apps' windows only: the rest black.
        async fn screenshot(&self) -> Result<Vec<u8>, DriverError> {
            let (pids, (width, height, scale)) = (self.pids(), display());
            blocking(move || picture(&pids, width as u32, height as u32, scale)).await
        }

        async fn set_network(&self, _online: bool) -> Result<(), DriverError> {
            Err(DriverError::new(
                ErrorCode::Unsupported,
                "this Mac's network is not Rehearse's to cut: `network: offline` on an app with its driver inside \
                 cuts the app's own",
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

    /// The main display as the app's windows show on it, and nothing else: each of its windows
    /// pictured by itself (what another app's window covers included) and put where it is, the
    /// rest black, so another app's words never reach a picture.
    fn picture(pids: &[u32], width: u32, height: u32, scale: f64) -> Result<Vec<u8>, DriverError> {
        let mut canvas = vec![0u8; (width * height * 3) as usize];
        for (id, frame) in windows_of(pids) {
            let file = std::env::temp_dir().join(format!("rehearse-window-{}-{id}.png", std::process::id()));
            let out = std::process::Command::new("screencapture")
                .args(["-x", "-o", "-t", "png", &format!("-l{id}")])
                .arg(&file)
                .output()
                .map_err(failed)?;
            let bytes = std::fs::read(&file);
            let _ = std::fs::remove_file(&file);
            let bytes = match (out.status.success(), bytes) {
                (true, Ok(b)) => b,
                _ => {
                    return Err(failed(format!(
                        "screencapture could not picture the app's window ({}): a locked Mac shows no windows, \
                         and the Screen Recording permission (System Settings › Privacy & Security), for the \
                         terminal that runs `rehearse`, lets it picture them",
                        String::from_utf8_lossy(&out.stderr).trim()
                    )));
                }
            };
            let (w, h, rgb) = decode(&bytes)?;
            // A window attached to another (an alert, a sheet) is pictured with the one it is attached
            // to, at that one's size: put in already, with it.
            let near = |px: u32, points: f64| (f64::from(px) - points * scale).abs() <= 4.0;
            if !near(w, frame.size.width) || !near(h, frame.size.height) {
                continue;
            }
            let (left, top) = ((frame.origin.x * scale).round() as i64, (frame.origin.y * scale).round() as i64);
            for y in 0..h as i64 {
                let cy = top + y;
                if cy < 0 || cy >= i64::from(height) {
                    continue;
                }
                for x in 0..w as i64 {
                    let cx = left + x;
                    if cx < 0 || cx >= i64::from(width) {
                        continue;
                    }
                    let from = ((y * w as i64 + x) * 3) as usize;
                    let to = ((cy * i64::from(width) + cx) * 3) as usize;
                    canvas[to..to + 3].copy_from_slice(&rgb[from..from + 3]);
                }
            }
        }
        let mut png_out = Vec::new();
        let mut e = png::Encoder::new(&mut png_out, width, height);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().and_then(|mut wr| wr.write_image_data(&canvas)).map_err(failed)?;
        Ok(png_out)
    }

    /// The front window of process `pid` (its alerts and sheets drawn on it), as it is drawn
    /// now, even where other windows cover it: a frame of a flow's video.
    pub(crate) fn capture_window(pid: u32) -> Result<rehearse_process::Shot, String> {
        let (id, _) = windows_of(&[pid]).pop().ok_or("the app shows no window")?;
        let file = std::env::temp_dir().join(format!("rehearse-frame-{}-{id}.png", std::process::id()));
        let out = std::process::Command::new("screencapture")
            .args(["-x", "-o", "-t", "png", &format!("-l{id}")])
            .arg(&file)
            .output()
            .map_err(|e| e.to_string())?;
        let bytes = std::fs::read(&file);
        let _ = std::fs::remove_file(&file);
        match (out.status.success(), bytes) {
            (true, Ok(b)) => {
                let (width, height, rgb) = decode(&b).map_err(|e| e.message)?;
                Ok(rehearse_process::Shot { width, height, rgb })
            }
            _ => Err(format!(
                "screencapture could not picture the app's window: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )),
        }
    }

    /// A PNG's size and its pixels as RGB.
    fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), DriverError> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().map_err(failed)?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| failed("a picture too large"))?];
        let info = reader.next_frame(&mut buf).map_err(failed)?;
        let channels = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            other => return Err(failed(format!("a picture in {other:?}"))),
        };
        let mut rgb = Vec::with_capacity((info.width * info.height * 3) as usize);
        for px in buf[..info.buffer_size()].chunks_exact(channels) {
            rgb.extend_from_slice(&px[..3]);
        }
        Ok((info.width, info.height, rgb))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn roles_as_every_driver_names_them() {
        assert_eq!(role_of("AXButton", ""), "button");
        assert_eq!(role_of("AXTextField", "AXSecureTextField"), "textField");
        assert_eq!(role_of("AXCheckBox", "AXSwitch"), "switch");
        assert_eq!(role_of("AXRadioButton", "AXTabButton"), "tab");
        assert_eq!(role_of("AXStaticText", ""), "text");
        assert_eq!(role_of("AXScrollArea", ""), "list");
        assert_eq!(role_of("AXSheet", ""), "window");
        assert_eq!(role_of("AXSplitGroup", ""), "group");
    }

    #[test]
    fn keys_and_chords_as_the_mac_types_them() {
        assert_eq!(key_of("enter").unwrap(), (36, 0));
        assert_eq!(key_of("cmd+a").unwrap(), (0, 0x10_0000));
        assert_eq!(key_of("shift+tab").unwrap(), (48, 0x2_0000));
        assert_eq!(key_of("ctrl+alt+v").unwrap(), (9, 0x4_0000 | 0x8_0000));
        assert_eq!(key_of("1").unwrap().0, 18);
        assert_eq!(key_of("m").unwrap().0, 46);
        assert_eq!(key_of("F5").unwrap().0, 96);
        assert!(key_of("hyper+a").is_err());
        assert!(key_of("lock").is_err());
    }
}
