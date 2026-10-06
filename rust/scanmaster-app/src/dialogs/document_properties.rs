//! File > Document Properties: the document's title, authors, subject
//! (summary), keywords, publisher, ISBN, publication date and language -
//! saved with the document (EPUB and Word files carry them too). "Fill with
//! AI" reads the document's opening and fills them in with the cataloguing
//! prompts from `image_descriptions.json` (see `crate::ai_describe`).

use std::cell::Cell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG,
    SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW,
    WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDocumentPropertiesDialogClass";
const WINDOW_TITLE: &str = "Document Properties";

/// (label, control id, cataloguing field, multi-line)
const FIELDS: [(&str, i32, &str, bool); 8] = [
    ("&Title:", 7101, "title", false),
    ("A&uthors:", 7102, "authors", false),
    ("&Subject (summary):", 7103, "subject", true),
    ("&Keywords:", 7104, "keywords", false),
    ("&Publisher:", 7105, "publisher", false),
    ("&ISBN:", 7106, "isbn", false),
    ("Publication &date:", 7107, "publication_date", false),
    ("&Language:", 7108, "language", false),
];
const ID_STATUS: i32 = 7109;
const ID_FILL_AI: i32 = 7110;
const ID_ONLY_EMPTY: i32 = 7111;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

/// One AI answer arrived: (field index, value or None, error).
const WM_FIELD: u32 = 0x8094;
const WM_FILL_DONE: u32 = 0x8095;
#[allow(clippy::type_complexity)]
static PENDING: std::sync::Mutex<Vec<(usize, Option<String>)>> = std::sync::Mutex::new(Vec::new());
static FILL_RESULT: std::sync::Mutex<Option<Result<usize, String>>> = std::sync::Mutex::new(None);
static FILL_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static FILLING: Cell<bool> = const { Cell::new(false) };
    /// A title that only repeats the file name (or "Untitled"): "Only fill
    /// empty fields" still replaces it, since it isn't a real title.
    static PLACEHOLDER_TITLE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_document_properties_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    load(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_document_properties_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(Cell::get) {
        return h;
    }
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
            560,
            470,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(document properties)")
    };
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let mut y = 12;
    for (label, id, _, multi) in FIELDS {
        // Each box straight after its label (screen readers name it from that).
        framework::control(hwnd, instance, &static_class, label, 0, 12, y + 3, 130, 18, 0);
        let h = if multi { 54 } else { 22 };
        let style = if multi { framework::MULTILINE_STYLE } else { framework::EDIT_STYLE };
        let edit = framework::control(hwnd, instance, &edit_class, "", style, 146, y, 390, h, id);
        if multi {
            framework::disable_tab_capture(edit);
        }
        y += h + 10;
    }
    framework::control(hwnd, instance, &button_class, "Fill with &AI", framework::PUSHBUTTON_STYLE, 12, y + 4, 120, 26, ID_FILL_AI);
    framework::control(hwnd, instance, &button_class, "Only fill &empty fields", framework::CHECKBOX_STYLE, 146, y + 7, 220, 20, ID_ONLY_EMPTY);
    framework::control(hwnd, instance, &static_class, "", 0, 12, y + 40, 524, 34, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 336, y + 80, 90, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 436, y + 80, 100, 26, ID_CANCEL);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), &text.replace("\r\n", "\n").replace('\n', "\r\n"));
}

fn get(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id)).replace("\r\n", "\n").trim().to_string()
}

fn load(hwnd: HWND) {
    let m = crate::with_active_tab(|t| t.document.as_ref().map(|d| d.metadata.clone())).flatten().unwrap_or_default();
    let stem = crate::with_active_tab(|t| t.file_path.clone()).flatten().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()));
    PLACEHOLDER_TITLE.with(|c| *c.borrow_mut() = ["Untitled".to_string()].into_iter().chain(stem).collect());
    for (_, id, field, _) in FIELDS {
        let value = match field {
            "title" => m.title.clone(),
            "authors" => m.author.clone(),
            "subject" => m.subject.clone(),
            "keywords" => m.keywords.clone(),
            "publisher" => m.publisher.clone(),
            "isbn" => m.isbn.clone(),
            "publication_date" => m.publication_date.clone(),
            _ => m.lang.clone(),
        };
        set(hwnd, id, &value);
    }
    framework::set_checked(item(hwnd, ID_ONLY_EMPTY), true);
    set(hwnd, ID_STATUS, "Fill with AI reads the start of the document and fills these in; check them before OK.");
}

/// Empty, or only a stand-in value ScanMaster put there itself.
fn is_placeholder(field: &str, value: &str) -> bool {
    value.is_empty()
        || field == "language" && value == "en"
        || field == "title" && PLACEHOLDER_TITLE.with(|c| c.borrow().iter().any(|p| p.eq_ignore_ascii_case(value)))
}

/// A language name the AI gives ("English") as the tag ScanMaster stores ("en").
fn language_tag(value: &str) -> String {
    const NAMES: &[(&str, &str)] = &[
        ("english", "en"), ("afrikaans", "af"), ("zulu", "zu"), ("xhosa", "xh"), ("sotho", "st"), ("tswana", "tn"), ("french", "fr"),
        ("german", "de"), ("spanish", "es"), ("italian", "it"), ("portuguese", "pt"), ("dutch", "nl"), ("russian", "ru"), ("polish", "pl"),
        ("czech", "cs"), ("danish", "da"), ("swedish", "sv"), ("norwegian", "nb"), ("finnish", "fi"), ("greek", "el"), ("turkish", "tr"),
        ("arabic", "ar"), ("hebrew", "he"), ("hindi", "hi"), ("chinese", "zh"), ("japanese", "ja"), ("korean", "ko"), ("latin", "la"),
    ];
    let v = value.trim();
    NAMES.iter().find(|(n, _)| v.eq_ignore_ascii_case(n) || v.to_ascii_lowercase().starts_with(n)).map_or_else(|| v.to_string(), |(_, t)| (*t).to_string())
}

fn do_ok(hwnd: HWND) {
    let value = |field: &str| FIELDS.iter().find(|f| f.2 == field).map(|f| get(hwnd, f.1)).unwrap_or_default();
    let changed = crate::with_active_tab_mut(|t| {
        let doc = t.document.get_or_insert_with(Default::default);
        let m = &mut doc.metadata;
        let before = m.clone();
        m.title = value("title");
        m.author = value("authors");
        m.subject = value("subject");
        m.keywords = value("keywords");
        m.publisher = value("publisher");
        m.isbn = value("isbn");
        m.publication_date = value("publication_date");
        let lang = language_tag(&value("language"));
        if !lang.is_empty() {
            m.lang = lang;
        }
        *m != before
    })
    .unwrap_or(false);
    if changed {
        crate::with_active_editor(|e| e.mark_dirty());
    }
    framework::hide_dialog(hwnd);
}

fn do_fill(hwnd: HWND) {
    if FILLING.with(Cell::get) {
        return;
    }
    let configured = match crate::ai_tasks::configured_default() {
        Ok(c) => c,
        Err(e) => {
            set(hwnd, ID_STATUS, &e);
            let _ = crate::show_message_box(hwnd, &e, WINDOW_TITLE);
            return;
        }
    };
    // The opening of the document: title page, copyright page, contents.
    let text: String = crate::with_active_editor(|e| e.plain_text()).unwrap_or_default().chars().take(15_000).collect();
    if text.trim().is_empty() {
        let _ = crate::show_message_box(hwnd, "The document is empty.", WINDOW_TITLE);
        return;
    }
    let only_empty = framework::is_checked(item(hwnd, ID_ONLY_EMPTY));
    let wanted: Vec<(usize, &'static str)> = FIELDS.iter().enumerate().filter(|(_, f)| !only_empty || is_placeholder(f.2, &get(hwnd, f.1))).map(|(i, f)| (i, f.2)).collect();
    if wanted.is_empty() {
        let _ = crate::show_message_box(hwnd, "Every field already has a value. Clear \"Only fill empty fields\" to replace them.", WINDOW_TITLE);
        return;
    }
    FILLING.with(|c| c.set(true));
    FILL_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    framework::set_enabled(hwnd, ID_FILL_AI, false);
    set(hwnd, ID_STATUS, &format!("Asking {} ({})…", configured.provider_name, configured.cfg.model));
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let d = crate::ai_describe::descriptions();
        let post = |msg: u32| unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        };
        let mut filled = 0;
        let mut error = None;
        for (index, field) in wanted {
            if FILL_CANCEL.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            match crate::ai_describe::catalogue(&configured, &d, field, &text) {
                Ok(value) => {
                    filled += usize::from(value.is_some());
                    PENDING.lock().unwrap().push((index, value));
                    post(WM_FIELD);
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
        }
        *FILL_RESULT.lock().unwrap() = Some(match error {
            Some(e) if filled == 0 => Err(e),
            _ => Ok(filled),
        });
        post(WM_FILL_DONE);
    });
}

fn on_field(hwnd: HWND) {
    let items: Vec<_> = std::mem::take(&mut *PENDING.lock().unwrap());
    for (index, value) in items {
        let (label, id, field, _) = FIELDS[index];
        let name = label.replace('&', "").trim_end_matches(':').to_string();
        match value {
            Some(v) => {
                let v = if field == "language" { language_tag(&v) } else { v };
                set(hwnd, id, &v);
                set(hwnd, ID_STATUS, &format!("{name}: filled."));
            }
            None => set(hwnd, ID_STATUS, &format!("{name}: not found in the document.")),
        }
    }
}

fn on_fill_done(hwnd: HWND) {
    on_field(hwnd);
    FILLING.with(|c| c.set(false));
    framework::set_enabled(hwnd, ID_FILL_AI, true);
    if !DIALOG.with(Cell::get).is_some_and(|d| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(d).as_bool() }) {
        return;
    }
    framework::focus_control(hwnd, FIELDS[0].1);
    let message = match FILL_RESULT.lock().unwrap().take() {
        Some(Ok(n)) => format!("Filled {n} field(s). Check them, then press OK to keep them."),
        Some(Err(e)) => format!("The AI could not fill the fields: {e}"),
        None => return,
    };
    set(hwnd, ID_STATUS, &message);
    let _ = crate::show_message_box(hwnd, &message, WINDOW_TITLE);
}

fn close(hwnd: HWND) {
    FILL_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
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
        WM_FIELD => {
            on_field(hwnd);
            LRESULT(0)
        }
        WM_FILL_DONE => {
            on_fill_done(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_OK => do_ok(hwnd),
                ID_CANCEL => close(hwnd),
                ID_FILL_AI => do_fill(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::language_tag;

    #[test]
    fn language_names_become_tags() {
        assert_eq!(language_tag("English"), "en");
        assert_eq!(language_tag("english (US)"), "en");
        assert_eq!(language_tag("Afrikaans"), "af");
        assert_eq!(language_tag("en-GB"), "en-GB");
    }
}
