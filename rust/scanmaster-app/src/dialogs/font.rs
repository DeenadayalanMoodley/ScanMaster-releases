//! Font dialog (Tier 2 item 6 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/FontDialog.xaml` — font face list,
//! size, bold/italic/underline/strikethrough/superscript/subscript
//! checkboxes, text color + highlight color, preview area. All
//! inputs map to existing `richedit_bridge` methods.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush, EnumFontFamiliesExW, LOGFONTW, FONTENUMPROCW};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterFontDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Font";

pub(crate) const FONT_ID_FONT_LIST: i32 = 3601;
pub(crate) const FONT_ID_SIZE_BOX: i32 = 3602;
pub(crate) const FONT_ID_BOLD: i32 = 3603;
pub(crate) const FONT_ID_ITALIC: i32 = 3604;
pub(crate) const FONT_ID_UNDERLINE: i32 = 3605;
pub(crate) const FONT_ID_STRIKE: i32 = 3606;
pub(crate) const FONT_ID_SUPER: i32 = 3607;
pub(crate) const FONT_ID_SUB: i32 = 3608;
pub(crate) const FONT_ID_COLOR: i32 = 3609;
pub(crate) const FONT_ID_HIGHLIGHT: i32 = 3610;
pub(crate) const FONT_ID_PREVIEW: i32 = 3611;
pub(crate) const FONT_ID_OK_BTN: i32 = 1; // IDOK
pub(crate) const FONT_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_font_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Pre-populate from current selection. Real gap fixed here: this used
    // to skip pre-population entirely (stale comment claimed font
    // name/size weren't available - `ITextFont::GetName`/`GetSize` were
    // already used elsewhere in `richedit_bridge.rs`, just not exposed to
    // dialogs). Mirrors the C# `FontDialog`'s constructor, which seeds
    // every control from the current selection's real formatting.
    if let Some(bridge) = crate::richedit_bridge_clone() {
        use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
        let editor = RichEditAdapter(bridge);
        let name = editor.font_family();
        let size = editor.font_size();
        let bilu = editor.bilu_formatting();
        let sss = editor.super_sub_strike();
        CONTROLS.with(|cell| {
            if let Some(c) = cell.borrow().as_ref() {
                if !name.is_empty() {
                    select_listbox_string(c.font_list, &name);
                }
                framework::set_control_text(c.size_box, &format!("{:.0}", size));
                framework::set_checked(c.bold_check, bilu.bold.unwrap_or(false));
                framework::set_checked(c.italic_check, bilu.italic.unwrap_or(false));
                framework::set_checked(c.underline_check, bilu.underline.unwrap_or(false));
                framework::set_checked(c.strike_check, sss.strikethrough.unwrap_or(false));
                framework::set_checked(c.super_check, sss.superscript.unwrap_or(false));
                framework::set_checked(c.sub_check, sss.subscript.unwrap_or(false));
            }
        });
    }
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_font_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

struct FontControls {
    font_list: HWND,
    size_box: HWND,
    bold_check: HWND,
    italic_check: HWND,
    underline_check: HWND,
    strike_check: HWND,
    super_check: HWND,
    sub_check: HWND,
    color_combo: HWND,
    highlight_combo: HWND,
    preview: HWND,
}

thread_local! {
    static CONTROLS: std::cell::RefCell<Option<FontControls>> = const { std::cell::RefCell::new(None) };
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_font_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 500, 420,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(font) failed")
        };
        create_font_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_font_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(font_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_font_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Font list label
    framework::control(hwnd, instance, &static_class, "&Font:", 0, 12, 10, 200, 18, 0);
    let font_list = framework::control(
        hwnd, instance, &listbox_class, "",
        // Real bug: `0x0080`/`0x1000` were mislabeled LBS_NOTIFY/LBS_SORT
        // (real values 0x0001/0x0002; 0x0080 is LBS_USETABSTOPS, 0x1000 is
        // LBS_DISABLENOSCROLL) - found while fixing the same wrong-constant
        // class in symbol.rs. Harmless here since it didn't blank the
        // list, but selection-change notifications and sorting were both
        // silently not actually happening.
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0002 /* LBS_SORT */ | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 200, 200, FONT_ID_FONT_LIST,
    );
    populate_font_list(font_list);

    // Size
    framework::control(hwnd, instance, &static_class, "&Size:", 0, 220, 10, 60, 18, 0);
    let size_box = framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 220, 30, 60, 22, FONT_ID_SIZE_BOX);

    // Style checkboxes
    let bold_check = framework::control(hwnd, instance, &button_class, "&Bold", framework::CHECKBOX_STYLE, 290, 30, 80, 20, FONT_ID_BOLD);
    let italic_check = framework::control(hwnd, instance, &button_class, "&Italic", framework::CHECKBOX_STYLE, 290, 54, 80, 20, FONT_ID_ITALIC);
    let underline_check = framework::control(hwnd, instance, &button_class, "&Underline", framework::CHECKBOX_STYLE, 290, 78, 80, 20, FONT_ID_UNDERLINE);
    // Widened from 100px - a live screenshot showed "Strikethrough" (13
    // chars, the longest label in this checkbox column) rendering with
    // its final character visibly clipped against the checkbox's right edge.
    let strike_check = framework::control(hwnd, instance, &button_class, "&Strikethrough", framework::CHECKBOX_STYLE, 290, 102, 120, 20, FONT_ID_STRIKE);
    let super_check = framework::control(hwnd, instance, &button_class, "Su&perscript", framework::CHECKBOX_STYLE, 290, 126, 100, 20, FONT_ID_SUPER);
    let sub_check = framework::control(hwnd, instance, &button_class, "Su&bscript", framework::CHECKBOX_STYLE, 290, 150, 100, 20, FONT_ID_SUB);

    // Color
    framework::control(hwnd, instance, &static_class, "Color:", 0, 12, 240, 60, 18, 0);
    let color_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */ | 0x0100 /* CBS_SORT */,
        12, 260, 120, 200, FONT_ID_COLOR);
    populate_combo(color_combo, &["Auto", "Black", "Red", "Blue", "Green", "White", "Gray"]);

    // Highlight
    framework::control(hwnd, instance, &static_class, "Highlight:", 0, 140, 240, 60, 18, 0);
    let highlight_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0002,
        140, 260, 120, 200, FONT_ID_HIGHLIGHT);
    populate_combo(highlight_combo, &["None", "Yellow", "Cyan", "Green", "Pink"]);

    // Preview
    framework::control(hwnd, instance, &static_class, "Preview:", 0, 12, 290, 200, 18, 0);
    let preview = framework::control(hwnd, instance, &edit_class, "The quick brown fox jumps over the lazy dog.",
        framework::MULTILINE_READONLY_STYLE,
        12, 310, 476, 60, FONT_ID_PREVIEW);

    // OK + Close
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 280, 380, 100, 24, FONT_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 388, 380, 100, 24, FONT_ID_CLOSE_BTN);

    CONTROLS.with(|cell| {
        *cell.borrow_mut() = Some(FontControls {
            font_list, size_box, bold_check, italic_check, underline_check,
            strike_check, super_check, sub_check, color_combo, highlight_combo, preview,
        });
    });
}

fn populate_font_list(list: HWND) {
    // Enumerate system fonts via GDI.
    //
    // Real bug fixed here: `enum_font_proc` used to look up the listbox
    // HWND via the `CONTROLS` thread_local, but this function runs from
    // `create_font_controls` BEFORE `CONTROLS` is populated (that happens
    // at the very end of `create_font_controls`, after every control -
    // including the font list itself - has been created). So `CONTROLS`
    // was always empty during enumeration and the font list has never
    // actually had a single item added, ever. Fixed by passing the real
    // listbox HWND straight through as the callback's `LPARAM`, which
    // needs no shared state at all.
    unsafe {
        use windows::Win32::Graphics::Gdi::GetDC;
        let hdc = GetDC(None);
        if hdc.is_invalid() { return; }
        let mut lf = LOGFONTW::default();
        lf.lfCharSet = windows::Win32::Graphics::Gdi::FONT_CHARSET(0); // DEFAULT_CHARSET
        let proc: FONTENUMPROCW = Some(enum_font_proc as unsafe extern "system" fn(*const windows::Win32::Graphics::Gdi::LOGFONTW, *const windows::Win32::Graphics::Gdi::TEXTMETRICW, u32, windows::Win32::Foundation::LPARAM) -> i32);
        let _ = EnumFontFamiliesExW(hdc, &lf, proc, windows::Win32::Foundation::LPARAM(list.0 as isize), 0);
        use windows::Win32::Graphics::Gdi::ReleaseDC;
        let _ = ReleaseDC(None, hdc);
    }
}

unsafe extern "system" fn enum_font_proc(
    lpelf: *const windows::Win32::Graphics::Gdi::LOGFONTW,
    _lpntm: *const windows::Win32::Graphics::Gdi::TEXTMETRICW,
    _font_type: u32,
    lparam: windows::Win32::Foundation::LPARAM,
) -> i32 {
    // Extract face name from LOGFONTW
    let face_name: String = unsafe {
        let lf = &*lpelf;
        String::from_utf16_lossy(&lf.lfFaceName)
            .trim_end_matches('\0')
            .to_string()
    };
    if !face_name.is_empty() && !face_name.starts_with('@') {
        let list = HWND(lparam.0 as *mut std::ffi::c_void);
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_ADDSTRING, LB_FINDSTRINGEXACT};
            use windows::Win32::Foundation::WPARAM;
            let wide = framework::to_wide(&face_name);
            // `LBS_SORT` doesn't dedupe - `EnumFontFamiliesExW` reports
            // one entry per (face, charset, style) combination, so the
            // same face name shows up repeatedly without this guard.
            let existing = SendMessageW(list, LB_FINDSTRINGEXACT, Some(WPARAM(usize::MAX)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            if existing.0 < 0 {
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
    1 // continue enumeration
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn select_listbox_string(list: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_SELECTSTRING};
        let wide = framework::to_wide(text);
        let _ = SendMessageW(list, LB_SELECTSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
    }
}

/// Reads the currently-selected item's text out of a `LISTBOX`. Real bug
/// fixed here: `apply_font` used to read the font name via
/// `framework::get_control_text(font_list)`, which sends `WM_GETTEXT` -
/// meaningless for a `LISTBOX` (it has no window text of its own), so the
/// selected font face was NEVER actually applied on OK, regardless of what
/// was selected.
fn get_selected_listbox_text(list: HWND) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_GETCURSEL, LB_GETTEXT, LB_GETTEXTLEN};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        let idx = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if idx < 0 { return String::new(); }
        let len = SendMessageW(list, LB_GETTEXTLEN, Some(WPARAM(idx as usize)), Some(LPARAM(0))).0;
        if len <= 0 { return String::new(); }
        let mut buf = vec![0u16; len as usize + 1];
        SendMessageW(list, LB_GETTEXT, Some(WPARAM(idx as usize)), Some(LPARAM(buf.as_mut_ptr() as isize)));
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

unsafe extern "system" fn font_wndproc(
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
                FONT_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                FONT_ID_OK_BTN => {
                    apply_font();
                    framework::hide_dialog(hwnd);
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_font() {
    let Some(bridge) = crate::richedit_bridge_clone() else { return };
    let (font_name, size_text, bold, italic, underline, strike, super_, sub) = CONTROLS.with(|cell| {
        cell.borrow().as_ref().map(|c| (
            get_selected_listbox_text(c.font_list),
            framework::get_control_text(c.size_box),
            framework::is_checked(c.bold_check),
            framework::is_checked(c.italic_check),
            framework::is_checked(c.underline_check),
            framework::is_checked(c.strike_check),
            framework::is_checked(c.super_check),
            framework::is_checked(c.sub_check),
        )).unwrap_or_default()
    });
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let backend = RichEditAdapter(bridge);
    if !font_name.is_empty() {
        backend.set_font_family(&font_name);
    }
    if let Ok(size) = size_text.parse::<f64>() {
        backend.set_font_size(size);
    }
    backend.set_bold(bold);
    backend.set_italic(italic);
    backend.set_underline(underline);
    backend.set_strikethrough(strike);
    backend.set_superscript(super_);
    backend.set_subscript(sub);
}