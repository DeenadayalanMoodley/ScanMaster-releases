//! Tools > Detect Speakers with AI: finds who says each line of dialogue in the document, lists the
//! characters it found so each can be given a Speaker style (or none, or the same as another), and
//! puts the styles on their words in one step - one Undo takes them all off. Audiobook production:
//! each Speaker style can have its own voice in Speech Settings.
//!
//! The model work is in `crate::speaker_detect`; this is the window around it: set up and start,
//! progress with Stop, review the characters, apply.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MSG,
    SW_HIDE, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::editor_backend::SelectionRange;
use crate::job_mailbox::{JobGate, Mailbox};
use crate::speaker_detect::{self, Detection};
use crate::speaker_voices::{self, EngineVoice};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSpeakerDetectDialogClass";
const WINDOW_TITLE: &str = "Detect Speakers with AI";

const ID_INFO: i32 = 7401;
const ID_SCOPE_LABEL: i32 = 7402;
const ID_SCOPE: i32 = 7403;
const ID_KEEP: i32 = 7404;
const ID_STATUS: i32 = 7405;
const ID_START: i32 = 7406;
const ID_LIST_LABEL: i32 = 7407;
const ID_LIST: i32 = 7408;
const ID_STYLE_LABEL: i32 = 7409;
const ID_STYLE: i32 = 7410;
const ID_SAME_LABEL: i32 = 7411;
const ID_SAME: i32 = 7412;
const ID_SUMMARY: i32 = 7413;
const ID_APPLY: i32 = 7414;
const ID_ACCENT_LABEL: i32 = 7415;
const ID_ACCENT: i32 = 7416;
const ID_VOICE_LABEL: i32 = 7417;
const ID_VOICE: i32 = 7418;
const ID_ASSIGN: i32 = 7419;
const ID_NOTE: i32 = 7420;
const ID_ASK_ACCENTS: i32 = 7421;
const ID_CLOSE: i32 = 2;

/// Setup and progress controls, and the review controls: one group is shown at a time.
const SETUP_IDS: [i32; 7] = [ID_INFO, ID_SCOPE_LABEL, ID_SCOPE, ID_KEEP, ID_ASK_ACCENTS, ID_STATUS, ID_START];
const REVIEW_IDS: [i32; 14] = [
    ID_LIST_LABEL, ID_LIST, ID_STYLE_LABEL, ID_STYLE, ID_SAME_LABEL, ID_SAME, ID_ACCENT_LABEL, ID_ACCENT, ID_VOICE_LABEL, ID_VOICE, ID_ASSIGN, ID_NOTE,
    ID_SUMMARY, ID_APPLY,
];

const WM_PROGRESS: u32 = 0x80B4;
const WM_DONE: u32 = 0x80B5;

const NO_STYLE: &str = "No style (the narrator's voice)";
const DIFFERENT: &str = "(a different character)";
const NO_ACCENT: &str = "No accent (no voice is chosen)";
const NO_VOICE: &str = "No voice (the narrator's voice)";
const ENGINE_NOTE: &str = "Whether a voice reads another language's text with that language's accent depends on the engine: some voices read only their own language well. Text in the character's own language is read in that language by a voice of that language. A passage of another language inside a narrator's paragraph is not switched.";

/// One run's result and numbering: a result from a run that was stopped and replaced is ignored.
static JOB: JobGate = JobGate::new();
static OUTCOME: Mailbox<(u64, Result<Detection, String>)> = Mailbox::new();
static PROGRESS_DONE: AtomicUsize = AtomicUsize::new(0);
static PROGRESS_TOTAL: AtomicUsize = AtomicUsize::new(0);

/// What the review window works on.
struct Review {
    detection: Detection,
    /// The style chosen for each speaker (None = no style), parallel to `detection.speakers`.
    style: Vec<Option<String>>,
    /// Speaker `i` is the same character as speaker `j`: it takes `j`'s style.
    same_as: Vec<Option<usize>>,
    /// The choices in the style list: its names, after "No style".
    style_names: Vec<String>,
    /// Which document this was found in, and what it said, so a changed document is noticed.
    tab_id: u64,
    document_length: i32,
    text_hash: u64,
    keep_existing: bool,
    /// The language (tag) of each speaker's accent, parallel to `detection.speakers`; None = no accent.
    accent: Vec<Option<String>>,
    /// The voice (id) chosen for each speaker, parallel to `detection.speakers`.
    voice: Vec<Option<String>>,
    /// The voices of the engine in use, and its name.
    voices: Vec<EngineVoice>,
    engine: String,
    /// The active speech profile (None when there is none) and the voice each style already has in it.
    profile_id: Option<i64>,
    profile_voices: HashMap<String, String>,
    /// Whether to give the Speaker styles the chosen voices.
    assign: bool,
}

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static REVIEW: RefCell<Option<Review>> = const { RefCell::new(None) };
    /// What the document looked like when the run started: its tab, length and a fingerprint of its text.
    static SOURCE: RefCell<Option<(u64, i32, u64)>> = const { RefCell::new(None) };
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

fn show_group(hwnd: HWND, ids: &[i32], show: bool) {
    for id in ids {
        unsafe {
            let _ = ShowWindow(item(hwnd, *id), if show { SW_SHOW } else { SW_HIDE });
        }
    }
}

/// Which button Enter presses.
fn set_default(hwnd: HWND, id: i32) {
    const DM_SETDEFID: u32 = 0x0401;
    const BM_SETSTYLE: u32 = 0x00F4;
    unsafe {
        SendMessageW(hwnd, DM_SETDEFID, Some(WPARAM(id as usize)), None);
        for b in [ID_START, ID_APPLY] {
            SendMessageW(item(hwnd, b), BM_SETSTYLE, Some(WPARAM(if b == id { 1 } else { 0 })), Some(LPARAM(1)));
        }
    }
}

fn hash_text(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

pub(crate) fn show_detect_speakers_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    if !RUNNING.with(Cell::get) {
        reset_to_setup(hwnd);
    }
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_speaker_detect_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn has_selection() -> bool {
    crate::with_active_editor(|e| {
        let s = e.selection();
        s.end > s.start
    })
    .unwrap_or(false)
}

/// Back to the first screen: what will happen, and what to check.
fn reset_to_setup(hwnd: HWND) {
    REVIEW.with(|r| *r.borrow_mut() = None);
    show_group(hwnd, &REVIEW_IDS, false);
    show_group(hwnd, &SETUP_IDS, true);
    set_default(hwnd, ID_START);
    set(hwnd, ID_CLOSE, "Close");
    let scope = item(hwnd, ID_SCOPE);
    unsafe {
        SendMessageW(scope, CB_RESETCONTENT, None, None);
        for label in ["The whole document", "The selected text"] {
            let w = framework::to_wide(label);
            SendMessageW(scope, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        SendMessageW(scope, CB_SETCURSEL, Some(WPARAM(usize::from(has_selection()))), None);
    }
    describe(hwnd);
}

/// What the run will do, with the provider and the number of parts, for the chosen scope.
fn describe(hwnd: HWND) {
    let selected = unsafe { SendMessageW(item(hwnd, ID_SCOPE), CB_GETCURSEL, None, None).0 } == 1;
    let text = scope_text(selected).map(|(_, t, _)| t).unwrap_or_default();
    let parts = speaker_detect::passages(&text, speaker_detect::PASSAGE_BYTES).len();
    match crate::ai_tasks::configured(crate::ai_tasks::AiTask::Speakers) {
        Ok(c) => {
            framework::set_enabled(hwnd, ID_START, !text.trim().is_empty());
            let sent = if text.trim().is_empty() {
                if selected { "The selection has no text.".to_string() } else { "The document has no text.".to_string() }
            } else {
                format!(
                    "{parts} part(s) of the text will be sent to {} ({}), which is asked who says each line of dialogue; with \"likely accent\" ticked, short pieces of the text around each character's name and some of their lines are sent too.",
                    c.provider_name, c.cfg.model
                )
            };
            set(
                hwnd,
                ID_INFO,
                &format!("{sent} Nothing is changed until you have looked at the characters it found and chosen a style for each. Choose the provider and model for this in Tools > Preferences > AI."),
            );
            set(hwnd, ID_STATUS, "");
        }
        Err(e) => {
            framework::set_enabled(hwnd, ID_START, false);
            set(hwnd, ID_INFO, &e);
        }
    }
}

/// The text to read (the document or the selection), the tab it is in and where it begins.
fn scope_text(selected_only: bool) -> Option<(u64, String, i32)> {
    let tab_id = crate::with_active_tab(|t| t.id)?;
    crate::with_active_editor(|editor| {
        // text_range: one character per paragraph break, as positions count it.
        let (start, end) = if selected_only {
            let s = editor.selection();
            (s.start.min(s.end), s.start.max(s.end))
        } else {
            (0, editor.document_length())
        };
        (tab_id, editor.text_range(SelectionRange { start, end }), start)
    })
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
            530,
            585,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(detect speakers) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let list_class = framework::to_wide("LISTBOX");
    let tab = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0;
    let combo_style = tab | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let list_style = tab | 0x0001 | 0x0100 | 0x0020_0000 | 0x0080_0000; // LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | WS_VSCROLL | WS_BORDER

    // Each control straight after its label (a screen reader names it from that).
    // First screen: what will happen, what to check, start.
    framework::control(hwnd, instance, &static_class, "", 0, 12, 12, 496, 84, ID_INFO);
    framework::control(hwnd, instance, &static_class, "&Check:", 0, 12, 110, 90, 18, ID_SCOPE_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 110, 108, 398, 120, ID_SCOPE);
    framework::control(hwnd, instance, &button_class, "&Leave text that already has a character style alone", framework::CHECKBOX_STYLE, 12, 142, 496, 20, ID_KEEP);
    framework::set_checked(item(hwnd, ID_KEEP), true);
    framework::control(hwnd, instance, &button_class, "Also ask for each character's likely &accent (from what the text says)", framework::CHECKBOX_STYLE, 12, 166, 496, 20, ID_ASK_ACCENTS);
    framework::set_checked(item(hwnd, ID_ASK_ACCENTS), true);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 200, 496, 60, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Detect Speakers", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 500, 140, 26, ID_START);

    // Second screen: the characters found.
    framework::control(hwnd, instance, &static_class, "Characters &found:", 0, 12, 12, 300, 18, ID_LIST_LABEL);
    framework::control(hwnd, instance, &list_class, "", list_style, 12, 32, 496, 150, ID_LIST);
    framework::control(hwnd, instance, &static_class, "S&tyle for this character:", 0, 12, 194, 230, 18, ID_STYLE_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 250, 192, 258, 200, ID_STYLE);
    framework::control(hwnd, instance, &static_class, "&Same character as:", 0, 12, 226, 230, 18, ID_SAME_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 250, 224, 258, 200, ID_SAME);
    framework::control(hwnd, instance, &static_class, "Accent or native &language:", 0, 12, 258, 230, 18, ID_ACCENT_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 250, 256, 258, 240, ID_ACCENT);
    framework::control(hwnd, instance, &static_class, "&Voice for this character:", 0, 12, 290, 230, 18, ID_VOICE_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 250, 288, 258, 240, ID_VOICE);
    framework::control(hwnd, instance, &button_class, "&Give the styles these voices in the active speech profile (a voice you already set is kept)", framework::CHECKBOX_STYLE, 12, 320, 496, 34, ID_ASSIGN);
    framework::control(hwnd, instance, &static_class, ENGINE_NOTE, 0, 12, 358, 496, 62, ID_NOTE);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 424, 496, 70, ID_SUMMARY);
    framework::control(hwnd, instance, &button_class, "&Apply", framework::PUSHBUTTON_STYLE, 12, 500, 140, 26, ID_APPLY);

    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 408, 500, 100, 26, ID_CLOSE);
    show_group(hwnd, &REVIEW_IDS, false);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn start(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        return;
    }
    let configured = match crate::ai_tasks::configured(crate::ai_tasks::AiTask::Speakers) {
        Ok(c) => c,
        Err(e) => return message(hwnd, &e),
    };
    let selected_only = unsafe { SendMessageW(item(hwnd, ID_SCOPE), CB_GETCURSEL, None, None).0 } == 1;
    let keep = framework::is_checked(item(hwnd, ID_KEEP));
    let ask_accents = framework::is_checked(item(hwnd, ID_ASK_ACCENTS));
    ASKING_ACCENTS.with(|c| c.set(ask_accents));
    let Some((tab_id, text, base)) = scope_text(selected_only).filter(|(_, t, _)| !t.trim().is_empty()) else {
        return message(hwnd, if selected_only { "The selection has no text." } else { "The document has no text." });
    };
    let Some((length, hash)) = fingerprint(tab_id) else { return message(hwnd, "Could not read the document.") };
    SOURCE.with(|s| *s.borrow_mut() = Some((tab_id, length, hash)));
    KEEP.with(|k| k.set(keep));

    RUNNING.with(|c| c.set(true));
    let cancel = Arc::new(AtomicBool::new(false));
    CANCEL.with(|c| *c.borrow_mut() = Some(cancel.clone()));
    PROGRESS_DONE.store(0, Ordering::SeqCst);
    PROGRESS_TOTAL.store(speaker_detect::passages(&text, speaker_detect::PASSAGE_BYTES).len(), Ordering::SeqCst);
    framework::set_enabled(hwnd, ID_START, false);
    set(hwnd, ID_CLOSE, "&Stop");
    set(hwnd, ID_STATUS, &format!("Asking {} ({}) who says what…", configured.provider_name, configured.cfg.model));

    let job = JOB.begin();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let post = |msg: u32| unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        };
        let result = speaker_detect::detect(&configured, &text, base, &cancel, ask_accents, &mut |done, total| {
            PROGRESS_DONE.store(done, Ordering::SeqCst);
            PROGRESS_TOTAL.store(total, Ordering::SeqCst);
            post(WM_PROGRESS);
        });
        OUTCOME.post((job, result));
        post(WM_DONE);
    });
}

thread_local! {
    /// Whether "leave styled text alone" was ticked when the run started.
    static KEEP: Cell<bool> = const { Cell::new(true) };
    /// Whether this run also asks about accents.
    static ASKING_ACCENTS: Cell<bool> = const { Cell::new(true) };
}

fn on_done(hwnd: HWND) {
    RUNNING.with(|c| c.set(false));
    CANCEL.with(|c| *c.borrow_mut() = None);
    set(hwnd, ID_CLOSE, "Close");
    let Some((job, result)) = OUTCOME.take() else { return };
    if !JOB.is_current(job) {
        return;
    }
    framework::set_enabled(hwnd, ID_START, true);
    let detection = match result {
        Ok(d) => d,
        Err(e) => return message(hwnd, &format!("The speakers could not be detected: {e}")),
    };
    if detection.lines.is_empty() {
        let why = if detection.failed_parts > 0 {
            format!(" The AI did not answer for {} part(s).", detection.failed_parts)
        } else {
            String::new()
        };
        return message(hwnd, &format!("No dialogue was found.{why}"));
    }
    let Some((tab_id, length, hash)) = SOURCE.with(|s| *s.borrow()) else { return };
    show_review(hwnd, detection, tab_id, length, hash);
}

/// What the document looks like now, to tell whether it changed while the AI was working.
fn fingerprint(tab_id: u64) -> Option<(i32, u64)> {
    let same_tab = crate::with_active_tab(|t| t.id) == Some(tab_id);
    if !same_tab {
        return None;
    }
    crate::with_active_editor(|editor| {
        let len = editor.document_length();
        (len, hash_text(&editor.text_range(SelectionRange { start: 0, end: len })))
    })
}

fn show_review(hwnd: HWND, detection: Detection, tab_id: u64, document_length: i32, text_hash: u64) {
    let defaults = speaker_detect::default_styles(&detection.speakers);
    // The style choices: the ready-made Speaker styles (at least as many as there are characters), then
    // the user's other character styles.
    let wanted = detection.speakers.len().max(crate::char_styles::SPEAKERS.len());
    let mut style_names: Vec<String> = (1..=wanted).map(|n| format!("Speaker {n}")).collect();
    for s in crate::char_styles::character_styles() {
        if !style_names.iter().any(|n| n.eq_ignore_ascii_case(&s.name)) && s.name != scanmaster_core::builtin_styles::IMAGE_DESCRIPTION {
            style_names.push(s.name);
        }
    }
    let count = detection.speakers.len();
    // The engine in use and its voices, and what the active profile already gives each style.
    let engine = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.speech_engine")).filter(|e| !e.is_empty()).unwrap_or_else(|| "sapi5".to_string());
    let voices = speaker_voices::engine_voices(&engine);
    let (profile_id, profile_voices) = profile_voices_now();
    let accent: Vec<Option<String>> = detection.speakers.iter().map(|s| detection.accents.get(&s.name).map(|a| a.language.clone())).collect();
    let voice = suggested_voices(&accent, &voices, &profile_voices);
    REVIEW.with(|r| {
        *r.borrow_mut() = Some(Review {
            detection,
            style: defaults,
            same_as: vec![None; count],
            style_names,
            tab_id,
            document_length,
            text_hash,
            keep_existing: KEEP.with(Cell::get),
            accent,
            voice,
            voices,
            engine,
            profile_id,
            profile_voices,
            assign: true,
        });
    });
    framework::set_checked(item(hwnd, ID_ASSIGN), true);
    show_group(hwnd, &SETUP_IDS, false);
    show_group(hwnd, &REVIEW_IDS, true);
    set_default(hwnd, ID_APPLY);
    set(hwnd, ID_CLOSE, "Cancel");
    fill_list(hwnd, 0);
    on_list_selected(hwnd);
    framework::focus_control(hwnd, ID_LIST);
}

/// The characters in the list, each with its lines and what it will get.
fn list_entry(review: &Review, i: usize) -> String {
    let speaker = &review.detection.speakers[i];
    let lines = if speaker.lines == 1 { "1 line".to_string() } else { format!("{} lines", speaker.lines) };
    let what = match (review.same_as[i], &review.style[i]) {
        (Some(j), _) => format!("same as {}", review.detection.speakers[j].name),
        (None, Some(style)) => style.clone(),
        (None, None) => "no style".to_string(),
    };
    let mut entry = format!("{}, {lines}, {what}", speaker.name);
    if review.same_as[i].is_none() {
        if let Some(tag) = &review.accent[i] {
            entry.push_str(&format!(", accent {}", speaker_detect::language_name(tag)));
        }
        match review.voice[i].as_ref().and_then(|id| review.voices.iter().find(|v| &v.id == id)) {
            Some(v) => entry.push_str(&format!(", voice {}", v.name)),
            None if review.accent[i].is_some() => entry.push_str(", no voice for that language"),
            None => {}
        }
        if let (Some(style), Some(_)) = (&review.style[i], &review.voice[i]) {
            if let Some(own) = review.profile_voices.get(style).filter(|v| !v.is_empty()) {
                entry.push_str(&format!(" (the style keeps its voice {})", voice_name(review, own)));
            }
        }
    }
    entry
}

fn voice_name(review: &Review, id: &str) -> String {
    review.voices.iter().find(|v| v.id == id).map_or_else(|| id.to_string(), |v| v.name.clone())
}

/// The active speech profile and the voice each of its styles already has.
fn profile_voices_now() -> (Option<i64>, HashMap<String, String>) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return (None, HashMap::new()) };
    let Some(profile) = db.get_active_speech_profile().ok().flatten() else { return (None, HashMap::new()) };
    let voices = db.get_element_speech_styles(profile.id).unwrap_or_default().into_iter().filter(|s| !s.voice_id.is_empty()).map(|s| (s.element, s.voice_id)).collect();
    (Some(profile.id), voices)
}

/// A voice for each speaker's accent, different from each other and from the voices the profile already gives its styles.
fn suggested_voices(accent: &[Option<String>], voices: &[EngineVoice], profile_voices: &HashMap<String, String>) -> Vec<Option<String>> {
    let taken: Vec<String> = profile_voices.values().cloned().collect();
    speaker_voices::suggest_voices(accent, voices, &taken)
}

/// What giving the styles their voices would do: the voices to give, and the styles that keep a voice already set.
#[derive(Debug, Default, PartialEq, Eq)]
struct VoicePlan {
    give: Vec<(String, String)>,
    kept: Vec<(String, String)>,
}

fn voice_plan(review: &Review) -> VoicePlan {
    let mut plan = VoicePlan::default();
    if !review.assign {
        return plan;
    }
    let styles = final_styles(review);
    for (i, style) in styles.iter().enumerate() {
        // A character that is the same as another takes that one's style and voice.
        let (Some(style), None, Some(voice)) = (style, review.same_as[i], &review.voice[i]) else { continue };
        if plan.give.iter().any(|(s, _)| s == style) || plan.kept.iter().any(|(s, _)| s == style) {
            continue;
        }
        match review.profile_voices.get(style).filter(|v| !v.is_empty()) {
            Some(own) => {
                if own != voice {
                    plan.kept.push((style.clone(), own.clone()));
                }
            }
            None => plan.give.push((style.clone(), voice.clone())),
        }
    }
    plan
}

fn fill_list(hwnd: HWND, select: usize) {
    let entries: Vec<String> = REVIEW.with(|r| {
        let r = r.borrow();
        r.as_ref().map(|review| (0..review.detection.speakers.len()).map(|i| list_entry(review, i)).collect()).unwrap_or_default()
    });
    let list = item(hwnd, ID_LIST);
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for e in &entries {
            let w = framework::to_wide(e);
            SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        SendMessageW(list, LB_SETCURSEL, Some(WPARAM(select.min(entries.len().saturating_sub(1)))), None);
    }
    update_summary(hwnd);
}

fn selected(hwnd: HWND) -> usize {
    unsafe { SendMessageW(item(hwnd, ID_LIST), LB_GETCURSEL, None, None).0 }.max(0) as usize
}

/// After another character is chosen in the list: show its style and who it is the same as.
fn on_list_selected(hwnd: HWND) {
    let i = selected(hwnd);
    REVIEW.with(|r| {
        let r = r.borrow();
        let Some(review) = r.as_ref() else { return };
        if i >= review.detection.speakers.len() {
            return;
        }
        let style_box = item(hwnd, ID_STYLE);
        let same_box = item(hwnd, ID_SAME);
        unsafe {
            SendMessageW(style_box, CB_RESETCONTENT, None, None);
            for label in std::iter::once(NO_STYLE).chain(review.style_names.iter().map(String::as_str)) {
                let w = framework::to_wide(label);
                SendMessageW(style_box, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
            }
            let chosen = review.style[i].as_ref().and_then(|s| review.style_names.iter().position(|n| n == s)).map_or(0, |p| p + 1);
            SendMessageW(style_box, CB_SETCURSEL, Some(WPARAM(chosen)), None);

            SendMessageW(same_box, CB_RESETCONTENT, None, None);
            let others: Vec<usize> = (0..review.detection.speakers.len()).filter(|j| *j != i).collect();
            for label in std::iter::once(DIFFERENT.to_string()).chain(others.iter().map(|j| review.detection.speakers[*j].name.clone())) {
                let w = framework::to_wide(&label);
                SendMessageW(same_box, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
            }
            let chosen = review.same_as[i].and_then(|j| others.iter().position(|o| *o == j)).map_or(0, |p| p + 1);
            SendMessageW(same_box, CB_SETCURSEL, Some(WPARAM(chosen)), None);
        }
        framework::set_enabled(hwnd, ID_STYLE, review.same_as[i].is_none());
        fill_accent_and_voice(hwnd, review, i);
    });
}

/// The voices in the voice list for speaker `i`: those of the accent's language first, then the others.
fn voice_choices(review: &Review, i: usize) -> Vec<usize> {
    let mut first: Vec<usize> = Vec::new();
    if let Some(tag) = &review.accent[i] {
        for v in speaker_voices::voices_of_language(&review.voices, tag) {
            if let Some(at) = review.voices.iter().position(|x| x.id == v.id) {
                first.push(at);
            }
        }
    }
    let rest = (0..review.voices.len()).filter(|k| !first.contains(k));
    first.iter().copied().chain(rest.collect::<Vec<_>>()).collect()
}

fn fill_accent_and_voice(hwnd: HWND, review: &Review, i: usize) {
    let accent_box = item(hwnd, ID_ACCENT);
    let voice_box = item(hwnd, ID_VOICE);
    let add = |combo: HWND, label: &str| unsafe {
        let w = framework::to_wide(label);
        SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
    };
    unsafe {
        SendMessageW(accent_box, CB_RESETCONTENT, None, None);
        SendMessageW(voice_box, CB_RESETCONTENT, None, None);
    }
    add(accent_box, NO_ACCENT);
    for (_, name) in speaker_detect::LANGUAGES {
        add(accent_box, name);
    }
    let accent_at = review.accent[i]
        .as_ref()
        .and_then(|tag| {
            let p = scanmaster_core::voice_language::primary(tag);
            speaker_detect::LANGUAGES.iter().position(|(c, _)| *c == p)
        })
        .map_or(0, |p| p + 1);
    add(voice_box, NO_VOICE);
    let choices = voice_choices(review, i);
    for k in &choices {
        let v = &review.voices[*k];
        if v.tag.is_empty() {
            add(voice_box, &v.name);
        } else {
            add(voice_box, &format!("{} ({})", v.name, speaker_detect::language_name(&v.tag)));
        }
    }
    let voice_at = review.voice[i].as_ref().and_then(|id| choices.iter().position(|k| &review.voices[*k].id == id)).map_or(0, |p| p + 1);
    unsafe {
        SendMessageW(accent_box, CB_SETCURSEL, Some(WPARAM(accent_at)), None);
        SendMessageW(voice_box, CB_SETCURSEL, Some(WPARAM(voice_at)), None);
    }
    let usable = review.same_as[i].is_none() && !review.voices.is_empty();
    framework::set_enabled(hwnd, ID_ACCENT, review.same_as[i].is_none());
    framework::set_enabled(hwnd, ID_VOICE, usable);
    framework::set_enabled(hwnd, ID_ASSIGN, !review.voices.is_empty());
}

fn on_accent_changed(hwnd: HWND) {
    let i = selected(hwnd);
    let pick = unsafe { SendMessageW(item(hwnd, ID_ACCENT), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    REVIEW.with(|r| {
        if let Some(review) = r.borrow_mut().as_mut() {
            if i < review.accent.len() {
                review.accent[i] = pick.checked_sub(1).and_then(|p| speaker_detect::LANGUAGES.get(p)).map(|(c, _)| (*c).to_string());
                // A new accent gets a fresh suggestion: a voice of that language not given to the others.
                let mut taken: Vec<String> = review.profile_voices.values().cloned().collect();
                taken.extend(review.voice.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, v)| v.clone()));
                review.voice[i] = speaker_voices::suggest_voices(&[review.accent[i].clone()], &review.voices, &taken).remove(0);
            }
        }
    });
    fill_list(hwnd, i);
    on_list_selected(hwnd);
}

fn on_voice_changed(hwnd: HWND) {
    let i = selected(hwnd);
    let pick = unsafe { SendMessageW(item(hwnd, ID_VOICE), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    REVIEW.with(|r| {
        if let Some(review) = r.borrow_mut().as_mut() {
            if i < review.voice.len() {
                let choices = voice_choices(review, i);
                review.voice[i] = pick.checked_sub(1).and_then(|p| choices.get(p)).map(|k| review.voices[*k].id.clone());
            }
        }
    });
    fill_list(hwnd, i);
}

fn on_style_changed(hwnd: HWND) {
    let i = selected(hwnd);
    let pick = unsafe { SendMessageW(item(hwnd, ID_STYLE), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    REVIEW.with(|r| {
        if let Some(review) = r.borrow_mut().as_mut() {
            if i < review.style.len() {
                review.style[i] = pick.checked_sub(1).and_then(|p| review.style_names.get(p).cloned());
            }
        }
    });
    fill_list(hwnd, i);
}

fn on_same_changed(hwnd: HWND) {
    let i = selected(hwnd);
    let pick = unsafe { SendMessageW(item(hwnd, ID_SAME), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    REVIEW.with(|r| {
        if let Some(review) = r.borrow_mut().as_mut() {
            let others: Vec<usize> = (0..review.detection.speakers.len()).filter(|j| *j != i).collect();
            let target = pick.checked_sub(1).and_then(|p| others.get(p).copied());
            // Not the same as someone who is the same as this one (a loop), or as a character that is itself
            // another's twin: follow it to the end.
            let mut end = target;
            while let Some(j) = end {
                match review.same_as[j] {
                    Some(k) if k != i => end = Some(k),
                    Some(_) => {
                        end = None;
                        break;
                    }
                    None => break,
                }
            }
            review.same_as[i] = end;
        }
    });
    fill_list(hwnd, i);
    on_list_selected(hwnd);
}

/// The style each character ends up with: its own, or its twin's.
fn final_styles(review: &Review) -> Vec<Option<String>> {
    (0..review.detection.speakers.len()).map(|i| review.same_as[i].map_or_else(|| review.style[i].clone(), |j| review.style[j].clone())).collect()
}

/// The lines that would be styled and the ones left alone because they already have a style.
fn plan(review: &Review, existing: &[(i32, i32, String)]) -> (Vec<(i32, i32, Option<String>)>, usize) {
    let styles = final_styles(review);
    let index: HashMap<&str, usize> = review.detection.speakers.iter().enumerate().map(|(i, s)| (s.name.as_str(), i)).collect();
    let mut spans = Vec::new();
    let mut skipped = 0;
    for line in &review.detection.lines {
        let Some(style) = index.get(line.speaker.as_str()).and_then(|i| styles[*i].clone()) else { continue };
        if review.keep_existing && existing.iter().any(|(s, e, _)| *s < line.end && *e > line.start) {
            skipped += 1;
            continue;
        }
        spans.push((line.start, line.end, Some(style)));
    }
    (spans, skipped)
}

fn update_summary(hwnd: HWND) {
    let text = REVIEW.with(|r| {
        let r = r.borrow();
        let review = r.as_ref()?;
        let existing = crate::with_active_editor(|e| e.char_style_ranges()).unwrap_or_default();
        let (spans, skipped) = plan(review, &existing);
        let speakers = review.detection.speakers.len();
        let mut s = format!("{} character(s) found. {} line(s) will be styled.", speakers, spans.len());
        if skipped > 0 {
            s.push_str(&format!(" {skipped} line(s) already have a character style and will be left alone."));
        }
        if review.detection.not_found > 0 {
            s.push_str(&format!(" {} line(s) the AI reported could not be found in the text.", review.detection.not_found));
        }
        if review.detection.failed_parts > 0 {
            s.push_str(&format!(" The AI did not answer for {} part(s) of the text.", review.detection.failed_parts));
        }
        if review.detection.stopped {
            s.push_str(" You stopped it before the end: the rest was not read.");
        }
        s.push_str(" One Undo takes all the styles off again.");
        let vp = voice_plan(review);
        if review.assign && !review.voices.is_empty() {
            s.push_str(&format!(" {} style(s) will be given a voice in the active speech profile", vp.give.len()));
            if !vp.kept.is_empty() {
                s.push_str(&format!("; {} keep a voice you already set", vp.kept.len()));
            }
            s.push('.');
        } else if review.voices.is_empty() {
            s.push_str(" The engine in use does not say which language its voices speak, so no voices are chosen; give each style its voice in Speech Settings.");
        }
        if let Some(e) = &review.detection.accent_error {
            s.push_str(&format!(" The accents could not all be asked for: {e}"));
        }
        Some(s)
    });
    if let Some(text) = text {
        set(hwnd, ID_SUMMARY, &text);
    }
}

/// Puts the styles on the document. Returns what to tell the user.
fn apply(hwnd: HWND) -> Result<(String, bool), String> {
    let Some(review) = REVIEW.with(|r| r.borrow_mut().take()) else { return Err("There is nothing to apply.".into()) };
    // Make sure the document is the one the speakers were found in, and unchanged.
    match fingerprint(review.tab_id) {
        Some((len, hash)) if len == review.document_length && hash == review.text_hash => {}
        _ => {
            REVIEW.with(|r| *r.borrow_mut() = Some(review));
            return Err("The document changed while the speakers were being found (or another document is open now). Detect the speakers again.".into());
        }
    }
    let styles = final_styles(&review);
    // The fifth speaker onwards need styles of their own: make them, plain like the ready-made ones.
    if let Some(db) = crate::preferences_db_for_dialogs() {
        for name in styles.iter().flatten() {
            if crate::char_styles::find(name).is_none() {
                db.upsert_custom_style(&scanmaster_core::builtin_styles::plain_character_style(name))?;
            }
        }
    }
    let existing = crate::with_active_editor(|e| e.char_style_ranges()).unwrap_or_default();
    let (spans, skipped) = plan(&review, &existing);
    if spans.is_empty() {
        let why = if skipped > 0 { " The lines already have a character style (untick \"Leave text that already has a character style alone\" to replace it)." } else { "" };
        REVIEW.with(|r| *r.borrow_mut() = Some(review));
        return Err(format!("There are no lines to style.{why}"));
    }
    // Apply, then read the editor back: every line must now hold its style.
    let (applied, confirmed) = crate::with_active_editor(|editor| {
        let n = editor.apply_char_styles(&spans);
        if n > 0 {
            editor.mark_dirty();
        }
        let now = editor.char_style_ranges();
        let confirmed = spans.iter().filter(|(s, e, name)| now.iter().any(|(rs, re, rn)| rs <= s && re >= e && Some(rn) == name.as_ref())).count();
        (n, confirmed)
    })
    .unwrap_or((0, 0));
    scanmaster_core::logging::log_info("Speakers", &format!("applied styles to {applied} of {} stretch(es); the editor holds {confirmed} of them", spans.len()));
    if applied == 0 {
        REVIEW.with(|r| *r.borrow_mut() = Some(review));
        return Err("The editor could not apply the styles.".into());
    }
    let used: std::collections::BTreeSet<&String> = styles.iter().flatten().collect();
    let _ = hwnd;
    let voices_note = give_voices(&review);
    remember_session(&review, &styles);
    let gave_voices = review.assign && !review.voices.is_empty();
    let mut s = format!("Styled {applied} line(s) in {} speaker style(s).", used.len());
    if confirmed < spans.len() {
        s.push_str(&format!(" Only {confirmed} of {} could be confirmed in the document afterwards: check it.", spans.len()));
    }
    if skipped > 0 {
        s.push_str(&format!(" {skipped} line(s) that already had a character style were left alone."));
    }
    if !voices_note.is_empty() {
        s.push(' ');
        s.push_str(&voices_note);
    } else {
        s.push_str(" Give each style its own voice in Speech Settings.");
    }
    s.push_str(" One Undo (Ctrl+Z) takes the styles off again (it does not change the voices).");
    Ok((s, gave_voices))
}

/// Gives the styles the chosen voices in the active speech profile (never over a voice already set). What to tell the user.
fn give_voices(review: &Review) -> String {
    if !review.assign || review.voices.is_empty() {
        return String::new();
    }
    let plan = voice_plan(review);
    let Some(db) = crate::preferences_db_for_dialogs() else { return "There is no speech profile to give voices to.".to_string() };
    // A fresh installation may have no speech profile yet: make "Default" from the settings in use (as Speech Settings does).
    let profile = match review.profile_id {
        Some(id) => id,
        None => {
            let p = crate::preferences_db::SpeechProfile {
                id: 0,
                name: "Default".to_string(),
                engine: db.get_setting("prefs.speech_engine").filter(|e| !e.is_empty()).unwrap_or_else(|| "sapi5".to_string()),
                voice: db.get_setting("prefs.speech_voice").unwrap_or_default(),
                rate: db.get_setting_int("prefs.speech_rate", 0),
                volume: db.get_setting_int("prefs.speech_volume", 100),
                is_active: true,
                output_device_id: None,
                pan: 0.0,
                effects: Default::default(),
            };
            match db.upsert_speech_profile(&p).and_then(|_| db.get_active_speech_profile()) {
                Ok(Some(made)) => made.id,
                _ => return "There is no speech profile to give voices to.".to_string(),
            }
        }
    };
    let mut done = Vec::new();
    for (style, voice) in &plan.give {
        let now = db.get_element_speech_style(profile, style).ok().flatten();
        let (rate, volume, pitch, pan, effects, before, after) = match &now {
            Some(s) => (s.rate, s.volume, s.pitch, s.pan, s.effects, s.pause_before_ms, s.pause_after_ms),
            None => (0, 100, 0, 0.0, Default::default(), 0, 0),
        };
        if db.upsert_element_speech_style(profile, style, voice, rate, volume, pitch, pan, &effects, before, after).is_ok() {
            done.push(format!("{style}: {}", voice_name(review, voice)));
        }
    }
    scanmaster_core::logging::log_info("Speakers", &format!("voices given in profile {profile}: {}", done.join("; ")));
    let mut s = if done.is_empty() { "No voices were given.".to_string() } else { format!("Gave voices in the active speech profile ({}).", done.join("; ")) };
    if !plan.kept.is_empty() {
        s.push_str(&format!(" Kept the voice you had set for {}.", plan.kept.iter().map(|(st, v)| format!("{st} ({})", voice_name(review, v))).collect::<Vec<_>>().join(", ")));
    }
    s
}

/// What this session knows about each style the characters went into, for the voice report (never saved).
fn remember_session(review: &Review, styles: &[Option<String>]) {
    let mut by_style: Vec<(String, speaker_voices::Known)> = Vec::new();
    for (i, style) in styles.iter().enumerate() {
        let Some(style) = style else { continue };
        let name = review.detection.speakers[i].name.clone();
        let at = match by_style.iter().position(|(s, _)| s == style) {
            Some(p) => p,
            None => {
                by_style.push((style.clone(), speaker_voices::Known::default()));
                by_style.len() - 1
            }
        };
        let known = &mut by_style[at].1;
        known.characters.push(name.clone());
        if review.same_as[i].is_none() {
            known.accent = review.accent[i].as_ref().map(|tag| {
                let evidence = review.detection.accents.get(&name).filter(|a| scanmaster_core::voice_language::primary(&a.language) == scanmaster_core::voice_language::primary(tag)).map_or_else(|| "chosen by you".to_string(), |a| a.evidence.clone());
                (tag.clone(), evidence)
            });
        }
    }
    speaker_voices::remember(by_style);
}

fn on_apply(hwnd: HWND) {
    match apply(hwnd) {
        Ok((summary, offer_report)) => {
            framework::hide_dialog(hwnd);
            let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
            if offer_report {
                if ask_report(owner, &summary) {
                    super::voice_report::show_voice_report(owner);
                }
            } else {
                let _ = crate::show_message_box(owner, &summary, WINDOW_TITLE);
            }
        }
        Err(e) => {
            let _ = crate::show_message_box(hwnd, &e, WINDOW_TITLE);
            // The review stays (or the document changed: only a fresh run helps).
            if REVIEW.with(|r| r.borrow().is_none()) {
                reset_to_setup(hwnd);
            }
        }
    }
}

/// The summary, and whether to open the voice report now.
fn ask_report(owner: HWND, summary: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let t = framework::to_wide(&format!("{summary}\n\nShow the speaker voice report now?"));
    let title = framework::to_wide(WINDOW_TITLE);
    unsafe { MessageBoxW(Some(owner), PCWSTR(t.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

fn close(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        CANCEL.with(|c| {
            if let Some(flag) = c.borrow().as_ref() {
                flag.store(true, Ordering::SeqCst);
            }
        });
        set(hwnd, ID_STATUS, "Stopping after this part…");
        return;
    }
    JOB.cancel();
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
            const SELCHANGE: u32 = 1; // LBN_SELCHANGE and CBN_SELCHANGE are both 1
            match id {
                ID_START => start(hwnd),
                ID_APPLY => on_apply(hwnd),
                ID_CLOSE => close(hwnd),
                ID_SCOPE if notify == SELCHANGE => describe(hwnd),
                ID_LIST if notify == SELCHANGE => on_list_selected(hwnd),
                ID_STYLE if notify == SELCHANGE => on_style_changed(hwnd),
                ID_SAME if notify == SELCHANGE => on_same_changed(hwnd),
                ID_ACCENT if notify == SELCHANGE => on_accent_changed(hwnd),
                ID_VOICE if notify == SELCHANGE => on_voice_changed(hwnd),
                ID_ASSIGN => {
                    REVIEW.with(|r| {
                        if let Some(review) = r.borrow_mut().as_mut() {
                            review.assign = framework::is_checked(item(hwnd, ID_ASSIGN));
                        }
                    });
                    update_summary(hwnd);
                }
                ID_KEEP => {
                    // The tick decides which lines are left alone: keep the count in step.
                    REVIEW.with(|r| {
                        if let Some(review) = r.borrow_mut().as_mut() {
                            review.keep_existing = framework::is_checked(item(hwnd, ID_KEEP));
                        }
                    });
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_PROGRESS => {
            let (done, total) = (PROGRESS_DONE.load(Ordering::SeqCst), PROGRESS_TOTAL.load(Ordering::SeqCst));
            if done >= total && total > 0 && ASKING_ACCENTS.with(Cell::get) {
                set(hwnd, ID_STATUS, "Asking about each character's likely accent…");
            } else {
                set(hwnd, ID_STATUS, &format!("Read {done} of {total} part(s) of the text…"));
            }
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
    use super::*;
    use crate::speaker_detect::{SpeakerInfo, SpokenLine};

    fn review(keep_existing: bool) -> Review {
        let line = |s: i32, e: i32, who: &str| SpokenLine { start: s, end: e, speaker: who.to_string() };
        let detection = Detection {
            lines: vec![line(0, 5, "Anna"), line(10, 15, "Ben"), line(20, 25, "Anna"), line(30, 35, "Bea")],
            speakers: vec![
                SpeakerInfo { name: "Anna".into(), lines: 2 },
                SpeakerInfo { name: "Ben".into(), lines: 1 },
                SpeakerInfo { name: "Bea".into(), lines: 1 },
            ],
            ..Default::default()
        };
        Review {
            detection,
            style: vec![Some("Speaker 1".into()), Some("Speaker 2".into()), Some("Speaker 3".into())],
            same_as: vec![None, None, None],
            style_names: vec!["Speaker 1".into(), "Speaker 2".into(), "Speaker 3".into(), "Speaker 4".into()],
            tab_id: 1,
            document_length: 100,
            text_hash: 0,
            keep_existing,
            accent: vec![None; 3],
            voice: vec![None; 3],
            voices: Vec::new(),
            engine: "test".into(),
            profile_id: None,
            profile_voices: HashMap::new(),
            assign: true,
        }
    }

    #[test]
    fn each_line_gets_its_speakers_style() {
        let (spans, skipped) = plan(&review(true), &[]);
        assert_eq!(skipped, 0);
        assert_eq!(
            spans,
            vec![
                (0, 5, Some("Speaker 1".to_string())),
                (10, 15, Some("Speaker 2".to_string())),
                (20, 25, Some("Speaker 1".to_string())),
                (30, 35, Some("Speaker 3".to_string())),
            ]
        );
    }

    #[test]
    fn a_character_that_is_the_same_as_another_takes_that_ones_style() {
        let mut r = review(true);
        r.same_as[2] = Some(1); // Bea is Ben
        let styles = final_styles(&r);
        assert_eq!(styles[2].as_deref(), Some("Speaker 2"));
        let (spans, _) = plan(&r, &[]);
        assert_eq!(spans.last(), Some(&(30, 35, Some("Speaker 2".to_string()))));
    }

    #[test]
    fn no_style_means_the_lines_are_left_as_they_are() {
        let mut r = review(true);
        r.style[1] = None;
        let (spans, _) = plan(&r, &[]);
        assert!(spans.iter().all(|(s, _, _)| *s != 10));
    }

    #[test]
    fn text_that_already_has_a_style_is_left_alone_unless_asked() {
        let existing = vec![(8, 12, "Speaker 4".to_string())];
        let (spans, skipped) = plan(&review(true), &existing);
        assert_eq!(skipped, 1);
        assert!(spans.iter().all(|(s, _, _)| *s != 10), "the overlapped line is left alone");
        let (spans, skipped) = plan(&review(false), &existing);
        assert_eq!(skipped, 0);
        assert!(spans.iter().any(|(s, _, _)| *s == 10), "replace: styled anyway");
    }

    #[test]
    fn the_lists_entries_say_the_lines_and_the_style() {
        let mut r = review(true);
        assert_eq!(list_entry(&r, 0), "Anna, 2 lines, Speaker 1");
        assert_eq!(list_entry(&r, 1), "Ben, 1 line, Speaker 2");
        r.style[1] = None;
        assert_eq!(list_entry(&r, 1), "Ben, 1 line, no style");
        r.same_as[2] = Some(0);
        assert_eq!(list_entry(&r, 2), "Bea, 1 line, same as Anna");
    }

    fn with_voices(mut r: Review) -> Review {
        r.voices = [("nele", "de-DE"), ("hans", "de-DE"), ("coralie", "fr-FR"), ("maeve", "en-GB")]
            .iter()
            .map(|(id, tag)| EngineVoice { id: (*id).into(), name: id.to_string(), tag: (*tag).into() })
            .collect();
        r.accent = vec![Some("de".into()), Some("fr".into()), None];
        r.voice = suggested_voices(&r.accent, &r.voices, &r.profile_voices);
        r
    }

    #[test]
    fn each_accent_gets_a_voice_of_its_language_and_no_accent_gets_none() {
        let r = with_voices(review(true));
        assert_eq!(r.voice, vec![Some("nele".to_string()), Some("coralie".to_string()), None]);
        let plan = voice_plan(&r);
        assert_eq!(plan.give, vec![("Speaker 1".to_string(), "nele".to_string()), ("Speaker 2".to_string(), "coralie".to_string())]);
        assert!(plan.kept.is_empty());
    }

    #[test]
    fn a_voice_already_set_for_a_style_is_never_replaced() {
        let mut r = with_voices(review(true));
        r.profile_voices.insert("Speaker 1".into(), "maeve".into());
        // The voice the profile already uses is not suggested again for another character.
        r.voice = suggested_voices(&r.accent, &r.voices, &r.profile_voices);
        let plan = voice_plan(&r);
        assert_eq!(plan.give, vec![("Speaker 2".to_string(), "coralie".to_string())]);
        assert_eq!(plan.kept, vec![("Speaker 1".to_string(), "maeve".to_string())]);
        assert!(list_entry(&r, 0).contains("keeps its voice maeve"), "{}", list_entry(&r, 0));
        // The same voice already set is not even reported as kept.
        r.profile_voices.insert("Speaker 1".into(), r.voice[0].clone().unwrap());
        assert!(voice_plan(&r).kept.is_empty());
    }

    #[test]
    fn nothing_is_given_when_the_box_is_not_ticked_and_a_twin_follows_its_original() {
        let mut r = with_voices(review(true));
        r.assign = false;
        assert_eq!(voice_plan(&r), VoicePlan::default());
        r.assign = true;
        // Ben is the same character as Anna: one style, Anna's voice, nothing for Ben.
        r.same_as[1] = Some(0);
        let plan = voice_plan(&r);
        assert_eq!(plan.give, vec![("Speaker 1".to_string(), "nele".to_string())]);
    }

    #[test]
    fn the_list_says_the_accent_and_voice_or_that_there_is_no_voice_for_the_language() {
        let mut r = with_voices(review(true));
        assert_eq!(list_entry(&r, 0), "Anna, 2 lines, Speaker 1, accent German, voice nele");
        r.accent[2] = Some("sw".into());
        r.voice[2] = None;
        assert_eq!(list_entry(&r, 2), "Bea, 1 line, Speaker 3, accent Swahili, no voice for that language");
        assert!(!list_entry(&review(true), 0).contains("accent"));
    }

    #[test]
    fn the_voices_listed_for_a_character_start_with_those_of_its_accent() {
        let r = with_voices(review(true));
        let names: Vec<&str> = voice_choices(&r, 1).iter().map(|k| r.voices[*k].name.as_str()).collect();
        assert_eq!(names, vec!["coralie", "nele", "hans", "maeve"]);
        let none: Vec<&str> = voice_choices(&r, 2).iter().map(|k| r.voices[*k].name.as_str()).collect();
        assert_eq!(none, vec!["nele", "hans", "coralie", "maeve"]);
    }

    #[test]
    fn what_the_session_keeps_for_the_report_is_by_style_and_never_in_the_document() {
        let mut r = with_voices(review(true));
        r.detection.accents.insert("Anna".into(), speaker_detect::Accent { language: "de".into(), evidence: "the German banker".into() });
        r.same_as[1] = Some(0);
        let styles = final_styles(&r);
        remember_session(&r, &styles);
        let known = speaker_voices::recall();
        assert_eq!(known["Speaker 1"].characters, vec!["Anna".to_string(), "Ben".to_string()]);
        assert_eq!(known["Speaker 1"].accent, Some(("de".to_string(), "the German banker".to_string())));
        assert_eq!(known["Speaker 3"].characters, vec!["Bea".to_string()]);
        assert_eq!(known["Speaker 3"].accent, None);
    }

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [ID_INFO, ID_SCOPE_LABEL, ID_SCOPE, ID_KEEP, ID_STATUS, ID_START, ID_LIST_LABEL, ID_LIST, ID_STYLE_LABEL, ID_STYLE, ID_SAME_LABEL, ID_SAME, ID_SUMMARY, ID_APPLY, ID_CLOSE];
        let mut sorted = ids.to_vec();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
        assert_ne!(WM_PROGRESS, WM_DONE);
    }
}
