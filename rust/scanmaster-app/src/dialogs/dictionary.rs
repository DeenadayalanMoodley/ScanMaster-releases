//! Dictionary Lookup dialog (Tier 2 item 10 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/DictionaryDialog.xaml.cs` — WordNet-
//! backed definitions, synonyms, antonyms, examples, and related terms.
//! Uses `scanmaster_core::wordnet::WordNetLookup` for the back end.

use std::cell::RefCell;
use std::path::PathBuf;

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDictionaryDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Dictionary Lookup";

pub(crate) const DICT_ID_WORD_BOX: i32 = 5201;
// Real bug fixed here: `IsDialogMessageW`'s Enter-key handling does NOT
// look at which control has `BS_DEFPUSHBUTTON` style - it hardcodes
// `WM_COMMAND` with id `IDOK (1)` whenever focus isn't already on a
// button (confirmed live via a title-bar debug probe: pressing Enter
// with focus in the Word box fired `WM_COMMAND id=1`, not this dialog's
// real Lookup id). `framework::ok_cancel_buttons`'s own doc comment
// already documents this exact convention ("id_ok is typically IDOK (1)
// ... so IsDialogMessageW routes Enter ... correctly") - Lookup just
// wasn't using it. This is also the actual root cause of "second lookup
// needs two tries": the first Enter silently did nothing (id 1 hit the
// `_ => {}` catch-all), and only a direct click/Tab-then-activate on the
// real button (its own id) ever worked.
pub(crate) const DICT_ID_LOOKUP_BTN: i32 = 1;
pub(crate) const DICT_ID_RESULTS_LIST: i32 = 5203;
pub(crate) const DICT_ID_DEFINITIONS_BOX: i32 = 5204;
pub(crate) const DICT_ID_STATUS: i32 = 5205;
pub(crate) const DICT_ID_INSERT_BTN: i32 = 5206;
pub(crate) const DICT_ID_BACK_BTN: i32 = 5207;
pub(crate) const DICT_ID_FORWARD_BTN: i32 = 5208;
pub(crate) const DICT_ID_CLOSE_BTN: i32 = 2;

const CBN_SELCHANGE: u16 = 1;

/// Posted when the AI thesaurus fallback finishes (result in `DICT_AI_RESULT`).
const DICT_WM_AI_DONE: u32 = 0x8092;
/// (word looked up, results so far, had synonyms, had antonyms, AI reply).
#[allow(clippy::type_complexity)]
static DICT_AI_RESULT: std::sync::Mutex<Option<(String, Vec<String>, bool, bool, Result<String, String>)>> = std::sync::Mutex::new(None);

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static LOOKUP: RefCell<Option<scanmaster_core::wordnet::WordNetLookup>> = const { RefCell::new(None) };
    // Real gap fixed: back-only, stack-based navigation replaced with real
    // browser-style Back/Forward - `HISTORY` is the linear sequence of
    // words actually navigated to, `HISTORY_INDEX` is where in that
    // sequence the dialog currently sits. `do_back`/`do_forward` just
    // move the index and re-look-up without touching the sequence; a
    // fresh lookup (Lookup button, Enter, picking a related word or a
    // combo history entry) truncates anything past the current index
    // before appending, matching how a real browser's history works when
    // you navigate somewhere new after going back. Session-only by
    // design (a thread_local, not persisted) - forgotten when the app
    // closes, per the user's explicit requirement.
    static HISTORY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static HISTORY_INDEX: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn show_dictionary_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    init_lookup();
    // Deliberately NOT clearing HISTORY/the combo's dropdown here - the
    // user wants the word history to persist across re-opening this
    // dialog within the same running session, only forgotten when the
    // whole application closes (which happens for free: HISTORY is a
    // thread_local, gone the moment the process exits).
    update_nav_buttons(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_dictionary_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn init_lookup() {
    // Resolve the WordNet dict directory from app_paths
    let dict_dir = crate::app_paths_for_dialogs()
        .ok()
        .map(|p| PathBuf::from(&p.home_directory).join("tools").join("wordnet").join("dict"))
        .unwrap_or_else(|| PathBuf::from("tools").join("wordnet").join("dict"));

    let lookup = scanmaster_core::wordnet::WordNetLookup::new(&dict_dir);
    LOOKUP.with(|cell| *cell.borrow_mut() = Some(lookup));
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_dict_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 480,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(dictionary) failed")
        };
        create_dict_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_dict_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(dict_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_dict_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Word input - real gap fixed: was a plain EDIT box with no memory of
    // anything the user had already looked up. Now a real editable combo
    // box (CBS_DROPDOWN: typing works exactly like before, but the
    // dropdown arrow reveals every word looked up so far this session).
    // The `h` parameter on a combo box sets the DROPPED-DOWN list's
    // height, not the closed control's height (that's fixed to one line
    // by the OS) - 200 gives the dropdown room for ~8 visible entries.
    framework::control(hwnd, instance, &static_class, "&Word:", 0, 12, 10, 40, 18, 0);
    const CBS_DROPDOWN: u32 = 0x0002;
    const CBS_AUTOHSCROLL: u32 = 0x0040;
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | CBS_DROPDOWN | CBS_AUTOHSCROLL | windows::Win32::UI::WindowsAndMessaging::WS_VSCROLL.0;
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 56, 8, 260, 200, DICT_ID_WORD_BOX);
    // Real bug fixed here: Lookup is the dialog's one primary/submit
    // action - it needs BS_DEFPUSHBUTTON so IsDialogMessageW fires it when
    // Enter is pressed while focus is in the Word box (matches the C#
    // original's WordBox_KeyDown Enter handler). Confirmed live: typing a
    // word and pressing Enter did nothing until this changed from the
    // plain PUSHBUTTON_STYLE.
    framework::control(hwnd, instance, &button_class, "&Lookup", framework::DEFAULT_PUSHBUTTON_STYLE, 322, 8, 58, 22, DICT_ID_LOOKUP_BTN);
    // Real gap fixed: Back existed but had no Forward counterpart - direct
    // port of ordinary browser-style history navigation (see the
    // HISTORY/HISTORY_INDEX doc comment above for how the two buttons
    // cooperate with the combo box's persistent word history).
    let back_btn = framework::control(hwnd, instance, &button_class, "&Back", framework::PUSHBUTTON_STYLE, 386, 8, 50, 22, DICT_ID_BACK_BTN);
    let forward_btn = framework::control(hwnd, instance, &button_class, "&Forward", framework::PUSHBUTTON_STYLE, 442, 8, 62, 22, DICT_ID_FORWARD_BTN);
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(back_btn, false);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(forward_btn, false);
    }

    // Results list (synonyms/antonyms/related)
    framework::control(hwnd, instance, &static_class, "Synonyms / Antonyms / Related:", 0, 12, 40, 250, 18, 0);
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the selchange handler below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 250, 300, DICT_ID_RESULTS_LIST);

    // Definitions box
    framework::control(hwnd, instance, &static_class, "Definitions:", 0, 272, 40, 270, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        272, 60, 276, 300, DICT_ID_DEFINITIONS_BOX);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 370, 400, 18, DICT_ID_STATUS);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 12, 398, 80, 24, DICT_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 446, 398, 90, 24, DICT_ID_CLOSE_BTN);
}

unsafe extern "system" fn dict_wndproc(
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
                DICT_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                DICT_ID_LOOKUP_BTN => {
                    // Enter reaches here through the default button. In the word list it means "look
                    // up this word"; anywhere else it looks up what is typed in the Word box.
                    if focus_is_results_list(hwnd) && !get_selected_list_text(hwnd, DICT_ID_RESULTS_LIST).is_empty() {
                        lookup_selected_result(hwnd);
                    } else {
                        do_lookup(hwnd, true);
                    }
                }
                DICT_ID_BACK_BTN => do_back(hwnd),
                DICT_ID_FORWARD_BTN => do_forward(hwnd),
                DICT_ID_INSERT_BTN => {
                    // Insert the selected word from the results list
                    let word = get_selected_list_text(hwnd, DICT_ID_RESULTS_LIST);
                    if !word.is_empty() {
                        crate::with_active_editor(|editor| {
                            editor.insert_at_caret(&word);
                        });
                    }
                }
                // Moving through the list only selects a word (and must not change the Word box);
                // Enter (above) or a double click looks the selected word up.
                DICT_ID_RESULTS_LIST if code == 2 /* LBN_DBLCLK */ => lookup_selected_result(hwnd),
                DICT_ID_WORD_BOX if code == CBN_SELCHANGE => {
                    // User picked a word straight from the combo's history
                    // dropdown (mouse click, or Up/Down while it's closed -
                    // both fire this same notification) - look it up
                    // immediately, matching the results list's own
                    // follow-selection behavior above.
                    let word = get_text(hwnd, DICT_ID_WORD_BOX);
                    if !word.trim().is_empty() {
                        do_lookup(hwnd, true);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        DICT_WM_AI_DONE => { on_ai_thesaurus_done(hwnd); LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn focus_is_results_list(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
    unsafe {
        let focus = windows::Win32::UI::Input::KeyboardAndMouse::GetFocus();
        GetDlgItem(Some(hwnd), DICT_ID_RESULTS_LIST).is_ok_and(|list| list == focus)
    }
}

/// Puts the word chosen in the results list into the Word box and looks it up.
fn lookup_selected_result(hwnd: HWND) {
    let word = get_selected_list_text(hwnd, DICT_ID_RESULTS_LIST);
    if !word.is_empty() {
        set_text(hwnd, DICT_ID_WORD_BOX, &word);
        do_lookup(hwnd, true);
    }
}

/// `add_to_history` mirrors the C# dialog's own parameter of the same
/// name: `true` for a fresh user-driven lookup (Lookup button, Enter, a
/// combo history pick, or clicking a related word), `false` when
/// re-showing a word `do_back`/`do_forward` already navigated to (which
/// must not re-append it or the index would never advance past it).
fn do_lookup(hwnd: HWND, add_to_history: bool) {
    let word = get_text(hwnd, DICT_ID_WORD_BOX);
    let word = word.trim().to_string();
    if word.is_empty() { return; }

    if add_to_history {
        HISTORY.with(|c| {
            let mut h = c.borrow_mut();
            let index = HISTORY_INDEX.with(|i| i.get());
            // Real gap fixed: this used to be an append-only stack with
            // no concept of "forward" - browser-style navigation means a
            // fresh lookup after going Back must discard whatever was
            // ahead of the current position, exactly like visiting a new
            // page after clicking Back in a real browser.
            if let Some(i) = index {
                h.truncate(i + 1);
            }
            if h.last().map(|w| w.eq_ignore_ascii_case(&word)) != Some(true) {
                h.push(word.clone());
            }
            HISTORY_INDEX.with(|i| i.set(Some(h.len() - 1)));
        });
        add_to_combo_history(hwnd, &word);
        update_nav_buttons(hwnd);
    }

    let available = LOOKUP.with(|cell| cell.borrow().as_ref().map(|l| l.available()).unwrap_or(false));
    if !available {
        set_status(hwnd, "WordNet not installed.");
        return;
    }

    let entry = LOOKUP.with(|cell| {
        cell.borrow().as_ref().and_then(|l| l.lookup(&word))
    });

    let Some(entry) = entry else {
        set_status(hwnd, &format!("No entry for \"{word}\"."));
        set_definitions_text(hwnd, &format!("No entry for \"{word}\".\r\nWordNet has no exact match. Try a different spelling or a singular form."));
        clear_list(hwnd, DICT_ID_RESULTS_LIST);
        try_ai_thesaurus_fallback(hwnd, &word, Vec::new(), false, false);
        return;
    };

    let sense_count = entry.senses.len();
    set_status(hwnd, &format!("{sense_count} sense{} found.", if sense_count == 1 { "" } else { "s" }));

    // Build definitions text
    let mut defs = String::new();
    for (i, sense) in entry.senses.iter().enumerate() {
        let pos_name = match sense.pos {
            scanmaster_core::wordnet::Pos::Noun => "n.",
            scanmaster_core::wordnet::Pos::Verb => "v.",
            scanmaster_core::wordnet::Pos::Adjective => "adj.",
            scanmaster_core::wordnet::Pos::Adverb => "adv.",
        };
        defs.push_str(&format!("{}. ({}) {}\r\n", i + 1, pos_name, sense.definition));
        if !sense.examples.is_empty() {
            defs.push_str(&format!("   Example: {}\r\n", sense.examples.join("; ")));
        }
        if !sense.synonyms.is_empty() {
            defs.push_str(&format!("   Synonyms: {}\r\n", sense.synonyms.join(", ")));
        }
        if !sense.antonyms.is_empty() {
            defs.push_str(&format!("   Antonyms: {}\r\n", sense.antonyms.join(", ")));
        }
        defs.push('\n');
    }
    set_definitions_text(hwnd, defs.trim());

    // Populate results list with synonyms + antonyms + related
    let mut results: Vec<String> = Vec::new();
    let mut had_synonyms = false;
    let mut had_antonyms = false;
    for sense in &entry.senses {
        for s in &sense.synonyms {
            if !s.eq_ignore_ascii_case(&word) && !results.contains(s) {
                results.push(s.clone());
                had_synonyms = true;
            }
        }
        for a in &sense.antonyms {
            if !results.contains(a) { results.push(a.clone()); }
            had_antonyms = true;
        }
        for h in sense.hypernyms.iter().chain(sense.hyponyms.iter()) {
            if !results.contains(h) { results.push(h.clone()); }
        }
    }
    populate_list(hwnd, DICT_ID_RESULTS_LIST, &results);

    // Real gap closed: direct port of C#'s TryAiFallbackAsync
    // (DictionaryDialog.xaml.cs) - WordNet has excellent common-English
    // coverage but nothing for rare/technical/multi-word/proper-noun
    // queries. Fires only for whichever bucket (synonyms/antonyms)
    // WordNet came up empty on, silent when AI is disabled/unconfigured.
    try_ai_thesaurus_fallback(hwnd, &word, results, had_synonyms, had_antonyms);
}

/// Direct port of C#'s `AiThesaurus.LookupAsync` + `TryAiFallbackAsync`,
/// adapted to this port's single combined results list (C#'s tabbed UI
/// has separate Synonyms/Antonyms/Related listboxes to merge into - this
/// dialog has one `DICT_ID_RESULTS_LIST`, so AI-sourced words are
/// appended to it with an " (AI)" suffix instead of a separate visual
/// source tag, preserving the "this came from AI, not WordNet"
/// distinction C#'s per-list merge conveys). Synchronous, like every
/// other AI call in this port (`ai_assistant.rs`'s `do_send` sets the
/// same precedent, flagged there as blocking-the-UI-thread rather than
/// needing a real async runtime) - no new plumbing required, contrary to
/// this gap's earlier "needs real async AI-provider integration"
/// assessment.
fn try_ai_thesaurus_fallback(hwnd: HWND, word: &str, mut results: Vec<String>, had_synonyms: bool, had_antonyms: bool) {
    if had_synonyms && had_antonyms { return; }

    // The provider and model set for the Dictionary (Tools > Preferences > AI Tasks).
    let Ok(configured) = crate::ai_tasks::configured(crate::ai_tasks::AiTask::Dictionary) else { return };
    if crate::ai_providers::get(&configured.provider_key).is_none() { return; }
    let cfg = configured.cfg.clone();
    let provider_key = configured.provider_key.clone();

    set_status(hwnd, "Asking AI for extra synonyms...");

    // System prompt is a direct copy of C#'s AiThesaurus.SystemPrompt -
    // same JSON shape, same field names, so the parsing below matches
    // what the model has actually been told to produce.
    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt: "You are a concise thesaurus. Reply ONLY with a JSON object of the form \
            {\"synonyms\":[\"word\",...],\"antonyms\":[\"word\",...]} - no prose, \
            no code fences, no explanation. Return at most 15 synonyms and 10 \
            antonyms. If a category has no entries, use an empty array. Preserve \
            the part of speech implied by the input word.".to_string(),
        user_prompt: format!("Thesaurus lookup for: {word}"),
        temperature: 0.2,
        max_tokens: 512,
    };

    // On a worker thread (it used to block the whole app while waiting);
    // `on_ai_thesaurus_done` merges the reply if the word is still current.
    let hwnd_raw = hwnd.0 as usize;
    let word = word.to_string();
    std::thread::spawn(move || {
        let reply = match crate::ai_providers::get(&provider_key) {
            Some(provider) => provider.complete(&req, &cfg).map_err(|e| e.to_string()),
            None => Err("provider not recognised".to_string()),
        };
        *DICT_AI_RESULT.lock().unwrap() = Some((word, results, had_synonyms, had_antonyms, reply));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), DICT_WM_AI_DONE,
                windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0),
            );
        }
    });
}

fn on_ai_thesaurus_done(hwnd: HWND) {
    let Some((word, mut results, had_synonyms, had_antonyms, reply)) = DICT_AI_RESULT.lock().unwrap().take() else { return };
    if !get_text(hwnd, DICT_ID_WORD_BOX).trim().eq_ignore_ascii_case(word.trim()) {
        return; // another word has been looked up since
    }
    let Ok(reply) = reply else {
        set_status(hwnd, "AI thesaurus fallback returned no results.");
        return;
    };

    let Some((ai_synonyms, ai_antonyms)) = parse_ai_thesaurus_reply(&reply) else {
        set_status(hwnd, "AI thesaurus fallback returned no results.");
        return;
    };

    let mut added_any = false;
    if !had_synonyms {
        for s in ai_synonyms {
            if !results.iter().any(|r| r.eq_ignore_ascii_case(&s)) {
                results.push(format!("{s} (AI)"));
                added_any = true;
            }
        }
    }
    if !had_antonyms {
        for a in ai_antonyms {
            if !results.iter().any(|r| r.eq_ignore_ascii_case(&a)) {
                results.push(format!("{a} (AI)"));
                added_any = true;
            }
        }
    }

    if added_any {
        populate_list(hwnd, DICT_ID_RESULTS_LIST, &results);
        set_status(hwnd, "AI thesaurus results added.");
        framework::focus_control(hwnd, DICT_ID_RESULTS_LIST);
    } else {
        set_status(hwnd, "AI thesaurus fallback returned no results.");
    }
}

/// Extracts the JSON object from an LLM reply the same way C#'s
/// `AiThesaurus.Parse` does - LLMs sometimes wrap the payload in markdown
/// code fences or a leading prose sentence despite the system prompt, so
/// this searches for the first `{` ... matching last `}` rather than
/// trusting the reply to be pure JSON.
fn parse_ai_thesaurus_reply(reply: &str) -> Option<(Vec<String>, Vec<String>)> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    if end <= start { return None; }
    let json = &reply[start..=end];
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let read_array = |key: &str| -> Vec<String> {
        value.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    };
    let synonyms = read_array("synonyms");
    let antonyms = read_array("antonyms");
    if synonyms.is_empty() && antonyms.is_empty() { return None; }
    Some((synonyms, antonyms))
}

/// Moves one step back in the navigation history and re-looks-up that
/// word, without disturbing the history sequence itself (`add_to_history:
/// false`) - direct browser-style counterpart to `do_forward` below.
fn do_back(hwnd: HWND) {
    let target = HISTORY.with(|c| {
        let h = c.borrow();
        HISTORY_INDEX.with(|i| {
            let idx = i.get()?;
            if idx == 0 { return None; }
            let new_idx = idx - 1;
            i.set(Some(new_idx));
            h.get(new_idx).cloned()
        })
    });
    if let Some(word) = target {
        set_text(hwnd, DICT_ID_WORD_BOX, &word);
        do_lookup(hwnd, false);
    }
    update_nav_buttons(hwnd);
}

/// Moves one step forward in the navigation history - only reachable
/// after `do_back` has moved off the most recent entry (a fresh lookup
/// always truncates anything ahead of it, so Forward has nothing to do
/// unless the user just came from Back).
fn do_forward(hwnd: HWND) {
    let target = HISTORY.with(|c| {
        let h = c.borrow();
        HISTORY_INDEX.with(|i| {
            let idx = i.get()?;
            if idx + 1 >= h.len() { return None; }
            let new_idx = idx + 1;
            i.set(Some(new_idx));
            h.get(new_idx).cloned()
        })
    });
    if let Some(word) = target {
        set_text(hwnd, DICT_ID_WORD_BOX, &word);
        do_lookup(hwnd, false);
    }
    update_nav_buttons(hwnd);
}

fn update_nav_buttons(hwnd: HWND) {
    let (back_enabled, forward_enabled) = HISTORY.with(|c| {
        let h = c.borrow();
        HISTORY_INDEX.with(|i| match i.get() {
            Some(idx) => (idx > 0, idx + 1 < h.len()),
            None => (false, false),
        })
    });
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(btn) = GetDlgItem(Some(hwnd), DICT_ID_BACK_BTN) {
            super::framework::enable_control(btn, back_enabled);
        }
        if let Ok(btn) = GetDlgItem(Some(hwnd), DICT_ID_FORWARD_BTN) {
            super::framework::enable_control(btn, forward_enabled);
        }
    }
}

/// Adds `word` to the Word combo's dropdown list if it isn't already
/// there (case-insensitive, matching `CB_FINDSTRINGEXACT`'s own
/// matching) - this is the persistent "history of words looked up" the
/// user asked for, separate from the linear Back/Forward sequence above
/// (which can legitimately revisit the same word more than once; the
/// dropdown should only ever list it the once). New entries go in at
/// the top so the most recently looked-up word is the first thing the
/// dropdown shows.
fn add_to_combo_history(hwnd: HWND, word: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        const CB_FINDSTRINGEXACT: u32 = 0x0158;
        const CB_INSERTSTRING: u32 = 0x014A;
        let Ok(combo) = GetDlgItem(Some(hwnd), DICT_ID_WORD_BOX) else { return };
        let wide = framework::to_wide(word);
        let found = SendMessageW(combo, CB_FINDSTRINGEXACT, Some(WPARAM(usize::MAX)), Some(LPARAM(wide.as_ptr() as isize))).0;
        if found == -1 {
            let _ = SendMessageW(combo, CB_INSERTSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn populate_list(hwnd: HWND, id: i32, items: &[String]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for item in items {
                let wide = framework::to_wide(item);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

fn clear_list(hwnd: HWND, id: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn get_selected_list_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 256];
                let len = SendMessageW(list, LB_GETTEXT, Some(WPARAM(sel as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return String::from_utf16_lossy(&buf[..len]);
            }
        }
    }
    String::new()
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

fn set_status(hwnd: HWND, text: &str) {
    set_text(hwnd, DICT_ID_STATUS, text);
}

/// Real bug fixed here: `WM_SETTEXT` on an `EDIT` control that currently
/// has keyboard focus selects the ENTIRE new text - a well-known Win32
/// quirk. Sending `EM_SETSEL(0,0)` immediately after `WM_SETTEXT` is the
/// usual textbook fix, but it was reported still selecting everything in
/// practice, so this takes the more bulletproof route instead of trying
/// a second time to win whatever race was defeating it: if the
/// Definitions box currently has keyboard focus, move focus away
/// *before* the text changes (to the Word combo, a reasonable place to
/// land - ready for the next search) so the "has focus at WM_SETTEXT
/// time" trigger condition for the auto-select-all never occurs in the
/// first place, then restore focus afterward so a screen reader user
/// who'd tabbed into the box to read isn't unexpectedly bounced out of
/// it. `EM_SETSEL(0,0)`/`EM_SCROLLCARET` stay as a second layer, matching
/// the C# dialog's own `DefinitionsBox.CaretIndex = 0; DefinitionsBox.
/// ScrollToHome();`, which the Rust port never replicated at all before
/// this fix.
fn set_definitions_text(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, SetWindowTextW};
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
        const EM_SETSEL: u32 = 0x00B1;
        const EM_SCROLLCARET: u32 = 0x00B7;

        let Ok(child) = GetDlgItem(Some(hwnd), DICT_ID_DEFINITIONS_BOX) else { return };
        let had_focus = GetFocus() == child;
        if had_focus {
            if let Ok(word_box) = GetDlgItem(Some(hwnd), DICT_ID_WORD_BOX) {
                let _ = SetFocus(Some(word_box));
            }
        }

        let wide = framework::to_wide(text);
        let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        let _ = SendMessageW(child, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        let _ = SendMessageW(child, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));

        if had_focus {
            let _ = SetFocus(Some(child));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clean_json_reply() {
        let reply = r#"{"synonyms":["happy","glad"],"antonyms":["sad"]}"#;
        let (syn, ant) = parse_ai_thesaurus_reply(reply).unwrap();
        assert_eq!(syn, vec!["happy".to_string(), "glad".to_string()]);
        assert_eq!(ant, vec!["sad".to_string()]);
    }

    /// LLMs sometimes ignore "no prose, no code fences" - matches C#'s
    /// `AiThesaurus.Parse`'s own real-world-tolerant extraction.
    #[test]
    fn parses_reply_wrapped_in_markdown_fence_and_prose() {
        let reply = "Sure, here you go:\n```json\n{\"synonyms\":[\"quick\"],\"antonyms\":[]}\n```\nHope that helps!";
        let (syn, ant) = parse_ai_thesaurus_reply(reply).unwrap();
        assert_eq!(syn, vec!["quick".to_string()]);
        assert!(ant.is_empty());
    }

    #[test]
    fn empty_arrays_in_both_buckets_is_treated_as_no_result() {
        assert!(parse_ai_thesaurus_reply(r#"{"synonyms":[],"antonyms":[]}"#).is_none());
    }

    #[test]
    fn garbage_reply_is_treated_as_no_result() {
        assert!(parse_ai_thesaurus_reply("I'm not sure what you mean.").is_none());
        assert!(parse_ai_thesaurus_reply("").is_none());
    }

    #[test]
    fn blank_entries_are_dropped_but_duplicates_are_not_this_functions_job() {
        let reply = r#"{"synonyms":["big","  ","big","large"],"antonyms":[]}"#;
        let (syn, _) = parse_ai_thesaurus_reply(reply).unwrap();
        // Real behavior: this parser trims/drops blanks but (unlike C#'s
        // Parse, which also de-dupes case-insensitively) doesn't de-dupe
        // itself - try_ai_thesaurus_fallback's own merge loop is what
        // de-dupes against the combined results list. Locks in what this
        // function actually does today rather than asserting an
        // aspiration.
        assert_eq!(syn, vec!["big".to_string(), "big".to_string(), "large".to_string()]);
    }
}