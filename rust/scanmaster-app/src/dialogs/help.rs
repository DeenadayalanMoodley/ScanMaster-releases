//! Help dialog (Tier 2 item 9 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/HelpDialog.xaml.cs` — a TreeView of
//! help topics on the left, with HTML content rendered on the right.
//! The C# version uses WebView2 for the content pane; this Rust port
//! uses a read-only EDIT control to display the HTML topic content as
//! plain text (the help HTML files are simple enough that their text
//! content is readable without full HTML rendering). A full WebView2
//! integration is the plan's documented "only remaining WebView2 use
//! case" but is deferred until the help viewer is actually needed.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHelpDialogClass";
pub(crate) const WINDOW_TITLE: &str = "ScanMaster Help";

pub(crate) const HELP_ID_TOPIC_TREE: i32 = 5401;
pub(crate) const HELP_ID_CONTENT_BOX: i32 = 5402;
pub(crate) const HELP_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

pub(crate) fn show_help_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_topics(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_help_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_help_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 800, 600,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(help) failed")
        };
        create_help_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_help_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(help_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_help_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let treeview_class = framework::to_wide("SysTreeView32");

    // Topic tree (left)
    framework::control(hwnd, instance, &static_class, "&Topics:", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0001 /* TVS_HASLINES */
            | 0x0002 /* TVS_HASBUTTONS */
            | 0x0004 /* TVS_LINESATROOT */,
        12, 30, 240, 500, HELP_ID_TOPIC_TREE);

    // Content (right)
    framework::control(hwnd, instance, &static_class, "Content:", 0, 264, 10, 500, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::EDIT_STYLE | 0x0008 /* ES_READONLY */ | 0x0040 /* ES_MULTILINE */ | 0x200000 | 0x100000,
        264, 30, 516, 500, HELP_ID_CONTENT_BOX);

    // Close
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 680, 540, 100, 24, HELP_ID_CLOSE_BTN);
}

/// Populate the topic tree from the `help/` directory's HTML files.
fn populate_topics(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_TEXT, TVINSERTSTRUCTW, HTREEITEM};

        let Ok(tree) = GetDlgItem(Some(hwnd), HELP_ID_TOPIC_TREE) else { return; };
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));

        // Find the help directory
        let help_dir = find_help_dir();

        // Enumerate HTML files in the help directory
        let mut topics: Vec<(String, PathBuf)> = Vec::new();
        if let Some(dir) = &help_dir {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for entry in rd.filter_map(|e| e.ok()) {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("html") {
                        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                        if !name.is_empty() {
                            topics.push((name, path));
                        }
                    }
                }
            }
        }
        topics.sort_by(|a, b| a.0.cmp(&b.0));

        for (name, path) in &topics {
            let mut name_w = framework::to_wide(name);
            let mut item = TVINSERTSTRUCTW::default();
            item.hParent = HTREEITEM(0);
            item.Anonymous.item.mask = TVIF_TEXT;
            item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
            item.Anonymous.item.lParam = LPARAM(path.as_os_str().as_encoded_bytes().as_ptr() as isize);
            let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
        }

        // Load the first topic if available
        if let Some((_, path)) = topics.first() {
            load_topic(hwnd, path);
        }
    }
}

fn find_help_dir() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("help"),
        PathBuf::from("../help"),
        PathBuf::from("../../help"),
    ];
    for c in &candidates {
        if c.is_dir() { return Some(c.clone()); }
    }
    None
}

fn load_topic(hwnd: HWND, path: &std::path::Path) {
    if let Ok(html) = std::fs::read_to_string(path) {
        // Strip HTML tags for plain-text display
        let text = strip_html(&html);
        set_text(hwnd, HELP_ID_CONTENT_BOX, &text);
    } else {
        set_text(hwnd, HELP_ID_CONTENT_BOX, "Could not load help topic.");
    }
}

/// Strip HTML tags to produce readable plain text. This is a simple
/// approach — the help files are simple HTML without complex formatting.
fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    // Collapse multiple whitespace
    let mut result = String::with_capacity(out.len());
    let mut prev_ws = false;
    for ch in out.chars() {
        if ch.is_whitespace() {
            if !prev_ws { result.push(' '); }
            prev_ws = true;
        } else {
            result.push(ch);
            prev_ws = false;
        }
    }
    result.trim().to_string()
}

unsafe extern "system" fn help_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                HELP_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                _ => {}
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            // TVN_SELCHANGEDW fires when the user selects a topic in the tree.
            // Load the corresponding HTML file into the content pane.
            let nmhdr = lparam.0 as *const windows::Win32::UI::Controls::NMHDR;
            if !nmhdr.is_null() {
                let hdr = &*nmhdr;
                // TVN_SELCHANGEDW = -0x0FE (code 0xFFFFFF02 as i32 = -2, but
                // the Win32 value is 0xFFFFFE02; check via code field)
                if hdr.code == 0xFFFFFE02u32 /* TVN_SELCHANGEDW */ {
                    let nmtv = lparam.0 as *const windows::Win32::UI::Controls::NMTREEVIEWW;
                    if !nmtv.is_null() {
                        let tv = &*nmtv;
                        let item = &tv.itemNew;
                        // The lParam stores a pointer to the path string's
                        // bytes (set during populate_topics). Reconstruct it.
                        let path_ptr = item.lParam.0 as *const u8;
                        if !path_ptr.is_null() {
                            // Read the null-terminated string
                            let mut len = 0usize;
                            while *path_ptr.add(len) != 0 { len += 1; }
                            let slice = std::slice::from_raw_parts(path_ptr, len);
                            if let Ok(path_str) = std::str::from_utf8(slice) {
                                load_topic(hwnd, std::path::Path::new(path_str));
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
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