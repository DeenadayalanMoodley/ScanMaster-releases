//! Dictionary Lookup dialog (Tier 2 item 10 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/DictionaryDialog.xaml.cs` — WordNet-
//! backed definitions, synonyms, antonyms, examples, and related terms.
//! Uses `scanmaster_core::wordnet::WordNetLookup` for the back end.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDictionaryDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Dictionary Lookup";

pub(crate) const DICT_ID_WORD_BOX: i32 = 5201;
pub(crate) const DICT_ID_LOOKUP_BTN: i32 = 5202;
pub(crate) const DICT_ID_RESULTS_LIST: i32 = 5203;
pub(crate) const DICT_ID_DEFINITIONS_BOX: i32 = 5204;
pub(crate) const DICT_ID_STATUS: i32 = 5205;
pub(crate) const DICT_ID_INSERT_BTN: i32 = 5206;
pub(crate) const DICT_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static LOOKUP: RefCell<Option<scanmaster_core::wordnet::WordNetLookup>> = const { RefCell::new(None) };
}

pub(crate) fn show_dictionary_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    init_lookup();
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_dictionary_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn init_lookup() {
    // Resolve the WordNet dict directory from app_paths
    let dict_dir = crate::app_paths_for_dialogs()
        .ok()
        .map(|p| PathBuf::from(&p.home_directory).join("tools").join("wordnet").join("dict"))
        .unwrap_or_else(|| PathBuf::from("tools").join("wordnet").join("dict"));

    let lookup = scanmaster_core::wordnet::WordNetLookup::new(&dict_dir);
    LOOKUP.with(|cell| *cell.borrow_mut() = Some(lookup));
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_dict_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 480,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(dictionary) failed")
        };
        create_dict_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_dict_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(dict_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_dict_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    // Word input
    framework::control(hwnd, instance, &static_class, "&Word:", 0, 12, 10, 40, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 56, 8, 380, 22, DICT_ID_WORD_BOX);
    framework::control(hwnd, instance, &button_class, "&Lookup", framework::PUSHBUTTON_STYLE, 446, 8, 90, 22, DICT_ID_LOOKUP_BTN);

    // Results list (synonyms/antonyms/related)
    framework::control(hwnd, instance, &static_class, "Synonyms / Antonyms / Related:", 0, 12, 40, 250, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 250, 300, DICT_ID_RESULTS_LIST);

    // Definitions box
    framework::control(hwnd, instance, &static_class, "Definitions:", 0, 272, 40, 270, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::EDIT_STYLE | 0x0008 /* ES_READONLY */ | 0x0040 /* ES_MULTILINE */ | 0x200000 | 0x100000,
        272, 60, 276, 300, DICT_ID_DEFINITIONS_BOX);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 370, 400, 18, DICT_ID_STATUS);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 12, 398, 80, 24, DICT_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 446, 398, 90, 24, DICT_ID_CLOSE_BTN);
}

unsafe extern "system" fn dict_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                DICT_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                DICT_ID_LOOKUP_BTN => do_lookup(hwnd),
                DICT_ID_INSERT_BTN => {
                    // Insert the selected word from the results list
                    let word = get_selected_list_text(hwnd, DICT_ID_RESULTS_LIST);
                    if !word.is_empty() {
                        if let Some(bridge) = crate::richedit_bridge_clone() {
                            bridge.insert_text_at_caret(&word);
                        }
                    }
                }
                DICT_ID_RESULTS_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    // Follow selection: look up the selected word
                    let word = get_selected_list_text(hwnd, DICT_ID_RESULTS_LIST);
                    if !word.is_empty() {
                        set_text(hwnd, DICT_ID_WORD_BOX, &word);
                        do_lookup(hwnd);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn do_lookup(hwnd: HWND) {
    let word = get_text(hwnd, DICT_ID_WORD_BOX);
    let word = word.trim().to_string();
    if word.is_empty() { return; }

    let available = LOOKUP.with(|cell| cell.borrow().as_ref().map(|l| l.available()).unwrap_or(false));
    if !available {
        set_status(hwnd, "WordNet not installed.");
        return;
    }

    let entry = LOOKUP.with(|cell| {
        cell.borrow().as_ref().and_then(|l| l.lookup(&word))
    });

    let Some(entry) = entry else {
        set_status(hwnd, &format!("No entry for \"{word}\"."));
        set_text(hwnd, DICT_ID_DEFINITIONS_BOX, &format!("No entry for \"{word}\".\r\nWordNet has no exact match. Try a different spelling or a singular form."));
        clear_list(hwnd, DICT_ID_RESULTS_LIST);
        return;
    };

    let sense_count = entry.senses.len();
    set_status(hwnd, &format!("{sense_count} sense{} found.", if sense_count == 1 { "" } else { "s" }));

    // Build definitions text
    let mut defs = String::new();
    for (i, sense) in entry.senses.iter().enumerate() {
        let pos_name = match sense.pos {
            scanmaster_core::wordnet::Pos::Noun => "n.",
            scanmaster_core::wordnet::Pos::Verb => "v.",
            scanmaster_core::wordnet::Pos::Adjective => "adj.",
            scanmaster_core::wordnet::Pos::Adverb => "adv.",
        };
        defs.push_str(&format!("{}. ({}) {}\r\n", i + 1, pos_name, sense.definition));
        if !sense.examples.is_empty() {
            defs.push_str(&format!("   Example: {}\r\n", sense.examples.join("; ")));
        }
        if !sense.synonyms.is_empty() {
            defs.push_str(&format!("   Synonyms: {}\r\n", sense.synonyms.join(", ")));
        }
        if !sense.antonyms.is_empty() {
            defs.push_str(&format!("   Antonyms: {}\r\n", sense.antonyms.join(", ")));
        }
        defs.push('\n');
    }
    set_text(hwnd, DICT_ID_DEFINITIONS_BOX, defs.trim());

    // Populate results list with synonyms + antonyms + related
    let mut results: Vec<String> = Vec::new();
    for sense in &entry.senses {
        for s in &sense.synonyms {
            if !s.eq_ignore_ascii_case(&word) && !results.contains(s) {
                results.push(s.clone());
            }
        }
        for a in &sense.antonyms {
            if !results.contains(a) { results.push(a.clone()); }
        }
        for h in sense.hypernyms.iter().chain(sense.hyponyms.iter()) {
            if !results.contains(h) { results.push(h.clone()); }
        }
    }
    populate_list(hwnd, DICT_ID_RESULTS_LIST, &results);
}

fn populate_list(hwnd: HWND, id: i32, items: &[String]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for item in items {
                let wide = framework::to_wide(item);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

fn clear_list(hwnd: HWND, id: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn get_selected_list_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 256];
                let len = SendMessageW(list, LB_GETTEXT, Some(WPARAM(sel as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return String::from_utf16_lossy(&buf[..len]);
            }
        }
    }
    String::new()
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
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

fn set_status(hwnd: HWND, text: &str) {
    set_text(hwnd, DICT_ID_STATUS, text);
}