//! Tools > Speaker Voice Report: which voice each speaker style (and the narrator) is read with, in the engine and
//! speech profile in use now. A window with the report as plain text a screen reader reads line by line (a heading
//! for each style), with Copy and Save to a file of its own. It is a report only: nothing is added to the document.
//!
//! Character names are known only for speakers Detect Speakers found in this run of the program
//! (`speaker_voices::recall`); without them the styles and their voices are listed.

use std::cell::Cell;
use std::collections::HashMap;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_VSCROLL,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterVoiceReportDialogClass";
const WINDOW_TITLE: &str = "Speaker Voice Report";

const ID_TEXT: i32 = 7501;
const ID_COPY: i32 = 7502;
const ID_SAVE: i32 = 7503;
const ID_CLOSE: i32 = 2;

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// The report for the document in the active editor, with the engine and profile in use now.
pub(crate) fn current_report() -> String {
    let db = crate::preferences_db_for_dialogs();
    let engine = db.as_ref().and_then(|d| d.get_setting("prefs.speech_engine")).filter(|e| !e.is_empty()).unwrap_or_else(|| "sapi5".to_string());
    let engine_label = crate::speech_manager::available_engines().into_iter().find(|(id, _)| *id == engine).map_or_else(|| engine.clone(), |(_, name)| name);
    let voices = crate::speaker_voices::engine_voices(&engine);
    let (profile_name, profile_voices) = match db.as_ref().and_then(|d| d.get_active_speech_profile().ok().flatten()) {
        Some(p) => {
            let voices: HashMap<String, String> = db
                .as_ref()
                .and_then(|d| d.get_element_speech_styles(p.id).ok())
                .unwrap_or_default()
                .into_iter()
                .filter(|s| !s.voice_id.is_empty())
                .map(|s| (s.element, s.voice_id))
                .collect();
            (p.name, voices)
        }
        None => ("(none)".to_string(), HashMap::new()),
    };
    let narrator = db.as_ref().and_then(|d| d.get_setting("prefs.speech_voice")).unwrap_or_default();
    // The speaker styles the document uses, in the order they first appear.
    let mut in_document: Vec<String> = Vec::new();
    for (_, _, name) in crate::with_active_editor(|e| e.char_style_ranges()).unwrap_or_default() {
        if !in_document.contains(&name) {
            in_document.push(name);
        }
    }
    let entries = crate::speaker_voices::entries(&in_document, &profile_voices, &narrator, &voices, &crate::speaker_voices::recall());
    let mut text = crate::speaker_voices::report_text(&entries, &engine_label, &profile_name);
    if in_document.is_empty() {
        text.push_str("\r\nThe document has no speaker styles. Detect Speakers (Tools) can find the speakers and give them styles and voices.\r\n");
    }
    if voices.iter().all(|v| v.tag.is_empty()) {
        text.push_str("\r\nThe engine in use does not say which language its voices speak, so the languages of the voices are not listed.\r\n");
    }
    text
}

/// Opens the report window (or, with `SCANMASTER_TEST_VOICE_REPORT_PATH` set, writes the report there and opens nothing).
pub(crate) fn show_voice_report(owner: HWND) {
    let text = current_report();
    if let Ok(path) = std::env::var("SCANMASTER_TEST_VOICE_REPORT_PATH") {
        if !path.is_empty() {
            let _ = std::fs::write(path, &text);
            return;
        }
    }
    let hwnd = ensure_dialog(owner);
    framework::set_control_text(item(hwnd, ID_TEXT), &text);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_TEXT);
}

pub(crate) fn route_voice_report_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn ensure_dialog(owner: HWND) -> HWND {
    if let Some(h) = DIALOG.with(Cell::get) {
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
            640,
            520,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(voice report) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    // The label comes first, so a screen reader names the text from it.
    framework::control(hwnd, instance, &static_class, "&Report:", 0, 12, 12, 200, 18, 0);
    let style = framework::EDIT_STYLE | 0x0004 /* ES_MULTILINE */ | 0x0800 /* ES_READONLY */ | 0x0040 /* ES_AUTOVSCROLL */ | WS_VSCROLL.0;
    framework::control(hwnd, instance, &edit_class, "", style, 12, 32, 604, 400, ID_TEXT);
    framework::control(hwnd, instance, &button_class, "&Copy", framework::PUSHBUTTON_STYLE, 12, 444, 90, 26, ID_COPY);
    framework::control(hwnd, instance, &button_class, "&Save…", framework::PUSHBUTTON_STYLE, 108, 444, 90, 26, ID_SAVE);
    framework::control(hwnd, instance, &button_class, "Close", framework::DEFAULT_PUSHBUTTON_STYLE, 526, 444, 90, 26, ID_CLOSE);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn copy(hwnd: HWND) {
    let text = framework::get_control_text(item(hwnd, ID_TEXT));
    if crate::set_clipboard_text(hwnd, &text).is_ok() {
        crate::announce_for_screen_reader("Report copied.".into());
    }
}

fn save(hwnd: HWND) {
    let types = vec![("Text file (*.txt)".to_string(), vec!["txt".to_string()])];
    let table: Vec<Vec<String>> = types.iter().map(|(_, e)| e.clone()).collect();
    let offered = std::path::PathBuf::from("Speaker voices.txt");
    let confirm = crate::preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.confirm_overwrite", true)).unwrap_or(true);
    let Some((picked, index)) = crate::save_names::pick_save(hwnd, Some("Save speaker voice report"), Some(&offered), &types, true, confirm).ok().flatten() else { return };
    let (name, _) = crate::save_names::decide(&picked.to_string_lossy(), Some(&offered.to_string_lossy()), index, &table);
    let text = framework::get_control_text(item(hwnd, ID_TEXT));
    match std::fs::write(&name, text) {
        Ok(()) => crate::announce_for_screen_reader(format!("Report saved to {name}.")),
        Err(e) => {
            let _ = crate::show_message_box(hwnd, &format!("The report could not be saved: {e}"), WINDOW_TITLE);
        }
    }
}

fn close(hwnd: HWND) {
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            close(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_COPY => copy(hwnd),
                ID_SAVE => save(hwnd),
                ID_CLOSE => close(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
