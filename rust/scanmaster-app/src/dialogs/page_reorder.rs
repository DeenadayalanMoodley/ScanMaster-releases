//! Page Reorder dialog - real port of `PageReorderDialog.xaml.cs`.
//!
//! Real gap fixed: `Pages > Reorder Pages` used to be two sequential
//! numeric-entry prompts ("Move which page?" / "Move to which position?")
//! with no listbox, no preview of page content, and no way to make
//! multiple moves before committing. This is a genuine reorderable list:
//! a listbox of "Page N - first line" entries plus Move Up/Move Down
//! buttons, tracked purely in-memory (matching the C# `_order` list) so
//! Cancel discards every move with no effect on the real document. OK
//! applies the final permutation to the real document via repeated calls
//! to the existing `page_manager::reorder_page` primitive.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPageReorderDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Reorder Pages";

pub(crate) const PR_ID_LIST: i32 = 5901;
pub(crate) const PR_ID_UP_BTN: i32 = 5902;
pub(crate) const PR_ID_DOWN_BTN: i32 = 5903;
pub(crate) const PR_ID_OK_BTN: i32 = 1;
pub(crate) const PR_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    // Original page index for each label - fixed for the dialog's lifetime.
    static LABELS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    // Current display order: `ORDER[i]` = original page index shown at
    // position `i`. Purely in-memory until OK is clicked.
    static ORDER: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let short: String = s.chars().take(max).collect();
        format!("{short}\u{2026}")
    }
}

/// Extracts the first non-empty trimmed line of the page's text, matching
/// the C# dialog's `firstLine` label logic.
fn page_label(editor: &dyn crate::editor_backend::EditorBackend, offsets: &[i32], page_index: usize) -> String {
    use crate::editor_backend::SelectionRange;
    let start = offsets.get(page_index).copied().unwrap_or(0);
    let end = offsets.get(page_index + 1).copied().unwrap_or_else(|| editor.document_length());
    let text = editor.text_range(SelectionRange { start, end });
    let first_line = text
        .split(['\r', '\n'])
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("(empty)");
    format!("Page {} \u{2014} {}", page_index + 1, truncate(first_line, 40))
}

pub(crate) fn show_page_reorder_dialog(hwnd_owner: HWND) {
    let Some(bridge) = crate::richedit_bridge_clone() else { return };
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let editor = RichEditAdapter(bridge);
    let count = crate::page_manager::page_count(&editor).max(1) as usize;
    let offsets = editor.page_boundary_offsets();

    let labels: Vec<String> = (0..count).map(|i| page_label(&editor, &offsets, i)).collect();
    LABELS.with(|c| *c.borrow_mut() = labels);
    ORDER.with(|c| *c.borrow_mut() = (0..count).collect());

    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    rebuild_list(hwnd, 0);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_page_reorder_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Heightened from 380 - same outer-vs-client-rect mismatch
                // fixed in Bullets & Numbering: a live screenshot showed
                // OK/Cancel clipped against the window's bottom edge.
                CW_USEDEFAULT, CW_USEDEFAULT, 460, 420,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(page reorder) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&Pages:", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 340, 300, PR_ID_LIST);

    framework::control(hwnd, instance, &button_class, "Move &Up", framework::PUSHBUTTON_STYLE, 364, 30, 84, 26, PR_ID_UP_BTN);
    framework::control(hwnd, instance, &button_class, "Move &Down", framework::PUSHBUTTON_STYLE, 364, 62, 84, 26, PR_ID_DOWN_BTN);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 268, 340, 85, 26, PR_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 362, 340, 85, 26, PR_ID_CLOSE_BTN);
}

fn rebuild_list(hwnd: HWND, select_index: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), PR_ID_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        ORDER.with(|order| {
            LABELS.with(|labels| {
                let order = order.borrow();
                let labels = labels.borrow();
                for (i, &orig) in order.iter().enumerate() {
                    let text = format!("{}. {}", i + 1, labels.get(orig).cloned().unwrap_or_default());
                    let wide = framework::to_wide(&text);
                    let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                }
            });
        });
        let count = ORDER.with(|c| c.borrow().len() as i32);
        let sel = select_index.clamp(0, count - 1);
        if count > 0 {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(sel as usize)), Some(LPARAM(0)));
        }
    }
}

fn selected_index(hwnd: HWND) -> Option<usize> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), PR_ID_LIST) else { return None };
        let idx = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if idx < 0 { None } else { Some(idx as usize) }
    }
}

fn do_move_up(hwnd: HWND) {
    let Some(idx) = selected_index(hwnd) else { return };
    if idx == 0 { return; }
    ORDER.with(|c| c.borrow_mut().swap(idx - 1, idx));
    rebuild_list(hwnd, idx as i32 - 1);
}

fn do_move_down(hwnd: HWND) {
    let Some(idx) = selected_index(hwnd) else { return };
    let count = ORDER.with(|c| c.borrow().len());
    if idx + 1 >= count { return; }
    ORDER.with(|c| c.borrow_mut().swap(idx, idx + 1));
    rebuild_list(hwnd, idx as i32 + 1);
}

/// Applies the final in-memory permutation to the real document. Uses the
/// standard insertion-sort-by-target-position decomposition into adjacent
/// single-page moves, reusing the existing `page_manager::reorder_page`
/// primitive rather than duplicating its offset/replace-range logic.
fn apply_order() {
    let Some(bridge) = crate::richedit_bridge_clone() else {
        println!("[scanmaster-app] Pages > Reorder Pages: no bridge, nothing applied");
        return;
    };
    use crate::editor_backend::richedit_adapter::RichEditAdapter;
    let editor = RichEditAdapter(bridge);
    let order = ORDER.with(|c| c.borrow().clone());
    println!("[scanmaster-app] Pages > Reorder Pages: applying order {order:?}");
    let mut current: Vec<usize> = (0..order.len()).collect();
    for (target_index, &desired_original) in order.iter().enumerate() {
        let Some(current_pos) = current.iter().position(|&x| x == desired_original) else { continue };
        if current_pos != target_index {
            println!("[scanmaster-app] Pages > Reorder Pages: reorder_page({}, {})", current_pos + 1, target_index + 1);
            crate::page_manager::reorder_page(&editor, current_pos as i32 + 1, target_index as i32 + 1);
            let val = current.remove(current_pos);
            current.insert(target_index, val);
        }
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                PR_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                PR_ID_UP_BTN => do_move_up(hwnd),
                PR_ID_DOWN_BTN => do_move_down(hwnd),
                PR_ID_OK_BTN => {
                    apply_order();
                    framework::hide_dialog(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
