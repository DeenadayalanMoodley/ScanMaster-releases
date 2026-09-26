//! Word Count dialog (Tier 2 item 8 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Replaces the `println!` in `main.rs::run_word_count` with a real
//! Win32 dialog. The C# `WordCountDialog.xaml` is a simple 280x220
//! read-only display with 5 rows: Pages, Words, Characters (no
//! spaces), Characters (with spaces), Paragraphs. This Rust port
//! mirrors that with STATIC labels + STATIC values.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterWordCountDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Word Count";
pub(crate) const WC_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

/// Open the Word Count dialog. Counts are computed from the live
/// RichEdit document at open time (the C# version takes a `Document`
/// in its constructor; we read from the bridge instead).
pub(crate) fn show_word_count_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Compute counts and populate
    crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let len = editor.document_length();
        let text = editor.text_range(SelectionRange { start: 0, end: len });
        let words = count_words(&text);
        let chars_no_spaces = text.chars().filter(|c| !c.is_whitespace()).count();
        let chars_with_spaces = text.chars().count();
        let paragraphs = text.split('\r').filter(|s| !s.is_empty()).count();
        let pages = crate::page_manager::page_count(editor).max(1) as usize;
        set_counts(hwnd, pages, words, chars_no_spaces, chars_with_spaces, paragraphs);
    });
    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_word_count_is_dialog_message(msg: &MSG) -> bool {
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
        register_word_count_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 280, 220,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            )
            .expect("CreateWindowExW(word count) failed")
        };
        create_word_count_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_word_count_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(word_count_wndproc),
            cbClsExtra: 0, cbWndExtra: 0,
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

fn create_word_count_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Each count is a read-only box named by its caption, so the dialog
    // opens on the first count and Tab reads them one by one (as plain
    // text they were skipped, and focus landed on Close).
    let labels = ["Pages:", "Words:", "Characters (no spaces):", "Characters (with spaces):", "Paragraphs:"];
    for (i, label) in labels.iter().enumerate() {
        framework::control(hwnd, instance, &static_class, label, 0, 12, 12 + i as i32 * 28, 160, 20, 0);
        framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0800 /* ES_READONLY */, 180, 10 + i as i32 * 28, 100, 22, 3401 + i as i32);
    }
    framework::control(hwnd, instance, &button_class, "Cl&ose", framework::PUSHBUTTON_STYLE, 168, 158, 100, 24, WC_ID_CLOSE_BTN);
}

fn set_counts(hwnd: HWND, pages: usize, words: usize, chars_no_spaces: usize, chars_with_spaces: usize, paragraphs: usize) {
    let values = [pages, words, chars_no_spaces, chars_with_spaces, paragraphs];
    for (i, val) in values.iter().enumerate() {
        let id = 3401 + i as i32;
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
            if let Ok(child) = GetDlgItem(Some(hwnd), id) {
                let wide = framework::to_wide(&val.to_string());
                let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
            }
        }
    }
}

fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

unsafe extern "system" fn word_count_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE | WM_KEYDOWN if msg == WM_CLOSE || (msg == WM_KEYDOWN && wparam.0 as u16 == VK_ESCAPE.0 as u16) => {
            framework::hide_dialog(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            if id == WC_ID_CLOSE_BTN {
                framework::hide_dialog(hwnd);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}