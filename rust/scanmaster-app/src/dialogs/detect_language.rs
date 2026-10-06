//! Format > Detect Languages with AI: finds which paragraphs are in another
//! language than the document's and marks them with that language (the
//! paragraph language that Format > Language sets), and sets the document
//! language. Screen readers switch voice on these marks, spell checking
//! follows them, and HTML, EPUB, Word, RTF and ScanMaster documents save them.
//!
//! The AI names the main language from a sample, then reads the paragraphs in
//! numbered batches and lists only those in another language - short replies,
//! which keeps it quick even on a local model.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN,
    WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use crate::editor_backend::SelectionRange;
use scanmaster_core::ai::AiCompletionRequest;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDetectLanguageDialogClass";
const WINDOW_TITLE: &str = "Detect Languages with AI";

const ID_SCOPE: i32 = 7301;
const ID_SET_DOC_LANG: i32 = 7302;
const ID_STATUS: i32 = 7303;
const ID_START: i32 = 7304;
const ID_CLOSE: i32 = 2;

const WM_PROGRESS: u32 = 0x8098;
const WM_DONE: u32 = 0x8099;

/// Characters of paragraph text per request, and the most taken from one
/// paragraph (the start of a paragraph shows its language).
const BATCH_CHARS: usize = 3000;
const PARAGRAPH_CHARS: usize = 300;
/// Paragraphs per request (each answer line is a few tokens).
const BATCH_PARAGRAPHS: usize = 40;

static CANCEL: AtomicBool = AtomicBool::new(false);
/// (paragraphs checked, total) for the status line.
static PROGRESS: std::sync::Mutex<(usize, usize)> = std::sync::Mutex::new((0, 0));
static OUTCOME: std::sync::Mutex<Option<Result<Found, String>>> = std::sync::Mutex::new(None);

/// What the AI found: the main language, and (paragraph index, language)
/// for the paragraphs in another one. `complete` is false when stopped.
struct Found {
    main: String,
    foreign: Vec<(usize, String)>,
    complete: bool,
}

/// A paragraph to check: its range and text when the run started.
struct Paragraph {
    start: i32,
    end: i32,
    text: String,
}

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static PARAGRAPHS: RefCell<Vec<Paragraph>> = const { RefCell::new(Vec::new()) };
    static SET_DOC_LANG: Cell<bool> = const { Cell::new(true) };
}

pub(crate) fn show_detect_language_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    if !RUNNING.with(Cell::get) {
        let has_selection = crate::with_active_editor(|e| {
            let s = e.selection();
            s.end > s.start
        })
        .unwrap_or(false);
        let scope = item(hwnd, ID_SCOPE);
        unsafe {
            SendMessageW(scope, CB_RESETCONTENT, None, None);
            for label in ["The whole document", "The selected paragraphs"] {
                let w = framework::to_wide(label);
                SendMessageW(scope, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
            }
            SendMessageW(scope, CB_SETCURSEL, Some(WPARAM(usize::from(has_selection))), None);
        }
        set(hwnd, ID_STATUS, "The AI finds the document's main language and every paragraph written in another one, and marks them.");
    }
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_detect_language_is_dialog_message(msg: &MSG) -> bool {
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
            480,
            250,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(detect language) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003;
    // Each control straight after its label (screen readers name it from that).
    framework::control(hwnd, instance, &static_class, "&Check:", 0, 12, 16, 90, 18, 0);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 110, 14, 346, 120, ID_SCOPE);
    framework::control(hwnd, instance, &button_class, "Also set the &document language", framework::CHECKBOX_STYLE, 12, 48, 300, 20, ID_SET_DOC_LANG);
    framework::set_checked(item(hwnd, ID_SET_DOC_LANG), true);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 80, 444, 70, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Detect", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 166, 110, 26, ID_START);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 356, 166, 100, 26, ID_CLOSE);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), text);
}

fn message(hwnd: HWND, text: &str) {
    set(hwnd, ID_STATUS, text);
    let _ = crate::show_message_box(hwnd, text, WINDOW_TITLE);
}

/// Windows' number for a language tag ("fr" -> neutral French), 0 if unknown.
pub(crate) fn tag_to_lcid(tag: &str) -> i32 {
    const LOCALE_ALLOW_NEUTRAL_NAMES: u32 = 0x0800_0000;
    let w = framework::to_wide(tag.trim());
    let lcid = unsafe { windows::Win32::Globalization::LocaleNameToLCID(PCWSTR(w.as_ptr()), LOCALE_ALLOW_NEUTRAL_NAMES) };
    if lcid != 0 {
        return lcid as i32;
    }
    scanmaster_core::lang_tags::to_lcid(tag).map_or(0, |l| l as i32)
}

/// "French" for "fr" (the tag itself if Windows doesn't know it).
pub(crate) fn language_name(tag: &str) -> String {
    const LOCALE_SENGLISHDISPLAYNAME: u32 = 0x0072;
    let w = framework::to_wide(tag.trim());
    let mut buf = [0u16; 128];
    let n = unsafe { windows::Win32::Globalization::GetLocaleInfoEx(PCWSTR(w.as_ptr()), LOCALE_SENGLISHDISPLAYNAME, Some(&mut buf)) };
    if n > 1 { String::from_utf16_lossy(&buf[..(n - 1) as usize]) } else { tag.to_string() }
}

/// A language tag from the AI's reply, or None ("unknown", prose).
fn clean_tag(reply: &str) -> Option<String> {
    let t = reply.trim().trim_matches(|c: char| c == '"' || c == '`' || c == '*' || c == '.').trim();
    let t = t.split_whitespace().next().unwrap_or("");
    let ok = (2..=11).contains(&t.len())
        && t.split('-').enumerate().all(|(i, part)| {
            if i == 0 { (2..=3).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphabetic()) } else { (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()) }
        });
    (ok && !t.eq_ignore_ascii_case("und")).then(|| t.to_string())
}

/// "3=fr" lines from a batch reply: (paragraph number, tag).
fn parse_foreign(reply: &str) -> Vec<(usize, String)> {
    // Answers come one per line or all on one line ("1=en, 2=fr").
    let re = regex::Regex::new(r"(?:^|[\s,;|])\[?(\d+)\]?\s*[=:]\s*([A-Za-z]{2,3}(?:-[A-Za-z0-9]{2,8})*)\b").unwrap();
    re.captures_iter(reply).filter_map(|c| Some((c[1].parse().ok()?, clean_tag(&c[2])?))).collect()
}

/// Same language, ignoring case and region ("en" and "en-GB").
fn same_language(a: &str, b: &str) -> bool {
    let primary = |t: &str| t.split('-').next().unwrap_or("").to_ascii_lowercase();
    primary(a) == primary(b)
}

fn start(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        return;
    }
    let configured = match crate::ai_tasks::configured_default() {
        Ok(c) => c,
        Err(e) => return message(hwnd, &e),
    };
    let selected_only = unsafe { SendMessageW(item(hwnd, ID_SCOPE), CB_GETCURSEL, None, None).0 } == 1;
    SET_DOC_LANG.with(|c| c.set(framework::is_checked(item(hwnd, ID_SET_DOC_LANG))));

    // Texts come from text_range: one CR per paragraph break, as positions
    // count it (the Qt editor's plain_text has CR LF, which drifted).
    let paragraphs: Vec<Paragraph> = crate::with_active_editor(|editor| {
        let selection = editor.selection();
        let units: Vec<u16> = editor.text_range(SelectionRange { start: 0, end: editor.document_length() }).encode_utf16().collect();
        editor
            .paragraph_style_ranges()
            .into_iter()
            .filter(|(s, e, _)| !selected_only || (*e > selection.start && *s < selection.end.max(selection.start + 1)))
            .map(|(s, e, _)| {
                let (a, b) = ((s.max(0) as usize).min(units.len()), (e.max(0) as usize).min(units.len()));
                Paragraph { start: s, end: e, text: String::from_utf16_lossy(&units[a..b.max(a)]).trim().to_string() }
            })
            .collect()
    })
    .unwrap_or_default();
    // Only paragraphs with words in them say anything about language.
    let checkable: Vec<usize> = (0..paragraphs.len()).filter(|&i| paragraphs[i].text.chars().filter(|c| c.is_alphabetic()).count() >= 3).collect();
    if checkable.is_empty() {
        return message(hwnd, if selected_only { "The selection has no text to check." } else { "The document has no text to check." });
    }
    let texts: Vec<(usize, String)> = checkable.iter().map(|&i| (i, paragraphs[i].text.chars().take(PARAGRAPH_CHARS).collect())).collect();
    PARAGRAPHS.with(|p| *p.borrow_mut() = paragraphs);

    RUNNING.with(|c| c.set(true));
    CANCEL.store(false, Ordering::SeqCst);
    *PROGRESS.lock().unwrap() = (0, texts.len());
    framework::set_enabled(hwnd, ID_START, false);
    set(hwnd, ID_CLOSE, "&Stop");
    set(hwnd, ID_STATUS, &format!("{} ({}) is finding the main language…", configured.provider_name, configured.cfg.model));

    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let post = |msg: u32| unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        };
        let result = detect(&configured, &texts, &|done| {
            PROGRESS.lock().unwrap().0 = done;
            post(WM_PROGRESS);
        });
        *OUTCOME.lock().unwrap() = Some(result);
        post(WM_DONE);
    });
}

fn ask(c: &crate::ai_describe::Configured, system: String, user: String, max_tokens: i64) -> Result<String, String> {
    let provider = crate::ai_providers::get(&c.provider_key).ok_or("Provider not recognised.")?;
    let req = AiCompletionRequest { system_prompt: system, user_prompt: user, temperature: 0.0, max_tokens };
    provider.complete(&req, &c.cfg).map_err(|e| e.to_string())
}

/// The AI work (background thread): main language, then the paragraphs in
/// other languages, batch by batch.
fn detect(c: &crate::ai_describe::Configured, texts: &[(usize, String)], progress: &dyn Fn(usize)) -> Result<Found, String> {
    // A sample spread over the text, not just its opening (a title page or
    // an English preface can open a book in another language).
    let step = (texts.len() / 20).max(1);
    let sample: String = texts.iter().step_by(step).map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n").chars().take(4000).collect();
    let reply = ask(
        c,
        "You identify languages. Reply with only the BCP 47 language tag of the main language of the text, \
         for example en, fr, de, af, zu, pt-BR. No other words."
            .to_string(),
        sample,
        20,
    )?;
    let main = clean_tag(&reply).ok_or_else(|| format!("the AI didn't name a language (it replied \"{}\")", reply.trim()))?;

    let mut foreign = Vec::new();
    let mut done = 0;
    let mut batch: Vec<&(usize, String)> = Vec::new();
    let mut flush = |batch: &mut Vec<&(usize, String)>, foreign: &mut Vec<(usize, String)>| -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        let numbered: String = batch.iter().enumerate().map(|(n, (_, t))| format!("[{}] {}\n", n + 1, t.replace('\n', " "))).collect();
        let name = language_name(&main);
        // Every paragraph is answered: small local models pick out the odd
        // ones far less reliably than they label each one.
        let reply = ask(
            c,
            format!(
                "You identify the language of each numbered paragraph. The document is mainly in {name} ({main}). \
                 For every paragraph write one line: number=tag, where tag is the paragraph's BCP 47 language tag \
                 (for example 1={main} and 2=fr). Look at each paragraph's own words: neighbouring paragraphs are \
                 often in different languages. A paragraph counts as the language most of its words are in; names, \
                 numbers and codes don't decide it. Write nothing else."
            ),
            numbered,
            batch.len() as i64 * 12 + 50,
        )?;
        scanmaster_core::logging::log_debug("DetectLanguage", &format!("batch of {} paragraph(s), reply: {}", batch.len(), reply.chars().take(600).collect::<String>().replace(['\r', '\n'], " | ")));
        for (n, tag) in parse_foreign(&reply) {
            if let Some((index, _)) = n.checked_sub(1).and_then(|k| batch.get(k)) {
                if !same_language(&tag, &main) {
                    foreign.push((*index, tag));
                }
            }
        }
        batch.clear();
        Ok(())
    };
    let mut size = 0;
    for entry in texts {
        if CANCEL.load(Ordering::SeqCst) {
            return Ok(Found { main, foreign, complete: false });
        }
        if (size + entry.1.len() > BATCH_CHARS || batch.len() >= BATCH_PARAGRAPHS) && !batch.is_empty() {
            done += batch.len();
            flush(&mut batch, &mut foreign)?;
            progress(done);
            size = 0;
        }
        size += entry.1.len();
        batch.push(entry);
    }
    if !CANCEL.load(Ordering::SeqCst) {
        done += batch.len();
        flush(&mut batch, &mut foreign)?;
        progress(done);
    }
    let complete = !CANCEL.load(Ordering::SeqCst);
    Ok(Found { main, foreign, complete })
}

/// Marks the paragraphs, clears old marks (complete runs only) and sets the
/// document language. Returns the summary.
fn apply(found: &Found) -> String {
    let set_doc_lang = SET_DOC_LANG.with(Cell::get);
    let marked = PARAGRAPHS.with(|ps| {
        let ps = ps.borrow();
        crate::with_active_editor(|editor| {
            let caret = editor.selection();
            let units: Vec<u16> = editor.text_range(SelectionRange { start: 0, end: editor.document_length() }).encode_utf16().collect();
            let current: Vec<(i32, i32)> = editor.paragraph_style_ranges().into_iter().map(|(s, e, _)| (s, e)).collect();
            let text_at = |s: i32, e: i32| {
                let (a, b) = ((s.max(0) as usize).min(units.len()), (e.max(0) as usize).min(units.len()));
                String::from_utf16_lossy(&units[a..b.max(a)]).trim().to_string()
            };
            // A paragraph where it was, or wherever its text moved to.
            let locate = |p: &Paragraph| -> Option<(i32, i32)> {
                if text_at(p.start, p.end) == p.text {
                    return Some((p.start, p.end));
                }
                current.iter().copied().find(|&(s, e)| text_at(s, e) == p.text)
            };
            // Old marks go first, so paragraphs now found to be in the main
            // language lose a wrong one (only after a complete check).
            if found.complete && !ps.is_empty() {
                let first = ps.first().and_then(locate).map(|r| r.0);
                let last = ps.last().and_then(locate).map(|r| r.1);
                scanmaster_core::logging::log_debug("DetectLanguage", &format!("clearing old marks: first {first:?}, last {last:?}, {} paragraph(s)", ps.len()));
                if let (Some(s), Some(e)) = (first, last) {
                    editor.set_selection(SelectionRange { start: s, end: e.max(s) });
                    editor.set_selection_language(0);
                }
            }
            let mut marked: Vec<String> = Vec::new();
            for (index, tag) in &found.foreign {
                let Some(p) = ps.get(*index) else { continue };
                let lcid = tag_to_lcid(tag);
                let Some((s, e)) = locate(p).filter(|_| lcid != 0) else { continue };
                editor.set_selection(SelectionRange { start: s, end: e });
                editor.set_selection_language(lcid);
                marked.push(tag.clone());
            }
            editor.set_selection(caret);
            if !marked.is_empty() || found.complete {
                editor.mark_dirty();
            }
            marked
        })
        .unwrap_or_default()
    });
    if set_doc_lang {
        crate::with_active_tab_mut(|t| t.document.get_or_insert_with(Default::default).metadata.lang = found.main.clone());
        crate::with_active_editor(|e| e.mark_dirty());
    }

    let mut counts: Vec<(String, usize)> = Vec::new();
    for tag in &marked {
        let name = language_name(tag);
        match counts.iter_mut().find(|(n, _)| *n == name) {
            Some(c) => c.1 += 1,
            None => counts.push((name, 1)),
        }
    }
    let main_name = language_name(&found.main);
    let mut s = if set_doc_lang { format!("Document language set to {main_name}. ") } else { format!("Main language: {main_name}. ") };
    if marked.is_empty() {
        s.push_str("No paragraph is in another language.");
    } else {
        let list: Vec<String> = counts.iter().map(|(n, k)| format!("{n} {k}")).collect();
        s.push_str(&format!("{} paragraph(s) marked as another language: {}.", marked.len(), list.join(", ")));
    }
    if !found.complete {
        s.push_str(" Stopped before the end: the rest of the document wasn't checked.");
    }
    s
}

fn on_done(hwnd: HWND) {
    RUNNING.with(|c| c.set(false));
    framework::set_enabled(hwnd, ID_START, true);
    set(hwnd, ID_CLOSE, "Close");
    let summary = match OUTCOME.lock().unwrap().take() {
        Some(Ok(found)) => apply(&found),
        Some(Err(e)) => format!("The languages could not be detected: {e}"),
        None => return,
    };
    if !DIALOG.with(Cell::get).is_some_and(|d| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(d).as_bool() }) {
        return;
    }
    framework::focus_control(hwnd, ID_START);
    message(hwnd, &summary);
}

fn close(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        CANCEL.store(true, Ordering::SeqCst);
        set(hwnd, ID_STATUS, "Stopping after the current batch…");
        return;
    }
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
            match (wparam.0 & 0xFFFF) as i32 {
                ID_START => start(hwnd),
                ID_CLOSE => close(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_PROGRESS => {
            let (done, total) = *PROGRESS.lock().unwrap();
            set(hwnd, ID_STATUS, &format!("Checked {done} of {total} paragraph(s)…"));
            LRESULT(0)
        }
        WM_DONE => {
            on_done(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::{clean_tag, parse_foreign, same_language};

    #[test]
    fn replies_become_tags_and_paragraph_numbers() {
        assert_eq!(clean_tag(" fr\n"), Some("fr".to_string()));
        assert_eq!(clean_tag("\"pt-BR\"."), Some("pt-BR".to_string()));
        assert_eq!(clean_tag("I think it is English"), None);
        assert_eq!(clean_tag("und"), None);
        assert_eq!(parse_foreign("2=fr\n[5] = af\n7: de-CH\nNONE"), vec![(2, "fr".to_string()), (5, "af".to_string()), (7, "de-CH".to_string())]);
        assert!(parse_foreign("NONE").is_empty());
        // All on one line, as qwen2.5vl answered.
        assert_eq!(
            parse_foreign("1=en, 2=en, 3=fr, 4=en, 5=af, 6=de"),
            vec![(1, "en".to_string()), (2, "en".to_string()), (3, "fr".to_string()), (4, "en".to_string()), (5, "af".to_string()), (6, "de".to_string())]
        );
        assert!(same_language("en", "en-GB"));
        assert!(!same_language("en", "af"));
    }
}
