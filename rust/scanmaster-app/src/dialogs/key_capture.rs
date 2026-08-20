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
    GetKeyState, GetKeyNameTextW, EnableWindow, SetFocus, VK_CONTROL, VK_SHIFT, VK_MENU,
    VK_LWIN, VK_RWIN, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    RegisterClassW, ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, MSG,
    SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_KEYDOWN, WS_CAPTION, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU, WS_CHILD, WS_VISIBLE,
};

use super::framework;

thread_local! {
    static RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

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

    let title_w = framework::to_wide("Add Keystroke");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT, CW_USEDEFAULT, 360, 120,
            Some(hwnd_owner), None, Some(instance), None,
        ).expect("CreateWindowExW(key capture) failed")
    };
    let static_class = framework::to_wide("STATIC");
    unsafe {
        let _ = CreateWindowExW(
            Default::default(), PCWSTR(static_class.as_ptr()),
            PCWSTR(framework::to_wide("Press a key combination…\n(Esc to cancel)").as_ptr()),
            WS_CHILD | WS_VISIBLE, 12, 10, 336, 60,
            Some(hwnd), None, Some(instance), None,
        );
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
        let _ = SetFocus(Some(hwnd_owner));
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
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                DONE.with(|c| c.set(true));
                return LRESULT(0);
            }
            if let Some(chord) = build_chord(vk, lparam.0 as u32) {
                RESULT.with(|c| *c.borrow_mut() = Some(chord));
                DONE.with(|c| c.set(true));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Build a `"Ctrl+Shift+K"`-style chord from a `WM_KEYDOWN` virtual key and
/// its lParam (for `GetKeyNameTextW`'s scan code). Returns `None` for a
/// pure modifier press (Ctrl/Shift/Alt/Win alone) — mirrors C#'s
/// `KeyboardManager.BuildChord`, which keeps waiting in that case.
fn build_chord(vk: u16, lparam: u32) -> Option<String> {
    if matches!(
        windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk),
        VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN
    ) {
        return None;
    }
    // Windows also reports left/right-specific VKs (0xA0-0xA5) via
    // GetKeyState even though WM_KEYDOWN's wParam is the generic VK -
    // check those too so e.g. a bare RightShift press is still filtered.
    if (0xA0..=0xA5).contains(&vk) {
        return None;
    }

    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) } < 0;

    // Real bug fixed: this used to build the key-name part from
    // `GetKeyNameTextW`, which returns OS/keyboard-layout-localized text
    // ("Page Up", "1" for the digit vs the registry's own "PageUp"/"D1")
    // - a captured chord could never match `keybindings::parse_chord`'s
    // naming convention, so a custom binding would silently fail to ever
    // become a real live shortcut even though it displayed and saved fine.
    // `keybindings::format_chord` uses the SAME canonical table
    // `parse_chord` reads, so anything captured here is guaranteed
    // round-trippable. Only truly exotic keys with no canonical name (rare)
    // fall back to the old `GetKeyNameTextW` text, which still displays
    // sensibly even though it won't parse into a live accelerator.
    if let Some(chord) = crate::keybindings::format_chord(ctrl, shift, alt, vk) {
        return Some(chord);
    }

    let mut parts = Vec::new();
    if ctrl { parts.push("Ctrl".to_string()); }
    if shift { parts.push("Shift".to_string()); }
    if alt { parts.push("Alt".to_string()); }
    let scan_code = ((lparam >> 16) & 0xFF) as u32;
    let extended = (lparam >> 24) & 1;
    let key_name_lparam = (scan_code << 16) | (extended << 24);
    let mut buf = [0u16; 64];
    let len = unsafe { GetKeyNameTextW(key_name_lparam as i32, &mut buf) };
    let name = if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        format!("VK{vk:#04X}")
    };
    parts.push(name);
    Some(parts.join("+"))
}
