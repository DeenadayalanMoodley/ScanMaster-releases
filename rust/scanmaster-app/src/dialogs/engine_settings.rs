//! The settings of an engine program (Plugin Manager > Engine settings): built from what the program says it
//! offers (`engine_host::options`), a check box or a drop-down per setting, so a new engine needs no new dialog.
//! OK saves the changes and sends them to the program; they apply from the next thing spoken.

use std::cell::{Cell, RefCell};

use scanmaster_core::engine_options::{EngineOption, OptionKind};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_BTNFACE};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetDlgItem, GetMessageW, IsChild, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW,
    ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VSCROLL,
};

use super::framework;

const CLASS_NAME: &str = "ScanMasterEngineSettingsDialogClass";
const ID_FIRST: i32 = 6900;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

thread_local! {
    static DONE: Cell<bool> = const { Cell::new(false) };
    static ACCEPTED: Cell<bool> = const { Cell::new(false) };
    static CHOSEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static SHOWN: RefCell<Vec<(EngineOption, String)>> = const { RefCell::new(Vec::new()) };
}

fn register(instance: windows::Win32::Foundation::HINSTANCE) {
    let class = framework::to_wide(CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

/// What the controls say now, one value per shown option.
fn read_values(hwnd: HWND) -> Vec<String> {
    SHOWN.with(|s| {
        s.borrow()
            .iter()
            .enumerate()
            .map(|(i, (option, current))| {
                let Ok(control) = (unsafe { GetDlgItem(Some(hwnd), ID_FIRST + i as i32) }) else { return current.clone() };
                match &option.kind {
                    OptionKind::Check => if framework::is_checked(control) { "1" } else { "0" }.to_string(),
                    OptionKind::Choice(list) => {
                        let selected = unsafe { SendMessageW(control, 0x0147 /* CB_GETCURSEL */, None, None) }.0;
                        usize::try_from(selected).ok().and_then(|i| list.get(i)).map_or_else(|| current.clone(), |(v, _)| v.clone())
                    }
                    OptionKind::Capability => current.clone(),
                }
            })
            .collect()
    })
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            DONE.with(|c| c.set(true));
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_OK => {
                    let values = read_values(hwnd);
                    CHOSEN.with(|c| *c.borrow_mut() = values);
                    ACCEPTED.with(|c| c.set(true));
                    DONE.with(|c| c.set(true));
                }
                // Escape arrives here too.
                ID_CANCEL => DONE.with(|c| c.set(true)),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Shows the dialog (modal) for `options`. Returns the `(id, value)` pairs that were changed, or `None` when
/// cancelled.
fn show(owner: HWND, title: &str, options: Vec<(EngineOption, String)>) -> Option<Vec<(String, String)>> {
    let instance = framework::module_handle();
    register(instance);
    let rows: i32 = options.iter().map(|(o, _)| if matches!(o.kind, OptionKind::Check) { 34 } else { 54 }).sum();
    let height = rows + 110;
    let class = framework::to_wide(CLASS_NAME);
    let title_wide = framework::to_wide(title);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            560,
            height,
            Some(owner),
            None,
            Some(instance),
            None,
        )
        .ok()?
    };
    let button = framework::to_wide("BUTTON");
    let label = framework::to_wide("STATIC");
    let combo = framework::to_wide("COMBOBOX");
    let mut y = 12;
    for (i, (option, value)) in options.iter().enumerate() {
        let id = ID_FIRST + i as i32;
        match &option.kind {
            OptionKind::Check => {
                let control = framework::control(hwnd, instance, &button, &option.label, framework::CHECKBOX_STYLE, 16, y, 510, 22, id);
                framework::set_checked(control, value == "1");
                y += 34;
            }
            OptionKind::Choice(list) => {
                framework::control(hwnd, instance, &label, &format!("{}:", option.label), 0, 16, y, 510, 18, -1);
                let control = framework::control(hwnd, instance, &combo, "", WS_TABSTOP.0 | WS_VSCROLL.0 | 0x0003 /* CBS_DROPDOWNLIST */, 16, y + 20, 360, 200, id);
                for (_, text) in list {
                    let wide = framework::to_wide(text);
                    unsafe { SendMessageW(control, 0x0143 /* CB_ADDSTRING */, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize))) };
                }
                if let Some(index) = list.iter().position(|(v, _)| v == value) {
                    unsafe { SendMessageW(control, 0x014E /* CB_SETCURSEL */, Some(WPARAM(index)), None) };
                }
                y += 54;
            }
            OptionKind::Capability => {}
        }
    }
    framework::control(hwnd, instance, &button, "OK", framework::PUSHBUTTON_STYLE | 0x0001 /* BS_DEFPUSHBUTTON */, 320, y + 10, 100, 26, ID_OK);
    framework::control(hwnd, instance, &button, "Cancel", framework::PUSHBUTTON_STYLE, 430, y + 10, 100, 26, ID_CANCEL);
    let originals: Vec<String> = options.iter().map(|(_, v)| v.clone()).collect();
    let ids: Vec<String> = options.iter().map(|(o, _)| o.id.clone()).collect();
    SHOWN.with(|s| *s.borrow_mut() = options);
    DONE.with(|c| c.set(false));
    ACCEPTED.with(|c| c.set(false));
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        let _ = EnableWindow(owner, false);
        let mut message = MSG::default();
        while !DONE.with(Cell::get) && GetMessageW(&mut message, None, 0, 0).as_bool() {
            if (message.hwnd == hwnd || IsChild(hwnd, message.hwnd).as_bool()) && IsDialogMessageW(hwnd, &message).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let _ = EnableWindow(owner, true);
        framework::hide_dialog(hwnd);
        let _ = DestroyWindow(hwnd);
    }
    if !ACCEPTED.with(Cell::get) {
        return None;
    }
    let chosen = CHOSEN.with(|c| c.borrow().clone());
    Some(ids.into_iter().zip(chosen).zip(originals).filter(|((_, new), old)| new != old).map(|(pair, _)| pair).collect())
}

/// Plugin Manager > Engine settings, for the hosted engine `engine` called `name`.
pub(crate) fn show_engine_settings(owner: HWND, home_dir: &str, engine: &str, name: &str) {
    let options = match crate::engine_host::options(home_dir, engine) {
        Ok(options) => options,
        Err(e) => {
            let _ = crate::show_message_box(owner, &format!("The settings of {name} cannot be read.\n\n{e}"), "Engine settings");
            return;
        }
    };
    if options.is_empty() {
        let _ = crate::show_message_box(owner, &format!("{name} has no settings of its own. Rate, pitch and volume are in Speech Settings."), "Engine settings");
        return;
    }
    let Some(changes) = show(owner, &format!("{name} settings"), options) else { return };
    let failed: Vec<String> = changes.iter().filter_map(|(id, value)| crate::engine_host::set_option(home_dir, engine, id, value).err()).collect();
    if !failed.is_empty() {
        let _ = crate::show_message_box(owner, &format!("Some settings could not be changed:\n\n{}", failed.join("\n")), "Engine settings");
    }
}
