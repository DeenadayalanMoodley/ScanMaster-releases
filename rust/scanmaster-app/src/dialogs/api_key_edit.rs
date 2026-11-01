//! Add or change the key of one service (Preferences > API Keys). The key is
//! typed into a password box, so it is not shown and a screen reader does not
//! read it out. Mathpix also takes an application ID; Ollama takes the address
//! of its server instead of a key.

use std::cell::{Cell, RefCell};

use scanmaster_core::api_keys::{self as catalogue, Needs, Service};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING, CB_GETCURSEL,
    CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_HIDE, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use super::framework;
use crate::api_keys::Entry;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterApiKeyEditClass";

const ID_INFO: i32 = 7830;
const ID_SERVICE_LABEL: i32 = 7831;
const ID_SERVICE: i32 = 7832;
const ID_KEY_LABEL: i32 = 7833;
const ID_KEY: i32 = 7834;
const ID_APP_ID_LABEL: i32 = 7835;
const ID_APP_ID: i32 = 7836;
const ID_HOST_LABEL: i32 = 7837;
const ID_HOST: i32 = 7838;
const ID_STATUS: i32 = 7839;
const ID_OK: i32 = 7840;
const ID_CANCEL: i32 = 2;

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The services the Service list offers, in order.
    static CHOICES: RefCell<Vec<&'static Service>> = const { RefCell::new(Vec::new()) };
    static DONE: RefCell<Option<Box<dyn Fn(HWND, &str)>>> = const { RefCell::new(None) };
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id)).trim().to_string()
}

pub(crate) fn route_api_key_edit_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn info_for(service: &Service) -> String {
    let what = match service.needs {
        Needs::Key => "Paste the API key from the service's website. It is kept on this computer, protected, and sent only to that service.",
        Needs::IdAndKey => "Mathpix needs the application ID and the application key from your Mathpix account. They are kept on this computer, protected, and sent only to Mathpix.",
        Needs::Host => "The address of your Ollama server, for example http://localhost:11434. Ollama on your own computer needs no key.",
    };
    format!("{what} Used for: {}.", service.uses_text())
}

fn selected(hwnd: HWND) -> Option<&'static Service> {
    let sel = unsafe { SendMessageW(item(hwnd, ID_SERVICE), CB_GETCURSEL, None, None).0 };
    if sel < 0 {
        return None;
    }
    CHOICES.with(|c| c.borrow().get(sel as usize).copied())
}

/// Shows the boxes the chosen service needs.
fn on_service_changed(hwnd: HWND) {
    let Some(service) = selected(hwnd) else { return };
    framework::set_control_text(item(hwnd, ID_INFO), &info_for(service));
    let show = |ids: &[i32], on: bool| {
        for &id in ids {
            unsafe {
                let _ = ShowWindow(item(hwnd, id), if on { SW_SHOW } else { SW_HIDE });
            }
        }
    };
    show(&[ID_KEY_LABEL, ID_KEY], service.needs != Needs::Host);
    show(&[ID_APP_ID_LABEL, ID_APP_ID], service.needs == Needs::IdAndKey);
    show(&[ID_HOST_LABEL, ID_HOST], service.needs == Needs::Host);
    framework::set_control_text(item(hwnd, ID_KEY_LABEL), if service.needs == Needs::IdAndKey { "Application &key:" } else { "API &key:" });
    framework::set_control_text(item(hwnd, ID_STATUS), "");
}

/// The services that can still be added: those with nothing saved yet.
fn addable(db: &crate::preferences_db::PreferencesDb) -> Vec<&'static Service> {
    catalogue::SERVICES.iter().filter(|s| !crate::api_keys::is_configured(db, s.id)).collect()
}

/// Opens the window to add a key (`existing` = `None`) or change one.
/// `done(owner, label)` is called after it is saved.
pub(crate) fn show_api_key_edit_dialog(owner: HWND, existing: Option<&'static str>, done: impl Fn(HWND, &str) + 'static) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    OWNER.with(|c| c.set(Some(owner)));
    DONE.with(|d| *d.borrow_mut() = Some(Box::new(done)));
    let hwnd = ensure_dialog();
    let choices: Vec<&'static Service> = match existing.and_then(catalogue::service) {
        Some(s) => vec![s],
        None => addable(&db),
    };
    if choices.is_empty() {
        let _ = crate::show_message_box(owner, "Every service already has a key. Choose Edit to change one.", "API Keys");
        return;
    }
    framework::set_control_text(hwnd, if existing.is_some() { "Change an API key" } else { "Add an API key" });
    let combo = item(hwnd, ID_SERVICE);
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, None, None);
        for s in &choices {
            let w = framework::to_wide(&format!("{} ({})", s.label, s.uses_text()));
            SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), None);
    }
    framework::set_enabled(hwnd, ID_SERVICE, existing.is_none());
    CHOICES.with(|c| *c.borrow_mut() = choices);
    let entry = existing.map(|id| crate::api_keys::get(&db, id)).unwrap_or_default();
    framework::set_control_text(item(hwnd, ID_KEY), &entry.key);
    framework::set_control_text(item(hwnd, ID_APP_ID), &entry.app_id);
    framework::set_control_text(item(hwnd, ID_HOST), if entry.host.is_empty() { catalogue::OLLAMA_DEFAULT_HOST } else { &entry.host });
    on_service_changed(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, if existing.is_some() { ID_KEY } else { ID_SERVICE });
}

fn ensure_dialog() -> HWND {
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
    let title = framework::to_wide("Add an API key");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            540,
            330,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(api key edit) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let edit_class = framework::to_wide("EDIT");
    let combo_class = framework::to_wide("COMBOBOX");
    let list_style = WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    // Each box straight after its label (a screen reader names it from that).
    framework::control(hwnd, instance, &static_class, "", 0, 12, 12, 504, 64, ID_INFO);
    framework::control(hwnd, instance, &static_class, "Ser&vice:", 0, 12, 90, 150, 18, ID_SERVICE_LABEL);
    framework::control(hwnd, instance, &combo_class, "", list_style, 170, 86, 346, 220, ID_SERVICE);
    framework::control(hwnd, instance, &static_class, "App &ID:", 0, 12, 122, 150, 18, ID_APP_ID_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 170, 118, 346, 22, ID_APP_ID);
    framework::control(hwnd, instance, &static_class, "API &key:", 0, 12, 154, 150, 18, ID_KEY_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0020 /* ES_PASSWORD */, 170, 150, 346, 22, ID_KEY);
    framework::control(hwnd, instance, &static_class, "Server &address:", 0, 12, 154, 150, 18, ID_HOST_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 170, 150, 346, 22, ID_HOST);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 190, 504, 40, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Save", framework::DEFAULT_PUSHBUTTON_STYLE, 316, 244, 96, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 420, 244, 96, 26, ID_CANCEL);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

/// Hides the window and forgets what was typed.
fn close(hwnd: HWND) {
    for id in [ID_KEY, ID_APP_ID, ID_HOST] {
        framework::set_control_text(item(hwnd, id), "");
    }
    framework::hide_dialog(hwnd);
}

/// What was typed for the chosen service, or what is missing.
fn entry_from_boxes(hwnd: HWND, service: &Service) -> Result<Entry, String> {
    let mut entry = Entry::default();
    match service.needs {
        Needs::Key => {
            entry.key = text(hwnd, ID_KEY);
            if entry.key.is_empty() {
                return Err(format!("Type the {} API key.", service.label));
            }
        }
        Needs::IdAndKey => {
            entry.app_id = text(hwnd, ID_APP_ID);
            entry.key = text(hwnd, ID_KEY);
            if entry.app_id.is_empty() || entry.key.is_empty() {
                return Err("Type both the application ID and the application key.".into());
            }
        }
        Needs::Host => {
            entry.host = text(hwnd, ID_HOST);
            if !(entry.host.starts_with("http://") || entry.host.starts_with("https://")) {
                return Err("The address must start with http:// or https://.".into());
            }
        }
    }
    Ok(entry)
}

fn save(hwnd: HWND) {
    let Some(service) = selected(hwnd) else { return };
    let entry = match entry_from_boxes(hwnd, service) {
        Ok(e) => e,
        Err(msg) => {
            framework::set_control_text(item(hwnd, ID_STATUS), &msg);
            let _ = crate::show_message_box(hwnd, &msg, "API Keys");
            framework::focus_control(hwnd, if service.needs == Needs::Host { ID_HOST } else { ID_KEY });
            return;
        }
    };
    let saved = crate::preferences_db_for_dialogs().ok_or_else(|| "The settings could not be opened.".to_string()).and_then(|db| crate::api_keys::set(&db, service.id, &entry));
    if let Err(e) = saved {
        let _ = crate::show_message_box(hwnd, &format!("The key could not be saved: {e}"), "API Keys");
        return;
    }
    close(hwnd);
    let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
    DONE.with(|d| {
        if let Some(f) = d.borrow().as_ref() {
            f(owner, service.id);
        }
    });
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
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_OK => {
                    framework::guard_action(hwnd, "Saving the key", || save(hwnd));
                }
                ID_CANCEL => close(hwnd),
                ID_SERVICE if code == 1 /* CBN_SELCHANGE */ => on_service_changed(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [ID_INFO, ID_SERVICE_LABEL, ID_SERVICE, ID_KEY_LABEL, ID_KEY, ID_APP_ID_LABEL, ID_APP_ID, ID_HOST_LABEL, ID_HOST, ID_STATUS, ID_OK, ID_CANCEL];
        let mut s = ids.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }

    #[test]
    fn every_service_explains_itself_and_says_what_it_is_for() {
        for s in catalogue::SERVICES {
            let info = info_for(s);
            assert!(info.contains("Used for:"), "{info}");
        }
    }
}
