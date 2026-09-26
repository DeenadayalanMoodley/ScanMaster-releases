//! Generic slider prompt for the SAPI Tags menu's Rate/Volume/Pitch/
//! Rate(Absolute)/Pitch(Absolute)/Volume(Relative) items.
//!
//! **Real gap fixed**: these six menu items used to call the generic
//! `show_input_dialog` text prompt (any typed number was accepted, no
//! range enforcement) instead of C#'s real `Slider` control
//! (`SapiTagDialog.xaml.cs`'s `BuildSlider`, `Minimum`/`Maximum`/
//! `TickFrequency` per tag type). This is a real `msctls_trackbar32`
//! control - same window class + `TBM_SETRANGEMIN`/`TBM_SETRANGEMAX`/
//! `TBM_SETPOS`/`TBM_GETPOS` pattern already proven correct in
//! `speech_settings.rs`'s Rate/Volume sliders (including that file's own
//! `TBS_AUTOTICKS` constant-value fix, reused verbatim here).
//!
//! **A second, more serious bug found and fixed alongside the missing
//! sliders**: three of these six menu handlers built the WRONG SAPI XML
//! attribute or range, making them indistinguishable from a DIFFERENT
//! menu item -
//!   - "Rate" used `<rate absspeed="...">` (that's "Rate (Absolute)"'s
//!     tag) instead of `<rate speed="...">` - Rate and Rate (Absolute)
//!     produced byte-identical XML.
//!   - "Pitch" used `<pitch absmiddle="...">` with range -100..100
//!     instead of `<pitch middle="...">` with range -10..10 (C#'s real
//!     range) - Pitch and Pitch (Absolute) also produced identical XML.
//!   - "Volume (Relative)" used `<volume level="...">` (that's plain
//!     Volume's attribute) instead of `<volume relativeLevel="...">`.
//! Fixed by centralizing the correct (attribute, min, max, default) per
//! tag type in `SapiSliderKind` below instead of leaving each call site
//! in `main.rs` to copy-paste its own (evidently error-prone) literals.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Controls::{TBM_SETPOS, TBM_SETRANGEMAX, TBM_SETRANGEMIN};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetDlgItem, GetMessageW, IsChild, IsDialogMessageW, LoadCursorW, MSG, RegisterClassW,
    SendMessageW, SetWindowTextW, ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW,
    SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_COMMAND, WM_HSCROLL, WM_KEYDOWN,
    WS_CAPTION, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

/// Missing from the `windows` crate (same gap `speech_settings.rs`
/// already documents for this exact message) - raw Win32 message ID.
const TBM_GETPOS: u32 = 1024;

use super::framework;

/// One SAPI param slider's real, correct shape - direct port of the six
/// `BuildParamControls` cases in C#'s `SapiTagDialog.xaml.cs` that use a
/// `Slider` (Silence uses a plain numeric `TextBox` instead, so it's not
/// here - see `main.rs`'s existing `show_input_dialog` call for that
/// one, which was already correct).
pub(crate) struct SapiSliderKind {
    pub dialog_title: &'static str,
    pub header: &'static str,
    pub min: i32,
    pub max: i32,
    pub default: i32,
    pub tag_name: &'static str,
    pub attr_name: &'static str,
}

pub(crate) const RATE: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Rate", header: "Rate (relative speed)",
    min: -10, max: 10, default: 0, tag_name: "rate", attr_name: "speed",
};
pub(crate) const VOLUME: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Volume", header: "Volume level (0-100)",
    min: 0, max: 100, default: 100, tag_name: "volume", attr_name: "level",
};
pub(crate) const PITCH: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Pitch", header: "Pitch (relative)",
    min: -10, max: 10, default: 0, tag_name: "pitch", attr_name: "middle",
};
pub(crate) const RATE_ABS: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Rate (Absolute)", header: "Rate (absolute speed)",
    min: -10, max: 10, default: 0, tag_name: "rate", attr_name: "absspeed",
};
pub(crate) const PITCH_ABS: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Pitch (Absolute)", header: "Pitch (absolute)",
    min: -10, max: 10, default: 0, tag_name: "pitch", attr_name: "absmiddle",
};
pub(crate) const VOLUME_REL: SapiSliderKind = SapiSliderKind {
    dialog_title: "SAPI Volume (Relative)", header: "Volume (relative, -100..+100)",
    min: -100, max: 100, default: 0, tag_name: "volume", attr_name: "relativeLevel",
};

impl SapiSliderKind {
    pub(crate) fn build_tags(&self, value: i32) -> (String, String) {
        (format!("<{} {}=\"{value}\">", self.tag_name, self.attr_name), format!("</{}>", self.tag_name))
    }
}

const ID_SLIDER: i32 = 4801;
const ID_VALUE_LABEL: i32 = 4802;
const ID_OK_BTN: i32 = 1;
const ID_CANCEL_BTN: i32 = 2;

thread_local! {
    static RESULT: std::cell::RefCell<Option<i32>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal: blocks until OK/Cancel/Escape. Returns `Some(value)` on OK,
/// `None` on Cancel - matches `show_table_dialog`'s own modal shape.
pub(crate) fn show_sapi_slider_dialog(hwnd_owner: HWND, kind: &SapiSliderKind) -> Option<i32> {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));

    let instance = framework::module_handle();
    register_class(instance);
    let class_w = framework::to_wide("ScanMasterSapiSliderDialogClass");
    let title_w = framework::to_wide(kind.dialog_title);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT, CW_USEDEFAULT, 340, 170,
            Some(hwnd_owner), None, Some(instance), None,
        ).expect("CreateWindowExW(sapi slider) failed")
    };
    create_controls(hwnd, instance, kind);

    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = EnableWindow(hwnd_owner, false);
    }
    framework::focus_first_control(hwnd);

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd_owner));
        let _ = DestroyWindow(hwnd);
    }
    RESULT.with(|c| *c.borrow())
}

fn register_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide("ScanMasterSapiSliderDialogClass");
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance,
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, kind: &SapiSliderKind) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let trackbar_class = framework::to_wide("msctls_trackbar32");

    framework::control(hwnd, instance, &static_class, kind.header, 0, 12, 10, 300, 18, 0);

    let slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        12, 32, 300, 24, ID_SLIDER);
    unsafe {
        let _ = SendMessageW(slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(kind.min as isize)));
        let _ = SendMessageW(slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(kind.max as isize)));
        let _ = SendMessageW(slider, TBM_SETPOS, Some(WPARAM(1)), Some(LPARAM(kind.default as isize)));
    }

    framework::control(hwnd, instance, &static_class, &kind.default.to_string(), 0, 12, 62, 300, 18, ID_VALUE_LABEL);

    framework::control(hwnd, instance, &button_class, "&OK", framework::DEFAULT_PUSHBUTTON_STYLE, 90, 96, 70, 24, ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "&Cancel", framework::PUSHBUTTON_STYLE, 170, 96, 70, 24, ID_CANCEL_BTN);
}

fn current_value(hwnd: HWND) -> i32 {
    unsafe {
        if let Ok(slider) = GetDlgItem(Some(hwnd), ID_SLIDER) {
            return SendMessageW(slider, TBM_GETPOS, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        }
    }
    0
}

fn update_value_label(hwnd: HWND) {
    let value = current_value(hwnd);
    unsafe {
        if let Ok(label) = GetDlgItem(Some(hwnd), ID_VALUE_LABEL) {
            let wide = framework::to_wide(&value.to_string());
            let _ = SetWindowTextW(label, PCWSTR(wide.as_ptr()));
        }
    }
}

fn do_ok(hwnd: HWND) {
    RESULT.with(|c| *c.borrow_mut() = Some(current_value(hwnd)));
    DONE.with(|c| c.set(true));
}

fn do_cancel() {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { do_cancel(); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { do_cancel(); windows::Win32::Foundation::LRESULT(0) }
        WM_HSCROLL => { update_value_label(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                ID_OK_BTN => do_ok(hwnd),
                ID_CANCEL_BTN => do_cancel(),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Locks in the real bug fix this module exists for: Rate/Pitch/
    /// Volume(Relative) must build DIFFERENT XML from Rate(Absolute)/
    /// Pitch(Absolute)/plain Volume - confirmed against C#'s
    /// `SapiTagDialog.xaml.cs`'s `BuildXml` switch (the source of truth
    /// this port was silently diverging from before this fix).
    #[test]
    fn relative_and_absolute_variants_build_genuinely_different_tags() {
        assert_eq!(RATE.build_tags(5), ("<rate speed=\"5\">".to_string(), "</rate>".to_string()));
        assert_eq!(RATE_ABS.build_tags(5), ("<rate absspeed=\"5\">".to_string(), "</rate>".to_string()));
        assert_ne!(RATE.build_tags(5), RATE_ABS.build_tags(5));

        assert_eq!(PITCH.build_tags(3), ("<pitch middle=\"3\">".to_string(), "</pitch>".to_string()));
        assert_eq!(PITCH_ABS.build_tags(3), ("<pitch absmiddle=\"3\">".to_string(), "</pitch>".to_string()));
        assert_ne!(PITCH.build_tags(3), PITCH_ABS.build_tags(3));

        assert_eq!(VOLUME.build_tags(80), ("<volume level=\"80\">".to_string(), "</volume>".to_string()));
        assert_eq!(VOLUME_REL.build_tags(-20), ("<volume relativeLevel=\"-20\">".to_string(), "</volume>".to_string()));
        assert_ne!(VOLUME.build_tags(80), VOLUME_REL.build_tags(80));
    }

    /// Ranges must match C#'s real `Minimum`/`Maximum` per tag type -
    /// Pitch was previously wired to -100..100 (copied from Volume
    /// Relative's range) instead of the real -10..10.
    #[test]
    fn ranges_match_the_csharp_original() {
        assert_eq!((RATE.min, RATE.max, RATE.default), (-10, 10, 0));
        assert_eq!((VOLUME.min, VOLUME.max, VOLUME.default), (0, 100, 100));
        assert_eq!((PITCH.min, PITCH.max, PITCH.default), (-10, 10, 0));
        assert_eq!((RATE_ABS.min, RATE_ABS.max, RATE_ABS.default), (-10, 10, 0));
        assert_eq!((PITCH_ABS.min, PITCH_ABS.max, PITCH_ABS.default), (-10, 10, 0));
        assert_eq!((VOLUME_REL.min, VOLUME_REL.max, VOLUME_REL.default), (-100, 100, 0));
    }
}
