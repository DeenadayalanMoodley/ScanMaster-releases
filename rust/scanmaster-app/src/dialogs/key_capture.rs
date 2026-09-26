//! Key capture modal — a direct port of C#'s `Dialogs/KeyCaptureDialog.xaml.cs`.
//! Shows a small window, waits for the next non-modifier keystroke, and
//! returns a chord string like `"Ctrl+Shift+K"` (or `None` if the user
//! closes the window without pressing anything). Used by the Keyboard
//! Manager dialog's "Add Keystroke" button.

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, EnableWindow, SetFocus, VK_CONTROL, VK_SHIFT, VK_MENU,
    VK_LWIN, VK_RWIN, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    RegisterClassW, ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, MSG,
    SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_KEYDOWN, WM_SYSCHAR, WM_SYSKEYDOWN, WS_CAPTION, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU, WS_CHILD, WS_VISIBLE,
};

use super::framework;

thread_local! {
    static RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
    static LABEL: Cell<Option<HWND>> = const { Cell::new(None) };
}

const PROMPT: &str = "Press the shortcut: Ctrl or Alt with a key, or a function key. Esc cancels.";

/// Show the capture window modally and block until a chord is pressed or
/// the window is closed. Mirrors `show_input_dialog`'s own nested
/// `GetMessageW` modal loop pattern (this codebase's established way of
/// doing a blocking dialog without a real Win32 `DialogBoxParam`).
pub(crate) fn capture_chord(hwnd_owner: HWND) -> Option<String> {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));

    let instance = framework::module_handle();
    let class_w = framework::to_wide("ScanMasterKeyCaptureClass");
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(capture_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }

    // The prompt is in the title too, so a screen reader says it on opening.
    let title_w = framework::to_wide(&format!("Add Keystroke - {PROMPT}"));
    let previous_focus = unsafe { GetFocus() };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT, CW_USEDEFAULT, 460, 130,
            Some(hwnd_owner), None, Some(instance), None,
        ).expect("CreateWindowExW(key capture) failed")
    };
    let static_class = framework::to_wide("STATIC");
    unsafe {
        let label = CreateWindowExW(
            Default::default(), PCWSTR(static_class.as_ptr()),
            PCWSTR(framework::to_wide(PROMPT).as_ptr()),
            WS_CHILD | WS_VISIBLE, 12, 10, 430, 70,
            Some(hwnd), None, Some(instance), None,
        ).ok();
        LABEL.with(|c| c.set(label));
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetFocus(Some(hwnd));
        let _ = EnableWindow(hwnd_owner, false);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        // Back to the control that opened this (the Add Keystroke button),
        // not the dialog window itself.
        let _ = SetFocus(Some(if previous_focus.0.is_null() { hwnd_owner } else { previous_focus }));
        let _ = DestroyWindow(hwnd);
    }

    RESULT.with(|c| c.borrow().clone())
}

unsafe extern "system" fn capture_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            DONE.with(|c| c.set(true));
            LRESULT(0)
        }
        // Alt combinations (and F10) arrive as WM_SYSKEYDOWN; this used to
        // listen for WM_KEYDOWN only, so no Alt shortcut could be set.
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                DONE.with(|c| c.set(true));
                return LRESULT(0);
            }
            match build_chord(vk) {
                Some(Ok(chord)) => {
                    RESULT.with(|c| *c.borrow_mut() = Some(chord));
                    DONE.with(|c| c.set(true));
                }
                Some(Err(why)) => {
                    // Keep waiting, and say why.
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
                    if let Some(label) = LABEL.with(Cell::get) {
                        framework::set_control_text(label, &format!("{why} {PROMPT}"));
                    }
                    framework::set_control_text(hwnd, &format!("Add Keystroke - {why}"));
                }
                None => {}
            }
            LRESULT(0)
        }
        // No menu beep or menu activation for Alt+key.
        WM_SYSCHAR => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// The chord for a key press: `None` for a modifier alone (keep waiting),
/// `Err` for a key that would stop typing working if it became a shortcut
/// (a letter, digit, Space, Enter, Tab, an arrow... without Ctrl or Alt).
fn build_chord(vk: u16) -> Option<Result<String, String>> {
    if matches!(
        windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
        VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN
    ) || (0xA0..=0xA5).contains(&vk)
    {
        return None;
    }
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;
    Some(chord_for(ctrl, shift, alt, vk))
}

/// Same as `build_chord` for given modifier states (testable).
pub(crate) fn chord_for(ctrl: bool, shift: bool, alt: bool, vk: u16) -> Result<String, String> {
    // F1-F24, Pause, Scroll Lock and the Menu key are free to use alone.
    let standalone = (0x70..=0x87).contains(&vk) || matches!(vk, 0x13 | 0x91 | 0x5D);
    if !ctrl && !alt && !standalone {
        return Err("That key is needed for typing or moving around.".to_string());
    }
    crate::keybindings::format_chord(ctrl, shift, alt, vk).ok_or_else(|| "That key can't be used.".to_string())
}

#[cfg(test)]
mod tests {
    use super::chord_for;

    #[test]
    fn typing_keys_are_refused_and_everything_captured_parses_back() {
        assert!(chord_for(false, false, false, b'A' as u16).is_err());
        assert!(chord_for(false, true, false, b'A' as u16).is_err());
        assert!(chord_for(false, false, false, 0x28).is_err()); // Down
        assert_eq!(chord_for(false, false, false, 0x71).unwrap(), "F2");
        for (ctrl, shift, alt, vk) in [(true, false, false, b'K' as u16), (false, true, true, 0x51), (true, false, false, 0x6B), (false, false, true, 0xE2), (true, true, true, 0xDB)] {
            let chord = chord_for(ctrl, shift, alt, vk).unwrap();
            assert_eq!(crate::keybindings::parse_chord(&chord), Some((ctrl, shift, alt, vk)), "{chord}");
        }
    }
}
