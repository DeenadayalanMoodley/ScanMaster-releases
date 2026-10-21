//! File > Library > Browse and search: look through an online library (Project Gutenberg to begin with) by
//! category or search, read what a book is about, preview it, and download it into the library folder.
//!
//! The catalogue work is in `crate::library` (and `scanmaster_core::opds`); this is the window around it.
//! Everything slow (loading a page, a book's details, a download) runs on a thread and comes back through
//! a mailbox, so the window never waits on the network.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use scanmaster_core::opds::{Entry, Feed};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MSG, SW_SHOW, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::job_mailbox::{JobGate, Mailbox};
use crate::library::{self, Auth, Catalog};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterLibraryDialogClass";
const WINDOW_TITLE: &str = "Library";

const ID_LIB_LABEL: i32 = 7501;
const ID_LIB: i32 = 7502;
const ID_CAT_LABEL: i32 = 7503;
const ID_CAT: i32 = 7504;
const ID_SEARCH_LABEL: i32 = 7505;
const ID_SEARCH: i32 = 7506;
const ID_GO: i32 = 7507;
const ID_LIST_LABEL: i32 = 7508;
const ID_LIST: i32 = 7509;
const ID_BACK: i32 = 7510;
const ID_NEXT: i32 = 7511;
const ID_DESC_LABEL: i32 = 7512;
const ID_DESC: i32 = 7513;
const ID_STATUS: i32 = 7514;
const ID_PRIMARY: i32 = 7515;
const ID_PREVIEW: i32 = 7516;
const ID_DOWNLOAD: i32 = 7517;
const ID_FOLDER: i32 = 7518;
const ID_ADD: i32 = 7519;
const ID_SIGNIN: i32 = 7520;
const ID_REMOVE: i32 = 7521;
const ID_CLOSE: i32 = 2;

const WM_LIST_DONE: u32 = 0x80C0;
const WM_XFER_PROGRESS: u32 = 0x80C1;
const WM_XFER_DONE: u32 = 0x80C2;
const WM_DETAIL_DONE: u32 = 0x80C3;

/// What was loaded: a page of a catalogue.
struct PageResult {
    /// Which library it is from, and (for a library added by the user) how it says to search.
    catalog: usize,
    search: Option<String>,
    url: String,
    /// Whether the page we were on goes on the Back list.
    push_back: bool,
    feed: Result<Feed, String>,
}

/// What a transfer ended with.
enum Xfer {
    Saved { path: PathBuf, open: bool, result: Result<u64, String>, already: bool },
    Preview { title: String, result: Result<scanmaster_core::Document, String> },
}

static PAGE_JOB: JobGate = JobGate::new();
static PAGE_OUT: Mailbox<(u64, PageResult)> = Mailbox::new();
static DETAIL_JOB: JobGate = JobGate::new();
static DETAIL_OUT: Mailbox<(u64, String, Result<Entry, String>)> = Mailbox::new();
static XFER_JOB: JobGate = JobGate::new();
static XFER_OUT: Mailbox<(u64, Xfer)> = Mailbox::new();
/// How far the download is, in thousandths.
static PROGRESS: AtomicUsize = AtomicUsize::new(0);

/// One row of the results list.
#[derive(Clone)]
struct Item {
    title: String,
    /// Who wrote it (books).
    by: String,
    /// The catalogue page this opens: a category, or a book's own page.
    nav: Option<String>,
    is_book: bool,
    entry: Entry,
}

impl Item {
    fn from_entry(entry: Entry) -> Item {
        let nav = entry.navigation().map(|l| l.href.clone());
        let is_book = entry.is_book() || nav.as_deref().is_some_and(library::is_book_page);
        let mut by = entry.author.clone();
        if by.is_empty() && is_book && !entry.summary.contains('\n') && entry.summary.len() < 120 {
            by = entry.summary.clone();
        }
        Item { title: entry.title.clone(), by, nav, is_book, entry }
    }

    /// What the list says: "Title, by Author" for a book, "Title, a category" for the rest.
    fn row(&self) -> String {
        if self.is_book {
            if self.by.is_empty() { self.title.clone() } else { format!("{}, by {}", self.title, self.by) }
        } else {
            format!("{}, a category", self.title)
        }
    }
}

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static CATALOGS: RefCell<Vec<Catalog>> = const { RefCell::new(Vec::new()) };
    static ITEMS: RefCell<Vec<Item>> = const { RefCell::new(Vec::new()) };
    static CURRENT: RefCell<Option<String>> = const { RefCell::new(None) };
    static NEXT: RefCell<Option<String>> = const { RefCell::new(None) };
    static BACK: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// A book's own page, fetched for its description and formats, by address.
    static DETAILS: RefCell<HashMap<String, Entry>> = RefCell::new(HashMap::new());
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), text);
}

fn status(hwnd: HWND, text: &str) {
    set(hwnd, ID_STATUS, text);
}

/// Said by the screen reader as well as shown: a change in the status line is not read out by itself.
fn tell(hwnd: HWND, text: &str) {
    status(hwnd, text);
    crate::announce_for_screen_reader(text.to_string());
}

fn message(hwnd: HWND, text: &str) {
    status(hwnd, text);
    let _ = crate::show_message_box(hwnd, text, WINDOW_TITLE);
}

pub(crate) fn show_library_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let (hwnd, fresh) = ensure_dialog();
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    if fresh || ITEMS.with(|i| i.borrow().is_empty()) {
        load_category(hwnd);
    }
    framework::focus_control(hwnd, ID_LIST);
}

/// Enter in the results list does what the main button says (open a category, read a book); everywhere
/// else the dialog works as usual.
pub(crate) fn route_library_is_dialog_message(msg: &MSG) -> bool {
    let Some(hwnd) = DIALOG.with(Cell::get) else { return false };
    if msg.message == WM_KEYDOWN && msg.wParam.0 as u16 == VK_RETURN.0 && unsafe { GetFocus() } == item(hwnd, ID_LIST) {
        primary_action(hwnd);
        return true;
    }
    unsafe { IsDialogMessageW(hwnd, msg).as_bool() }
}

fn current_catalog_index(hwnd: HWND) -> usize {
    let i = unsafe { SendMessageW(item(hwnd, ID_LIB), CB_GETCURSEL, None, None).0 };
    i.max(0) as usize
}

fn selected(hwnd: HWND) -> Option<usize> {
    let i = unsafe { SendMessageW(item(hwnd, ID_LIST), LB_GETCURSEL, None, None).0 };
    (i >= 0).then_some(i as usize)
}

fn add_string(list: HWND, message: u32, text: &str) {
    let w = framework::to_wide(text);
    unsafe {
        SendMessageW(list, message, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
    }
}

fn ensure_dialog() -> (HWND, bool) {
    if let Some(h) = DIALOG.with(Cell::get) {
        return (h, false);
    }
    CATALOGS.with(|c| *c.borrow_mut() = library::catalogs());
    let instance = framework::module_handle();
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            610,
            620,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(library) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let list_class = framework::to_wide("LISTBOX");
    let edit_class = framework::to_wide("EDIT");
    let tab = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0;
    let combo_style = tab | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let list_style = tab | 0x0001 | 0x0100 | 0x0020_0000 | 0x0080_0000; // LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | WS_VSCROLL | WS_BORDER

    // Each control straight after its label (a screen reader names it from that); creation order is tab order.
    framework::control(hwnd, instance, &static_class, "&Library:", 0, 12, 14, 90, 18, ID_LIB_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 110, 10, 480, 120, ID_LIB);
    framework::control(hwnd, instance, &static_class, "&Category:", 0, 12, 46, 90, 18, ID_CAT_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 110, 42, 480, 300, ID_CAT);
    framework::control(hwnd, instance, &static_class, "&Search for:", 0, 12, 78, 90, 18, ID_SEARCH_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 110, 74, 370, 22, ID_SEARCH);
    framework::control(hwnd, instance, &button_class, "Sea&rch", framework::DEFAULT_PUSHBUTTON_STYLE, 490, 72, 100, 26, ID_GO);
    framework::control(hwnd, instance, &static_class, "&Books and categories:", 0, 12, 108, 300, 18, ID_LIST_LABEL);
    framework::control(hwnd, instance, &list_class, "", list_style, 12, 128, 578, 150, ID_LIST);
    framework::control(hwnd, instance, &button_class, "&Back", framework::PUSHBUTTON_STYLE, 12, 284, 100, 26, ID_BACK);
    framework::control(hwnd, instance, &button_class, "&Next page", framework::PUSHBUTTON_STYLE, 120, 284, 110, 26, ID_NEXT);
    framework::control(hwnd, instance, &static_class, "&Description:", 0, 12, 318, 300, 18, ID_DESC_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE | tab, 12, 338, 578, 120, ID_DESC);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 464, 578, 36, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Read", framework::PUSHBUTTON_STYLE, 12, 506, 110, 26, ID_PRIMARY);
    framework::control(hwnd, instance, &button_class, "&Preview", framework::PUSHBUTTON_STYLE, 130, 506, 100, 26, ID_PREVIEW);
    framework::control(hwnd, instance, &button_class, "&Download", framework::PUSHBUTTON_STYLE, 238, 506, 100, 26, ID_DOWNLOAD);
    framework::control(hwnd, instance, &button_class, "Library &folder", framework::PUSHBUTTON_STYLE, 346, 506, 130, 26, ID_FOLDER);
    framework::control(hwnd, instance, &button_class, "Add libra&ry…", framework::PUSHBUTTON_STYLE, 12, 540, 130, 26, ID_ADD);
    framework::control(hwnd, instance, &button_class, "Sign &in…", framework::PUSHBUTTON_STYLE, 150, 540, 110, 26, ID_SIGNIN);
    framework::control(hwnd, instance, &button_class, "Remo&ve library", framework::PUSHBUTTON_STYLE, 268, 540, 130, 26, ID_REMOVE);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 490, 506, 100, 26, ID_CLOSE);

    // The libraries, and the first one's categories.
    CATALOGS.with(|c| {
        for cat in c.borrow().iter() {
            add_string(item(hwnd, ID_LIB), CB_ADDSTRING, &cat.name);
        }
    });
    unsafe {
        SendMessageW(item(hwnd, ID_LIB), CB_SETCURSEL, Some(WPARAM(0)), None);
    }
    fill_categories(hwnd);
    DIALOG.with(|c| c.set(Some(hwnd)));
    update_library_buttons(hwnd);
    (hwnd, true)
}

/// The name of the chosen library if the user added it.
fn custom_name(hwnd: HWND) -> Option<String> {
    CATALOGS.with(|c| c.borrow().get(current_catalog_index(hwnd)).filter(|c| c.custom).map(|c| c.name.clone()))
}

/// Sign in and Remove are for the libraries the user added.
fn update_library_buttons(hwnd: HWND) {
    let custom = custom_name(hwnd).is_some();
    framework::set_enabled(hwnd, ID_SIGNIN, custom);
    framework::set_enabled(hwnd, ID_REMOVE, custom);
}

/// The list of libraries changed (one was added or signed in to): show it again, on `select` if given.
fn reload_catalogs(owner: HWND, select: &str) {
    let _ = owner;
    let Some(hwnd) = DIALOG.with(Cell::get) else { return };
    CATALOGS.with(|c| *c.borrow_mut() = library::catalogs());
    let lib = item(hwnd, ID_LIB);
    unsafe {
        SendMessageW(lib, windows::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT, None, None);
    }
    let mut at = 0;
    CATALOGS.with(|c| {
        for (i, cat) in c.borrow().iter().enumerate() {
            add_string(lib, CB_ADDSTRING, &cat.name);
            if cat.name == select {
                at = i;
            }
        }
    });
    unsafe {
        SendMessageW(lib, CB_SETCURSEL, Some(WPARAM(at)), None);
    }
    fill_categories(hwnd);
    update_library_buttons(hwnd);
    load_category(hwnd);
    framework::focus_control(hwnd, ID_LIST);
}

fn remove_library(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let Some(name) = custom_name(hwnd) else { return };
    let text = framework::to_wide(&format!("Remove the library \u{201C}{name}\u{201D} from the list? The books you downloaded from it stay in your library folder."));
    let title = framework::to_wide(WINDOW_TITLE);
    let answer = unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) };
    if answer != IDYES {
        return;
    }
    match library::remove_custom(&name) {
        Ok(()) => {
            reload_catalogs(hwnd, "");
            tell(hwnd, &format!("Removed {name}."));
        }
        Err(e) => message(hwnd, &e),
    }
}

fn fill_categories(hwnd: HWND) {
    let index = current_catalog_index(hwnd);
    let combo = item(hwnd, ID_CAT);
    unsafe {
        SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT, None, None);
    }
    CATALOGS.with(|c| {
        if let Some(cat) = c.borrow().get(index) {
            for (name, _) in &cat.categories {
                add_string(combo, CB_ADDSTRING, name);
            }
        }
    });
    unsafe {
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), None);
    }
}

/// Loads the chosen category.
fn load_category(hwnd: HWND) {
    let lib = current_catalog_index(hwnd);
    let cat = unsafe { SendMessageW(item(hwnd, ID_CAT), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    let url = CATALOGS.with(|c| c.borrow().get(lib).and_then(|c| c.categories.get(cat).map(|(_, u)| u.clone())));
    if let Some(url) = url {
        BACK.with(|b| b.borrow_mut().clear());
        browse(hwnd, url, false);
    }
}

/// Starts loading a catalogue page.
fn browse(hwnd: HWND, url: String, push_back: bool) {
    status(hwnd, "Loading…");
    let job = PAGE_JOB.begin();
    let raw = hwnd.0 as usize;
    let index = current_catalog_index(hwnd);
    let catalog = CATALOGS.with(|c| c.borrow().get(index).cloned());
    let auth = catalog.as_ref().and_then(|c| c.auth_for(&url));
    let wants_search = catalog.as_ref().is_some_and(|c| c.custom && c.search.is_empty());
    std::thread::spawn(move || {
        let feed = library::fetch_feed(&url, auth.as_ref());
        // A library the user added says how to search it on its pages.
        let search = match (&feed, wants_search) {
            (Ok(f), true) => library::search_template(f, auth.as_ref()),
            _ => None,
        };
        PAGE_OUT.post((job, PageResult { catalog: index, search, url, push_back, feed }));
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_LIST_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_page_loaded(hwnd: HWND) {
    while let Some((job, page)) = PAGE_OUT.take() {
        if !PAGE_JOB.is_current(job) {
            continue;
        }
        if let Some(template) = page.search {
            CATALOGS.with(|c| {
                if let Some(cat) = c.borrow_mut().get_mut(page.catalog) {
                    cat.search = template;
                }
            });
        }
        match page.feed {
            Err(e) => {
                tell(hwnd, &e);
            }
            Ok(feed) => {
                if page.push_back {
                    if let Some(previous) = CURRENT.with(|c| c.borrow().clone()) {
                        BACK.with(|b| b.borrow_mut().push(previous));
                    }
                }
                CURRENT.with(|c| *c.borrow_mut() = Some(page.url.clone()));
                NEXT.with(|n| *n.borrow_mut() = feed.next.clone());
                let items: Vec<Item> = feed.entries.into_iter().map(Item::from_entry).collect();
                let list = item(hwnd, ID_LIST);
                unsafe {
                    SendMessageW(list, LB_RESETCONTENT, None, None);
                }
                for it in &items {
                    add_string(list, LB_ADDSTRING, &it.row());
                }
                let count = items.len();
                ITEMS.with(|i| *i.borrow_mut() = items);
                if count > 0 {
                    unsafe {
                        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
                    }
                }
                framework::set_enabled(hwnd, ID_BACK, BACK.with(|b| !b.borrow().is_empty()));
                framework::set_enabled(hwnd, ID_NEXT, NEXT.with(|n| n.borrow().is_some()));
                let more = if NEXT.with(|n| n.borrow().is_some()) { " There are more on the next page." } else { "" };
                let msg = if count == 0 { format!("{}: nothing found.", feed.title) } else { format!("{}: {count} item(s).{more}", feed.title) };
                tell(hwnd, &msg);
                on_selected(hwnd);
            }
        }
    }
}

fn selected_item(hwnd: HWND) -> Option<Item> {
    let i = selected(hwnd)?;
    ITEMS.with(|items| items.borrow().get(i).cloned())
}

/// The book's own page entry once fetched (or the entry itself, when the list already has the formats).
fn book_entry(it: &Item) -> Option<Entry> {
    if it.entry.is_book() {
        return Some(it.entry.clone());
    }
    let url = it.nav.as_ref()?;
    DETAILS.with(|d| d.borrow().get(url).cloned())
}

/// The description text of a book or category.
fn description(it: &Item, detail: Option<&Entry>) -> String {
    let e = detail.unwrap_or(&it.entry);
    let mut lines: Vec<String> = Vec::new();
    if it.is_book {
        if detail.is_none() && it.nav.is_some() && !it.entry.is_book() {
            lines.push(format!("{}{}", it.title, if it.by.is_empty() { String::new() } else { format!(", by {}", it.by) }));
            lines.push("Loading the description…".into());
        } else {
            lines.extend(e.summary.lines().map(str::to_string));
            if !e.author.is_empty() && !e.summary.contains(&e.author) {
                lines.insert(0, format!("Author: {}", e.author));
            }
            if !e.subjects.is_empty() && !e.summary.contains("Subject:") {
                lines.push(format!("Subjects: {}", e.subjects.join("; ")));
            }
            let formats = library::format_choices(e);
            if !formats.is_empty() {
                lines.push(format!("Formats: {}", formats.iter().map(|(n, _, _)| n.as_str()).collect::<Vec<_>>().join("; ")));
            }
            if lines.is_empty() {
                lines.push(e.title.clone());
            }
        }
    } else {
        lines.push(it.title.clone());
        if !e.summary.is_empty() {
            lines.push(e.summary.clone());
        }
        lines.push("Press Enter or Open to see what is in it.".into());
    }
    lines.join("\r\n")
}

fn on_selected(hwnd: HWND) {
    let Some(it) = selected_item(hwnd) else {
        set(hwnd, ID_DESC, "");
        for id in [ID_PRIMARY, ID_PREVIEW, ID_DOWNLOAD] {
            framework::set_enabled(hwnd, id, false);
        }
        return;
    };
    set(hwnd, ID_PRIMARY, if it.is_book { "&Read" } else { "&Open" });
    let busy = RUNNING.with(Cell::get);
    framework::set_enabled(hwnd, ID_PRIMARY, !busy || !it.is_book);
    framework::set_enabled(hwnd, ID_PREVIEW, it.is_book && !busy);
    framework::set_enabled(hwnd, ID_DOWNLOAD, it.is_book && !busy);
    let detail = book_entry(&it);
    set(hwnd, ID_DESC, &description(&it, detail.as_ref()));
    if it.is_book && detail.is_none() {
        if let Some(url) = it.nav.clone() {
            let job = DETAIL_JOB.begin();
            let raw = hwnd.0 as usize;
            let auth = CATALOGS.with(|c| c.borrow().get(current_catalog_index(hwnd)).and_then(|cat| cat.auth_for(&url)));
            std::thread::spawn(move || {
                let result = library::fetch_feed(&url, auth.as_ref()).and_then(|f| f.entries.into_iter().next().ok_or_else(|| "The library has no page for this book.".to_string()));
                DETAIL_OUT.post((job, url, result));
                unsafe {
                    let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_DETAIL_DONE, WPARAM(0), LPARAM(0));
                }
            });
        }
    }
}

fn on_detail_loaded(hwnd: HWND) {
    while let Some((job, url, result)) = DETAIL_OUT.take() {
        if !DETAIL_JOB.is_current(job) {
            continue;
        }
        match result {
            Ok(entry) => {
                DETAILS.with(|d| d.borrow_mut().insert(url.clone(), entry));
                if selected_item(hwnd).and_then(|it| it.nav).as_deref() == Some(url.as_str()) {
                    on_selected(hwnd);
                }
            }
            Err(e) => {
                if selected_item(hwnd).and_then(|it| it.nav).as_deref() == Some(url.as_str()) {
                    set(hwnd, ID_DESC, &format!("The description could not be loaded: {e}"));
                }
            }
        }
    }
}

/// The main button: open a category, or read the book (download it into the library and open it).
fn primary_action(hwnd: HWND) {
    let Some(it) = selected_item(hwnd) else { return };
    if it.is_book {
        start_transfer(hwnd, it, Transfer::Save { open: true });
    } else if let Some(url) = it.nav {
        browse(hwnd, url, true);
    }
}

fn search(hwnd: HWND) {
    let text = framework::get_control_text(item(hwnd, ID_SEARCH));
    let text = text.trim();
    if text.is_empty() {
        status(hwnd, "Type what to search for first.");
        framework::focus_control(hwnd, ID_SEARCH);
        return;
    }
    let index = current_catalog_index(hwnd);
    let url = CATALOGS.with(|c| c.borrow().get(index).and_then(|c| c.search_url(text)));
    match url {
        Some(url) => {
            BACK.with(|b| b.borrow_mut().clear());
            browse(hwnd, url, false);
            framework::focus_control(hwnd, ID_LIST);
        }
        None => status(hwnd, "This library has not said how to search it yet. Open its home page first (choose Home page in Category), or look through its categories."),
    }
}

enum Transfer {
    Save { open: bool },
    Preview,
}

fn start_transfer(hwnd: HWND, it: Item, kind: Transfer) {
    if RUNNING.with(Cell::get) {
        return;
    }
    RUNNING.with(|r| r.set(true));
    let cancel = Arc::new(AtomicBool::new(false));
    CANCEL.with(|c| *c.borrow_mut() = Some(cancel.clone()));
    PROGRESS.store(0, Ordering::SeqCst);
    for id in [ID_PRIMARY, ID_PREVIEW, ID_DOWNLOAD] {
        framework::set_enabled(hwnd, id, false);
    }
    set(hwnd, ID_CLOSE, "&Stop");
    status(hwnd, &format!("Getting “{}”…", it.title));
    let known = book_entry(&it);
    let catalog = CATALOGS.with(|c| c.borrow().get(current_catalog_index(hwnd)).cloned());
    let folder = library::library_folder();
    let cache = crate::app_paths_for_dialogs().map(|p| p.cache_directory()).unwrap_or_else(|_| std::env::temp_dir());
    let job = XFER_JOB.begin();
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let post_progress = || unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_XFER_PROGRESS, WPARAM(0), LPARAM(0));
        };
        let outcome = run_transfer(&it, known, kind, catalog.as_ref(), &folder, &cache, &cancel, &mut |p| {
            PROGRESS.store((p * 1000.0) as usize, Ordering::SeqCst);
            post_progress();
        });
        XFER_OUT.post((job, outcome));
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_XFER_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

/// Finds the book's formats (fetching its page if need be), then saves it or fetches a sample.
#[allow(clippy::too_many_arguments)]
fn run_transfer(it: &Item, known: Option<Entry>, kind: Transfer, catalog: Option<&Catalog>, folder: &std::path::Path, cache: &std::path::Path, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Xfer {
    let fail = |kind: &Transfer, msg: String| match kind {
        Transfer::Save { open } => Xfer::Saved { path: PathBuf::new(), open: *open, result: Err(msg), already: false },
        Transfer::Preview => Xfer::Preview { title: it.title.clone(), result: Err(msg) },
    };
    let entry = match known {
        Some(e) => e,
        None => match it.nav.as_deref().map(|u| library::fetch_feed(u, catalog.and_then(|c| c.auth_for(u)).as_ref())) {
            Some(Ok(feed)) => match feed.entries.into_iter().next() {
                Some(e) => e,
                None => return fail(&kind, "The library has no page for this book.".into()),
            },
            Some(Err(e)) => return fail(&kind, e),
            None => return fail(&kind, "There is nothing to download for this.".into()),
        },
    };
    let acquisitions = entry.acquisitions();
    let chosen = match kind {
        Transfer::Preview => library::preview_link(&entry),
        Transfer::Save { .. } => acquisitions.first().copied(),
    };
    let Some(link) = chosen else {
        let why = if entry.summary.contains("only be borrowed") { "This book can only be borrowed on archive.org; it cannot be downloaded here." } else { "The library offers no file for this book." };
        return fail(&kind, why.into());
    };
    let auth: Option<Auth> = catalog.and_then(|c| c.auth_for(&link.href));
    let ext = scanmaster_core::opds::extension_for(&link.kind, &link.href);
    let mut named = entry.clone();
    if named.title.is_empty() {
        named.title = it.title.clone();
    }
    if named.author.is_empty() {
        named.author = it.by.clone();
    }
    match kind {
        Transfer::Save { open } => {
            let path = library::book_path(folder, &named, ext);
            if path.exists() {
                return Xfer::Saved { path, open, result: Ok(0), already: true };
            }
            let result = library::download(&link.href, &path, cancel, auth.as_ref(), |p| progress(p));
            Xfer::Saved { path, open, result, already: false }
        }
        Transfer::Preview => {
            let dir = cache.join("library-preview");
            let path = dir.join(format!("{}.{ext}", library::safe_name(&named.title)));
            let result = library::download(&link.href, &path, cancel, auth.as_ref(), |p| progress(p)).and_then(|_| {
                let doc = crate::import_document_from_path(&path);
                let _ = std::fs::remove_file(&path);
                let mut doc = doc?;
                library::shorten_for_preview(&mut doc, 80);
                Ok(doc)
            });
            Xfer::Preview { title: named.title, result }
        }
    }
}

fn on_xfer_progress(hwnd: HWND) {
    let p = PROGRESS.load(Ordering::SeqCst) / 10;
    status(hwnd, &format!("Downloading… {p}%"));
}

fn on_xfer_done(hwnd: HWND) {
    RUNNING.with(|r| r.set(false));
    CANCEL.with(|c| *c.borrow_mut() = None);
    set(hwnd, ID_CLOSE, "Close");
    let Some((job, outcome)) = XFER_OUT.take() else { return };
    if !XFER_JOB.is_current(job) {
        return;
    }
    on_selected(hwnd);
    let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
    match outcome {
        Xfer::Saved { path, open, result, already } => match result {
            Err(e) if e == "cancelled" => tell(hwnd, "Stopped."),
            Err(e) => message(hwnd, &e),
            Ok(_) => {
                let what = if already { "Already in your library" } else { "Saved" };
                tell(hwnd, &format!("{what}: {}", path.display()));
                if open {
                    framework::hide_dialog(hwnd);
                    crate::open_document_at_path(owner, path);
                }
            }
        },
        Xfer::Preview { title, result } => match result {
            Err(e) if e == "cancelled" => tell(hwnd, "Stopped."),
            Err(e) => message(hwnd, &format!("The preview could not be made: {e}")),
            Ok(doc) => {
                framework::hide_dialog(hwnd);
                crate::post_new_documents(owner.0 as usize, vec![(doc, format!("Preview: {title}"))], None);
            }
        },
    }
}

/// Opens the library folder in Explorer.
pub(crate) fn open_library_folder() {
    let folder = library::library_folder();
    let _ = std::fs::create_dir_all(&folder);
    let verb = framework::to_wide("open");
    let target = framework::to_wide(&folder.to_string_lossy());
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOW);
    }
}

/// File > Library > Choose library folder: pick where books are kept.
pub(crate) fn choose_library_folder(owner: HWND) {
    if let Some(dir) = super::batch_audio::show_folder_dialog(owner, "Choose the library folder") {
        library::set_library_folder(&dir);
        crate::announce_for_screen_reader(format!("The library folder is now {}", dir.display()));
        let _ = crate::show_message_box(owner, &format!("Books will be kept in\n{}", dir.display()), WINDOW_TITLE);
    }
}

fn close(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        CANCEL.with(|c| {
            if let Some(flag) = c.borrow().as_ref() {
                flag.store(true, Ordering::SeqCst);
            }
        });
        status(hwnd, "Stopping…");
        return;
    }
    PAGE_JOB.cancel();
    DETAIL_JOB.cancel();
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            close(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            const SELCHANGE: u32 = 1; // LBN_SELCHANGE and CBN_SELCHANGE
            const DBLCLK: u32 = 2; // LBN_DBLCLK
            match id {
                ID_GO => search(hwnd),
                ID_LIB if notify == SELCHANGE => {
                    fill_categories(hwnd);
                    update_library_buttons(hwnd);
                    load_category(hwnd);
                }
                ID_CAT if notify == SELCHANGE => load_category(hwnd),
                ID_LIST if notify == SELCHANGE => on_selected(hwnd),
                ID_LIST if notify == DBLCLK => primary_action(hwnd),
                ID_BACK => {
                    if let Some(url) = BACK.with(|b| b.borrow_mut().pop()) {
                        browse(hwnd, url, false);
                    }
                }
                ID_NEXT => {
                    if let Some(url) = NEXT.with(|n| n.borrow().clone()) {
                        browse(hwnd, url, true);
                    }
                }
                ID_PRIMARY => primary_action(hwnd),
                ID_PREVIEW => {
                    if let Some(it) = selected_item(hwnd).filter(|i| i.is_book) {
                        start_transfer(hwnd, it, Transfer::Preview);
                    }
                }
                ID_DOWNLOAD => {
                    if let Some(it) = selected_item(hwnd).filter(|i| i.is_book) {
                        start_transfer(hwnd, it, Transfer::Save { open: false });
                    }
                }
                ID_FOLDER => open_library_folder(),
                ID_ADD => super::library_add::show_add_library_dialog(hwnd, None, reload_catalogs),
                ID_SIGNIN => {
                    if let Some(name) = custom_name(hwnd) {
                        if let Some(existing) = library::custom_catalogs().into_iter().find(|c| c.name == name) {
                            super::library_add::show_add_library_dialog(hwnd, Some(existing), reload_catalogs);
                        }
                    }
                }
                ID_REMOVE => remove_library(hwnd),
                ID_CLOSE => close(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_LIST_DONE => {
            on_page_loaded(hwnd);
            LRESULT(0)
        }
        WM_DETAIL_DONE => {
            on_detail_loaded(hwnd);
            LRESULT(0)
        }
        WM_XFER_PROGRESS => {
            on_xfer_progress(hwnd);
            LRESULT(0)
        }
        WM_XFER_DONE => {
            on_xfer_done(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::opds::Link;

    fn link(rel: &str, kind: &str, href: &str) -> Link {
        Link { rel: rel.into(), kind: kind.into(), href: href.into(), title: String::new(), length: None }
    }

    #[test]
    fn a_book_row_names_its_author_and_a_category_says_so() {
        let book = Entry {
            title: "Tom Sawyer".into(),
            summary: "Mark Twain".into(),
            links: vec![link("subsection", "application/atom+xml;profile=opds-catalog", "https://www.gutenberg.org/ebooks/74.opds")],
            ..Default::default()
        };
        let it = Item::from_entry(book);
        assert!(it.is_book);
        assert_eq!(it.row(), "Tom Sawyer, by Mark Twain");
        let cat = Entry {
            title: "Subjects".into(),
            summary: "One subject heading matches your search.".into(),
            links: vec![link("subsection", "application/atom+xml;profile=opds-catalog", "https://www.gutenberg.org/ebooks/subjects/search.opds/?query=x")],
            ..Default::default()
        };
        let it = Item::from_entry(cat);
        assert!(!it.is_book);
        assert_eq!(it.row(), "Subjects, a category");
    }

    #[test]
    fn a_book_with_files_in_the_list_is_a_book() {
        let e = Entry { title: "X".into(), author: "Y".into(), links: vec![link("http://opds-spec.org/acquisition", "application/epub+zip", "https://x.org/x.epub")], ..Default::default() };
        let it = Item::from_entry(e);
        assert!(it.is_book);
        assert_eq!(it.row(), "X, by Y");
    }

    #[test]
    fn the_description_says_loading_until_the_books_page_arrives() {
        let book = Entry {
            title: "Tom Sawyer".into(),
            summary: "Mark Twain".into(),
            links: vec![link("subsection", "application/atom+xml;profile=opds-catalog", "https://www.gutenberg.org/ebooks/74.opds")],
            ..Default::default()
        };
        let it = Item::from_entry(book);
        assert!(description(&it, None).contains("Loading the description"));
        let detail = Entry {
            title: "Tom Sawyer".into(),
            author: "Twain, Mark".into(),
            summary: "Title: Tom Sawyer\nSummary: A boy on the river.".into(),
            subjects: vec!["Humorous stories".into()],
            links: vec![link("http://opds-spec.org/acquisition", "application/epub+zip", "https://x.org/74.epub")],
            ..Default::default()
        };
        let text = description(&it, Some(&detail));
        assert!(text.starts_with("Author: Twain, Mark\r\nTitle: Tom Sawyer\r\nSummary: A boy on the river."), "{text:?}");
        assert!(text.contains("Subjects: Humorous stories") && text.contains("Formats: EPUB"));
    }

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [
            ID_LIB_LABEL, ID_LIB, ID_CAT_LABEL, ID_CAT, ID_SEARCH_LABEL, ID_SEARCH, ID_GO, ID_LIST_LABEL, ID_LIST, ID_BACK, ID_NEXT, ID_DESC_LABEL, ID_DESC, ID_STATUS,
            ID_PRIMARY, ID_PREVIEW, ID_DOWNLOAD, ID_FOLDER, ID_ADD, ID_SIGNIN, ID_REMOVE, ID_CLOSE,
        ];
        let mut sorted = ids.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        let msgs = [WM_LIST_DONE, WM_XFER_PROGRESS, WM_XFER_DONE, WM_DETAIL_DONE];
        let mut m = msgs.to_vec();
        m.sort();
        m.dedup();
        assert_eq!(m.len(), msgs.len());
    }
}
