//! Symbol dialog (Tier 3 item 22 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/SymbolDialog.xaml` — a font picker
//! and a grid of Unicode symbols. Selecting a symbol and clicking Insert
//! inserts it at the caret via `richedit_bridge::insert_text_at_caret`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSymbolDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Symbol";

pub(crate) const SYM_ID_FONT_COMBO: i32 = 4501;
pub(crate) const SYM_ID_SYMBOL_LIST: i32 = 4502;
pub(crate) const SYM_ID_CHAR_INFO: i32 = 4503;
pub(crate) const SYM_ID_INSERT_BTN: i32 = 4504;
pub(crate) const SYM_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_symbol_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_symbol_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_symbol_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 500, 440,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(symbol) failed")
        };
        create_symbol_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_symbol_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(symbol_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_symbol_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let listbox_class = framework::to_wide("LISTBOX");

    // Font picker
    framework::control(hwnd, instance, &static_class, "&Font:", 0, 12, 10, 40, 18, 0);
    let font_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        56, 8, 200, 200, SYM_ID_FONT_COMBO);
    populate_font_combo(font_combo);

    // Symbol list
    // Real bug found via a live screenshot: the grid rendered completely
    // blank. Root cause: `0x0010` was labeled LBS_MULTICOLUMN in a
    // comment, but real LBS_MULTICOLUMN is 0x0200 - 0x0010 is actually
    // LBS_OWNERDRAWFIXED, which makes the listbox owner-drawn with no
    // WM_DRAWITEM handler wired up anywhere in this file, so nothing was
    // ever painted. Also fixed two mislabeled LBS_NOTIFY occurrences
    // (real value 0x0001; 0x0080 is LBS_USETABSTOPS, 0x0002 is LBS_SORT -
    // neither wanted here, this list should stay in Unicode order).
    // Label just before the list: a screen reader names the list from it.
    framework::control(hwnd, instance, &static_class, "&Symbols:", 0, 12, 36, 200, 18, 0);
    let symbol_list = framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0200 /* LBS_MULTICOLUMN */,
        12, 56, 476, 318, SYM_ID_SYMBOL_LIST);
    populate_symbols(symbol_list, 0);

    // Char info
    framework::control(hwnd, instance, &static_class, "", 0, 12, 380, 200, 18, SYM_ID_CHAR_INFO);

    // Insert + Close
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 340, 378, 70, 24, SYM_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "&Close", framework::PUSHBUTTON_STYLE, 418, 378, 70, 24, SYM_ID_CLOSE_BTN);
}

fn populate_font_combo(combo: HWND) {
    let fonts = [
        "Segoe UI Symbol", "Wingdings", "Wingdings 2", "Wingdings 3",
        "Symbol", "Webdings", "Arial Unicode MS", "Segoe MDL2 Assets",
        "Times New Roman", "Arial",
    ];
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        for f in &fonts {
            let wide = framework::to_wide(f);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

/// Populate the symbol list with characters from common Unicode ranges.
/// The C# version uses a WrapPanel; we use a multicolumn LISTBOX which
/// gives similar 2-D arrow-key navigation.
fn populate_symbols(list: HWND, _font_index: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));

        // Unicode ranges matching the C# SymbolDialog
        let ranges: &[(u32, u32)] = &[
            (0x0020, 0x00FF),   // Basic Latin + Latin-1 Supplement
            (0x2000, 0x206F),   // General Punctuation
            (0x2190, 0x21FF),   // Arrows
            (0x2200, 0x22FF),   // Mathematical Operators
            (0x2300, 0x23FF),   // Miscellaneous Technical
            (0x2600, 0x26FF),   // Miscellaneous Symbols
            (0x2700, 0x27BF),   // Dingbats
            (0x1F300, 0x1F5FF), // Emoji
        ];

        for &(start, end) in ranges {
            for cp in start..=end {
                if !is_printable(cp) { continue; }
                if let Some(ch) = char::from_u32(cp) {
                    let s = ch.to_string();
                    let wide = framework::to_wide(&s);
                    let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
                }
            }
        }
    }
}

fn is_printable(cp: u32) -> bool {
    // Skip control characters and surrogates
    if cp < 0x20 || (0x7F..=0x9F).contains(&cp) { return false; }
    if (0xD800..=0xDFFF).contains(&cp) { return false; }
    true
}

unsafe extern "system" fn symbol_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                SYM_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SYM_ID_INSERT_BTN => {
                    if let Some(ch) = get_selected_symbol(hwnd) {
                        crate::with_active_editor(|editor| {
                            editor.insert_at_caret(&ch);
                        });
                    }
                }
                SYM_ID_SYMBOL_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    // Update char info
                    if let Some(ch) = get_selected_symbol(hwnd) {
                        let info = format!("U+{:04X}  {}", ch.chars().next().map(|c| c as u32).unwrap_or(0), ch);
                        set_text(hwnd, SYM_ID_CHAR_INFO, &info);
                    }
                }
                SYM_ID_FONT_COMBO if code == 1 /* CBN_SELCHANGE */ => {
                    // Re-populate symbols for the selected font
                    if let Ok(list) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SYM_ID_SYMBOL_LIST) {
                        let font_idx = get_combo_sel(hwnd, SYM_ID_FONT_COMBO);
                        populate_symbols(list, font_idx);
                    }
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_selected_symbol(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        let Ok(list) = GetDlgItem(Some(hwnd), SYM_ID_SYMBOL_LIST) else { return None; };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        if sel < 0 { return None; }
        let mut buf = [0u16; 8];
        let len = SendMessageW(list, LB_GETTEXT, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn get_combo_sel(hwnd: HWND, id: i32) -> usize {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as usize;
        }
    }
    0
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