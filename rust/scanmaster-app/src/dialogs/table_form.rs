//! A small modal form for the Table menu's commands that ask for a few
//! choices: Split Cells (columns, rows), Convert Table to Text and Text to
//! Table (the separator), Sort (column, order, kind).
//!
//! Each field is a label and either a number box or a drop-down list, in the
//! order given; OK returns the numbers (a list's number is the item chosen,
//! counting from 0), Cancel or Escape returns `None`. Every label has a
//! mnemonic, the first field has the focus, and Enter is OK, so it can be
//! done from the keyboard alone.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetDlgItem, IsDialogMessageW, RegisterClassW, SendMessageW, ShowWindow,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

const WINDOW_CLASS_NAME: &str = "ScanMasterTableFormClass";
const FIRST_FIELD_ID: i32 = 5001;
const OK_ID: i32 = 1; // IDOK, so Enter submits (see table.rs)
const CANCEL_ID: i32 = 2;

pub(crate) enum FormField {
    /// A whole number from `min` to `max`.
    Number { label: &'static str, default: i32, min: i32, max: i32 },
    /// A drop-down list; the result is the position of the item chosen.
    Choice { label: &'static str, options: Vec<&'static str>, default: usize },
    /// Free text (read back with `show_form_text`).
    Text { label: &'static str, default: String },
}

thread_local! {
    static RESULT: std::cell::RefCell<Option<Vec<i32>>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FIELDS: std::cell::RefCell<Vec<(i32, i32, i32, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Which fields are text, and what OK read from each (numbers and lists as text too).
    static TEXT_FIELDS: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
    static TEXT_RESULT: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The label of each field, for saying which number was not accepted.
    static LABELS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Like `show_form`, for a form with text fields: every field's answer as text
/// (a number as its digits, a list as the position of the item chosen).
pub(crate) fn show_form_text(owner: HWND, title: &str, fields: &[FormField]) -> Option<Vec<String>> {
    TEXT_RESULT.with(|c| c.borrow_mut().clear());
    show_form(owner, title, fields)?;
    Some(TEXT_RESULT.with(|c| c.borrow().clone()))
}

/// Shows the form and waits. See the module notes.
pub(crate) fn show_form(owner: HWND, title: &str, fields: &[FormField]) -> Option<Vec<i32>> {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    // (default, min, max, is a list) per field, for reading the answers.
    FIELDS.with(|c| {
        *c.borrow_mut() = fields
            .iter()
            .map(|f| match f {
                FormField::Number { default, min, max, .. } => (*default, *min, *max, false),
                FormField::Choice { options, default, .. } => (*default as i32, 0, options.len() as i32 - 1, true),
                FormField::Text { .. } => (0, 0, 0, false),
            })
            .collect()
    });
    TEXT_FIELDS.with(|c| *c.borrow_mut() = fields.iter().map(|f| matches!(f, FormField::Text { .. })).collect());
    LABELS.with(|c| {
        *c.borrow_mut() = fields
            .iter()
            .map(|f| match f {
                FormField::Number { label, .. } | FormField::Choice { label, .. } | FormField::Text { label, .. } => *label,
            })
            .collect()
    });
    let instance = framework::module_handle();
    register_class(instance);
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    let title_w = framework::to_wide(title);
    let height = 12 + 32 * fields.len() as i32 + 62;
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            400,
            height + 30,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    };
    let Ok(hwnd) = hwnd else { return None };
    create_controls(hwnd, instance, fields);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(owner, false);
        let mut msg = MSG::default();
        while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if (msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool())
                && IsDialogMessageW(hwnd, &msg).as_bool()
            {
                if DONE.with(|c| c.get()) {
                    break;
                }
                continue;
            }
            let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
            windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) {
                break;
            }
        }
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(owner, true);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(owner));
        let _ = DestroyWindow(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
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
        let _ = RegisterClassW(&wc); // already registered the second time: fine
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, fields: &[FormField]) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let combo_class = framework::to_wide("COMBOBOX");
    let button_class = framework::to_wide("BUTTON");
    let mut y = 12;
    for (i, field) in fields.iter().enumerate() {
        let id = FIRST_FIELD_ID + i as i32;
        match field {
            FormField::Number { label, default, .. } => {
                framework::control(hwnd, instance, &static_class, label, 0, 12, y + 2, 190, 18, 0);
                framework::control(hwnd, instance, &edit_class, &default.to_string(), framework::EDIT_STYLE, 206, y, 170, 22, id);
            }
            FormField::Text { label, default } => {
                framework::control(hwnd, instance, &static_class, label, 0, 12, y + 2, 190, 18, 0);
                framework::control(hwnd, instance, &edit_class, default, framework::EDIT_STYLE, 206, y, 170, 22, id);
            }
            FormField::Choice { label, options, default } => {
                framework::control(hwnd, instance, &static_class, label, 0, 12, y + 2, 190, 18, 0);
                let style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */ | 0x0020_0000 /* WS_VSCROLL */;
                let combo = framework::control(hwnd, instance, &combo_class, "", style, 206, y, 170, 200, id);
                for name in options {
                    let w = framework::to_wide(name);
                    unsafe {
                        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
                    }
                }
                unsafe {
                    let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(*default)), None);
                }
            }
        }
        y += 32;
    }
    framework::control(hwnd, instance, &button_class, "&OK", framework::DEFAULT_PUSHBUTTON_STYLE, 206, y + 8, 80, 24, OK_ID);
    framework::control(hwnd, instance, &button_class, "&Cancel", framework::PUSHBUTTON_STYLE, 296, y + 8, 80, 24, CANCEL_ID);
}

/// The label as it reads in a sentence: no accelerator mark, no colon.
fn plain_label(label: &str) -> String {
    label.replace('&', "").trim_end_matches(':').to_string()
}

/// Says what is wrong with a number box (not a number, or outside its range) and puts the focus there;
/// the form stays open. Before this, a wrong number was quietly replaced by the box's old value.
fn refuse_bad_number(hwnd: HWND) -> bool {
    let is_text = TEXT_FIELDS.with(|c| c.borrow().clone());
    let bad = FIELDS.with(|c| {
        c.borrow().iter().enumerate().find_map(|(i, &(_, min, max, list))| {
            if list || is_text.get(i).copied().unwrap_or(false) {
                return None;
            }
            let child = unsafe { GetDlgItem(Some(hwnd), FIRST_FIELD_ID + i as i32) }.ok()?;
            let ok = framework::get_control_text(child).trim().parse::<i32>().is_ok_and(|v| v >= min && v <= max);
            (!ok).then_some((i, min, max))
        })
    });
    let Some((i, min, max)) = bad else { return false };
    let label = LABELS.with(|c| c.borrow().get(i).map(|l| plain_label(l)).unwrap_or_default());
    let text = framework::to_wide(&format!("{label} must be a whole number from {min} to {max}."));
    let title = framework::to_wide("Check the number");
    framework::focus_control(hwnd, FIRST_FIELD_ID + i as i32);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            Some(hwnd),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
        );
    }
    framework::focus_control(hwnd, FIRST_FIELD_ID + i as i32);
    true
}

fn do_ok(hwnd: HWND) {
    if refuse_bad_number(hwnd) {
        return;
    }
    let is_text = TEXT_FIELDS.with(|c| c.borrow().clone());
    let mut texts: Vec<String> = Vec::new();
    let answers = FIELDS.with(|c| {
        c.borrow()
            .iter()
            .enumerate()
            .map(|(i, &(default, min, max, list))| {
                let id = FIRST_FIELD_ID + i as i32;
                let Ok(child) = (unsafe { GetDlgItem(Some(hwnd), id) }) else {
                    texts.push(default.to_string());
                    return default;
                };
                if is_text.get(i).copied().unwrap_or(false) {
                    texts.push(framework::get_control_text(child));
                    return 0;
                }
                let value = if list {
                    let at = unsafe { SendMessageW(child, CB_GETCURSEL, None, None).0 };
                    if at < 0 { default } else { at as i32 }
                } else {
                    framework::get_control_text(child).trim().parse::<i32>().ok().filter(|v| *v >= min && *v <= max).unwrap_or(default)
                };
                texts.push(value.to_string());
                value
            })
            .collect::<Vec<i32>>()
    });
    TEXT_RESULT.with(|c| *c.borrow_mut() = texts);
    RESULT.with(|c| *c.borrow_mut() = Some(answers));
    DONE.with(|c| c.set(true));
    unsafe {
        let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
    }
}

fn do_cancel(hwnd: HWND) {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(true));
    unsafe {
        let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => {
            do_cancel(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            do_cancel(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                OK_ID => do_ok(hwnd),
                CANCEL_ID => do_cancel(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
