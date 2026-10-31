//! Thesaurus dialog (Tier 2 item 11 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/DictionaryDialog.xaml.cs` (the C#
//! Thesaurus menu item opens the same Dictionary dialog, which has
//! Synonyms/Antonyms/Related tabs). This Rust port provides a dedicated
//! thesaurus dialog using WordNet's synonym/antonym data.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterThesaurusDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Thesaurus";

pub(crate) const TH_ID_WORD_BOX: i32 = 5301;
pub(crate) const TH_ID_LOOKUP_BTN: i32 = 5302;
pub(crate) const TH_ID_SYNONYMS_LIST: i32 = 5303;
pub(crate) const TH_ID_ANTONYMS_LIST: i32 = 5304;
pub(crate) const TH_ID_STATUS: i32 = 5305;
pub(crate) const TH_ID_INSERT_BTN: i32 = 5306;
pub(crate) const TH_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static LOOKUP: RefCell<Option<scanmaster_core::wordnet::WordNetLookup>> = const { RefCell::new(None) };
}

pub(crate) fn show_thesaurus_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    init_lookup();
    // Pre-fill with current selection
    if let Some(text) = crate::with_active_editor(|editor| editor.selected_text()) {
        if !text.is_empty() {
            set_text(hwnd, TH_ID_WORD_BOX, &text);
            do_lookup(hwnd);
        }
    }
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_thesaurus_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn init_lookup() {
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
        register_th_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Heightened from 440 - same outer-vs-client-rect mismatch
                // fixed in Bullets & Numbering/Reorder Pages: Insert/Close
                // were sitting right at the window's bottom edge.
                CW_USEDEFAULT, CW_USEDEFAULT, 500, 470,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(thesaurus) failed")
        };
        create_th_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_th_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(th_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_th_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    // Word input
    framework::control(hwnd, instance, &static_class, "&Word:", 0, 12, 10, 40, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 56, 8, 340, 22, TH_ID_WORD_BOX);
    framework::control(hwnd, instance, &button_class, "&Lookup", framework::DEFAULT_PUSHBUTTON_STYLE, 406, 8, 80, 22, TH_ID_LOOKUP_BTN);

    // Synonyms
    framework::control(hwnd, instance, &static_class, "&Synonyms:", 0, 12, 40, 230, 18, 0);
    // Real bug fixed: both listboxes below were missing LBS_NOTIFY
    // (0x0001), so neither ever sent LBN_SELCHANGE and the selchange
    // handlers further down never ran - same class of bug as
    // preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 230, 300, TH_ID_SYNONYMS_LIST);

    // Antonyms
    framework::control(hwnd, instance, &static_class, "&Antonyms:", 0, 252, 40, 230, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        252, 60, 230, 300, TH_ID_ANTONYMS_LIST);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 370, 400, 18, TH_ID_STATUS);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 12, 398, 80, 24, TH_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 406, 398, 80, 24, TH_ID_CLOSE_BTN);
}

unsafe extern "system" fn th_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                TH_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                TH_ID_LOOKUP_BTN => {
                    // Enter reaches here through the default button: in a word list it looks that
                    // word up, anywhere else it looks up what is typed in the Word box.
                    if !lookup_selected_word(hwnd, true) {
                        do_lookup(hwnd);
                    }
                }
                TH_ID_INSERT_BTN => {
                    // Try synonyms first, then antonyms
                    let word = get_selected_list_text(hwnd, TH_ID_SYNONYMS_LIST)
                        .or_else(|| get_selected_list_text(hwnd, TH_ID_ANTONYMS_LIST));
                    if let Some(w) = word {
                        crate::with_active_editor(|editor| {
                            editor.insert_at_caret(&w);
                        });
                    }
                }
                // Moving through a list only selects a word and leaves the Word box alone;
                // Enter (above) or a double click looks the selected word up.
                TH_ID_SYNONYMS_LIST | TH_ID_ANTONYMS_LIST if code == 2 /* LBN_DBLCLK */ => {
                    lookup_selected_word(hwnd, false);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Looks up the word selected in the synonyms or antonyms list (only the one with focus when
/// `focused_only`), putting it in the Word box. `false` when there was none to look up.
fn lookup_selected_word(hwnd: HWND, focused_only: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
    let focus = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    for id in [TH_ID_SYNONYMS_LIST, TH_ID_ANTONYMS_LIST] {
        if focused_only && !unsafe { GetDlgItem(Some(hwnd), id) }.is_ok_and(|list| list == focus) {
            continue;
        }
        if let Some(word) = get_selected_list_text(hwnd, id) {
            set_text(hwnd, TH_ID_WORD_BOX, &word);
            do_lookup(hwnd);
            return true;
        }
    }
    false
}

fn do_lookup(hwnd: HWND) {
    let word = get_text(hwnd, TH_ID_WORD_BOX);
    let word = word.trim().to_string();
    if word.is_empty() { return; }

    let available = LOOKUP.with(|cell| cell.borrow().as_ref().map(|l| l.available()).unwrap_or(false));
    if !available {
        set_status(hwnd, "WordNet not installed.");
        return;
    }

    let entry = LOOKUP.with(|cell| cell.borrow().as_ref().and_then(|l| l.lookup(&word)));
    let Some(entry) = entry else {
        set_status(hwnd, &format!("No entry for \"{word}\"."));
        clear_list(hwnd, TH_ID_SYNONYMS_LIST);
        clear_list(hwnd, TH_ID_ANTONYMS_LIST);
        return;
    };

    let mut syns: Vec<String> = Vec::new();
    let mut ants: Vec<String> = Vec::new();
    for sense in &entry.senses {
        for s in &sense.synonyms {
            if !s.eq_ignore_ascii_case(&word) && !syns.contains(s) { syns.push(s.clone()); }
        }
        for a in &sense.antonyms {
            if !ants.contains(a) { ants.push(a.clone()); }
        }
    }

    populate_list(hwnd, TH_ID_SYNONYMS_LIST, &syns);
    populate_list(hwnd, TH_ID_ANTONYMS_LIST, &ants);
    set_status(hwnd, &format!("{} synonym(s), {} antonym(s).", syns.len(), ants.len()));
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

fn get_selected_list_text(hwnd: HWND, id: i32) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 256];
                let len = SendMessageW(list, LB_GETTEXT, Some(WPARAM(sel as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return Some(String::from_utf16_lossy(&buf[..len]));
            }
        }
    }
    None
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
    set_text(hwnd, TH_ID_STATUS, text);
}