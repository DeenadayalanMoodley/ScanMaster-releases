//! Add an online library (an OPDS catalogue address, with a user name and password if it needs them), or sign
//! in to one already added. The libraries are listed in `dialogs::library`.

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG,
    SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::library::{self, CustomCatalog};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterLibraryAddDialogClass";

const ID_INFO: i32 = 7601;
const ID_NAME_LABEL: i32 = 7602;
const ID_NAME: i32 = 7603;
const ID_URL_LABEL: i32 = 7604;
const ID_URL: i32 = 7605;
const ID_USER_LABEL: i32 = 7606;
const ID_USER: i32 = 7607;
const ID_PASS_LABEL: i32 = 7608;
const ID_PASS: i32 = 7609;
const ID_OK: i32 = 7610;
const ID_CANCEL: i32 = 2;

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    /// Signing in to a library already added (its name and address are kept as they are).
    static SIGN_IN: Cell<bool> = const { Cell::new(false) };
    static DONE: RefCell<Option<Box<dyn Fn(HWND, &str)>>> = const { RefCell::new(None) };
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id)).trim().to_string()
}

pub(crate) fn route_library_add_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

/// Opens the window. `existing` is the library to sign in to; `done(owner, name)` is called after it is saved.
pub(crate) fn show_add_library_dialog(owner: HWND, existing: Option<CustomCatalog>, done: impl Fn(HWND, &str) + 'static) {
    OWNER.with(|c| c.set(Some(owner)));
    DONE.with(|d| *d.borrow_mut() = Some(Box::new(done)));
    let hwnd = ensure_dialog();
    SIGN_IN.with(|s| s.set(existing.is_some()));
    let (info, title) = if existing.is_some() {
        ("Give the user name and password for this library. They are kept on this computer, protected, and sent only to this library's own site.", "Sign in to a library")
    } else {
        ("Give the name you want for this library and the address of its OPDS catalogue (for example a Calibre server, Feedbooks or a public library). A user name and password are needed only if the library asks for them.", "Add an online library")
    };
    framework::set_control_text(item(hwnd, ID_INFO), info);
    framework::set_control_text(hwnd, title);
    let (name, url, user) = existing.map(|c| (c.name, c.url, c.user)).unwrap_or_default();
    framework::set_control_text(item(hwnd, ID_NAME), &name);
    framework::set_control_text(item(hwnd, ID_URL), &url);
    framework::set_control_text(item(hwnd, ID_USER), &user);
    framework::set_control_text(item(hwnd, ID_PASS), "");
    const EM_SETREADONLY: u32 = 0x00CF;
    let signing_in = SIGN_IN.with(Cell::get);
    unsafe {
        SendMessageW(item(hwnd, ID_NAME), EM_SETREADONLY, Some(WPARAM(usize::from(signing_in))), None);
        SendMessageW(item(hwnd, ID_URL), EM_SETREADONLY, Some(WPARAM(usize::from(signing_in))), None);
    }
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, if signing_in { ID_USER } else { ID_NAME });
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
    let title = framework::to_wide("Add an online library");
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
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(add library) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let edit_class = framework::to_wide("EDIT");
    // Each box straight after its label (a screen reader names it from that).
    framework::control(hwnd, instance, &static_class, "", 0, 12, 12, 484, 62, ID_INFO);
    framework::control(hwnd, instance, &static_class, "&Name:", 0, 12, 86, 120, 18, ID_NAME_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 140, 82, 356, 22, ID_NAME);
    framework::control(hwnd, instance, &static_class, "&Address of the catalogue:", 0, 12, 118, 124, 34, ID_URL_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 140, 114, 356, 22, ID_URL);
    framework::control(hwnd, instance, &static_class, "&User name (if needed):", 0, 12, 152, 124, 34, ID_USER_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 140, 148, 356, 22, ID_USER);
    framework::control(hwnd, instance, &static_class, "&Password:", 0, 12, 186, 124, 18, ID_PASS_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0020 /* ES_PASSWORD */, 140, 182, 356, 22, ID_PASS);
    framework::control(hwnd, instance, &button_class, "&Save", framework::DEFAULT_PUSHBUTTON_STYLE, 296, 232, 96, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 400, 232, 96, 26, ID_CANCEL);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn close(hwnd: HWND) {
    framework::set_control_text(item(hwnd, ID_PASS), "");
    framework::hide_dialog(hwnd);
}

/// Checks what was typed; the error to show, or the library and its password.
pub(crate) fn check(name: &str, url: &str, user: &str) -> Result<CustomCatalog, String> {
    let (name, url, user) = (name.trim(), url.trim(), user.trim());
    if name.is_empty() {
        return Err("Give the library a name.".into());
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() < 10 || url.contains(char::is_whitespace) {
        return Err("The address must start with http:// or https://.".into());
    }
    if url.starts_with("http://") && !user.is_empty() {
        return Err("A user name and password would be sent without protection to an http:// address. Use an https:// address, or leave the user name empty.".into());
    }
    if ["Project Gutenberg", "Internet Archive"].iter().any(|n| n.eq_ignore_ascii_case(name)) {
        return Err("That name is used by a built-in library. Choose another.".into());
    }
    Ok(CustomCatalog { name: name.to_string(), url: url.to_string(), user: user.to_string() })
}

fn save(hwnd: HWND) {
    let entry = match check(&text(hwnd, ID_NAME), &text(hwnd, ID_URL), &text(hwnd, ID_USER)) {
        Ok(e) => e,
        Err(msg) => {
            let _ = crate::show_message_box(hwnd, &msg, "Online library");
            return;
        }
    };
    let password = framework::get_control_text(item(hwnd, ID_PASS));
    if let Err(e) = library::save_custom(entry.clone(), &password) {
        let _ = crate::show_message_box(hwnd, &format!("The library could not be saved: {e}"), "Online library");
        return;
    }
    close(hwnd);
    let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
    DONE.with(|d| {
        if let Some(f) = d.borrow().as_ref() {
            f(owner, &entry.name);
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
            match (wparam.0 & 0xFFFF) as i32 {
                ID_OK => save(hwnd),
                ID_CANCEL => close(hwnd),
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
    fn a_library_needs_a_name_and_a_web_address() {
        assert!(check("", "https://x.org/opds", "").is_err());
        assert!(check("X", "x.org/opds", "").is_err());
        assert!(check("X", "https://x.org/opds feed", "").is_err());
        let ok = check("  My Calibre ", " https://x.org/opds ", " me ").unwrap();
        assert_eq!((ok.name.as_str(), ok.url.as_str(), ok.user.as_str()), ("My Calibre", "https://x.org/opds", "me"));
    }

    #[test]
    fn a_password_is_not_sent_over_plain_http() {
        assert!(check("X", "http://192.168.1.5:8080/opds", "me").is_err());
        assert!(check("X", "http://192.168.1.5:8080/opds", "").is_ok(), "no sign-in, nothing to protect");
        assert!(check("project gutenberg", "https://x.org/opds", "").is_err(), "a built-in name");
    }

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [ID_INFO, ID_NAME_LABEL, ID_NAME, ID_URL_LABEL, ID_URL, ID_USER_LABEL, ID_USER, ID_PASS_LABEL, ID_PASS, ID_OK, ID_CANCEL];
        let mut s = ids.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }
}
