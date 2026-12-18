//! "Scan from any program": one key the user chooses (Tools > Keyboard Manager, "Scan from any program (global
//! key)", none by default) that scans and reads a page in ScanMaster while another program is in front, or while
//! ScanMaster is minimised. It is a system-wide hot key (`RegisterHotKey`), so the choice is checked twice:
//! keys every program needs (plain letters, Ctrl+C and the like) are refused, and a key that another program
//! already holds is reported when it is chosen and when ScanMaster starts.
//!
//! The scan itself is `dialogs::scan::quick_scan`: the settings from Preferences > Scanning, one page from the
//! glass, read with the OCR engine chosen there, put into the open document, and "Page N ready to read." said.
//! With no scanner found it says so and does nothing else. There is no tray mode: a minimised ScanMaster is
//! brought back to the front when the key is pressed.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};

/// The registry name in Keyboard Manager.
pub(crate) const FEATURE: &str = "scan.global_scan";
/// The `wParam` of the `WM_HOTKEY` message.
pub(crate) const HOTKEY_ID: i32 = 0x5343;
const PROBE_ID: i32 = 0x5344;
const WM_HOTKEY: u32 = 0x0312;

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Why `chord` may not be a global key, or `None` when it may. Pure: no key is registered.
pub(crate) fn refusal(chord: &str) -> Option<String> {
    let Some((ctrl, shift, alt, vk)) = crate::keybindings::parse_chord(chord) else {
        return Some("That is not a key ScanMaster can use here.".to_string());
    };
    let shown = crate::keybindings::display_chord(chord);
    // F13-F24, Scroll Lock and Pause are keys no program asks for; anything else needs Ctrl or Alt held.
    let rare = (0x7C..=0x87).contains(&vk) || vk == 0x91 || vk == 0x13;
    if !ctrl && !alt && !rare {
        return Some(format!("{shown} is a key every program needs for typing and moving about. Choose a key with Ctrl or Alt held down, such as Ctrl+Alt+S."));
    }
    // Keys every program uses, with or without Shift: editing and window commands.
    let letter = |c: char| vk == c.to_ascii_uppercase() as u16;
    let common_ctrl = ['C', 'X', 'V', 'Z', 'Y', 'A', 'S', 'P', 'O', 'N', 'F', 'W', 'Q', 'T', 'B', 'I', 'U', 'K', 'L', 'R', 'D', 'G', 'H', 'E', 'J', 'M'];
    if ctrl && !alt && common_ctrl.iter().any(|c| letter(*c)) {
        return Some(format!("{shown} is a command nearly every program uses. Choose another key, such as Ctrl+Alt+S."));
    }
    // Alt and a letter alone opens a menu in the program in front.
    if alt && !ctrl && !shift && (0x41..=0x5A).contains(&vk) {
        return Some(format!("{shown} opens a menu in most programs. Add Ctrl or Shift, such as Ctrl+Alt+S."));
    }
    const VK_TAB: u16 = 0x09;
    const VK_ESCAPE: u16 = 0x1B;
    const VK_SPACE: u16 = 0x20;
    const VK_F4: u16 = 0x73;
    const VK_DELETE: u16 = 0x2E;
    const VK_BACK: u16 = 0x08;
    const VK_RETURN: u16 = 0x0D;
    let window_keys = [VK_TAB, VK_ESCAPE, VK_SPACE, VK_F4, VK_DELETE, VK_BACK, VK_RETURN, 0x25, 0x26, 0x27, 0x28, 0x21, 0x22, 0x23, 0x24];
    if (ctrl || alt) && !shift && window_keys.contains(&vk) {
        return Some(format!("{shown} is used by Windows and by every program to move around and close windows. Choose another key."));
    }
    None
}

fn modifiers(chord: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (ctrl, shift, alt, vk) = crate::keybindings::parse_chord(chord)?;
    let mut m = MOD_NOREPEAT;
    if ctrl {
        m |= MOD_CONTROL;
    }
    if shift {
        m |= MOD_SHIFT;
    }
    if alt {
        m |= MOD_ALT;
    }
    Some((m, u32::from(vk)))
}

fn already_used(chord: &str) -> String {
    format!("{} is already used by another program, so ScanMaster cannot listen for it. Choose another key.", crate::keybindings::display_chord(chord))
}

/// Checks a chord the user has just picked for Keyboard Manager: refused keys and keys another program holds
/// are turned down with a message. `Ok` means it can be saved.
pub(crate) fn check_new_chord(chord: &str) -> Result<(), String> {
    if chord.trim().is_empty() {
        return Ok(());
    }
    if let Some(why) = refusal(chord) {
        return Err(why);
    }
    // Our own registration of this very key is fine.
    let Some(hwnd) = crate::main_window() else { return Ok(()) };
    let current = crate::dialogs::keyboard_manager::effective_chord(crate::dialogs::keyboard_manager::active_profile_id(), FEATURE);
    if REGISTERED.load(Ordering::SeqCst) && crate::keybindings::parse_chord(&current) == crate::keybindings::parse_chord(chord) {
        return Ok(());
    }
    let (m, vk) = modifiers(chord).ok_or_else(|| "That is not a key ScanMaster can use here.".to_string())?;
    unsafe {
        if RegisterHotKey(Some(hwnd), PROBE_ID, m, vk).is_ok() {
            let _ = UnregisterHotKey(Some(hwnd), PROBE_ID);
            Ok(())
        } else {
            Err(already_used(chord))
        }
    }
}

/// Makes the registered key match Keyboard Manager: none, or the chosen key. Runs at start-up and after every
/// change to the key bindings. A key that cannot be had is logged and said once.
pub(crate) fn sync(hwnd: HWND) {
    unsafe {
        if REGISTERED.swap(false, Ordering::SeqCst) {
            let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
        }
    }
    let chord = crate::dialogs::keyboard_manager::effective_chord(crate::dialogs::keyboard_manager::active_profile_id(), FEATURE);
    if chord.trim().is_empty() {
        return;
    }
    if let Some(why) = refusal(&chord) {
        scanmaster_core::logging::log_warn("GlobalScan", &why);
        return;
    }
    let Some((m, vk)) = modifiers(&chord) else { return };
    unsafe {
        if RegisterHotKey(Some(hwnd), HOTKEY_ID, m, vk).is_ok() {
            REGISTERED.store(true, Ordering::SeqCst);
            scanmaster_core::logging::log_info("GlobalScan", &format!("listening for {}", crate::keybindings::display_chord(&chord)));
        } else {
            let msg = already_used(&chord);
            scanmaster_core::logging::log_warn("GlobalScan", &msg);
            crate::announce_for_screen_reader(format!("Scan key not active. {msg}"));
        }
    }
}

/// The key was pressed (or `WM_HOTKEY` was posted to the main window).
pub(crate) fn on_hotkey(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    scanmaster_core::logging::log_info("GlobalScan", "scan key pressed");
    crate::dialogs::scan::quick_scan(hwnd);
}

/// True when `msg` is this module's hot key.
pub(crate) fn is_hotkey(msg: u32, wparam: usize) -> bool {
    msg == WM_HOTKEY && wparam as i32 == HOTKEY_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_letters_and_common_commands_are_refused() {
        for chord in ["S", "Shift+S", "A", "Return", "Space", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Z", "Ctrl+S", "Ctrl+Shift+C", "Alt+F4", "Alt+Tab", "Ctrl+Tab", "Alt+Left", "F5"] {
            assert!(refusal(chord).is_some(), "{chord} should be refused");
        }
    }

    #[test]
    fn sensible_keys_are_allowed() {
        for chord in ["Ctrl+Alt+S", "Ctrl+Alt+Shift+Q", "Alt+Shift+S", "Ctrl+Shift+F9", "F13", "Ctrl+Alt+F8"] {
            assert!(refusal(chord).is_none(), "{chord} should be allowed: {:?}", refusal(chord));
        }
    }
}
