//! About ScanMaster dialog (Tier 1 item 5 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Replaces the one-shot `MessageBoxW` that `main.rs::show_about_box`
//! used. The C# version (`MainWindow.xaml.cs::ShowAbout`) builds the
//! dialog entirely in code — no XAML file — with a version panel, a
//! read-only multiline TextBox showing the LICENSE text, and a Close
//! button. This Rust port mirrors that shape using native Win32
//! controls: a STATIC for the header, a read-only EDIT for the version,
//! a read-only multiline EDIT for the license, and a Close button.
//!
//! The version string is read at build time from
//! `env!("CARGO_PKG_VERSION")` so it always matches the Cargo.toml
//! version (the C# version reads `Assembly.GetExecutingAssembly()`).

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

/// Window class name for the About dialog.
pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAboutDialogClass";
/// Dialog title.
pub(crate) const WINDOW_TITLE: &str = "About ScanMaster";

/// Child control IDs.
pub(crate) const ABOUT_ID_VERSION: i32 = 3401;
pub(crate) const ABOUT_ID_LICENSE: i32 = 3402;
pub(crate) const ABOUT_ID_COPY_BTN: i32 = 3403;
pub(crate) const ABOUT_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

/// Open the About dialog, creating it on first show.
pub(crate) fn show_about_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
}

/// Called from the main message pump. Returns `true` when
/// `IsDialogMessageW` consumed the message.
pub(crate) fn route_about_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow()
            .map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() })
            .unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        register_about_class(instance);

        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                560,
                520,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(about) failed")
        };
        create_about_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_about_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(about_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_about_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Header: "ScanMaster" bold
    framework::control(hwnd, instance, &static_class, "ScanMaster", 0, 12, 10, 536, 24, 0);

    // Version line
    let version_text = format!(
        "Version {} (Rust rewrite)\r\n\r\nAn accessible document scanning and editing application.\r\nCopyright (c) 2026 DeenadayalanMoodley",
        env!("CARGO_PKG_VERSION")
    );
    framework::control(
        hwnd, instance, &edit_class, &version_text,
        framework::EDIT_STYLE | 0x0008 /* ES_READONLY */ | 0x0040 /* ES_MULTILINE */ | 0x200000 /* WS_VSCROLL */,
        12, 40, 536, 80, ABOUT_ID_VERSION,
    );

    // License label
    framework::control(hwnd, instance, &static_class, "License (MIT):", 0, 12, 128, 200, 18, 0);

    // License text (read-only multiline)
    let license = read_license_text();
    framework::control(
        hwnd, instance, &edit_class, &license,
        framework::EDIT_STYLE | 0x0008 /* ES_READONLY */ | 0x0040 /* ES_MULTILINE */ | 0x200000 /* WS_VSCROLL */ | 0x100000 /* WS_HSCROLL */,
        12, 150, 536, 300, ABOUT_ID_LICENSE,
    );

    // Copy button
    framework::control(
        hwnd, instance, &button_class, "Cop&y version",
        framework::PUSHBUTTON_STYLE, 12, 460, 100, 24, ABOUT_ID_COPY_BTN,
    );

    // Close button
    framework::control(
        hwnd, instance, &button_class, "Cl&ose",
        framework::PUSHBUTTON_STYLE, 448, 460, 100, 24, ABOUT_ID_CLOSE_BTN,
    );
}

/// Read the LICENSE file from the app directory. Falls back to a
/// short notice if the file can't be found.
fn read_license_text() -> String {
    let candidates = [
        "LICENSE",
        "../LICENSE",
        "../../LICENSE",
    ];
    for path in &candidates {
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
    }
    "See LICENSE file in the application directory.".to_string()
}

unsafe extern "system" fn about_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => {
            unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                ABOUT_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                ABOUT_ID_COPY_BTN => {
                    // Copy version text to clipboard
                    let version = format!("ScanMaster {}", env!("CARGO_PKG_VERSION"));
                    copy_to_clipboard(hwnd, &version);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn copy_to_clipboard(hwnd: HWND, text: &str) {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len() * 2;
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            let ptr = unsafe { GlobalLock(hmem) };
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, byte_len);
                let _ = unsafe { GlobalUnlock(hmem) };
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(windows::Win32::Foundation::HANDLE(hmem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}