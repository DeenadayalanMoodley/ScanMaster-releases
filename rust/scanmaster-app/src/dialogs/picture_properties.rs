//! Format > Picture Properties: what the picture at the caret is for (informative, decorative,
//! functional, a picture of text, complex) and its alternative text.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_BTNFACE, HBRUSH};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CBN_SELCHANGE,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW,
    WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::picture_purpose::{Purpose, DECORATIVE_LABEL};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPicturePropertiesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Picture Properties";

const PP_ID_PURPOSE: i32 = 5121;
const PP_ID_ALT: i32 = 5122;
const PP_ID_OK: i32 = 1;
const PP_ID_CANCEL: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// Where the picture was when the dialog opened.
    static POSITION: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

pub(crate) fn show_picture_properties_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let found = crate::with_active_editor(|editor| {
        let position = editor.selection().start;
        editor.image_at(position).map(|i| (position, i.alt_text.unwrap_or_default(), editor.picture_purpose_at(position)))
    })
    .flatten();
    let Some((position, alt, purpose)) = found else {
        let _ = crate::show_message_box(hwnd_owner, "There's no picture at the caret. Put the cursor on a picture first.", WINDOW_TITLE);
        return;
    };
    POSITION.with(|p| p.set(position));
    let hwnd = ensure_dialog();
    let index = Purpose::ALL.iter().position(|p| *p == purpose).unwrap_or(0);
    unsafe {
        let _ = SendMessageW(item(hwnd, PP_ID_PURPOSE), CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    let alt = if alt == DECORATIVE_LABEL { String::new() } else { alt };
    framework::set_control_text(item(hwnd, PP_ID_ALT), &alt);
    framework::set_enabled(hwnd, PP_ID_ALT, purpose != Purpose::Decorative);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_picture_properties_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(pp_wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                500,
                240,
                OWNER_HWND.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(picture properties) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003; // drop-down list
    // Each control straight after its label (screen readers name it from that).
    framework::control(hwnd, instance, &static_class, "&Purpose:", 0, 12, 14, 120, 18, 0);
    let purpose = framework::control(hwnd, instance, &combo_class, "", combo_style, 12, 34, 464, 200, PP_ID_PURPOSE);
    for p in Purpose::ALL {
        let w = framework::to_wide(p.label());
        unsafe {
            let _ = SendMessageW(purpose, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "Alternative &text:", 0, 12, 68, 300, 18, 0);
    let alt = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE, 12, 88, 464, 70, PP_ID_ALT);
    framework::disable_tab_capture(alt);
    framework::ok_cancel_buttons(hwnd, instance, PP_ID_OK, PP_ID_CANCEL, 268, 376, 168);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn chosen(hwnd: HWND) -> Purpose {
    let index = unsafe { SendMessageW(item(hwnd, PP_ID_PURPOSE), CB_GETCURSEL, None, None).0 };
    Purpose::ALL.get(index.max(0) as usize).copied().unwrap_or_default()
}

fn apply(hwnd: HWND) {
    let purpose = chosen(hwnd);
    let alt = framework::get_control_text(item(hwnd, PP_ID_ALT)).replace("\r\n", " ").replace('\n', " ");
    let position = POSITION.with(std::cell::Cell::get);
    let done = crate::with_active_editor(|editor| editor.set_picture_purpose_at(position, purpose, &alt)).unwrap_or(false);
    framework::hide_dialog(hwnd);
    let name = purpose.label().split(" (").next().unwrap_or_default().to_lowercase();
    crate::announce_for_screen_reader(if done {
        match purpose {
            Purpose::Decorative => "Picture marked as decorative.".to_string(),
            _ if alt.trim().is_empty() => format!("Picture marked as {name}. It has no alternative text."),
            _ => format!("Picture marked as {name}. Alternative text set."),
        }
    } else {
        "The picture could not be changed.".to_string()
    });
}

unsafe extern "system" fn pp_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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
            let code = (wparam.0 >> 16) as u32;
            match (wparam.0 & 0xFFFF) as i32 {
                PP_ID_OK => apply(hwnd),
                PP_ID_CANCEL => framework::hide_dialog(hwnd),
                PP_ID_PURPOSE if code == CBN_SELCHANGE => framework::set_enabled(hwnd, PP_ID_ALT, chosen(hwnd) != Purpose::Decorative),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
