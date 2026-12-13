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
            let rgb = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
            Ok(super::Shot { width: w as u32, height: h as u32, rgb })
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
