//! How the keys move the speech sliders (rate, pitch, volume, pan and the like): Left and Right move one place,
//! which is 1 % of the slider (their ranges have a hundred places), Up and Down five, Page Up and Page Down ten.
//! Which way each key goes is the trackbar's own: Right, Down and Page Down toward the end, Left, Up and Page Up back.
//! A trackbar moves Up and Down by the same as Left and Right, so those two are done here. The shortcut keys
//! that change the speech rate, pitch and volume anywhere in ScanMaster are not sliders and keep their own steps.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::TBM_SETPOS;

// Trackbar messages the `windows` crate lacks (WM_USER = 0x400 based).
const TBM_GETPOS: u32 = 0x0400;
const TBM_GETRANGEMIN: u32 = 0x0401;
const TBM_GETRANGEMAX: u32 = 0x0402;
const TBM_SETPAGESIZE: u32 = 0x0415;
const TBM_SETLINESIZE: u32 = 0x0417;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_DOWN, VK_MENU, VK_UP};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_HSCROLL, WM_KEYDOWN, WM_NCDESTROY};

/// The places Left and Right move.
pub(crate) const LINE: isize = 1;
/// The places Up and Down move.
pub(crate) const UP_DOWN: i32 = 5;
/// The places Page Up and Page Down move.
pub(crate) const PAGE: isize = 10;
/// `TB_ENDTRACK`: the slider was moved and is at rest, the notice a parent window looks for.
const TB_ENDTRACK: usize = 8;

/// The place five places on (`direction` 1) or back (-1) leads to from `pos`, within `min..=max`.
pub(crate) fn after_up_down(pos: i32, direction: i32, min: i32, max: i32) -> i32 {
    (pos + direction * UP_DOWN).clamp(min, max)
}

/// Gives a trackbar the key steps above.
pub(crate) fn install(slider: HWND) {
    unsafe {
        SendMessageW(slider, TBM_SETLINESIZE, Some(WPARAM(0)), Some(LPARAM(LINE)));
        SendMessageW(slider, TBM_SETPAGESIZE, Some(WPARAM(0)), Some(LPARAM(PAGE)));
        let _ = SetWindowSubclass(slider, Some(subclass_proc), 0x5C01, 0);
    }
}

unsafe extern "system" fn subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_KEYDOWN && (wparam.0 == VK_UP.0 as usize || wparam.0 == VK_DOWN.0 as usize) {
        let held = |vk: u16| (GetKeyState(vk as i32) as u16 & 0x8000) != 0;
        if !held(VK_CONTROL.0) && !held(VK_MENU.0) {
            let pos = SendMessageW(hwnd, TBM_GETPOS, None, None).0 as i32;
            let min = SendMessageW(hwnd, TBM_GETRANGEMIN, None, None).0 as i32;
            let max = SendMessageW(hwnd, TBM_GETRANGEMAX, None, None).0 as i32;
            // The same way round as the trackbar's own keys: Up goes toward the start, Down toward the end.
            let moved = after_up_down(pos, if wparam.0 == VK_UP.0 as usize { -1 } else { 1 }, min, max);
            if moved != pos {
                SendMessageW(hwnd, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(moved as isize)));
                // Tell the dialog as the trackbar itself does when a key moves it.
                if let Ok(parent) = windows::Win32::UI::WindowsAndMessaging::GetParent(hwnd) {
                    SendMessageW(parent, WM_HSCROLL, Some(WPARAM(TB_ENDTRACK)), Some(LPARAM(hwnd.0 as isize)));
                }
            }
            return LRESULT(0);
        }
    }
    if msg == WM_NCDESTROY {
        let _ = windows::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(subclass_proc), 0x5C01);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_and_down_move_five_places_and_stop_at_the_ends() {
        assert_eq!(after_up_down(0, 1, -50, 50), 5);
        assert_eq!(after_up_down(0, -1, -50, 50), -5);
        assert_eq!(after_up_down(48, 1, -50, 50), 50);
        assert_eq!(after_up_down(-48, -1, -50, 50), -50);
        assert_eq!(after_up_down(100, 1, 0, 100), 100);
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HMENU, WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE};

    fn position(slider: HWND) -> i32 {
        unsafe { SendMessageW(slider, TBM_GETPOS, None, None).0 as i32 }
    }

    fn press(slider: HWND, vk: u16) {
        unsafe {
            SendMessageW(slider, WM_KEYDOWN, Some(WPARAM(vk as usize)), Some(LPARAM(0)));
        }
    }

    /// A real trackbar from -50 to 50, given the key steps: the arrows move 1 and 5, the page keys 10.
    #[test]
    fn the_keys_move_a_real_slider_by_one_five_and_ten() {
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES });
            let slider = CreateWindowExW(WINDOW_EX_STYLE(0), w!("msctls_trackbar32"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, 200, 30, None, Some(HMENU::default()), None, None).unwrap();
            SendMessageW(slider, 0x0407, Some(WPARAM(1)), Some(LPARAM(-50))); // TBM_SETRANGEMIN
            SendMessageW(slider, 0x0408, Some(WPARAM(1)), Some(LPARAM(50))); // TBM_SETRANGEMAX
            SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(0)));
            install(slider);
            let steps: [(u16, i32); 8] = [
                (VK_RIGHT.0, 1),
                (VK_LEFT.0, -1),
                (VK_DOWN.0, 5),
                (VK_UP.0, -5),
                (VK_NEXT.0, 10),
                (VK_PRIOR.0, -10),
                (VK_DOWN.0, 5),
                (VK_DOWN.0, 5),
            ];
            let mut expected = 0;
            for (vk, delta) in steps {
                press(slider, vk);
                expected += delta;
                assert_eq!(position(slider), expected, "after key {vk:#x}");
            }
            // Down at the end stops at the end, Up at the start at the start.
            SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(48)));
            press(slider, VK_DOWN.0);
            assert_eq!(position(slider), 50);
            SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(-48)));
            press(slider, VK_UP.0);
            assert_eq!(position(slider), -50);
            let _ = DestroyWindow(slider);
        }
    }
}

#[cfg(test)]
mod native_direction_probe {
    use super::*;
    use windows::core::w;
    use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HMENU, WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE};

    #[test]
    fn native_trackbar_directions() {
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES });
            let s = CreateWindowExW(WINDOW_EX_STYLE(0), w!("msctls_trackbar32"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, 200, 30, None, Some(HMENU::default()), None, None).unwrap();
            SendMessageW(s, 0x0407, Some(WPARAM(1)), Some(LPARAM(-50)));
            SendMessageW(s, 0x0408, Some(WPARAM(1)), Some(LPARAM(50)));
            SendMessageW(s, TBM_SETPAGESIZE, Some(WPARAM(0)), Some(LPARAM(10)));
            SendMessageW(s, TBM_SETLINESIZE, Some(WPARAM(0)), Some(LPARAM(1)));
            let mut out = String::new();
            for (name, vk) in [("Right", VK_RIGHT.0), ("Left", VK_LEFT.0), ("Up", VK_UP.0), ("Down", VK_DOWN.0), ("PageUp", VK_PRIOR.0), ("PageDown", VK_NEXT.0)] {
                SendMessageW(s, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(0)));
                SendMessageW(s, WM_KEYDOWN, Some(WPARAM(vk as usize)), Some(LPARAM(0)));
                out.push_str(&format!("{name}: {}  ", SendMessageW(s, TBM_GETPOS, None, None).0));
            }
            println!("NATIVE {out}");
            assert_eq!(out.trim(), "Right: 1  Left: -1  Up: -1  Down: 1  PageUp: -10  PageDown: 10", "the directions of the trackbar's own keys, which the key steps follow");
            let _ = DestroyWindow(s);
        }
    }
}
