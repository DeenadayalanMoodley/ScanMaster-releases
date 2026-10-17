//! Spell Check dialog (Tier 1 item 2 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Hand-laid Win32 dialog mirroring the C# `SpellCheckDialog.xaml` —
//! one `CreateWindowExW` per child control, plus a single
//! `WNDCLASSW` for the dialog's own top-level window. All the
//! scaffolding (control factory, `LazyDialog`, `to_wide`,
//! `get_control_text`, `set_control_text`, `is_checked`) lives in
//! `super::framework`, which is the same module `dialogs::find_replace`
//! uses.
//!
//! ## Behaviour parity with the C# original
//!
//! - **Algorithm.** Re-fetch the document and re-split into words on
//!   every pass of the outer scan loop (NOT a stale pre-split list) so
//!   that a ChangeAll auto-replace that changes the text length never
//!   invalidates the offsets of subsequent words. Direct port of
//!   `SpellCheckDialog.xaml.cs::FindNext`.
//! - **Session-scoped ignore.** `Ignore` and `IgnoreAll` both add the
//!   current word to a per-session `HashSet` (cleared when the dialog
//!   closes); persistent additions go through `Add` (Hunspell personal
//!   dictionary). Matches Word's "Ignore" semantics.
//! - **Undo.** Plain character-offset undo stack, just like the C#
//!   version's `Stack<UndoEntry>`. Only the top-of-stack entry is ever
//!   used (matches the old code's documented choice, no full rollback).
//!   For ChangeAll the auto-replace rule is also dropped on undo, so
//!   subsequent occurrences re-surface rather than silently rewriting.
//! - **Language combo.** Enumerates `<home>/tools/dictionaries/*`
//!   folders that contain a `.aff` file, swaps the `SpellChecker`
//!   instance on selection, and persists the choice via
//!   `prefs.spell_lang`. Direct port of `PopulateLanguages` +
//!   `LangCombo_SelectionChanged`.
//!
//! ## Cross-module dependencies
//!
//! All state-coupling goes through the three `pub(crate)` accessors in
//! `main.rs`:
//!
//! - `crate::app_paths_for_dialogs()` -> `<home>/tools/dictionaries`
//! - `crate::preferences_db_for_dialogs()` -> `prefs.spell_lang` (r/w)
//! - `crate::speak_text_via_main(text)` -> Pronounce/SpellOut/SpeakContext
//! - `crate::richedit_bridge_clone()` -> `RichEditBridge` for `get_text_range` / `replace_range` / `select`

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush, HBRUSH};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW,
    ShowWindow, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW,
    WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use crate::spell_checker::SpellChecker;

use super::framework;
use super::spell_check_constants::{
    DEFAULT_SPELL_LANG, MAX_SUGGESTIONS, SC_ID_ADD_BTN, SC_ID_CHANGE_ALL_BTN, SC_ID_CHANGE_BTN,
    SC_ID_CHANGE_BTN_ACTION, SC_ID_CLOSE_BTN, SC_ID_CONTEXT_BOX, SC_ID_IGNORE_ALL_BTN,
    SC_ID_IGNORE_BTN, SC_ID_LANG_COMBO, SC_ID_PRONOUNCE_BTN, SC_ID_SPELL_OUT_BTN,
    SC_ID_SPEAK_CONTEXT_BTN, SC_ID_STATUS, SC_ID_SUGGESTIONS_LIST, SC_ID_UNDO_BTN,
    SC_ID_UNKNOWN_BOX, WINDOW_CLASS_NAME, WINDOW_TITLE,
};

// ---------------------------------------------------------------------------
// Per-dialog state
// ---------------------------------------------------------------------------

/// Child-control handles for the dialog. Populated once at creation
/// time by `create_spell_check_dialog`; read by the button handlers
/// to pull live field values (never recomputed via a HWND search).
#[allow(dead_code)]
struct SpellCheckControls {
    unknown_box: HWND,
    change_to_box: HWND,
    context_box: HWND,
    suggestions_list: HWND,
    lang_combo: HWND,
    pronounce_btn: HWND,
    spell_out_btn: HWND,
    speak_context_btn: HWND,
    ignore_btn: HWND,
    ignore_all_btn: HWND,
    change_btn: HWND,
    change_all_btn: HWND,
    add_btn: HWND,
    undo_btn: HWND,
    status: HWND,
}

/// One entry on the dialog's undo stack. Plain character offsets
/// (instead of WPF TextPointers) — matches the C# port; only the
/// top-of-stack entry is ever used.
struct UndoEntry {
    start: i32,
    replaced_length: i32,
    original_text: String,
    /// `Some(key)` for Change All (so the auto-replace rule can be
    /// dropped on undo), `None` for plain Change. Direct port of the
    /// C# `UndoEntry.ChangeAllKey` field.
    change_all_key: Option<String>,
}

/// Per-session spell-check state. Mirrors the C# `SpellCheckDialog`'s
/// private fields. Lives in a `RefCell` so the wndproc can mutate it
/// from `WM_COMMAND` and the `show_*` entry points can read it.
struct SpellCheckState {
    checker: SpellChecker,
    /// Session-scoped ignore list — cleared when the dialog closes so
    /// the next F7 run re-flags previously-ignored words. Permanent
    /// additions go through "Add to dictionary" (Hunspell personal
    /// dictionary), not this set.
    ignored: HashSet<String>,
    /// Auto-replace rules set by "Change All" — word -> replacement.
    /// Dropped on Undo of that specific Change All, matching C#.
    change_all: HashMap<String, String>,
    undo: Vec<UndoEntry>,
    /// `true` while `PopulateLanguages` is filling the language combo
    /// so its `SelectionChanged` handler doesn't rebuild the checker
    /// mid-init (matches the C# `_initialPopulating` field's purpose).
    initial_populating: bool,
    /// Next character offset to scan from; advanced past every
    /// matched/skip/replaced word. `(start, end)` of the currently
    /// surfaced miss; `None` between dialog open and the first miss.
    search_from: i32,
    current_match: Option<(i32, i32)>,
    /// Where the check started (the cursor); after reaching the end it
    /// continues from the top up to here, as in Word.
    started_at: i32,
    wrapped: bool,
    /// What the boxes held when the misspelling was shown, so an edit made in them can be told: the word, the
    /// paragraph around it and where that paragraph starts in the document.
    unknown_text: String,
    context_text: String,
    context_start: i32,
}

thread_local! {
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static CONTROLS: RefCell<Option<SpellCheckControls>> = const { RefCell::new(None) };
    static STATE: RefCell<Option<SpellCheckState>> = const { RefCell::new(None) };

    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// A language chosen while its dictionary was still loading.
    static PENDING_LANG: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Timer that retries while a dictionary loads in the background.
const DICTIONARY_TIMER: usize = 0x5350;

/// Dictionary timer tick: carry on once the dictionary is ready.
fn on_dictionary_timer(hwnd: HWND) {
    let pending_lang = PENDING_LANG.with(|c| c.borrow().clone());
    let paths = crate::app_paths_for_dialogs().ok();
    let dict_root = paths.as_ref().map(|p| SpellChecker::default_dictionary_root(&p.home_directory)).unwrap_or_else(|| PathBuf::from("tools").join("dictionaries"));
    let lang = pending_lang.clone().or_else(|| crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.spell_lang"))).unwrap_or_else(|| DEFAULT_SPELL_LANG.to_string());
    if SpellChecker::try_new(&lang, &dict_root).is_none() && STATE.with(|c| c.borrow().is_none()) {
        // Still loading - unless the chosen language has no dictionary at all
        // (then initialise_session falls back to an installed one).
        let installed = enumerate_languages(&dict_root).iter().any(|c| c.tag == lang);
        if installed {
            return;
        }
    }
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), DICTIONARY_TIMER);
    }
    if let Some(tag) = pending_lang {
        PENDING_LANG.with(|c| *c.borrow_mut() = None);
        if SpellChecker::try_new(&tag, &dict_root).is_some() {
            on_lang_changed(tag);
        }
    } else {
        initialise_session(hwnd);
        if let Some(t) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.unknown_box)) {
            unsafe {
                let _ = SetFocus(Some(t));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public entry points (called from main.rs)
// ---------------------------------------------------------------------------

/// Open the Spell Check dialog, creating it if this is the first
/// show. Called from `main.rs` when the user invokes
/// `Tools > Spelling…` (F7) or clicks the menu item.
///
/// Real bug fixed here (user-reported: "the spellchecker does not work.
/// Activating it seems to do nothing"): `initialise_session` (which
/// resets scan state to the top of the document and runs the first
/// `find_next()` - the whole reason the dialog does anything at all) used
/// to run only inside `ensure_dialog`'s ONE-TIME window-creation branch.
/// The very first Spelling check in a session worked fine; every
/// subsequent one just re-`ShowWindow`d the same cached dialog with
/// whatever stale state (or a "Spelling check complete" screen) was left
/// over from the last session, never re-scanning - indistinguishable
/// from "does nothing" to a user re-opening it. C#'s own dialog doesn't
/// have this problem because it constructs a brand new
/// `SpellCheckDialog` (and calls `FindNext()` in its constructor) every
/// time Spelling is invoked; re-running `initialise_session` on every
/// show is the direct equivalent for this port's cached-window design.
pub(crate) fn show_spell_check_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));

    let hwnd = ensure_dialog();
    initialise_session(hwnd);
    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    // Move keyboard focus to the "Not in dictionary" box so the user
    // can hear the current miss without needing to tab first.
    let target = CONTROLS.with(|cell| cell.borrow().as_ref().map(|c| c.unknown_box));
    if let Some(t) = target {
        unsafe {
            let _ = SetFocus(Some(t));
        }
    }
}

/// Called from the main message pump loop for every non-`WM_QUIT`
/// message. Returns `true` when `IsDialogMessageW` consumed the
/// message (so the pump should NOT also route it through
/// `TranslateAcceleratorW` / `TranslateMessage` / `DispatchMessageW`).
///
/// Safe to call unconditionally — `IsDialogMessageW` checks
/// internally whether the target window has focus, and only consumes
/// dialog-navigation keys (Tab, Shift+Tab, Enter, Escape), never
/// ordinary typing.
pub(crate) fn route_spell_check_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow()
            .map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() })
            .unwrap_or(false)
    })
}

// ---------------------------------------------------------------------------
// Window class registration + dialog creation
// ---------------------------------------------------------------------------

/// Ensure the dialog's HWND exists (lazy-create on first show).
/// Creates the window class once, then the window + child controls.
fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        register_spell_check_class(instance);

        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                460,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(spell check dialog) failed")
        };
        create_spell_check_controls(hwnd, instance);

        // Real session initialisation (language combo, scan state,
        // first find_next()) now runs on every `show_spell_check_dialog`
        // call, not just here on first creation - see that function's
        // own doc comment for the bug this fixes. Nothing to do here
        // beyond building the controls.

        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_spell_check_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    let menu_name = PCWSTR::null();
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(spell_check_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: menu_name,
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        // Ignore "already registered" — RegisterClassW is idempotent
        // in our usage; if a previous run somehow left a class with
        // the same name, that's a real bug we'd want to know about,
        // but the cost of failing fast here is high.
        let _ = RegisterClassW(&wc);
    }
}

/// Build every child control declared in the C# `SpellCheckDialog.xaml`.
/// Layout matches the C# 2-column grid (absolute pixel positions — no
/// WM_SIZE reflow) for the same reason every real spell dialog uses
/// them: the controls are static, only the Suggestions LISTBOX grows.
fn create_spell_check_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let static_class = framework::to_wide("STATIC");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Left column: Not in dictionary, Context, Suggestions, Status.
    framework::control(hwnd, instance, &static_class, "&Not in dictionary (you can edit it):", 0, 10, 14, 130, 18, 0);
    let unknown_box = framework::control(
        hwnd,
        instance,
        &edit_class,
        "",
        framework::EDIT_STYLE,
        10,
        34,
        470,
        22,
        SC_ID_UNKNOWN_BOX,
    );

    framework::control(hwnd, instance, &static_class, "C&ontext (you can edit it, then Change):", 0, 10, 64, 130, 18, 0);
    // Real bug found via the same wrong-constant pattern as
    // ES_READONLY/ES_MULTILINE elsewhere: `0x0020` was labeled
    // ES_AUTOVSCROLL in a comment, but real ES_AUTOVSCROLL is 0x0040 -
    // 0x0020 is actually ES_PASSWORD, which would have masked this
    // context-sentence display as a row of password dots.
    let context_box = framework::control(
        hwnd,
        instance,
        &edit_class,
        "",
        framework::MULTILINE_STYLE,
        10,
        84,
        470,
        80,
        SC_ID_CONTEXT_BOX,
    );
    // An editable multiline box wants literal Tabs by default and would trap the Tab key.
    framework::disable_tab_capture(context_box);

    framework::control(hwnd, instance, &static_class, "Change &to:", 0, 10, 172, 130, 18, 0);
    let change_to_box = framework::control(
        hwnd,
        instance,
        &edit_class,
        "",
        framework::EDIT_STYLE,
        10,
        192,
        470,
        22,
        SC_ID_CHANGE_BTN,
    );

    framework::control(hwnd, instance, &static_class, "&Suggestions:", 0, 10, 222, 130, 18, 0);
    // Real, major bug: `0x0020` was mislabeled LBS_NOTIFY (real value
    // 0x0001; 0x0020 is actually LBS_OWNERDRAWVARIABLE) - with no
    // WM_DRAWITEM handler anywhere in this file, an owner-drawn listbox
    // never paints anything, so this Suggestions list has been rendering
    // completely blank. `0x1000` was likewise mislabeled LBS_SORT (real
    // value 0x0002; 0x1000 is LBS_DISABLENOSCROLL). Found while fixing the
    // same wrong-constant class in symbol.rs/font.rs/grammar.rs.
    let suggestions_list = framework::control(
        hwnd,
        instance,
        &listbox_class,
        "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* LBS_NOTIFY */
            | 0x0002 /* LBS_SORT */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0,
        10,
        242,
        470,
        130,
        SC_ID_SUGGESTIONS_LIST,
    );

    let status = framework::control(hwnd, instance, &static_class, "", 0, 10, 380, 470, 18, SC_ID_STATUS);

    // Right column: Language + all action buttons.
    framework::control(hwnd, instance, &static_class, "&Language:", 0, 490, 14, 130, 18, 0);
    let lang_combo = framework::control(
        hwnd,
        instance,
        &combobox_class,
        "",
        // Real values: CBS_DROPDOWNLIST is 0x0003 (not CBS_DROPDOWN, which
        // is 0x0002), CBS_SORT is 0x0100 (not 0x0002, which is
        // CBS_DROPDOWN) - low-impact here since 0x0002 is already a subset
        // of 0x0003 so the OR was a no-op, but fixed for correctness while
        // hunting the same wrong-constant class elsewhere in this file.
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0003 /* CBS_DROPDOWNLIST */
            | 0x0100 /* CBS_SORT */,
        490,
        34,
        130,
        200,
        SC_ID_LANG_COMBO,
    );

    let pronounce_btn = framework::control(
        hwnd, instance, &button_class, "&Pronounce",
        framework::PUSHBUTTON_STYLE, 490, 64, 130, 26, SC_ID_PRONOUNCE_BTN,
    );
    let spell_out_btn = framework::control(
        hwnd, instance, &button_class, "Sp&ell out",
        framework::PUSHBUTTON_STYLE, 490, 94, 130, 26, SC_ID_SPELL_OUT_BTN,
    );
    let speak_context_btn = framework::control(
        hwnd, instance, &button_class, "Speak conte&xt",
        framework::PUSHBUTTON_STYLE, 490, 124, 130, 26, SC_ID_SPEAK_CONTEXT_BTN,
    );

    framework::control(
        hwnd, instance, &static_class, "",
        0x0010 /* SS_ETCHEDHORZ */, 490, 156, 130, 2, 0,
    );

    let ignore_btn = framework::control(
        hwnd, instance, &button_class, "&Ignore",
        framework::PUSHBUTTON_STYLE, 490, 164, 130, 26, SC_ID_IGNORE_BTN,
    );
    let ignore_all_btn = framework::control(
        hwnd, instance, &button_class, "I&gnore all",
        framework::PUSHBUTTON_STYLE, 490, 194, 130, 26, SC_ID_IGNORE_ALL_BTN,
    );
    let change_btn = framework::control(
        hwnd, instance, &button_class, "&Change",
        framework::PUSHBUTTON_STYLE, 490, 224, 130, 26, SC_ID_CHANGE_BTN_ACTION,
    );
    let change_all_btn = framework::control(
        hwnd, instance, &button_class, "C&hange all",
        framework::PUSHBUTTON_STYLE, 490, 254, 130, 26, SC_ID_CHANGE_ALL_BTN,
    );
    let add_btn = framework::control(
        hwnd, instance, &button_class, "&Add",
        framework::PUSHBUTTON_STYLE, 490, 284, 130, 26, SC_ID_ADD_BTN,
    );

    framework::control(
        hwnd, instance, &static_class, "",
        0x0010 /* SS_ETCHEDHORZ */, 490, 316, 130, 2, 0,
    );
    let undo_btn = framework::control(
        hwnd, instance, &button_class, "&Undo change",
        framework::PUSHBUTTON_STYLE, 490, 324, 130, 26, SC_ID_UNDO_BTN,
    );
    unsafe { let _ = EnableWindow(undo_btn, false); }

    framework::control(
        hwnd, instance, &static_class, "",
        0x0010 /* SS_ETCHEDHORZ */, 490, 356, 130, 2, 0,
    );
    let close_btn = framework::control(
        hwnd, instance, &button_class, "Close",
        framework::PUSHBUTTON_STYLE, 490, 384, 130, 26, SC_ID_CLOSE_BTN,
    );
    let _ = close_btn;

    CONTROLS.with(|cell| {
        *cell.borrow_mut() = Some(SpellCheckControls {
            unknown_box,
            change_to_box,
            context_box,
            suggestions_list,
            lang_combo,
            pronounce_btn,
            spell_out_btn,
            speak_context_btn,
            ignore_btn,
            ignore_all_btn,
            change_btn,
            change_all_btn,
            add_btn,
            undo_btn,
            status,
        });
    });
}

// ---------------------------------------------------------------------------
// First-show initialisation + language-combo population
// ---------------------------------------------------------------------------

/// One row in the language combo. Stored as a tagged pair so we can
/// rebuild the `SpellChecker` (which takes a language tag, not a
/// display string) on selection.
#[derive(Clone)]
struct LangChoice {
    tag: String,
    display: String,
}

/// Populate the language combo from `<home>/tools/dictionaries/<lang>/`,
/// persist `prefs.spell_lang`, and kick off the first `FindNext`. Direct
/// port of `PopulateLanguages` + the `Loaded` handler in
/// `SpellCheckDialog.xaml.cs`.
fn initialise_session(hwnd: HWND) {
    let paths = crate::app_paths_for_dialogs().ok();
    let dict_root = paths
        .as_ref()
        .map(|p| SpellChecker::default_dictionary_root(&p.home_directory))
        .unwrap_or_else(|| PathBuf::from("tools").join("dictionaries"));

    // Resolve which language to use: prefer persisted preference, else
    // match `DEFAULT_SPELL_LANG`, else first folder under the dict root.
    let pref_lang = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.spell_lang"))
        .unwrap_or_else(|| DEFAULT_SPELL_LANG.to_string());

    let choices = enumerate_languages(&dict_root);
    let tags: Vec<String> = choices.iter().map(|c| c.tag.clone()).collect();
    let selected_tag = crate::spell_checker::best_installed(&pref_lang, &tags)
        .or_else(|| crate::spell_checker::best_installed(DEFAULT_SPELL_LANG, &tags))
        .or_else(|| tags.first().cloned())
        .unwrap_or_else(|| pref_lang.clone());

    let lang_combo = CONTROLS.with(|cell| {
        cell.borrow().as_ref().map(|c| c.lang_combo)
    });
    if let Some(combo) = lang_combo {
        // Suspend the SelectionChanged handler while we populate, so
        // setting `SelectedIndex` doesn't re-create the checker.
        STATE.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                s.initial_populating = true;
            }
        });
        populate_lang_combo(combo, &choices, &selected_tag);
        STATE.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                s.initial_populating = false;
            }
        });
    }

    // The dictionary is built in the background (about half a minute the
    // first time); until it's ready the dialog says so and a timer retries.
    let Some(checker) = SpellChecker::try_new(&selected_tag, &dict_root) else {
        STATE.with(|cell| *cell.borrow_mut() = None);
        set_status("Loading the dictionary. This takes about half a minute the first time; checking starts by itself.");
        if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.unknown_box)) {
            framework::set_control_text(c, "(loading the dictionary)");
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), DICTIONARY_TIMER, 500, None);
        }
        return;
    };
    let start = crate::with_active_editor(|editor| word_start_before(editor, editor.selection().start)).unwrap_or(0);
    STATE.with(|cell| {
        *cell.borrow_mut() = Some(SpellCheckState {
            checker,
            ignored: HashSet::new(),
            change_all: HashMap::new(),
            undo: Vec::new(),
            initial_populating: false,
            search_from: start,
            current_match: None,
            unknown_text: String::new(),
            context_text: String::new(),
            context_start: 0,
            started_at: start,
            wrapped: start == 0,
        });
    });

    find_next();
    let _ = hwnd;
}

/// Enumerate `<dict_root>/*` directories that contain at least one
/// `.aff` file. Sorted alphabetically, matching the C# `OrderBy(d => d)`.
fn enumerate_languages(dict_root: &std::path::Path) -> Vec<LangChoice> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dict_root) {
        let mut entries: Vec<_> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.is_empty() {
                continue;
            }
            let path = entry.path();
            let has_aff = std::fs::read_dir(&path)
                .map(|rd| rd.filter_map(|e| e.ok()).any(|e| {
                    e.path().extension().and_then(|x| x.to_str()) == Some("aff")
                }))
                .unwrap_or(false);
            if !has_aff {
                continue;
            }
            out.push(LangChoice {
                tag: name.clone(),
                display: friendly_lang_name(&name),
            });
        }
    }
    out
}

/// Best-effort display name; falls back to the raw tag on lookup
/// failure (matches the C# `FriendlyName`'s try/catch around
/// `CultureInfo.GetCultureInfo`).
fn friendly_lang_name(tag: &str) -> String {
    let normalised = tag.replace('_', "-");
    if let Some(display) = locale_name_lookup(&normalised) {
        format!("{display}  ({tag})")
    } else {
        tag.to_string()
    }
}

/// Tiny lookup table for the ~17 dictionary tags ScanMaster ships
/// dictionaries for in `tools/dictionaries/`. Returns `None` for
/// unknown tags so the caller falls back to the raw tag — same as
/// the C# version's `catch { return tag; }`.
fn locale_name_lookup(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "en" => "English (United States)",
        "en-GB" => "English (United Kingdom)",
        "en-AU" => "English (Australia)",
        "en-CA" => "English (Canada)",
        "fr" => "French (France)",
        "fr-CA" => "French (Canada)",
        "de" => "German (Germany)",
        "es" => "Spanish (Spain)",
        "it" => "Italian (Italy)",
        "pt-BR" => "Portuguese (Brazil)",
        "pt-PT" => "Portuguese (Portugal)",
        "ru" => "Russian (Russia)",
        "pl" => "Polish (Poland)",
        "tr" => "Turkish (Turkey)",
        "nl" => "Dutch (Netherlands)",
        "cs" => "Czech (Czechia)",
        "uk" => "Ukrainian (Ukraine)",
        _ => return None,
    })
}

/// Fill the COMBOBOX with one row per language. Uses Win32
/// `CB_ADDSTRING` (string-only) and stores the tag as the
/// item-data (lParam) so the SelectionChanged handler can read it
/// back via `CB_GETITEMDATA`. Matches what `LangCombo.SelectedValue`
/// did in the C# WPF code.
fn populate_lang_combo(combo: HWND, choices: &[LangChoice], selected_tag: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETITEMDATA, CB_SETCURSEL};
        for choice in choices {
            let wide = framework::to_wide(&choice.display);
            let idx = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize))).0 as i32;
            // Store the language tag as the item data so SelectionChanged
            // can resolve it without a parallel Vec lookup.
            let tag_w = framework::to_wide(&choice.tag);
            let tag_box = Box::into_raw(Box::new(tag_w)) as isize;
            let _ = SendMessageW(combo, CB_SETITEMDATA, Some(WPARAM(idx as usize)), Some(LPARAM(tag_box)));
        }
        if let Some(pos) = choices.iter().position(|c| c.tag == selected_tag) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(pos as usize)), Some(LPARAM(0)));
        }
    }
}

/// Read the language tag stored as item-data for `combo`'s current
/// selection. Returns the same tag used to populate the combo.
fn current_lang_tag(combo: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_GETCURSEL, CB_GETITEMDATA};
        let idx = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        if idx < 0 {
            return None;
        }
        let raw = SendMessageW(combo, CB_GETITEMDATA, Some(WPARAM(idx as usize)), Some(LPARAM(0))).0 as isize;
        if raw == 0 {
            return None;
        }
        let wide_ptr = raw as *const u16;
        // Reconstruct the owned Vec<u16> so we can free it. Box::from_raw
        // requires the exact layout used in `populate_lang_combo`.
        let len = (0..).take_while(|&i| *wide_ptr.add(i) != 0).count();
        let slice = std::slice::from_raw_parts(wide_ptr, len);
        let s = String::from_utf16_lossy(slice);
        // Reclaim the heap allocation so we don't leak per click.
        let _ = Box::from_raw(wide_ptr as *mut u16);
        Some(s)
    }
}

// ---------------------------------------------------------------------------
// WndProc — handles WM_COMMAND dispatch for all 15 child controls
// ---------------------------------------------------------------------------

unsafe extern "system" fn spell_check_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            close_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            dispatch_command(hwnd, id, code, lparam);
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == DICTIONARY_TIMER => {
            on_dictionary_timer(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn dispatch_command(hwnd: HWND, id: i32, code: u16, lparam: LPARAM) {
    use windows::Win32::UI::WindowsAndMessaging::CBN_SELCHANGE;
    match id {
        SC_ID_CLOSE_BTN => close_dialog(hwnd),
        SC_ID_IGNORE_BTN => do_ignore(),
        SC_ID_IGNORE_ALL_BTN => do_ignore(),
        SC_ID_CHANGE_BTN_ACTION => do_change(false),
        SC_ID_CHANGE_ALL_BTN => do_change(true),
        SC_ID_ADD_BTN => do_add(),
        SC_ID_UNDO_BTN => do_undo(),
        SC_ID_PRONOUNCE_BTN => speak_current_unknown(),
        SC_ID_SPELL_OUT_BTN => speak_spell_out(),
        SC_ID_SPEAK_CONTEXT_BTN => speak_current_context(),
        SC_ID_SUGGESTIONS_LIST => {
            // LBN_SELCHANGE = 1 in Win32. When the user picks a row,
            // copy it into the "Change to" box.
            use windows::Win32::UI::WindowsAndMessaging::LB_GETCURSEL;
            use windows::Win32::UI::WindowsAndMessaging::LB_GETTEXT;
            if code == 1 {
                unsafe {
                    let sel = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                        CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.suggestions_list).unwrap_or(HWND(std::ptr::null_mut()))),
                        LB_GETCURSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    ).0 as i32;
                    if sel >= 0 {
                        let mut buf = [0u16; 256];
                        let len = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                            CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.suggestions_list).unwrap_or(HWND(std::ptr::null_mut()))),
                            LB_GETTEXT,
                            Some(WPARAM(sel as usize)),
                            Some(LPARAM(buf.as_mut_ptr() as isize)),
                        ).0 as usize;
                        let text = String::from_utf16_lossy(&buf[..len]);
                        if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.change_to_box)) {
                            framework::set_control_text(c, &text);
                        }
                    }
                }
            }
        }
        SC_ID_LANG_COMBO if code == CBN_SELCHANGE as u16 => {
            let combo = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.lang_combo).unwrap_or(HWND(std::ptr::null_mut())));
            if let Some(tag) = current_lang_tag(combo) {
                on_lang_changed(tag);
            }
        }
        _ => { let _ = (hwnd, lparam); }
    }
}

fn close_dialog(hwnd: HWND) {
    framework::hide_dialog(hwnd);
    // Clear session-scoped state so the next F7 re-flags previously
    // ignored words (matches the C# "Ignored" HashSet's per-instance
    // scope — the dialog is single-instance so closing == discarding).
    STATE.with(|cell| *cell.borrow_mut() = None);
}

// ---------------------------------------------------------------------------
// Button handlers
// ---------------------------------------------------------------------------

fn do_ignore() {
    let unknown = current_unknown_text();
    if unknown.is_empty() {
        return;
    }
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.ignored.insert(unknown);
        }
    });
    find_next();
}

fn do_add() {
    let unknown = current_unknown_text();
    if unknown.is_empty() {
        return;
    }
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.checker.add_word(&unknown);
        }
    });
    find_next();
}

fn do_change(change_all: bool) {
    // A fix typed into the Context box (a missing space between two words, say) comes first.
    if apply_context_edit() {
        return;
    }
    // Then a fix typed over the word itself; else the "Change to" text.
    let word_now = CONTROLS
        .with(|c| c.borrow().as_ref().map(|x| framework::get_control_text(x.unknown_box)))
        .unwrap_or_default();
    let word_edited = !word_now.is_empty() && word_now != current_unknown_text();
    let replacement = if word_edited {
        word_now
    } else {
        CONTROLS
            .with(|c| c.borrow().as_ref().map(|x| framework::get_control_text(x.change_to_box)))
            .unwrap_or_default()
    };
    if replacement.is_empty() {
        return;
    }
    let m = STATE.with(|c| c.borrow().as_ref().and_then(|s| s.current_match));
    let Some((start, end)) = m else { return };
    let unknown = current_unknown_text();

    let Some(original) = crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let orig = editor.text_range(SelectionRange { start, end });
        editor.replace_range(SelectionRange { start, end }, &replacement);
        orig
    }) else { return };

    // Persist the rule for ChangeAll so future occurrences auto-rewrite
    // without re-prompting. The C# code uses the unknown word (without
    // trailing punctuation) as the key.
    let key = if change_all && !unknown.is_empty() {
        let cleaned = unknown.trim_matches(|c: char| !c.is_alphabetic()).to_string();
        if !cleaned.is_empty() {
            Some(cleaned.clone())
        } else {
            Some(unknown.clone())
        }
    } else {
        None
    };

    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            if let Some(ref k) = key {
                s.change_all.insert(k.clone(), replacement.clone());
            }
            s.undo.push(UndoEntry {
                start,
                replaced_length: replacement.encode_utf16().count() as i32,
                original_text: original,
                change_all_key: key,
            });
            s.search_from = start + replacement.encode_utf16().count() as i32;
            s.current_match = None;
        }
    });
    refresh_undo_enabled();
    find_next();
}

fn do_undo() {
    let entry = STATE.with(|cell| {
        cell.borrow_mut().as_mut().and_then(|s| s.undo.pop())
    });
    let Some(entry) = entry else { return };
    // Where the check goes on from: the start of the word the change was in, so a word that was split by an
    // edit in the context (and is whole again now) is found again.
    let resume = crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        // Best-effort: if a later edit invalidated the offset, the
        // replacement lands at a wrong spot. Matches the C# version's
        // try/catch ("offsets invalidated by a later edit --
        // best-effort revert").
        editor.replace_range(
            SelectionRange { start: entry.start, end: entry.start + entry.replaced_length },
            &entry.original_text,
        );
        word_start_before(editor, entry.start)
    })
    .unwrap_or(entry.start);
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            if let Some(ref key) = entry.change_all_key {
                s.change_all.remove(key);
            }
            s.search_from = resume;
            s.current_match = None;
            set_status(&format!("Reverted change back to '{}'.", entry.original_text));
        }
    });
    refresh_undo_enabled();
    find_next();
}

fn refresh_undo_enabled() {
    let undo_btn = CONTROLS.with(|cell| {
        cell.borrow().as_ref().map(|c| c.undo_btn).unwrap_or(HWND(std::ptr::null_mut()))
    });
    let has_entries = STATE.with(|cell| {
        cell.borrow().as_ref().map(|s| !s.undo.is_empty()).unwrap_or(false)
    });
    super::framework::enable_control(undo_btn, has_entries);
}

// ---------------------------------------------------------------------------
// Speech helpers
// ---------------------------------------------------------------------------

fn speak_current_unknown() {
    speak(&current_unknown_text());
}

fn speak_current_context() {
    let text = CONTROLS
        .with(|c| c.borrow().as_ref().map(|x| framework::get_control_text(x.context_box)))
        .unwrap_or_default();
    speak(&text);
}

fn speak_spell_out() {
    let word = current_unknown_text();
    if word.is_empty() {
        return;
    }
    let mut pieces = Vec::with_capacity(word.len() * 2);
    for ch in word.chars() {
        if ch.is_alphabetic() {
            for upper in ch.to_uppercase() {
                pieces.push(upper.to_string());
            }
            pieces.push(", ".to_string());
        } else if !ch.is_whitespace() {
            pieces.push(ch.to_string());
            pieces.push(", ".to_string());
        }
    }
    while matches!(pieces.last().map(String::as_str), Some(",") | Some(" ")) {
        pieces.pop();
    }
    speak(&pieces.join(""));
}

fn speak(text: &str) {
    let _ = crate::speak_text_via_main(text);
}

/// The misspelled word that was shown (not what has been typed over it since).
fn current_unknown_text() -> String {
    let shown = STATE.with(|c| c.borrow().as_ref().map(|s| s.unknown_text.clone())).unwrap_or_default();
    if !shown.is_empty() {
        return shown;
    }
    CONTROLS
        .with(|c| c.borrow().as_ref().map(|x| framework::get_control_text(x.unknown_box)))
        .unwrap_or_default()
}

/// Changes made in the Context box: replaces only what differs from the paragraph that was shown, so the
/// paragraph's formatting elsewhere stays. Returns whether there was an edit to apply.
fn apply_context_edit() -> bool {
    let (shown, start) = STATE.with(|c| c.borrow().as_ref().map(|s| (s.context_text.clone(), s.context_start))).unwrap_or_default();
    let now = CONTROLS.with(|c| c.borrow().as_ref().map(|x| framework::get_control_text(x.context_box))).unwrap_or_default();
    if shown.is_empty() || now == shown {
        return false;
    }
    // The box keeps line breaks as CR LF; the document has one character for a break.
    let (shown, now) = (shown.replace("\r\n", "\n"), now.replace("\r\n", "\n"));
    let (offset, removed_units, removed, replacement) = super::spell_check_logic::minimal_edit(&shown, &now);
    let at = start + offset;
    let replacement_units = replacement.encode_utf16().count() as i32;
    let ok = crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        // Only if the text there is still what was shown.
        if editor.text_range(SelectionRange { start: at, end: at + removed_units }).replace("\r\n", "\n") != removed {
            return false;
        }
        editor.replace_range(SelectionRange { start: at, end: at + removed_units }, &replacement);
        true
    })
    .unwrap_or(false);
    if !ok {
        set_status("The text has changed since this was shown: the edit was not made. Go on to the next word and try again.");
        return true;
    }
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.undo.push(UndoEntry { start: at, replaced_length: replacement_units, original_text: removed, change_all_key: None });
            // Look at the paragraph again from its start: the edit may have fixed the word, or moved it.
            if s.started_at > at {
                s.started_at += replacement_units - removed_units;
            }
            s.search_from = start.max(0);
            s.current_match = None;
        }
    });
    refresh_undo_enabled();
    set_status("Edit made in the context.");
    find_next();
    true
}

// ---------------------------------------------------------------------------
// FindNext — the core algorithm. Direct port of
// SpellCheckDialog.xaml.cs::FindNext.
// ---------------------------------------------------------------------------

fn find_next() {
    if crate::with_active_editor(find_next_inner).is_none() {
        set_status("Editor not ready.");
    }
}

/// Start of the word the caret is in (so a check from the cursor doesn't
/// start half-way through a word).
fn word_start_before(editor: &dyn crate::editor_backend::EditorBackend, pos: i32) -> i32 {
    use crate::editor_backend::SelectionRange;
    let from = (pos - 64).max(0);
    let before = editor.text_range(SelectionRange { start: from, end: pos });
    let tail: usize = before.chars().rev().take_while(|c| c.is_alphabetic() || *c == '\'').map(char::len_utf16).sum();
    pos - tail as i32
}

/// How much text is read from the editor at a time: reading the whole book
/// for every word (as this used to) froze the app for seconds per step.
const WINDOW_UNITS: i32 = 20_000;

fn find_next_inner(editor: &dyn crate::editor_backend::EditorBackend) {
    use crate::editor_backend::SelectionRange;
    let checker_available = STATE.with(|c| c.borrow().as_ref().map(|s| s.checker.available())).unwrap_or(false);
    let lang = STATE.with(|c| c.borrow().as_ref().map(|s| s.checker.language().to_string())).unwrap_or_default();
    if !checker_available {
        set_status(&format!("Spell-check dictionary for '{lang}' is not installed."));
        clear_suggestions();
        return;
    }
    let ignored_snap = STATE.with(|c| c.borrow().as_ref().map(|s| s.ignored.clone())).unwrap_or_default();
    let ignored_lower: HashSet<String> = ignored_snap.iter().map(|w| w.to_lowercase()).collect();

    loop {
        let len = editor.document_length();
        let (pos, limit) = STATE.with(|c| {
            c.borrow().as_ref().map_or((0, len), |s| (s.search_from, if s.wrapped { if s.started_at > 0 { s.started_at } else { len } } else { len }))
        });
        if pos >= limit {
            // Reached the end: continue from the top once, up to where we began.
            let wrap = STATE.with(|c| {
                c.borrow_mut().as_mut().is_some_and(|s| {
                    if s.wrapped || s.started_at == 0 {
                        false
                    } else {
                        s.wrapped = true;
                        s.search_from = 0;
                        true
                    }
                })
            });
            if wrap {
                continue;
            }
            finish_check();
            return;
        }
        let end = (pos + WINDOW_UNITS).min(limit);
        let text = editor.text_range(SelectionRange { start: pos, end });
        // Don't split a word at the window's end: stop at the last non-letter.
        let words = split_words_utf16(&text);
        let cut = if end < limit {
            words.last().map_or(end, |(_, start, len)| if start + len >= end - pos { pos + start } else { end })
        } else {
            end
        };
        let change_all_snap = STATE.with(|c| c.borrow().as_ref().map(|s| s.change_all.clone())).unwrap_or_default();

        for (word, start, units) in &words {
            let offset = pos + start;
            if offset >= cut {
                break;
            }
            let clean: String = word.trim_matches(|c: char| !c.is_alphabetic()).to_string();
            // Words in capitals (acronyms, headings) are skipped, as in Word
            // and live spelling.
            let all_caps = clean.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);
            if clean.chars().count() < 2 || all_caps || ignored_lower.contains(&clean.to_lowercase()) {
                continue;
            }
            if let Some(auto) = change_all_snap.get(&clean) {
                editor.replace_range(SelectionRange { start: offset, end: offset + units }, auto);
                STATE.with(|cell| {
                    if let Some(s) = cell.borrow_mut().as_mut() {
                        let delta = auto.encode_utf16().count() as i32 - units;
                        s.search_from = offset + auto.encode_utf16().count() as i32;
                        if !s.wrapped || s.started_at > offset {
                            s.started_at += if s.started_at > offset { delta } else { 0 };
                        }
                    }
                });
                // Text changed: read again from after the replacement.
                return find_next_inner(editor);
            }
            let is_correct = STATE.with(|c| c.borrow().as_ref().map(|s| s.checker.check(&clean))).unwrap_or(true);
            if !is_correct {
                show_miss(editor, &clean, offset, offset + units);
                return;
            }
        }
        STATE.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                s.search_from = cut.max(pos + 1);
            }
        });
    }
}

/// Words of `text` as (word, start, length), positions in UTF-16 units
/// (the editor's unit; byte offsets put the selection in the wrong place
/// after any curly quote or accented letter).
fn split_words_utf16(text: &str) -> Vec<(String, i32, i32)> {
    let mut out = Vec::new();
    let mut unit = 0i32;
    let mut current: Option<(String, i32)> = None;
    for c in text.chars() {
        let is_word = c.is_alphabetic() || (c == '\'' && current.is_some());
        if is_word {
            current.get_or_insert_with(|| (String::new(), unit)).0.push(c);
        } else if let Some((w, start)) = current.take() {
            let len = w.encode_utf16().count() as i32;
            out.push((w, start, len));
        }
        unit += c.len_utf16() as i32;
    }
    if let Some((w, start)) = current {
        let len = w.encode_utf16().count() as i32;
        out.push((w, start, len));
    }
    out
}

/// Shows a misspelling: selects it, fills the boxes and focuses them.
fn show_miss(editor: &dyn crate::editor_backend::EditorBackend, clean: &str, match_start: i32, match_end: i32) {
    use crate::editor_backend::SelectionRange;
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.current_match = Some((match_start, match_end));
            s.search_from = match_end;
        }
    });
    editor.set_selection(SelectionRange { start: match_start, end: match_end });
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.unknown_box)) {
        framework::set_control_text(c, clean);
    }
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.change_to_box)) {
        framework::set_control_text(c, clean);
    }
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.context_box)) {
        // The paragraph around the word, from a window of text around it.
        let from = (match_start - 2000).max(0);
        let around = editor.text_range(SelectionRange { start: from, end: match_end + 2000 });
        let mut units = 0i32;
        let byte_pos = around.char_indices().find(|(_, ch)| { let here = units; units += ch.len_utf16() as i32; here >= match_start - from }).map_or(around.len(), |(b, _)| b);
        let (shown, context_start) = match super::spell_check_logic::paragraph_bounds(&around, byte_pos as i32) {
            Some((s, e)) => (around[s..e].to_string(), from + around[..s].encode_utf16().count() as i32),
            None => (String::new(), match_start),
        };
        framework::set_control_text(c, &shown);
        // What the boxes now hold, as the controls keep it (line breaks as CR LF), to compare edits with.
        let context_text = framework::get_control_text(c);
        let unknown_shown = clean.to_string();
        STATE.with(|cell| {
            if let Some(s) = cell.borrow_mut().as_mut() {
                s.context_text = context_text;
                s.context_start = context_start;
                s.unknown_text = unknown_shown;
            }
        });
    }
    populate_suggestions(clean);
    set_status(&format!("Misspelled: '{clean}'"));
    if let Some(t) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.unknown_box)) {
        unsafe {
            let _ = SetFocus(Some(t));
        }
    }
}

/// No more misspellings: clear the boxes and say so (a status line change
/// isn't read out).
fn finish_check() {
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            s.unknown_text.clear();
            s.context_text.clear();
        }
    });
    set_status("Spelling check complete.");
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.unknown_box)) {
        framework::set_control_text(c, "");
    }
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.context_box)) {
        framework::set_control_text(c, "");
    }
    clear_suggestions();
    if let Some(dialog) = DIALOG.with(|c| *c.borrow()) {
        let _ = crate::show_message_box(dialog, "The spelling check is complete.", "Spelling");
    }
}

#[cfg(test)]
mod window_tests {
    use super::split_words_utf16;

    #[test]
    fn word_positions_are_in_utf16_units() {
        let words = split_words_utf16("\u{201C}Hello\u{201D} caf\u{E9} teh \u{1F600}wrd don't");
        let got: Vec<(&str, i32, i32)> = words.iter().map(|(w, s, l)| (w.as_str(), *s, *l)).collect();
        assert_eq!(got, vec![("Hello", 1, 5), ("caf\u{E9}", 8, 4), ("teh", 13, 3), ("wrd", 19, 3), ("don't", 23, 5)]);
    }
}

fn populate_suggestions(clean: &str) {
    let sugg = STATE
        .with(|c| c.borrow().as_ref().map(|s| s.checker.suggest(clean)))
        .unwrap_or_default();
    let sugg: Vec<String> = sugg.into_iter().take(MAX_SUGGESTIONS).collect();
    let list = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.suggestions_list));
    if let Some(list) = list {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL};
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for s in &sugg {
                let wide = framework::to_wide(s);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !sugg.is_empty() {
                let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
                if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.change_to_box)) {
                    framework::set_control_text(c, &sugg[0]);
                }
            }
        }
    }
}

fn clear_suggestions() {
    let list = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.suggestions_list));
    if let Some(list) = list {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, LB_RESETCONTENT};
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn set_status(text: &str) {
    if let Some(c) = CONTROLS.with(|c| c.borrow().as_ref().map(|x| x.status)) {
        framework::set_control_text(c, text);
    }
}

fn on_lang_changed(tag: String) {
    let paths = crate::app_paths_for_dialogs().ok();
    let dict_root = paths
        .as_ref()
        .map(|p| SpellChecker::default_dictionary_root(&p.home_directory))
        .unwrap_or_else(|| PathBuf::from("tools").join("dictionaries"));
    let Some(new_checker) = SpellChecker::try_new(&tag, &dict_root) else {
        set_status(&format!("Loading the dictionary for {tag}; checking restarts when it's ready."));
        PENDING_LANG.with(|c| *c.borrow_mut() = Some(tag));
        if let Some(dialog) = DIALOG.with(|c| *c.borrow()) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(dialog), DICTIONARY_TIMER, 500, None);
            }
        }
        return;
    };
    STATE.with(|cell| {
        if let Some(s) = cell.borrow_mut().as_mut() {
            if s.initial_populating {
                return;
            }
            if s.checker.language() == tag {
                return;
            }
            s.checker = new_checker;
            s.ignored.clear();
            s.change_all.clear();
            s.search_from = 0;
            s.started_at = 0;
            s.wrapped = true;
            s.current_match = None;
            set_status(&format!("Language changed to {tag}. Restarting check..."));
        }
    });
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting("prefs.spell_lang", &tag);
    }
    find_next();
}

// ---------------------------------------------------------------------------
// Word splitter + paragraph extractor
// ---------------------------------------------------------------------------

// Implementation lives in `spell_check_logic.rs` so the logic test
// (`examples/spell_check_dialog_logic_test.rs`) can pull it in
// without dragging the whole Win32 dialog module behind it.
use super::spell_check_logic::extract_paragraph_text;

// ---------------------------------------------------------------------------
// EnableWindow wrapper (lives in `windows::Win32::UI::Input::KeyboardAndMouse`
// in windows-rs 0.62 — imported here so the spell_check.rs call sites
// don't need to know the crate's path layout).
// ---------------------------------------------------------------------------
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
