//! A running program's main window, resized from outside: what the `window`
//! step does to a desktop app. Windows only for now.

/// Gives the main window of process `pid` a client area of `width` by
/// `height` logical pixels (scaled by the window's DPI), the frame around it
/// sized to fit. The client area is what a Flutter app draws into.
pub fn resize_window(pid: u32, width: u32, height: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        windows::resize(pid, width, height)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, width, height);
        Err("resizing a window is done on Windows only, so far".into())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use core::ffi::c_void;

    type Hwnd = *mut c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    const GW_OWNER: u32 = 4;
    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(callback: unsafe extern "system" fn(Hwnd, isize) -> i32, param: isize) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, pid: *mut u32) -> u32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
        fn GetWindow(hwnd: Hwnd, cmd: u32) -> Hwnd;
        fn GetDpiForWindow(hwnd: Hwnd) -> u32;
        fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        fn AdjustWindowRectExForDpi(rect: *mut Rect, style: u32, menu: i32, ex_style: u32, dpi: u32) -> i32;
        fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }

    struct Search {
        pid: u32,
        found: Vec<Hwnd>,
    }

    /// Called by EnumWindows for each top-level window.
    unsafe extern "system" fn each(hwnd: Hwnd, param: isize) -> i32 {
        // SAFETY: `param` is the address of the `Search` that `resize` owns
        // and keeps alive until EnumWindows returns, which calls this only
        // before it returns and on this thread. `hwnd` is a window EnumWindows
        // gives; the calls below only read it.
        unsafe {
            let search = &mut *(param as *mut Search);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == search.pid && IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() {
                search.found.push(hwnd);
            }
        }
        1
    }

    pub(super) fn resize(pid: u32, width: u32, height: u32) -> Result<(), String> {
        let mut search = Search { pid, found: Vec::new() };
        // SAFETY: `each` reads `param` as the `Search` above, which lives
        // until this call returns; EnumWindows calls it only meanwhile.
        unsafe {
            EnumWindows(each, &mut search as *mut Search as isize);
        }
        let Some(&hwnd) = search.found.first() else {
            return Err(format!("process {pid} shows no window to resize"));
        };
        // SAFETY: `hwnd` was a visible window of the process a moment ago; if
        // it has gone since, each call fails and says so, with nothing changed.
        unsafe {
            let dpi = match GetDpiForWindow(hwnd) {
                0 => 96,
                d => d,
            };
            let scale = |v: u32| (u64::from(v) * u64::from(dpi)).div_ceil(96) as i32;
            let mut rect = Rect { left: 0, top: 0, right: scale(width), bottom: scale(height) };
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if AdjustWindowRectExForDpi(&mut rect, style, 0, ex_style, dpi) == 0 {
                return Err("Windows could not size the window's frame".into());
            }
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if SetWindowPos(hwnd, core::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) == 0 {
                return Err("Windows refused to resize the window".into());
            }
        }
        Ok(())
    }
}
