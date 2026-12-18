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
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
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
pub(crate) const ABOUT_ID_SECTION: i32 = 3404;
pub(crate) const ABOUT_ID_TEXT: i32 = 3405;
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
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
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
                620,
                560,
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

/// What the About dialog can show, in the order of its "Show" list.
const SECTIONS: [&str; 4] = ["About", "License", "Credits and third-party licenses", "Disclaimer"];

const LICENSE_TEXT: &str = include_str!("../../../../LICENSE");
const CREDITS_TEXT: &str = include_str!("../../assets/about_credits.txt");
const DISCLAIMER_TEXT: &str = include_str!("../../assets/about_disclaimer.txt");

/// A text as an EDIT control wants it: CR LF line breaks.
fn edit_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn about_text() -> String {
    format!(
        "Version {}\r\n\r\nAccessible word processor for Windows: scan, read, edit and publish documents with a screen reader.\r\n\r\nCopyright \u{00A9} 2026 Deenadayalan Moodley. Released under the MIT License.\r\n\r\nScanMaster is provided as is, with no warranty. OCR, proofreading, speech and AI results can contain mistakes: always check them against the original. Some optional features send your content to online services you choose.\r\n\r\nChoose License, Credits and third-party licenses, or Disclaimer in the Show list for the full text.\r\n\r\nReleases and updates: https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases",
        env!("CARGO_PKG_VERSION")
    )
}

fn section_text(index: usize) -> String {
    match index {
        1 => edit_text(LICENSE_TEXT),
        2 => edit_text(CREDITS_TEXT),
        3 => edit_text(DISCLAIMER_TEXT),
        _ => about_text(),
    }
}

fn create_about_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    let static_class = framework::to_wide("STATIC");
    let combo_class = framework::to_wide("COMBOBOX");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "ScanMaster", 0, 12, 10, 590, 24, 0);

    framework::control(hwnd, instance, &static_class, "&Show:", 0, 12, 44, 50, 18, 0);
    let list_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */ | 0x0020_0000 /* WS_VSCROLL */;
    let combo = framework::control(hwnd, instance, &combo_class, "", list_style, 66, 40, 330, 200, ABOUT_ID_SECTION);
    for name in SECTIONS {
        let w = framework::to_wide(name);
        unsafe {
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    unsafe {
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), None);
    }

    framework::control(hwnd, instance, &static_class, "Te&xt of the section:", 0, 12, 66, 590, 18, 0);
    framework::control(
        hwnd, instance, &edit_class, &about_text(),
        framework::MULTILINE_READONLY_STYLE | windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0,
        12, 86, 590, 388, ABOUT_ID_TEXT,
    );
    let _ = unsafe { GetDlgItem(Some(hwnd), ABOUT_ID_TEXT) };

    framework::control(hwnd, instance, &button_class, "Cop&y version", framework::PUSHBUTTON_STYLE, 12, 484, 100, 24, ABOUT_ID_COPY_BTN);
    framework::control(hwnd, instance, &button_class, "Cl&ose", framework::PUSHBUTTON_STYLE, 502, 484, 100, 24, ABOUT_ID_CLOSE_BTN);
}

/// Shows the chosen section in the text box.
fn show_section(hwnd: HWND, index: usize) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
    unsafe {
        if let Ok(edit) = GetDlgItem(Some(hwnd), ABOUT_ID_TEXT) {
            let wide = framework::to_wide(&section_text(index));
            let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        }
    }
}

unsafe extern "system" fn about_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            framework::hide_dialog(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ABOUT_ID_SECTION if code == 1 /* CBN_SELCHANGE */ => {
                    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
                    if let Ok(combo) = GetDlgItem(Some(hwnd), ABOUT_ID_SECTION) {
                        let index = SendMessageW(combo, CB_GETCURSEL, None, None).0.max(0) as usize;
                        show_section(hwnd, index);
                    }
                }
                ABOUT_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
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

pub(crate) fn copy_to_clipboard(hwnd: HWND, text: &str) {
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