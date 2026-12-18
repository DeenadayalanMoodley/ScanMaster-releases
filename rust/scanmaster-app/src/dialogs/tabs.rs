//! Tabs dialog (Tier 3 item 16 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/TabsDialog.xaml` — tab stop position
//! input, alignment radio buttons, current tab stops list, Set/Clear/
//! Clear All buttons, OK/Cancel.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterTabsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Tabs";

pub(crate) const TAB_ID_POS_BOX: i32 = 4701;
pub(crate) const TAB_ID_SET_BTN: i32 = 4702;
pub(crate) const TAB_ID_CLEAR_BTN: i32 = 4703;
pub(crate) const TAB_ID_ALIGN_LEFT: i32 = 4711;
pub(crate) const TAB_ID_ALIGN_CENTER: i32 = 4712;
pub(crate) const TAB_ID_ALIGN_RIGHT: i32 = 4713;
pub(crate) const TAB_ID_ALIGN_DECIMAL: i32 = 4714;
pub(crate) const TAB_ID_STOP_LIST: i32 = 4715;
pub(crate) const TAB_ID_CLEAR_ALL_BTN: i32 = 4716;
pub(crate) const TAB_ID_OK_BTN: i32 = 1;
pub(crate) const TAB_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static STOPS: std::cell::RefCell<Vec<(f64, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_tabs_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    refresh_list(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_tabs_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_tabs_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 400, 420,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(tabs) failed")
        };
        create_tabs_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_tabs_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(tabs_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_tabs_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    // Tab stop position
    framework::control(hwnd, instance, &static_class, "Tab stop &position (inches):", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 30, 240, 22, TAB_ID_POS_BOX);
    framework::control(hwnd, instance, &button_class, "&Set", framework::PUSHBUTTON_STYLE, 260, 30, 60, 22, TAB_ID_SET_BTN);
    framework::control(hwnd, instance, &button_class, "Cl&ear", framework::PUSHBUTTON_STYLE, 326, 30, 60, 22, TAB_ID_CLEAR_BTN);

    // Alignment group
    framework::control(hwnd, instance, &button_class, "Alignment", framework::GROUPBOX_STYLE, 12, 60, 374, 50, 0);
    framework::control(hwnd, instance, &button_class, "&Left", framework::RADIO_STYLE, 24, 78, 70, 20, TAB_ID_ALIGN_LEFT);
    framework::control(hwnd, instance, &button_class, "&Center", framework::RADIO_STYLE, 100, 78, 70, 20, TAB_ID_ALIGN_CENTER);
    framework::control(hwnd, instance, &button_class, "&Right", framework::RADIO_STYLE, 176, 78, 70, 20, TAB_ID_ALIGN_RIGHT);
    framework::control(hwnd, instance, &button_class, "&Decimal", framework::RADIO_STYLE, 252, 78, 80, 20, TAB_ID_ALIGN_DECIMAL);
    // Default: Left checked
    set_checked(hwnd, TAB_ID_ALIGN_LEFT, true);

    // Current tab stops
    // The group box has no name a screen reader can give the list (it is named by the label just before it).
    framework::control(hwnd, instance, &button_class, "", framework::GROUPBOX_STYLE, 12, 120, 374, 200, 0);
    framework::control(hwnd, instance, &framework::to_wide("STATIC"), "Current tab stops:", 0, 20, 136, 358, 16, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        20, 154, 358, 156, TAB_ID_STOP_LIST);

    // Clear All
    framework::control(hwnd, instance, &button_class, "Clear &All", framework::PUSHBUTTON_STYLE, 12, 330, 80, 24, TAB_ID_CLEAR_ALL_BTN);

    // OK + Cancel
    // "Cancel" was clipped against the window's right edge at 50px -
    // found via a live screenshot. Widened and repositioned to fit within
    // the dialog's real client width (the "Alignment"/"Current tab stops"
    // group boxes above end at x=386, the real usable boundary).
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 226, 330, 60, 24, TAB_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 296, 330, 80, 24, TAB_ID_CLOSE_BTN);
}

fn refresh_list(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), TAB_ID_STOP_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            let stops = STOPS.with(|c| c.borrow().clone());
            let mut sorted: Vec<_> = stops.into_iter().collect();
            sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            for (pos, align) in &sorted {
                let display = format!("{pos:.2}\"  {align}");
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

fn selected_alignment(hwnd: HWND) -> String {
    if is_checked_id(hwnd, TAB_ID_ALIGN_CENTER) { "Center".to_string() }
    else if is_checked_id(hwnd, TAB_ID_ALIGN_RIGHT) { "Right".to_string() }
    else if is_checked_id(hwnd, TAB_ID_ALIGN_DECIMAL) { "Decimal".to_string() }
    else { "Left".to_string() }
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

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
}

unsafe extern "system" fn tabs_wndproc(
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
                TAB_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                TAB_ID_OK_BTN => { apply_tabs(); framework::hide_dialog(hwnd); }
                TAB_ID_SET_BTN => {
                    let text = get_text(hwnd, TAB_ID_POS_BOX);
                    if let Ok(pos) = text.trim().parse::<f64>() {
                        if pos > 0.0 && pos <= 20.0 {
                            let align = selected_alignment(hwnd);
                            STOPS.with(|c| {
                                let mut stops = c.borrow_mut();
                                stops.retain(|(p, _)| (p - pos).abs() >= 0.01);
                                stops.push((pos, align));
                            });
                            refresh_list(hwnd);
                            set_text(hwnd, TAB_ID_POS_BOX, "");
                        }
                    }
                }
                TAB_ID_CLEAR_BTN => {
                    // Remove selected item
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
                        if let Ok(list) = GetDlgItem(Some(hwnd), TAB_ID_STOP_LIST) {
                            let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                            if sel >= 0 {
                                STOPS.with(|c| {
                                    let mut stops = c.borrow_mut();
                                    let mut sorted: Vec<_> = stops.iter().cloned().collect();
                                    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                                    if (sel as usize) < sorted.len() {
                                        let target = sorted[sel as usize].0;
                                        stops.retain(|(p, _)| (p - target).abs() >= 0.01);
                                    }
                                });
                                refresh_list(hwnd);
                            }
                        }
                    }
                }
                TAB_ID_CLEAR_ALL_BTN => {
                    STOPS.with(|c| c.borrow_mut().clear());
                    refresh_list(hwnd);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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

fn apply_tabs() {
    // Real TOM `ITextPara::TabCount`/`TabStops` (a COM array-typed
    // property) is higher-risk to call correctly via `dynamic`/late-bound
    // interop than a plain scalar setter - the C# version's own comment
    // already accepted the same tradeoff: approximate a tab stop as the
    // paragraph's left indent, applying only the FIRST (smallest) stop.
    // Not a fidelity regression versus C#, matching its documented scope.
    let stops = STOPS.with(|c| c.borrow().clone());
    let first_inches = stops
        .iter()
        .map(|(pos, _)| *pos)
        .fold(None, |acc: Option<f64>, p| Some(acc.map_or(p, |a| a.min(p))));
    // 1 inch = 1440 twips.
    let twips = first_inches.map(|inches| (inches * 1440.0).round() as i32).unwrap_or(0);
    crate::with_active_editor(|editor| editor.set_left_indent_twips(twips));
}