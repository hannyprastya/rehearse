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

/// The window in front, the one the keyboard types into, as a handle; none
/// when no window has it (the desktop locked, a window switch under way).
/// Windows only for now.
pub fn foreground_window() -> Option<isize> {
    #[cfg(windows)]
    {
        windows::foreground()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Brings `handle`'s window in front, restored if it was minimized, and says
/// whether it is in front now: Windows lets a program take the front only
/// at times, and may refuse. Windows only for now.
pub fn bring_to_front(handle: isize) -> bool {
    #[cfg(windows)]
    {
        windows::bring_to_front(handle)
    }
    #[cfg(not(windows))]
    {
        let _ = handle;
        false
    }
}

/// A window's picture: its inside (what the app draws), in the screen's
/// pixels, as RGB rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// The main window of process `pid`, as it is drawn now, even where other
/// windows cover it. Windows only for now.
pub fn capture_window(pid: u32) -> Result<Shot, String> {
    #[cfg(windows)]
    {
        windows::capture(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Err("pictures of a window are taken on Windows only, so far".into())
    }
}

/// A top-level window on this machine's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Its handle, as a number.
    pub handle: isize,
    pub pid: u32,
    /// Where it is on the screen, in pixels: left, top, right, bottom.
    pub rect: (i32, i32, i32, i32),
}

/// The visible top-level windows of these processes, and those any of their
/// windows own (a dialog another process shows for them), front first.
/// Windows only for now.
pub fn windows_of(pids: &[u32]) -> Vec<Window> {
    #[cfg(windows)]
    {
        windows::windows_of(pids)
    }
    #[cfg(not(windows))]
    {
        let _ = pids;
        Vec::new()
    }
}

/// The whole screen (every monitor), as it shows now; and where its top-left
/// corner is in screen coordinates. Windows only for now.
pub fn capture_screen() -> Result<(Shot, (i32, i32)), String> {
    #[cfg(windows)]
    {
        windows::capture_screen()
    }
    #[cfg(not(windows))]
    {
        Err("pictures of the screen are taken on Windows only, so far".into())
    }
}

/// Makes this process see the screen in its real pixels, so what the
/// accessibility API says and what a picture shows agree on every monitor.
pub fn see_real_pixels() {
    #[cfg(windows)]
    windows::per_monitor_aware();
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

    /// The process's first visible top-level window.
    fn main_window(pid: u32) -> Option<Hwnd> {
        let mut search = Search { pid, found: Vec::new() };
        // SAFETY: `each` reads `param` as the `Search` above, which lives
        // until this call returns; EnumWindows calls it only meanwhile.
        unsafe {
            EnumWindows(each, &mut search as *mut Search as isize);
        }
        search.found.first().copied()
    }

    #[repr(C)]
    struct BitmapInfo {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bit_count: u16,
        compression: u32,
        size_image: u32,
        x_per_meter: i32,
        y_per_meter: i32,
        clr_used: u32,
        clr_important: u32,
        colors: [u32; 1],
    }

    type Hdc = *mut c_void;
    type Hgdi = *mut c_void;

    /// Only the inside of the window, drawn in full (DirectX content too).
    const PW_CLIENTONLY_RENDERFULLCONTENT: u32 = 1 | 2;
    const DIB_RGB_COLORS: u32 = 0;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, dc: Hdc) -> i32;
        fn PrintWindow(hwnd: Hwnd, dc: Hdc, flags: u32) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(dc: Hdc) -> Hdc;
        fn CreateCompatibleBitmap(dc: Hdc, w: i32, h: i32) -> Hgdi;
        fn SelectObject(dc: Hdc, obj: Hgdi) -> Hgdi;
        fn DeleteObject(obj: Hgdi) -> i32;
        fn DeleteDC(dc: Hdc) -> i32;
        fn GetDIBits(
            dc: Hdc,
            bmp: Hgdi,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            info: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
    }

    pub(super) fn capture(pid: u32) -> Result<super::Shot, String> {
        let hwnd = main_window(pid).ok_or_else(|| format!("process {pid} shows no window"))?;
        let mut rect = Rect::default();
        // SAFETY: `hwnd` was a visible window a moment ago; if it has gone,
        // each call fails and says so. Every DC and bitmap made here is
        // released before returning, on each path, and `pixels` is as long as
        // the rows GetDIBits is told to write into it.
        unsafe {
            if GetClientRect(hwnd, &mut rect) == 0 {
                return Err("the window has gone".into());
            }
            let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
            if w <= 0 || h <= 0 {
                return Err("the window is minimized".into());
            }
            let screen = GetDC(core::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp);
            let printed = PrintWindow(hwnd, mem, PW_CLIENTONLY_RENDERFULLCONTENT);
            SelectObject(mem, old);
            let mut info = BitmapInfo {
                size: (core::mem::size_of::<BitmapInfo>() - 4) as u32,
                width: w,
                // Negative: rows from the top.
                height: -h,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_per_meter: 0,
                y_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
                colors: [0],
            };
            let mut pixels = vec![0u8; w as usize * h as usize * 4];
            let rows = GetDIBits(mem, bmp, 0, h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(core::ptr::null_mut(), screen);
            if printed == 0 || rows != h {
                return Err("Windows gave no picture of the window".into());
            }
            let rgb = pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            Ok(super::Shot { width: w as u32, height: h as u32, rgb })
        }
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn SetProcessDpiAwarenessContext(context: isize) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn BitBlt(dst: Hdc, x: i32, y: i32, w: i32, h: i32, src: Hdc, sx: i32, sy: i32, rop: u32) -> i32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(hwnd: Hwnd, attribute: u32, value: *mut c_void, size: u32) -> i32;
    }

    /// The window as drawn, without the invisible borders it is resized by.
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;

    const SW_RESTORE: i32 = 9;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn BringWindowToTop(hwnd: Hwnd) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn AttachThreadInput(attach: u32, to: u32, on: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    pub(super) fn foreground() -> Option<isize> {
        // SAFETY: no arguments; it returns a handle, or null when no window is in front.
        let h = unsafe { GetForegroundWindow() };
        (!h.is_null()).then_some(h as isize)
    }

    pub(super) fn bring_to_front(handle: isize) -> bool {
        let hwnd = handle as Hwnd;
        // SAFETY: each call takes a window handle and fails harmlessly if the
        // window has gone. Joining the input of the thread in front lets this
        // thread take the front, as Windows allows the thread that has it; the
        // two are parted again before returning.
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            let front = GetForegroundWindow();
            let theirs = if front.is_null() { 0 } else { GetWindowThreadProcessId(front, core::ptr::null_mut()) };
            let mine = GetCurrentThreadId();
            let joined = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, 1) != 0;
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
            if joined {
                AttachThreadInput(mine, theirs, 0);
            }
            GetForegroundWindow() == hwnd
        }
    }

    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const SRCCOPY_CAPTUREBLT: u32 = 0x00CC_0020 | 0x4000_0000;
    const PER_MONITOR_AWARE_V2: isize = -4;

    pub(super) fn per_monitor_aware() {
        // SAFETY: a process-wide setting; it fails harmlessly once already set.
        unsafe {
            SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2);
        }
    }

    /// Every visible top-level window, front first, with its process.
    struct All {
        found: Vec<(Hwnd, u32, Hwnd)>,
    }

    unsafe extern "system" fn each_any(hwnd: Hwnd, param: isize) -> i32 {
        // SAFETY: as in `each`: `param` is the `All` that `windows_of` owns,
        // alive until EnumWindows returns; the calls only read the window.
        unsafe {
            let all = &mut *(param as *mut All);
            if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                all.found.push((hwnd, pid, GetWindow(hwnd, GW_OWNER)));
            }
        }
        1
    }

    pub(super) fn windows_of(pids: &[u32]) -> Vec<super::Window> {
        let mut all = All { found: Vec::new() };
        // SAFETY: `each_any` reads `param` as the `All` above, which lives
        // until this call returns; EnumWindows calls it only meanwhile.
        unsafe {
            EnumWindows(each_any, &mut all as *mut All as isize);
        }
        let pid_of = |w: Hwnd| all.found.iter().find(|(h, _, _)| *h == w).map(|(_, p, _)| *p);
        let mut out = Vec::new();
        for &(hwnd, pid, owner) in &all.found {
            let ours = pids.contains(&pid) || (!owner.is_null() && pid_of(owner).is_some_and(|p| pids.contains(&p)));
            if !ours {
                continue;
            }
            let mut r = Rect::default();
            // SAFETY: a window EnumWindows gave a moment ago; if it has gone,
            // each call fails. `r` is the 16 bytes the attribute is.
            let drawn = unsafe {
                DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, (&mut r as *mut Rect).cast(), 16) == 0
                    || GetWindowRect(hwnd, &mut r) != 0
            };
            if drawn && r.right > r.left && r.bottom > r.top {
                out.push(super::Window { handle: hwnd as isize, pid, rect: (r.left, r.top, r.right, r.bottom) });
            }
        }
        out
    }

    pub(super) fn capture_screen() -> Result<(super::Shot, (i32, i32)), String> {
        // SAFETY: as in `capture`: every DC and bitmap made here is released
        // on each path, and `pixels` is as long as the rows asked for.
        unsafe {
            let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            if w <= 0 || h <= 0 {
                return Err("Windows says the screen has no size".into());
            }
            let screen = GetDC(core::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp);
            let copied = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY_CAPTUREBLT);
            SelectObject(mem, old);
            let mut info = BitmapInfo {
                size: (core::mem::size_of::<BitmapInfo>() - 4) as u32,
                width: w,
                height: -h,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_per_meter: 0,
                y_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
                colors: [0],
            };
            let mut pixels = vec![0u8; w as usize * h as usize * 4];
            let rows = GetDIBits(mem, bmp, 0, h as u32, pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(core::ptr::null_mut(), screen);
            if copied == 0 || rows != h {
                return Err("Windows gave no picture of the screen".into());
            }
            let rgb = pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            Ok((super::Shot { width: w as u32, height: h as u32, rgb }, (x, y)))
        }
    }

    pub(super) fn resize(pid: u32, width: u32, height: u32) -> Result<(), String> {
        let Some(hwnd) = main_window(pid) else {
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
