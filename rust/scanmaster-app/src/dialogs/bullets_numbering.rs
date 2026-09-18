//! Bullets and Numbering dialog (Tier 3 item 17 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/BulletsNumberingDialog.xaml` —
//! list type (None/Bullet/Numbered), bullet style (Disc/Circle/Square),
//! number style (Arabic/Lowercase/Uppercase).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterBulletsNumberingDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Bullets and Numbering";

pub(crate) const BN_ID_NONE: i32 = 4801;
pub(crate) const BN_ID_BULLET: i32 = 4802;
pub(crate) const BN_ID_ORDERED: i32 = 4803;
pub(crate) const BN_ID_DISC: i32 = 4811;
pub(crate) const BN_ID_CIRCLE: i32 = 4812;
pub(crate) const BN_ID_SQUARE: i32 = 4813;
pub(crate) const BN_ID_ARABIC: i32 = 4821;
pub(crate) const BN_ID_LC_LETTER: i32 = 4822;
pub(crate) const BN_ID_UC_LETTER: i32 = 4823;
pub(crate) const BN_ID_OK_BTN: i32 = 1;
pub(crate) const BN_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_bullets_numbering_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Default: None checked
    set_checked(hwnd, BN_ID_NONE, true);
    set_checked(hwnd, BN_ID_DISC, true);
    set_checked(hwnd, BN_ID_ARABIC, true);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_bullets_numbering_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_bn_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Real bug found via a live screenshot: `CreateWindowExW`'s
                // width/height are the OUTER window rect (title bar +
                // borders included), not the client area - this dialog's
                // content goes down to y=260 but a 260px-tall outer window
                // only leaves ~220px of client area, clipping the OK/Cancel
                // buttons and the bottom of the Number style group box
                // below the visible window. Most other dialogs have enough
                // slack in their own sizing to hide this same
                // (codebase-wide, not yet systemically fixed) mismatch;
                // this one was tightly fit enough to expose it. Widened by
                // ~50px to give the real title-bar/border overhead room.
                CW_USEDEFAULT, CW_USEDEFAULT, 340, 310,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(bullets) failed")
        };
        create_bn_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_bn_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(bn_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_bn_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let button_class = framework::to_wide("BUTTON");
    let radio_style = framework::RADIO_STYLE;

    // List type group
    framework::control(hwnd, instance, &button_class, "List type", framework::GROUPBOX_STYLE, 12, 10, 300, 100, 0);
    framework::control(hwnd, instance, &button_class, "_None (remove list)", radio_style, 24, 30, 200, 20, BN_ID_NONE);
    framework::control(hwnd, instance, &button_class, "_Bullet list", radio_style, 24, 54, 200, 20, BN_ID_BULLET);
    framework::control(hwnd, instance, &button_class, "Nu_mbered list", radio_style, 24, 78, 200, 20, BN_ID_ORDERED);

    // Bullet style group
    framework::control(hwnd, instance, &button_class, "Bullet style", framework::GROUPBOX_STYLE, 12, 120, 300, 50, 0);
    framework::control(hwnd, instance, &button_class, "\u{25CF} _Disc", radio_style, 24, 138, 80, 20, BN_ID_DISC);
    framework::control(hwnd, instance, &button_class, "\u{25CB} Ci_rcle", radio_style, 110, 138, 80, 20, BN_ID_CIRCLE);
    framework::control(hwnd, instance, &button_class, "\u{25A0} _Square", radio_style, 196, 138, 80, 20, BN_ID_SQUARE);

    // Number style group
    framework::control(hwnd, instance, &button_class, "Number style", framework::GROUPBOX_STYLE, 12, 178, 300, 50, 0);
    framework::control(hwnd, instance, &button_class, "_Arabic (1, 2, 3)", radio_style, 24, 196, 120, 20, BN_ID_ARABIC);
    framework::control(hwnd, instance, &button_class, "_Lowercase (a, b, c)", radio_style, 150, 196, 150, 20, BN_ID_LC_LETTER);
    framework::control(hwnd, instance, &button_class, "_Uppercase (A, B, C)", radio_style, 24, 216, 150, 20, BN_ID_UC_LETTER);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 160, 236, 70, 24, BN_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 238, 236, 70, 24, BN_ID_CLOSE_BTN);
}

unsafe extern "system" fn bn_wndproc(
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
                BN_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                BN_ID_OK_BTN => {
                    apply_list(hwnd);
                    framework::hide_dialog(hwnd);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_list(hwnd: HWND) {
    let Some(bridge) = crate::richedit_bridge_clone() else { return };

    // Real gap fixed here: both Bullet and Numbered lists used to apply
    // the SAME "Quote" named-style stand-in - no real TOM list formatting
    // at all, and no way to tell a bullet list from a numbered one once
    // applied. `RichEditBridge::set_selection_list_type` now applies a
    // genuine `ITextPara::SetListType` call - real, not a style-name hack.
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let backend = RichEditAdapter(bridge.clone());
    if is_checked_id(hwnd, BN_ID_NONE) {
        backend.set_list_type(0);
    } else if is_checked_id(hwnd, BN_ID_BULLET) {
        // Real, genuine TOM limitation (not a Rust-side gap): `ITextPara`
        // has one `tomListBullet` value, not a per-glyph choice - so the
        // Disc/Circle/Square radio group can't change which character
        // RichEdit draws. Applied uniformly regardless of that selection,
        // flagged here rather than silently ignored.
        backend.set_list_type(1);
    } else if is_checked_id(hwnd, BN_ID_ORDERED) {
        // Number STYLE, unlike bullet style, genuinely IS distinguishable
        // via QTextList (ListDecimal / ListLowerAlpha / ListUpperAlpha)
        // and via TOM's tomListNumberAsArabic/LCLetter/UCLetter. The
        // trait's list_type enum encodes them as 2/3/4.
        let list_type = if is_checked_id(hwnd, BN_ID_UC_LETTER) {
            4
        } else if is_checked_id(hwnd, BN_ID_LC_LETTER) {
            3
        } else {
            2
        };
        backend.set_list_type(list_type);
    }
}

fn is_checked_id(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::is_checked(child);
        }
    }
    false
}

fn set_checked(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            framework::set_checked(child, on);
        }
    }
}