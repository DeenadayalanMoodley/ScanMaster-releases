//! Tools > Compare OCR Results: reads the current page with two or more OCR
//! engines, shows each result (engine, time, confidence), lists the lines
//! where they differ ("line 4: Tesseract says X, PaddleOCR says Y"), and lets
//! the user put one result on the page. "Ask AI About These Results" sends
//! only the recognised text (never the page picture) to the provider set for
//! the "Comparing OCR results" job in Preferences > AI Tasks, after saying
//! exactly what is sent and to whom and asking, with No as the default. The
//! answer is shown, spoken and can be copied; it never changes the page.

use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, MessageBoxW, PostMessageW, RegisterClassW, SendMessageW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, IDYES, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MSG, SW_SHOW,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use scanmaster_core::ocr_compare::{self as occ, EngineRun};

use super::framework;
use crate::ocr_compare::{self as engines, Candidate};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterOcrCompareDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Compare OCR Results";

const ID_ENGINES_LABEL: i32 = 7101;
const ID_ENGINE_FIRST: i32 = 7102; // 7102..=7107, one per engine
const ID_COMPARE: i32 = 7108;
const ID_RESULTS_LABEL: i32 = 7109;
const ID_RESULTS: i32 = 7110;
const ID_TEXT_LABEL: i32 = 7111;
const ID_TEXT: i32 = 7112;
const ID_DIFFS_LABEL: i32 = 7113;
const ID_DIFFS: i32 = 7114;
const ID_ANSWER_LABEL: i32 = 7115;
const ID_ANSWER: i32 = 7116;
const ID_STATUS: i32 = 7117;
const ID_USE: i32 = 7118;
const ID_ASK: i32 = 7119;
const ID_COPY: i32 = 7120;
const ID_PROVIDER_LABEL: i32 = 7121;
const ID_PROVIDER: i32 = 7122;
const ID_MODEL_LABEL: i32 = 7123;
const ID_MODEL: i32 = 7124;
const ID_CLOSE: i32 = 2;

const WM_COMPARE_DONE: u32 = 0x8100;
const WM_ASK_DONE: u32 = 0x8101;

const LBN_SELCHANGE: u16 = 1;
const ENGINE_COUNT: usize = 6;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CANDIDATES: std::cell::RefCell<Vec<Candidate>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The page being compared: its index and picture.
    static PAGE: std::cell::RefCell<Option<(usize, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
    /// The results now shown, and the differences found.
    static RUNS: std::cell::RefCell<Vec<EngineRun>> = const { std::cell::RefCell::new(Vec::new()) };
    static DIFFS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The provider keys in the AI provider list, in order.
    static PROVIDER_KEYS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

static RESULT: Mutex<Option<Vec<EngineRun>>> = Mutex::new(None);
static ANSWER: Mutex<Option<Result<(String, String), String>>> = Mutex::new(None);
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn show_ocr_compare_dialog(owner: HWND) {
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    let Some(page) = crate::page_source::current_page_image() else {
        let _ = crate::show_message_box(owner, "This page has no picture to read. Compare OCR Results needs a scanned or imported page, or a picture at the cursor.", WINDOW_TITLE);
        return;
    };
    PAGE.with(|c| *c.borrow_mut() = Some(page));
    RUNS.with(|r| r.borrow_mut().clear());
    DIFFS.with(|r| r.borrow_mut().clear());
    let hwnd = ensure_dialog();
    reset(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_ocr_compare_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                660,
                632,
                OWNER.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(compare OCR) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let list_class = framework::to_wide("LISTBOX");
    let list_style = WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0020_0000 /* WS_VSCROLL */ | 0x0080_0000 /* WS_BORDER */;
    // Each control straight after its label, in tab order.
    framework::control(hwnd, instance, &static_class, "Engines to compare (choose two or more):", 0, 12, 12, 620, 18, ID_ENGINES_LABEL);
    for (i, c) in engines::candidates().iter().enumerate() {
        let (x, y) = if i < 3 { (12, 34 + 22 * i as i32) } else { (330, 34 + 22 * (i as i32 - 3)) };
        framework::control(hwnd, instance, &button_class, &c.label, framework::CHECKBOX_STYLE, x, y, 300, 20, ID_ENGINE_FIRST + i as i32);
    }
    framework::control(hwnd, instance, &button_class, "&Compare", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 104, 110, 26, ID_COMPARE);
    framework::control(hwnd, instance, &static_class, "&Results (engine, time, confidence):", 0, 12, 138, 620, 18, ID_RESULTS_LABEL);
    framework::control(hwnd, instance, &list_class, "", list_style, 12, 156, 628, 60, ID_RESULTS);
    framework::control(hwnd, instance, &static_class, "Te&xt from the selected result:", 0, 12, 222, 620, 18, ID_TEXT_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, 12, 240, 628, 66, ID_TEXT);
    framework::control(hwnd, instance, &static_class, "&Differences between the results:", 0, 12, 312, 620, 18, ID_DIFFS_LABEL);
    framework::control(hwnd, instance, &list_class, "", list_style, 12, 330, 628, 60, ID_DIFFS);
    framework::control(hwnd, instance, &static_class, "AI an&swer:", 0, 12, 396, 620, 18, ID_ANSWER_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, 12, 414, 628, 56, ID_ANSWER);
    // The AI that "Ask AI" uses: its provider and model, each straight after its label.
    let combo_class = framework::to_wide("COMBOBOX");
    framework::control(hwnd, instance, &static_class, "AI pro&vider:", 0, 12, 480, 90, 18, ID_PROVIDER_LABEL);
    framework::control(hwnd, instance, &combo_class, "", WS_TABSTOP.0 | 0x0003 | 0x0020_0000, 106, 476, 190, 300, ID_PROVIDER);
    framework::control(hwnd, instance, &static_class, "Mod&el:", 0, 306, 480, 50, 18, ID_MODEL_LABEL);
    framework::control(hwnd, instance, &combo_class, "", WS_TABSTOP.0 | 0x0002 | 0x0040 | 0x0020_0000, 358, 476, 282, 300, ID_MODEL);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 508, 628, 34, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Use This Result", framework::PUSHBUTTON_STYLE, 12, 548, 130, 26, ID_USE);
    framework::control(hwnd, instance, &button_class, "&Ask AI About These Results...", framework::PUSHBUTTON_STYLE, 150, 548, 210, 26, ID_ASK);
    framework::control(hwnd, instance, &button_class, "Cop&y Answer", framework::PUSHBUTTON_STYLE, 368, 548, 120, 26, ID_COPY);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 540, 548, 100, 26, ID_CLOSE);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), &text.replace("\r\n", "\n").replace('\n', "\r\n"));
}

fn set_status(hwnd: HWND, text: &str) {
    set_text(hwnd, ID_STATUS, text);
}

fn fail(hwnd: HWND, text: &str) {
    set_status(hwnd, text);
    let _ = crate::show_message_box(hwnd, text, WINDOW_TITLE);
}

fn saved_choice() -> Vec<String> {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.ocr_compare_engines")).unwrap_or_default().split('|').map(str::to_string).collect()
}

/// Fresh start each time the dialog opens: engines (the last choice, or the
/// local ones), nothing compared yet.
fn reset(hwnd: HWND) {
    let candidates = engines::candidates();
    let saved = saved_choice();
    let first_use = saved.iter().all(|s| s.is_empty());
    let mut local_chosen = 0;
    let mut reasons = Vec::new();
    for (i, c) in candidates.iter().enumerate().take(ENGINE_COUNT) {
        let cb = item(hwnd, ID_ENGINE_FIRST + i as i32);
        let usable = c.unavailable.is_none();
        let label = if usable { c.label.clone() } else { format!("{} - not available", c.label.replace(" (online)", "")) };
        framework::set_control_text(cb, &label);
        framework::enable_control(cb, usable);
        let on = usable && if first_use { !c.online && { local_chosen += 1; local_chosen <= 3 } } else { saved.contains(&c.name) };
        framework::set_checked(cb, on);
        if let Some(why) = &c.unavailable {
            reasons.push(why.clone());
        }
    }
    CANDIDATES.with(|c| *c.borrow_mut() = candidates);
    for id in [ID_RESULTS, ID_DIFFS] {
        unsafe {
            let _ = SendMessageW(item(hwnd, id), LB_RESETCONTENT, None, None);
        }
    }
    for id in [ID_TEXT, ID_ANSWER] {
        set_text(hwnd, id, "");
    }
    set_text(hwnd, ID_DIFFS_LABEL, "&Differences between the results:");
    let note = if reasons.is_empty() { String::new() } else { format!(" Not available: {}", reasons.join(" ")) };
    set_status(hwnd, &format!("Choose two or more engines, then Compare. Online engines send the page picture to that service.{note}"));
    enable_result_buttons(hwnd, false);
    fill_providers(hwnd);
}

/// The AI provider list: those with a key, with the one set for this job (Preferences > AI Tasks) chosen,
/// and its model in the Model box.
fn fill_providers(hwnd: HWND) {
    use crate::ai_tasks::AiTask;
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let keys: Vec<String> = crate::api_keys::configured_ai_providers(&db).into_iter().map(str::to_string).collect();
    let (wanted, model) = crate::ai_tasks::resolve(&db, AiTask::Compare);
    let list = item(hwnd, ID_PROVIDER);
    unsafe {
        let _ = SendMessageW(list, CB_RESETCONTENT, None, None);
        for k in &keys {
            let name = crate::ai_providers::get(k).map(|p| p.display_name().to_string()).unwrap_or_else(|| k.clone());
            let w = framework::to_wide(&name);
            let _ = SendMessageW(list, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let index = keys.iter().position(|k| *k == wanted).unwrap_or(0);
        let _ = SendMessageW(list, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    let chosen = keys.get(unsafe { SendMessageW(list, CB_GETCURSEL, None, None).0 }.max(0) as usize).cloned().unwrap_or_default();
    PROVIDER_KEYS.with(|p| *p.borrow_mut() = keys);
    fill_models(hwnd, &chosen);
    if chosen == wanted {
        framework::set_control_text(item(hwnd, ID_MODEL), &model);
    }
}

/// The Model box for `provider`: its models, and the one chosen for it on the AI page.
fn fill_models(hwnd: HWND, provider: &str) {
    let combo = item(hwnd, ID_MODEL);
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for m in super::ai_tasks_page::models_offered(crate::ai_tasks::AiTask::Compare, provider) {
            let w = framework::to_wide(&m);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    let own = crate::preferences_db_for_dialogs().map(|db| crate::ai_tasks::provider_model(&db, provider)).unwrap_or_default();
    framework::set_control_text(combo, &own);
}

fn chosen_provider(hwnd: HWND) -> String {
    let i = unsafe { SendMessageW(item(hwnd, ID_PROVIDER), CB_GETCURSEL, None, None).0 };
    if i < 0 { return String::new(); }
    PROVIDER_KEYS.with(|p| p.borrow().get(i as usize).cloned()).unwrap_or_default()
}

fn enable_result_buttons(hwnd: HWND, on: bool) {
    framework::enable_disable(hwnd, &[ID_USE, ID_ASK], on);
}

fn chosen(hwnd: HWND) -> Vec<Candidate> {
    CANDIDATES.with(|c| {
        c.borrow().iter().enumerate().filter(|(i, c)| c.unavailable.is_none() && framework::is_checked(item(hwnd, ID_ENGINE_FIRST + *i as i32))).map(|(_, c)| c.clone()).collect()
    })
}

fn do_compare(hwnd: HWND) {
    if BUSY.load(std::sync::atomic::Ordering::SeqCst) {
        return fail(hwnd, "Still reading the page. Please wait.");
    }
    let picked = chosen(hwnd);
    if picked.len() < 2 {
        return fail(hwnd, "Choose two or more engines to compare.");
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting("prefs.ocr_compare_engines", &picked.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join("|"));
    }
    let Some((_, png)) = PAGE.with(|p| p.borrow().clone()) else { return };
    let lang = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.ocr_lang")).filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "en".to_string());
    let online: Vec<String> = picked.iter().filter(|c| c.online).map(|c| c.name.clone()).collect();
    if !online.is_empty() {
        let text = format!("The picture of this page will be sent to {} to be read. Continue?", online.join(" and "));
        if !yes_no(hwnd, &text) {
            set_status(hwnd, "Nothing was sent.");
            return;
        }
    }
    BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
    framework::enable_disable(hwnd, &[ID_COMPARE], false);
    enable_result_buttons(hwnd, false);
    set_status(hwnd, &format!("Reading the page with {} engines. Please wait.", picked.len()));
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let runs: Vec<EngineRun> = picked.iter().map(|c| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| engines::run(c, &png, &lang))).unwrap_or_else(|_| EngineRun {
            name: c.name.clone(),
            seconds: 0.0,
            confidence: None,
            text: String::new(),
            error: Some("The engine stopped unexpectedly.".into()),
        })).collect();
        unsafe { windows::Win32::System::Com::CoUninitialize() };
        *RESULT.lock().unwrap() = Some(runs);
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_COMPARE_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn add_line(list: HWND, text: &str) {
    let w = framework::to_wide(text);
    unsafe {
        let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
    }
}

fn on_compare_done(hwnd: HWND) {
    BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    framework::enable_disable(hwnd, &[ID_COMPARE], true);
    let Some(runs) = RESULT.lock().unwrap().take() else { return };
    let diffs = occ::differences(&runs);
    let ok = runs.iter().filter(|r| r.error.is_none()).count();
    let results = item(hwnd, ID_RESULTS);
    unsafe {
        let _ = SendMessageW(results, LB_RESETCONTENT, None, None);
    }
    for r in &runs {
        add_line(results, &r.describe());
    }
    let list = item(hwnd, ID_DIFFS);
    unsafe {
        let _ = SendMessageW(list, LB_RESETCONTENT, None, None);
    }
    let reference = runs.iter().find(|r| r.error.is_none()).map(|r| r.name.clone()).unwrap_or_default();
    if ok < 2 {
        add_line(list, "Fewer than two engines read the page, so there is nothing to compare.");
    } else if diffs.is_empty() {
        add_line(list, "No differences: the engines read the same lines.");
    }
    for d in &diffs {
        add_line(list, d);
    }
    set_text(hwnd, ID_DIFFS_LABEL, &format!("&Differences between the results (line numbers follow {reference}):"));
    unsafe {
        let _ = SendMessageW(results, LB_SETCURSEL, Some(WPARAM(0)), None);
        let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), None);
    }
    RUNS.with(|r| *r.borrow_mut() = runs);
    DIFFS.with(|d| *d.borrow_mut() = diffs.clone());
    show_selected_text(hwnd);
    enable_result_buttons(hwnd, ok >= 1);
    let failed = RUNS.with(|r| r.borrow().len()) - ok;
    let summary = format!(
        "Compared {} engine{}{}: {}.",
        ok,
        if ok == 1 { "" } else { "s" },
        if failed > 0 { format!(", {failed} failed") } else { String::new() },
        if ok < 2 { "nothing to compare".to_string() } else if diffs.is_empty() { "no differences".to_string() } else { format!("{} difference{}", diffs.len(), if diffs.len() == 1 { "" } else { "s" }) },
    );
    set_status(hwnd, &summary);
    set_text(hwnd, ID_RESULTS_LABEL, &format!("&Results - {summary}"));
    framework::focus_control(hwnd, ID_RESULTS);
}

fn selected_run(hwnd: HWND) -> Option<EngineRun> {
    let i = unsafe { SendMessageW(item(hwnd, ID_RESULTS), LB_GETCURSEL, None, None).0 };
    if i < 0 {
        return None;
    }
    RUNS.with(|r| r.borrow().get(i as usize).cloned())
}

fn show_selected_text(hwnd: HWND) {
    match selected_run(hwnd) {
        Some(r) => match &r.error {
            Some(e) => set_text(hwnd, ID_TEXT, &format!("{} gave no text: {e}", r.name)),
            None => set_text(hwnd, ID_TEXT, &r.text),
        },
        None => set_text(hwnd, ID_TEXT, ""),
    }
}

fn yes_no(hwnd: HWND, text: &str) -> bool {
    let t = framework::to_wide(text);
    let title = framework::to_wide(WINDOW_TITLE);
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(t.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES }
}

fn do_use(hwnd: HWND) {
    let Some(run) = selected_run(hwnd) else { return fail(hwnd, "Choose a result in the Results list first.") };
    if run.error.is_some() || run.text.trim().is_empty() {
        return fail(hwnd, &format!("{} gave no text, so there is nothing to use.", run.name));
    }
    if crate::read_only_active() {
        return fail(hwnd, "This document is read only, so its text can't be changed. Turn off Edit > Read Only first.");
    }
    let Some((index, _)) = PAGE.with(|p| p.borrow().clone()) else { return };
    if crate::page_source::replace_page_text(index, &run.text) {
        let msg = format!("Page {} now has the text read by {}.", index + 1, run.name);
        set_status(hwnd, &msg);
        let _ = crate::show_message_box(hwnd, &format!("{msg} You can undo this with Edit > Undo."), WINDOW_TITLE);
    } else {
        fail(hwnd, "The page is no longer there, so its text was not changed.");
    }
}

/// "Ask AI About These Results": says what is sent and to whom, asks (No is the default), then asks.
fn do_ask(hwnd: HWND) {
    if BUSY.load(std::sync::atomic::Ordering::SeqCst) {
        return fail(hwnd, "Still waiting. Please wait.");
    }
    let runs = RUNS.with(|r| r.borrow().clone());
    let diffs = DIFFS.with(|d| d.borrow().clone());
    if !runs.iter().any(|r| r.error.is_none()) {
        return fail(hwnd, "There is no recognised text to ask about yet. Compare first.");
    }
    // The provider and model shown in the window are the ones used (and are kept for this job).
    let provider = chosen_provider(hwnd);
    let model = framework::get_control_text(item(hwnd, ID_MODEL)).trim().to_string();
    if provider.is_empty() {
        return fail(hwnd, "No AI provider has a key yet. Add one in Tools > Preferences > API Keys.");
    }
    let configured = match crate::ai_tasks::configured_for(&provider, &model, "Comparing OCR results") {
        Ok(c) => c,
        Err(e) => return fail(hwnd, &e),
    };
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(&crate::ai_tasks::provider_setting(crate::ai_tasks::AiTask::Compare), &provider);
        let _ = db.set_setting(&crate::ai_tasks::model_setting(crate::ai_tasks::AiTask::Compare), &model);
    }
    let (request, cut) = occ::ai_request(&runs, &diffs);
    let names: Vec<String> = runs.iter().filter(|r| r.error.is_none()).map(|r| r.name.clone()).collect();
    let local = configured.provider_key == scanmaster_core::ai::provider_keys::OLLAMA;
    let to = if local { format!("{} ({}), which runs on your own computer or the host set in Preferences", configured.provider_name, configured.cfg.model) } else { format!("{} (model {})", configured.provider_name, configured.cfg.model) };
    let question = format!(
        "Send this to {to}?\n\nWhat is sent: the text that {} read (with each engine's name, time and confidence) and the lines where they differ - {} characters{}.\n\nWhat is not sent: the picture of the page, and nothing else from your document.\n\nThe answer is only shown, spoken and offered for copying. It will not change your text.",
        names.join(", "),
        request.chars().count(),
        if cut { format!(", cut at {} characters: the rest of the text is left out", occ::AI_LIMIT) } else { String::new() },
    );
    if !yes_no(hwnd, &question) {
        set_status(hwnd, "Nothing was sent.");
        let _ = crate::show_message_box(hwnd, "Nothing was sent.", WINDOW_TITLE);
        return;
    }
    BUSY.store(true, std::sync::atomic::Ordering::SeqCst);
    enable_result_buttons(hwnd, false);
    framework::enable_disable(hwnd, &[ID_COMPARE], false);
    set_status(hwnd, &format!("Asking {}. Please wait.", configured.provider_name));
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let provider = crate::ai_providers::get(&configured.provider_key);
        let result = match provider {
            Some(p) => {
                let req = scanmaster_core::ai::AiCompletionRequest { system_prompt: occ::AI_SYSTEM.to_string(), user_prompt: request, temperature: 0.2, max_tokens: 1500 };
                p.complete(&req, &configured.cfg).map(|a| (configured.provider_name.clone(), a.trim().to_string()))
            }
            None => Err("The AI provider isn't recognised.".to_string()),
        };
        *ANSWER.lock().unwrap() = Some(result);
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_ASK_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_ask_done(hwnd: HWND) {
    BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    framework::enable_disable(hwnd, &[ID_COMPARE], true);
    enable_result_buttons(hwnd, true);
    let Some(result) = ANSWER.lock().unwrap().take() else { return };
    match result {
        Ok((provider, answer)) if !answer.is_empty() => {
            set_text(hwnd, ID_ANSWER_LABEL, &format!("AI an&swer (from {provider}):"));
            set_text(hwnd, ID_ANSWER, &answer);
            set_status(hwnd, &format!("{provider} answered. Your text was not changed."));
            framework::focus_control(hwnd, ID_ANSWER);
            crate::speech_manager::speak_async(&answer);
        }
        Ok((provider, _)) => fail(hwnd, &format!("{provider} sent back an empty answer.")),
        Err(e) => fail(hwnd, &format!("The AI could not answer: {e}")),
    }
}

fn do_copy(hwnd: HWND) {
    let answer = framework::get_control_text(item(hwnd, ID_ANSWER)).replace("\r\n", "\n");
    if answer.trim().is_empty() {
        return fail(hwnd, "There is no answer to copy yet.");
    }
    super::about::copy_to_clipboard(hwnd, &answer);
    set_status(hwnd, "Answer copied.");
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_CLOSE => framework::hide_dialog(hwnd),
                ID_COMPARE => do_compare(hwnd),
                ID_USE => do_use(hwnd),
                ID_ASK => do_ask(hwnd),
                ID_COPY => do_copy(hwnd),
                ID_RESULTS if code == LBN_SELCHANGE => show_selected_text(hwnd),
                ID_PROVIDER if code == LBN_SELCHANGE => fill_models(hwnd, &chosen_provider(hwnd)),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMPARE_DONE => {
            on_compare_done(hwnd);
            LRESULT(0)
        }
        WM_ASK_DONE => {
            on_ask_done(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ids_are_all_different() {
        let mut ids = vec![
            ID_ENGINES_LABEL, ID_COMPARE, ID_RESULTS_LABEL, ID_RESULTS, ID_TEXT_LABEL, ID_TEXT, ID_DIFFS_LABEL, ID_DIFFS, ID_ANSWER_LABEL, ID_ANSWER, ID_STATUS, ID_USE, ID_ASK, ID_COPY, ID_CLOSE, ID_PROVIDER_LABEL, ID_PROVIDER, ID_MODEL_LABEL, ID_MODEL,
        ];
        ids.extend((0..ENGINE_COUNT as i32).map(|i| ID_ENGINE_FIRST + i));
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(ID_ENGINE_FIRST + ENGINE_COUNT as i32 <= ID_COMPARE);
    }
}
