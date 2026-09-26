//! ZIP file picker - real port of C#'s `ZipPickerDialog`. Real gap fixed:
//! opening a `.zip` in this Rust port previously wasn't offered in the
//! file-open filter at all, and any `.zip` a user picked anyway via "All
//! Files" fell through `file_format_for`'s default arm and was mis-parsed
//! as `.smdx`, producing a nonsense-or-crash import. `ZipImporter` in the
//! C# app treats self-describing container formats (EPUB/SMDX, detected by
//! a marker entry) transparently, and otherwise shows this picker over the
//! archive's importable entries - ported the same way in
//! `main.rs::open_zip_path`.
//!
//! SMF (`metadata.xml` marker) is intentionally not handled as
//! self-describing here - this Rust port has no SMF importer at all yet
//! (a separate, pre-existing gap), so an SMF zip falls through to the
//! picker like any other archive and its `.smf`-extension entries (if any)
//! would fail to import same as opening a bare `.smf` file would today.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterZipPickerDialogClass";

pub(crate) const ZP_ID_DESC_LABEL: i32 = 6501;
pub(crate) const ZP_ID_LIST: i32 = 6502;
pub(crate) const ZP_ID_OK_BTN: i32 = 1;
pub(crate) const ZP_ID_CLOSE_BTN: i32 = 2;

const LBN_DBLCLK: u16 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static ENTRIES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static RESULT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal-style: shows the dialog and pumps messages until Open/Cancel,
/// matching `audio_export`'s established blocking pattern - the caller
/// needs the chosen entry name back synchronously before it can extract
/// and import it. Returns `None` on Cancel/close/Escape.
pub(crate) fn show_zip_picker_dialog(hwnd_owner: HWND, zip_path: &std::path::Path, entries: &[String]) -> Option<String> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    let zip_name = zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("archive.zip");
    let title = format!("Open from ZIP — {zip_name}");
    let title_w = framework::to_wide(&title);
    unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(title_w.as_ptr())); }
    set_text(hwnd, ZP_ID_DESC_LABEL, &format!("Select a file to open from '{zip_name}':"));

    ENTRIES.with(|c| *c.borrow_mut() = entries.to_vec());
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    populate_list(hwnd, entries);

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
        let title_w = framework::to_wide("Open from ZIP");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 420, 340,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(zip picker) failed")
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
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "Select a file to open:", 0, 12, 10, 380, 18, ZP_ID_DESC_LABEL);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | windows::Win32::UI::WindowsAndMessaging::WS_VSCROLL.0
            | 0x0001, /* LBS_NOTIFY - needed for LBN_DBLCLK */
        12, 32, 380, 250, ZP_ID_LIST);

    framework::control(hwnd, instance, &button_class, "&Open", framework::PUSHBUTTON_STYLE, 222, 292, 80, 26, ZP_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 312, 292, 80, 26, ZP_ID_CLOSE_BTN);
}

fn populate_list(hwnd: HWND, entries: &[String]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(list) = GetDlgItem(Some(hwnd), ZP_ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for entry in entries {
                let icon = icon_for(entry);
                let label = format!("{icon} {entry}");
                let wide = framework::to_wide(&label);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !entries.is_empty() {
                let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
}

/// Mirrors C#'s `ZipPickerDialog.ExtIcons` - purely cosmetic, matched
/// extension-for-extension so the list looks the same in both apps.
fn icon_for(entry: &str) -> &'static str {
    let ext = std::path::Path::new(entry)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "\u{1F4D5}",
        "epub" => "\u{1F4D7}",
        "html" | "htm" => "\u{1F310}",
        "md" => "\u{1F4DD}",
        "smdx" | "smf" => "\u{1F4C1}",
        "chm" => "\u{1F4DA}",
        _ => "\u{1F4C4}",
    }
}

fn do_ok(hwnd: HWND) {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), ZP_ID_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return; }
        sel as usize
    };
    let entry = ENTRIES.with(|c| c.borrow().get(idx).cloned());
    if let Some(entry) = entry {
        RESULT.with(|c| *c.borrow_mut() = Some(entry));
        DONE.with(|c| c.set(true));
    }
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
            let notify = (wparam.0 >> 16) as u16;
            match id {
                ZP_ID_CLOSE_BTN => DONE.with(|c| c.set(true)),
                ZP_ID_OK_BTN => do_ok(hwnd),
                ZP_ID_LIST if notify == LBN_DBLCLK => do_ok(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
