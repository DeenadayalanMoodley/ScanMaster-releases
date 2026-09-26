//! Release Notes dialog (Tier 2 item 9 extension of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/ReleaseNotesDialog.xaml.cs` —
//! renders the bundled CHANGELOG.md as a scrollable read-only text
//! view. The C# version uses a FlowDocument; this Rust port uses a
//! read-only multiline EDIT control.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterReleaseNotesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Release Notes";

pub(crate) const RN_ID_NOTES_BOX: i32 = 5501;
pub(crate) const RN_ID_SOURCE_LABEL: i32 = 5502;
pub(crate) const RN_ID_REFRESH_BTN: i32 = 5503;
pub(crate) const RN_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

pub(crate) fn show_release_notes_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    load_changelog(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_release_notes_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_rn_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 700, 560,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(release notes) failed")
        };
        create_rn_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_rn_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(rn_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_rn_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Source label
    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 400, 18, RN_ID_SOURCE_LABEL);

    // Notes box (read-only multiline)
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        12, 34, 660, 460, RN_ID_NOTES_BOX);

    // Refresh + Close
    framework::control(hwnd, instance, &button_class, "&Refresh from GitHub", framework::PUSHBUTTON_STYLE, 12, 504, 140, 24, RN_ID_REFRESH_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 572, 504, 100, 24, RN_ID_CLOSE_BTN);
}

fn load_changelog(hwnd: HWND) {
    // Built into the program: it used to be looked for relative to the
    // current folder ("help/CHANGELOG.md", "../CHANGELOG.md"...), which is
    // never the app's folder, so the dialog only ever said it couldn't be
    // found.
    const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");
    // An edit box needs CR LF to break lines.
    set_text(hwnd, RN_ID_NOTES_BOX, &CHANGELOG.replace("\r\n", "\n").replace('\n', "\r\n"));
    set_text(hwnd, RN_ID_SOURCE_LABEL, "Release notes for this version.");
}

unsafe extern "system" fn rn_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                RN_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                RN_ID_REFRESH_BTN => {
                    // Try to fetch from GitHub using changelog_fetcher
                    set_text(hwnd, RN_ID_SOURCE_LABEL, "Fetching from GitHub...");
                    let cache_dir = std::env::temp_dir().join("scanmaster");
                    let _ = std::fs::create_dir_all(&cache_dir);
                    let user_agent = "ScanMaster-Rust";
                    if let Some(_path) = crate::changelog_fetcher::fetch(&cache_dir, user_agent) {
                        if let Ok(md) = std::fs::read_to_string(&_path) {
                            // An edit box needs CR LF to break lines.
                            set_text(hwnd, RN_ID_NOTES_BOX, &md.replace("\r\n", "\n").replace('\n', "\r\n"));
                            set_text(hwnd, RN_ID_SOURCE_LABEL, "Latest fetched from GitHub.");
                        } else {
                            load_changelog(hwnd);
                        }
                        framework::focus_control(hwnd, RN_ID_NOTES_BOX);
                    } else {
                        set_text(hwnd, RN_ID_SOURCE_LABEL, "Could not reach GitHub — showing bundled copy.");
                        load_changelog(hwnd);
                        framework::focus_control(hwnd, RN_ID_NOTES_BOX);
                        let _ = crate::show_message_box(hwnd, "Could not reach GitHub, so the release notes that came with this version are shown.", "Release Notes");
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}