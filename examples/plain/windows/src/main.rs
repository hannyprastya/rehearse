//! A sign-in window in plain Win32: a PIN field, a button and a line that
//! answers. It knows nothing of Rehearse; a flow finds its controls by their
//! ids, which UI Automation reports as their `AutomationId`.
#![cfg_attr(windows, windows_subsystem = "windows")]

/// The controls' ids: what a flow names them by.
#[cfg(windows)]
const PIN: i32 = 101;
#[cfg(windows)]
const SIGN_IN: i32 = 102;
#[cfg(windows)]
const ANSWER: i32 = 103;

#[cfg(not(windows))]
fn main() {
    eprintln!("this example is a Windows app");
}

#[cfg(windows)]
fn main() {
    win::run();
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_DEFPUSHBUTTON, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOHSCROLL, ES_NUMBER,
        GetDlgItem, GetMessageW, GetWindowTextW, IsDialogMessageW, MSG, PostQuitMessage, RegisterClassW, SW_SHOW,
        SendMessageW, SetWindowTextW, ShowWindow, TranslateMessage, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_SETFONT,
        WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VISIBLE,
    };

    use super::{ANSWER, PIN, SIGN_IN};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    /// A child control, in the system's own look.
    fn control(parent: HWND, class: &str, text: &str, style: u32, id: i32, rect: (i32, i32, i32, i32)) {
        let (class, text) = (wide(class), wide(text));
        // SAFETY: the strings end in a zero and outlive the calls; `parent`
        // is the window being created, valid while WM_CREATE runs.
        unsafe {
            let h = CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                parent,
                id as usize as _,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            SendMessageW(h, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 1);
        }
    }

    fn sign_in(window: HWND) {
        let mut buf = [0u16; 32];
        // SAFETY: `window` is ours; the buffer is as long as said.
        let answer = unsafe {
            let n = GetWindowTextW(GetDlgItem(window, PIN), buf.as_mut_ptr(), buf.len() as i32);
            if String::from_utf16_lossy(&buf[..n.max(0) as usize]) == "1234" { "Welcome back" } else { "Wrong PIN" }
        };
        let text = wide(answer);
        // SAFETY: as above; the text ends in a zero.
        unsafe {
            SetWindowTextW(GetDlgItem(window, ANSWER), text.as_ptr());
        }
    }

    unsafe extern "system" fn proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_CREATE => {
                control(window, "STATIC", "PIN:", 0, 100, (20, 24, 40, 20));
                let field = (ES_NUMBER | ES_AUTOHSCROLL) as u32 | WS_BORDER | WS_TABSTOP;
                control(window, "EDIT", "", field, PIN, (64, 20, 160, 24));
                control(window, "BUTTON", "Sign in", BS_DEFPUSHBUTTON as u32 | WS_TABSTOP, SIGN_IN, (236, 19, 90, 26));
                control(window, "STATIC", "", 0, ANSWER, (20, 64, 300, 20));
                0
            }
            WM_COMMAND if (wparam & 0xffff) as i32 == SIGN_IN => {
                sign_in(window);
                0
            }
            WM_DESTROY => {
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
                0
            }
            // SAFETY: the system's default for every other message.
            _ => unsafe { DefWindowProcW(window, msg, wparam, lparam) },
        }
    }

    pub(super) fn run() {
        let class = wide("PlainSignIn");
        let title = wide("Plain sign-in");
        // SAFETY: the class and title strings outlive the window; the message
        // loop runs on the thread that made it, until the window is closed.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hbrBackground: (15 + 1) as _,
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                380,
                160,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            ShowWindow(window, SW_SHOW);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                // Tab between the controls, Enter for the default button.
                if IsDialogMessageW(window, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}
