//! Real Page Setup dialog - replaces the native `PAGESETUPDLGW` common
//! dialog `do_page_setup` used to call.
//!
//! **Real gap closed**: paper-size-as-a-named-preset and gutter/facing-
//! pages were flagged as blocked on parsing `DEVMODEW`, on the premise
//! that extending the native dialog to expose them required it. Reading
//! `ScanMaster.App/Dialogs/PageSetupDialog.xaml.cs` directly showed that
//! premise was wrong: **C# doesn't use the native page setup dialog
//! either** - it's a fully custom WPF window with its own hardcoded
//! `PaperSizes` name table, a plain numeric Gutter box, and a Facing
//! Pages checkbox. This is a direct port of that dialog's real fields,
//! not an attempt to coax more out of `PAGESETUPDLGW`.
//!
//! Unit switching (C#'s in/cm `UnitsCombo`) is not ported - the dialog
//! this replaced (`PAGESETUPDLGW` with `PSD_INTHOUSANDTHSOFINCHES`) was
//! also inches-only, so this isn't a new simplification introduced here.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetDlgItem, GetMessageW, GetWindowTextW, IsChild, IsDialogMessageW, LoadCursorW, MSG,
    RegisterClassW, SendMessageW, ShowWindow, TranslateMessage,
    CW_USEDEFAULT, IDC_ARROW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_COMMAND,
    WM_KEYDOWN, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

/// Common paper sizes in twips (1/1440 in) - direct copy of C#'s own
/// `PaperSizes` table (`PageSetupDialog.xaml.cs`).
pub(crate) const PAPER_SIZES: &[(&str, i32, i32)] = &[
    ("A4", 11906, 16838),
    ("Letter", 12240, 15840),
    ("Legal", 12240, 20160),
    ("A5", 8391, 11906),
    ("Custom", 0, 0),
];

#[derive(Clone, Copy)]
pub(crate) struct PageSetupResult {
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub gutter: i32,
    pub landscape: bool,
    pub facing_pages: bool,
    pub width: i32,
    pub height: i32,
}

const ID_PAPER_COMBO: i32 = 4901;
const ID_PORTRAIT_RADIO: i32 = 4902;
const ID_LANDSCAPE_RADIO: i32 = 4903;
const ID_TOP_BOX: i32 = 4904;
const ID_BOTTOM_BOX: i32 = 4905;
const ID_LEFT_BOX: i32 = 4906;
const ID_RIGHT_BOX: i32 = 4907;
const ID_GUTTER_BOX: i32 = 4908;
const ID_FACING_CHECK: i32 = 4909;
const ID_OK_BTN: i32 = 1;
const ID_CANCEL_BTN: i32 = 2;

thread_local! {
    static RESULT: std::cell::RefCell<Option<PageSetupResult>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal: blocks until OK/Cancel/Escape. Returns `Some(result)` on OK,
/// `None` on Cancel - matches every other custom dialog's modal shape
/// in this app.
pub(crate) fn show_page_setup_dialog(hwnd_owner: HWND, current: PageSetupResult) -> Option<PageSetupResult> {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));

    let instance = framework::module_handle();
    register_class(instance);
    let class_w = framework::to_wide("ScanMasterPageSetupDialogClass");
    let title_w = framework::to_wide("Page Setup");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT, CW_USEDEFAULT, 320, 330,
            Some(hwnd_owner), None, Some(instance), None,
        ).expect("CreateWindowExW(page setup) failed")
    };
    create_controls(hwnd, instance, &current);

    unsafe {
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
    let class_w = framework::to_wide("ScanMasterPageSetupDialogClass");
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

fn twips_to_inches_string(v: i32) -> String {
    format!("{:.2}", v as f64 / 1440.0)
}

fn inches_string_to_twips(s: &str) -> Option<i32> {
    s.trim().parse::<f64>().ok().map(|v| (v * 1440.0).round() as i32)
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, current: &PageSetupResult) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");

    framework::control(hwnd, instance, &static_class, "&Paper size:", 0, 12, 10, 100, 18, 0);
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */;
    let paper_combo = framework::control(hwnd, instance, &combo_class, "", combo_style, 120, 8, 160, 200, ID_PAPER_COMBO);
    let mut matched_index = PAPER_SIZES.len() - 1; // default: "Custom"
    for (i, (name, w, h)) in PAPER_SIZES.iter().enumerate() {
        let wide = framework::to_wide(name);
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING;
            let _ = SendMessageW(paper_combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        if *w == current.width && *h == current.height { matched_index = i; }
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::CB_SETCURSEL;
        let _ = SendMessageW(paper_combo, CB_SETCURSEL, Some(WPARAM(matched_index)), Some(LPARAM(0)));
    }

    framework::control(hwnd, instance, &button_class, "&Portrait", framework::RADIO_STYLE, 12, 40, 90, 20, ID_PORTRAIT_RADIO);
    framework::control(hwnd, instance, &button_class, "&Landscape", framework::RADIO_STYLE, 110, 40, 90, 20, ID_LANDSCAPE_RADIO);
    framework::set_checked(unsafe { GetDlgItem(Some(hwnd), if current.landscape { ID_LANDSCAPE_RADIO } else { ID_PORTRAIT_RADIO }).unwrap() }, true);

    framework::control(hwnd, instance, &static_class, "Margins (inches):", 0, 12, 72, 150, 18, 0);
    framework::control(hwnd, instance, &static_class, "&Top:", 0, 12, 94, 40, 18, 0);
    framework::control(hwnd, instance, &edit_class, &twips_to_inches_string(current.margin_top), framework::EDIT_STYLE, 60, 92, 60, 22, ID_TOP_BOX);
    framework::control(hwnd, instance, &static_class, "&Bottom:", 0, 130, 94, 46, 18, 0);
    framework::control(hwnd, instance, &edit_class, &twips_to_inches_string(current.margin_bottom), framework::EDIT_STYLE, 180, 92, 60, 22, ID_BOTTOM_BOX);
    framework::control(hwnd, instance, &static_class, "&Left:", 0, 12, 120, 40, 18, 0);
    framework::control(hwnd, instance, &edit_class, &twips_to_inches_string(current.margin_left), framework::EDIT_STYLE, 60, 118, 60, 22, ID_LEFT_BOX);
    framework::control(hwnd, instance, &static_class, "&Right:", 0, 130, 120, 46, 18, 0);
    framework::control(hwnd, instance, &edit_class, &twips_to_inches_string(current.margin_right), framework::EDIT_STYLE, 180, 118, 60, 22, ID_RIGHT_BOX);

    framework::control(hwnd, instance, &static_class, "&Gutter:", 0, 12, 152, 46, 18, 0);
    framework::control(hwnd, instance, &edit_class, &twips_to_inches_string(current.gutter), framework::EDIT_STYLE, 60, 150, 60, 22, ID_GUTTER_BOX);

    let facing_check = framework::control(hwnd, instance, &button_class, "Fac&ing pages", framework::CHECKBOX_STYLE, 12, 182, 150, 20, ID_FACING_CHECK);
    framework::set_checked(facing_check, current.facing_pages);

    framework::ok_cancel_buttons(hwnd, instance, ID_OK_BTN, ID_CANCEL_BTN, 70, 180, 240);
}

fn edit_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        let Ok(child) = GetDlgItem(Some(hwnd), id) else { return String::new() };
        let mut buf = [0u16; 64];
        let len = GetWindowTextW(child, &mut buf);
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn do_ok(hwnd: HWND) {
    let top = inches_string_to_twips(&edit_text(hwnd, ID_TOP_BOX)).unwrap_or(1440);
    let bottom = inches_string_to_twips(&edit_text(hwnd, ID_BOTTOM_BOX)).unwrap_or(1440);
    let left = inches_string_to_twips(&edit_text(hwnd, ID_LEFT_BOX)).unwrap_or(1800);
    let right = inches_string_to_twips(&edit_text(hwnd, ID_RIGHT_BOX)).unwrap_or(1800);
    let gutter = inches_string_to_twips(&edit_text(hwnd, ID_GUTTER_BOX)).unwrap_or(0);

    let landscape = unsafe {
        GetDlgItem(Some(hwnd), ID_LANDSCAPE_RADIO).map(framework::is_checked).unwrap_or(false)
    };
    let facing_pages = unsafe {
        GetDlgItem(Some(hwnd), ID_FACING_CHECK).map(framework::is_checked).unwrap_or(false)
    };

    let paper_index = unsafe {
        let combo = GetDlgItem(Some(hwnd), ID_PAPER_COMBO).unwrap();
        use windows::Win32::UI::WindowsAndMessaging::CB_GETCURSEL;
        SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize
    };
    let (_, mut width, mut height) = PAPER_SIZES.get(paper_index).copied().unwrap_or(("Custom", 0, 0));
    if width == 0 || height == 0 {
        // "Custom" - keep whatever the dialog was opened with, matching
        // C#'s `paper.WidthTwips > 0 ? paper.WidthTwips : Result.Width`.
        width = 0;
        height = 0;
    }

    RESULT.with(|c| *c.borrow_mut() = Some(PageSetupResult {
        margin_top: top, margin_bottom: bottom, margin_left: left, margin_right: right,
        gutter, landscape, facing_pages, width, height,
    }));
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

    #[test]
    fn twips_inches_round_trip() {
        assert_eq!(twips_to_inches_string(1440), "1.00");
        assert_eq!(inches_string_to_twips("1.00"), Some(1440));
        assert_eq!(inches_string_to_twips("1.25"), Some(1800));
        assert_eq!(twips_to_inches_string(1800), "1.25");
    }

    #[test]
    fn paper_sizes_match_the_csharp_original() {
        assert_eq!(PAPER_SIZES[0], ("A4", 11906, 16838));
        assert_eq!(PAPER_SIZES[1], ("Letter", 12240, 15840));
        assert_eq!(PAPER_SIZES[2], ("Legal", 12240, 20160));
        assert_eq!(PAPER_SIZES[3], ("A5", 8391, 11906));
        assert_eq!(PAPER_SIZES[4], ("Custom", 0, 0));
    }

    #[test]
    fn garbage_margin_input_does_not_panic() {
        assert_eq!(inches_string_to_twips("not a number"), None);
        assert_eq!(inches_string_to_twips(""), None);
    }
}
