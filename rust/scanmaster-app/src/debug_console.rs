//! The debug output window: ScanMaster's diagnostic output (everything it
//! prints), in a window of its own that Preferences > Advanced > "Show the
//! debug output window" shows or hides (setting `prefs.show_debug_console`,
//! off by default).
//!
//! ScanMaster is a console program, so Windows used to open a terminal for
//! it every time it started. Now the launcher starts it without one, and
//! the output goes through a pipe into this window instead. A real console
//! couldn't be hidden reliably (Windows Terminal keeps the tab open), and
//! closing it would have ended ScanMaster; closing this window only hides
//! it, and clears the setting.
//!
//! Started from a terminal (the console shared with the shell), output
//! stays in that terminal and the window isn't used.

use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetDlgItem, MoveWindow, PostMessageW, RegisterClassW, SendMessageW, ShowWindow, CW_USEDEFAULT,
    SW_HIDE, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE, WM_SETFOCUS, WM_SIZE, WNDCLASSW, WS_CHILD, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};

pub(crate) const SETTING: &str = "prefs.show_debug_console";
const CLASS_NAME: &str = "ScanMasterDebugOutputClass";
const ID_TEXT: i32 = 1;
/// New output is waiting in `PENDING`.
const WM_APP_OUTPUT: u32 = WM_APP + 0x41;
/// Output kept for when the window opens.
const KEEP_BYTES: usize = 512 * 1024;

static PENDING: Mutex<String> = Mutex::new(String::new());
static HISTORY: Mutex<String> = Mutex::new(String::new());
static WINDOW: Mutex<usize> = Mutex::new(0);

/// Startup: unless ScanMaster shares a terminal, drops its console (none is
/// visible when the launcher started it) and sends its output to the pipe.
pub(crate) fn capture_output() {
    unsafe {
        let mut ids = [0u32; 4];
        if GetConsoleProcessList(&mut ids) > 1 {
            return; // started from a terminal: output stays there
        }
        let _ = FreeConsole();
        // The console's input handle is now dead, but Windows still reports it. A program started
        // without its own input would be given it and fail to start (os error 50 or 6).
        let _ = SetStdHandle(STD_INPUT_HANDLE, HANDLE::default());
        let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
        if windows::Win32::System::Pipes::CreatePipe(&mut read, &mut write, None, 0).is_err() {
            return;
        }
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, write);
        let _ = SetStdHandle(STD_ERROR_HANDLE, write);
        let read = read.0 as usize;
        std::thread::spawn(move || drain(HANDLE(read as *mut _)));
    }
}

fn drain(read: HANDLE) {
    use std::io::Read as _;
    use std::os::windows::io::FromRawHandle as _;
    let mut pipe = unsafe { std::fs::File::from_raw_handle(read.0) };
    let mut buf = [0u8; 4096];
    loop {
        let n = match pipe.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        // The edit control wants CRLF.
        let text = String::from_utf8_lossy(&buf[..n]).replace("\r\n", "\n").replace('\n', "\r\n");
        {
            let mut history = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
            history.push_str(&text);
            if history.len() > KEEP_BYTES {
                let cut = history.len() - KEEP_BYTES / 2;
                let cut = (cut..history.len()).find(|i| history.is_char_boundary(*i)).unwrap_or(history.len());
                history.drain(..cut);
            }
        }
        let window = *WINDOW.lock().unwrap_or_else(|e| e.into_inner());
        if window != 0 {
            let first = {
                let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
                let first = pending.is_empty();
                pending.push_str(&text);
                first
            };
            if first {
                unsafe {
                    let _ = PostMessageW(Some(HWND(window as *mut _)), WM_APP_OUTPUT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

/// Shows or hides the window (Preferences' OK, and startup).
pub(crate) fn apply(show: bool) {
    let existing = *WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        if show {
            let hwnd = if existing != 0 { HWND(existing as *mut _) } else { create() };
            if !hwnd.is_invalid() {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        } else if existing != 0 {
            let _ = ShowWindow(HWND(existing as *mut _), SW_HIDE);
        }
    }
}

/// Applies the saved setting (startup).
pub(crate) fn apply_saved(db: Option<&crate::preferences_db::PreferencesDb>) {
    if db.is_some_and(|db| db.get_setting_bool(SETTING, false)) {
        apply(true);
    }
}

fn create() -> HWND {
    let instance = crate::dialogs::framework::module_handle();
    let class = crate::dialogs::framework::to_wide(CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class.as_ptr()),
            hbrBackground: windows::Win32::Graphics::Gdi::GetSysColorBrush(windows::Win32::Graphics::Gdi::COLOR_BTNFACE),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        let title = crate::dialogs::framework::to_wide("ScanMaster debug output");
        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            760,
            420,
            None,
            None,
            Some(instance),
            None,
        ) else {
            return HWND::default();
        };
        let edit = crate::dialogs::framework::to_wide("EDIT");
        // Read-only multiline; ES_AUTOVSCROLL keeps the newest line in view.
        let style = WS_CHILD | WS_VISIBLE | WS_VSCROLL | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x0004 | 0x0040 | 0x0800);
        if let Ok(text) = CreateWindowExW(WS_EX_CLIENTEDGE, PCWSTR(edit.as_ptr()), PCWSTR::null(), style, 0, 0, 0, 0, Some(hwnd), Some(windows::Win32::UI::WindowsAndMessaging::HMENU(ID_TEXT as *mut _)), Some(instance), None) {
            SendMessageW(text, 0x00C5 /* EM_LIMITTEXT */, Some(WPARAM(0)), None);
            crate::dialogs::framework::apply_dialog_font(hwnd);
            let history = HISTORY.lock().unwrap_or_else(|e| e.into_inner()).clone();
            append(text, &history);
        }
        *WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = hwnd.0 as usize;
        resize(hwnd);
        hwnd
    }
}

fn text_box(hwnd: HWND) -> Option<HWND> {
    unsafe { GetDlgItem(Some(hwnd), ID_TEXT).ok() }
}

fn resize(hwnd: HWND) {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
        if let Some(text) = text_box(hwnd) {
            let _ = MoveWindow(text, 0, 0, r.right, r.bottom, true);
        }
    }
}

/// Adds text at the end, dropping the oldest half when the box gets large.
fn append(text_box: HWND, text: &str) {
    if text.is_empty() {
        return;
    }
    unsafe {
        let len = SendMessageW(text_box, 0x000E /* WM_GETTEXTLENGTH */, None, None).0 as usize;
        if len > KEEP_BYTES {
            SendMessageW(text_box, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM((len / 2) as isize)));
            let empty = [0u16];
            SendMessageW(text_box, 0x00C2 /* EM_REPLACESEL */, Some(WPARAM(0)), Some(LPARAM(empty.as_ptr() as isize)));
        }
        let end = SendMessageW(text_box, 0x000E, None, None).0;
        SendMessageW(text_box, 0x00B1, Some(WPARAM(end as usize)), Some(LPARAM(end)));
        let wide = crate::dialogs::framework::to_wide(text);
        SendMessageW(text_box, 0x00C2, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            resize(hwnd);
            LRESULT(0)
        }
        WM_SETFOCUS => {
            if let Some(text) = text_box(hwnd) {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(text));
                }
            }
            LRESULT(0)
        }
        WM_APP_OUTPUT => {
            let text = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
            if let Some(box_) = text_box(hwnd) {
                append(box_, &text);
            }
            LRESULT(0)
        }
        // Closing hides it and turns the setting off (Preferences shows
        // that next time it opens).
        WM_CLOSE => {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            if let Some(db) = crate::preferences_db_for_dialogs() {
                let _ = db.set_setting_bool(SETTING, false);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
