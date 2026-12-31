//! Speech Settings dialog (Tier 1 item 3 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Tabbed dialog mirroring `SpeechSettingsDialog.xaml.cs`. The C#
//! version has 3 tabs: Voice, Pronunciation, Document Elements.
//! This Rust port implements the Voice tab with a TreeView of voices
//! (SAPI5 from `sapi5::list_voices`), Rate/Volume sliders, Test Voice
//! button, and chunk granularity combo; and the Pronunciation tab
//! (scope combo + list + Add/Edit/Delete, backed by the real
//! `preferences_db` pronunciation CRUD). The dictionary is applied to
//! the text before any engine speaks it (`crate::pronunciation`), in
//! three scopes: global, one engine, or one voice. The Document Elements tab gives
//! styles their own voices and rates.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};
use windows::Win32::UI::Controls::HTREEITEM;

/// `TBM_GETPOS` is missing from the windows 0.62 crate; use the raw
/// message ID (1024). See Win32 docs for `TBM_GETPOS`.
const TBM_GETPOS: u32 = 1024;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSpeechSettingsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Speech Settings";

pub(crate) const SS_ID_VOICE_TREE: i32 = 4201;
pub(crate) const SS_ID_SELECTED_LABEL: i32 = 4202;
pub(crate) const SS_ID_RATE_SLIDER: i32 = 4203;
pub(crate) const SS_ID_RATE_LABEL: i32 = 4204;
pub(crate) const SS_ID_VOLUME_SLIDER: i32 = 4205;
pub(crate) const SS_ID_VOLUME_LABEL: i32 = 4206;
pub(crate) const SS_ID_TEST_BTN: i32 = 4207;
pub(crate) const SS_ID_CHUNK_COMBO: i32 = 4208;
pub(crate) const SS_ID_TAB_CTRL: i32 = 4209;
pub(crate) const SS_ID_SCOPE_COMBO: i32 = 4210;
pub(crate) const SS_ID_PRON_LIST: i32 = 4211;
pub(crate) const SS_ID_PRON_ADD_BTN: i32 = 4212;
pub(crate) const SS_ID_PRON_EDIT_BTN: i32 = 4213;
pub(crate) const SS_ID_PRON_DELETE_BTN: i32 = 4214;
pub(crate) const SS_ID_OK_BTN: i32 = 1;
pub(crate) const SS_ID_CLOSE_BTN: i32 = 2;

// Profile row (docked above OK/Cancel, real port of the C# dialog's
// "Profile:" row - see `create_speech_controls`).
pub(crate) const SS_ID_PROFILE_COMBO: i32 = 4215;
pub(crate) const SS_ID_PROFILE_NAME_BOX: i32 = 4216;
pub(crate) const SS_ID_PROFILE_SAVE_BTN: i32 = 4217;
pub(crate) const SS_ID_PROFILE_DELETE_BTN: i32 = 4218;
pub(crate) const SS_ID_PROFILE_NEW_BTN: i32 = 4231;
pub(crate) const SS_ID_PROFILE_RENAME_BTN: i32 = 4232;
/// Real gap closed here (user-reported: "add the effects to the speech
/// settings dialog... ensure that the creation of effect profiles is
/// fully wired up") - opens `dialogs::voice_effects` seeded with the
/// current profile's `VoiceEffectSettings`; the result is held in
/// `CURRENT_PROFILE_EFFECTS` until Save/Rename actually persists it.
pub(crate) const SS_ID_PROFILE_EFFECTS_BTN: i32 = 4237;

// Document Elements tab: per-style speech overrides.
pub(crate) const SS_ID_ELEM_COMBO: i32 = 4219;
pub(crate) const SS_ID_ELEM_VOICE_COMBO: i32 = 4220;
pub(crate) const SS_ID_ELEM_RATE_SLIDER: i32 = 4221;
pub(crate) const SS_ID_ELEM_RATE_LABEL: i32 = 4222;
pub(crate) const SS_ID_ELEM_VOL_SLIDER: i32 = 4223;
pub(crate) const SS_ID_ELEM_VOL_LABEL: i32 = 4224;
pub(crate) const SS_ID_ELEM_PITCH_SLIDER: i32 = 4225;
pub(crate) const SS_ID_ELEM_PITCH_LABEL: i32 = 4226;
pub(crate) const SS_ID_ELEM_LIST: i32 = 4227;
pub(crate) const SS_ID_ELEM_SAVE_BTN: i32 = 4228;
pub(crate) const SS_ID_ELEM_RESET_BTN: i32 = 4229;
pub(crate) const SS_ID_ELEM_DELETE_BTN: i32 = 4230;
/// Real gap closed here (user-reported: "in the speech elements panel,
/// we need to have a pause before and a pause after each element") -
/// genuinely new, C# has no equivalent field at all.
pub(crate) const SS_ID_ELEM_PAUSE_BEFORE: i32 = 4233;
pub(crate) const SS_ID_ELEM_PAUSE_AFTER: i32 = 4234;
/// Same "Voice Effects…" editor as `SS_ID_PROFILE_EFFECTS_BTN`, seeded
/// from and saved into the selected element style's own effects instead
/// of the whole profile's - held in `CURRENT_ELEM_EFFECTS` until Save
/// Element Style persists it.
pub(crate) const SS_ID_ELEM_EFFECTS_BTN: i32 = 4238;
pub(crate) const SS_ID_OUTPUT_COMBO: i32 = 4239;
/// Where the voice sits between the left and right speakers: the profile's (the narrator's), and each
/// document element's own (a Speaker style, say). -10 (all left) to +10 (all right), 0 the centre.
pub(crate) const SS_ID_PAN_SLIDER: i32 = 4240;
pub(crate) const SS_ID_PAN_LABEL: i32 = 4241;
pub(crate) const SS_ID_ELEM_PAN_SLIDER: i32 = 4242;
pub(crate) const SS_ID_ELEM_PAN_LABEL: i32 = 4243;
/// Speaks a sample in the voice, rate, pan and effects chosen for the element (before they are saved).
pub(crate) const SS_ID_ELEM_TEST_BTN: i32 = 4244;
/// Move the Element box to the next or previous Speaker style, for setting up one voice per speaker.
pub(crate) const SS_ID_ELEM_NEXT_SPEAKER_BTN: i32 = 4245;
pub(crate) const SS_ID_ELEM_PREV_SPEAKER_BTN: i32 = 4246;
/// "Hear changes as I make them": on each tab, and the same setting (`prefs.speech_live_preview`).
pub(crate) const SS_ID_LIVE_CHECK: i32 = 4247;
pub(crate) const SS_ID_ELEM_LIVE_CHECK: i32 = 4248;
/// "Switch voice by paragraph language" (`prefs.speech_language_voices`, on by default).
pub(crate) const SS_ID_LANGUAGE_VOICES_CHECK: i32 = 4249;
/// "Even out the loudness" (`prefs.speech_level_loudness`, off by default).
pub(crate) const SS_ID_LEVEL_CHECK: i32 = 4250;
/// How long the sliders must be still before the sample is spoken again, and the timer that waits for it.
const PREVIEW_TIMER: usize = 0x5E01;
const PREVIEW_DELAY_MS: u32 = 350;
/// What the sample says.
const SAMPLE_TEXT: &str = "This is a test of the selected voice.";

/// The words for a pan slider position: "Centre", "Left 30%", "Right 70%".
pub(crate) fn pan_text(position: i32) -> String {
    match position.clamp(-100, 100) {
        0 => "Centre".to_string(),
        v if v < 0 => format!("Left {}%", -v),
        v => format!("Right {}%", v),
    }
}

/// A pan slider position (-100..100, 1 % a place) as the pan the audio uses (-1.0 left .. 1.0 right).
pub(crate) fn pan_of_position(position: i32) -> f32 {
    position.clamp(-100, 100) as f32 / 100.0
}

pub(crate) fn position_of_pan(pan: f32) -> i32 {
    (pan.clamp(-1.0, 1.0) * 100.0).round() as i32
}


/// Real port of C#'s static `ElementNames`/`PreferredOrder` fallback list
/// - the built-in paragraph styles this Rust port's Styles Pane already
/// shows (`scanmaster_core::builtin_styles::all()`), minus its trailing
/// character styles (Emphasis/Strong/Code Char), which C#'s own list
/// doesn't offer as speech-element targets either.
const ELEMENT_NAMES: &[&str] = &[
    "Normal", "Heading 1", "Heading 2", "Heading 3", "Heading 4", "Heading 5", "Heading 6",
    "Quote", "Code", "Header", "Footer", "Caption",
];

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static PRON_ENTRIES: std::cell::RefCell<Vec<crate::preferences_db::PronunciationEntry>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The scope (`global`, `engine:kokoro`, `voice:kokoro|af_bella`) of each row of the Pronunciation
    /// tab's Scope box, in order.
    static PRON_SCOPE_KEYS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static VOICE_GROUP: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static PRON_GROUP: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static ELEM_GROUP: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    /// `(engine, real_voice_id)` for the voices currently listed in
    /// `SS_ID_VOICE_TREE`, indexed to match `TVITEMW::lParam` on each tree
    /// row - see `populate_voices`'s own doc comment for the bug this
    /// fixes (the tree previously had no way to recover a voice's real ID
    /// from a selection, only its display text). `engine` was added
    /// alongside a real, separate bug fix: the tree used to be SAPI5-only,
    /// so every row's engine was implicitly "sapi5" and nothing tracked it
    /// explicitly; now that Kokoro voices are real rows too, selecting one
    /// needs to resolve to `("kokoro", "af_bella")`, not silently save as
    /// a SAPI5 voice (`current_profile_voice_engine`'s old hardcoded
    /// `"sapi5"` return did exactly that).
    static VOICE_IDS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Real gap closed here (user-reported: "we need to be able to
    /// create custom styles for character, paragraph, etc. Those will be
    /// shown in the speech elements dialog"): `SS_ID_ELEM_COMBO` used to
    /// always show the fixed `ELEMENT_NAMES` fallback list regardless of
    /// what styles the open document actually has - direct equivalent of
    /// C#'s `SpeechSettingsDialog(..., IEnumerable<string>? styleNames)`
    /// constructor parameter, which this Rust port never had. Backs
    /// `SS_ID_ELEM_COMBO`'s rows (index-for-index) so
    /// `selected_elem_name`/`do_elem_list_selection_changed` can resolve
    /// a selection to a real name without depending on the static array.
    static CURRENT_ELEM_NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The speech profile currently loaded into the dialog's controls -
    /// `None` until a profile is saved/loaded, matching C#'s
    /// `_currentProfileId`. Element-style Save/Reset/Delete and the
    /// "Configured elements" list all key off this.
    static CURRENT_PROFILE_ID: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) };
    /// Backs `SS_ID_ELEM_LIST`'s rows (same "cache the query results
    /// alongside the display strings" pattern `PRON_ENTRIES` already
    /// establishes for the Pronunciation list), so selecting a row can
    /// recover which element it's for without re-parsing the display text.
    static ELEM_STYLES: std::cell::RefCell<Vec<crate::preferences_db::ElementSpeechStyle>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Cached `(display_name, token_id)` list backing BOTH the voice tree
    /// and the Document Elements tab's own voice combo, so the two stay
    /// in sync without querying SAPI5 twice - populated by
    /// `populate_voices`.
    static ALL_VOICES: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The profile-level effects chain currently loaded into the dialog -
    /// round-tripped to/from `SpeechProfile::effects` via
    /// `VoiceEffectSettings::to_json`/`from_json`. Edited only through the
    /// "Voice Effects…" sub-dialog, not directly.
    static CURRENT_PROFILE_EFFECTS: std::cell::RefCell<scanmaster_core::audio_effects::VoiceEffectSettings> = std::cell::RefCell::new(Default::default());
    /// Same idea as `CURRENT_PROFILE_EFFECTS`, for the currently selected
    /// Document Elements row (`ElementSpeechStyle::effects`).
    static CURRENT_ELEM_EFFECTS: std::cell::RefCell<scanmaster_core::audio_effects::VoiceEffectSettings> = std::cell::RefCell::new(Default::default());
}

pub(crate) fn show_speech_settings_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let started = std::time::Instant::now();
    let hwnd = ensure_dialog();
    let created = started.elapsed();
    populate_voices(hwnd);
    let voices = started.elapsed();
    load_settings(hwnd);
    let settings = started.elapsed();
    // Real port of C#'s `LoadProfiles`, called last so the active
    // profile's own voice/rate/volume (if any) override whatever
    // `load_settings` just restored from the plain `prefs.*` keys -
    // matches C#'s own load order (`LoadProfiles` runs, then `ApplyProfile`
    // inside it overwrites the sliders again).
    load_profiles(hwnd);
    set_live_checks(hwnd, crate::preferences_db_for_dialogs().is_none_or(|db| db.get_setting_bool("prefs.speech_live_preview", true)));
    unsafe {
        if let Ok(c) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_LANGUAGE_VOICES_CHECK) {
            framework::set_checked(c, crate::speech_manager::language_voices_enabled());
        }
        if let Ok(c) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_LEVEL_CHECK) {
            framework::set_checked(c, crate::speech_manager::loudness_levelling_enabled());
        }
    }
    scanmaster_core::logging::log_info("SpeechSettings", &format!(
        "opened in {:.2}s: window {:.2}s, voices {:.2}s, settings {:.2}s, profiles {:.2}s",
        started.elapsed().as_secs_f32(), created.as_secs_f32(), (voices - created).as_secs_f32(), (settings - voices).as_secs_f32(), (started.elapsed() - settings).as_secs_f32()));
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    // Real gap closed here (user-reported): C#'s dialog explicitly focuses
    // `VoiceTree` on load (`OnLoaded`'s `Dispatcher.BeginInvoke(() =>
    // VoiceTree.Focus())`), so a screen-reader user lands directly on the
    // voice list - the single most important control in this dialog.
    // `focus_first_control` here would instead land on whatever happens to
    // be first in tab order, which is not guaranteed to be the tree.
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) {
            let _ = SetFocus(Some(tree));
        } else {
            framework::focus_first_control(hwnd);
        }
    }
}

pub(crate) fn route_speech_settings_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_speech_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Real bug found live (via automated click testing): 560
                // was the client height budget BEFORE the Profile row was
                // added below the tab control - `CreateWindowExW`'s size
                // is the OUTER window (title bar + borders included, not
                // AdjustWindowRect-compensated), so the actual client area
                // was only ~500px tall, clipping the Profile row and even
                // OK/Cancel below the visible/clickable window bounds
                // entirely. Grown to fit everything the layout below
                // actually places, up to OK/Cancel's own bottom edge
                // (524) plus margin.
                // Grown again (610 -> 660) for the New/Rename buttons'
                // own row - same real "window too short for its real
                // content" class of bug already found and fixed once for
                // this dialog when the Profile row was first added; see
                // that fix's own comment.
                CW_USEDEFAULT, CW_USEDEFAULT, 700, 660,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(speech settings) failed")
        };
        create_speech_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_speech_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(speech_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_speech_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let treeview_class = framework::to_wide("SysTreeView32");
    let combobox_class = framework::to_wide("COMBOBOX");
    let listbox_class = framework::to_wide("LISTBOX");
    let edit_class = framework::to_wide("EDIT");
    let tab_class = framework::to_wide("SysTabControl32");
    // Real bug found via a live screenshot: the Rate/Volume sliders were
    // created as `&static_class` ("STATIC") with trackbar style bits
    // (TBS_HORZ/TBS_AUTOTICKS) applied - a plain STATIC control has no
    // idea what those bits mean, so they rendered as a blank line and
    // every `TBM_SETPOS`/`TBM_GETPOS` call elsewhere in this file was
    // silently a no-op against a control that was never really a
    // trackbar. `msctls_trackbar32` (registered at startup via
    // `InitCommonControlsEx`'s `ICC_BAR_CLASSES`, which covers trackbar
    // controls) is the real window class.
    let trackbar_class = framework::to_wide("msctls_trackbar32");

    // Tab strip
    let tab_ctrl = framework::control(hwnd, instance, &tab_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0,
        12, 8, 694, 452, SS_ID_TAB_CTRL);
    populate_tab_strip(tab_ctrl);

    let mut voice_group: Vec<HWND> = Vec::new();
    let mut pron_group: Vec<HWND> = Vec::new();

    // ── Voice tab ────────────────────────────────────────────────────
    voice_group.push(framework::control(hwnd, instance, &static_class, "&Voices:", 0, 24, 40, 300, 18, 0));
    voice_group.push(framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0001 /* TVS_HASBUTTONS */
            | 0x0002 /* TVS_HASLINES */
            | 0x0004 /* TVS_LINESATROOT */,
        24, 60, 330, 380, SS_ID_VOICE_TREE));

    // Right side: selected voice, sliders, test, chunk granularity
    voice_group.push(framework::control(hwnd, instance, &static_class, "No voice selected", 0, 366, 40, 330, 36, SS_ID_SELECTED_LABEL));

    // Rate slider
    voice_group.push(framework::control(hwnd, instance, &static_class, "&Rate:", 0, 366, 84, 40, 18, 0));
    // Real bug found via a static audit: real TBS_HORZ is 0x0000 (the
    // default - horizontal is what you get in the absence of TBS_VERT,
    // there's no dedicated bit to set), and real TBS_AUTOTICKS is 0x0001,
    // not 0x0010 (which is TBS_NOTICKS). The old flags accidentally set
    // AUTOTICKS's bit via the mislabeled "TBS_HORZ" AND NOTICKS's bit via
    // the mislabeled "TBS_AUTOTICKS" - the two contradict, and NOTICKS
    // wins, so these sliders never showed tick marks despite the code's
    // own evident intent.
    let rate_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* TBS_AUTOTICKS */,
        366, 104, 280, 24, SS_ID_RATE_SLIDER);
    voice_group.push(rate_slider);
    voice_group.push(framework::control(hwnd, instance, &static_class, "0", 0, 652, 104, 40, 18, SS_ID_RATE_LABEL));

    // Volume slider
    // "Volume:" label widened from 40px - too narrow for its own text,
    // clipped to "Volum" (found via the same live screenshot).
    voice_group.push(framework::control(hwnd, instance, &static_class, "Volu&me:", 0, 366, 134, 70, 18, 0));
    let volume_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        366, 154, 280, 24, SS_ID_VOLUME_SLIDER);
    voice_group.push(volume_slider);
    voice_group.push(framework::control(hwnd, instance, &static_class, "100", 0, 652, 154, 40, 18, SS_ID_VOLUME_LABEL));

    // Trackbars default to a 0..100 range - correct for Volume, but Rate
    // is a signed -10..+10 SAPI-scale value (same convention as
    // Preferences' Rate field), so its range needs setting explicitly or
    // negative rates would silently clamp to 0.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::UI::Controls::{TBM_SETRANGEMIN, TBM_SETRANGEMAX};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        let _ = SendMessageW(rate_slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(-50)));
        let _ = SendMessageW(rate_slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(50)));
        let _ = SendMessageW(volume_slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = SendMessageW(volume_slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(100)));
    }

    // Test button
    voice_group.push(framework::control(hwnd, instance, &button_class, "&Test Voice", framework::PUSHBUTTON_STYLE, 366, 188, 100, 24, SS_ID_TEST_BTN));
    voice_group.push(framework::control(hwnd, instance, &button_class, "&Hear changes as I make them", framework::CHECKBOX_STYLE, 476, 190, 200, 20, SS_ID_LIVE_CHECK));

    // Chunk granularity
    voice_group.push(framework::control(hwnd, instance, &static_class, "Chunk &granularity:", 0, 366, 224, 100, 18, 0));
    let chunk_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        366, 244, 200, 200, SS_ID_CHUNK_COMBO);
    populate_chunk_combo(chunk_combo);
    voice_group.push(chunk_combo);

    // Output device - the same setting as Preferences > Speech (stored in
    // the profile).
    voice_group.push(framework::control(hwnd, instance, &static_class, "O&utput device:", 0, 366, 276, 100, 18, 0));
    let output_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        366, 296, 300, 200, SS_ID_OUTPUT_COMBO);
    super::output_device::fill(output_combo, None);
    voice_group.push(output_combo);

    // Stereo position of this profile's voice (the narrator).
    voice_group.push(framework::control(hwnd, instance, &static_class, "Pan (&left to right):", 0, 366, 330, 250, 18, 0));
    let pan_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        366, 350, 200, 24, SS_ID_PAN_SLIDER);
    voice_group.push(pan_slider);
    voice_group.push(framework::control(hwnd, instance, &static_class, "Centre", 0, 572, 354, 100, 18, SS_ID_PAN_LABEL));
    set_pan_range(pan_slider);

    // A paragraph tagged with another language (Format > Language) is read with a voice of that language.
    voice_group.push(framework::control(hwnd, instance, &button_class, "&Switch voice by paragraph language", framework::CHECKBOX_STYLE, 366, 388, 330, 20, SS_ID_LANGUAGE_VOICES_CHECK));
    // Each piece of speech is brought to the same loudness (reading aloud and saving as audio).
    voice_group.push(framework::control(hwnd, instance, &button_class, "Even out the &loudness", framework::CHECKBOX_STYLE, 366, 412, 330, 20, SS_ID_LEVEL_CHECK));

    // ── Pronunciation tab ────────────────────────────────────────────
    pron_group.push(framework::control(hwnd, instance, &static_class, "&Scope:", 0, 24, 40, 60, 18, 0));
    let scope_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        90, 38, 220, 200, SS_ID_SCOPE_COMBO);
    populate_scope_combo(scope_combo);
    pron_group.push(scope_combo);

    pron_group.push(framework::control(hwnd, instance, &static_class, "&Pronunciations:", 0, 24, 68, 200, 18, 0));
    // Real bug fixed alongside the profile/element work (same class as
    // this session's earlier LBS_NOTIFY sweep across Clips/Comments/
    // Dictionary Lookup/OCR Language Manager/Plugin Manager/Styles/
    // Thesaurus - this dialog's own Pronunciation list was missed then,
    // since Speech Settings wasn't part of that report): without
    // `LBS_NOTIFY` (0x0001) a LISTBOX never sends `LBN_SELCHANGE`, so
    // selecting a pronunciation - by mouse OR arrow keys - never enabled
    // Edit/Delete.
    pron_group.push(framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        24, 88, 630, 300, SS_ID_PRON_LIST));

    pron_group.push(framework::control(hwnd, instance, &button_class, "&Add…", framework::PUSHBUTTON_STYLE, 24, 396, 90, 24, SS_ID_PRON_ADD_BTN));
    pron_group.push(framework::control(hwnd, instance, &button_class, "&Edit…", framework::PUSHBUTTON_STYLE, 122, 396, 90, 24, SS_ID_PRON_EDIT_BTN));
    pron_group.push(framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 220, 396, 90, 24, SS_ID_PRON_DELETE_BTN));

    // ── Document Elements tab ─────────────────────────────────────────
    let mut elem_group: Vec<HWND> = Vec::new();

    elem_group.push(framework::control(hwnd, instance, &static_class, "Eleme&nt:", 0, 24, 40, 70, 18, 0));
    let elem_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        100, 38, 220, 200, SS_ID_ELEM_COMBO);
    populate_elem_combo(hwnd);
    elem_group.push(elem_combo);
    elem_group.push(framework::control(hwnd, instance, &button_class, "Pre&vious Speaker", framework::PUSHBUTTON_STYLE, 330, 36, 150, 24, SS_ID_ELEM_PREV_SPEAKER_BTN));
    elem_group.push(framework::control(hwnd, instance, &button_class, "Ne&xt Speaker", framework::PUSHBUTTON_STYLE, 486, 36, 130, 24, SS_ID_ELEM_NEXT_SPEAKER_BTN));

    elem_group.push(framework::control(hwnd, instance, &static_class, "Spea&ker:", 0, 24, 68, 70, 18, 0));
    let elem_voice_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        100, 66, 300, 200, SS_ID_ELEM_VOICE_COMBO);
    elem_group.push(elem_voice_combo);
    elem_group.push(framework::control(hwnd, instance, &button_class, "&Test Voice", framework::PUSHBUTTON_STYLE, 410, 65, 110, 24, SS_ID_ELEM_TEST_BTN));
    elem_group.push(framework::control(hwnd, instance, &button_class, "Hear c&hanges live", framework::CHECKBOX_STYLE, 528, 67, 140, 20, SS_ID_ELEM_LIVE_CHECK));

    elem_group.push(framework::control(hwnd, instance, &static_class, "&Rate:", 0, 24, 96, 70, 18, 0));
    let elem_rate_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        100, 94, 260, 24, SS_ID_ELEM_RATE_SLIDER);
    elem_group.push(elem_rate_slider);
    elem_group.push(framework::control(hwnd, instance, &static_class, "0", 0, 366, 96, 40, 18, SS_ID_ELEM_RATE_LABEL));

    elem_group.push(framework::control(hwnd, instance, &static_class, "&Volume:", 0, 24, 126, 70, 18, 0));
    let elem_vol_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        100, 124, 260, 24, SS_ID_ELEM_VOL_SLIDER);
    elem_group.push(elem_vol_slider);
    elem_group.push(framework::control(hwnd, instance, &static_class, "100", 0, 366, 126, 40, 18, SS_ID_ELEM_VOL_LABEL));

    elem_group.push(framework::control(hwnd, instance, &static_class, "&Pitch:", 0, 24, 156, 70, 18, 0));
    let elem_pitch_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        100, 154, 260, 24, SS_ID_ELEM_PITCH_SLIDER);
    elem_group.push(elem_pitch_slider);
    elem_group.push(framework::control(hwnd, instance, &static_class, "0", 0, 366, 156, 40, 18, SS_ID_ELEM_PITCH_LABEL));

    elem_group.push(framework::control(hwnd, instance, &static_class, "Pause &before (ms):", 0, 440, 96, 110, 18, 0));
    elem_group.push(framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 555, 94, 60, 22, SS_ID_ELEM_PAUSE_BEFORE));
    elem_group.push(framework::control(hwnd, instance, &static_class, "Pause a&fter (ms):", 0, 440, 126, 110, 18, 0));
    elem_group.push(framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, 555, 124, 60, 22, SS_ID_ELEM_PAUSE_AFTER));
    elem_group.push(framework::control(hwnd, instance, &static_class, "Pan (&left to right):", 0, 440, 156, 215, 18, 0));
    let elem_pan_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        440, 172, 150, 24, SS_ID_ELEM_PAN_SLIDER);
    elem_group.push(elem_pan_slider);
    elem_group.push(framework::control(hwnd, instance, &static_class, "Centre", 0, 594, 176, 66, 18, SS_ID_ELEM_PAN_LABEL));
    set_pan_range(elem_pan_slider);

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::UI::Controls::{TBM_SETRANGEMIN, TBM_SETRANGEMAX};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        for slider in [elem_rate_slider, elem_pitch_slider] {
            let _ = SendMessageW(slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(-50)));
            let _ = SendMessageW(slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(50)));
        }
        let _ = SendMessageW(elem_vol_slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = SendMessageW(elem_vol_slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(100)));
    }

    elem_group.push(framework::control(hwnd, instance, &static_class, "Configured elements:", 0, 24, 190, 200, 18, 0));
    elem_group.push(framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        24, 210, 630, 176, SS_ID_ELEM_LIST));

    elem_group.push(framework::control(hwnd, instance, &button_class, "&Save Element Style", framework::PUSHBUTTON_STYLE, 24, 396, 140, 24, SS_ID_ELEM_SAVE_BTN));
    elem_group.push(framework::control(hwnd, instance, &button_class, "&Reset to Default", framework::PUSHBUTTON_STYLE, 172, 396, 130, 24, SS_ID_ELEM_RESET_BTN));
    elem_group.push(framework::control(hwnd, instance, &button_class, "Delete St&yle", framework::PUSHBUTTON_STYLE, 310, 396, 110, 24, SS_ID_ELEM_DELETE_BTN));
    elem_group.push(framework::control(hwnd, instance, &button_class, "Element &Effects…", framework::PUSHBUTTON_STYLE, 430, 396, 130, 24, SS_ID_ELEM_EFFECTS_BTN));

    VOICE_GROUP.with(|c| *c.borrow_mut() = voice_group);
    PRON_GROUP.with(|c| *c.borrow_mut() = pron_group);
    ELEM_GROUP.with(|c| *c.borrow_mut() = elem_group);
    set_group_visible(hwnd, 0);

    // ── Profile row (docked between the tab control and OK/Cancel,
    // matching the C# dialog's own layout order top-to-bottom: tabs,
    // profile row, OK/Cancel) - real port of the C# dialog's named
    // speech-profile management, previously entirely absent from this
    // Rust port. Two rows, not one: C# itself has only Save/Delete (no
    // New/Rename either - confirmed by reading the XAML) - "New" was
    // implicit (type an unused name, Save creates it) and there's no
    // rename at all (the name is the DB's own unique key; "renaming" by
    // retyping the box and clicking Save would silently create an
    // ORPHAN second row instead of updating the original). Real gap
    // fixed here, user-reported after using the ported dialog: explicit
    // &New Profile (clears the form to real defaults, not a copy of
    // whatever was loaded) and &Rename Profile (a real in-place
    // `UPDATE ... SET name` on the selected row, not upsert-by-name)
    // buttons added on their own row so the four operations (New/
    // Rename/Save/Delete) are each unambiguous, rather than overloading
    // "Save" to mean three different things depending on what's typed.
    framework::control(hwnd, instance, &static_class, "Profi&le:", 0, 12, 466, 50, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        66, 464, 220, 200, SS_ID_PROFILE_COMBO);
    framework::control(hwnd, instance, &static_class, "&Name:", 0, 296, 466, 44, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 344, 464, 324, 22, SS_ID_PROFILE_NAME_BOX);

    framework::control(hwnd, instance, &button_class, "Ne&w Profile", framework::PUSHBUTTON_STYLE, 12, 494, 108, 24, SS_ID_PROFILE_NEW_BTN);
    framework::control(hwnd, instance, &button_class, "Rename Pr&ofile", framework::PUSHBUTTON_STYLE, 124, 494, 130, 24, SS_ID_PROFILE_RENAME_BTN);
    framework::control(hwnd, instance, &button_class, "Save Prof&ile", framework::PUSHBUTTON_STYLE, 258, 494, 108, 24, SS_ID_PROFILE_SAVE_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete Profile", framework::PUSHBUTTON_STYLE, 370, 494, 120, 24, SS_ID_PROFILE_DELETE_BTN);
    framework::control(hwnd, instance, &button_class, "Voice effe&cts…", framework::PUSHBUTTON_STYLE, 500, 494, 120, 24, SS_ID_PROFILE_EFFECTS_BTN);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 500, 530, 100, 24, SS_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 608, 530, 90, 24, SS_ID_CLOSE_BTN);

    // Every slider moves one place with Left and Right, five with Up and Down, ten with Page Up and Page Down.
    for id in [SS_ID_RATE_SLIDER, SS_ID_VOLUME_SLIDER, SS_ID_PAN_SLIDER, SS_ID_ELEM_RATE_SLIDER, SS_ID_ELEM_VOL_SLIDER, SS_ID_ELEM_PITCH_SLIDER, SS_ID_ELEM_PAN_SLIDER] {
        if let Ok(slider) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id) } {
            super::slider_keys::install(slider);
        }
    }
}

fn populate_tab_strip(tab: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::UI::Controls::{TCITEMW, TCIF_TEXT, TCM_INSERTITEMW};
        for (i, label) in ["Voice", "Pronunciation", "Document Elements"].iter().enumerate() {
            let mut text = framework::to_wide(label);
            let item = TCITEMW { mask: TCIF_TEXT, pszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() };
            let _ = SendMessageW(tab, TCM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(i)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
        }
    }
}

/// The Scope box of the Pronunciation tab: everything, then each speech engine, then each voice.
/// Rebuilt whenever the voices are listed; the scope that was chosen stays chosen.
fn populate_scope_combo(combo: HWND) {
    // A cloud engine's name is read from the saved providers (with all their voices), so ask once per engine.
    let labels: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
    let engine_label = |engine: &str| -> String {
        if let Some(label) = labels.borrow().get(engine) {
            return label.clone();
        }
        let label = match engine {
            "sapi5" => "SAPI 5".to_string(),
            "winrt" => "Windows voices".to_string(),
            "piper" => "Piper".to_string(),
            "kokoro" => "Kokoro".to_string(),
            "supertonic" => "Supertonic".to_string(),
            "neuralvoices" => "Neural Voices".to_string(),
            "lfm3audio" => "LFM3 Audio".to_string(),
            hosted if crate::engine_host::is_host_engine(hosted) => crate::engine_host::display_name(hosted),
            other => crate::cloud_tts::provider_for_engine(other).map(|p| p.name).unwrap_or_else(|| other.to_string()),
        };
        labels.borrow_mut().insert(engine.to_string(), label.clone());
        label
    };
    let mut items: Vec<(String, String)> = vec![(scanmaster_core::pronunciation::GLOBAL.to_string(), "Global: every engine and voice".to_string())];
    let voices = VOICE_IDS.with(|c| c.borrow().clone());
    let names = ALL_VOICES.with(|c| c.borrow().clone());
    let mut engines: Vec<String> = Vec::new();
    for (engine, _) in &voices {
        let engine = scanmaster_core::pronunciation::normal_engine(engine);
        if !engines.contains(&engine) {
            engines.push(engine);
        }
    }
    for engine in &engines {
        items.push((scanmaster_core::pronunciation::engine_scope(engine), format!("Engine: {}: every voice", engine_label(engine))));
    }
    for (i, (engine, voice_id)) in voices.iter().enumerate() {
        let name = names.get(i).map(|(n, _)| n.clone()).unwrap_or_else(|| voice_id.clone());
        items.push((scanmaster_core::pronunciation::voice_scope(engine, voice_id), format!("Voice: {} ({})", name, engine_label(&scanmaster_core::pronunciation::normal_engine(engine)))));
    }
    let previous = PRON_SCOPE_KEYS.with(|c| {
        let keys = c.borrow();
        current_scope_index(combo).and_then(|i| keys.get(i).cloned())
    });
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL};
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        for (_, label) in &items {
            let wide = framework::to_wide(label);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let chosen = previous.and_then(|p| items.iter().position(|(k, _)| *k == p)).unwrap_or(0);
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(chosen)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
    PRON_SCOPE_KEYS.with(|c| *c.borrow_mut() = items.into_iter().map(|(k, _)| k).collect());
}

fn current_scope_index(combo: HWND) -> Option<usize> {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_GETCURSEL};
    let sel = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 };
    (sel >= 0).then_some(sel as usize)
}

/// Shows only the controls belonging to `tab_index` (0 = Voice, 1 =
/// Pronunciation, 2 = Document Elements), mirroring the C# `TabControl`'s
/// single-visible-page behavior with plain Win32 `ShowWindow` toggling
/// (this dialog doesn't use real dialog templates/pages).
fn set_group_visible(hwnd: HWND, tab_index: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let vis = |want: i32| if tab_index == want { SW_SHOW } else { SW_HIDE };
    VOICE_GROUP.with(|c| for h in c.borrow().iter() { unsafe { let _ = ShowWindow(*h, vis(0)); } });
    PRON_GROUP.with(|c| for h in c.borrow().iter() { unsafe { let _ = ShowWindow(*h, vis(1)); } });
    ELEM_GROUP.with(|c| for h in c.borrow().iter() { unsafe { let _ = ShowWindow(*h, vis(2)); } });
    if tab_index == 1 {
        populate_pron_list(hwnd);
    }
}

/// Resolves a SAPI5 voice's registry `Language` attribute (one or more
/// semicolon-separated hex LCIDs - e.g. `"409"`, or `"409;407;40c"` for a
/// multilingual voice like "AndrewMultilingual") to a real, human-
/// readable language name (e.g. `"English"`) via the real
/// `LCIDToLocaleName`/`GetLocaleInfoEx` Win32 APIs, not a hand-maintained
/// lookup table - Windows' "Online (Natural)" cloud neural voices alone
/// span dozens of locales, a moving target no static table could keep up
/// with. Only the FIRST LCID is used for a multilingual voice's grouping
/// (its primary/base locale). Falls back to `"Other"` for anything that
/// fails to parse or resolve (a malformed/missing registry value) rather
/// than panicking or silently dropping the voice from the tree.
/// An engine's voices, `(name shown, id)`, in the order the voice list of Speech Settings shows them: grouped by
/// language (the groups in alphabetical order), by name within a group. For an engine the list does not group, the
/// engine's own order. What Speech > Next Voice and Previous Voice step through.
pub(crate) fn voices_in_list_order(engine: &str) -> Vec<(String, String)> {
    use std::collections::BTreeMap;
    let Ok(paths) = crate::app_paths_for_dialogs() else { return crate::speech_manager::voices_for_engine(engine) };
    let home = paths.home_directory.to_string_lossy().into_owned();
    match engine {
        "sapi5" => {
            let Ok(voices) = crate::sapi5::list_voices() else { return Vec::new() };
            let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for v in voices {
                groups.entry(sapi5_language_group(&v.language)).or_default().push((v.name, v.id));
            }
            groups.into_values().flat_map(|mut list| { list.sort_by(|a, b| a.0.cmp(&b.0)); list }).collect()
        }
        "winrt" => {
            let Ok(voices) = crate::winrt_tts::list_voices() else { return Vec::new() };
            let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for v in voices {
                groups.entry(bcp47_language_group(&v.language)).or_default().push((v.name.clone(), v.name));
            }
            groups.into_values().flat_map(|mut list| { list.sort_by(|a, b| a.0.cmp(&b.0)); list }).collect()
        }
        "kokoro" => {
            let mut groups: BTreeMap<&'static str, Vec<(String, String)>> = BTreeMap::new();
            for id in crate::speech_manager::kokoro_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&paths.home_directory, "kokoro")) {
                if let Some(lang) = scanmaster_core::kokoro::language::Lang::of_voice(&id) {
                    groups.entry(lang.display_name()).or_default().push((id.clone(), id));
                }
            }
            groups.into_values().flatten().collect()
        }
        e if crate::engine_host::is_host_engine(e) => {
            let voices = crate::engine_host::voices(&home, e);
            let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for v in &voices {
                let group = crate::engine_host::voice_group_name(e, &v.locale).unwrap_or_else(|| bcp47_language_group(&v.locale));
                groups.entry(group).or_default().push((v.name.clone(), v.id.clone()));
            }
            groups.into_values().flat_map(|mut list| { list.sort_by_key(|v| v.0.to_lowercase()); list }).collect()
        }
        e if e == crate::neural_voices::ENGINE => {
            let voices = crate::neural_voices::voices(&home);
            crate::neural_voices::by_language(&voices, bcp47_language_group)
                .into_iter()
                .flat_map(|(_, list)| list.into_iter().map(|v| (crate::neural_voices::short_name(&v.id), v.id)))
                .collect()
        }
        e if crate::cloud_tts::is_cloud_engine(e) => {
            let Some(provider) = crate::cloud_tts::provider_for_engine(e) else { return Vec::new() };
            let mut groups: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
            for v in provider.voices_or_builtin() {
                let group = if v.language.is_empty() { "Voices".to_string() } else { bcp47_language_group(&v.language) };
                groups.entry(group).or_default().push((crate::cloud_tts::voice_label(&v), v.id));
            }
            groups.into_values().flatten().collect()
        }
        e => crate::speech_manager::voices_for_engine(e),
    }
}

fn sapi5_language_group(language: &str) -> String {
    let first = language.split(';').next().unwrap_or("").trim();
    let Ok(lcid) = u32::from_str_radix(first, 16) else { return "Other".to_string() };
    unsafe {
        use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SENGLISHLANGUAGENAME};
        // LOCALE_NAME_MAX_LENGTH per the real Win32 header (winnls.h) -
        // not exposed as a constant by the `windows` crate's own bindings.
        let mut locale_name = [0u16; 85];
        let len = LCIDToLocaleName(lcid, Some(&mut locale_name), 0);
        if len == 0 { return "Other".to_string(); }
        let mut buf = [0u16; 100];
        let n = GetLocaleInfoEx(windows::core::PCWSTR(locale_name.as_ptr()), LOCALE_SENGLISHLANGUAGENAME, Some(&mut buf));
        if n <= 1 { return "Other".to_string(); }
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    }
}

/// Same purpose as `sapi5_language_group` (a real English display name
/// for a tree grouping node), for WinRT's `Windows.Media.SpeechSynthesis`
/// voices - these report their language as a BCP-47 tag directly (e.g.
/// `"en-US"`, via `SpeechSynthesizer::AllVoices`'s `Language` property),
/// not SAPI5's hex-LCID registry attribute, so `GetLocaleInfoEx` can be
/// called directly on it without the LCID lookup step SAPI5 needs first.
/// `("de", "thorsten, DE, medium")` for the Piper voice `de_DE-thorsten-medium`: its language and
/// the name it is listed under. `None` for a name that is not in Piper's `lang_REGION-name-quality` form.
fn piper_voice_parts(id: &str) -> Option<(String, String)> {
    let mut parts = id.splitn(3, '-');
    let (locale, name, quality) = (parts.next()?, parts.next()?, parts.next()?);
    let (family, region) = locale.split_once('_')?;
    Some((family.to_string(), format!("{}, {region}, {}", name.replace('_', " "), quality.replace('_', " "))))
}

fn bcp47_language_group(bcp47: &str) -> String {
    thread_local! {
        // Cloud providers list thousands of voices in a few dozen languages: ask Windows once per tag.
        static GROUPS: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    if let Some(name) = GROUPS.with(|g| g.borrow().get(bcp47).cloned()) {
        return name;
    }
    let name = bcp47_language_name(bcp47);
    GROUPS.with(|g| g.borrow_mut().insert(bcp47.to_string(), name.clone()));
    name
}

fn bcp47_language_name(bcp47: &str) -> String {
    unsafe {
        use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SENGLISHLANGUAGENAME};
        let wide = framework::to_wide(bcp47);
        let mut buf = [0u16; 100];
        let n = GetLocaleInfoEx(windows::core::PCWSTR(wide.as_ptr()), LOCALE_SENGLISHLANGUAGENAME, Some(&mut buf));
        if n <= 1 { return bcp47.to_string(); }
        String::from_utf16_lossy(&buf[..(n as usize - 1)])
    }
}

/// Real bug fixed here (user-reported: selecting "Microsoft Andrew" and
/// having it silently keep speaking as "Microsoft David" instead):
/// `TVN_SELCHANGEDW`'s handler could only ever read back a tree item's
/// visible TEXT ("Microsoft Andrew Online (Natural)"), which then got
/// passed straight to `Sapi5Voice::set_voice_by_id` - a function that
/// matches on the voice's real SAPI TOKEN ID (a registry path/GUID-like
/// string, nothing like the display name). That call was therefore
/// GUARANTEED to fail (`E_INVALIDARG`, silently discarded via `let _ =`)
/// for every single voice, every time - selecting a voice in this dialog
/// had literally never worked. Fixed by storing each row's real
/// `voice.id` alongside it (as a `VOICE_IDS` index in `TVITEMW::lParam` -
/// `lParam` is only `isize`-sized, too small for an arbitrary token-ID
/// string directly) so selection can recover the real ID, not just what's
/// on screen.
fn populate_voices(hwnd: HWND) {
    // Thousands of cloud voices go in one by one: with redraw on, the tree repaints and
    // raises accessibility events for every row, which made the dialog open slowly.
    let tree = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE).ok() };
    let set_redraw = |on: bool| if let Some(tree) = tree {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETREDRAW};
            let _ = SendMessageW(tree, WM_SETREDRAW, Some(windows::Win32::Foundation::WPARAM(on as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    };
    set_redraw(false);
    populate_voices_inner(hwnd);
    set_redraw(true);
    if let Some(tree) = tree {
        unsafe { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(tree), None, true); }
    }
}

fn populate_voices_inner(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return; };

        // Clear existing
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        VOICE_IDS.with(|c| c.borrow_mut().clear());
        ALL_VOICES.with(|c| c.borrow_mut().clear());

        // Add SAPI5 voices, grouped by real language - real gap closed
        // here, user-reported (same request as the Kokoro `English`
        // branch): SAPI5 previously listed every installed voice flat
        // under one root, mixing dozens of "Microsoft X Online (Natural)"
        // neural voices across every language/accent Windows offers with
        // no way to narrow down to just one - unlike Kokoro's tree, this
        // grouping isn't a correctness fix (any SAPI5 voice genuinely
        // works regardless of language, since SAPI5 voices each carry
        // their own real phonemizer, unlike Kokoro's shared English-only
        // one), just the same real usability improvement extended to the
        // other engine so both trees share one consistent shape. Grouped
        // via `sapi5_language_group`'s real `LCIDToLocaleName`/
        // `GetLocaleInfoEx` resolution of each voice's registry
        // `Language` attribute - not a hand-maintained table, which could
        // never keep up with however many locales these cloud neural
        // voices actually span.
        let stage = std::time::Instant::now();
        let sapi_voices = crate::sapi5::list_voices();
        scanmaster_core::logging::log_info("SpeechSettings", &format!("SAPI5 voices listed in {:.2}s", stage.elapsed().as_secs_f32()));
        if let Ok(voices) = sapi_voices {
            let mut engine_name = framework::to_wide("SAPI5");
            let mut item = TVINSERTSTRUCTW::default();
            item.hParent = HTREEITEM(0);
            item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
            item.Anonymous.item.pszText = windows::core::PWSTR(engine_name.as_mut_ptr());
            // Sentinel (out-of-range as a usize index) so selecting this
            // root "SAPI5" grouping node itself doesn't accidentally
            // resolve to voice index 0 via a default lParam of 0.
            item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
            let eng_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0;

            let mut by_language: std::collections::BTreeMap<String, Vec<&crate::sapi5::VoiceInfo>> = std::collections::BTreeMap::new();
            for voice in voices.iter() {
                by_language.entry(sapi5_language_group(&voice.language)).or_default().push(voice);
            }

            for (language, mut lang_voices) in by_language {
                lang_voices.sort_by(|a, b| a.name.cmp(&b.name));
                let mut lang_name = framework::to_wide(&language);
                let mut lang_item = TVINSERTSTRUCTW::default();
                lang_item.hParent = HTREEITEM(eng_handle as isize);
                lang_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                lang_item.Anonymous.item.pszText = windows::core::PWSTR(lang_name.as_mut_ptr());
                lang_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
                let lang_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&lang_item as *const _ as isize))).0;

                for voice in lang_voices {
                    let index = VOICE_IDS.with(|c| c.borrow().len());
                    let mut name_w = framework::to_wide(&voice.name);
                    let mut voice_item = TVINSERTSTRUCTW::default();
                    voice_item.hParent = HTREEITEM(lang_handle as isize);
                    voice_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                    voice_item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                    voice_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(index as isize);
                    let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&voice_item as *const _ as isize)));
                    VOICE_IDS.with(|c| c.borrow_mut().push(("sapi5".to_string(), voice.id.clone())));
                    ALL_VOICES.with(|c| c.borrow_mut().push((voice.name.clone(), voice.id.clone())));
                }
            }
        }

        // Real gap closed here, user-reported: "I downloaded Kokoro and it
        // does not show up in the speech settings dialog for me to pick
        // voices to use." This tree was SAPI5-only from the start (see
        // this function's own history above) - Kokoro (and Piper/
        // Supertonic) were wired as speakable engines but never surfaced
        // here at all, so there was no way to pick a Kokoro voice
        // regardless of Preferences' "Speech Engine" dropdown offering
        // "Kokoro" as a choice. Added as a second, parallel root node -
        // only shown if the model is actually present (this download is
        // optional/on-demand, not bundled - see `addon_catalog::
        // build_kokoro`), using the SAME real download location that
        // module's descriptor defines (`speech/kokoro/`, not the
        // `tools/kokoro/` this dialog's synthesis path itself was
        // wrongly assuming until the same audit that found this gap fixed
        // it too - see `speech_manager::NeuralEngine::synthesize`'s own
        // doc comment). Voice IDs come from `KokoroVoicePack::load` alone
        // - the same lightweight `voices-v1.0.bin` parse `synthesize`
        // itself uses for `voice_ids()` - deliberately NOT loading the
        // ~300 MB ONNX model just to populate a list of names in a
        // settings dialog.
        // Kokoro: its voices grouped by language (the first letter of a voice
        // id says which). Spanish, French, Hindi, Italian and Brazilian
        // Portuguese are phonemised by espeak-ng (from the Piper add-on).
        let stage = std::time::Instant::now();
        let _kokoro_log = StageLog("Kokoro".into(), stage);
        if let Ok(app_paths) = crate::app_paths_for_dialogs() {
            let model_dir = scanmaster_core::app_paths::addon_path(&app_paths.home_directory, "speech/kokoro");
            if model_dir.join("kokoro-v1.0.onnx").exists() {
                let mut by_language: std::collections::BTreeMap<&'static str, Vec<String>> = std::collections::BTreeMap::new();
                for id in crate::speech_manager::kokoro_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&app_paths.home_directory, "kokoro")) {
                    if let Some(lang) = scanmaster_core::kokoro::language::Lang::of_voice(&id) {
                        by_language.entry(lang.display_name()).or_default().push(id);
                    }
                }
                if !by_language.is_empty() {
                    let root = tree_insert(tree, 0, "Kokoro", -1);
                    for (language, ids) in by_language {
                        let parent = tree_insert(tree, root, language, -1);
                        for voice_id in ids {
                            let index = VOICE_IDS.with(|c| c.borrow().len());
                            tree_insert(tree, parent, &voice_id, index as isize);
                            VOICE_IDS.with(|c| c.borrow_mut().push(("kokoro".to_string(), voice_id.clone())));
                            ALL_VOICES.with(|c| c.borrow_mut().push((voice_id.clone(), voice_id)));
                        }
                    }
                }
            }
        }

        // WinRT, Piper, Supertonic — real gap closed here (user-reported:
        // "we need to see all the voices that is in the speech settings
        // dialog"). All three engines were fully working end-to-end via
        // `speech_manager`'s dispatch, but this tree only ever listed
        // SAPI5 and Kokoro - there was no way to browse or pick a WinRT/
        // Piper/Supertonic voice except by already knowing its exact
        // name/id from elsewhere. Piper and Supertonic in particular were
        // ALSO only ever synthesizing with a single hardcoded voice
        // regardless of selection until `speech_manager::NeuralEngine::
        // synthesize`'s own real-discovery fix (see `piper_voice_ids`/
        // `supertonic_voice_ids`'s doc comments) - this tree now reflects
        // exactly what synthesis can actually use.
        if let Ok(app_paths) = crate::app_paths_for_dialogs() {
            let home_dir = app_paths.home_directory.clone();

            drop(_kokoro_log);
            let _rest_log = StageLog("WinRT, Piper and Supertonic".into(), std::time::Instant::now());
            // WinRT — grouped by language, same shape as the SAPI5 branch.
            if crate::winrt_tts::is_available() {
                let stage = std::time::Instant::now();
                let winrt_voices = crate::winrt_tts::list_voices();
                scanmaster_core::logging::log_info("SpeechSettings", &format!("WinRT voices listed in {:.2}s", stage.elapsed().as_secs_f32()));
                if let Ok(voices) = winrt_voices {
                    if !voices.is_empty() {
                        let mut engine_name = framework::to_wide("WinRT");
                        let mut item = TVINSERTSTRUCTW::default();
                        item.hParent = HTREEITEM(0);
                        item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                        item.Anonymous.item.pszText = windows::core::PWSTR(engine_name.as_mut_ptr());
                        item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
                        let eng_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0;

                        let mut by_language: std::collections::BTreeMap<String, Vec<&scanmaster_core::speech::VoiceInfo>> = std::collections::BTreeMap::new();
                        for voice in voices.iter() {
                            by_language.entry(bcp47_language_group(&voice.language)).or_default().push(voice);
                        }

                        for (language, mut lang_voices) in by_language {
                            lang_voices.sort_by(|a, b| a.name.cmp(&b.name));
                            let mut lang_name = framework::to_wide(&language);
                            let mut lang_item = TVINSERTSTRUCTW::default();
                            lang_item.hParent = HTREEITEM(eng_handle as isize);
                            lang_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                            lang_item.Anonymous.item.pszText = windows::core::PWSTR(lang_name.as_mut_ptr());
                            lang_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
                            let lang_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&lang_item as *const _ as isize))).0;

                            for voice in lang_voices {
                                let index = VOICE_IDS.with(|c| c.borrow().len());
                                let mut name_w = framework::to_wide(&voice.name);
                                let mut voice_item = TVINSERTSTRUCTW::default();
                                voice_item.hParent = HTREEITEM(lang_handle as isize);
                                voice_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                                voice_item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                                voice_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(index as isize);
                                let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&voice_item as *const _ as isize)));
                                VOICE_IDS.with(|c| c.borrow_mut().push(("winrt".to_string(), voice.name.clone())));
                                ALL_VOICES.with(|c| c.borrow_mut().push((voice.name.clone(), voice.name.clone())));
                            }
                        }
                    }
                }
            }

            let home = app_paths.home_directory.to_string_lossy().into_owned();
            // LFM3 Audio: 19 languages, each with a female and a male voice.
            if crate::lfm3_audio::is_ready(&home) {
                let root = tree_insert(tree, 0, "LFM3 Audio", -1);
                let mut language_node: Option<(&str, isize)> = None;
                for voice in crate::lfm3_audio::all_voices() {
                    let parent = match language_node {
                        Some((code, node)) if code == voice.language_code => node,
                        _ => {
                            let node = tree_insert(tree, root, voice.language_label, -1);
                            language_node = Some((voice.language_code, node));
                            node
                        }
                    };
                    let index = VOICE_IDS.with(|c| c.borrow().len());
                    tree_insert(tree, parent, voice.gender, index as isize);
                    VOICE_IDS.with(|c| c.borrow_mut().push((crate::lfm3_audio::ENGINE.to_string(), voice.id.clone())));
                    ALL_VOICES.with(|c| c.borrow_mut().push((format!("{} - {} (LFM3 Audio)", voice.language_label, voice.gender), voice.id.clone())));
                }
            }

            // Engine programs from the add-on catalog (Phonon, ...), their voices grouped by language.
            for (engine, label) in crate::engine_host::catalog_only_engines(&home) {
                let _timer = StageLog(label.clone(), std::time::Instant::now());
                let root = tree_insert(tree, 0, &label, -1);
                let voices = crate::engine_host::voices(&home, &engine);
                if voices.is_empty() {
                    tree_insert(tree, root, "No voices yet. In the Plugin Manager, select this add-on and import its files.", -1);
                    continue;
                }
                let mut by_language: std::collections::BTreeMap<String, Vec<&crate::engine_host::HostVoice>> = std::collections::BTreeMap::new();
                for voice in &voices {
                    let group = crate::engine_host::voice_group_name(&engine, &voice.locale).unwrap_or_else(|| bcp47_language_group(&voice.locale));
                    by_language.entry(group).or_default().push(voice);
                }
                for (language, mut list) in by_language {
                    list.sort_by_key(|v| v.name.to_lowercase());
                    let parent = tree_insert(tree, root, &language, -1);
                    for voice in list {
                        let index = VOICE_IDS.with(|c| c.borrow().len());
                        tree_insert(tree, parent, &voice.name, index as isize);
                        VOICE_IDS.with(|c| c.borrow_mut().push((engine.clone(), voice.id.clone())));
                        ALL_VOICES.with(|c| c.borrow_mut().push((format!("{} ({label})", voice.name), voice.id.clone())));
                    }
                }
            }

            // Neural Voices: its voices grouped by language, then region (the host knows each voice's locale).
            if crate::neural_voices::is_ready(&home) {
                let _timer = StageLog("Neural Voices".into(), std::time::Instant::now());
                let voices = crate::neural_voices::voices(&home);
                if !voices.is_empty() {
                    let root = tree_insert(tree, 0, "Neural Voices", -1);
                    for (language, list) in crate::neural_voices::by_language(&voices, bcp47_language_group) {
                        let parent = tree_insert(tree, root, &language, -1);
                        for voice in list {
                            let index = VOICE_IDS.with(|c| c.borrow().len());
                            tree_insert(tree, parent, &crate::neural_voices::short_name(&voice.id), index as isize);
                            VOICE_IDS.with(|c| c.borrow_mut().push((crate::neural_voices::ENGINE.to_string(), voice.id.clone())));
                            ALL_VOICES.with(|c| c.borrow_mut().push((format!("{} (Neural Voices)", voice.id), voice.id.clone())));
                        }
                    }
                }
            }

            // Piper and Supertonic — flat lists (no language grouping;
            // every voice either engine currently offers is English).
            for (engine_key, engine_label, ids) in [
                ("piper", "Piper", crate::speech_manager::piper_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&home_dir, "piper"))),
                ("supertonic", "Supertonic", crate::speech_manager::supertonic_voice_ids(&scanmaster_core::app_paths::speech_dir_for(&home_dir, "supertonic"))),
            ] {
                if ids.is_empty() { continue; }
                let mut engine_name = framework::to_wide(engine_label);
                let mut item = TVINSERTSTRUCTW::default();
                item.hParent = HTREEITEM(0);
                item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                item.Anonymous.item.pszText = windows::core::PWSTR(engine_name.as_mut_ptr());
                item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
                let eng_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0;

                // Piper has voices in many languages: grouped by language, each named
                // "name, region, quality" (de_DE-thorsten-medium -> "thorsten, DE, medium").
                let mut piper_groups: std::collections::BTreeMap<String, isize> = std::collections::BTreeMap::new();
                for voice_id in ids {
                    let index = VOICE_IDS.with(|c| c.borrow().len());
                    let mut parent = eng_handle as isize;
                    let mut shown = voice_id.clone();
                    if engine_key == "piper" {
                        if let Some((family, label)) = piper_voice_parts(&voice_id) {
                            let language = bcp47_language_group(&family);
                            parent = *piper_groups.entry(language.clone()).or_insert_with(|| tree_insert(tree, eng_handle as isize, &language, -1));
                            shown = label;
                        }
                    }
                    let mut name_w = framework::to_wide(&shown);
                    let mut voice_item = TVINSERTSTRUCTW::default();
                    voice_item.hParent = HTREEITEM(parent);
                    voice_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                    voice_item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                    voice_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(index as isize);
                    let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&voice_item as *const _ as isize)));
                    VOICE_IDS.with(|c| c.borrow_mut().push((engine_key.to_string(), voice_id.clone())));
                    ALL_VOICES.with(|c| c.borrow_mut().push((voice_id.clone(), voice_id)));
                }
            }
        }

        // Cloud voices: one root per provider set up in Preferences > Cloud
        // TTS, its voices grouped by language. A voice is saved in a profile
        // with the engine `cloud:<id>`, so reading and audio export find it.
        for provider in crate::cloud_tts::providers() {
            let stage = std::time::Instant::now();
            let _timer = scopeguard_log(&provider.name, stage);
            let engine_key = provider.engine();
            let voices = provider.voices_or_builtin();
            let root = tree_insert(tree, 0, &provider.name, -1);
            if voices.is_empty() {
                tree_insert(tree, root, "No voices yet. In Preferences, Cloud TTS, choose Edit, then Save, to fetch them.", -1);
                continue;
            }
            let mut by_language: std::collections::BTreeMap<String, Vec<&scanmaster_core::cloud_tts::CloudVoice>> = std::collections::BTreeMap::new();
            for voice in &voices {
                let group = if voice.language.is_empty() { "Voices".to_string() } else { bcp47_language_group(&voice.language) };
                by_language.entry(group).or_default().push(voice);
            }
            let flat = by_language.len() == 1 && by_language.contains_key("Voices");
            for (language, list) in by_language {
                let parent = if flat { root } else { tree_insert(tree, root, &language, -1) };
                for voice in list {
                    let index = VOICE_IDS.with(|c| c.borrow().len());
                    tree_insert(tree, parent, &crate::cloud_tts::voice_label(voice), index as isize);
                    VOICE_IDS.with(|c| c.borrow_mut().push((engine_key.clone(), voice.id.clone())));
                    ALL_VOICES.with(|c| c.borrow_mut().push((format!("{} ({})", voice.name, provider.name), voice.id.clone())));
                }
            }
        }
    }
    let stage = std::time::Instant::now();
    refresh_elem_voice_combo(hwnd);
    scanmaster_core::logging::log_info("SpeechSettings", &format!("element voice box filled in {:.2}s", stage.elapsed().as_secs_f32()));
    let stage = std::time::Instant::now();
    unsafe {
        if let Ok(combo) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_SCOPE_COMBO) {
            populate_scope_combo(combo);
        }
    }
    scanmaster_core::logging::log_info("SpeechSettings", &format!("scope box filled in {:.2}s", stage.elapsed().as_secs_f32()));
}

/// Logs how long a cloud provider's voices took to list when dropped.
struct StageLog(String, std::time::Instant);
impl Drop for StageLog {
    fn drop(&mut self) {
        scanmaster_core::logging::log_info("SpeechSettings", &format!("{} voices added in {:.2}s", self.0, self.1.elapsed().as_secs_f32()));
    }
}
fn scopeguard_log(name: &str, started: std::time::Instant) -> StageLog { StageLog(name.to_string(), started) }

/// Adds a row to the voice tree under `parent` (0 = a root), returning its handle.
/// `lparam` is the row's index in `VOICE_IDS`, or -1 for a heading.
fn tree_insert(tree: HWND, parent: isize, text: &str, lparam: isize) -> isize {
    use windows::Win32::UI::Controls::{TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW, TVM_INSERTITEMW};
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
    let mut wide = framework::to_wide(text);
    let mut item = TVINSERTSTRUCTW::default();
    item.hParent = HTREEITEM(parent);
    item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
    item.Anonymous.item.pszText = windows::core::PWSTR(wide.as_mut_ptr());
    item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(lparam);
    unsafe { SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0 }
}

/// Looks up the real voice ID for a `TVITEMW`'s `lParam` (the
/// `VOICE_IDS` index `populate_voices` assigned it).
fn voice_id_for_lparam(lparam: windows::Win32::Foundation::LPARAM) -> Option<String> {
    let index = lparam.0 as usize;
    VOICE_IDS.with(|c| c.borrow().get(index).map(|(_, id)| id.clone()))
}

/// Looks up which engine ("sapi5"/"kokoro") a `TVITEMW`'s `lParam` row
/// belongs to - see `VOICE_IDS`'s own doc comment for why this is needed
/// now that the tree holds more than one engine's voices.
fn engine_for_lparam(lparam: windows::Win32::Foundation::LPARAM) -> Option<String> {
    let index = lparam.0 as usize;
    VOICE_IDS.with(|c| c.borrow().get(index).map(|(engine, _)| engine.clone()))
}

// ── Document Elements tab ────────────────────────────────────────────
// Real port of C#'s Document Elements tab (`SpeechSettingsDialog.xaml.cs`
// PopulateElemCombo/RefreshElemVoiceCombo/RefreshElemList/
// LoadElemControlsFor/ResetElemControls/ElemSave_Click/etc.).

/// Real port of C#'s `ElementNamesForCombo`: the active document's own
/// real paragraph style names (so a custom style someone has actually
/// applied in the document shows up here too, not just the fixed
/// built-in list), in preferred order (`ELEMENT_NAMES`'s own ordering)
/// first, then any remaining document styles alphabetically. Falls back
/// to the plain `ELEMENT_NAMES` list when there's no open document or it
/// has no real paragraph styles at all (e.g. a brand new blank doc).
fn element_names_for_combo() -> Vec<String> {
    // Real gap closed here (user-reported: "let's do the custom styles
    // now" - custom styles need to show up here too, not just built-ins/
    // whatever the document already happens to use): unions the active
    // document's real in-use paragraph styles (via the custom-aware
    // reader, so a paragraph actually formatted as a custom style is
    // recognized as that style, not "Normal" - see `RichEditBridge::
    // get_paragraph_style_ranges_with_custom_styles`'s own doc comment)
    // with every custom style DEFINED at all, applied or not, matching
    // the spirit of C#'s own `Dom.Styles.Keys` (every style the document
    // KNOWS about, not just ones currently used somewhere).
    let custom_styles = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_custom_styles().ok())
        .unwrap_or_default();
    let doc_styles: std::collections::BTreeSet<String> = crate::with_active_editor(|editor| {
        editor.paragraph_style_ranges_with_custom_styles(&custom_styles)
            .into_iter().map(|(_, _, name)| name).collect()
    }).unwrap_or_default();
    let mut remaining: std::collections::BTreeSet<String> = doc_styles;
    for style in &custom_styles {
        remaining.insert(style.name.clone());
    }
    // Character styles (speakers in a dialogue...) come after the
    // paragraph styles, always listed so a voice can be set up before use.
    let char_names: Vec<String> = crate::char_styles::character_styles().into_iter().map(|s| s.name).collect();
    for name in &char_names {
        remaining.remove(name);
    }
    if remaining.is_empty() {
        let mut out: Vec<String> = ELEMENT_NAMES.iter().map(|s| s.to_string()).collect();
        out.extend(char_names);
        return out;
    }
    let mut ordered = Vec::new();
    for pref in ELEMENT_NAMES {
        if let Some(name) = remaining.iter().find(|n| n.eq_ignore_ascii_case(pref)).cloned() {
            remaining.remove(&name);
            ordered.push(name);
        }
    }
    ordered.extend(remaining); // BTreeSet is already alphabetical
    ordered.extend(char_names);
    ordered
}

fn populate_elem_combo(hwnd: HWND) {
    let names = element_names_for_combo();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_COMBO) else { return };
        for name in &names {
            let wide = framework::to_wide(name);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
    CURRENT_ELEM_NAMES.with(|c| *c.borrow_mut() = names);
}

/// Real port of C#'s `RefreshElemVoiceCombo`: "(use profile default)" plus
/// every real SAPI5 voice, formatted the same `"Display (id)"` way
/// `language_packs::combo_label`/`code_from_combo_label` already
/// establishes for the OCR-language dropdowns (see that module's own doc
/// comment) - a plain string round-trip, no item-data bookkeeping needed
/// for a combo that repopulates only when the dialog opens.
fn refresh_elem_voice_combo(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_VOICE_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        let default_w = framework::to_wide("(use profile default)");
        let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(default_w.as_ptr() as isize)));
        ALL_VOICES.with(|c| {
            for (name, id) in c.borrow().iter() {
                let label = crate::language_packs::combo_label(id, name);
                let wide = framework::to_wide(&label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        });
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

fn refresh_elem_list(hwnd: HWND) {
    let mut styles = Vec::new();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        let Ok(list) = GetDlgItem(Some(hwnd), SS_ID_ELEM_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        if let Some(profile_id) = CURRENT_PROFILE_ID.with(std::cell::Cell::get) {
            if let Some(db) = crate::preferences_db_for_dialogs() {
                if let Ok(s) = db.get_element_speech_styles(profile_id) { styles = s; }
            }
        }
        for s in &styles {
            let voice_label = if s.voice_id.is_empty() { "profile default".to_string() } else { s.voice_id.clone() };
            let mut display = format!("{}: {}, rate {}, vol {}, pitch {}", s.element, voice_label, s.rate, s.volume, s.pitch);
            if s.pan != 0.0 { display.push_str(&format!(", pan {}", pan_text(position_of_pan(s.pan)).to_lowercase())); }
            if s.pause_before_ms > 0 { display.push_str(&format!(", pause before {}ms", s.pause_before_ms)); }
            if s.pause_after_ms > 0 { display.push_str(&format!(", pause after {}ms", s.pause_after_ms)); }
            let wide = framework::to_wide(&display);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
    }
    ELEM_STYLES.with(|c| *c.borrow_mut() = styles);
}

/// Real port of C#'s `ElemList_SelectionChanged`: selecting a row in
/// "Configured elements" jumps the Element combo to match and loads that
/// element's saved controls, so Save/Reset/Delete act on the row the user
/// just clicked, not whatever the combo happened to be showing before.
fn do_elem_list_selection_changed(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), SS_ID_ELEM_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return; }
        let Some(element) = ELEM_STYLES.with(|c| c.borrow().get(sel as usize).map(|s| s.element.clone())) else { return };
        if let Some(index) = CURRENT_ELEM_NAMES.with(|c| c.borrow().iter().position(|n| *n == element)) {
            use windows::Win32::UI::WindowsAndMessaging::CB_SETCURSEL;
            if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_COMBO) {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(index)), Some(windows::Win32::Foundation::LPARAM(0)));
            }
        }
        load_elem_controls_for(hwnd, &element);
    }
}

/// The Speaker styles in the Element box, in order.
fn speaker_style_indices() -> Vec<usize> {
    CURRENT_ELEM_NAMES.with(|c| {
        c.borrow().iter().enumerate().filter(|(_, n)| n.to_lowercase().starts_with("speaker")).map(|(i, _)| i).collect()
    })
}

/// Next Speaker / Previous Speaker: the Element box moves to the next (or previous) Speaker style,
/// wrapping round, and its saved settings load. From any other element it goes to the first (or
/// last) Speaker. Focus goes to the Speaker voice box, ready to choose that speaker's voice.
fn do_elem_move_speaker(hwnd: HWND, forward: bool) {
    let speakers = speaker_style_indices();
    if speakers.is_empty() {
        crate::announce_for_screen_reader("There are no Speaker styles.".to_string());
        return;
    }
    let current = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        GetDlgItem(Some(hwnd), SS_ID_ELEM_COMBO).ok().map(|c| SendMessageW(c, CB_GETCURSEL, None, None).0).unwrap_or(-1)
    };
    let position = speakers.iter().position(|&i| i as isize == current);
    let target = match (position, forward) {
        (Some(p), true) => speakers[(p + 1) % speakers.len()],
        (Some(p), false) => speakers[(p + speakers.len() - 1) % speakers.len()],
        (None, true) => speakers.iter().copied().find(|&i| i as isize > current).unwrap_or(speakers[0]),
        (None, false) => speakers.iter().copied().rev().find(|&i| (i as isize) < current).unwrap_or(speakers[speakers.len() - 1]),
    };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_COMBO) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(target)), None);
        }
    }
    if let Some(name) = selected_elem_name(hwnd) {
        load_elem_controls_for(hwnd, &name);
        let voice = selected_elem_voice_label(hwnd);
        crate::announce_for_screen_reader(format!("{name}, {voice}"));
    }
    framework::focus_control(hwnd, SS_ID_ELEM_VOICE_COMBO);
}

/// The text of the Speaker voice box's selection.
fn selected_elem_voice_label(hwnd: HWND) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL, CB_GETLBTEXT};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_VOICE_COMBO) else { return String::new() };
        let sel = SendMessageW(combo, CB_GETCURSEL, None, None).0;
        if sel < 0 {
            return String::new();
        }
        let mut buf = [0u16; 256];
        let len = SendMessageW(combo, CB_GETLBTEXT, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0.max(0) as usize;
        String::from_utf16_lossy(&buf[..len.min(buf.len())])
    }
}

/// Test Voice in the Document Elements tab: says a sample in the voice, rate, pan and effects set here.
/// "(use profile default)" tests the voice chosen in the profile.
thread_local! {
    /// Whether the slider that last moved is on the Document Elements tab (else the Voice tab).
    static PREVIEW_ELEMENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Both "Hear changes as I make them" boxes, shown the same.
fn set_live_checks(hwnd: HWND, on: bool) {
    for id in [SS_ID_LIVE_CHECK, SS_ID_ELEM_LIVE_CHECK] {
        unsafe {
            if let Ok(c) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id) {
                framework::set_checked(c, on);
            }
        }
    }
}

fn live_preview_on(hwnd: HWND) -> bool {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_LIVE_CHECK).map(framework::is_checked).unwrap_or(false)
    }
}

/// A slider moved (`slider` is its window): the sample is spoken again, with the sliders as they now stand,
/// once they have been still for a moment, so the voice can be heard as the setting is moved.
fn schedule_preview(hwnd: HWND, slider: windows::Win32::Foundation::LPARAM) {
    let id = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgCtrlID(HWND(slider.0 as *mut _)) };
    let (voice, element) = (
        matches!(id, SS_ID_RATE_SLIDER | SS_ID_VOLUME_SLIDER | SS_ID_PAN_SLIDER),
        matches!(id, SS_ID_ELEM_RATE_SLIDER | SS_ID_ELEM_VOL_SLIDER | SS_ID_ELEM_PITCH_SLIDER | SS_ID_ELEM_PAN_SLIDER),
    );
    if !(voice || element) || !live_preview_on(hwnd) {
        return;
    }
    PREVIEW_ELEMENT.with(|c| c.set(element));
    // Each move starts the wait again.
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), PREVIEW_TIMER, PREVIEW_DELAY_MS, None);
    }
}

/// The Voice tab's sample, spoken with the rate, volume and pan on the sliders (not only as saved) and the
/// voice effects being chosen.
fn preview_voice_tab(hwnd: HWND) {
    preview_voice_tab_with(hwnd, CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow()));
}

/// `preview_voice_tab` with the `effects` being chosen in the Voice Effects dialog.
fn preview_voice_tab_with(hwnd: HWND, effects: scanmaster_core::audio_effects::VoiceEffectSettings) {
    let selected = get_selected_voice_id(hwnd);
    let engine = get_selected_engine(hwnd);
    match selected {
        Some(id) => {
            let values = crate::speech_manager::PreviewValues {
                rate: Some(slider_get(hwnd, SS_ID_RATE_SLIDER)),
                volume: Some(slider_get(hwnd, SS_ID_VOLUME_SLIDER)),
                pan: Some(pan_of_position(slider_get(hwnd, SS_ID_PAN_SLIDER))),
                ..Default::default()
            };
            crate::speech_manager::test_voice_with(engine.as_deref().unwrap_or("sapi5"), &id, SAMPLE_TEXT, effects, values);
        }
        None => {
            let _ = crate::speak_text_via_main(SAMPLE_TEXT);
        }
    }
}

fn do_elem_test(hwnd: HWND) {
    do_elem_test_with(hwnd, CURRENT_ELEM_EFFECTS.with(|c| *c.borrow()));
}

/// `do_elem_test` with the `effects` being chosen in the Voice Effects dialog.
fn do_elem_test_with(hwnd: HWND, effects: scanmaster_core::audio_effects::VoiceEffectSettings) {
    let element = selected_elem_name(hwnd).unwrap_or_default();
    let (engine, voice) = {
        let id = selected_elem_voice_id(hwnd);
        if id.is_empty() {
            (get_selected_engine(hwnd), get_selected_voice_id(hwnd))
        } else {
            let engine = VOICE_IDS.with(|c| c.borrow().iter().find(|(_, v)| *v == id).map(|(e, _)| e.clone()));
            (engine, Some(id))
        }
    };
    let rate = slider_get(hwnd, SS_ID_ELEM_RATE_SLIDER);
    let pan = pan_of_position(slider_get(hwnd, SS_ID_ELEM_PAN_SLIDER));
    let text = if element.is_empty() { "This is a test of the selected voice.".to_string() } else { format!("{element}. This is a test of this voice.") };
    let values = crate::speech_manager::PreviewValues {
        style_rate: Some(rate).filter(|&r| r != 0),
        style_volume: crate::speech_manager::style_volume(slider_get(hwnd, SS_ID_ELEM_VOL_SLIDER)),
        pitch: slider_get(hwnd, SS_ID_ELEM_PITCH_SLIDER),
        style_pan: pan,
        ..Default::default()
    };
    match voice {
        Some(id) => crate::speech_manager::test_voice_with(engine.as_deref().unwrap_or("sapi5"), &id, &text, effects, values),
        None => {
            let _ = crate::speak_text_via_main(&text);
        }
    }
}

fn selected_elem_name(hwnd: HWND) -> Option<String> {
    let sel = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let combo = GetDlgItem(Some(hwnd), SS_ID_ELEM_COMBO).ok()?;
        SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0
    };
    if sel < 0 { return None; }
    CURRENT_ELEM_NAMES.with(|c| c.borrow().get(sel as usize).cloned())
}

fn set_elem_voice_combo_selection(hwnd: HWND, voice_id: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCOUNT, CB_GETLBTEXT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_VOICE_COMBO) else { return };
        if voice_id.is_empty() {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            return;
        }
        let count = SendMessageW(combo, CB_GETCOUNT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        for i in 0..count {
            let mut buf = [0u16; 256];
            let len = SendMessageW(combo, CB_GETLBTEXT, Some(windows::Win32::Foundation::WPARAM(i as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
            let item = String::from_utf16_lossy(&buf[..len]);
            if crate::language_packs::code_from_combo_label(&item) == voice_id {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(i as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
                return;
            }
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

fn selected_elem_voice_id(hwnd: HWND) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL, CB_GETLBTEXT};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_ELEM_VOICE_COMBO) else { return String::new() };
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel <= 0 { return String::new(); } // index 0 = "(use profile default)"
        let mut buf = [0u16; 256];
        let len = SendMessageW(combo, CB_GETLBTEXT, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        crate::language_packs::code_from_combo_label(&String::from_utf16_lossy(&buf[..len]))
    }
}

/// A pan slider runs from -10 (left) to +10 (right), a step every 10%.
fn set_pan_range(slider: HWND) {
    use windows::Win32::UI::Controls::{TBM_SETRANGEMAX, TBM_SETRANGEMIN};
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
    unsafe {
        let _ = SendMessageW(slider, TBM_SETRANGEMIN, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(-100)));
        let _ = SendMessageW(slider, TBM_SETRANGEMAX, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(100)));
    }
}

/// Puts a pan on its slider and says it in the label beside it.
fn pan_slider_set(hwnd: HWND, slider_id: i32, label_id: i32, pan: f32) {
    use windows::Win32::UI::Controls::TBM_SETPOS;
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, SetWindowTextW};
    let position = position_of_pan(pan);
    unsafe {
        if let Ok(slider) = GetDlgItem(Some(hwnd), slider_id) {
            let _ = SendMessageW(slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(position as isize)));
        }
        if let Ok(label) = GetDlgItem(Some(hwnd), label_id) {
            let wide = framework::to_wide(&pan_text(position));
            let _ = SetWindowTextW(label, PCWSTR(wide.as_ptr()));
        }
    }
}

/// The labels beside the sliders follow the sliders as they are moved.
fn refresh_slider_labels(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
    let pairs: [(i32, i32, bool); 7] = [
        (SS_ID_RATE_SLIDER, SS_ID_RATE_LABEL, false),
        (SS_ID_VOLUME_SLIDER, SS_ID_VOLUME_LABEL, false),
        (SS_ID_PAN_SLIDER, SS_ID_PAN_LABEL, true),
        (SS_ID_ELEM_RATE_SLIDER, SS_ID_ELEM_RATE_LABEL, false),
        (SS_ID_ELEM_VOL_SLIDER, SS_ID_ELEM_VOL_LABEL, false),
        (SS_ID_ELEM_PITCH_SLIDER, SS_ID_ELEM_PITCH_LABEL, false),
        (SS_ID_ELEM_PAN_SLIDER, SS_ID_ELEM_PAN_LABEL, true),
    ];
    for (slider, label, is_pan) in pairs {
        let value = slider_get(hwnd, slider);
        let text = if is_pan { pan_text(value) } else { value.to_string() };
        unsafe {
            if let Ok(l) = GetDlgItem(Some(hwnd), label) {
                let wide = framework::to_wide(&text);
                let _ = SetWindowTextW(l, PCWSTR(wide.as_ptr()));
            }
        }
    }
}

fn slider_set(hwnd: HWND, id: i32, value: i32, label_id: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, SetWindowTextW};
        use windows::Win32::UI::Controls::TBM_SETPOS;
        if let Ok(slider) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(value as isize)));
        }
        if let Ok(label) = GetDlgItem(Some(hwnd), label_id) {
            let wide = framework::to_wide(&value.to_string());
            let _ = SetWindowTextW(label, PCWSTR(wide.as_ptr()));
        }
    }
}

fn slider_get(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        let Ok(slider) = GetDlgItem(Some(hwnd), id) else { return 0 };
        SendMessageW(slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32
    }
}

fn reset_elem_controls(hwnd: HWND) {
    set_elem_voice_combo_selection(hwnd, "");
    slider_set(hwnd, SS_ID_ELEM_RATE_SLIDER, 0, SS_ID_ELEM_RATE_LABEL);
    slider_set(hwnd, SS_ID_ELEM_VOL_SLIDER, 100, SS_ID_ELEM_VOL_LABEL);
    slider_set(hwnd, SS_ID_ELEM_PITCH_SLIDER, 0, SS_ID_ELEM_PITCH_LABEL);
    pan_slider_set(hwnd, SS_ID_ELEM_PAN_SLIDER, SS_ID_ELEM_PAN_LABEL, 0.0);
    set_control_text(hwnd, SS_ID_ELEM_PAUSE_BEFORE, "0");
    set_control_text(hwnd, SS_ID_ELEM_PAUSE_AFTER, "0");
    CURRENT_ELEM_EFFECTS.with(|c| *c.borrow_mut() = Default::default());
}

fn load_elem_controls_for(hwnd: HWND, element: &str) {
    let Some(profile_id) = CURRENT_PROFILE_ID.with(std::cell::Cell::get) else {
        reset_elem_controls(hwnd);
        return;
    };
    let Some(db) = crate::preferences_db_for_dialogs() else { reset_elem_controls(hwnd); return };
    match db.get_element_speech_style(profile_id, element) {
        Ok(Some(s)) => {
            set_elem_voice_combo_selection(hwnd, &s.voice_id);
            slider_set(hwnd, SS_ID_ELEM_RATE_SLIDER, s.rate, SS_ID_ELEM_RATE_LABEL);
            slider_set(hwnd, SS_ID_ELEM_VOL_SLIDER, s.volume, SS_ID_ELEM_VOL_LABEL);
            slider_set(hwnd, SS_ID_ELEM_PITCH_SLIDER, s.pitch, SS_ID_ELEM_PITCH_LABEL);
            pan_slider_set(hwnd, SS_ID_ELEM_PAN_SLIDER, SS_ID_ELEM_PAN_LABEL, s.pan);
            set_control_text(hwnd, SS_ID_ELEM_PAUSE_BEFORE, &s.pause_before_ms.to_string());
            set_control_text(hwnd, SS_ID_ELEM_PAUSE_AFTER, &s.pause_after_ms.to_string());
            CURRENT_ELEM_EFFECTS.with(|c| *c.borrow_mut() = s.effects);
        }
        _ => reset_elem_controls(hwnd),
    }
}

fn do_elem_save(hwnd: HWND) {
    let profile_id = match CURRENT_PROFILE_ID.with(std::cell::Cell::get) {
        Some(id) => id,
        None => {
            // Real port of C#'s "auto-save profile first" - Document
            // Elements can't attach to a profile that doesn't exist yet.
            save_current_profile(hwnd);
            match CURRENT_PROFILE_ID.with(std::cell::Cell::get) {
                Some(id) => id,
                None => return,
            }
        }
    };
    let Some(element) = selected_elem_name(hwnd) else { return };
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let voice_id = selected_elem_voice_id(hwnd);
    let rate = slider_get(hwnd, SS_ID_ELEM_RATE_SLIDER);
    let volume = slider_get(hwnd, SS_ID_ELEM_VOL_SLIDER);
    let pitch = slider_get(hwnd, SS_ID_ELEM_PITCH_SLIDER);
    let pause_before = get_text(hwnd, SS_ID_ELEM_PAUSE_BEFORE).trim().parse::<i32>().unwrap_or(0).max(0);
    let pause_after = get_text(hwnd, SS_ID_ELEM_PAUSE_AFTER).trim().parse::<i32>().unwrap_or(0).max(0);
    let effects = CURRENT_ELEM_EFFECTS.with(|c| *c.borrow());
    let pan = pan_of_position(slider_get(hwnd, SS_ID_ELEM_PAN_SLIDER));
    if let Err(e) = db.upsert_element_speech_style(profile_id, &element, &voice_id, rate, volume, pitch, pan, &effects, pause_before, pause_after) {
        message_box_ok(hwnd, &e, "Save Element Style");
        return;
    }
    refresh_elem_list(hwnd);
}

fn do_elem_delete(hwnd: HWND) {
    let Some(profile_id) = CURRENT_PROFILE_ID.with(std::cell::Cell::get) else { return };
    let Some(element) = selected_elem_name(hwnd) else { return };
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    if !confirm_yes_no(owner, &format!("Delete element style for \"{element}\"?"), "Delete Element Style") {
        return;
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.delete_element_speech_style(profile_id, &element);
    }
    reset_elem_controls(hwnd);
    refresh_elem_list(hwnd);
}

// ── Speech profiles ───────────────────────────────────────────────────
// Real port of C#'s profile row (`LoadProfiles`/`ApplyProfile`/
// `SaveCurrentProfile`/`PersistActiveProfileFromUi`/`DeleteProfile_Click`)
// - entirely absent from this Rust port until now.

fn load_profiles(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL, CB_SETITEMDATA};
        let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_PROFILE_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        let Some(db) = crate::preferences_db_for_dialogs() else { return };
        let Ok(profiles) = db.get_speech_profiles() else { return };
        for p in &profiles {
            let wide = framework::to_wide(&p.name);
            let idx = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize))).0;
            let _ = SendMessageW(combo, CB_SETITEMDATA, Some(windows::Win32::Foundation::WPARAM(idx as usize)), Some(windows::Win32::Foundation::LPARAM(p.id as isize)));
        }
        if let Ok(Some(active)) = db.get_active_speech_profile() {
            if let Some(pos) = profiles.iter().position(|p| p.id == active.id) {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(pos)), Some(windows::Win32::Foundation::LPARAM(0)));
            }
            set_control_text(hwnd, SS_ID_PROFILE_NAME_BOX, &active.name);
            apply_profile(hwnd, &active);
        }
    }
}

/// Real port of C#'s `ApplyProfile`: loads a saved profile's voice/rate/
/// volume into the dialog's own controls AND applies them to the live
/// speaking voice immediately (`crate::apply_speech_voice_rate_volume`),
/// matching `ApplyProfile`'s own "not just persisted for later" behavior.
fn apply_profile(hwnd: HWND, p: &crate::preferences_db::SpeechProfile) {
    CURRENT_PROFILE_ID.with(|c| c.set(Some(p.id)));
    CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow_mut() = p.effects);
    slider_set(hwnd, SS_ID_RATE_SLIDER, p.rate.clamp(-50, 50), SS_ID_RATE_LABEL);
    slider_set(hwnd, SS_ID_VOLUME_SLIDER, p.volume.clamp(0, 100), SS_ID_VOLUME_LABEL);
    pan_slider_set(hwnd, SS_ID_PAN_SLIDER, SS_ID_PAN_LABEL, p.pan);
    if let Ok(combo) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_OUTPUT_COMBO) } {
        super::output_device::fill(combo, p.output_device_id.as_deref());
    }
    if p.is_active {
        crate::apply_speech_output_device(p.output_device_id.as_deref());
    }
    if !p.voice.is_empty() {
        select_voice_in_tree(hwnd, &p.engine, &p.voice);
        set_control_text(hwnd, SS_ID_SELECTED_LABEL, &p.voice);
    }
    crate::apply_speech_voice_rate_volume(if p.voice.is_empty() { None } else { Some(&p.voice) }, p.rate, p.volume);
    refresh_elem_list(hwnd);
    if let Some(element) = selected_elem_name(hwnd) {
        load_elem_controls_for(hwnd, &element);
    }
}

/// Selects a voice in the tree by its engine + real voice ID - real port
/// of C#'s `SelectVoiceInTree`, matched against `VOICE_IDS` rather than
/// walking tree text (that TreeView holds names, not IDs - see
/// `populate_voices`). Matches on `(engine, id)` together, not just `id`
/// - now that the tree can hold more than one engine's voices (Kokoro
/// alongside SAPI5), matching on `id` alone risked a false match if a
/// Kokoro voice ID ever happened to collide with a SAPI5 token string.
///
/// Walks EVERY root node's children, not just the first - a real bug that
/// would have appeared the moment a second engine root existed: the
/// previous version only ever looked at `TVGN_ROOT`'s own children,
/// silently never finding a match under a later sibling root (Kokoro,
/// added after SAPI5) at all.
fn select_voice_in_tree(hwnd: HWND, engine: &str, voice_id: &str) {
    let Some(index) = VOICE_IDS.with(|c| c.borrow().iter().position(|(e, id)| e == engine && id == voice_id)) else { return };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{
            TVM_GETNEXTITEM, TVM_GETITEMW, TVM_SELECTITEM, TVGN_CARET, TVGN_CHILD, TVGN_NEXT, TVGN_ROOT,
            TVITEMW, TVIF_PARAM, TVIF_HANDLE,
        };
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return };
        // Real bug fixed here, found alongside the Kokoro English-branch
        // restructure: this only ever walked ROOT -> its DIRECT children
        // (a flat 2-level tree, all this needed to be while every engine's
        // voices sat straight under its own root). Kokoro's voices now
        // sit a level deeper (`Kokoro -> English -> af_heart`), so a
        // direct-children-only walk would silently never find them again.
        // Rewritten as a real depth-first walk over EVERY descendant of
        // every root, not just immediate children - works for any nesting
        // depth, including if a real second language branch is ever added
        // (see `populate_voices`'s own doc comment for why there's only
        // one for now).
        let mut root = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_ROOT as usize)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        while root != 0 {
            let mut stack = vec![root];
            while let Some(node) = stack.pop() {
                let mut item = TVITEMW::default();
                item.mask = TVIF_PARAM | TVIF_HANDLE;
                item.hItem = windows::Win32::UI::Controls::HTREEITEM(node as isize);
                let _ = SendMessageW(tree, TVM_GETITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
                if item.lParam.0 as usize == index {
                    let _ = SendMessageW(tree, TVM_SELECTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CARET as usize)), Some(windows::Win32::Foundation::LPARAM(node)));
                    return;
                }
                let mut child = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CHILD as usize)), Some(windows::Win32::Foundation::LPARAM(node))).0;
                while child != 0 {
                    stack.push(child);
                    child = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_NEXT as usize)), Some(windows::Win32::Foundation::LPARAM(child))).0;
                }
            }
            root = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_NEXT as usize)), Some(windows::Win32::Foundation::LPARAM(root))).0;
        }
    }
}

fn selected_profile_id(hwnd: HWND) -> Option<i64> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL, CB_GETITEMDATA};
        let combo = GetDlgItem(Some(hwnd), SS_ID_PROFILE_COMBO).ok()?;
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return None; }
        let data = SendMessageW(combo, CB_GETITEMDATA, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        Some(data as i64)
    }
}

fn do_profile_selection_changed(hwnd: HWND) {
    let Some(id) = selected_profile_id(hwnd) else { return };
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let Ok(profiles) = db.get_speech_profiles() else { return };
    let Some(p) = profiles.into_iter().find(|p| p.id == id) else { return };
    set_control_text(hwnd, SS_ID_PROFILE_NAME_BOX, &p.name);
    apply_profile(hwnd, &p);
}

/// Real bug fixed here (part of the same audit as `populate_voices`'s
/// Kokoro fix): this always hardcoded `"sapi5"` regardless of which row
/// was actually selected - harmless while the tree only ever held SAPI5
/// voices, but meant picking a Kokoro voice would still silently save
/// the profile as engine `"sapi5"`, so it would never actually be used.
/// Now resolves the real engine from the selected row via
/// `get_selected_engine`, falling back to `"sapi5"` only when nothing is
/// selected (matches the pre-existing default speech engine).
fn current_profile_voice_engine(hwnd: HWND) -> (String, String) {
    let voice_id = get_selected_voice_id(hwnd).unwrap_or_default();
    let engine = get_selected_engine(hwnd).unwrap_or_else(|| "sapi5".to_string());
    (voice_id, engine)
}

/// Real gap closed, user-reported: neither the C# original nor this
/// port's first pass had an explicit "New Profile" - the only way to
/// create one was to retype the name box over whatever profile happened
/// to be loaded, which left the new profile carrying that OLD profile's
/// voice/rate/volume as a silent starting point rather than real
/// defaults. This clears the form to genuine defaults (no voice
/// selection, rate 0, volume 100, no Document Elements) and clears
/// `CURRENT_PROFILE_ID`, so typing a name and clicking Save Profile
/// creates a real fresh profile, not an unlabeled copy.
/// Opens the Voice Effects editor seeded with `CURRENT_PROFILE_EFFECTS`;
/// on OK, the edited settings replace it (not yet persisted - Save/Rename
/// Profile is what actually persists it).
fn do_edit_profile_effects(hwnd: HWND) {
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    let current = CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow());
    let edited = super::voice_effects::show_voice_effects_dialog(owner, &current, std::rc::Rc::new(move |e| preview_voice_tab_with(hwnd, e)));
    framework::focus_control(hwnd, SS_ID_PROFILE_EFFECTS_BTN);
    if let Some(edited) = edited {
        CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow_mut() = edited);
        // Effects belong to a speech profile; with none selected they used
        // to be dropped without a word. Make one.
        if selected_profile_id(hwnd).is_none() {
            if get_text(hwnd, SS_ID_PROFILE_NAME_BOX).trim().is_empty() {
                set_control_text(hwnd, SS_ID_PROFILE_NAME_BOX, "Default");
            }
            save_current_profile(hwnd);
        }
    }
}

/// Same as `do_edit_profile_effects`, for the currently selected Document
/// Elements row.
fn do_edit_elem_effects(hwnd: HWND) {
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    let current = CURRENT_ELEM_EFFECTS.with(|c| *c.borrow());
    let edited = super::voice_effects::show_voice_effects_dialog(owner, &current, std::rc::Rc::new(move |e| do_elem_test_with(hwnd, e)));
    framework::focus_control(hwnd, SS_ID_ELEM_EFFECTS_BTN);
    if let Some(edited) = edited {
        CURRENT_ELEM_EFFECTS.with(|c| *c.borrow_mut() = edited);
    }
}

fn do_new_profile(hwnd: HWND) {
    CURRENT_PROFILE_ID.with(|c| c.set(None));
    CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow_mut() = Default::default());
    set_control_text(hwnd, SS_ID_PROFILE_NAME_BOX, "");
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        use windows::Win32::UI::Controls::{TVM_SELECTITEM, TVGN_CARET};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_PROFILE_COMBO) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(usize::MAX)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
        if let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) {
            let _ = SendMessageW(tree, TVM_SELECTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CARET as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
    set_control_text(hwnd, SS_ID_SELECTED_LABEL, "No voice selected");
    slider_set(hwnd, SS_ID_RATE_SLIDER, 0, SS_ID_RATE_LABEL);
    slider_set(hwnd, SS_ID_VOLUME_SLIDER, 100, SS_ID_VOLUME_LABEL);
    pan_slider_set(hwnd, SS_ID_PAN_SLIDER, SS_ID_PAN_LABEL, 0.0);
    reset_elem_controls(hwnd);
    refresh_elem_list(hwnd);
    framework::focus_first_control(hwnd);
}

/// Real gap closed, user-reported: real in-place rename of the SELECTED
/// profile (via `PreferencesDb::rename_speech_profile`, a genuine
/// `UPDATE ... SET name` against its own `id`) - distinct from Save
/// Profile, which upserts BY NAME and would silently create an orphan
/// second row instead of renaming the original (see that method's own
/// doc comment for why C# has this same limitation and this Rust port
/// doesn't have to).
fn do_rename_profile(hwnd: HWND) {
    let Some(id) = selected_profile_id(hwnd) else {
        message_box_ok(hwnd, "Select a profile to rename first.", "Rename Profile");
        return;
    };
    let new_name = get_text(hwnd, SS_ID_PROFILE_NAME_BOX);
    let new_name = new_name.trim();
    if new_name.is_empty() {
        message_box_ok(hwnd, "Enter a profile name.", "Rename Profile");
        return;
    }
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    if let Err(e) = db.rename_speech_profile(id, new_name) {
        message_box_ok(hwnd, &e, "Rename Profile");
        return;
    }
    CURRENT_PROFILE_ID.with(|c| c.set(Some(id)));
    load_profiles(hwnd);
}

fn save_current_profile(hwnd: HWND) {
    let name = get_text(hwnd, SS_ID_PROFILE_NAME_BOX);
    let name = name.trim();
    if name.is_empty() {
        message_box_ok(hwnd, "Enter a profile name.", "Save Profile");
        return;
    }
    let (voice, engine) = current_profile_voice_engine(hwnd);
    let profile = crate::preferences_db::SpeechProfile {
        id: 0,
        name: name.to_string(),
        engine,
        voice,
        rate: slider_get(hwnd, SS_ID_RATE_SLIDER),
        volume: slider_get(hwnd, SS_ID_VOLUME_SLIDER),
        is_active: true,
        output_device_id: selected_output_device(hwnd),
        pan: saved_pan(hwnd),
        effects: CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow()),
    };
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    if let Err(e) = db.upsert_speech_profile(&profile) {
        message_box_ok(hwnd, &e, "Save Profile");
        return;
    }
    sync_legacy_prefs_to_profile(&db, &profile);
    if let Ok(profiles) = db.get_speech_profiles() {
        if let Some(saved) = profiles.iter().find(|p| p.name == name) {
            CURRENT_PROFILE_ID.with(|c| c.set(Some(saved.id)));
        }
    }
    load_profiles(hwnd);
}

/// Real port of C#'s `SyncLegacyPrefsToActiveProfile` - keeps the plain
/// `prefs.*` keys (still read by `ensure_sapi_voice` at startup, etc.) in
/// step with the profile table, and applies immediately to the live voice.
fn sync_legacy_prefs_to_profile(db: &crate::preferences_db::PreferencesDb, p: &crate::preferences_db::SpeechProfile) {
    let _ = db.set_setting("prefs.speech_engine", &p.engine);
    if !p.voice.is_empty() {
        let _ = db.set_setting("prefs.speech_voice", &p.voice);
    }
    let _ = db.set_setting_int("prefs.speech_sapi_rate", p.rate);
    let _ = db.set_setting_int("prefs.speech_volume", p.volume);
    crate::apply_speech_voice_rate_volume(if p.voice.is_empty() { None } else { Some(&p.voice) }, p.rate, p.volume);
}

fn selected_output_device(hwnd: HWND) -> Option<String> {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), SS_ID_OUTPUT_COMBO) }.ok().and_then(super::output_device::selected)
}

/// The pan of the profile being edited, from its slider.
fn saved_pan(hwnd: HWND) -> f32 {
    pan_of_position(slider_get(hwnd, SS_ID_PAN_SLIDER))
}

fn persist_active_profile_from_ui(hwnd: HWND) {
    let Some(id) = selected_profile_id(hwnd) else { return };
    let name = get_text(hwnd, SS_ID_PROFILE_NAME_BOX);
    if name.trim().is_empty() { return; }
    let (voice, engine) = current_profile_voice_engine(hwnd);
    let updated = crate::preferences_db::SpeechProfile {
        id,
        name: name.trim().to_string(),
        engine,
        voice,
        rate: slider_get(hwnd, SS_ID_RATE_SLIDER),
        volume: slider_get(hwnd, SS_ID_VOLUME_SLIDER),
        is_active: true,
        output_device_id: selected_output_device(hwnd),
        pan: saved_pan(hwnd),
        effects: CURRENT_PROFILE_EFFECTS.with(|c| *c.borrow()),
    };
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let _ = db.upsert_speech_profile(&updated);
    sync_legacy_prefs_to_profile(&db, &updated);
    crate::apply_speech_output_device(updated.output_device_id.as_deref());
    CURRENT_PROFILE_ID.with(|c| c.set(Some(id)));
}

fn do_delete_profile(hwnd: HWND) {
    let Some(id) = selected_profile_id(hwnd) else { return };
    let name = get_text(hwnd, SS_ID_PROFILE_NAME_BOX);
    if name.trim().eq_ignore_ascii_case("Default") {
        message_box_ok(hwnd, "The Default profile cannot be deleted.", "Delete Profile");
        return;
    }
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    if !confirm_yes_no(owner, &format!("Delete profile \"{}\"?", name.trim()), "Delete Profile") {
        return;
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.delete_speech_profile(id);
    }
    CURRENT_PROFILE_ID.with(|c| c.set(None));
    load_profiles(hwnd);
}

/// Index -> C# `SpeechChunkGranularity` tag value, matching the XAML
/// `ComboBoxItem.Tag`s exactly (`SpeechSettingsDialog.xaml`'s
/// `ChunkGranCombo`) - NOT a simple index+1 mapping (Sentence is first in
/// display order but tag 4).
const CHUNK_GRANULARITY_TAGS: [i32; 7] = [4, 1, 2, 3, 5, 6, 7];

fn populate_chunk_combo(combo: HWND) {
    let items = ["Sentence (default)", "Character", "Word", "Line", "Paragraph", "Page", "Section"];
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        for item in &items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

/// Real gap closed alongside the profile/element work (found while wiring
/// the OK handler): the chunk-granularity combo was populated but never
/// actually saved OR restored - always silently reset to "Sentence" on
/// every dialog open regardless of what was picked last time.
fn selected_chunk_granularity(hwnd: HWND) -> Option<i32> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let combo = GetDlgItem(Some(hwnd), SS_ID_CHUNK_COMBO).ok()?;
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        CHUNK_GRANULARITY_TAGS.get(sel as usize).copied()
    }
}

fn select_chunk_granularity(hwnd: HWND, tag: i32) {
    let Some(index) = CHUNK_GRANULARITY_TAGS.iter().position(|&t| t == tag) else { return };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_CHUNK_COMBO) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(index)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
}

fn load_settings(hwnd: HWND) {
    // Load saved rate/volume from preferences
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let rate = db.get_setting_int("prefs.speech_sapi_rate", 0);
        let volume = db.get_setting_int("prefs.speech_volume", 100);
        // Set slider positions
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            use windows::Win32::UI::Controls::TBM_SETPOS;
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let _ = SendMessageW(rate_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(rate as isize)));
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let _ = SendMessageW(vol_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(volume as isize)));
            }
            // Set labels
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_RATE_LABEL) {
                let wide = framework::to_wide(&rate.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_LABEL) {
                let wide = framework::to_wide(&volume.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
        }
        // Older builds' Preferences saved the name instead of the tag.
        let granularity = match db.get_setting("prefs.speech_chunk_granularity").unwrap_or_default().trim().to_lowercase().as_str() {
            "character" => 1, "word" => 2, "line" => 3, "paragraph" => 5, "page" => 6, "section" => 7,
            other => other.parse().unwrap_or(4),
        };
        select_chunk_granularity(hwnd, granularity);
    }
}

unsafe extern "system" fn speech_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        0x0114 /* WM_HSCROLL: a slider moved */ => {
            refresh_slider_labels(hwnd);
            schedule_preview(hwnd, lparam);
            windows::Win32::Foundation::LRESULT(0)
        }
        0x0113 /* WM_TIMER */ if wparam.0 == PREVIEW_TIMER => {
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), PREVIEW_TIMER) };
            if PREVIEW_ELEMENT.with(std::cell::Cell::get) {
                do_elem_test(hwnd);
            } else {
                preview_voice_tab(hwnd);
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                SS_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SS_ID_OK_BTN => {
                    // Real port of C#'s `Ok_Click`: persist+apply the
                    // active profile FIRST (voice/rate/volume), then the
                    // plain rate/volume prefs mirror - matches C#'s own
                    // ordering ("Switch engine BEFORE setting voice").
                    persist_active_profile_from_ui(hwnd);
                    save_settings(hwnd);
                    if let Some(granularity) = selected_chunk_granularity(hwnd) {
                        if let Some(db) = crate::preferences_db_for_dialogs() {
                            let _ = db.set_setting_int("prefs.speech_chunk_granularity", granularity);
                        }
                    }
                    framework::hide_dialog(hwnd);
                }
                SS_ID_SCOPE_COMBO if code == 1 /* CBN_SELCHANGE */ => populate_pron_list(hwnd),
                SS_ID_PRON_ADD_BTN => do_pron_add(hwnd),
                SS_ID_PRON_EDIT_BTN => do_pron_edit(hwnd),
                SS_ID_PRON_DELETE_BTN => do_pron_delete(hwnd),
                SS_ID_PROFILE_COMBO if code == 1 /* CBN_SELCHANGE */ => do_profile_selection_changed(hwnd),
                SS_ID_PROFILE_NEW_BTN => do_new_profile(hwnd),
                SS_ID_PROFILE_RENAME_BTN => do_rename_profile(hwnd),
                SS_ID_PROFILE_SAVE_BTN => save_current_profile(hwnd),
                SS_ID_PROFILE_DELETE_BTN => do_delete_profile(hwnd),
                SS_ID_PROFILE_EFFECTS_BTN => do_edit_profile_effects(hwnd),
                SS_ID_ELEM_EFFECTS_BTN => do_edit_elem_effects(hwnd),
                SS_ID_ELEM_COMBO if code == 1 => {
                    if let Some(elem) = selected_elem_name(hwnd) { load_elem_controls_for(hwnd, &elem); }
                }
                SS_ID_ELEM_TEST_BTN => do_elem_test(hwnd),
                SS_ID_ELEM_NEXT_SPEAKER_BTN => do_elem_move_speaker(hwnd, true),
                SS_ID_ELEM_PREV_SPEAKER_BTN => do_elem_move_speaker(hwnd, false),
                SS_ID_ELEM_SAVE_BTN => do_elem_save(hwnd),
                SS_ID_ELEM_RESET_BTN => reset_elem_controls(hwnd),
                SS_ID_ELEM_DELETE_BTN => do_elem_delete(hwnd),
                SS_ID_ELEM_LIST if code == 1 /* LBN_SELCHANGE */ => do_elem_list_selection_changed(hwnd),
                SS_ID_LIVE_CHECK | SS_ID_ELEM_LIVE_CHECK => {
                    // The two boxes are one setting.
                    let on = framework::is_checked(unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).unwrap_or_default() });
                    set_live_checks(hwnd, on);
                    if let Some(db) = crate::preferences_db_for_dialogs() {
                        let _ = db.set_setting_bool("prefs.speech_live_preview", on);
                    }
                }
                SS_ID_LANGUAGE_VOICES_CHECK => {
                    let on = framework::is_checked(unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).unwrap_or_default() });
                    if let Some(db) = crate::preferences_db_for_dialogs() {
                        let _ = db.set_setting_bool("prefs.speech_language_voices", on);
                    }
                }
                SS_ID_LEVEL_CHECK => {
                    let on = framework::is_checked(unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).unwrap_or_default() });
                    if let Some(db) = crate::preferences_db_for_dialogs() {
                        let _ = db.set_setting_bool("prefs.speech_level_loudness", on);
                    }
                }
                SS_ID_TEST_BTN => preview_voice_tab(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_NOTIFY => {
            // TVN_SELCHANGEDW fires when the user selects a voice in the tree
            //
            // Real bug fixed here, found live while verifying the Kokoro
            // fix (a real click AND real arrow-key selection both moved
            // the tree's own highlight correctly, but the "Selected: ..."
            // label never updated, screenshotted and confirmed): this
            // compared `hdr.code` against `0xFFFFFE02u32`, a WRONG value
            // for `TVN_SELCHANGEDW`. The real constant (confirmed against
            // the `windows` crate's own generated binding, the same one
            // `main.rs` already imports and uses correctly for the Help
            // outline tree) is `0xFFFFFE3Du32` (4294966845) - `0xFFFFFE02`
            // doesn't correspond to any real tree-view notification at
            // all. This condition could never match, so this entire
            // handler - the live "apply the newly selected voice
            // immediately, not just after Save Profile" behavior this
            // function's own doc comment describes - had never actually
            // fired. `current_profile_voice_engine`'s own direct tree read
            // (used by Save Profile) doesn't depend on this notification,
            // so profiles still saved correctly; only the immediate-apply-
            // on-selection path was silently dead.
            let nmhdr = lparam.0 as *const windows::Win32::UI::Controls::NMHDR;
            if !nmhdr.is_null() {
                let hdr = &*nmhdr;
                if hdr.code == windows::Win32::UI::Controls::TVN_SELCHANGEDW {
                    let nmtv = lparam.0 as *const windows::Win32::UI::Controls::NMTREEVIEWW;
                    if !nmtv.is_null() {
                        let tv = &*nmtv;
                        let item = &tv.itemNew;
                        // Real bug fixed here (user-reported: selecting
                        // "Microsoft Andrew" kept speaking as "Microsoft
                        // David") - `lParam` (the `VOICE_IDS` index
                        // `populate_voices` assigned this row) is always
                        // populated by Windows for `TVN_SELCHANGEDW`,
                        // unlike `pszText` (still used below, display-only,
                        // for the label a screen reader/sighted user sees -
                        // never for anything `set_voice_by_id` consumes).
                        if let Some(id) = voice_id_for_lparam(item.lParam) {
                            // Real bug fixed here, found alongside the
                            // Kokoro-listing fix (see `populate_voices`'s
                            // own doc comment): this always wrote
                            // `prefs.speech_voice` on every tree selection
                            // but never touched `prefs.speech_engine` -
                            // harmless while every row was a SAPI5 voice
                            // (the engine never needed to change), but
                            // meant clicking a Kokoro voice here would
                            // persist `prefs.speech_voice = "am_adam"`
                            // while leaving `prefs.speech_engine` as
                            // whatever it already was (typically "sapi5"
                            // by default) - so the very next Read All
                            // would still dispatch to SAPI5, silently
                            // ignoring the Kokoro selection entirely.
                            if let Some(engine) = engine_for_lparam(item.lParam) {
                                if let Some(db) = crate::preferences_db_for_dialogs() {
                                    let _ = db.set_setting("prefs.speech_engine", &engine);
                                    // Persist the REAL token ID, not display text.
                                    let _ = db.set_setting("prefs.speech_voice", &id);
                                }
                                // A neural voice starts loading now, so the
                                // first reading doesn't wait for its model.
                                crate::speech_manager::preload_neural_voice(&engine, &id);
                            }
                            // Apply immediately to the live speaking voice
                            // (if one already exists) so the change takes
                            // effect for the very next Read All/Read From
                            // Cursor, not just after restarting the app.
                            // Harmless no-op for a non-SAPI5 (e.g. Kokoro)
                            // id - `set_voice_by_id` fails to match and
                            // does nothing, since neural engines have no
                            // "live voice object" to update; they read
                            // `prefs.speech_voice` fresh at synthesis time
                            // instead (see `speech_manager::speak_async_neural`).
                            crate::apply_saved_speech_voice_to_live_instance(&id);
                        }
                        if !item.pszText.is_null() && item.mask.0 & 0x0001 != 0 /* TVIF_TEXT */ {
                            let mut len = 0usize;
                            let ptr = item.pszText.as_ptr();
                            while *ptr.add(len) != 0 { len += 1; }
                            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                            let label = format!("Selected: {text}");
                            set_control_text(hwnd, SS_ID_SELECTED_LABEL, &label);
                        }
                    }
                } else if hdr.code as i32 == -551 /* TCN_SELCHANGE */ && hdr.idFrom == SS_ID_TAB_CTRL as usize {
                    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
                    use windows::Win32::UI::Controls::TCM_GETCURSEL;
                    if let Ok(tab) = GetDlgItem(Some(hwnd), SS_ID_TAB_CTRL) {
                        let sel = SendMessageW(tab, TCM_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
                        set_group_visible(hwnd, sel as i32);
                    }
                }
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn current_scope(hwnd: HWND) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_SCOPE_COMBO) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
            if sel >= 0 {
                if let Some(key) = PRON_SCOPE_KEYS.with(|c| c.borrow().get(sel as usize).cloned()) {
                    return key;
                }
            }
        }
    }
    "global".to_string()
}

fn populate_pron_list(hwnd: HWND) {
    let scope = current_scope(hwnd);
    let entries = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_pronunciation_entries(&scope).ok())
        .unwrap_or_default();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), SS_ID_PRON_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            for entry in &entries {
                let display = format!("{} \u{2014} {}", entry.word, entry.phoneme);
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
    PRON_ENTRIES.with(|c| *c.borrow_mut() = entries);
}

fn selected_pron_entry(hwnd: HWND) -> Option<crate::preferences_db::PronunciationEntry> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let list = GetDlgItem(Some(hwnd), SS_ID_PRON_LIST).ok()?;
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return None; }
        PRON_ENTRIES.with(|c| c.borrow().get(sel as usize).cloned())
    }
}

fn do_pron_add(hwnd: HWND) {
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    let Some(word) = crate::show_input_dialog(owner, "Word:", "Add Pronunciation", "") else { return; };
    let word = word.trim().to_string();
    if word.is_empty() { return; }
    let prompt = format!("Say \"{word}\" as (spell it the way it sounds):");
    let Some(phoneme) = crate::show_input_dialog(owner, &prompt, "Add Pronunciation", "") else { return; };
    let phoneme = phoneme.trim().to_string();
    if phoneme.is_empty() { return; }
    let scope = current_scope(hwnd);
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.upsert_pronunciation(&scope, &word, &phoneme);
    }
    crate::pronunciation::invalidate();
    populate_pron_list(hwnd);
}

fn do_pron_edit(hwnd: HWND) {
    let Some(entry) = selected_pron_entry(hwnd) else { return; };
    let owner = hwnd; // owned by Speech Settings, so focus comes back here
    let prompt = format!("Say \"{}\" as (spell it the way it sounds):", entry.word);
    let Some(phoneme) = crate::show_input_dialog(owner, &prompt, "Edit Pronunciation", &entry.phoneme) else { return; };
    let phoneme = phoneme.trim().to_string();
    if phoneme.is_empty() || phoneme == entry.phoneme { return; }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.upsert_pronunciation(&entry.scope, &entry.word, &phoneme);
    }
    crate::pronunciation::invalidate();
    populate_pron_list(hwnd);
}

fn do_pron_delete(hwnd: HWND) {
    let Some(entry) = selected_pron_entry(hwnd) else { return; };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
        let text = framework::to_wide(&format!("Delete pronunciation for \"{}\"?", entry.word));
        let title = framework::to_wide("Delete Pronunciation");
        let result = MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION);
        if result != IDYES { return; }
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.delete_pronunciation(entry.id);
    }
    crate::pronunciation::invalidate();
    populate_pron_list(hwnd);
}

fn save_settings(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            // TBM_GETPOS is a local const (raw u32 = 1024) since the
            // windows 0.62 crate doesn't expose it.
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let rate = SendMessageW(rate_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_sapi_rate", rate);
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let vol = SendMessageW(vol_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_volume", vol);
            }
        }
    }
}

/// Real SAPI5 voice token ID for the currently selected tree item - fixed
/// alongside `populate_voices` (see its doc comment): this used to read
/// back the item's visible TEXT via `TVIF_TEXT`, which is a display name
/// like "Microsoft Andrew Online (Natural)", not a token ID
/// `set_voice_by_id` could ever actually match. Now reads the real ID via
/// `TVIF_PARAM`'s `lParam` (the `VOICE_IDS` index `populate_voices`
/// assigned each row).
fn get_selected_voice_id(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_GETNEXTITEM, TVGN_CARET, TVITEMW, TVIF_PARAM, TVIF_HANDLE};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return None; };
        let hitem = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CARET as usize)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if hitem == 0 { return None; }
        let mut item = TVITEMW::default();
        item.mask = TVIF_PARAM | TVIF_HANDLE;
        item.hItem = windows::Win32::UI::Controls::HTREEITEM(hitem as isize);
        let _ = SendMessageW(tree, windows::Win32::UI::Controls::TVM_GETITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
        voice_id_for_lparam(item.lParam)
    }
}

/// Which engine ("sapi5"/"kokoro") the currently selected tree item
/// belongs to - see `VOICE_IDS`'s and `current_profile_voice_engine`'s
/// own doc comments for the bug this closes.
fn get_selected_engine(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_GETNEXTITEM, TVGN_CARET, TVITEMW, TVIF_PARAM, TVIF_HANDLE};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return None; };
        let hitem = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CARET as usize)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if hitem == 0 { return None; }
        let mut item = TVITEMW::default();
        item.mask = TVIF_PARAM | TVIF_HANDLE;
        item.hItem = windows::Win32::UI::Controls::HTREEITEM(hitem as isize);
        let _ = SendMessageW(tree, windows::Win32::UI::Controls::TVM_GETITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
        engine_for_lparam(item.lParam)
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, GetWindowTextLengthW, GetWindowTextW};
        let Ok(ctrl) = GetDlgItem(Some(hwnd), id) else { return String::new() };
        let len = GetWindowTextLengthW(ctrl);
        if len <= 0 { return String::new(); }
        let mut buf = vec![0u16; len as usize + 1];
        let read = GetWindowTextW(ctrl, &mut buf);
        String::from_utf16_lossy(&buf[..read as usize])
    }
}

fn message_box_ok(hwnd: HWND, text: &str, title: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
        let text_w = framework::to_wide(text);
        let title_w = framework::to_wide(title);
        let _ = MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_OK);
    }
}

fn confirm_yes_no(hwnd: HWND, text: &str, title: &str) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
        let text_w = framework::to_wide(text);
        let title_w = framework::to_wide(title);
        MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES
    }
}

fn set_control_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

#[cfg(test)]
mod piper_voice_name_tests {
    use super::piper_voice_parts;

    #[test]
    fn a_piper_voice_is_listed_under_its_language_with_name_region_and_quality() {
        assert_eq!(piper_voice_parts("de_DE-thorsten-medium"), Some(("de".into(), "thorsten, DE, medium".into())));
        assert_eq!(piper_voice_parts("en_GB-northern_english_male-medium"), Some(("en".into(), "northern english male, GB, medium".into())));
        assert_eq!(piper_voice_parts("not a piper name"), None);
    }
}

