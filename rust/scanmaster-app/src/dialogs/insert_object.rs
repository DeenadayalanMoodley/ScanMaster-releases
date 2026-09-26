//! Insert Object dialog - real port of C#'s `InsertObjectDialog`. Real gap
//! fixed: `Insert > Object` used to just insert a hardcoded `"[Object]"`
//! text placeholder with no real dialog at all. This offers the same two
//! real paths C#'s dialog does: browse to a real file (image files get
//! genuinely embedded via `RichEditBridge::insert_image_at_caret`, other
//! files get their text content inserted), or pick one of 4 special
//! elements (horizontal rule, date/time, page number, file name) - matching
//! `MainWindow.ShowInsertObject`'s own `switch (dlg.InsertType)` exactly,
//! including its own documented "hr" approximation (a plain-text Unicode
//! box-drawing rule, not a real bordered paragraph, since TOM's paragraph
//! border API has never been verified in this port either).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterInsertObjectDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Insert Object";

pub(crate) const IO_ID_FILE_EDIT: i32 = 6601;
pub(crate) const IO_ID_BROWSE_BTN: i32 = 6602;
pub(crate) const IO_ID_LINK_CHECK: i32 = 6603;
pub(crate) const IO_ID_SPECIAL_LIST: i32 = 6604;
pub(crate) const IO_ID_STATUS: i32 = 6605;
pub(crate) const IO_ID_INSERT_BTN: i32 = 1;
pub(crate) const IO_ID_CANCEL_BTN: i32 = 2;

const LBN_DBLCLK: u16 = 2;

/// Mirrors C#'s special-insert `ListBoxItem.Tag` values exactly -
/// `main.rs`'s `switch (dlg.InsertType)` equivalent matches on these same
/// strings.
const SPECIALS: &[(&str, &str)] = &[
    ("hr", "Horizontal Rule"),
    ("datetime", "Date and Time"),
    ("pagenum", "Page Number"),
    ("filename", "File Name"),
];

pub(crate) enum InsertObjectChoice {
    File { path: std::path::PathBuf, link: bool },
    Special(String),
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static RESULT: std::cell::RefCell<Option<InsertObjectChoice>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal-style blocking pump, matching `audio_export`/`zip_picker`'s
/// established pattern - the caller needs the choice back synchronously
/// before deciding what to insert.
pub(crate) fn show_insert_object_dialog(hwnd_owner: HWND) -> Option<InsertObjectChoice> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    framework::set_control_text(get(hwnd, IO_ID_FILE_EDIT), "");
    framework::set_control_text(get(hwnd, IO_ID_STATUS), "");
    framework::set_checked(get(hwnd, IO_ID_LINK_CHECK), false);
    populate_specials(hwnd);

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
                CW_USEDEFAULT, CW_USEDEFAULT, 420, 360,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(insert object) failed")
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
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&File to insert:", 0, 12, 12, 380, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 32, 300, 22, IO_ID_FILE_EDIT);
    framework::control(hwnd, instance, &button_class, "&Browse...", framework::PUSHBUTTON_STYLE, 316, 31, 84, 24, IO_ID_BROWSE_BTN);

    framework::control(hwnd, instance, &button_class, "&Link to file (don't embed)", framework::CHECKBOX_STYLE, 12, 62, 380, 20, IO_ID_LINK_CHECK);

    framework::control(hwnd, instance, &static_class, "Or insert a &special element:", 0, 12, 96, 380, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | windows::Win32::UI::WindowsAndMessaging::WS_VSCROLL.0
            | 0x0001, /* LBS_NOTIFY */
        12, 116, 380, 120, IO_ID_SPECIAL_LIST);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 244, 380, 18, IO_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 222, 280, 84, 26, IO_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 314, 280, 84, 26, IO_ID_CANCEL_BTN);
}

fn populate_specials(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        let list = get(hwnd, IO_ID_SPECIAL_LIST);
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (_, label) in SPECIALS {
            let wide = framework::to_wide(label);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn get(hwnd: HWND, id: i32) -> HWND {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).expect("GetDlgItem(insert object)") }
}

fn do_browse(hwnd: HWND) {
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter = framework::to_wide(
        "Images (*.png;*.jpg;*.jpeg;*.bmp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0Text Files (*.txt;*.md;*.html)\0*.txt;*.md;*.html\0All Files (*.*)\0*.*\0\0",
    );
    let title = framework::to_wide("Select File to Insert");
    let mut file_buf = [0u16; 260];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let path = String::from_utf16_lossy(&file_buf[..len]);
            framework::set_control_text(get(hwnd, IO_ID_FILE_EDIT), &path);
        }
    }
}

fn do_insert(hwnd: HWND) {
    let path_text = framework::get_control_text(get(hwnd, IO_ID_FILE_EDIT));
    let path_text = path_text.trim();
    if !path_text.is_empty() {
        let path = std::path::PathBuf::from(path_text);
        if !path.exists() {
            framework::set_control_text(get(hwnd, IO_ID_STATUS), "File not found.");
            return;
        }
        let link = framework::is_checked(get(hwnd, IO_ID_LINK_CHECK));
        RESULT.with(|c| *c.borrow_mut() = Some(InsertObjectChoice::File { path, link }));
        DONE.with(|c| c.set(true));
        return;
    }

    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_GETCURSEL};
        SendMessageW(get(hwnd, IO_ID_SPECIAL_LIST), LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0
    };
    if idx >= 0 {
        if let Some((tag, _)) = SPECIALS.get(idx as usize) {
            RESULT.with(|c| *c.borrow_mut() = Some(InsertObjectChoice::Special(tag.to_string())));
            DONE.with(|c| c.set(true));
            return;
        }
    }

    framework::set_control_text(get(hwnd, IO_ID_STATUS), "Select a file or a special element to insert.");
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
                IO_ID_CANCEL_BTN => DONE.with(|c| c.set(true)),
                IO_ID_INSERT_BTN => do_insert(hwnd),
                IO_ID_BROWSE_BTN => do_browse(hwnd),
                IO_ID_SPECIAL_LIST if notify == LBN_DBLCLK => do_insert(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
