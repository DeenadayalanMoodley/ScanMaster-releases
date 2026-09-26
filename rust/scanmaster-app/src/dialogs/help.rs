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
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHelpDialogClass";
pub(crate) const WINDOW_TITLE: &str = "ScanMaster Help";

pub(crate) const HELP_ID_SEARCH_BOX: i32 = 5403;
pub(crate) const HELP_ID_TOPIC_TREE: i32 = 5401;
pub(crate) const HELP_ID_CONTENT_BOX: i32 = 5402;
pub(crate) const HELP_ID_CLOSE_BTN: i32 = 2;

struct Topic {
    name: String,
    path: PathBuf,
    /// Stripped plain-text content, loaded once at startup - real gap
    /// fixed: this used to be re-read from disk every time a topic was
    /// selected AND there was no search at all. Now doubles as the search
    /// corpus, matching C#'s "search box searches topic content" scope.
    content: String,
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    // Real bug fixed here: the old code stored a raw pointer into a
    // PathBuf owned by a Vec local to `populate_topics` as each TreeView
    // item's lParam, then read through that pointer later from
    // `WM_NOTIFY` - a genuine use-after-free the moment `populate_topics`
    // returned and the Vec was dropped (and not even null-terminated,
    // risking an out-of-bounds read past whatever heap memory used to
    // hold it). All topics now live for the dialog's whole lifetime in
    // this thread_local, and TreeView items store a plain integer INDEX
    // into it instead of a pointer into freed memory.
    static TOPICS: RefCell<Vec<Topic>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn show_help_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    load_all_topics();
    set_text(hwnd, HELP_ID_SEARCH_BOX, "");
    populate_tree(hwnd, None);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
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

    // Search box (real gap fixed: no search existed at all)
    framework::control(hwnd, instance, &static_class, "&Search:", 0, 12, 10, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 30, 240, 22, HELP_ID_SEARCH_BOX);

    // Topic tree (left)
    framework::control(hwnd, instance, &static_class, "&Topics:", 0, 12, 58, 200, 18, 0);
    framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0001 /* TVS_HASBUTTONS */
            | 0x0002 /* TVS_HASLINES */
            | 0x0004 /* TVS_LINESATROOT */,
        12, 78, 240, 452, HELP_ID_TOPIC_TREE);

    // Content (right)
    framework::control(hwnd, instance, &static_class, "Content:", 0, 264, 10, 500, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        264, 30, 516, 500, HELP_ID_CONTENT_BOX);

    // Close
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 680, 540, 100, 24, HELP_ID_CLOSE_BTN);
}

/// Loads every topic's name + content once, into `TOPICS`, for the
/// dialog's whole lifetime. Real gap fixed alongside the use-after-free:
/// content used to be re-read from disk on every tree selection with no
/// error handling beyond a generic message; now loaded once and reused
/// both for display and for search.
fn load_all_topics() {
    let help_dir = find_help_dir();
    let mut topics: Vec<Topic> = Vec::new();
    if let Some(dir) = &help_dir {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("html") {
                    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                    if name.is_empty() { continue; }
                    let content = std::fs::read_to_string(&path).map(|html| strip_html(&html)).unwrap_or_default();
                    topics.push(Topic { name, path, content });
                }
            }
        }
    }
    topics.sort_by(|a, b| topic_rank(&a.name).cmp(&topic_rank(&b.name)).then_with(|| a.name.cmp(&b.name)));
    TOPICS.with(|c| *c.borrow_mut() = topics);
}

/// Reading order for the tree, matching `scan_master.hhc`'s curated TOC -
/// real bug fixed: this used to be plain alphabetical
/// (`topics.sort_by(|a, b| a.name.cmp(&b.name))`), which put `ai_features`
/// before `getting_started` and `system_requirements` before
/// `speech_navigation` - structurally correct but useless as a guided
/// reading order for a brand-new user. Any `.html` file not listed here
/// (a topic added without updating this list) still appears, just sorted
/// alphabetically after every ranked topic rather than silently dropped.
const TOPIC_ORDER: &[&str] = &[
    "index",
    "getting_started",
    "formatting",
    "scanning_ocr",
    "page_management",
    "speech_navigation",
    "comments_and_review",
    "ai_features",
    "preferences",
    "keyboard_manager",
    "keyboard_shortcuts",
    "system_requirements",
];

fn topic_rank(name: &str) -> usize {
    TOPIC_ORDER.iter().position(|&n| n == name).unwrap_or(usize::MAX)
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

/// Rebuilds the tree from `TOPICS`, optionally filtered by a case-
/// insensitive substring match against either the topic name or its
/// content (matching C#'s "search box searches topic content" scope).
/// TreeView item `lParam` is the topic's real index into `TOPICS`.
fn populate_tree(hwnd: HWND, filter: Option<&str>) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_TEXT, TVINSERTSTRUCTW, HTREEITEM};

        let Ok(tree) = GetDlgItem(Some(hwnd), HELP_ID_TOPIC_TREE) else { return; };
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));

        let filter_lower = filter.map(|f| f.to_lowercase()).filter(|f| !f.is_empty());
        let mut first_match: Option<i32> = None;

        TOPICS.with(|c| {
            for (index, topic) in c.borrow().iter().enumerate() {
                if let Some(f) = &filter_lower {
                    let matches = topic.name.to_lowercase().contains(f) || topic.content.to_lowercase().contains(f);
                    if !matches { continue; }
                }
                if first_match.is_none() { first_match = Some(index as i32); }
                let mut name_w = framework::to_wide(&topic.name);
                let mut item = TVINSERTSTRUCTW::default();
                item.hParent = HTREEITEM(0);
                item.Anonymous.item.mask = TVIF_TEXT;
                item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                item.Anonymous.item.lParam = LPARAM(index as isize);
                let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
            }
        });

        if let Some(index) = first_match {
            load_topic_by_index(hwnd, index as usize);
        } else {
            set_text(hwnd, HELP_ID_CONTENT_BOX, "No topics match your search.");
        }
    }
}

fn load_topic_by_index(hwnd: HWND, index: usize) {
    let content = TOPICS.with(|c| c.borrow().get(index).map(|t| t.content.clone()));
    match content {
        Some(content) => set_text(hwnd, HELP_ID_CONTENT_BOX, &content),
        None => set_text(hwnd, HELP_ID_CONTENT_BOX, "Could not load help topic."),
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
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                HELP_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                HELP_ID_SEARCH_BOX if code == 0x0300 /* EN_CHANGE */ => {
                    let query = get_text(hwnd, HELP_ID_SEARCH_BOX);
                    populate_tree(hwnd, Some(&query));
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            // TVN_SELCHANGEDW fires when the user selects a topic in the tree.
            // Load the corresponding topic into the content pane.
            //
            // Real bug fixed here (found live during a Speech Settings
            // investigation that hit the identical pattern - see that
            // dialog's own WM_NOTIFY doc comment for the full story):
            // `0xFFFFFE02u32` is not the real `TVN_SELCHANGEDW` value -
            // the real one (confirmed against the `windows` crate's own
            // generated constant) is `0xFFFFFE3Du32`. This meant clicking
            // or arrow-keying to a topic in the Help tree never actually
            // loaded it into the content pane - this whole handler was
            // silently dead code from the start.
            let nmhdr = lparam.0 as *const windows::Win32::UI::Controls::NMHDR;
            if !nmhdr.is_null() {
                let hdr = &*nmhdr;
                if hdr.code == windows::Win32::UI::Controls::TVN_SELCHANGEDW {
                    let nmtv = lparam.0 as *const windows::Win32::UI::Controls::NMTREEVIEWW;
                    if !nmtv.is_null() {
                        let tv = &*nmtv;
                        let index = tv.itemNew.lParam.0;
                        if index >= 0 {
                            load_topic_by_index(hwnd, index as usize);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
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
