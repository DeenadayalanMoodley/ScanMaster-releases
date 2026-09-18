//! Paragraph dialog (Tier 2 item 7 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/ParagraphDialog.xaml` — alignment
//! group (4 radio buttons), indent group (left/right/first-line in
//! twips), spacing group (before/after in twips, line spacing).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterParagraphDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Paragraph";

pub(crate) const PARA_ID_LEFT: i32 = 3701;
pub(crate) const PARA_ID_RIGHT: i32 = 3702;
pub(crate) const PARA_ID_FIRST: i32 = 3703;
pub(crate) const PARA_ID_BEFORE: i32 = 3704;
pub(crate) const PARA_ID_AFTER: i32 = 3705;
pub(crate) const PARA_ID_LINE: i32 = 3706;
pub(crate) const PARA_ID_ALIGN_LEFT: i32 = 3711;
pub(crate) const PARA_ID_ALIGN_CENTER: i32 = 3712;
pub(crate) const PARA_ID_ALIGN_RIGHT: i32 = 3713;
pub(crate) const PARA_ID_ALIGN_JUSTIFY: i32 = 3714;
pub(crate) const PARA_ID_OK_BTN: i32 = 1;
pub(crate) const PARA_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_paragraph_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_paragraph_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_paragraph_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 360, 380,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(paragraph) failed")
        };
        create_paragraph_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_paragraph_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(paragraph_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_paragraph_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Alignment group
    framework::control(hwnd, instance, &button_class, "Alignment", 0x0007 /* BS_GROUPBOX */, 12, 10, 336, 80, 0);
    framework::control(hwnd, instance, &button_class, "&Left", framework::RADIO_STYLE, 24, 30, 70, 20, PARA_ID_ALIGN_LEFT);
    framework::control(hwnd, instance, &button_class, "&Center", framework::RADIO_STYLE, 100, 30, 70, 20, PARA_ID_ALIGN_CENTER);
    framework::control(hwnd, instance, &button_class, "&Right", framework::RADIO_STYLE, 176, 30, 70, 20, PARA_ID_ALIGN_RIGHT);
    framework::control(hwnd, instance, &button_class, "&Justify", framework::RADIO_STYLE, 252, 30, 80, 20, PARA_ID_ALIGN_JUSTIFY);

    // Indent group
    framework::control(hwnd, instance, &button_class, "Indentation (twips)", 0x0007, 12, 100, 336, 100, 0);
    framework::control(hwnd, instance, &static_class, "&Left:", 0, 24, 122, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 90, 120, 80, 22, PARA_ID_LEFT);
    framework::control(hwnd, instance, &static_class, "&Right:", 0, 180, 122, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 246, 120, 80, 22, PARA_ID_RIGHT);
    framework::control(hwnd, instance, &static_class, "&First line:", 0, 24, 152, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 90, 150, 80, 22, PARA_ID_FIRST);

    // Spacing group
    framework::control(hwnd, instance, &button_class, "Spacing (twips)", 0x0007, 12, 210, 336, 100, 0);
    framework::control(hwnd, instance, &static_class, "&Before:", 0, 24, 232, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 90, 230, 80, 22, PARA_ID_BEFORE);
    framework::control(hwnd, instance, &static_class, "A&fter:", 0, 180, 232, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 246, 230, 80, 22, PARA_ID_AFTER);
    framework::control(hwnd, instance, &static_class, "&Line spacing:", 0, 24, 262, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 110, 260, 80, 22, PARA_ID_LINE);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 140, 326, 100, 24, PARA_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 248, 326, 100, 24, PARA_ID_CLOSE_BTN);
}

unsafe extern "system" fn paragraph_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                PARA_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                PARA_ID_OK_BTN => { apply_paragraph(); framework::hide_dialog(hwnd); }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_paragraph() {
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let Some(bridge) = crate::richedit_bridge_clone() else { return };
    let alignment = if framework::is_checked(get_dlg_item(PARA_ID_ALIGN_CENTER)) { "center" }
        else if framework::is_checked(get_dlg_item(PARA_ID_ALIGN_RIGHT)) { "right" }
        else if framework::is_checked(get_dlg_item(PARA_ID_ALIGN_JUSTIFY)) { "justify" }
        else { "left" };
    let backend = RichEditAdapter(bridge.clone());
    backend.set_alignment(alignment);

    // Left indent / space-before / space-after are RichEdit-TOM-specific
    // twip units; keep them on the bridge until EditorBackend gets
    // indent/spacing methods (also needs QTextBlockFormat mapping on
    // the Qt side).
    let left = parse_int(PARA_ID_LEFT);
    let _right = parse_int(PARA_ID_RIGHT);
    let before = parse_int(PARA_ID_BEFORE);
    let after = parse_int(PARA_ID_AFTER);
    if left != 0 { bridge.set_selection_left_indent(left); }
    if before != 0 { bridge.set_selection_space_before(before); }
    if after != 0 { bridge.set_selection_space_after(after); }
}

fn get_dlg_item(id: i32) -> HWND {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
                GetDlgItem(Some(hwnd), id).unwrap_or(HWND(std::ptr::null_mut()))
            }
        }).unwrap_or(HWND(std::ptr::null_mut()))
    })
}

fn parse_int(id: i32) -> i32 {
    let text = framework::get_control_text(get_dlg_item(id));
    text.trim().parse().unwrap_or(0)
}