//! File > Reopen with Encoding: a text, web page or Markdown file that reads as nonsense (accented letters
//! as pairs of odd characters, question marks, boxes) was written in another encoding than the one Scan
//! Master guessed. The list names the usual encodings; the preview shows the start of the file in the one
//! on the list; Reopen opens the file again read that way.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, LoadCursorW, RegisterClassW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterEncodingChoiceDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Reopen with Encoding";

const ID_LIST: i32 = 7101;
const ID_PREVIEW: i32 = 7102;
const ID_REOPEN: i32 = 1;
const ID_CANCEL: i32 = 2;

/// The first entry of the list: the file as it was opened.
const AUTOMATIC: &str = "Automatic (as it was opened)";

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static FILE: std::cell::RefCell<Option<(std::path::PathBuf, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

/// Shows the dialog for the file `path` whose bytes are `bytes`.
pub(crate) fn show(hwnd_owner: HWND, path: std::path::PathBuf, bytes: Vec<u8>) {
    OWNER.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    FILE.with(|c| *c.borrow_mut() = Some((path, bytes)));
    let hwnd = ensure_dialog();
    populate(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_encoding_choice_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                460,
                420,
                OWNER.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(encoding choice) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let edit_class = framework::to_wide("EDIT");

    // Labels come just before what they name, so a screen reader says them with the control.
    framework::control(hwnd, instance, &static_class, "&Read the file as:", 0, 12, 10, 420, 18, 0);
    framework::control(
        hwnd,
        instance,
        &listbox_class,
        "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */ | 0x0001 /* LBS_NOTIFY */,
        12,
        30,
        420,
        170,
        ID_LIST,
    );
    framework::control(hwnd, instance, &static_class, "&Start of the file, read that way:", 0, 12, 208, 420, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, 12, 228, 420, 110, ID_PREVIEW);
    framework::control(hwnd, instance, &button_class, "&Reopen", framework::DEFAULT_PUSHBUTTON_STYLE, 242, 348, 90, 26, ID_REOPEN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 342, 348, 90, 26, ID_CANCEL);
}

fn list_hwnd(hwnd: HWND) -> Option<HWND> {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), ID_LIST).ok() }
}

fn populate(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_ADDSTRING, LB_RESETCONTENT, LB_SETCURSEL};
    let Some(list) = list_hwnd(hwnd) else { return };
    unsafe {
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        let mut names = vec![AUTOMATIC.to_string()];
        names.extend(scanmaster_core::text_decode::ENCODING_CHOICES.iter().map(|c| c.name.to_string()));
        for name in &names {
            let wide = framework::to_wide(name);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    update_preview(hwnd);
}

/// The chosen entry: `None` for Automatic, else the encoding's label and name.
fn chosen(hwnd: HWND) -> Option<(&'static str, &'static str)> {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_GETCURSEL};
    let list = list_hwnd(hwnd)?;
    let sel = unsafe { SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 };
    if sel <= 0 {
        return None;
    }
    scanmaster_core::text_decode::ENCODING_CHOICES.get(sel as usize - 1).map(|c| (c.label, c.name))
}

/// The start of the file as the chosen entry reads it.
fn preview_text(bytes: &[u8], label: Option<&str>, path: &std::path::Path) -> String {
    let head = &bytes[..bytes.len().min(64 * 1024)];
    let text = match label {
        Some(label) => scanmaster_core::text_decode::decode_as(head, label).unwrap_or_default(),
        None if crate::file_format_for(path) == crate::FileFormat::Html => scanmaster_core::text_decode::decode_html(head, crate::system_code_page()),
        None => scanmaster_core::text_decode::decode_text(head, crate::system_code_page()),
    };
    let first: String = text.chars().take(600).collect();
    first.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn update_preview(hwnd: HWND) {
    let choice = chosen(hwnd).map(|(label, _)| label);
    let text = FILE.with(|f| f.borrow().as_ref().map(|(path, bytes)| preview_text(bytes, choice, path)).unwrap_or_default());
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(edit) = GetDlgItem(Some(hwnd), ID_PREVIEW) {
            let wide = framework::to_wide(&text);
            let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        }
    }
}

fn reopen(hwnd: HWND) {
    let Some((label, name)) = chosen(hwnd) else {
        // Automatic is how the file is open now.
        framework::hide_dialog(hwnd);
        return;
    };
    let path = FILE.with(|f| f.borrow().as_ref().map(|(p, _)| p.clone()));
    let owner = OWNER.with(|c| *c.borrow());
    framework::hide_dialog(hwnd);
    if let (Some(path), Some(owner)) = (path, owner) {
        crate::reopen_with_encoding(owner, path, label, name);
    }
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
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_CANCEL => framework::hide_dialog(hwnd),
                ID_REOPEN => reopen(hwnd),
                ID_LIST if code == 1 /* LBN_SELCHANGE */ => update_preview(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
