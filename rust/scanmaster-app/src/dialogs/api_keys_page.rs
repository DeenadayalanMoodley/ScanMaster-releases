//! Preferences > API Keys: the one place the keys of every online service are
//! kept (AI providers, Cloud OCR services and Cloud TTS). Add a key, change it
//! or remove it. A key is typed into a password box, so it is not shown or read
//! out. Changes are saved at once (not on the dialog's OK), and the pages that
//! offer providers (AI, AI Tasks, Cloud TTS, Speech) follow.

use std::cell::RefCell;

use scanmaster_core::api_keys as catalogue;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, MessageBoxW, SendMessageW, IDYES, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MB_ICONQUESTION, MB_YESNO,
};

use super::framework;

const ID_TITLE: i32 = 5440;
const ID_INTRO: i32 = 5441;
const ID_LIST_LABEL: i32 = 5442;
const ID_LIST: i32 = 5443;
const ID_ADD: i32 = 5444;
const ID_EDIT: i32 = 5445;
const ID_REMOVE: i32 = 5446;
const ID_STATUS: i32 = 5447;

/// Every control on the page, for the dialog's page switching.
pub(crate) const PAGE_IDS: &[i32] = &[ID_TITLE, ID_INTRO, ID_LIST_LABEL, ID_LIST, ID_ADD, ID_EDIT, ID_REMOVE, ID_STATUS];

thread_local! {
    /// The service of each row of the list, in order.
    static ROWS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "API Keys", 0, x, y, 200, 18, ID_TITLE);
    framework::control(
        hwnd, instance, &static_class,
        "The keys of the online services ScanMaster uses, kept in one place: the AI providers, the Cloud OCR services and Cloud TTS. Keys are hidden when you type them and are kept on this computer, protected. The AI, AI Tasks, Cloud OCR and Cloud TTS pages offer only the services that have a key here.",
        0, x, y + 22, 530, 66, ID_INTRO,
    );
    framework::control(hwnd, instance, &static_class, "&Services with a key:", 0, x, y + 98, 250, 18, ID_LIST_LABEL);
    // LBS_NOTIFY | WS_VSCROLL | WS_BORDER
    framework::control(
        hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x0020_0000,
        x, y + 118, 530, 200, ID_LIST,
    );
    let by = y + 330;
    framework::control(hwnd, instance, &button_class, "&Add…", framework::PUSHBUTTON_STYLE, x, by, 90, 24, ID_ADD);
    framework::control(hwnd, instance, &button_class, "&Edit…", framework::PUSHBUTTON_STYLE, x + 100, by, 90, 24, ID_EDIT);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, x + 200, by, 90, 24, ID_REMOVE);
    framework::control(hwnd, instance, &static_class, "", 0, x, by + 34, 530, 36, ID_STATUS);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

/// How a service is listed: its name, what it is used for, and that it has a key.
fn row_text(service: &catalogue::Service) -> String {
    let state = match service.needs {
        catalogue::Needs::Host => "address saved",
        _ => "key saved",
    };
    format!("{}, {}, {state}", service.label, service.uses_text())
}

fn selected_service(hwnd: HWND) -> Option<&'static str> {
    let sel = unsafe { SendMessageW(item(hwnd, ID_LIST), LB_GETCURSEL, None, None).0 };
    if sel < 0 {
        return None;
    }
    ROWS.with(|r| r.borrow().get(sel as usize).copied())
}

fn fill_list(hwnd: HWND, select: Option<&str>) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let keep = select.map(str::to_string).or_else(|| selected_service(hwnd).map(str::to_string));
    let services = crate::api_keys::configured(&db);
    let list = item(hwnd, ID_LIST);
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for s in &services {
            let w = framework::to_wide(&row_text(s));
            SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let index = keep.and_then(|k| services.iter().position(|s| s.id == k)).or(if services.is_empty() { None } else { Some(0) });
        if let Some(i) = index {
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(i)), None);
        }
    }
    ROWS.with(|r| *r.borrow_mut() = services.iter().map(|s| s.id).collect());
    framework::set_enabled(hwnd, ID_EDIT, !services.is_empty());
    framework::set_enabled(hwnd, ID_REMOVE, !services.is_empty());
    framework::set_enabled(hwnd, ID_ADD, services.len() < catalogue::SERVICES.len());
    framework::set_control_text(
        item(hwnd, ID_STATUS),
        if services.is_empty() { "No service has a key yet. Choose Add." } else { "" },
    );
}

/// Called when the dialog loads its settings.
pub(crate) fn load(hwnd: HWND) {
    fill_list(hwnd, None);
}

/// After a key was added, changed or removed: the pages that offer providers follow.
fn changed(hwnd: HWND, select: Option<&str>) {
    fill_list(hwnd, select);
    super::preferences::keys_changed(hwnd);
}

fn after_saved(owner: HWND, id: &str) {
    changed(owner, Some(id));
    framework::focus_control(owner, ID_LIST);
    let label = catalogue::service(id).map_or(id, |s| s.label);
    framework::set_control_text(item(owner, ID_STATUS), &format!("{label} is saved."));
}

fn edit_selected(hwnd: HWND) {
    let Some(id) = selected_service(hwnd) else { return };
    super::api_key_edit::show_api_key_edit_dialog(hwnd, Some(id), after_saved);
}

fn remove_selected(hwnd: HWND) {
    let Some(service) = selected_service(hwnd).and_then(catalogue::service) else { return };
    let text = framework::to_wide(&format!(
        "Remove the {} key?\n\nIt is used for {}, which will stop working until you add a key again.",
        service.label,
        service.uses_text()
    ));
    let title = framework::to_wide("API Keys");
    let yes = unsafe { MessageBoxW(Some(hwnd), windows::core::PCWSTR(text.as_ptr()), windows::core::PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES };
    if !yes {
        return;
    }
    let removed = crate::preferences_db_for_dialogs().ok_or_else(|| "The settings could not be opened.".to_string()).and_then(|db| crate::api_keys::remove(&db, service.id));
    if let Err(e) = removed {
        let _ = crate::show_message_box(hwnd, &format!("The key could not be removed: {e}"), "API Keys");
        return;
    }
    changed(hwnd, None);
    framework::focus_control(hwnd, ID_LIST);
    framework::set_control_text(item(hwnd, ID_STATUS), &format!("The {} key is removed.", service.label));
}

/// Handles this page's commands; `true` if it was one of them.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    match id {
        ID_ADD => super::api_key_edit::show_api_key_edit_dialog(hwnd, None, after_saved),
        ID_EDIT => edit_selected(hwnd),
        ID_REMOVE => remove_selected(hwnd),
        ID_LIST if code == 2 /* LBN_DBLCLK */ => edit_selected(hwnd),
        ID_LIST => {}
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_control_ids_are_all_different() {
        let mut s = PAGE_IDS.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), PAGE_IDS.len());
    }

    #[test]
    fn a_row_says_the_service_what_it_is_for_and_that_a_key_is_saved() {
        let openai = catalogue::service("openai").unwrap();
        assert_eq!(row_text(openai), "OpenAI, AI and Cloud TTS, key saved");
        let ollama = catalogue::service("ollama").unwrap();
        assert!(row_text(ollama).ends_with("address saved"));
    }
}
