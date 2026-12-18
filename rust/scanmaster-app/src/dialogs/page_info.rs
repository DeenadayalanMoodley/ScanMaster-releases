//! Scan > Page Information (Alt+Enter): what is known about the current page - which page it is, its scanned
//! picture, and every barcode and QR code on it, one note per code. The notes are plain text to read with the
//! arrow keys and copy; "Copy Contents" puts exactly what the selected code holds on the clipboard. Nothing a
//! code holds is opened or visited.
//!
//! `SCANMASTER_TEST_PAGE_INFO_PATH` (test hook) writes the notes to that file and returns without a dialog.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CW_USEDEFAULT, IDC_ARROW,
    LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use scanmaster_core::barcode::{self, Code};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPageInfoDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Page Information";

const ID_FACTS_LABEL: i32 = 7301;
const ID_FACTS: i32 = 7302;
const ID_CODES_LABEL: i32 = 7303;
const ID_CODES: i32 = 7304;
const ID_COPY_CONTENTS: i32 = 7305;
const ID_COPY_NOTE: i32 = 7306;
const ID_COPY_ALL: i32 = 7307;
const ID_CLOSE: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CODES: std::cell::RefCell<Vec<Code>> = const { std::cell::RefCell::new(Vec::new()) };
    static TEXT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// What is known about the current page: (the facts as lines, the codes found).
fn gather() -> Option<(Vec<String>, Vec<Code>)> {
    let (index, count) = crate::with_active_editor(|e| (crate::page_manager::current_page_index(e).max(0) as usize, crate::page_manager::page_count(e).max(1)))?;
    let mut facts = vec![format!("Page {} of {}.", index + 1, count)];
    let doc = crate::with_active_tab(|t| t.document.clone()).flatten();
    let picture = doc.and_then(|d| {
        let key = d.pages.get(index)?.image_path.clone()?;
        d.image_data.get(&key).cloned()
    });
    let Some(bytes) = picture else {
        facts.push("This page has no scanned picture, so no barcodes or QR codes were looked for.".to_string());
        return Some((facts, Vec::new()));
    };
    match image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()) {
        Some((w, h)) => facts.push(format!("Scanned picture: {w} by {h} pixels.")),
        None => facts.push("Scanned picture: size unknown.".to_string()),
    }
    let codes = crate::barcodes::codes_for(&bytes);
    if codes.is_empty() {
        facts.push("No barcodes or QR codes were found on this page.".to_string());
    } else {
        facts.push(if codes.len() == 1 { "1 barcode or QR code was found on this page. Nothing was opened.".to_string() } else { format!("{} barcodes and QR codes were found on this page. Nothing was opened.", codes.len()) });
    }
    Some((facts, (*codes).clone()))
}

pub(crate) fn show_page_info_dialog(owner: HWND) {
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    let Some((facts, codes)) = gather() else { return };
    let notes = barcode::notes(&codes);
    let mut text = facts.join("\n");
    for n in &notes {
        text.push_str("\n\n");
        text.push_str(n);
    }
    if let Ok(path) = std::env::var("SCANMASTER_TEST_PAGE_INFO_PATH") {
        let _ = std::fs::write(path, &text);
        return;
    }
    TEXT.with(|t| *t.borrow_mut() = text);
    CODES.with(|c| *c.borrow_mut() = codes);
    let hwnd = ensure_dialog();
    fill(hwnd, &facts, &notes);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_page_info_is_dialog_message(msg: &MSG) -> bool {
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
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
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
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                460,
                OWNER.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(page information) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let list_class = framework::to_wide("LISTBOX");
    let list_style = WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0020_0000 /* WS_VSCROLL */ | 0x0080_0000 /* WS_BORDER */;
    framework::control(hwnd, instance, &static_class, "&About this page:", 0, 12, 12, 600, 18, ID_FACTS_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, 12, 32, 604, 90, ID_FACTS);
    framework::control(hwnd, instance, &static_class, "&Barcodes and QR codes (one note each):", 0, 12, 132, 600, 18, ID_CODES_LABEL);
    framework::control(hwnd, instance, &list_class, "", list_style, 12, 152, 604, 210, ID_CODES);
    framework::control(hwnd, instance, &button_class, "Copy C&ontents", framework::PUSHBUTTON_STYLE, 12, 376, 130, 26, ID_COPY_CONTENTS);
    framework::control(hwnd, instance, &button_class, "Copy &Note", framework::PUSHBUTTON_STYLE, 150, 376, 110, 26, ID_COPY_NOTE);
    framework::control(hwnd, instance, &button_class, "Copy &Everything", framework::PUSHBUTTON_STYLE, 268, 376, 110, 26, ID_COPY_ALL);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 516, 376, 100, 26, ID_CLOSE);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn fill(hwnd: HWND, facts: &[String], notes: &[String]) {
    framework::set_control_text(item(hwnd, ID_FACTS), &facts.join("\r\n"));
    let list = item(hwnd, ID_CODES);
    unsafe {
        let _ = SendMessageW(list, LB_RESETCONTENT, None, None);
        for n in notes {
            let w = framework::to_wide(n);
            let _ = SendMessageW(list, LB_ADDSTRING, None, Some(LPARAM(w.as_ptr() as isize)));
        }
        if !notes.is_empty() {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
        }
    }
    framework::enable_disable(hwnd, &[ID_COPY_CONTENTS, ID_COPY_NOTE, ID_CODES], !notes.is_empty());
}

fn selected(hwnd: HWND) -> Option<usize> {
    let r = unsafe { SendMessageW(item(hwnd, ID_CODES), LB_GETCURSEL, None, None) }.0;
    (r >= 0).then_some(r as usize)
}

fn copy(hwnd: HWND, what: &str, text: &str) {
    super::about::copy_to_clipboard(hwnd, text);
    crate::announce_for_screen_reader(format!("Copied {what}."));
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
            match (wparam.0 & 0xFFFF) as i32 {
                ID_CLOSE => framework::hide_dialog(hwnd),
                ID_COPY_CONTENTS => {
                    if let Some(c) = selected(hwnd).and_then(|i| CODES.with(|c| c.borrow().get(i).cloned())) {
                        copy(hwnd, "what the code holds", &c.text);
                    }
                }
                ID_COPY_NOTE => {
                    let notes = CODES.with(|c| barcode::notes(&c.borrow()));
                    if let Some(n) = selected(hwnd).and_then(|i| notes.get(i).cloned()) {
                        copy(hwnd, "the note", &n);
                    }
                }
                ID_COPY_ALL => {
                    let all = TEXT.with(|t| t.borrow().clone());
                    copy(hwnd, "the page information", &all);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ids_are_all_different() {
        let mut ids = vec![ID_FACTS_LABEL, ID_FACTS, ID_CODES_LABEL, ID_CODES, ID_COPY_CONTENTS, ID_COPY_NOTE, ID_COPY_ALL, ID_CLOSE];
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }
}
