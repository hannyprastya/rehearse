//! The system's light or dark theme for apps, as a person sets it in
//! Settings: what the `darkMode` step changes on a desktop. Windows and macOS.

/// Windows' own setting, `AppsUseLightTheme`: 1 light, 0 dark; none when
/// never set (light). On macOS the same values stand for its appearance:
/// 0 dark (`AppleInterfaceStyle` is `Dark`), none light (it isn't set).
pub fn apps_theme() -> Result<Option<u32>, String> {
    #[cfg(windows)]
    {
        windows::get()
    }
    #[cfg(target_os = "macos")]
    {
        mac::get()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Err("the theme is set on Windows and macOS only, so far".into())
    }
}

/// Sets `AppsUseLightTheme` (none removes it), and tells running apps. Flutter
/// apps watch the setting and redraw.
pub fn set_apps_theme(value: Option<u32>) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::set(value)
    }
    #[cfg(target_os = "macos")]
    {
        mac::set(value)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = value;
        Err("the theme is set on Windows and macOS only, so far".into())
    }
}

/// macOS's appearance: `AppleInterfaceStyle` in the global domain, as System Settings writes
/// it, and the notification it sends so running apps (AppKit, so Flutter's too) redraw.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use std::ffi::c_void;
    use std::process::Command;

    const KEY: &str = "AppleInterfaceStyle";

    pub(super) fn get() -> Result<Option<u32>, String> {
        let out = Command::new("defaults").args(["read", "-g", KEY]).output().map_err(|e| e.to_string())?;
        // Not set at all is light, and `defaults` says so by failing.
        let dark = out.status.success() && String::from_utf8_lossy(&out.stdout).trim().eq_ignore_ascii_case("dark");
        Ok(dark.then_some(0))
    }

    pub(super) fn set(value: Option<u32>) -> Result<(), String> {
        let dark = value == Some(0);
        let args: Vec<&str> =
            if dark { vec!["write", "-g", KEY, "-string", "Dark"] } else { vec!["delete", "-g", KEY] };
        let out = Command::new("defaults").args(&args).output().map_err(|e| e.to_string())?;
        // Deleting what isn't there leaves it light, as asked.
        if !out.status.success() && dark {
            return Err(format!("defaults: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        announce();
        Ok(())
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> *const c_void;
        fn CFNotificationCenterPostNotification(
            center: *const c_void,
            name: *const c_void,
            object: *const c_void,
            user_info: *const c_void,
            deliver_immediately: u8,
        );
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            text: *const std::ffi::c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    /// What System Settings sends when the appearance changes: every app takes the new one.
    fn announce() {
        const UTF8: u32 = 0x0800_0100;
        let name = c"AppleInterfaceThemeChangedNotification";
        unsafe {
            let s = CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), UTF8);
            if s.is_null() {
                return;
            }
            CFNotificationCenterPostNotification(
                CFNotificationCenterGetDistributedCenter(),
                s,
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
            CFRelease(s);
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use core::ffi::c_void;

    type Hkey = *mut c_void;

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;
    const REG_DWORD: u32 = 4;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const HWND_BROADCAST: isize = 0xffff;
    const WM_SETTINGCHANGE: u32 = 0x001A;
    const SMTO_ABORTIFHUNG: u32 = 2;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: Hkey,
            sub: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
        fn RegSetKeyValueW(
            key: Hkey,
            sub: *const u16,
            value: *const u16,
            kind: u32,
            data: *const c_void,
            size: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(key: Hkey, sub: *const u16, value: *const u16) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SendMessageTimeoutW(
            hwnd: *mut c_void,
            msg: u32,
            wparam: usize,
            lparam: isize,
            flags: u32,
            timeout: u32,
            result: *mut usize,
        ) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const VALUE: &str = "AppsUseLightTheme";

    pub(super) fn get() -> Result<Option<u32>, String> {
        let (key, value) = (wide(KEY), wide(VALUE));
        let mut data = 0u32;
        let mut size = 4u32;
        // SAFETY: the strings end in a zero and outlive the call; `data` is
        // the 4 bytes `size` says.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER as Hkey,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                core::ptr::null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        match r {
            0 => Ok(Some(data)),
            ERROR_FILE_NOT_FOUND => Ok(None),
            e => Err(format!("reading the theme setting: error {e}")),
        }
    }

    pub(super) fn set(v: Option<u32>) -> Result<(), String> {
        let (key, value) = (wide(KEY), wide(VALUE));
        // SAFETY: as in `get`; the data is the 4 bytes of `d`.
        let r = unsafe {
            match v {
                Some(d) => RegSetKeyValueW(
                    HKEY_CURRENT_USER as Hkey,
                    key.as_ptr(),
                    value.as_ptr(),
                    REG_DWORD,
                    (&d as *const u32).cast(),
                    4,
                ),
                None => match RegDeleteKeyValueW(HKEY_CURRENT_USER as Hkey, key.as_ptr(), value.as_ptr()) {
                    ERROR_FILE_NOT_FOUND => 0,
                    r => r,
                },
            }
        };
        if r != 0 {
            return Err(format!("changing the theme setting: error {r}"));
        }
        // As Settings does: running apps told the colours changed. One that
        // doesn't answer within a second is passed over.
        let area = wide("ImmersiveColorSet");
        let mut out = 0usize;
        // SAFETY: `area` ends in a zero and outlives the call, which returns
        // once each window has answered or timed out.
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST as *mut c_void,
                WM_SETTINGCHANGE,
                0,
                area.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                1000,
                &mut out,
            );
        }
        Ok(())
    }
}
