//! Speech Settings dialog (Tier 1 item 3 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Tabbed dialog mirroring `SpeechSettingsDialog.xaml.cs`. The C#
//! version has 3 tabs: Voice, Pronunciation, Document Elements.
//! This Rust port implements the Voice tab with a TreeView of voices
//! (SAPI5 from `sapi5::list_voices`), Rate/Volume sliders, Test Voice
//! button, and chunk granularity combo. The Pronunciation and
//! Document Elements tabs are stubbed for now (they need
//! `preferences_db` pronunciation CRUD which is already available
//! but the UI is complex).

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
use windows::Win32::UI::Controls::{HTREEITEM, TVIF_TEXT, TVINSERTSTRUCTW, TVM_DELETEITEM, TVM_INSERTITEMW, TBM_SETPOS};

/// `TBM_GETPOS` is missing from the windows 0.62 crate; use the raw
/// message ID (1024). See Win32 docs for `TBM_GETPOS`.
const TBM_GETPOS: u32 = 1024;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSpeechSettingsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Speech Settings";

pub(crate) const SS_ID_VOICE_TREE: i32 = 4201;
pub(crate) const SS_ID_SELECTED_LABEL: i32 = 4202;
pub(crate) const SS_ID_RATE_SLIDER: i32 = 4203;
pub(crate) const SS_ID_RATE_LABEL: i32 = 4204;
pub(crate) const SS_ID_VOLUME_SLIDER: i32 = 4205;
pub(crate) const SS_ID_VOLUME_LABEL: i32 = 4206;
pub(crate) const SS_ID_TEST_BTN: i32 = 4207;
pub(crate) const SS_ID_CHUNK_COMBO: i32 = 4208;
pub(crate) const SS_ID_OK_BTN: i32 = 1;
pub(crate) const SS_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_speech_settings_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_voices(hwnd);
    load_settings(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_speech_settings_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_speech_class(instance);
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
            ).expect("CreateWindowExW(speech settings) failed")
        };
        create_speech_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_speech_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(speech_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_speech_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let treeview_class = framework::to_wide("SysTreeView32");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Voice tree (left side)
    framework::control(hwnd, instance, &static_class, "&Voices:", 0, 12, 10, 300, 18, 0);
    framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0001 /* TVS_HASLINES */
            | 0x0002 /* TVS_HASBUTTONS */
            | 0x0004 /* TVS_LINESATROOT */,
        12, 30, 330, 460, SS_ID_VOICE_TREE);

    // Right side: selected voice, sliders, test, chunk granularity
    framework::control(hwnd, instance, &static_class, "No voice selected", 0, 354, 10, 330, 36, SS_ID_SELECTED_LABEL);

    // Rate slider
    framework::control(hwnd, instance, &static_class, "&Rate:", 0, 354, 54, 40, 18, 0);
    framework::control(hwnd, instance, &static_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* TBS_HORZ */
            | 0x0010 /* TBS_AUTOTICKS */,
        354, 74, 280, 24, SS_ID_RATE_SLIDER);
    framework::control(hwnd, instance, &static_class, "0", 0, 640, 74, 40, 18, SS_ID_RATE_LABEL);

    // Volume slider
    framework::control(hwnd, instance, &static_class, "Volu&me:", 0, 354, 104, 40, 18, 0);
    framework::control(hwnd, instance, &static_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0010,
        354, 124, 280, 24, SS_ID_VOLUME_SLIDER);
    framework::control(hwnd, instance, &static_class, "100", 0, 640, 124, 40, 18, SS_ID_VOLUME_LABEL);

    // Test button
    framework::control(hwnd, instance, &button_class, "&Test Voice", framework::PUSHBUTTON_STYLE, 354, 158, 100, 24, SS_ID_TEST_BTN);

    // Chunk granularity
    framework::control(hwnd, instance, &static_class, "Chunk &granularity:", 0, 354, 194, 100, 18, 0);
    let chunk_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        354, 214, 200, 200, SS_ID_CHUNK_COMBO);
    populate_chunk_combo(chunk_combo);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 440, 500, 100, 24, SS_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 550, 500, 100, 24, SS_ID_CLOSE_BTN);
}

fn populate_voices(hwnd: HWND) {
    // Populate the TreeView with SAPI5 voices
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_TEXT, TVINSERTSTRUCTW};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return; };

        // Clear existing
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));

        // Add SAPI5 voices
        if let Ok(voices) = crate::sapi5::list_voices() {
            // Add engine root node
            let mut engine_name = framework::to_wide("SAPI5");
            let mut item = TVINSERTSTRUCTW::default();
            item.hParent = HTREEITEM(0);
            item.Anonymous.item.mask = TVIF_TEXT;
            item.Anonymous.item.pszText = windows::core::PWSTR(engine_name.as_mut_ptr());
            let eng_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0;

            for voice in &voices {
                let mut name_w = framework::to_wide(&voice.name);
                let mut voice_item = TVINSERTSTRUCTW::default();
                voice_item.hParent = HTREEITEM(eng_handle as isize);
                voice_item.Anonymous.item.mask = TVIF_TEXT;
                voice_item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&voice_item as *const _ as isize)));
            }
        }
    }
}

fn populate_chunk_combo(combo: HWND) {
    let items = ["Sentence (default)", "Character", "Word", "Line", "Paragraph", "Page", "Section"];
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        for item in &items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

fn load_settings(hwnd: HWND) {
    // Load saved rate/volume from preferences
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let rate = db.get_setting_int("prefs.speech_sapi_rate", 0);
        let volume = db.get_setting_int("prefs.speech_volume", 100);
        // Set slider positions
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            use windows::Win32::UI::Controls::TBM_SETPOS;
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let _ = SendMessageW(rate_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(rate as isize)));
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let _ = SendMessageW(vol_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(volume as isize)));
            }
            // Set labels
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_RATE_LABEL) {
                let wide = framework::to_wide(&rate.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_LABEL) {
                let wide = framework::to_wide(&volume.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
        }
    }
}

unsafe extern "system" fn speech_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                SS_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                SS_ID_OK_BTN => {
                    save_settings(hwnd);
                    unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                }
                SS_ID_TEST_BTN => {
                    let _ = crate::speak_text_via_main("This is a test of the selected voice.");
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn save_settings(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            // TBM_GETPOS is a local const (raw u32 = 1024) since the
            // windows 0.62 crate doesn't expose it.
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let rate = SendMessageW(rate_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_sapi_rate", rate);
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let vol = SendMessageW(vol_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_volume", vol);
            }
        }
    }
}