//! Plugin Manager dialog (Tier 2 item 13 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Lists addons from `addon_manager.rs`. Mirrors `PluginManagerDialog.xaml`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPluginManagerDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Plugin Manager";
pub(crate) const PM_ID_ADDON_LIST: i32 = 4101;
pub(crate) const PM_ID_DETAIL: i32 = 4102;
pub(crate) const PM_ID_INSTALL_BTN: i32 = 4103;
pub(crate) const PM_ID_REMOVE_BTN: i32 = 4104;
pub(crate) const PM_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_plugin_manager_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_addons(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_plugin_manager_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_plugin_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 620, 460,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(plugin manager) failed")
        };
        create_plugin_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_plugin_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(plugin_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_plugin_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class,
        "Manage speech engine and voice addons. Select an addon to see details.",
        0, 12, 10, 596, 30, 0);

    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 44, 596, 280, PM_ID_ADDON_LIST);

    framework::control(hwnd, instance, &button_class, "Description", 0x0007 /* BS_GROUPBOX */, 12, 330, 596, 60, 0);
    framework::control(hwnd, instance, &static_class, "", 0, 20, 350, 580, 36, PM_ID_DETAIL);

    framework::control(hwnd, instance, &button_class, "&Install", framework::PUSHBUTTON_STYLE, 12, 400, 100, 24, PM_ID_INSTALL_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 120, 400, 100, 24, PM_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 508, 400, 100, 24, PM_ID_CLOSE_BTN);
}

unsafe extern "system" fn plugin_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                PM_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                PM_ID_INSTALL_BTN => do_install(hwnd),
                PM_ID_REMOVE_BTN => do_remove(hwnd),
                PM_ID_ADDON_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    update_detail(hwnd);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Populate the addon list from `scanmaster_core::addon_catalog::all()`.
fn populate_addons(hwnd: HWND) {
    let catalog = scanmaster_core::addon_catalog::all();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), PM_ID_ADDON_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            for addon in &catalog {
                let app_base = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                let status = crate::addon_manager::get_status(&app_base, addon);
                let status_str = match status {
                    scanmaster_core::addon_models::AddonStatus::Installed => " [Installed]",
                    scanmaster_core::addon_models::AddonStatus::Available => " [Available]",
                    scanmaster_core::addon_models::AddonStatus::Downloading => " [Downloading]",
                    scanmaster_core::addon_models::AddonStatus::Error => " [Error]",
                    scanmaster_core::addon_models::AddonStatus::NotAvailable => " [N/A]",
                };
                let display = format!("{}{}", addon.display_name, status_str);
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

/// Update the detail panel with the selected addon's description.
fn update_detail(hwnd: HWND) {
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = scanmaster_core::addon_catalog::all();
    if let Some(addon) = catalog.get(sel as usize) {
        let detail = format!("{}\n{}\nSize: {:.1} MB", addon.description, addon.id, addon.estimated_bytes as f64 / 1_048_576.0);
        set_text(hwnd, PM_ID_DETAIL, &detail);
    }
}

/// Install the selected addon (synchronous download — blocks UI thread).
fn do_install(hwnd: HWND) {
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = scanmaster_core::addon_catalog::all();
    let Some(addon) = catalog.get(sel as usize) else { return };

    let app_base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let user_agent = "ScanMaster-Rust";

    set_text(hwnd, PM_ID_DETAIL, &format!("Installing {}...", addon.display_name));
    let result = crate::addon_manager::install(&app_base, addon, user_agent, |_| {});
    match result {
        Ok(()) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("{} installed successfully.", addon.display_name));
            populate_addons(hwnd);
        }
        Err(e) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("Install failed: {e}"));
        }
    }
}

/// Remove the selected addon.
fn do_remove(hwnd: HWND) {
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = scanmaster_core::addon_catalog::all();
    let Some(addon) = catalog.get(sel as usize) else { return };

    let app_base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let result = crate::addon_manager::remove(&app_base, addon);
    match result {
        Ok(()) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("{} removed.", addon.display_name));
            populate_addons(hwnd);
        }
        Err(e) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("Remove failed: {e}"));
        }
    }
}

fn get_list_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        }
    }
    -1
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