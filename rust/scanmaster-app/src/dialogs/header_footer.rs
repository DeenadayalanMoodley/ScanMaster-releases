//! Header and Footer dialog - real port of C#'s `HeaderFooterDialog`. Real
//! gap fixed: `Insert > Header and Footer` used to just show a message box
//! saying it "requires the page model... filed for Phase E." The page
//! model (`scanmaster_core::dom::Page::header`/`footer`) already existed;
//! what was actually missing was a real editor for it plus a real place
//! for the edited text to durably live across a save - see
//! `main.rs::merge_document_metadata` (a related real bug fixed alongside
//! this dialog: the side-channel `Document` this needs to read/write
//! through was being computed on every save and then silently discarded).
//!
//! Two tabs (Header/Footer), each a multi-line `EDIT` control plus
//! "Insert Page Number"/"Insert Date" buttons that insert literal
//! `{page}` / today's date at the caret - mirrors C#'s own
//! `HeaderBox.SelectedText = "{page}"` exactly (a placeholder token, not a
//! real live page-number field - same limitation as the C# original).

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHeaderFooterDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Header and Footer";

pub(crate) const HF_ID_HEADER_EDIT: i32 = 6701;
pub(crate) const HF_ID_HEADER_PAGENUM_BTN: i32 = 6702;
pub(crate) const HF_ID_HEADER_DATE_BTN: i32 = 6703;
pub(crate) const HF_ID_FOOTER_EDIT: i32 = 6704;
pub(crate) const HF_ID_FOOTER_PAGENUM_BTN: i32 = 6705;
pub(crate) const HF_ID_FOOTER_DATE_BTN: i32 = 6706;
pub(crate) const HF_ID_OK_BTN: i32 = 1;
pub(crate) const HF_ID_CANCEL_BTN: i32 = 2;

const EM_REPLACESEL: u32 = 0x00C2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static RESULT: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal-style blocking pump, matching this file's sibling dialogs
/// (`audio_export`/`zip_picker`/`insert_object`). Returns
/// `Some((header_text, footer_text))` on OK, `None` on Cancel/close.
pub(crate) fn show_header_footer_dialog(hwnd_owner: HWND, header_text: &str, footer_text: &str) -> Option<(String, String)> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    framework::set_control_text(get(hwnd, HF_ID_HEADER_EDIT), header_text);
    framework::set_control_text(get(hwnd, HF_ID_FOOTER_EDIT), footer_text);

    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, TranslateMessage, DispatchMessageW};
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let _ = EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        framework::hide_dialog(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 440, 400,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(header footer) failed")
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
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    // Real, severe bug found via a static audit of raw hex Win32
    // constants across the codebase: `0x2000` was labeled ES_WANTRETURN,
    // but real ES_WANTRETURN is 0x1000 - 0x2000 is actually ES_NUMBER,
    // which restricts the edit control to digit input only. This box
    // was silently rejecting any header/footer text that wasn't a
    // number. Also switched off `framework::EDIT_STYLE` (which carries
    // ES_AUTOHSCROLL, suppressing multiline word-wrap - the same bug
    // fixed elsewhere this session) to `framework::MULTILINE_STYLE`.
    let multiline_style = framework::MULTILINE_STYLE | 0x1000 /* ES_WANTRETURN */;

    framework::control(hwnd, instance, &static_class, "&Header text (appears at top of every page):", 0, 12, 12, 400, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", multiline_style, 12, 32, 400, 90, HF_ID_HEADER_EDIT);
    framework::control(hwnd, instance, &button_class, "Insert &Page Number", framework::PUSHBUTTON_STYLE, 12, 128, 150, 24, HF_ID_HEADER_PAGENUM_BTN);
    framework::control(hwnd, instance, &button_class, "Insert &Date", framework::PUSHBUTTON_STYLE, 168, 128, 100, 24, HF_ID_HEADER_DATE_BTN);

    framework::control(hwnd, instance, &static_class, "&Footer text (appears at bottom of every page):", 0, 12, 168, 400, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", multiline_style, 12, 188, 400, 90, HF_ID_FOOTER_EDIT);
    framework::control(hwnd, instance, &button_class, "Insert Page &Number", framework::PUSHBUTTON_STYLE, 12, 284, 150, 24, HF_ID_FOOTER_PAGENUM_BTN);
    framework::control(hwnd, instance, &button_class, "Insert D&ate", framework::PUSHBUTTON_STYLE, 168, 284, 100, 24, HF_ID_FOOTER_DATE_BTN);

    framework::control(hwnd, instance, &button_class, "&OK", framework::PUSHBUTTON_STYLE, 262, 328, 75, 26, HF_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "&Cancel", framework::PUSHBUTTON_STYLE, 344, 328, 75, 26, HF_ID_CANCEL_BTN);
}

fn get(hwnd: HWND, id: i32) -> HWND {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).expect("GetDlgItem(header footer)") }
}

/// Real `EM_REPLACESEL` insert-at-caret (replaces the current selection,
/// or inserts at the caret if nothing is selected) - matches C#'s
/// `TextBox.SelectedText = "..."` exactly, including that it clobbers any
/// active selection rather than appending.
fn insert_at_caret(edit: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        let wide = framework::to_wide(text);
        let _ = SendMessageW(edit, EM_REPLACESEL, Some(WPARAM(1)), Some(LPARAM(wide.as_ptr() as isize)));
    }
}

fn do_ok(hwnd: HWND) {
    let header = framework::get_control_text(get(hwnd, HF_ID_HEADER_EDIT));
    let footer = framework::get_control_text(get(hwnd, HF_ID_FOOTER_EDIT));
    RESULT.with(|c| *c.borrow_mut() = Some((header, footer)));
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                HF_ID_CANCEL_BTN => DONE.with(|c| c.set(true)),
                HF_ID_OK_BTN => do_ok(hwnd),
                HF_ID_HEADER_PAGENUM_BTN => insert_at_caret(get(hwnd, HF_ID_HEADER_EDIT), "{page}"),
                HF_ID_HEADER_DATE_BTN => insert_at_caret(get(hwnd, HF_ID_HEADER_EDIT), &chrono::Local::now().format("%m/%d/%Y").to_string()),
                HF_ID_FOOTER_PAGENUM_BTN => insert_at_caret(get(hwnd, HF_ID_FOOTER_EDIT), "{page}"),
                HF_ID_FOOTER_DATE_BTN => insert_at_caret(get(hwnd, HF_ID_FOOTER_EDIT), &chrono::Local::now().format("%m/%d/%Y").to_string()),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
