//! The "Output device" combo shared by Preferences > Speech and Speech
//! Settings: "System default" plus every active sound output. The choice is
//! stored in the active speech profile (`output_device_id`), so both
//! dialogs show and change the same setting, and every voice uses it.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL};

use super::framework;

thread_local! {
    /// Device ID per combo item (None = system default), by combo window.
    static ITEMS: RefCell<HashMap<isize, Vec<Option<String>>>> = RefCell::new(HashMap::new());
}

/// Fills `combo` and selects `selected` (None or an absent device = System
/// default; a saved device that is unplugged is still listed, marked, so
/// the choice isn't lost by opening a dialog).
pub(crate) fn fill(combo: HWND, selected: Option<&str>) {
    let mut ids: Vec<Option<String>> = vec![None];
    let mut labels = vec!["System default".to_string()];
    if let Ok(devices) = crate::wasapi_output::enumerate_devices() {
        for d in devices {
            ids.push(Some(d.id));
            labels.push(d.name);
        }
    }
    if let Some(sel) = selected.filter(|s| !s.is_empty()) {
        if !ids.iter().any(|i| i.as_deref() == Some(sel)) {
            ids.push(Some(sel.to_string()));
            labels.push("Saved device (not connected)".to_string());
        }
    }
    let index = ids.iter().position(|i| i.as_deref() == selected.filter(|s| !s.is_empty())).unwrap_or(0);
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, None, None);
        for label in &labels {
            let wide = framework::to_wide(label);
            SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    ITEMS.with(|m| m.borrow_mut().insert(combo.0 as isize, ids));
}

/// The device chosen in `combo` (None = system default).
pub(crate) fn selected(combo: HWND) -> Option<String> {
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, None, None).0 };
    if index < 0 {
        return None;
    }
    ITEMS.with(|m| m.borrow().get(&(combo.0 as isize)).and_then(|ids| ids.get(index as usize).cloned()).flatten())
}
