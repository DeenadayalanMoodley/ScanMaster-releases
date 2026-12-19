//! Scan > Watch Photo Folder: whether to watch, which folder, and what to do with each photo.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_BTNFACE};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use super::framework;
use crate::photo_folder::{KEY_FOLDER, KEY_READ, KEY_STRAIGHTEN, KEY_WATCH};

const WINDOW_CLASS_NAME: &str = "ScanMasterPhotoFolderDialogClass";
const WINDOW_TITLE: &str = "Watch Photo Folder";

const ID_INFO: i32 = 6751;
const ID_WATCH: i32 = 6752;
const ID_FOLDER_LABEL: i32 = 6753;
const ID_FOLDER: i32 = 6754;
const ID_BROWSE: i32 = 6755;
const ID_STRAIGHTEN: i32 = 6756;
const ID_READ: i32 = 6757;
const ID_NOTE: i32 = 6758;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

pub(crate) fn show(owner: HWND) {
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    let hwnd = ensure_dialog();
    load(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_WATCH);
}

pub(crate) fn route_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.borrow().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn load(hwnd: HWND) {
    let db = crate::preferences_db_for_dialogs();
    let on = |key: &str, default: bool| db.as_ref().is_some_and(|d| d.get_setting_bool(key, default));
    framework::set_checked(item(hwnd, ID_WATCH), on(KEY_WATCH, false));
    framework::set_checked(item(hwnd, ID_STRAIGHTEN), on(KEY_STRAIGHTEN, true));
    framework::set_checked(item(hwnd, ID_READ), on(KEY_READ, true));
    let folder = db.and_then(|d| d.get_setting(KEY_FOLDER)).filter(|f| !f.is_empty()).unwrap_or_else(crate::photo_folder::likely_folder);
    framework::set_control_text(item(hwnd, ID_FOLDER), &folder);
}

fn accept(hwnd: HWND) {
    let watch = framework::is_checked(item(hwnd, ID_WATCH));
    let folder = framework::get_control_text(item(hwnd, ID_FOLDER)).trim().trim_matches('"').to_string();
    if watch && !std::path::Path::new(&folder).is_dir() {
        let message = if folder.is_empty() { "Choose the folder your phone photos arrive in.".to_string() } else { format!("There is no folder at {folder}.") };
        let _ = crate::show_message_box(hwnd, &message, WINDOW_TITLE);
        framework::focus_control(hwnd, ID_FOLDER);
        return;
    }
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let was = db.get_setting_bool(KEY_WATCH, false);
    let _ = db.set_setting_bool(KEY_WATCH, watch);
    let _ = db.set_setting(KEY_FOLDER, &folder);
    let _ = db.set_setting_bool(KEY_STRAIGHTEN, framework::is_checked(item(hwnd, ID_STRAIGHTEN)));
    let _ = db.set_setting_bool(KEY_READ, framework::is_checked(item(hwnd, ID_READ)));
    framework::hide_dialog(hwnd);
    if let Some(owner) = OWNER.with(|c| *c.borrow()) {
        crate::photo_folder::sync(owner);
    }
    if watch {
        crate::announce_for_screen_reader("Watching the photo folder. New pictures in it are added as pages.".to_string());
    } else if was {
        crate::announce_for_screen_reader("The photo folder is no longer watched.".to_string());
    }
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(|c| *c.borrow()) {
        return h;
    }
    let instance = framework::module_handle();
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            520,
            330,
            OWNER.with(|c| *c.borrow()),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(photo folder) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let edit_class = framework::to_wide("EDIT");
    framework::control(
        hwnd, instance, &static_class,
        "Pictures that arrive in the folder, for example phone photos copied by iCloud Photos or OneDrive, are added as pages at the end of the open document. Pictures already there are left alone.",
        0, 12, 10, 484, 52, ID_INFO,
    );
    framework::control(hwnd, instance, &button_class, "&Watch this folder for new photos", framework::CHECKBOX_STYLE, 12, 70, 380, 20, ID_WATCH);
    framework::control(hwnd, instance, &static_class, "&Folder:", 0, 12, 102, 60, 18, ID_FOLDER_LABEL);
    framework::control(hwnd, instance, &edit_class, "", WS_TABSTOP.0 | WS_BORDER.0 | 0x0080 /* ES_AUTOHSCROLL */, 76, 99, 320, 22, ID_FOLDER);
    framework::control(hwnd, instance, &button_class, "&Browse…", framework::PUSHBUTTON_STYLE, 406, 98, 90, 24, ID_BROWSE);
    framework::control(hwnd, instance, &button_class, "&Cut each photo to the page and turn it upright", framework::CHECKBOX_STYLE, 12, 136, 420, 20, ID_STRAIGHTEN);
    framework::control(hwnd, instance, &button_class, "&Read the text in each photo", framework::CHECKBOX_STYLE, 12, 160, 420, 20, ID_READ);
    framework::control(
        hwnd, instance, &static_class,
        "Text is read with the engine and language set in Preferences > Scanning. ScanMaster has to be running.",
        0, 12, 190, 484, 36, ID_NOTE,
    );
    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 308, 244, 90, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 406, 244, 90, 26, ID_CANCEL);
    DIALOG.with(|c| *c.borrow_mut() = Some(hwnd));
    hwnd
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_OK => {
                    framework::guard_action(hwnd, "Saving the photo folder", || accept(hwnd));
                }
                ID_CANCEL => framework::hide_dialog(hwnd),
                ID_BROWSE => {
                    if let Some(folder) = super::batch_audio::show_folder_dialog(hwnd, "Choose the photo folder") {
                        framework::set_control_text(item(hwnd, ID_FOLDER), &folder.to_string_lossy());
                    }
                    framework::focus_control(hwnd, ID_FOLDER);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
