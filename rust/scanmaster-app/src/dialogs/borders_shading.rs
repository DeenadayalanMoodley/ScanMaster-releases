//! Borders and Shading dialog (Tier 3 item 18 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/BordersShadingDialog.xaml` —
//! border style/width/colour combos, side checkboxes, shading fill
//! combo. Uses a TabControl with Borders and Shading tabs.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterBordersShadingDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Borders and Shading";

pub(crate) const BS_ID_STYLE_COMBO: i32 = 4901;
pub(crate) const BS_ID_WIDTH_COMBO: i32 = 4902;
pub(crate) const BS_ID_COLOUR_COMBO: i32 = 4903;
pub(crate) const BS_ID_TOP: i32 = 4911;
pub(crate) const BS_ID_BOTTOM: i32 = 4912;
pub(crate) const BS_ID_LEFT: i32 = 4913;
pub(crate) const BS_ID_RIGHT: i32 = 4914;
pub(crate) const BS_ID_SHADING_COMBO: i32 = 4921;
pub(crate) const BS_ID_OK_BTN: i32 = 1;
pub(crate) const BS_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_borders_shading_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Default: all sides checked
    set_checked(hwnd, BS_ID_TOP, true);
    set_checked(hwnd, BS_ID_BOTTOM, true);
    set_checked(hwnd, BS_ID_LEFT, true);
    set_checked(hwnd, BS_ID_RIGHT, true);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_borders_shading_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_bs_class(instance);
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
            ).expect("CreateWindowExW(borders) failed")
        };
        create_bs_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_bs_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(bs_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_bs_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Border style
    // Real bug found via a live screenshot: all three labels below were
    // 80px, too narrow for "Border _style:"/"_width:"/"_colour:" - each
    // rendered as just "Border", making the three combos indistinguishable.
    framework::control(hwnd, instance, &static_class, "Border _style:", 0, 12, 10, 120, 18, 0);
    let style_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        12, 30, 200, 200, BS_ID_STYLE_COMBO);
    populate_combo(style_combo, &["None", "Box", "Shadow"]);
    select_combo(style_combo, 0);

    // Border width
    framework::control(hwnd, instance, &static_class, "Border _width:", 0, 12, 60, 120, 18, 0);
    let width_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003,
        12, 80, 200, 200, BS_ID_WIDTH_COMBO);
    populate_combo(width_combo, &["0.5 pt", "1 pt", "1.5 pt", "2 pt", "3 pt"]);
    select_combo(width_combo, 0);

    // Border colour
    framework::control(hwnd, instance, &static_class, "Border _colour:", 0, 12, 110, 120, 18, 0);
    let colour_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003,
        12, 130, 200, 200, BS_ID_COLOUR_COMBO);
    populate_combo(colour_combo, &["Black", "Dark Grey", "Grey", "Red", "Blue"]);
    select_combo(colour_combo, 0);

    // Side checkboxes
    framework::control(hwnd, instance, &button_class, "&Top", framework::CHECKBOX_STYLE, 240, 30, 80, 20, BS_ID_TOP);
    framework::control(hwnd, instance, &button_class, "&Bottom", framework::CHECKBOX_STYLE, 240, 54, 80, 20, BS_ID_BOTTOM);
    framework::control(hwnd, instance, &button_class, "&Left", framework::CHECKBOX_STYLE, 240, 78, 80, 20, BS_ID_LEFT);
    framework::control(hwnd, instance, &button_class, "&Right", framework::CHECKBOX_STYLE, 240, 102, 80, 20, BS_ID_RIGHT);

    // Shading
    framework::control(hwnd, instance, &static_class, "_Fill colour:", 0, 12, 170, 80, 18, 0);
    let shading_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003,
        12, 190, 200, 200, BS_ID_SHADING_COMBO);
    populate_combo(shading_combo, &["No Fill", "Light Yellow", "Light Blue", "Light Green", "Light Grey", "Light Red"]);
    select_combo(shading_combo, 0);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 260, 340, 75, 24, BS_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 345, 340, 75, 24, BS_ID_CLOSE_BTN);
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn get_shading_selection(hwnd: HWND) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), BS_ID_SHADING_COMBO) {
            return SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        }
    }
    0
}

fn select_combo(combo: HWND, index: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_SETCURSEL};
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(index)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

unsafe extern "system" fn bs_wndproc(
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
                BS_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                BS_ID_OK_BTN => {
                    // Real gap fixed here: the shading combo's selection was
                    // captured but never actually applied - borders stay
                    // permanently unsupported by design (TOM has no real
                    // paragraph-border API, matching the C# app's own
                    // confirmed finding), but shading has always had a real
                    // path via `set_selection_highlight_color` and just
                    // wasn't wired to this dialog's OK button.
                    if let Some(bridge) = crate::richedit_bridge_clone() {
                        use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
                        let rgb = match get_shading_selection(hwnd) {
                            0 => None,                    // No Fill
                            1 => Some(0xFF_FF_E0),         // Light Yellow
                            2 => Some(0xAD_D8_E6),         // Light Blue
                            3 => Some(0x90_EE_90),         // Light Green
                            4 => Some(0xD3_D3_D3),         // Light Grey
                            5 => Some(0xFF_C0_CB),         // Light Red (pink-ish, matches C#'s own light-red swatch)
                            _ => None,
                        };
                        RichEditAdapter(bridge).set_highlight_color(rgb);
                    }
                    framework::hide_dialog(hwnd);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn set_checked(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            framework::set_checked(child, on);
        }
    }
}