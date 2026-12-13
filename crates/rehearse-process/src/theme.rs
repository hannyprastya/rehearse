//! The system's light or dark theme for apps, as a person sets it in
//! Settings: what the `darkMode` step changes on a desktop. Windows only for now.

/// Windows' own setting, `AppsUseLightTheme`: 1 light, 0 dark; none when
/// never set (light).
pub fn apps_theme() -> Result<Option<u32>, String> {
    #[cfg(windows)]
    {
        windows::get()
    }
    #[cfg(not(windows))]
    {
        Err("the theme is set on Windows only, so far".into())
    }
}

/// Sets `AppsUseLightTheme` (none removes it), and tells running apps. Flutter
/// apps watch the setting and redraw.
pub fn set_apps_theme(value: Option<u32>) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::set(value)
    }
    #[cfg(not(windows))]
    {
        let _ = value;
        Err("the theme is set on Windows only, so far".into())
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
