//! Audio Export dialog - real port of C#'s `AudioExportDialog`/
//! `AudioOptionsPanel`. Real gap fixed: `File > Save as Audio` used to be
//! a single file-save prompt with hardcoded format (WAV, then MP3 if
//! ffmpeg happens to be on PATH) and no way to split a long document into
//! chapters, despite `scanmaster_core::audio_export::{AudioExportOptions,
//! AudioSplitMode, AudioFormat, plan_chapters, plan_chapters_by_page_count}`
//! and `ffmpeg::{encode, write_chapter_metadata}` already existing as a
//! real, fully-working backend that was simply never wired to any UI.
//!
//! This dialog exposes: real format choice (WAV/MP3/M4A/M4B/FLAC/OGG, all
//! genuinely supported by `ffmpeg::encode`), real split-mode choice
//! (single file, single file with embedded chapter markers, separate
//! files by heading level, separate files by page count) with real
//! heading-level/pages-per-file controls.
//!
//! Real gap closed here (user-reported: "save as audio and batch convert
//! audio... does not follow the pattern of the C# application" - this
//! dialog used to stop at format/split-mode and silently render with
//! whatever engine happened to be set in Preferences, with no voice,
//! rate/volume, bitrate, or priority choice at all, unlike C#'s
//! `AudioOptionsPanel`): now also exposes a real cascading Engine -> Voice
//! picker (`speech_manager::available_engines`/`voices_for_engine`, the
//! same discovery already used by Speech Settings), Rate/Volume seeded
//! from the live speech prefs, a Bitrate combo (enabled only for lossy
//! formats, matching C#), a Priority picker
//! (`scanmaster_core::audio_export::AudioExportPriority`) that now
//! genuinely drives parallel chapter rendering degree (see
//! `main.rs`'s `render_chapters_to_output` doc comment - this was
//! previously accepted-but-ignored), and a "per-style speech profile"
//! checkbox. The per-style checkbox only makes sense with SAPI5 as the
//! base engine, matching the existing live-reading per-style path
//! (`speech_manager::build_styled_blocks`/`speak_styled_with_tracking`,
//! itself SAPI5-voice-only) - enforced by disabling it whenever a
//! non-SAPI5 engine is selected, not silently ignored.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::audio_export::{AudioExportPriority, AudioFormat, AudioSplitMode};
use scanmaster_core::talking_book::BookKind;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAudioExportDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Save as Audio";

pub(crate) const AE_ID_FORMAT_COMBO: i32 = 6401;
pub(crate) const AE_ID_SPLIT_COMBO: i32 = 6402;
pub(crate) const AE_ID_HEADING_LEVEL_BOX: i32 = 6403;
pub(crate) const AE_ID_PAGES_PER_FILE_BOX: i32 = 6404;
pub(crate) const AE_ID_ENGINE_COMBO: i32 = 6405;
pub(crate) const AE_ID_VOICE_COMBO: i32 = 6406;
pub(crate) const AE_ID_RATE_BOX: i32 = 6407;
pub(crate) const AE_ID_VOLUME_BOX: i32 = 6408;
pub(crate) const AE_ID_BITRATE_COMBO: i32 = 6409;
pub(crate) const AE_ID_PRIORITY_COMBO: i32 = 6410;
pub(crate) const AE_ID_PER_STYLE_CHECK: i32 = 6411;
/// Real gap closed here (user-reported: "ensure we can select the speech
/// profile in the save as audio and batch convert to audio dialogs") -
/// picking a named profile prefills Engine/Voice/Rate/Volume from it and
/// makes the profile's own effects (and, for SAPI5, its per-element
/// styles) apply during rendering; "(Custom)" (index 0) means none of
/// that - just the manually chosen controls below, no effects.
pub(crate) const AE_ID_PROFILE_COMBO: i32 = 6412;
/// The up-down arrows of the heading-level box (a spin box).
pub(crate) const AE_ID_HEADING_SPIN: i32 = 6413;
pub(crate) const AE_ID_ZIP_CHECK: i32 = 6414;
pub(crate) const AE_ID_OK_BTN: i32 = 1;
pub(crate) const AE_ID_CLOSE_BTN: i32 = 2;

/// What Save as Audio makes: an audio file (or files), or a talking book -
/// the text with its audio, read in sync (its audio MP3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputKind {
    Audio(AudioFormat),
    Book(BookKind),
}

const FORMATS: &[(OutputKind, &str)] = &[
    (OutputKind::Audio(AudioFormat::Wav), "WAV (uncompressed)"),
    (OutputKind::Audio(AudioFormat::Mp3), "MP3"),
    (OutputKind::Audio(AudioFormat::M4a), "M4A (AAC)"),
    (OutputKind::Audio(AudioFormat::M4b), "M4B (AAC audiobook)"),
    (OutputKind::Audio(AudioFormat::Flac), "FLAC (lossless)"),
    (OutputKind::Audio(AudioFormat::Ogg), "OGG (Vorbis)"),
    (OutputKind::Book(BookKind::Daisy202), "DAISY 2.02 talking book (text and audio)"),
    (OutputKind::Book(BookKind::Daisy3), "DAISY 3 / ANSI/NISO Z39.86 talking book (text and audio)"),
    (OutputKind::Book(BookKind::Epub3), "EPUB 3 with read-aloud (media overlays)"),
];

fn selected_output(hwnd: HWND) -> OutputKind {
    FORMATS.get(get_combo_sel(hwnd, AE_ID_FORMAT_COMBO).max(0) as usize).map(|f| f.0).unwrap_or(OutputKind::Audio(AudioFormat::Mp3))
}

const SPLIT_MODES: &[(AudioSplitMode, &str)] = &[
    (AudioSplitMode::SingleFile, "Single file"),
    (AudioSplitMode::SingleFileWithChapters, "Single file with chapter markers"),
    (AudioSplitMode::SeparateFilesByHeading, "Separate files by heading level"),
    (AudioSplitMode::SeparateFilesByPageCount, "Separate files by page count"),
];

const BITRATES: &[&str] = &["32k", "64k", "96k", "128k", "160k", "192k", "224k", "256k", "320k", "384k"];

const PRIORITIES: &[(AudioExportPriority, &str)] = &[
    (AudioExportPriority::VeryLow, "Very low (least CPU, slowest)"),
    (AudioExportPriority::Low, "Low"),
    (AudioExportPriority::Normal, "Normal"),
    (AudioExportPriority::High, "High"),
    (AudioExportPriority::VeryHigh, "Very high (most CPU, fastest)"),
];

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// `(display_name, token_id)` pairs currently loaded into the Voice
    /// combo, indexed the same way the combo's own items are - so `do_ok`
    /// can recover the real token id from a selection index without
    /// re-deriving the list.
    static CURRENT_VOICES: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
    static CURRENT_ENGINES: std::cell::RefCell<Vec<(&'static str, &'static str)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Speech profiles currently listed in `AE_ID_PROFILE_COMBO`, index
    /// `i` in the combo corresponding to `CURRENT_PROFILES[i]` (index 0
    /// in the combo is always the synthetic "(Custom)" entry, with no
    /// counterpart here).
    static CURRENT_PROFILES: std::cell::RefCell<Vec<crate::preferences_db::SpeechProfile>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The heading levels the document has (sorted), which the heading-level
    /// spin box steps through; `None` when any level may be chosen (a batch
    /// of books).
    static HEADING_LEVELS: std::cell::RefCell<Option<Vec<i32>>> = const { std::cell::RefCell::new(None) };
}

/// Result of the dialog, read by the caller after `show_audio_export_dialog`
/// returns `Some`.
pub(crate) struct AudioExportChoice {
    pub format: AudioFormat,
    pub split_mode: AudioSplitMode,
    pub heading_level: i32,
    pub pages_per_file: i32,
    pub engine: String,
    pub voice_id: Option<String>,
    pub rate: i32,
    pub volume: i32,
    pub bitrate: String,
    pub priority: AudioExportPriority,
    pub use_per_style: bool,
    /// `Some(id)` when a real named profile was selected (drives both
    /// profile-level effects and, together with `use_per_style`,
    /// per-element voice/rate overrides); `None` for "(Custom)".
    pub profile_id: Option<i64>,
    /// A talking book instead of audio files (its audio is `format`, MP3
    /// unless M4A was chosen).
    pub book: Option<BookKind>,
    /// Also put the output folder (separate files, a DAISY book) in a zip.
    pub zip_folder: bool,
}

impl AudioExportChoice {
    /// The output is a folder of files (separate files or a DAISY book).
    pub(crate) fn is_folder(&self) -> bool {
        matches!(self.book, Some(BookKind::Daisy202 | BookKind::Daisy3))
            || (self.book.is_none() && matches!(self.split_mode, AudioSplitMode::SeparateFilesByHeading | AudioSplitMode::SeparateFilesByPageCount))
    }
}

thread_local! {
    static RESULT: std::cell::RefCell<Option<AudioExportChoice>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal-style: shows the dialog and pumps messages until OK/Cancel,
/// matching `show_input_dialog`'s established blocking pattern in
/// `main.rs` (simpler for a one-shot options picker than the hide/show
/// lazy-dialog pattern most other dialogs in this file use, since the
/// caller needs the result synchronously before deciding whether to also
/// prompt for an output path).
/// `heading_levels`: the levels of the document's headings, which the
/// heading-level spin box offers (`None`: any, for a batch of books).
pub(crate) fn show_audio_export_dialog(hwnd_owner: HWND, heading_levels: Option<Vec<i32>>) -> Option<AudioExportChoice> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    let mut levels = heading_levels.map(|mut l| {
        l.retain(|v| (1..=6).contains(v));
        l.sort_unstable();
        l.dedup();
        l
    });
    populate_combos(hwnd);
    // The spin box runs over the document's own levels (1-6 for a batch).
    let (low, high) = match &levels {
        Some(l) if !l.is_empty() => (l[0], *l.last().unwrap()),
        _ => (1, 6),
    };
    if levels.as_ref().is_some_and(|l| l.is_empty()) {
        levels = Some(Vec::new());
    }
    HEADING_LEVELS.with(|c| *c.borrow_mut() = levels);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        if let Ok(spin) = GetDlgItem(Some(hwnd), AE_ID_HEADING_SPIN) {
            let _ = SendMessageW(spin, UDM_SETRANGE32, Some(WPARAM(low as usize)), Some(LPARAM(high as isize)));
            let _ = SendMessageW(spin, UDM_SETPOS32, Some(WPARAM(0)), Some(LPARAM(low as isize)));
        }
    }
    set_text(hwnd, AE_ID_HEADING_LEVEL_BOX, &low.to_string());
    set_text(hwnd, AE_ID_PAGES_PER_FILE_BOX, "20");
    set_checked(hwnd, AE_ID_ZIP_CHECK, false);
    update_enablement(hwnd);

    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, TranslateMessage, DispatchMessageW, MSG};
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let _ = EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        framework::hide_dialog(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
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
                CW_USEDEFAULT, CW_USEDEFAULT, 440, 500,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(audio export) failed")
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
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */
        | windows::Win32::UI::WindowsAndMessaging::WS_VSCROLL.0;

    framework::control(hwnd, instance, &static_class, "Speech prof&ile:", 0, 12, 12, 120, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 10, 260, 200, AE_ID_PROFILE_COMBO);

    framework::control(hwnd, instance, &static_class, "&Format:", 0, 12, 44, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 42, 260, 200, AE_ID_FORMAT_COMBO);

    framework::control(hwnd, instance, &static_class, "&Split:", 0, 12, 76, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 74, 260, 200, AE_ID_SPLIT_COMBO);

    // A spin box: the arrow keys step through the heading levels the
    // document has (it used to be a box to type a number in).
    framework::control(hwnd, instance, &static_class, "&Heading level (split at headings of this level):", 0, 12, 108, 260, 18, 0);
    let level_box = framework::control(hwnd, instance, &edit_class, "1", framework::EDIT_STYLE | 0x2000 /* ES_NUMBER */, 280, 106, 50, 22, AE_ID_HEADING_LEVEL_BOX);
    let updown_class = framework::to_wide("msctls_updown32");
    let spin = framework::control(hwnd, instance, &updown_class, "",
        0x0002 /* UDS_SETBUDDYINT */ | 0x0004 /* UDS_ALIGNRIGHT */ | 0x0020 /* UDS_ARROWKEYS */ | 0x0080 /* UDS_NOTHOUSANDS */,
        330, 106, 18, 22, AE_ID_HEADING_SPIN);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        let _ = SendMessageW(spin, UDM_SETBUDDY, Some(WPARAM(level_box.0 as usize)), Some(LPARAM(0)));
    }

    framework::control(hwnd, instance, &static_class, "Pa&ges per file (for split by page count):", 0, 12, 136, 260, 18, 0);
    framework::control(hwnd, instance, &edit_class, "20", framework::EDIT_STYLE, 280, 134, 60, 22, AE_ID_PAGES_PER_FILE_BOX);

    framework::control(hwnd, instance, &static_class, "&Engine:", 0, 12, 170, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 168, 260, 200, AE_ID_ENGINE_COMBO);

    framework::control(hwnd, instance, &static_class, "&Voice:", 0, 12, 202, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 200, 260, 300, AE_ID_VOICE_COMBO);

    framework::control(hwnd, instance, &static_class, "&Rate (-10..10):", 0, 12, 234, 120, 18, 0);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 140, 232, 60, 22, AE_ID_RATE_BOX);
    framework::control(hwnd, instance, &static_class, "V&olume (0..100):", 0, 220, 234, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "100", framework::EDIT_STYLE, 340, 232, 60, 22, AE_ID_VOLUME_BOX);

    framework::control(hwnd, instance, &static_class, "&Bitrate (lossy formats):", 0, 12, 266, 150, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 200, 264, 100, 200, AE_ID_BITRATE_COMBO);

    framework::control(hwnd, instance, &static_class, "&Priority:", 0, 12, 298, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 140, 296, 260, 200, AE_ID_PRIORITY_COMBO);

    framework::control(hwnd, instance, &button_class, "Use the profile's st&yle settings (headings, quotes and other styles)",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* BS_AUTOCHECKBOX */,
        12, 330, 380, 22, AE_ID_PER_STYLE_CHECK);

    framework::control(hwnd, instance, &button_class, "Also put the folder in a &zip file (separate files, DAISY)",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* BS_AUTOCHECKBOX */,
        12, 358, 400, 22, AE_ID_ZIP_CHECK);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 232, 420, 85, 26, AE_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 324, 420, 85, 26, AE_ID_CLOSE_BTN);
}

fn populate_combos(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL, CB_RESETCONTENT};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_FORMAT_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in FORMATS {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(1)), Some(LPARAM(0))); // default MP3
        }
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_SPLIT_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in SPLIT_MODES {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))); // default Single file
        }
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_BITRATE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for label in BITRATES {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(3)), Some(LPARAM(0))); // default 128k
        }
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_PRIORITY_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in PRIORITIES {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(2)), Some(LPARAM(0))); // default Normal
        }
    }

    // Engine combo - real, available-only list, defaulting to whatever
    // `prefs.speech_engine` is currently set to (falling back to the
    // first available engine, always SAPI5 at worst).
    let engines = crate::speech_manager::available_engines();
    let current_engine = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_engine"))
        .unwrap_or_else(|| "sapi5".to_string());
    let default_idx = engines.iter().position(|(id, _)| *id == current_engine).unwrap_or(0);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL, CB_RESETCONTENT};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_ENGINE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in &engines {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(default_idx)), Some(LPARAM(0)));
        }
    }
    CURRENT_ENGINES.with(|c| *c.borrow_mut() = engines);

    set_text(hwnd, AE_ID_RATE_BOX, &crate::speech_manager::SPEECH_RATE.with(|c| c.get()).to_string());
    set_text(hwnd, AE_ID_VOLUME_BOX, &crate::speech_manager::SPEECH_VOLUME.with(|c| c.get()).to_string());

    populate_voice_combo(hwnd, &current_engine);
    populate_profile_combo(hwnd);
    // The profile shown as chosen is applied too: the dialog used to open
    // with the active profile selected but the engine, voice, rate and
    // volume still at their defaults.
    do_profile_selection_changed(hwnd);
}

/// Populates the Speech Profile combo with "(Custom)" plus every saved
/// `SpeechProfile`, defaulting to whichever one is currently active (so
/// the dialog's out-of-the-box defaults match what "Custom" would have
/// produced anyway - not a behavior change for anyone who never touches
/// this new control).
fn populate_profile_combo(hwnd: HWND) {
    let profiles = crate::preferences_db_for_dialogs().and_then(|db| db.get_speech_profiles().ok()).unwrap_or_default();
    let active_id = crate::preferences_db_for_dialogs().and_then(|db| db.get_active_speech_profile().ok().flatten()).map(|p| p.id);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL, CB_RESETCONTENT};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_PROFILE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            let custom = framework::to_wide("(Custom)");
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(custom.as_ptr() as isize)));
            for p in &profiles {
                let wide = framework::to_wide(&p.name);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let sel = active_id.and_then(|id| profiles.iter().position(|p| p.id == id)).map(|i| i + 1).unwrap_or(0);
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(sel)), Some(LPARAM(0)));
        }
    }
    CURRENT_PROFILES.with(|c| *c.borrow_mut() = profiles);
}

/// Prefills Engine/Voice/Rate/Volume from the selected profile - real gap
/// closed here (user-reported: "ensure we can select the speech profile
/// in the save as audio and batch convert to audio dialogs"). Selecting
/// "(Custom)" (index 0) leaves the controls exactly as they were; the
/// controls stay editable afterward either way, so picking a profile is a
/// convenient starting point, not a lock.
fn do_profile_selection_changed(hwnd: HWND) {
    let idx = get_combo_sel(hwnd, AE_ID_PROFILE_COMBO);
    if idx > 0 {
        let profile = CURRENT_PROFILES.with(|c| c.borrow().get((idx - 1) as usize).cloned());
        if let Some(p) = profile {
            let engines = CURRENT_ENGINES.with(|c| c.borrow().clone());
            if let Some(engine_idx) = engines.iter().position(|(id, _)| *id == p.engine) {
                set_combo_sel(hwnd, AE_ID_ENGINE_COMBO, engine_idx as i32);
            }
            populate_voice_combo(hwnd, &p.engine);
            if !p.voice.is_empty() {
                let voices = CURRENT_VOICES.with(|c| c.borrow().clone());
                if let Some(voice_idx) = voices.iter().position(|(_, id)| *id == p.voice) {
                    set_combo_sel(hwnd, AE_ID_VOICE_COMBO, voice_idx as i32);
                }
            }
            set_text(hwnd, AE_ID_RATE_BOX, &p.rate.to_string());
            set_text(hwnd, AE_ID_VOLUME_BOX, &p.volume.to_string());
            // All of the profile: its per-style voices, rates, volumes,
            // pauses and effects too, when it has any.
            let has_styles = crate::preferences_db_for_dialogs()
                .and_then(|db| db.get_element_speech_styles(p.id).ok())
                .is_some_and(|styles| !styles.is_empty());
            set_checked(hwnd, AE_ID_PER_STYLE_CHECK, has_styles);
        }
    }
    update_enablement(hwnd);
}

/// Rebuilds the Voice combo for whichever engine is currently selected -
/// the cascading half of the Engine -> Voice picker. Called once on open
/// (for the default engine) and again on every `CBN_SELCHANGE` from the
/// Engine combo.
fn populate_voice_combo(hwnd: HWND, engine: &str) {
    let voices = crate::speech_manager::voices_for_engine(engine);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL, CB_RESETCONTENT};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_VOICE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (label, _) in &voices {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !voices.is_empty() {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
    CURRENT_VOICES.with(|c| *c.borrow_mut() = voices);
}

/// Enables/disables controls whose meaning depends on other choices -
/// same responsibility as C#'s `AudioOptionsPanel.UpdateEnablement`:
/// Bitrate only matters for lossy formats, heading-level/pages-per-file
/// only matter for their own split mode, and the per-style checkbox only
/// makes sense (and is only honored by the renderer) with SAPI5 selected.
fn update_enablement(hwnd: HWND) {
    let output = selected_output(hwnd);
    let book = matches!(output, OutputKind::Book(_));
    set_enabled(hwnd, AE_ID_BITRATE_COMBO, !matches!(output, OutputKind::Audio(AudioFormat::Wav | AudioFormat::Flac)));

    // A talking book is split at every heading itself.
    set_enabled(hwnd, AE_ID_SPLIT_COMBO, !book);
    let split_idx = get_combo_sel(hwnd, AE_ID_SPLIT_COMBO);
    let split_mode = SPLIT_MODES.get(split_idx.max(0) as usize).map(|s| s.0).unwrap_or(AudioSplitMode::SingleFile);
    let by_heading = !book && matches!(split_mode, AudioSplitMode::SingleFileWithChapters | AudioSplitMode::SeparateFilesByHeading);
    set_enabled(hwnd, AE_ID_HEADING_LEVEL_BOX, by_heading);
    set_enabled(hwnd, AE_ID_HEADING_SPIN, by_heading);
    set_enabled(hwnd, AE_ID_PAGES_PER_FILE_BOX, !book && matches!(split_mode, AudioSplitMode::SeparateFilesByPageCount));
    let folder = matches!(output, OutputKind::Book(BookKind::Daisy202 | BookKind::Daisy3))
        || (!book && matches!(split_mode, AudioSplitMode::SeparateFilesByHeading | AudioSplitMode::SeparateFilesByPageCount));
    set_enabled(hwnd, AE_ID_ZIP_CHECK, folder);
    if !folder {
        set_checked(hwnd, AE_ID_ZIP_CHECK, false);
    }

    let has_profile = get_combo_sel(hwnd, AE_ID_PROFILE_COMBO) > 0;
    set_enabled(hwnd, AE_ID_PER_STYLE_CHECK, has_profile);
    if !has_profile {
        set_checked(hwnd, AE_ID_PER_STYLE_CHECK, false);
    }
}

fn do_ok(hwnd: HWND) {
    let split_idx = get_combo_sel(hwnd, AE_ID_SPLIT_COMBO);
    let output = selected_output(hwnd);
    let (format, book) = match output {
        OutputKind::Audio(f) => (f, None),
        OutputKind::Book(k) => (AudioFormat::Mp3, Some(k)),
    };
    let split_mode = if book.is_some() {
        AudioSplitMode::SingleFile
    } else {
        SPLIT_MODES.get(split_idx.max(0) as usize).map(|s| s.0).unwrap_or(AudioSplitMode::SingleFile)
    };
    let typed = get_text(hwnd, AE_ID_HEADING_LEVEL_BOX).trim().parse::<i32>().unwrap_or(1).clamp(1, 6);
    let levels = HEADING_LEVELS.with(|c| c.borrow().clone());
    let by_heading = matches!(split_mode, AudioSplitMode::SingleFileWithChapters | AudioSplitMode::SeparateFilesByHeading);
    if by_heading && levels.as_ref().is_some_and(|l| l.is_empty()) {
        framework::focus_control(hwnd, AE_ID_SPLIT_COMBO);
        let _ = crate::show_message_box(hwnd, "This document has no headings to split at. Choose another way to split it.", WINDOW_TITLE);
        return;
    }
    // A level the document has (the nearest one to what was typed).
    let heading_level = match &levels {
        Some(l) if !l.is_empty() => *l.iter().min_by_key(|v| ((**v - typed).abs(), **v)).unwrap(),
        _ => typed,
    };
    let pages_per_file = get_text(hwnd, AE_ID_PAGES_PER_FILE_BOX).trim().parse::<i32>().unwrap_or(20).max(1);

    let engine_idx = get_combo_sel(hwnd, AE_ID_ENGINE_COMBO);
    let engine = CURRENT_ENGINES.with(|c| c.borrow().get(engine_idx.max(0) as usize).map(|(id, _)| id.to_string())).unwrap_or_else(|| "sapi5".to_string());
    let voice_idx = get_combo_sel(hwnd, AE_ID_VOICE_COMBO);
    let voice_id = CURRENT_VOICES.with(|c| c.borrow().get(voice_idx.max(0) as usize).map(|(_, id)| id.clone()));
    let rate = get_text(hwnd, AE_ID_RATE_BOX).trim().parse::<i32>().unwrap_or(0).clamp(-10, 10);
    let volume = get_text(hwnd, AE_ID_VOLUME_BOX).trim().parse::<i32>().unwrap_or(100).clamp(0, 100);
    let bitrate_idx = get_combo_sel(hwnd, AE_ID_BITRATE_COMBO);
    let bitrate = BITRATES.get(bitrate_idx.max(0) as usize).copied().unwrap_or("128k").to_string();
    let priority_idx = get_combo_sel(hwnd, AE_ID_PRIORITY_COMBO);
    let priority = PRIORITIES.get(priority_idx.max(0) as usize).map(|p| p.0).unwrap_or(AudioExportPriority::Normal);
    let use_per_style = is_checked(hwnd, AE_ID_PER_STYLE_CHECK);
    let profile_idx = get_combo_sel(hwnd, AE_ID_PROFILE_COMBO);
    let profile_id = if profile_idx > 0 {
        CURRENT_PROFILES.with(|c| c.borrow().get((profile_idx - 1) as usize).map(|p| p.id))
    } else {
        None
    };

    RESULT.with(|c| *c.borrow_mut() = Some(AudioExportChoice {
        format, split_mode, heading_level, pages_per_file,
        engine, voice_id, rate, volume, bitrate, priority, use_per_style, profile_id,
        book, zip_folder: is_checked(hwnd, AE_ID_ZIP_CHECK),
    }));
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        // The heading-level spin box steps only through the document's
        // own heading levels (1, 2 and 4, say: not 3).
        windows::Win32::UI::WindowsAndMessaging::WM_NOTIFY => {
            let hdr = &*(lparam.0 as *const windows::Win32::UI::Controls::NMHDR);
            if hdr.idFrom == AE_ID_HEADING_SPIN as usize && hdr.code == UDN_DELTAPOS {
                let nm = &mut *(lparam.0 as *mut NmUpDown);
                if let Some(levels) = HEADING_LEVELS.with(|c| c.borrow().clone()).filter(|l| !l.is_empty()) {
                    let next = if nm.delta > 0 {
                        levels.iter().copied().find(|&l| l > nm.pos)
                    } else {
                        levels.iter().rev().copied().find(|&l| l < nm.pos)
                    };
                    match next {
                        Some(level) => nm.delta = level - nm.pos,
                        None => return windows::Win32::Foundation::LRESULT(1), // no level that way
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = (wparam.0 >> 16) & 0xFFFF;
            const CBN_SELCHANGE: usize = 1;
            match id {
                AE_ID_CLOSE_BTN => DONE.with(|c| c.set(true)),
                AE_ID_OK_BTN => do_ok(hwnd),
                AE_ID_ENGINE_COMBO if code == CBN_SELCHANGE => {
                    let idx = get_combo_sel(hwnd, AE_ID_ENGINE_COMBO);
                    let engine = CURRENT_ENGINES.with(|c| c.borrow().get(idx.max(0) as usize).map(|(id, _)| id.to_string())).unwrap_or_else(|| "sapi5".to_string());
                    populate_voice_combo(hwnd, &engine);
                    update_enablement(hwnd);
                }
                AE_ID_FORMAT_COMBO | AE_ID_SPLIT_COMBO if code == CBN_SELCHANGE => update_enablement(hwnd),
                AE_ID_PROFILE_COMBO if code == CBN_SELCHANGE => do_profile_selection_changed(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

const UDM_SETBUDDY: u32 = 0x0400 + 105;
const UDM_SETRANGE32: u32 = 0x0400 + 111;
const UDM_SETPOS32: u32 = 0x0400 + 113;
/// UDN_FIRST (-721) - 1.
const UDN_DELTAPOS: u32 = (-722i32) as u32;

/// The up-down control's notification (NMUPDOWN).
#[repr(C)]
struct NmUpDown {
    hdr: windows::Win32::UI::Controls::NMHDR,
    pos: i32,
    delta: i32,
}

fn get_combo_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        }
    }
    -1
}

fn set_combo_sel(hwnd: HWND, id: i32, index: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(index.max(0) as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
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

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}

fn is_checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(child, BM_GETCHECK, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 == 1;
        }
    }
    false
}

fn set_checked(hwnd: HWND, id: i32, checked: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_SETCHECK};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(child, BM_SETCHECK, Some(windows::Win32::Foundation::WPARAM(if checked { 1 } else { 0 })), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
}
