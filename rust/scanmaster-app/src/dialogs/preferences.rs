//! Preferences dialog (Tier 1 item 4 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! The C# version uses a ListBox + page-host pattern (not a TabControl)
//! with 14 category pages. This Rust port implements the same pattern:
//! a ListBox on the left for category selection, and a host area on the
//! right where pages are shown/hidden. All 14 pages are implemented with
//! real controls + load/save to `preferences_db`.
//!
//! Pages: General, Appearance, Languages, Spelling, Grammar, OCR,
//! Cloud OCR, Scanning, Speech, Effect Presets, Keyboard, Autocorrect,
//! AI, Advanced.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPreferencesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Preferences";

pub(crate) const PREF_ID_CATEGORY_LIST: i32 = 4301;
pub(crate) const PREF_ID_OK_BTN: i32 = 1;
pub(crate) const PREF_ID_CLOSE_BTN: i32 = 2;

// General page (4400 block)
pub(crate) const PREF_ID_ZOOM_BOX: i32 = 4401;
pub(crate) const PREF_ID_LINES_BOX: i32 = 4402;
pub(crate) const PREF_ID_AUTOSAVE_CHECK: i32 = 4403;
pub(crate) const PREF_ID_AUTOSAVE_MIN: i32 = 4404;

// Appearance page (4410 block)
pub(crate) const PREF_ID_THEME_LIGHT: i32 = 4411;
pub(crate) const PREF_ID_THEME_DARK: i32 = 4412;
pub(crate) const PREF_ID_THEME_SYSTEM: i32 = 4413;
pub(crate) const PREF_ID_TB_ICONS: i32 = 4414;
pub(crate) const PREF_ID_TB_TEXT: i32 = 4415;
pub(crate) const PREF_ID_TB_BOTH: i32 = 4416;
pub(crate) const PREF_ID_SHOW_STATUSBAR: i32 = 4417;
pub(crate) const PREF_ID_SHOW_SIDEBAR: i32 = 4418;

// Languages page (4420 block)
pub(crate) const PREF_ID_DOC_LANG_COMBO: i32 = 4421;
pub(crate) const PREF_ID_DOC_DIR_COMBO: i32 = 4422;

// Spelling page (4430 block)
pub(crate) const PREF_ID_SPELL_LANG_COMBO: i32 = 4431;
pub(crate) const PREF_ID_SPELL_AS_YOU_TYPE: i32 = 4432;

// Grammar page (4440 block)
pub(crate) const PREF_ID_GRAMMAR_ENABLED: i32 = 4441;
pub(crate) const PREF_ID_LT_HOST: i32 = 4442;
pub(crate) const PREF_ID_LT_PORT: i32 = 4443;

// OCR page (4450 block)
pub(crate) const PREF_ID_OCR_ENGINE_COMBO: i32 = 4451;
pub(crate) const PREF_ID_OCR_LANG_COMBO: i32 = 4452;
pub(crate) const PREF_ID_MANAGE_LANGUAGE_PACKS: i32 = 4453;

// Cloud OCR page (4460 block)
pub(crate) const PREF_ID_MISTRAL_MODEL: i32 = 4465;
pub(crate) const PREF_ID_MISTRAL_REFRESH: i32 = 4466;

/// Advanced page: shows or hides the debug console (see `debug_console`).
const PREF_ID_DEBUG_CONSOLE: i32 = 4987;

// Scanning page (4470 block)
pub(crate) const PREF_ID_SCAN_DRIVER: i32 = 4471;
pub(crate) const PREF_ID_SCAN_OPERATION: i32 = 4472;
pub(crate) const PREF_ID_SCAN_DPI: i32 = 4473;
pub(crate) const PREF_ID_SCAN_COLOR: i32 = 4474;
pub(crate) const PREF_ID_SCAN_MODE: i32 = 4475;
pub(crate) const PREF_ID_SCAN_INSERT: i32 = 4476;
pub(crate) const PREF_ID_SCAN_DEST: i32 = 4477;
pub(crate) const PREF_ID_SCAN_OCR_ENGINE: i32 = 4478;
pub(crate) const PREF_ID_SCAN_OCR_LANG: i32 = 4479;
pub(crate) const PREF_ID_SCAN_BACKGROUND: i32 = 4480;
pub(crate) const PREF_ID_SCAN_PREVIEW: i32 = 4481;
pub(crate) const PREF_ID_SCAN_MAX_ADF: i32 = 4482;
pub(crate) const PREF_ID_SCAN_DUPLEX: i32 = 4483;
pub(crate) const PREF_ID_SCAN_CODES: i32 = 4484;
pub(crate) const PREF_ID_SCAN_TWAIN: i32 = 4485;
/// "Page clean-up" heading, then one check box per
/// `image_processing::OPTIONS` entry (4961..=4973; 454x belong to Effect Presets).
const PREF_ID_SCAN_CLEANUP_LABEL: i32 = 4960;
const PREF_ID_SCAN_CLEANUP_FIRST: i32 = 4961;

// Speech page (4490 block)
pub(crate) const PREF_ID_SPEECH_ENGINE: i32 = 4491;
pub(crate) const PREF_ID_SPEECH_CHUNK: i32 = 4492;
pub(crate) const PREF_ID_SPEECH_OUTPUT: i32 = 4908;
/// Chunk granularity combo order -> (stored tag, name); the tags are the
/// ones Speech Settings and the C# app use (sentence = 4).
const CHUNK_TAGS: [(i32, &str); 7] = [(4, "sentence"), (1, "character"), (2, "word"), (3, "line"), (5, "paragraph"), (6, "page"), (7, "section")];
pub(crate) const PREF_ID_SPEECH_VOICE: i32 = 4493;
pub(crate) const PREF_ID_SPEECH_RATE: i32 = 4494;
pub(crate) const PREF_ID_SPEECH_VOLUME: i32 = 4495;
pub(crate) const PREF_ID_SPEECH_READ_ON_MOVE: i32 = 4496;
// Real gap closed here (user-reported: "in the preferences speech panel,
// the sentence pause and paragraph is not wired up at all as per the C#
// version") - these two fields existed in C#'s equivalent page
// (`_pauseSentenceBox`/`_pauseParaBox`) but had no Rust counterpart at
// all, control or setting.
pub(crate) const PREF_ID_SPEECH_PAUSE_SENTENCE: i32 = 4504;
pub(crate) const PREF_ID_SPEECH_PAUSE_PARAGRAPH: i32 = 4505;
// Highlighting group, ported from C#'s `PreferencesDialog.BuildSpeechPage`
// ("Highlighting" section) — was entirely missing from this page, both the
// controls and the `prefs.speech_highlight_*`/`prefs.speech_track_insertion`
// load/save wiring.
pub(crate) const PREF_ID_SPEECH_HL_WORD: i32 = 4497;
pub(crate) const PREF_ID_SPEECH_HL_WORD_COLOUR: i32 = 4498;
pub(crate) const PREF_ID_SPEECH_HL_SENTENCE: i32 = 4499;
pub(crate) const PREF_ID_SPEECH_HL_SENTENCE_COLOUR: i32 = 4500;
// Real bug fixed here (found while re-verifying live): this used to be
// 4501, which silently collided with `PREF_ID_KB_PROFILE` (the Keyboard
// page's own profile combo, also 4501) - `GetDlgItem` with a duplicate ID
// returns whichever control happens to match first, making one of the
// two genuinely unreachable by its own constant depending on creation
// order. Moved out of the Keyboard page's block entirely.
pub(crate) const PREF_ID_SPEECH_HL_PARAGRAPH: i32 = 4506;
pub(crate) const PREF_ID_SPEECH_HL_PARAGRAPH_COLOUR: i32 = 4507;
pub(crate) const PREF_ID_SPEECH_TRACK_INSERTION: i32 = 4508;
// Mathematics group (MathCAT): how equations are spoken and brailled.
pub(crate) const PREF_ID_MATH_STYLE: i32 = 5341;
pub(crate) const PREF_ID_MATH_VERBOSITY: i32 = 5343;
pub(crate) const PREF_ID_MATH_BRAILLE: i32 = 5345;
/// How equations are written to Word files (`prefs.math_word_format`).
pub(crate) const PREF_ID_MATH_WORD: i32 = 5351;
/// LFM3 Audio options, on the Speech page: speak on the graphics card, and the add-on's rate boost.
pub(crate) const PREF_ID_LFM3_GPU: i32 = 5360;
pub(crate) const PREF_ID_LFM3_BOOST: i32 = 5361;
const MATH_WORD: [(&str, &str); 2] = [("professional", "Professional (built up)"), ("linear", "Linear (text)")];
/// What you hear when the cursor reaches a comment (`prefs.comment_feedback`).
pub(crate) const PREF_ID_COMMENT_FEEDBACK: i32 = 5348;
const COMMENT_FEEDBACK: [(&str, &str); 4] = [("both", "Sound and speech"), ("sound", "Sound only"), ("speech", "Speech only"), ("off", "Off")];
/// (stored value, name shown) for each Mathematics combo.
const MATH_STYLES: [(&str, &str); 3] = [("ClearSpeak", "ClearSpeak"), ("SimpleSpeak", "SimpleSpeak"), ("MathSpeak", "MathSpeak")];
const MATH_VERBOSITY: [(&str, &str); 3] = [("Terse", "Brief"), ("Medium", "Medium"), ("Verbose", "Full")];
const MATH_BRAILLE: [(&str, &str); 2] = [("Nemeth", "Nemeth"), ("UEB", "Unified English Braille (UEB)")];

// Keyboard page (4500 block)
pub(crate) const PREF_ID_KB_PROFILE: i32 = 4501;

// Autocorrect page (4510 block)
pub(crate) const PREF_ID_AC_ENABLED: i32 = 4511;
pub(crate) const PREF_ID_AC_ON_SPACE: i32 = 4512;
pub(crate) const PREF_ID_AC_SENTENCE_CASE: i32 = 4513;

// AI page (4520 block)
pub(crate) const PREF_ID_AI_ENABLED: i32 = 4521;
pub(crate) const PREF_ID_AI_PROVIDER: i32 = 4522;
pub(crate) const PREF_ID_AI_MODEL: i32 = 4524;
pub(crate) const PREF_ID_AI_REFRESH: i32 = 4526;
pub(crate) const PREF_ID_AI_PROOFREAD: i32 = 4527;
const PREF_ID_AI_CONFIRM_SEND: i32 = 4486;
pub(crate) const PREF_ID_AI_LAYOUT: i32 = 4528;
pub(crate) const PREF_ID_AI_DESCRIBE: i32 = 4529;
pub(crate) const PREF_ID_AI_PROMPT_TEXT: i32 = 4517;
pub(crate) const PREF_ID_AI_PROMPT_RESET: i32 = 4518;

/// The AI prompts Preferences > AI edits: (label, settings key, default).
/// A saved empty value means "use the default".
fn ai_prompts() -> [(&'static str, &'static str, &'static str); 4] {
    [
        ("Proofread OCR", "prefs.ai_proofread_prompt", crate::ocr_proofreader::DEFAULT_PROOFREAD_PROMPT),
        ("Preserve layout", "prefs.ai_layout_prompt", crate::ocr_proofreader::DEFAULT_STRUCTURED_PROMPT),
        ("Describe images", "prefs.ai_image_alt_prompt", crate::ocr_proofreader::DEFAULT_IMAGE_ALT_PROMPT),
        ("Grammar check", "prefs.ai_grammar_prompt", super::grammar::DEFAULT_AI_GRAMMAR_PROMPT),
    ]
}

thread_local! {
    /// Prompt texts being edited (switching the prompt combo keeps edits)
    /// and which one the text box shows.
    static AI_PROMPT_EDITS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static AI_PROMPT_SHOWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Windows edit controls want CRLF line breaks.
fn to_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn stash_shown_prompt(hwnd: HWND) {
    let text = get_text(hwnd, PREF_ID_AI_PROMPT_TEXT).replace("\r\n", "\n");
    let shown = AI_PROMPT_SHOWN.with(std::cell::Cell::get);
    AI_PROMPT_EDITS.with(|e| if let Some(slot) = e.borrow_mut().get_mut(shown) { *slot = text });
}

fn show_prompt(hwnd: HWND, index: usize) {
    AI_PROMPT_SHOWN.with(|c| c.set(index));
    let text = AI_PROMPT_EDITS.with(|e| e.borrow().get(index).cloned()).unwrap_or_default();
    set_text(hwnd, PREF_ID_AI_PROMPT_TEXT, &to_crlf(&text));
}

// Advanced page (4530 block)
pub(crate) const PREF_ID_MAX_RECENT: i32 = 4531;
pub(crate) const PREF_ID_BACKUP_ON_SAVE: i32 = 4532;
pub(crate) const PREF_ID_ACCESSIBILITY_GATE: i32 = 4988;
pub(crate) const PREF_ID_CONFIRM_OVERWRITE: i32 = 4533;
pub(crate) const PREF_ID_LOG_LEVEL: i32 = 4534;
pub(crate) const PREF_ID_RECOVERY_COPIES: i32 = 4535;
pub(crate) const PREF_ID_PDF_STRICT: i32 = 4536;
pub(crate) const PREF_ID_OPEN_PROTECTED_RO: i32 = 4537;
pub(crate) const PREF_ID_OPEN_INTERNET_RO: i32 = 4538;

// Effect Presets page (4540 block): see `effect_presets_page`.
const EFFECT_PRESETS_PAGE: usize = 10;
/// The AI page's place in `CATEGORIES`.
const AI_PAGE: usize = 15;

/// Real bug found via a live screenshot of this dialog: every page's
/// static labels and group-box titles were created with control ID `0`
/// (`framework::control(..., 0)`), so `show_page`'s old range-based
/// `GetDlgItem(hwnd, id)` lookup - which only ever queried the *named*
/// field IDs below - could never find or hide them. The result: every
/// page's labels stayed visible and stacked on top of each other
/// regardless of which category was selected. Fixed by giving every
/// label/group-box a real, unique ID (the `47xx` block below, chosen
/// because nothing else in this dialog uses that range) and switching
/// from a contiguous-range scheme (which didn't have enough headroom
/// between adjacent page bases to fit the newly-ID'd labels anyway) to
/// an explicit per-page ID list, so page membership is exact and
/// collision-proof regardless of numeric neighborhood.
const PAGE_IDS: &[&[i32]] = &[
    // General
    &[4700, 4701, PREF_ID_ZOOM_BOX, 4702, PREF_ID_LINES_BOX, PREF_ID_AUTOSAVE_CHECK, 4703, PREF_ID_AUTOSAVE_MIN],
    // Appearance
    &[4704, 4705, PREF_ID_THEME_LIGHT, PREF_ID_THEME_DARK, PREF_ID_THEME_SYSTEM, 4706, PREF_ID_TB_ICONS, PREF_ID_TB_TEXT, PREF_ID_TB_BOTH, PREF_ID_SHOW_STATUSBAR, PREF_ID_SHOW_SIDEBAR],
    // Languages
    &[4707, 4708, PREF_ID_DOC_LANG_COMBO, 4709, PREF_ID_DOC_DIR_COMBO],
    // Spelling
    &[4710, 4711, PREF_ID_SPELL_LANG_COMBO, PREF_ID_SPELL_AS_YOU_TYPE],
    // Grammar
    &[4712, PREF_ID_GRAMMAR_ENABLED, 4713, PREF_ID_LT_HOST, 4714, PREF_ID_LT_PORT],
    // OCR
    &[4715, 4716, PREF_ID_OCR_ENGINE_COMBO, 4717, PREF_ID_OCR_LANG_COMBO, PREF_ID_MANAGE_LANGUAGE_PACKS],
    // Cloud OCR
    &[4718, 4719, 4890, PREF_ID_MISTRAL_MODEL, PREF_ID_MISTRAL_REFRESH,
      4974, 4975, 4976, 4977, 4978, 4979, 4980, 4981, 4982, 4983, 4984, 4985, 4986, super::provider_account_section::INFO_LABEL_CLOUD],
    // Scanning
    &[4723, 4724, PREF_ID_SCAN_DRIVER, 4725, PREF_ID_SCAN_OPERATION, 4726, PREF_ID_SCAN_DPI, 4727, PREF_ID_SCAN_COLOR,
      4728, PREF_ID_SCAN_MODE, 4729, PREF_ID_SCAN_INSERT, 4730, PREF_ID_SCAN_DEST, 4731, PREF_ID_SCAN_OCR_ENGINE,
      4732, PREF_ID_SCAN_OCR_LANG, PREF_ID_SCAN_BACKGROUND, PREF_ID_SCAN_PREVIEW, 4733, PREF_ID_SCAN_MAX_ADF, PREF_ID_SCAN_DUPLEX, PREF_ID_SCAN_CODES, PREF_ID_SCAN_TWAIN,
      PREF_ID_SCAN_CLEANUP_LABEL, 4961, 4962, 4963, 4964, 4965, 4966, 4967, 4968, 4969, 4970, 4971, 4972, 4973],
    // Speech
    &[4734, 4735, PREF_ID_SPEECH_ENGINE, 4736, PREF_ID_SPEECH_CHUNK, 4737, PREF_ID_SPEECH_VOICE, 4738, PREF_ID_SPEECH_RATE,
      4739, PREF_ID_SPEECH_VOLUME, 4907, PREF_ID_SPEECH_OUTPUT, PREF_ID_SPEECH_READ_ON_MOVE,
      4901, PREF_ID_SPEECH_PAUSE_SENTENCE, 4902, 4903, PREF_ID_SPEECH_PAUSE_PARAGRAPH, 4904,
      PREF_ID_LFM3_GPU, PREF_ID_LFM3_BOOST,
      4900,
      PREF_ID_SPEECH_HL_WORD, 4910, PREF_ID_SPEECH_HL_WORD_COLOUR,
      PREF_ID_SPEECH_HL_SENTENCE, 4911, PREF_ID_SPEECH_HL_SENTENCE_COLOUR,
      PREF_ID_SPEECH_HL_PARAGRAPH, 4912, PREF_ID_SPEECH_HL_PARAGRAPH_COLOUR,
      PREF_ID_SPEECH_TRACK_INSERTION,
      5340, 5342, PREF_ID_MATH_STYLE, 5344, PREF_ID_MATH_VERBOSITY, 5346, PREF_ID_MATH_BRAILLE, 5350, PREF_ID_MATH_WORD,
      5347, PREF_ID_COMMENT_FEEDBACK],
    // Cloud TTS
    super::cloud_tts_page::PAGE_IDS,
    // Effect Presets
    super::effect_presets_page::PAGE_IDS,
    // Earcons
    super::earcons_page::PAGE_IDS,
    // Keyboard
    &[4743, 4744, PREF_ID_KB_PROFILE, 4745],
    // Autocorrect
    &[4746, PREF_ID_AC_ENABLED, PREF_ID_AC_ON_SPACE, PREF_ID_AC_SENTENCE_CASE],
    // API Keys
    super::api_keys_page::PAGE_IDS,
    // AI
    &[4747, PREF_ID_AI_ENABLED, 4748, PREF_ID_AI_PROVIDER, 4749, 4750, PREF_ID_AI_MODEL,
      PREF_ID_AI_REFRESH, PREF_ID_AI_PROOFREAD, PREF_ID_AI_LAYOUT, PREF_ID_AI_DESCRIBE, PREF_ID_AI_CONFIRM_SEND,
      super::ai_tasks_page::ID_JOB_LABEL, super::ai_tasks_page::ID_JOB, super::ai_tasks_page::ID_PROVIDER_LABEL, super::ai_tasks_page::ID_PROVIDER,
      super::ai_tasks_page::ID_MODEL_LABEL, super::ai_tasks_page::ID_MODEL, super::ai_tasks_page::ID_REFRESH, super::ai_tasks_page::ID_STATUS,
      PREF_ID_AI_PROMPT_RESET, 4913, PREF_ID_AI_PROMPT_TEXT,
      4990, 4992, 4993, 4994, 4995, 4996, 4997, 4998, 4999, 5000, 5001, 5002, super::provider_account_section::INFO_LABEL_AI],
    // Advanced
    &[4752, 4753, PREF_ID_MAX_RECENT, PREF_ID_BACKUP_ON_SAVE, PREF_ID_CONFIRM_OVERWRITE, PREF_ID_RECOVERY_COPIES, PREF_ID_PDF_STRICT, PREF_ID_ACCESSIBILITY_GATE, 4754, PREF_ID_LOG_LEVEL, PREF_ID_DEBUG_CONSOLE, PREF_ID_OPEN_PROTECTED_RO, PREF_ID_OPEN_INTERNET_RO],
];

/// The categories, in the order of the list (for the help map's test).
pub(crate) fn category_names() -> &'static [&'static str] { CATEGORIES }

/// The category showing in the open Preferences dialog `hwnd`, by name.
pub(crate) fn current_category(hwnd: HWND) -> Option<&'static str> {
    let sel = get_list_sel(hwnd, PREF_ID_CATEGORY_LIST);
    if sel < 0 { None } else { CATEGORIES.get(sel as usize).copied() }
}

const CATEGORIES: &[&str] = &[
    "General", "Appearance", "Languages", "Spelling", "Grammar",
    "OCR", "Cloud OCR", "Scanning", "Speech", "Cloud TTS", "Effect Presets", "Earcons",
    "Keyboard", "Autocorrect", "API Keys", "AI", "Advanced",
];

/// Real freeze fixed here (found while auditing the AI options for
/// stability): `PREF_ID_AI_REFRESH`'s handler used to call
/// `provider.list_models(&cfg)` - a real HTTP request, up to the 120s
/// `ureq` timeout - directly on the dialog's own message-pump thread, which
/// is this app's ONE UI thread. A slow or unresponsive AI endpoint froze
/// the entire application, not just this dialog, with no way to cancel -
/// the exact class of bug already fixed for File > Open/Save elsewhere in
/// this codebase. Backgrounded with the same `thread::spawn` +
/// `Mutex`-backed `PENDING_*` + `PostMessageW` pattern `plugin_manager.rs`
/// already uses for its own network-backed refresh.
const PREF_WM_AI_MODELS_LOADED: u32 = 0x8030;
/// Same background-fetch pattern as the AI page's Refresh models, for the
/// Cloud OCR page's Mistral model list.
const PREF_WM_MISTRAL_MODELS_LOADED: u32 = 0x8031;
static PENDING_MISTRAL_MODELS: std::sync::Mutex<Option<Result<Vec<String>, String>>> = std::sync::Mutex::new(None);
thread_local! {
    static MISTRAL_REFRESH_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
static PENDING_AI_MODELS: std::sync::Mutex<Option<Result<Vec<String>, String>>> = std::sync::Mutex::new(None);
thread_local! {
    /// Guards against a second Refresh click starting a second background
    /// fetch while one is already in flight (their results would race for
    /// the same `PENDING_AI_MODELS` slot).
    static AI_REFRESH_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The model text the user had typed at the moment Refresh was clicked,
    /// carried across to `PREF_WM_AI_MODELS_LOADED` so the "keep what the
    /// user typed" behavior below survives the background hop.
    static AI_REFRESH_TYPED_MODEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// Which provider's API key is currently sitting in `PREF_ID_AI_API_KEY`
    /// - needed so `on_ai_provider_changed` knows which `prefs.ai_api_key_*`
    /// slot to save the just-typed text into BEFORE swapping the field to
    /// show a different provider's key. Mirrors the C# dialog's own
    /// `_aiCurrentProviderForKey` field for the identical reason.
    static AI_CURRENT_PROVIDER_KEY: std::cell::RefCell<String> =
        std::cell::RefCell::new(scanmaster_core::ai::provider_keys::OPENAI.to_string());
}

/// Real, explicit mapping between the AI-provider combo's display text and
/// `scanmaster_core::ai::provider_keys`' real key strings - NOT a naive
/// `.to_lowercase()` of the display text (the bug this whole helper pair
/// fixes): "Ollama Cloud".to_lowercase() is `"ollama cloud"` (a space),
/// but the real key is `provider_keys::OLLAMA_CLOUD` = `"ollama_cloud"`
/// (an underscore) - the mismatch meant `ai_providers::get(...)` could
/// never resolve Ollama Cloud at all once its settings round-tripped
/// through Preferences.
fn ai_provider_key_from_display(text: &str) -> String {
    use scanmaster_core::ai::provider_keys::*;
    match text {
        "OpenAI" => OPENAI.to_string(),
        "Anthropic" => ANTHROPIC.to_string(),
        "Gemini" => GEMINI.to_string(),
        "Mistral" => MISTRAL.to_string(),
        "OpenRouter" => OPENROUTER.to_string(),
        "Ollama Cloud" => OLLAMA_CLOUD.to_string(),
        "Ollama" => OLLAMA.to_string(),
        "HuggingFace" => HUGGINGFACE.to_string(),
        other => other.to_lowercase(),
    }
}

/// Reverse of `ai_provider_key_from_display` - used to re-select the right
/// combo item when the dialog reopens and to init `AI_CURRENT_PROVIDER_KEY`
/// from a saved `prefs.ai_provider` value. Kept as its own explicit table
/// (not `ai_providers::get(key)?.display_name()`) because the provider
/// structs' `display_name()` is used for user-facing status text elsewhere
/// ("Mistral AI", "HuggingFace Inference") and deliberately differs from
/// this combo's shorter display strings - conflating the two would either
/// break combo-item matching or make status messages more verbose.
fn ai_provider_display_from_key(key: &str) -> &'static str {
    use scanmaster_core::ai::provider_keys::*;
    if key.eq_ignore_ascii_case(ANTHROPIC) { "Anthropic" }
    else if key.eq_ignore_ascii_case(GEMINI) { "Gemini" }
    else if key.eq_ignore_ascii_case(MISTRAL) { "Mistral" }
    else if key.eq_ignore_ascii_case(OPENROUTER) { "OpenRouter" }
    else if key.eq_ignore_ascii_case(OLLAMA_CLOUD) { "Ollama Cloud" }
    else if key.eq_ignore_ascii_case(OLLAMA) { "Ollama" }
    else if key.eq_ignore_ascii_case(HUGGINGFACE) { "HuggingFace" }
    else { "OpenAI" }
}

pub(crate) fn show_preferences_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    load_all_settings(hwnd);
    show_page(hwnd, 0);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_preferences_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_preferences_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 720, 580,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(preferences) failed")
        };
        create_all_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_preferences_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(preferences_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_all_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003;
    // CBS_DROPDOWN (0x0002, editable) rather than CBS_DROPDOWNLIST (0x0003,
    // selection-only) - the AI model field needs to accept a typed model ID
    // even before "Refresh models" has ever populated the list, matching
    // the C# dialog's own editable `ComboBox` (`_aiModel`).
    let editable_combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002;
    // Real bug found via a live screenshot: `CHECKBOX_STYLE | 0x0008` does
    // NOT produce `BS_AUTORADIOBUTTON` (0x0009) - the low-nibble button-type
    // field in `dwStyle` is an enumerated value (0=PUSHBUTTON,
    // 3=AUTOCHECKBOX, 9=AUTORADIOBUTTON, ...), not independent flag bits,
    // so OR-ing 0x0008 onto CHECKBOX_STYLE's 0x0003 produced 0x000B
    // (`BS_OWNERDRAW`) instead - an owner-drawn button with no
    // `WM_DRAWITEM` handler, which renders as completely blank. Every
    // "radio button" in this dialog (Theme, Toolbar style) was invisible
    // as a direct result. Fixed by clearing the low nibble before setting
    // the real `BS_AUTORADIOBUTTON` bits.
    let radio_style = (framework::CHECKBOX_STYLE & !0x000F) | 0x0009;
    let x = 184i32;

    // Category list (left side). Real bug fixed here: this style was
    // missing LBS_NOTIFY (0x0001) - without it, a Win32 LISTBOX never
    // sends WM_COMMAND/LBN_SELCHANGE to its parent on selection change at
    // all, by mouse OR by arrow keys after Tab-ing into it. `show_page`'s
    // WM_COMMAND handler (below) was always correct and DOES get called
    // when the notification is simulated directly, which is exactly why
    // this bug wasn't caught by code review alone - only a real click (or
    // an honestly-simulated LBN_SELCHANGE) exposes it. The category list
    // itself worked fine (you could see/scroll it and Tab into it); it
    // just never told the dialog anything had changed, so `show_page`
    // simply never ran and the General page stayed on screen regardless
    // of what was actually selected.
    // Label first: a screen reader names the list from the text before it.
    framework::control(hwnd, instance, &static_class, "Categories:", 0, 12, 8, 160, 18, 4300);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 28, 160, 614, PREF_ID_CATEGORY_LIST);
    populate_categories(hwnd);

    // ── General page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "General", 0, x, y, 200, 18, 4700);
    framework::control(hwnd, instance, &static_class, "Default &zoom (%):", 0, x, y+30, 100, 18, 4701);
    framework::control(hwnd, instance, &edit_class, "100", framework::EDIT_STYLE, x+110, y+28, 60, 22, PREF_ID_ZOOM_BOX);
    framework::control(hwnd, instance, &static_class, "&Lines per scroll:", 0, x, y+60, 100, 18, 4702);
    framework::control(hwnd, instance, &edit_class, "3", framework::EDIT_STYLE, x+110, y+58, 40, 22, PREF_ID_LINES_BOX);
    framework::control(hwnd, instance, &button_class, "&Autosave", framework::CHECKBOX_STYLE, x, y+90, 80, 20, PREF_ID_AUTOSAVE_CHECK);
    framework::control(hwnd, instance, &static_class, "minutes:", 0, x+90, y+92, 50, 18, 4703);
    framework::control(hwnd, instance, &edit_class, "5", framework::EDIT_STYLE, x+148, y+90, 40, 22, PREF_ID_AUTOSAVE_MIN);

    // ── Appearance page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Appearance", 0, x, y, 200, 18, 4704);
    framework::control(hwnd, instance, &button_class, "Theme", framework::GROUPBOX_STYLE, x, y+24, 300, 70, 4705);
    framework::control(hwnd, instance, &button_class, "&Light", radio_style, x+12, y+44, 60, 20, PREF_ID_THEME_LIGHT);
    framework::control(hwnd, instance, &button_class, "&Dark", radio_style, x+80, y+44, 60, 20, PREF_ID_THEME_DARK);
    framework::control(hwnd, instance, &button_class, "&System", radio_style, x+148, y+44, 60, 20, PREF_ID_THEME_SYSTEM);
    framework::control(hwnd, instance, &button_class, "Toolbar style", framework::GROUPBOX_STYLE, x, y+100, 300, 70, 4706);
    framework::control(hwnd, instance, &button_class, "&Icons", radio_style, x+12, y+120, 60, 20, PREF_ID_TB_ICONS);
    framework::control(hwnd, instance, &button_class, "&Text", radio_style, x+80, y+120, 60, 20, PREF_ID_TB_TEXT);
    framework::control(hwnd, instance, &button_class, "&Both", radio_style, x+148, y+120, 60, 20, PREF_ID_TB_BOTH);
    framework::control(hwnd, instance, &button_class, "Show st&atus bar", framework::CHECKBOX_STYLE, x, y+180, 120, 20, PREF_ID_SHOW_STATUSBAR);
    framework::control(hwnd, instance, &button_class, "Show page ima&ge sidebar", framework::CHECKBOX_STYLE, x, y+204, 220, 20, PREF_ID_SHOW_SIDEBAR);

    // ── Languages page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Languages", 0, x, y, 200, 18, 4707);
    framework::control(hwnd, instance, &static_class, "Document &language:", 0, x, y+30, 120, 18, 4708);
    let doc_lang = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+130, y+28, 150, 200, PREF_ID_DOC_LANG_COMBO);
    populate_combo(doc_lang, &["en", "fr", "de", "es", "it", "pt-BR", "nl", "pl", "sv", "tr", "ru", "ar", "he", "fa", "ur", "hi", "ja", "ko", "zh-Hans"]);
    framework::control(hwnd, instance, &static_class, "Document &direction:", 0, x, y+60, 120, 18, 4709);
    let doc_dir = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+130, y+58, 150, 200, PREF_ID_DOC_DIR_COMBO);
    populate_combo(doc_dir, &["LTR (Left-to-Right)", "RTL (Right-to-Left)"]);

    // ── Spelling page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Spelling", 0, x, y, 200, 18, 4710);
    framework::control(hwnd, instance, &static_class, "Spell check &language:", 0, x, y+30, 130, 18, 4711);
    let spell_lang = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+140, y+28, 150, 200, PREF_ID_SPELL_LANG_COMBO);
    populate_combo(spell_lang, &["en", "en-GB", "fr", "de", "es", "it", "pt-BR", "ru", "pl", "tr", "cs", "nl"]);
    framework::control(hwnd, instance, &button_class, "Check spelling as you &type", framework::CHECKBOX_STYLE, x, y+60, 200, 20, PREF_ID_SPELL_AS_YOU_TYPE);

    // ── Grammar page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Grammar", 0, x, y, 200, 18, 4712);
    framework::control(hwnd, instance, &button_class, "&Enable grammar check", framework::CHECKBOX_STYLE, x, y+30, 200, 20, PREF_ID_GRAMMAR_ENABLED);
    framework::control(hwnd, instance, &static_class, "LanguageTool &host:", 0, x, y+60, 120, 18, 4713);
    framework::control(hwnd, instance, &edit_class, "localhost", framework::EDIT_STYLE, x+130, y+58, 150, 22, PREF_ID_LT_HOST);
    framework::control(hwnd, instance, &static_class, "&Port:", 0, x, y+90, 40, 18, 4714);
    framework::control(hwnd, instance, &edit_class, "8081", framework::EDIT_STYLE, x+130, y+88, 60, 22, PREF_ID_LT_PORT);

    // ── OCR page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "OCR", 0, x, y, 200, 18, 4715);
    framework::control(hwnd, instance, &static_class, "OCR &engine:", 0, x, y+30, 80, 18, 4716);
    let ocr_eng = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+90, y+28, 150, 200, PREF_ID_OCR_ENGINE_COMBO);
    populate_combo(ocr_eng, &["Windows OCR", "Tesseract", "PaddleOCR"]);
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, x, y+60, 80, 18, 4717);
    // Real content installed by `load_all_settings`/`repopulate_ocr_lang_combo`
    // (needs to know which engine is selected first) - was previously the
    // same hardcoded 10-code list regardless of engine, see
    // `language_packs::installed_codes_for_engine`'s own doc comment.
    framework::control(hwnd, instance, &combobox_class, "", combo_style, x+90, y+58, 150, 200, PREF_ID_OCR_LANG_COMBO);
    framework::control(hwnd, instance, &button_class, "Manage language &packs...", framework::PUSHBUTTON_STYLE, x, y+96, 200, 24, PREF_ID_MANAGE_LANGUAGE_PACKS);

    // ── Cloud OCR page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Cloud OCR", 0, x, y, 200, 18, 4718);
    framework::control(hwnd, instance, &static_class, "The keys for Mistral OCR, Mathpix and Datalab are kept on the API Keys page.", 0, x, y+22, 500, 34, 4719);
    // Editable combo: presets are verified real IDs, and Refresh loads the
    // live list for this account, since Mistral adds and retires models.
    framework::control(hwnd, instance, &static_class, "Mistral OCR model:", 0, x, y+70, 120, 18, 4890);
    let mistral_model = framework::control(hwnd, instance, &combobox_class, "", editable_combo_style, x+130, y+68, 200, 200, PREF_ID_MISTRAL_MODEL);
    populate_combo(mistral_model, crate::ocr_cloud::MISTRAL_OCR_MODEL_PRESETS);
    framework::control(hwnd, instance, &button_class, "Re&fresh", framework::PUSHBUTTON_STYLE, x+336, y+68, 70, 22, PREF_ID_MISTRAL_REFRESH);
    super::provider_account_section::create(hwnd, instance, super::provider_account_section::Section::CloudOcr, x, y+106);

    // ── Scanning page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Scanning", 0, x, y, 200, 18, 4723);
    framework::control(hwnd, instance, &static_class, "&Driver:", 0, x, y+30, 60, 18, 4724);
    let scan_drv = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+28, 200, 200, PREF_ID_SCAN_DRIVER);
    populate_combo(scan_drv, &["All scanners (recommended)", "WIA (Default)", "WIA 1", "WIA 2", "TWAIN", "eSCL"]);
    framework::control(hwnd, instance, &button_class, "Also list TWAIN drivers (legac&y)", framework::CHECKBOX_STYLE, x+240, y+58, 230, 20, PREF_ID_SCAN_TWAIN);
    framework::control(hwnd, instance, &static_class, "&Operation:", 0, x, y+60, 60, 18, 4725);
    let scan_op = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+58, 150, 200, PREF_ID_SCAN_OPERATION);
    populate_combo(scan_op, &["Scan Only", "Scan + OCR", "OCR Only"]);
    framework::control(hwnd, instance, &static_class, "D&PI:", 0, x, y+90, 60, 18, 4726);
    let scan_dpi = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+88, 60, 200, PREF_ID_SCAN_DPI);
    populate_combo(scan_dpi, &["75", "100", "150", "200", "300", "600", "1200"]);
    framework::control(hwnd, instance, &static_class, "&Color:", 0, x+140, y+90, 40, 18, 4727);
    let scan_col = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+190, y+88, 80, 200, PREF_ID_SCAN_COLOR);
    populate_combo(scan_col, &["Color", "Grayscale", "B&W"]);
    framework::control(hwnd, instance, &static_class, "&Mode:", 0, x, y+120, 60, 18, 4728);
    let scan_mode = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+118, 100, 200, PREF_ID_SCAN_MODE);
    populate_combo(scan_mode, &["Single", "ADF", "Manual", "Timed"]);
    framework::control(hwnd, instance, &static_class, "&Insert:", 0, x+180, y+120, 50, 18, 4729);
    let scan_ins = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+230, y+118, 100, 200, PREF_ID_SCAN_INSERT);
    populate_combo(scan_ins, &["After", "Before", "Begin", "End"]);
    framework::control(hwnd, instance, &static_class, "Des&tination:", 0, x, y+150, 70, 18, 4730);
    let scan_dest = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+80, y+148, 100, 200, PREF_ID_SCAN_DEST);
    populate_combo(scan_dest, &["Current doc", "New doc"]);
    framework::control(hwnd, instance, &static_class, "OCR engine:", 0, x+190, y+150, 70, 18, 4731);
    let scan_ocr = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+260, y+148, 80, 200, PREF_ID_SCAN_OCR_ENGINE);
    populate_combo(scan_ocr, &["Windows", "Tesseract", "Paddle"]);
    framework::control(hwnd, instance, &static_class, "OCR lang:", 0, x, y+180, 60, 18, 4732);
    // Real content installed by `load_all_settings`/`repopulate_ocr_lang_combo`.
    framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+178, 60, 200, PREF_ID_SCAN_OCR_LANG);
    framework::control(hwnd, instance, &button_class, "Look for barcodes and &QR codes", framework::CHECKBOX_STYLE, x+140, y+178, 280, 20, PREF_ID_SCAN_CODES);
    framework::control(hwnd, instance, &button_class, "&Background scan", framework::CHECKBOX_STYLE, x, y+210, 120, 20, PREF_ID_SCAN_BACKGROUND);
    framework::control(hwnd, instance, &button_class, "Show pre&view", framework::CHECKBOX_STYLE, x+130, y+210, 100, 20, PREF_ID_SCAN_PREVIEW);
    framework::control(hwnd, instance, &static_class, "Max ADF pa&ges:", 0, x, y+240, 80, 18, 4733);
    framework::control(hwnd, instance, &edit_class, "50", framework::EDIT_STYLE, x+90, y+238, 40, 22, PREF_ID_SCAN_MAX_ADF);
    framework::control(hwnd, instance, &button_class, "Scan &both sides (feeder)", framework::CHECKBOX_STYLE, x+150, y+238, 200, 20, PREF_ID_SCAN_DUPLEX);
    // Page clean-up applied to every scanned page and camera picture (see
    // `image_processing`): two columns of check boxes.
    framework::control(hwnd, instance, &static_class, "Page clean-up (applied to every scanned page and camera picture):", 0, x, y+272, 420, 18, PREF_ID_SCAN_CLEANUP_LABEL);
    for (i, (_, label)) in crate::image_processing::OPTIONS.iter().enumerate() {
        let (col, row) = ((i / 7) as i32, (i % 7) as i32);
        framework::control(hwnd, instance, &button_class, label, framework::CHECKBOX_STYLE, x + col * 215, y + 294 + row * 22, 205, 20, PREF_ID_SCAN_CLEANUP_FIRST + i as i32);
    }

    // ── Speech page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Speech", 0, x, y, 200, 18, 4734);
    framework::control(hwnd, instance, &static_class, "&Engine:", 0, x, y+30, 60, 18, 4735);
    let spk_eng = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+28, 150, 200, PREF_ID_SPEECH_ENGINE);
    let _ = spk_eng;
    refill_engine_combo(hwnd, None);
    framework::control(hwnd, instance, &static_class, "Chunk &granularity:", 0, x, y+60, 100, 18, 4736);
    let spk_chunk = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+110, y+58, 150, 200, PREF_ID_SPEECH_CHUNK);
    populate_combo(spk_chunk, &["Sentence", "Character", "Word", "Line", "Paragraph", "Page", "Section"]);
    framework::control(hwnd, instance, &static_class, "&Voice:", 0, x, y+90, 60, 18, 4737);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002, x+70, y+88, 250, 200, PREF_ID_SPEECH_VOICE);
    framework::control(hwnd, instance, &static_class, "&Rate (-50 to +50):", 0, x, y+120, 100, 18, 4738);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, x+110, y+118, 40, 22, PREF_ID_SPEECH_RATE);
    framework::control(hwnd, instance, &static_class, "V&olume (0-100):", 0, x, y+150, 100, 18, 4739);
    framework::control(hwnd, instance, &edit_class, "100", framework::EDIT_STYLE, x+110, y+148, 40, 22, PREF_ID_SPEECH_VOLUME);
    // Where speech plays (stored in the active speech profile, so Speech
    // Settings shows the same choice).
    framework::control(hwnd, instance, &static_class, "Output &device:", 0, x+170, y+150, 85, 18, 4907);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, x+260, y+148, 230, 200, PREF_ID_SPEECH_OUTPUT);
    framework::control(hwnd, instance, &button_class, "Read on &caret move", framework::CHECKBOX_STYLE, x, y+180, 150, 20, PREF_ID_SPEECH_READ_ON_MOVE);
    framework::control(hwnd, instance, &static_class, "Comment feedbac&k:", 0, x+170, y+182, 105, 18, 5347);
    let comment_feedback = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+280, y+178, 160, 200, PREF_ID_COMMENT_FEEDBACK);
    populate_combo(comment_feedback, &COMMENT_FEEDBACK.map(|m| m.1));

    // Real gap closed here - see `PREF_ID_SPEECH_PAUSE_SENTENCE`'s own
    // doc comment. Actually wired into playback (`speech_manager::
    // speak_with_tracking`), unlike C#'s own equivalent fields.
    framework::control(hwnd, instance, &static_class, "Pause after &sentence:", 0, x, y+206, 130, 18, 4901);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, x+140, y+204, 50, 22, PREF_ID_SPEECH_PAUSE_SENTENCE);
    framework::control(hwnd, instance, &static_class, "ms", 0, x+195, y+206, 30, 18, 4902);
    framework::control(hwnd, instance, &button_class, "LFM3 Audio: use the &graphics card", framework::CHECKBOX_STYLE, x+250, y+206, 250, 20, PREF_ID_LFM3_GPU);
    framework::control(hwnd, instance, &static_class, "Pause after p&aragraph:", 0, x, y+232, 130, 18, 4903);
    framework::control(hwnd, instance, &edit_class, "0", framework::EDIT_STYLE, x+140, y+230, 50, 22, PREF_ID_SPEECH_PAUSE_PARAGRAPH);
    framework::control(hwnd, instance, &static_class, "ms", 0, x+195, y+232, 30, 18, 4904);
    framework::control(hwnd, instance, &button_class, "LFM3 Audio: rate &boost (twice as fast)", framework::CHECKBOX_STYLE, x+250, y+232, 250, 20, PREF_ID_LFM3_BOOST);

    // Highlighting group — ported from C#'s "Highlighting" section (real
    // gap: this whole group was previously absent from the Rust page).
    framework::control(hwnd, instance, &static_class, "Highlighting", 0, x, y+270, 200, 18, 4900);
    framework::control(hwnd, instance, &button_class, "Highlight &word", framework::CHECKBOX_STYLE, x, y+296, 130, 20, PREF_ID_SPEECH_HL_WORD);
    framework::control(hwnd, instance, &static_class, "Word colour:", 0, x+140, y+296, 100, 18, 4910);
    framework::control(hwnd, instance, &edit_class, "#FFFF00", framework::EDIT_STYLE, x+245, y+294, 70, 22, PREF_ID_SPEECH_HL_WORD_COLOUR);
    framework::control(hwnd, instance, &button_class, "Highlight sente&nce", framework::CHECKBOX_STYLE, x, y+320, 130, 20, PREF_ID_SPEECH_HL_SENTENCE);
    framework::control(hwnd, instance, &static_class, "Sentence colour:", 0, x+140, y+320, 100, 18, 4911);
    framework::control(hwnd, instance, &edit_class, "#FFF0A0", framework::EDIT_STYLE, x+245, y+318, 70, 22, PREF_ID_SPEECH_HL_SENTENCE_COLOUR);
    framework::control(hwnd, instance, &button_class, "Highlight &paragraph", framework::CHECKBOX_STYLE, x, y+344, 130, 20, PREF_ID_SPEECH_HL_PARAGRAPH);
    framework::control(hwnd, instance, &static_class, "Paragraph colour:", 0, x+140, y+344, 100, 18, 4912);
    framework::control(hwnd, instance, &edit_class, "#E8F4FF", framework::EDIT_STYLE, x+245, y+342, 70, 22, PREF_ID_SPEECH_HL_PARAGRAPH_COLOUR);
    framework::control(hwnd, instance, &button_class, "&Track insertion pointer with speech", framework::CHECKBOX_STYLE, x, y+368, 260, 20, PREF_ID_SPEECH_TRACK_INSERTION);

    // Mathematics: how MathCAT speaks and brailles equations.
    framework::control(hwnd, instance, &static_class, "Mathematics (equations)", 0, x, y+400, 200, 18, 5340);
    framework::control(hwnd, instance, &static_class, "&Math speech style:", 0, x, y+426, 110, 18, 5342);
    let math_style = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+115, y+424, 130, 200, PREF_ID_MATH_STYLE);
    populate_combo(math_style, &MATH_STYLES.map(|m| m.1));
    framework::control(hwnd, instance, &static_class, "&Detail:", 0, x+260, y+426, 50, 18, 5344);
    let math_verbosity = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+315, y+424, 100, 200, PREF_ID_MATH_VERBOSITY);
    populate_combo(math_verbosity, &MATH_VERBOSITY.map(|m| m.1));
    framework::control(hwnd, instance, &static_class, "Math &braille:", 0, x, y+456, 110, 18, 5346);
    let math_braille = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+115, y+454, 220, 200, PREF_ID_MATH_BRAILLE);
    populate_combo(math_braille, &MATH_BRAILLE.map(|m| m.1));
    framework::control(hwnd, instance, &static_class, "Equations in &Word files:", 0, x, y+486, 150, 18, 5350);
    let math_word = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+155, y+484, 200, 200, PREF_ID_MATH_WORD);
    populate_combo(math_word, &MATH_WORD.map(|m| m.1));

    // ── Cloud TTS page ──
    super::cloud_tts_page::create(hwnd, instance, x);

    // ── Effect Presets page ──
    super::effect_presets_page::create(hwnd, instance, x);

    // ── Earcons page ──
    super::earcons_page::create(hwnd, instance, x);

    // ── Keyboard page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Keyboard", 0, x, y, 200, 18, 4743);
    framework::control(hwnd, instance, &static_class, "&Profile:", 0, x, y+30, 60, 18, 4744);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+28, 200, 200, PREF_ID_KB_PROFILE);
    framework::control(hwnd, instance, &static_class, "Use Tools > Keyboard Manager to edit bindings.", 0, x, y+60, 300, 36, 4745);

    // ── Autocorrect page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Autocorrect", 0, x, y, 200, 18, 4746);
    framework::control(hwnd, instance, &button_class, "&Enable autocorrect", framework::CHECKBOX_STYLE, x, y+30, 150, 20, PREF_ID_AC_ENABLED);
    framework::control(hwnd, instance, &button_class, "Correct on &space", framework::CHECKBOX_STYLE, x, y+54, 150, 20, PREF_ID_AC_ON_SPACE);
    framework::control(hwnd, instance, &button_class, "Capitalize se&ntences", framework::CHECKBOX_STYLE, x, y+78, 150, 20, PREF_ID_AC_SENTENCE_CASE);

    // ── API Keys page ──
    super::api_keys_page::create(hwnd, instance, x);

    // ── AI page ──
    // The provider and model most things use, then the settings of one job at a
    // time (chosen in the Job list): its provider and model, whether it runs by
    // default after OCR, and its instructions. Which of the last two a job has
    // is set by `apply_job_visibility`.
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "AI", 0, x, y, 200, 18, 4747);
    framework::control(hwnd, instance, &button_class, "&Enable AI", framework::CHECKBOX_STYLE, x, y+24, 100, 20, PREF_ID_AI_ENABLED);
    framework::control(hwnd, instance, &static_class, "&Provider:", 0, x, y+54, 60, 18, 4748);
    let ai_prov = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+52, 150, 200, PREF_ID_AI_PROVIDER);
    // Shown only while no provider has a key (the key itself is entered on the API Keys page).
    framework::control(hwnd, instance, &static_class, "No AI provider has a key yet. Add one on the API Keys page.", 0, x+110, y+26, 400, 18, 4749);
    framework::control(hwnd, instance, &static_class, "&Model:", 0, x, y+82, 60, 18, 4750);
    framework::control(hwnd, instance, &combobox_class, "", editable_combo_style, x+70, y+78, 200, 200, PREF_ID_AI_MODEL);
    framework::control(hwnd, instance, &button_class, "&Refresh models", framework::PUSHBUTTON_STYLE, x+280, y+78, 100, 22, PREF_ID_AI_REFRESH);
    super::ai_tasks_page::create(hwnd, instance, x, y+112);
    // Per job: run by default after OCR (the first three jobs that follow OCR).
    framework::control(hwnd, instance, &button_class, "Proofread &OCR by default", framework::CHECKBOX_STYLE, x, y+194, 220, 20, PREF_ID_AI_PROOFREAD);
    framework::control(hwnd, instance, &button_class, "Preserve &layout by default", framework::CHECKBOX_STYLE, x, y+194, 220, 20, PREF_ID_AI_LAYOUT);
    framework::control(hwnd, instance, &button_class, "&Describe images by default", framework::CHECKBOX_STYLE, x, y+194, 220, 20, PREF_ID_AI_DESCRIBE);
    framework::control(hwnd, instance, &button_class, "Ask &before sending pictures online", framework::CHECKBOX_STYLE, x+240, y+194, 230, 20, PREF_ID_AI_CONFIRM_SEND);
    // The instructions sent to the AI for the job (were only changeable by editing the settings database).
    framework::control(hwnd, instance, &static_class, "Instructions for this job (&text):", 0, x, y+220, 250, 18, 4913);
    framework::control(hwnd, instance, &button_class, "Reset to defa&ult", framework::PUSHBUTTON_STYLE, x+260, y+216, 110, 22, PREF_ID_AI_PROMPT_RESET);
    let prompt_text = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE | 0x1000 /* ES_WANTRETURN */, x, y+240, 470, 52, PREF_ID_AI_PROMPT_TEXT);
    // Tab leaves the box (it was trapped); Enter still starts a new line.
    framework::release_tab_keep_enter(prompt_text);
    populate_combo(ai_prov, &["OpenAI", "Anthropic", "Gemini", "Mistral", "OpenRouter", "Ollama", "Ollama Cloud", "HuggingFace"]);
    super::provider_account_section::create(hwnd, instance, super::provider_account_section::Section::Ai, x, y+334);

    // ── Advanced page ──
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Advanced", 0, x, y, 200, 18, 4752);
    framework::control(hwnd, instance, &static_class, "Max &recent files:", 0, x, y+30, 100, 18, 4753);
    framework::control(hwnd, instance, &edit_class, "10", framework::EDIT_STYLE, x+110, y+28, 40, 22, PREF_ID_MAX_RECENT);
    framework::control(hwnd, instance, &button_class, "&Backup on save", framework::CHECKBOX_STYLE, x, y+60, 120, 20, PREF_ID_BACKUP_ON_SAVE);
    framework::control(hwnd, instance, &button_class, "&Confirm overwrite", framework::CHECKBOX_STYLE, x, y+84, 120, 20, PREF_ID_CONFIRM_OVERWRITE);
    framework::control(hwnd, instance, &button_class, "&Keep recovery copies of unsaved work", framework::CHECKBOX_STYLE, x, y+108, 300, 20, PREF_ID_RECOVERY_COPIES);
    framework::control(hwnd, instance, &button_class, "Never save a &PDF without tags", framework::CHECKBOX_STYLE, x, y+132, 300, 20, PREF_ID_PDF_STRICT);
    framework::control(hwnd, instance, &button_class, "Check &accessibility before saving or making audio", framework::CHECKBOX_STYLE, x, y+156, 380, 20, PREF_ID_ACCESSIBILITY_GATE);
    framework::control(hwnd, instance, &static_class, "&Log level:", 0, x, y+192, 60, 18, 4754);
    let log_lvl = framework::control(hwnd, instance, &combobox_class, "", combo_style, x+70, y+190, 150, 200, PREF_ID_LOG_LEVEL);
    populate_combo(log_lvl, &["None", "Info", "Debug", "Verbose (I/O)"]);
    framework::control(hwnd, instance, &button_class, "Show the &debug output window", framework::CHECKBOX_STYLE, x, y+224, 240, 20, PREF_ID_DEBUG_CONSOLE);
    framework::control(hwnd, instance, &button_class, "Open &write-protected files as read only", framework::CHECKBOX_STYLE, x, y+248, 330, 20, PREF_ID_OPEN_PROTECTED_RO);
    framework::control(hwnd, instance, &button_class, "Open files from the &internet as read only", framework::CHECKBOX_STYLE, x, y+272, 330, 20, PREF_ID_OPEN_INTERNET_RO);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 540, 652, 90, 24, PREF_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 638, 652, 90, 24, PREF_ID_CLOSE_BTN);
}

fn populate_categories(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_ADDSTRING, LB_SETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), PREF_ID_CATEGORY_LIST) {
            for cat in CATEGORIES {
                let wide = framework::to_wide(cat);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
}

thread_local! {
    /// Parallel to `PREF_ID_SPEECH_ENGINE`'s items: the engine name each
    /// row stands for (`sapi5`, ..., `cloud:<id>` for a provider set up in
    /// Cloud TTS).
    static PREF_ENGINE_IDS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fills the Engine list: the built-in engines, then each cloud provider.
/// `select` is the engine to show as chosen; `None` keeps what is chosen now.
pub(crate) fn refill_engine_combo(hwnd: HWND, select: Option<String>) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL};
    let Ok(combo) = (unsafe { GetDlgItem(Some(hwnd), PREF_ID_SPEECH_ENGINE) }) else { return };
    let keep = select.or_else(|| selected_engine_id(hwnd));
    let mut choices: Vec<(String, String)> = [("sapi5", "SAPI5"), ("winrt", "WinRT"), ("piper", "Piper"), ("kokoro", "Kokoro"), ("supertonic", "Supertonic"), ("neuralvoices", "Neural Voices"), ("lfm3audio", "LFM3 Audio")]
        .into_iter()
        .map(|(id, label)| (id.to_string(), label.to_string()))
        .collect();
    // Installed engine programs from the add-on catalog (Phonon, ...); Kokoro, Piper and Supertonic are above.
    if let Ok(paths) = crate::app_paths_for_dialogs() {
        choices.extend(crate::engine_host::catalog_only_engines(&paths.home_directory.to_string_lossy()));
    }
    choices.extend(crate::cloud_tts::providers().into_iter().map(|p| (p.engine(), format!("Cloud: {}", p.name))));
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (_, label) in &choices {
            let wide = framework::to_wide(label);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        if let Some(index) = keep.and_then(|k| choices.iter().position(|(id, _)| *id == k)) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
    PREF_ENGINE_IDS.with(|c| *c.borrow_mut() = choices.into_iter().map(|(id, _)| id).collect());
}

/// After a cloud provider was added, changed or removed: the Engine list
/// offers the providers, and the Voice list their voices. The chosen engine
/// and voice stay chosen where they still exist.
pub(crate) fn refresh_speech_lists(hwnd: HWND) {
    let voice = selected_voice_id(hwnd);
    refill_engine_combo(hwnd, None);
    populate_voice_combo(hwnd);
    if let Some(v) = voice {
        set_voice_combo_sel_by_id(hwnd, &v);
    }
}

/// The engine name of the chosen row of the Engine list.
fn selected_engine_id(hwnd: HWND) -> Option<String> {
    let sel = get_combo_sel_raw(hwnd, PREF_ID_SPEECH_ENGINE)?;
    PREF_ENGINE_IDS.with(|c| c.borrow().get(sel).cloned())
}

fn get_combo_sel_raw(hwnd: HWND, id: i32) -> Option<usize> {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
    let combo = unsafe { GetDlgItem(Some(hwnd), id) }.ok()?;
    let sel = unsafe { SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 };
    (sel >= 0).then_some(sel as usize)
}

thread_local! {
    /// Parallel to `PREF_ID_SPEECH_VOICE`'s items (index-for-index) - the
    /// real id each row needs `prefs.speech_voice` to hold (SAPI5 token,
    /// WinRT display name, Kokoro voice id - see `speech_manager::
    /// all_voices_flat`'s own doc comment). NOT recovered by parsing the
    /// visible combo text (`language_packs::code_from_combo_label`'s
    /// "last parenthesized group" convention, used elsewhere in this
    /// file): real WinRT neural voice display names routinely contain
    /// their OWN parens (e.g. "Microsoft Aria Online (Natural)"), and
    /// since a WinRT voice's id here just IS its display name, wrapping
    /// it as `combo_label(id, name)` produced strings like `"X (Natural)
    /// (X (Natural))"` where the last paren pair captures a fragment, not
    /// the real id - silently resolving to the wrong voice. An index
    /// lookup sidesteps this regardless of what the display text
    /// contains.
    static PREF_VOICE_IDS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fills `PREF_ID_SPEECH_VOICE` with every voice across every installed
/// engine — real gap closed here (user-reported: "the voice combobox is
/// not populating with voices for the current engine"): the control was
/// created but nothing ever called `CB_ADDSTRING` on it.
fn populate_voice_combo(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_RESETCONTENT};
        let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_SPEECH_VOICE) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        PREF_VOICE_IDS.with(|c| c.borrow_mut().clear());
        for (name, id) in crate::speech_manager::all_voices_flat() {
            let wide = framework::to_wide(&name);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            PREF_VOICE_IDS.with(|c| c.borrow_mut().push(id));
        }
    }
}

/// Selects the combo row whose real id (per `PREF_VOICE_IDS`) matches
/// `id`, or leaves the current selection alone if nothing matches (e.g. a
/// saved voice that's no longer installed) - same "leave as-is" fallback
/// `set_combo_sel_by_code`/`set_combo_sel_by_text` already use elsewhere
/// in this file.
fn set_voice_combo_sel_by_id(hwnd: HWND, id: &str) {
    if id.is_empty() { return; }
    let Some(index) = PREF_VOICE_IDS.with(|c| c.borrow().iter().position(|v| v == id)) else { return };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_SPEECH_VOICE) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
}

/// Real id (per `PREF_VOICE_IDS`) for whichever row is currently
/// selected in `PREF_ID_SPEECH_VOICE`, or `None` if nothing's selected.
fn selected_voice_id(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let combo = GetDlgItem(Some(hwnd), PREF_ID_SPEECH_VOICE).ok()?;
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { return None; }
        PREF_VOICE_IDS.with(|c| c.borrow().get(sel as usize).cloned())
    }
}

fn show_page(hwnd: HWND, page_idx: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, ShowWindow, SW_HIDE, SW_SHOW};
        for (i, &ids) in PAGE_IDS.iter().enumerate() {
            let show = i == page_idx;
            for &id in ids {
                if let Ok(child) = GetDlgItem(Some(hwnd), id) {
                    let _ = ShowWindow(child, if show { SW_SHOW } else { SW_HIDE });
                }
            }
        }
    }
    if page_idx == EFFECT_PRESETS_PAGE {
        super::effect_presets_page::on_shown(hwnd);
    }
    if page_idx == AI_PAGE {
        apply_job_visibility(hwnd, super::ai_tasks_page::current_job());
        // The note about having no provider shows only on this page.
        let chosen = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
        refill_ai_provider_combo(hwnd, Some(chosen));
    }
}

fn load_all_settings(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    super::effect_presets_page::load(hwnd);
    super::earcons_page::load(hwnd);
    super::ai_tasks_page::load(hwnd);
    super::cloud_tts_page::load(hwnd);
    // General
    set_text(hwnd, PREF_ID_ZOOM_BOX, &db.get_setting_int("prefs.zoom", 100).to_string());
    set_text(hwnd, PREF_ID_LINES_BOX, &db.get_setting_int("prefs.lines_per_scroll", 3).to_string());
    set_check(hwnd, PREF_ID_AUTOSAVE_CHECK, db.get_setting_bool("prefs.autosave", false));
    set_text(hwnd, PREF_ID_AUTOSAVE_MIN, &db.get_setting_int("prefs.autosave_minutes", 5).to_string());
    // Appearance
    let theme = db.get_setting("prefs.theme").unwrap_or_else(|| "system".to_string());
    set_check(hwnd, PREF_ID_THEME_LIGHT, theme == "light");
    set_check(hwnd, PREF_ID_THEME_DARK, theme == "dark");
    set_check(hwnd, PREF_ID_THEME_SYSTEM, theme == "system");
    let tb = db.get_setting("prefs.toolbar_style").unwrap_or_else(|| "both".to_string());
    set_check(hwnd, PREF_ID_TB_ICONS, tb == "icons");
    set_check(hwnd, PREF_ID_TB_TEXT, tb == "text");
    set_check(hwnd, PREF_ID_TB_BOTH, tb == "both");
    set_check(hwnd, PREF_ID_SHOW_STATUSBAR, db.get_setting_bool("prefs.show_statusbar", true));
    // The page sidebar is the page-image panel, whose state is View > Text Only/Image Only/Both.
    set_check(hwnd, PREF_ID_SHOW_SIDEBAR, db.get_setting("prefs.page_view_mode").is_some_and(|m| m != "text"));
    // Languages
    set_combo_sel_by_text(hwnd, PREF_ID_DOC_LANG_COMBO, &db.get_setting("prefs.doc_language").unwrap_or_else(|| "en".to_string()));
    set_combo_sel(hwnd, PREF_ID_DOC_DIR_COMBO, if db.get_setting("prefs.doc_direction").as_deref() == Some("rtl") { 1 } else { 0 });
    // Spelling
    set_combo_sel_by_text(hwnd, PREF_ID_SPELL_LANG_COMBO, &db.get_setting("prefs.spell_lang").unwrap_or_else(|| "en".to_string()));
    set_check(hwnd, PREF_ID_SPELL_AS_YOU_TYPE, db.get_setting_bool("prefs.spell_as_you_type", false));
    // Grammar
    set_check(hwnd, PREF_ID_GRAMMAR_ENABLED, db.get_setting_bool("prefs.grammar_enabled", false));
    set_text(hwnd, PREF_ID_LT_HOST, &db.get_setting("prefs.lt_host").unwrap_or_else(|| "localhost".to_string()));
    set_text(hwnd, PREF_ID_LT_PORT, &db.get_setting("prefs.lt_port").unwrap_or_else(|| "8081".to_string()));
    // OCR
    set_combo_sel_by_text(hwnd, PREF_ID_OCR_ENGINE_COMBO, &db.get_setting("prefs.ocr_engine").unwrap_or_else(|| "windows".to_string()));
    repopulate_ocr_lang_combo(hwnd, PREF_ID_OCR_LANG_COMBO, ocr_engine_label_for_lang_lookup(hwnd, PREF_ID_OCR_ENGINE_COMBO));
    set_combo_sel_by_code(hwnd, PREF_ID_OCR_LANG_COMBO, &db.get_setting("prefs.ocr_lang").unwrap_or_else(|| "en".to_string()));
    // Cloud OCR
    set_text(hwnd, PREF_ID_MISTRAL_MODEL, &crate::ocr_cloud::normalize_mistral_ocr_model(&db.get_setting("prefs.ocr_mistral_model").unwrap_or_default()));
    // Scanning
    set_combo_sel_by_text(hwnd, PREF_ID_SCAN_DRIVER, &db.get_setting("prefs.scan_driver").unwrap_or_else(|| "all scanners (recommended)".to_string()));
    set_check(hwnd, PREF_ID_SCAN_TWAIN, db.get_setting_bool("prefs.list_twain", false));
    set_combo_sel(hwnd, PREF_ID_SCAN_OPERATION, match db.get_setting("prefs.scan_operation").as_deref() { Some("scan") => 0, Some("ocr") => 2, _ => 1 });
    set_text(hwnd, PREF_ID_SCAN_DPI, &db.get_setting_int("prefs.scan_dpi", 300).to_string());
    set_combo_sel_by_text(hwnd, PREF_ID_SCAN_COLOR, &db.get_setting("prefs.scan_color_mode").unwrap_or_else(|| "grayscale".to_string()));
    set_combo_sel_by_text(hwnd, PREF_ID_SCAN_MODE, &db.get_setting("prefs.scan_mode").unwrap_or_else(|| "single".to_string()));
    set_combo_sel_by_text(hwnd, PREF_ID_SCAN_INSERT, &db.get_setting("prefs.scan_insert_pos").unwrap_or_else(|| "after".to_string()));
    set_combo_sel(hwnd, PREF_ID_SCAN_DEST, if db.get_setting("prefs.scan_destination").as_deref() == Some("new") { 1 } else { 0 });
    set_combo_sel_by_text(hwnd, PREF_ID_SCAN_OCR_ENGINE, &db.get_setting("prefs.scan_ocr_engine").unwrap_or_else(|| "windows".to_string()));
    repopulate_ocr_lang_combo(hwnd, PREF_ID_SCAN_OCR_LANG, ocr_engine_label_for_lang_lookup(hwnd, PREF_ID_SCAN_OCR_ENGINE));
    set_combo_sel_by_code(hwnd, PREF_ID_SCAN_OCR_LANG, &db.get_setting("prefs.scan_ocr_lang").unwrap_or_else(|| "en".to_string()));
    set_check(hwnd, PREF_ID_SCAN_BACKGROUND, db.get_setting_bool("prefs.scan_background", false));
    set_check(hwnd, PREF_ID_SCAN_DUPLEX, db.get_setting_bool("prefs.scan_duplex", false));
    set_check(hwnd, PREF_ID_SCAN_CODES, db.get_setting_bool("prefs.read_codes", true));
    set_check(hwnd, PREF_ID_SCAN_PREVIEW, db.get_setting_bool("prefs.scan_preview", true));
    set_text(hwnd, PREF_ID_SCAN_MAX_ADF, &db.get_setting_int("prefs.scan_max_adf_pages", 50).to_string());
    for (i, (key, _)) in crate::image_processing::OPTIONS.iter().enumerate() {
        set_check(hwnd, PREF_ID_SCAN_CLEANUP_FIRST + i as i32, db.get_setting_bool(key, false));
    }
    // Speech
    refill_engine_combo(hwnd, Some(db.get_setting("prefs.speech_engine").unwrap_or_else(|| "sapi5".to_string()).to_lowercase()));
    // Stored as Speech Settings (and the C# app) store it - the numeric tag
    // - but older builds saved the name, so both are understood.
    let chunk = db.get_setting("prefs.speech_chunk_granularity").unwrap_or_default().trim().to_lowercase();
    let chunk_index = CHUNK_TAGS
        .iter()
        .position(|(tag, name)| chunk == tag.to_string() || chunk == *name)
        .unwrap_or(0);
    set_combo_sel(hwnd, PREF_ID_SPEECH_CHUNK, chunk_index);
    populate_voice_combo(hwnd);
    set_voice_combo_sel_by_id(hwnd, &db.get_setting("prefs.speech_voice").unwrap_or_default());
    set_text(hwnd, PREF_ID_SPEECH_RATE, &db.get_setting_int("prefs.speech_rate", 0).to_string());
    set_text(hwnd, PREF_ID_SPEECH_VOLUME, &db.get_setting_int("prefs.speech_volume", 100).to_string());
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_SPEECH_OUTPUT) {
            super::output_device::fill(combo, crate::active_speech_output_device().as_deref());
        }
    }
    set_check(hwnd, PREF_ID_SPEECH_READ_ON_MOVE, db.get_setting_bool("prefs.speech_read_on_move", false));
    set_check(hwnd, PREF_ID_LFM3_GPU, db.get_setting_bool("prefs.lfm3_use_gpu", true));
    set_check(hwnd, PREF_ID_LFM3_BOOST, db.get_setting_bool("prefs.lfm3_rate_boost", false));
    set_text(hwnd, PREF_ID_SPEECH_PAUSE_SENTENCE, &db.get_setting_int("prefs.speech_pause_sentence", 0).to_string());
    set_text(hwnd, PREF_ID_SPEECH_PAUSE_PARAGRAPH, &db.get_setting_int("prefs.speech_pause_paragraph", 0).to_string());
    set_check(hwnd, PREF_ID_SPEECH_HL_WORD, db.get_setting_bool("prefs.speech_highlight_word", true));
    set_text(hwnd, PREF_ID_SPEECH_HL_WORD_COLOUR, &db.get_setting("prefs.speech_highlight_word_colour").unwrap_or_else(|| "#FFFF00".to_string()));
    set_check(hwnd, PREF_ID_SPEECH_HL_SENTENCE, db.get_setting_bool("prefs.speech_highlight_sentence", false));
    set_text(hwnd, PREF_ID_SPEECH_HL_SENTENCE_COLOUR, &db.get_setting("prefs.speech_highlight_sentence_colour").unwrap_or_else(|| "#FFF0A0".to_string()));
    set_check(hwnd, PREF_ID_SPEECH_HL_PARAGRAPH, db.get_setting_bool("prefs.speech_highlight_paragraph", false));
    set_text(hwnd, PREF_ID_SPEECH_HL_PARAGRAPH_COLOUR, &db.get_setting("prefs.speech_highlight_paragraph_colour").unwrap_or_else(|| "#E8F4FF".to_string()));
    set_check(hwnd, PREF_ID_SPEECH_TRACK_INSERTION, db.get_setting_bool("prefs.speech_track_insertion", true));
    let math_index = |key: &str, options: &[(&str, &str)]| {
        let saved = db.get_setting(key).unwrap_or_default();
        options.iter().position(|(v, _)| *v == saved).unwrap_or(if options.len() == 3 && key.ends_with("verbosity") { 1 } else { 0 })
    };
    set_combo_sel(hwnd, PREF_ID_MATH_STYLE, math_index("prefs.math_speech_style", &MATH_STYLES));
    set_combo_sel(hwnd, PREF_ID_MATH_VERBOSITY, math_index("prefs.math_verbosity", &MATH_VERBOSITY));
    set_combo_sel(hwnd, PREF_ID_MATH_BRAILLE, math_index("prefs.math_braille_code", &MATH_BRAILLE));
    set_combo_sel(hwnd, PREF_ID_MATH_WORD, math_index("prefs.math_word_format", &MATH_WORD));
    set_combo_sel(hwnd, PREF_ID_COMMENT_FEEDBACK, math_index("prefs.comment_feedback", &COMMENT_FEEDBACK));
    // Keyboard - real gap fixed: this combo was created but never
    // populated/selected/saved, a permanently-empty dropdown sitting right
    // above a label pointing at the real picker in Tools > Keyboard
    // Manager. Now a genuine second way to switch the active profile,
    // populated/selected exactly like Keyboard Manager's own
    // `populate_profiles` does.
    populate_kb_profile_combo(hwnd, &db);
    // Autocorrect
    // Defaults match the C# original (`PreferencesDialog.xaml.cs`) and the
    // cached fallbacks `reload_autocorrect_settings` uses - was `false`
    // for all three here, silently mismatched from the app's real
    // behavior default of "autocorrect on, triggers on space".
    set_check(hwnd, PREF_ID_AC_ENABLED, db.get_setting_bool("prefs.autocorrect_enabled", true));
    set_check(hwnd, PREF_ID_AC_ON_SPACE, db.get_setting_bool("prefs.autocorrect_on_space", true));
    set_check(hwnd, PREF_ID_AC_SENTENCE_CASE, db.get_setting_bool("prefs.autocorrect_sentence_case", false));
    // AI
    set_check(hwnd, PREF_ID_AI_ENABLED, db.get_setting_bool("prefs.ai_enabled", false));
    crate::api_keys::migrate(&db);
    super::api_keys_page::load(hwnd);
    // Only the providers that have a key are offered; the saved one if it is among them.
    let saved_provider_key = refill_ai_provider_combo(hwnd, db.get_setting("prefs.ai_provider"));
    AI_CURRENT_PROVIDER_KEY.with(|c| *c.borrow_mut() = saved_provider_key.clone());
    // Each provider remembers its own model; `prefs.ai_model` (the current
    // provider's, read everywhere else) is the fallback for settings saved
    // before models were kept per provider.
    let saved_model = db.get_setting(&format!("prefs.ai_model_{saved_provider_key}")).filter(|m| !m.is_empty()).or_else(|| db.get_setting("prefs.ai_model"));
    set_text(hwnd, PREF_ID_AI_MODEL, &saved_model.unwrap_or_default());
    set_check(hwnd, PREF_ID_AI_PROOFREAD, db.get_setting_bool("prefs.ai_proofread_ocr_default", false));
    set_check(hwnd, PREF_ID_AI_CONFIRM_SEND, db.get_setting_bool(crate::send_review::SETTING, true));
    set_check(hwnd, PREF_ID_AI_LAYOUT, db.get_setting_bool("prefs.ai_preserve_layout_default", false));
    set_check(hwnd, PREF_ID_AI_DESCRIBE, db.get_setting_bool("prefs.ai_describe_images_default", false));
    let prompts: Vec<String> = ai_prompts()
        .iter()
        .map(|(_, key, default)| db.get_setting(key).filter(|p| !p.trim().is_empty()).unwrap_or_else(|| default.to_string()))
        .collect();
    AI_PROMPT_EDITS.with(|e| *e.borrow_mut() = prompts);
    // The first job's own settings (the instructions and default it has, if any).
    show_prompt(hwnd, 0);
    job_changed(hwnd, super::ai_tasks_page::current_job());
    // Advanced
    set_text(hwnd, PREF_ID_MAX_RECENT, &db.get_setting_int("prefs.max_recent_files", 10).to_string());
    set_check(hwnd, PREF_ID_BACKUP_ON_SAVE, db.get_setting_bool("prefs.backup_on_save", false));
    set_check(hwnd, PREF_ID_OPEN_PROTECTED_RO, db.get_setting_bool("prefs.open_protected_read_only", true));
    set_check(hwnd, PREF_ID_OPEN_INTERNET_RO, db.get_setting_bool("prefs.open_internet_read_only", false));
    set_check(hwnd, PREF_ID_ACCESSIBILITY_GATE, db.get_setting_bool("prefs.check_accessibility_before_save", true));
    set_check(hwnd, PREF_ID_RECOVERY_COPIES, db.get_setting_bool("prefs.recovery_copies", true));
    set_check(hwnd, PREF_ID_PDF_STRICT, db.get_setting_bool("prefs.pdf_strict_accessible", false));
    set_check(hwnd, PREF_ID_CONFIRM_OVERWRITE, db.get_setting_bool("prefs.confirm_overwrite", true));
    set_combo_sel(hwnd, PREF_ID_LOG_LEVEL, match db.get_setting("prefs.log_level").as_deref() { Some("debug") => 2, Some("verbose") | Some("io") => 3, Some("info") => 1, _ => 0 });
    set_check(hwnd, PREF_ID_DEBUG_CONSOLE, db.get_setting_bool(crate::debug_console::SETTING, false));
    // Account and limits (Cloud OCR and AI pages)
    let ai_key = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
    super::provider_account_section::load(hwnd, &ai_key);
    super::provider_account_section::refresh_price(hwnd, &ai_key, &get_text(hwnd, PREF_ID_AI_MODEL));
}

fn save_all_settings(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    super::ai_tasks_page::save(hwnd);
    // General
    if let Ok(v) = get_text(hwnd, PREF_ID_ZOOM_BOX).parse::<i32>() { let _ = db.set_setting_int("prefs.zoom", v); }
    if let Ok(v) = get_text(hwnd, PREF_ID_LINES_BOX).parse::<i32>() { let _ = db.set_setting_int("prefs.lines_per_scroll", v); }
    let _ = db.set_setting_bool("prefs.autosave", get_check(hwnd, PREF_ID_AUTOSAVE_CHECK));
    if let Ok(v) = get_text(hwnd, PREF_ID_AUTOSAVE_MIN).parse::<i32>() { let _ = db.set_setting_int("prefs.autosave_minutes", v); }
    // Appearance
    let theme = if get_check(hwnd, PREF_ID_THEME_LIGHT) { "light" } else if get_check(hwnd, PREF_ID_THEME_DARK) { "dark" } else { "system" };
    let _ = db.set_setting("prefs.theme", theme);
    let tb = if get_check(hwnd, PREF_ID_TB_ICONS) { "icons" } else if get_check(hwnd, PREF_ID_TB_TEXT) { "text" } else { "both" };
    let _ = db.set_setting("prefs.toolbar_style", tb);
    let _ = db.set_setting_bool("prefs.show_statusbar", get_check(hwnd, PREF_ID_SHOW_STATUSBAR));
    crate::apply_status_bar_preference(get_check(hwnd, PREF_ID_SHOW_STATUSBAR));
    crate::apply_page_sidebar_preference(get_check(hwnd, PREF_ID_SHOW_SIDEBAR));
    // Languages
    let _ = db.set_setting("prefs.doc_language", &get_combo_text(hwnd, PREF_ID_DOC_LANG_COMBO));
    let _ = db.set_setting("prefs.doc_direction", if get_combo_sel(hwnd, PREF_ID_DOC_DIR_COMBO) == 1 { "rtl" } else { "ltr" });
    // Spelling
    let _ = db.set_setting("prefs.spell_lang", &get_combo_text(hwnd, PREF_ID_SPELL_LANG_COMBO));
    let _ = db.set_setting_bool("prefs.spell_as_you_type", get_check(hwnd, PREF_ID_SPELL_AS_YOU_TYPE));
    // Grammar
    let _ = db.set_setting_bool("prefs.grammar_enabled", get_check(hwnd, PREF_ID_GRAMMAR_ENABLED));
    let _ = db.set_setting("prefs.lt_host", &get_text(hwnd, PREF_ID_LT_HOST));
    let _ = db.set_setting("prefs.lt_port", &get_text(hwnd, PREF_ID_LT_PORT));
    // OCR
    let _ = db.set_setting("prefs.ocr_engine", &get_combo_text(hwnd, PREF_ID_OCR_ENGINE_COMBO).to_lowercase());
    let _ = db.set_setting("prefs.ocr_lang", &crate::language_packs::code_from_combo_label(&get_combo_text(hwnd, PREF_ID_OCR_LANG_COMBO)));
    // Cloud OCR
    let _ = db.set_setting("prefs.ocr_mistral_model", &crate::ocr_cloud::normalize_mistral_ocr_model(&get_text(hwnd, PREF_ID_MISTRAL_MODEL)));
    // Scanning
    let _ = db.set_setting("prefs.scan_driver", &get_combo_text(hwnd, PREF_ID_SCAN_DRIVER).to_lowercase());
    let op = get_combo_sel(hwnd, PREF_ID_SCAN_OPERATION);
    let _ = db.set_setting("prefs.scan_operation", match op { 0 => "scan", 2 => "ocr", _ => "scan-ocr" });
    if let Ok(v) = get_text(hwnd, PREF_ID_SCAN_DPI).parse::<i32>() { let _ = db.set_setting_int("prefs.scan_dpi", v); }
    let _ = db.set_setting("prefs.scan_color_mode", &get_combo_text(hwnd, PREF_ID_SCAN_COLOR).to_lowercase());
    let _ = db.set_setting("prefs.scan_mode", &get_combo_text(hwnd, PREF_ID_SCAN_MODE).to_lowercase());
    let _ = db.set_setting("prefs.scan_insert_pos", &get_combo_text(hwnd, PREF_ID_SCAN_INSERT).to_lowercase());
    let _ = db.set_setting("prefs.scan_destination", if get_combo_sel(hwnd, PREF_ID_SCAN_DEST) == 1 { "new" } else { "current" });
    let _ = db.set_setting("prefs.scan_ocr_engine", &get_combo_text(hwnd, PREF_ID_SCAN_OCR_ENGINE).to_lowercase());
    let _ = db.set_setting("prefs.scan_ocr_lang", &crate::language_packs::code_from_combo_label(&get_combo_text(hwnd, PREF_ID_SCAN_OCR_LANG)));
    let _ = db.set_setting_bool("prefs.scan_background", get_check(hwnd, PREF_ID_SCAN_BACKGROUND));
    let _ = db.set_setting_bool("prefs.scan_duplex", get_check(hwnd, PREF_ID_SCAN_DUPLEX));
    let _ = db.set_setting_bool("prefs.read_codes", get_check(hwnd, PREF_ID_SCAN_CODES));
    let _ = db.set_setting_bool("prefs.list_twain", get_check(hwnd, PREF_ID_SCAN_TWAIN));
    let _ = db.set_setting_bool("prefs.scan_preview", get_check(hwnd, PREF_ID_SCAN_PREVIEW));
    if let Ok(v) = get_text(hwnd, PREF_ID_SCAN_MAX_ADF).parse::<i32>() { let _ = db.set_setting_int("prefs.scan_max_adf_pages", v); }
    for (i, (key, _)) in crate::image_processing::OPTIONS.iter().enumerate() {
        let _ = db.set_setting_bool(key, get_check(hwnd, PREF_ID_SCAN_CLEANUP_FIRST + i as i32));
    }
    // Speech
    if let Some(engine) = selected_engine_id(hwnd) {
        let _ = db.set_setting("prefs.speech_engine", &engine);
    }
    let _ = db.set_setting_int("prefs.speech_chunk_granularity", CHUNK_TAGS.get(get_combo_sel(hwnd, PREF_ID_SPEECH_CHUNK)).map_or(4, |t| t.0));
    if let Some(voice_id) = selected_voice_id(hwnd) {
        let _ = db.set_setting("prefs.speech_voice", &voice_id);
        crate::apply_saved_speech_voice_to_live_instance(&voice_id);
    }
    // Applied at once (they used to be saved but only used after a restart),
    // and kept in the active speech profile too.
    let rate = get_text(hwnd, PREF_ID_SPEECH_RATE).trim().parse::<i32>().map(|v| v.clamp(-50, 50)).unwrap_or_else(|_| crate::speech_manager::SPEECH_RATE.get());
    let volume = get_text(hwnd, PREF_ID_SPEECH_VOLUME).trim().parse::<i32>().map(|v| v.clamp(0, 100)).unwrap_or_else(|_| crate::speech_manager::SPEECH_VOLUME.get());
    crate::speech_manager::set_rate(rate);
    crate::speech_manager::set_volume(volume);
    let output = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        GetDlgItem(Some(hwnd), PREF_ID_SPEECH_OUTPUT).ok().map(super::output_device::selected)
    };
    if let Some(output) = output {
        if let Ok(Some(mut profile)) = db.get_active_speech_profile() {
            if profile.output_device_id != output {
                profile.output_device_id = output.clone();
                let _ = db.upsert_speech_profile(&profile);
            }
        }
        crate::apply_speech_output_device(output.as_deref());
    }
    let _ = db.set_setting_bool("prefs.speech_read_on_move", get_check(hwnd, PREF_ID_SPEECH_READ_ON_MOVE));
    let _ = db.set_setting_bool("prefs.lfm3_use_gpu", get_check(hwnd, PREF_ID_LFM3_GPU));
    let _ = db.set_setting_bool("prefs.lfm3_rate_boost", get_check(hwnd, PREF_ID_LFM3_BOOST));
    if let Ok(v) = get_text(hwnd, PREF_ID_SPEECH_PAUSE_SENTENCE).trim().parse::<i32>() { let _ = db.set_setting_int("prefs.speech_pause_sentence", v.max(0)); }
    if let Ok(v) = get_text(hwnd, PREF_ID_SPEECH_PAUSE_PARAGRAPH).trim().parse::<i32>() { let _ = db.set_setting_int("prefs.speech_pause_paragraph", v.max(0)); }
    let _ = db.set_setting_bool("prefs.speech_highlight_word", get_check(hwnd, PREF_ID_SPEECH_HL_WORD));
    let _ = db.set_setting("prefs.speech_highlight_word_colour", get_text(hwnd, PREF_ID_SPEECH_HL_WORD_COLOUR).trim());
    let _ = db.set_setting_bool("prefs.speech_highlight_sentence", get_check(hwnd, PREF_ID_SPEECH_HL_SENTENCE));
    let _ = db.set_setting("prefs.speech_highlight_sentence_colour", get_text(hwnd, PREF_ID_SPEECH_HL_SENTENCE_COLOUR).trim());
    let _ = db.set_setting_bool("prefs.speech_highlight_paragraph", get_check(hwnd, PREF_ID_SPEECH_HL_PARAGRAPH));
    let _ = db.set_setting("prefs.speech_highlight_paragraph_colour", get_text(hwnd, PREF_ID_SPEECH_HL_PARAGRAPH_COLOUR).trim());
    let _ = db.set_setting_bool("prefs.speech_track_insertion", get_check(hwnd, PREF_ID_SPEECH_TRACK_INSERTION));
    if let Some((v, _)) = MATH_STYLES.get(get_combo_sel(hwnd, PREF_ID_MATH_STYLE)) {
        let _ = db.set_setting("prefs.math_speech_style", v);
    }
    if let Some((v, _)) = MATH_VERBOSITY.get(get_combo_sel(hwnd, PREF_ID_MATH_VERBOSITY)) {
        let _ = db.set_setting("prefs.math_verbosity", v);
    }
    if let Some((v, _)) = MATH_BRAILLE.get(get_combo_sel(hwnd, PREF_ID_MATH_BRAILLE)) {
        let _ = db.set_setting("prefs.math_braille_code", v);
    }
    if let Some((v, _)) = MATH_WORD.get(get_combo_sel(hwnd, PREF_ID_MATH_WORD)) {
        let _ = db.set_setting("prefs.math_word_format", v);
        scanmaster_core::unicodemath::set_word_linear(*v == "linear");
    }
    if let Some((v, _)) = COMMENT_FEEDBACK.get(get_combo_sel(hwnd, PREF_ID_COMMENT_FEEDBACK)) {
        let _ = db.set_setting("prefs.comment_feedback", v);
        crate::comment_feedback::reload_mode();
    }
    super::earcons_page::save(hwnd, &db);
    // Keyboard
    if let Ok(profiles) = db.get_keyboard_profiles() {
        let idx = get_combo_sel(hwnd, PREF_ID_KB_PROFILE);
        if let Some(p) = profiles.get(idx) {
            let _ = db.set_active_profile_id(p.id);
        }
    }
    // Autocorrect
    let _ = db.set_setting_bool("prefs.autocorrect_enabled", get_check(hwnd, PREF_ID_AC_ENABLED));
    let _ = db.set_setting_bool("prefs.autocorrect_on_space", get_check(hwnd, PREF_ID_AC_ON_SPACE));
    let _ = db.set_setting_bool("prefs.autocorrect_sentence_case", get_check(hwnd, PREF_ID_AC_SENTENCE_CASE));
    // AI
    let _ = db.set_setting_bool("prefs.ai_enabled", get_check(hwnd, PREF_ID_AI_ENABLED));
    // With no provider keyed there is nothing chosen to save.
    let ai_provider_key = ai_provider_key_from_display(&get_combo_text(hwnd, PREF_ID_AI_PROVIDER));
    if !ai_provider_key.is_empty() {
        let _ = db.set_setting("prefs.ai_provider", &ai_provider_key);
        let ai_model = typed_ai_model(hwnd);
        let _ = db.set_setting("prefs.ai_model", &ai_model);
        let _ = db.set_setting(&format!("prefs.ai_model_{ai_provider_key}"), &ai_model);
    }
    let _ = db.set_setting_bool("prefs.ai_proofread_ocr_default", get_check(hwnd, PREF_ID_AI_PROOFREAD));
    let _ = db.set_setting_bool(crate::send_review::SETTING, get_check(hwnd, PREF_ID_AI_CONFIRM_SEND));
    let _ = db.set_setting_bool("prefs.ai_preserve_layout_default", get_check(hwnd, PREF_ID_AI_LAYOUT));
    let _ = db.set_setting_bool("prefs.ai_describe_images_default", get_check(hwnd, PREF_ID_AI_DESCRIBE));
    stash_shown_prompt(hwnd);
    let edits = AI_PROMPT_EDITS.with(|e| e.borrow().clone());
    for ((_, key, default), text) in ai_prompts().iter().zip(&edits) {
        // Unchanged (or emptied) = the default, so a later default update applies.
        let custom = text.trim() != default.trim() && !text.trim().is_empty();
        let _ = db.set_setting(key, if custom { text.as_str() } else { "" });
    }
    // Advanced
    if let Ok(v) = get_text(hwnd, PREF_ID_MAX_RECENT).parse::<i32>() { let _ = db.set_setting_int("prefs.max_recent_files", v); }
    let _ = db.set_setting_bool("prefs.backup_on_save", get_check(hwnd, PREF_ID_BACKUP_ON_SAVE));
    let _ = db.set_setting_bool("prefs.open_protected_read_only", get_check(hwnd, PREF_ID_OPEN_PROTECTED_RO));
    let _ = db.set_setting_bool("prefs.open_internet_read_only", get_check(hwnd, PREF_ID_OPEN_INTERNET_RO));
    let _ = db.set_setting_bool("prefs.check_accessibility_before_save", get_check(hwnd, PREF_ID_ACCESSIBILITY_GATE));
    let _ = db.set_setting_bool("prefs.pdf_strict_accessible", get_check(hwnd, PREF_ID_PDF_STRICT));
    let recovery = get_check(hwnd, PREF_ID_RECOVERY_COPIES);
    let _ = db.set_setting_bool("prefs.recovery_copies", recovery);
    if !recovery {
        // Switched off: the copies already made go too.
        crate::clear_recovery_copies();
    }
    let _ = db.set_setting_bool("prefs.confirm_overwrite", get_check(hwnd, PREF_ID_CONFIRM_OVERWRITE));
    let lvl = get_combo_sel(hwnd, PREF_ID_LOG_LEVEL);
    let _ = db.set_setting("prefs.log_level", match lvl { 2 => "debug", 3 => "verbose", 1 => "info", _ => "none" });
    let show_console = get_check(hwnd, PREF_ID_DEBUG_CONSOLE);
    let _ = db.set_setting_bool(crate::debug_console::SETTING, show_console);
    crate::debug_console::apply(show_console);

    // Push the just-saved live-editor-affecting preferences into the real
    // editor immediately, matching how `dialogs::autocorrect` already
    // does this for its own settings - without this, a saved preference
    // only takes effect on next app restart.
    super::provider_account_section::save(hwnd, &db);
    crate::reload_live_spell_check();
    crate::reload_autocorrect_settings();
    crate::reload_autosave_settings();
    crate::reload_speech_track_insertion();
    crate::apply_lines_per_scroll();
    crate::apply_toolbar_style();
    crate::apply_theme();
}

unsafe extern "system" fn preferences_wndproc(
    hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            if super::api_keys_page::on_command(hwnd, id, code) {
                return LRESULT(0);
            }
            if super::cloud_tts_page::on_command(hwnd, id, code) {
                return LRESULT(0);
            }
            if super::ai_tasks_page::on_command(hwnd, id, code) {
                return LRESULT(0);
            }
            if super::effect_presets_page::on_command(hwnd, id, code) {
                return LRESULT(0);
            }
            if super::earcons_page::on_command(hwnd, id, code) {
                return LRESULT(0);
            }
            let ai_key = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
            if super::provider_account_section::on_command(hwnd, id, code, &ai_key, &account_credentials) {
                return LRESULT(0);
            }
            match id {
                PREF_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                PREF_ID_OK_BTN => { save_all_settings(hwnd); framework::hide_dialog(hwnd); }
                PREF_ID_CATEGORY_LIST if code == 1 => {
                    let sel = get_list_sel(hwnd, PREF_ID_CATEGORY_LIST);
                    if sel >= 0 { show_page(hwnd, sel as usize); }
                }
                PREF_ID_MANAGE_LANGUAGE_PACKS => {
                    super::language_packs::show_language_packs_dialog(hwnd);
                }
                PREF_ID_AI_PROVIDER if code == 1 /* CBN_SELCHANGE */ => on_ai_provider_changed(hwnd),
                // The model's price follows the model chosen or typed.
                PREF_ID_AI_MODEL if code == 1 /* CBN_SELCHANGE */ || code == 4 /* CBN_KILLFOCUS */ => {
                    let model = if code == 1 { get_combo_text(hwnd, PREF_ID_AI_MODEL) } else { get_text(hwnd, PREF_ID_AI_MODEL) };
                    super::provider_account_section::refresh_price(hwnd, &ai_key, &model);
                }
                PREF_ID_AI_PROMPT_RESET => {
                    let shown = AI_PROMPT_SHOWN.with(std::cell::Cell::get);
                    if let Some((_, _, default)) = ai_prompts().get(shown) {
                        set_text(hwnd, PREF_ID_AI_PROMPT_TEXT, &to_crlf(default));
                        stash_shown_prompt(hwnd);
                    }
                }
                PREF_ID_OCR_ENGINE_COMBO if code == 1 => {
                    repopulate_ocr_lang_combo(hwnd, PREF_ID_OCR_LANG_COMBO, ocr_engine_label_for_lang_lookup(hwnd, PREF_ID_OCR_ENGINE_COMBO));
                }
                PREF_ID_SCAN_OCR_ENGINE if code == 1 => {
                    repopulate_ocr_lang_combo(hwnd, PREF_ID_SCAN_OCR_LANG, ocr_engine_label_for_lang_lookup(hwnd, PREF_ID_SCAN_OCR_ENGINE));
                }
                PREF_ID_MISTRAL_REFRESH => {
                    if MISTRAL_REFRESH_RUNNING.with(std::cell::Cell::get) {
                        return LRESULT(0);
                    }
                    MISTRAL_REFRESH_RUNNING.with(|c| c.set(true));
                    set_enabled(hwnd, PREF_ID_MISTRAL_REFRESH, false);
                    let api_key = crate::preferences_db_for_dialogs().map(|db| crate::api_keys::key_of(&db, "mistral")).unwrap_or_default();
                    let hwnd_raw = hwnd.0 as usize;
                    std::thread::spawn(move || {
                        *PENDING_MISTRAL_MODELS.lock().unwrap() = Some(crate::ocr_cloud::list_mistral_ocr_models(&api_key));
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                Some(HWND(hwnd_raw as *mut _)), PREF_WM_MISTRAL_MODELS_LOADED, WPARAM(0), LPARAM(0),
                            );
                        }
                    });
                }
                PREF_ID_AI_REFRESH => {
                    if AI_REFRESH_RUNNING.with(std::cell::Cell::get) {
                        return LRESULT(0); // already in flight - see PENDING_AI_MODELS' own doc comment
                    }
                    let provider_key = ai_provider_key_from_display(&get_combo_text(hwnd, PREF_ID_AI_PROVIDER));
                    let saved = crate::preferences_db_for_dialogs().map(|db| crate::api_keys::get(&db, &provider_key)).unwrap_or_default();
                    let api_key = saved.key.clone();
                    let model = get_text(hwnd, PREF_ID_AI_MODEL);
                    // Real gap fixed here: only the local Ollama provider's
                    // base URL was ever threaded through anywhere - a
                    // customized Ollama host in the field just below this
                    // one was silently ignored by Refresh, always hitting
                    // whatever `resolve_ollama_base`'s own hardcoded
                    // fallback is instead. Matches `ai_assistant.rs`'s
                    // `do_send` scoping (only local Ollama needs this -
                    // Ollama Cloud has a real default endpoint baked in).
                    let base_url = if provider_key == scanmaster_core::ai::provider_keys::OLLAMA {
                        if saved.host.trim().is_empty() { None } else { Some(saved.host.clone()) }
                    } else {
                        None
                    };
                    if crate::ai_providers::get(&provider_key).is_some() {
                        AI_REFRESH_RUNNING.with(|c| c.set(true));
                        AI_REFRESH_TYPED_MODEL.with(|c| *c.borrow_mut() = model.clone());
                        set_enabled(hwnd, PREF_ID_AI_REFRESH, false);
                        set_text(hwnd, PREF_ID_AI_MODEL, "Loading models…");
                        let hwnd_raw = hwnd.0 as usize;
                        let cfg = scanmaster_core::ai::AiProviderConfig { api_key: if api_key.is_empty() { None } else { Some(api_key) }, base_url, model };
                        // `Box<dyn AiProvider>` isn't `Send` (the trait has no
                        // such bound), so the provider is re-resolved from its
                        // key INSIDE the thread instead of moving the box
                        // across - cheap, `ai_providers::get` just constructs
                        // a small stateless struct.
                        std::thread::spawn(move || {
                            let result = match crate::ai_providers::get(&provider_key) {
                                Some(provider) => provider.list_models(&cfg),
                                None => Err(format!("Unknown AI provider '{provider_key}'.")),
                            };
                            *PENDING_AI_MODELS.lock().unwrap() = Some(result);
                            unsafe {
                                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                                    Some(HWND(hwnd_raw as *mut _)), PREF_WM_AI_MODELS_LOADED, WPARAM(0), LPARAM(0),
                                );
                            }
                        });
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_HSCROLL => {
            if lparam.0 != 0 {
                super::provider_account_section::on_scroll(hwnd, HWND(lparam.0 as *mut _));
            }
            LRESULT(0)
        }
        super::provider_account_section::WM_MODEL_PRICE => {
            super::provider_account_section::on_price(hwnd, &AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone()));
            LRESULT(0)
        }
        super::provider_account_section::WM_ACCOUNT_CHECKED => {
            super::provider_account_section::on_checked(hwnd, &AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone()));
            LRESULT(0)
        }
        PREF_WM_MISTRAL_MODELS_LOADED => {
            MISTRAL_REFRESH_RUNNING.with(|c| c.set(false));
            set_enabled(hwnd, PREF_ID_MISTRAL_REFRESH, true);
            framework::focus_control(hwnd, PREF_ID_MISTRAL_MODEL);
            match PENDING_MISTRAL_MODELS.lock().unwrap().take() {
                Some(Ok(models)) => {
                    let current = crate::ocr_cloud::normalize_mistral_ocr_model(&get_text(hwnd, PREF_ID_MISTRAL_MODEL));
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT};
                        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_MISTRAL_MODEL) {
                            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
                            populate_combo(combo, &models.iter().map(String::as_str).collect::<Vec<_>>());
                        }
                    }
                    // Keep the current choice if this account offers it;
                    // otherwise switch to the first (mistral-ocr-latest).
                    let keep = if models.contains(&current) { current } else { models[0].clone() };
                    set_text(hwnd, PREF_ID_MISTRAL_MODEL, &keep);
                    let _ = crate::show_message_box(hwnd, &format!("Loaded {} Mistral OCR model(s).", models.len()), "Refresh Mistral Models");
                }
                Some(Err(e)) => {
                    let _ = crate::show_message_box(hwnd, &format!("Error: {e}"), "Refresh Mistral Models");
                }
                None => {}
            }
            LRESULT(0)
        }
        super::ai_tasks_page::WM_TASK_MODELS_LOADED => {
            super::ai_tasks_page::on_models_loaded(hwnd);
            LRESULT(0)
        }
        PREF_WM_AI_MODELS_LOADED => {
            AI_REFRESH_RUNNING.with(|c| c.set(false));
            set_enabled(hwnd, PREF_ID_AI_REFRESH, true);
            // Focus goes to the model list (the result), before the message
            // box, which gives focus back to whatever had it when it opened.
            framework::focus_control(hwnd, PREF_ID_AI_MODEL);
            let model = AI_REFRESH_TYPED_MODEL.with(|c| c.borrow().clone());
            match PENDING_AI_MODELS.lock().unwrap().take() {
                Some(Ok(models)) => {
                    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT};
                    unsafe {
                        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_AI_MODEL) {
                            // Reset first - `populate_combo` only appends, and
                            // this handler can run more than once per dialog
                            // session, which would otherwise duplicate every
                            // entry on a second click.
                            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
                            populate_combo(combo, &models.iter().map(|m| m.as_str()).collect::<Vec<_>>());
                        }
                    }
                    // Keep whatever the user already had typed if non-empty
                    // (matches the C# dialog's own `keepText` behavior);
                    // otherwise default to the first fetched model so the
                    // field isn't left blank after a successful fetch.
                    if model.trim().is_empty() {
                        if let Some(first) = models.first() {
                            set_text(hwnd, PREF_ID_AI_MODEL, first);
                        }
                    } else {
                        set_text(hwnd, PREF_ID_AI_MODEL, &model);
                    }
                    let _ = crate::show_message_box(hwnd, &format!("Loaded {} model(s).", models.len()), "Refresh Models");
                }
                Some(Err(e)) => {
                    set_text(hwnd, PREF_ID_AI_MODEL, &model);
                    let _ = crate::show_message_box(hwnd, &format!("Error: {e}"), "Refresh Models");
                }
                None => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Fires when the user picks a different provider in the AI page's combo
/// (BEFORE Save/OK) - real gap this fixes: without this, switching from
/// "OpenAI" to "Anthropic" left whatever was typed in the API key box
/// untouched, so it looked like Anthropic already had a key (actually
/// still OpenAI's, or blank) and, worse, clicking Save would have written
/// that text into the WRONG provider's slot. Saves the just-typed key
/// under the OLD provider immediately (matches the C# dialog's own
/// `Provider_SelectionChanged` - it doesn't wait for OK either, so a key
/// typed then abandoned by switching providers isn't silently lost), then
/// loads whatever the NEW provider already has saved.
fn on_ai_provider_changed(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let old_key = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
    // The model goes with its provider too (it used to be one setting for
    // all of them, so each provider showed the last model chosen anywhere).
    let _ = db.set_setting(&format!("prefs.ai_model_{old_key}"), &typed_ai_model(hwnd));

    let new_key = ai_provider_key_from_display(&get_combo_text(hwnd, PREF_ID_AI_PROVIDER));
    let new_model = db.get_setting(&format!("prefs.ai_model_{new_key}")).unwrap_or_default();
    AI_CURRENT_PROVIDER_KEY.with(|c| *c.borrow_mut() = new_key.clone());
    super::provider_account_section::show(hwnd, super::provider_account_section::Section::Ai, &new_key);

    // Real UX correctness matching the C# dialog's own
    // `OnAiProviderChanged`: a fetched model LIST is provider-specific
    // (OpenAI's model IDs mean nothing to Anthropic) - leaving the old
    // provider's dropdown items in place after switching would let the
    // user pick a model that doesn't exist for the newly selected
    // provider. Then the new provider's own model goes in the box.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT};
        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_AI_MODEL) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
    set_text(hwnd, PREF_ID_AI_MODEL, &new_model);
    super::provider_account_section::refresh_price(hwnd, &new_key, &new_model);
}

/// The prompt (index into `ai_prompts`) a job has, if it has one.
fn prompt_for_job(job: usize) -> Option<usize> {
    use crate::ai_tasks::AiTask;
    match crate::ai_tasks::AiTask::ALL.get(job)? {
        AiTask::Proofread => Some(0),
        AiTask::Layout => Some(1),
        AiTask::Describe => Some(2),
        AiTask::Grammar => Some(3),
        _ => None,
    }
}

/// The "by default" check box a job has, if any.
fn default_checkbox_for_job(job: usize) -> Option<i32> {
    use crate::ai_tasks::AiTask;
    match crate::ai_tasks::AiTask::ALL.get(job)? {
        AiTask::Proofread => Some(PREF_ID_AI_PROOFREAD),
        AiTask::Layout => Some(PREF_ID_AI_LAYOUT),
        AiTask::Describe => Some(PREF_ID_AI_DESCRIBE),
        _ => None,
    }
}

/// Shows the controls the job has: its "by default" box and its instructions.
fn apply_job_visibility(hwnd: HWND, job: usize) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, ShowWindow, SW_HIDE, SW_SHOW};
    let own_checkbox = default_checkbox_for_job(job);
    let has_prompt = prompt_for_job(job).is_some();
    let show = |id: i32, on: bool| unsafe {
        if let Ok(c) = GetDlgItem(Some(hwnd), id) {
            let _ = ShowWindow(c, if on { SW_SHOW } else { SW_HIDE });
        }
    };
    for id in [PREF_ID_AI_PROOFREAD, PREF_ID_AI_LAYOUT, PREF_ID_AI_DESCRIBE] {
        show(id, Some(id) == own_checkbox);
    }
    for id in [4913, PREF_ID_AI_PROMPT_TEXT, PREF_ID_AI_PROMPT_RESET] {
        show(id, has_prompt);
    }
}

/// Another job was chosen in the Job list: its instructions replace the ones
/// shown (what was edited is kept), and only the controls it has are shown.
pub(crate) fn job_changed(hwnd: HWND, job: usize) {
    stash_shown_prompt(hwnd);
    if let Some(index) = prompt_for_job(job) {
        show_prompt(hwnd, index);
    }
    apply_job_visibility(hwnd, job);
}

/// Fills the AI page's Provider list with the providers that have a key, and
/// chooses `select` if it is among them (else the first). Returns the chosen
/// provider's key, or the one asked for when there are none.
fn refill_ai_provider_combo(hwnd: HWND, select: Option<String>) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, IsWindowVisible, SendMessageW, ShowWindow, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL, SW_HIDE, SW_SHOW};
    let configured: Vec<&'static str> = crate::preferences_db_for_dialogs().map(|db| crate::api_keys::configured_ai_providers(&db)).unwrap_or_default();
    let wanted = select.unwrap_or_default();
    let index = configured.iter().position(|k| k.eq_ignore_ascii_case(&wanted)).unwrap_or(0);
    unsafe {
        if let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_AI_PROVIDER) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
            for key in &configured {
                let w = framework::to_wide(ai_provider_display_from_key(key));
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
            }
            if !configured.is_empty() {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None);
            }
        }
        // The note shows only while there is nothing to choose (and the AI page is the one showing).
        if let Ok(note) = GetDlgItem(Some(hwnd), 4749) {
            let on_ai_page = GetDlgItem(Some(hwnd), PREF_ID_AI_PROVIDER).is_ok_and(|c| IsWindowVisible(c).as_bool());
            let _ = ShowWindow(note, if configured.is_empty() && on_ai_page { SW_SHOW } else { SW_HIDE });
        }
    }
    for id in [PREF_ID_AI_PROVIDER, PREF_ID_AI_MODEL, PREF_ID_AI_REFRESH] {
        set_enabled(hwnd, id, !configured.is_empty());
    }
    configured.get(index).map(|k| k.to_string()).unwrap_or(wanted)
}

/// After a key was added, changed or removed on the API Keys page: the pages
/// that offer providers follow.
pub(crate) fn keys_changed(hwnd: HWND) {
    // AI page: the providers with a key; if the one in use went (or the first arrived), switch over.
    let current = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
    let chosen = refill_ai_provider_combo(hwnd, Some(current.clone()));
    if chosen != current {
        on_ai_provider_changed(hwnd);
    } else {
        let model = typed_ai_model(hwnd);
        super::provider_account_section::refresh_price(hwnd, &current, &model);
    }
    super::ai_tasks_page::keys_changed(hwnd);
    super::cloud_tts_page::load(hwnd);
    refresh_speech_lists(hwnd);
}

/// The model in the AI page's box, without the placeholder shown while the
/// list loads.
fn typed_ai_model(hwnd: HWND) -> String {
    let model = get_text(hwnd, PREF_ID_AI_MODEL);
    if model == "Loading models…" { String::new() } else { model.trim().to_string() }
}

/// The credentials an account check uses: the keys on the API Keys page, and the model chosen on the page now.
fn account_credentials(hwnd: HWND, section: super::provider_account_section::Section, id: &str) -> crate::provider_account::Credentials {
    use crate::provider_account::Credentials;
    use crate::provider_rate::{DATALAB, MATHPIX};
    // The keys come from the API Keys page.
    let stored = |service: &str| crate::preferences_db_for_dialogs().map(|db| crate::api_keys::get(&db, service)).unwrap_or_default();
    match section {
        super::provider_account_section::Section::CloudOcr => match id {
            MATHPIX => {
                let e = stored("mathpix");
                Credentials { key: e.key, app_id: e.app_id, ..Default::default() }
            }
            DATALAB => Credentials { key: stored("datalab").key, ..Default::default() },
            _ => Credentials { key: stored("mistral").key, model: get_text(hwnd, PREF_ID_MISTRAL_MODEL), ..Default::default() },
        },
        super::provider_account_section::Section::Ai => {
            let provider = AI_CURRENT_PROVIDER_KEY.with(|c| c.borrow().clone());
            let e = stored(&provider);
            Credentials { key: e.key, model: get_text(hwnd, PREF_ID_AI_MODEL), ollama_host: e.host, ..Default::default() }
        }
    }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) { let wide = framework::to_wide(text); let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr())); } }
}
fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) { return framework::get_control_text(child); } }
    String::new()
}
fn set_check(hwnd: HWND, id: i32, on: bool) {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_SETCHECK}; use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) { let s = if on { BST_CHECKED } else { BST_UNCHECKED }; let _ = SendMessageW(child, BM_SETCHECK, Some(WPARAM(s.0 as usize)), Some(LPARAM(0))); } }
}
fn get_check(hwnd: HWND, id: i32) -> bool {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK}; use windows::Win32::UI::Controls::BST_CHECKED;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) { return SendMessageW(child, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as u32 == BST_CHECKED.0 as u32; } }
    false
}
fn set_combo_sel(hwnd: HWND, id: i32, index: usize) {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(c) = GetDlgItem(Some(hwnd), id) { let _ = SendMessageW(c, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0))); } }
}
fn get_combo_sel(hwnd: HWND, id: i32) -> usize {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(c) = GetDlgItem(Some(hwnd), id) { return SendMessageW(c, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize; } }
    0
}
/// Real bug fixed here (found live, via a genuine crash-dump analysis of
/// a `FAST_FAIL_FATAL_APP_EXIT`/`c0000409` "stack buffer overrun"
/// security-check failure): every `CB_GETLBTEXT` read in this file used a
/// fixed `[0u16; 128]` stack buffer with no `CB_GETLBTEXTLEN` check first
/// - `CB_GETLBTEXT` writes the FULL string into whatever buffer it's
/// given regardless of the buffer's actual size, so any combo item text
/// longer than 128 UTF-16 units (easily reached by real WinRT neural
/// voice display names, e.g. once doubled into the Speech-page voice
/// combo's `"name (id)"` label - see `speech_manager::all_voices_flat`)
/// silently smashed the stack past the buffer's end. Windows' own /GS
/// cookie caught it as a fatal security-check failure rather than letting
/// it corrupt memory silently, which is a real crash either way. Fixed by
/// sizing the buffer from a real `CB_GETLBTEXTLEN` query first, same
/// pattern this module already uses correctly elsewhere (e.g.
/// `set_elem_voice_combo_selection` doesn't apply here, that's
/// `speech_settings.rs` - but the fix is the same shape).
fn combo_item_text(combo: HWND, index: usize) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_GETLBTEXT, CB_GETLBTEXTLEN};
        let len = SendMessageW(combo, CB_GETLBTEXTLEN, Some(WPARAM(index)), Some(LPARAM(0))).0;
        if len < 0 { return String::new(); }
        let mut buf = vec![0u16; len as usize + 1];
        let written = SendMessageW(combo, CB_GETLBTEXT, Some(WPARAM(index)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }
}

fn get_combo_text(hwnd: HWND, id: i32) -> String {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(c) = GetDlgItem(Some(hwnd), id) { let sel = SendMessageW(c, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 { return combo_item_text(c, sel as usize); } } }
    String::new()
}
/// Real per-engine OCR-language list, replacing what used to be the same
/// hardcoded ~10-code list regardless of which OCR engine was selected -
/// see `language_packs::installed_codes_for_engine`'s own doc comment for
/// the full bug this fixes (also present, and fixed the same way, in
/// `dialogs::pdf_import` and `dialogs::scan`).
fn repopulate_ocr_lang_combo(hwnd: HWND, lang_combo_id: i32, engine_label: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), lang_combo_id) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (code, display) in crate::language_packs::installed_codes_for_engine(engine_label) {
            let label = crate::language_packs::combo_label(&code, &display);
            let wide = framework::to_wide(&label);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

/// Maps either OCR-engine combo's own item text ("Windows OCR"/"Tesseract"/
/// "PaddleOCR" for the OCR page, "Windows"/"Tesseract"/"Paddle" for the
/// shorter Scanning-page combo) to the label `language_packs::
/// installed_codes_for_engine` actually expects.
fn ocr_engine_label_for_lang_lookup(hwnd: HWND, engine_combo_id: i32) -> &'static str {
    match get_combo_text(hwnd, engine_combo_id).as_str() {
        "Tesseract" => "Tesseract",
        "PaddleOCR" | "Paddle" => "PaddleOCR",
        _ => "Windows OCR",
    }
}

/// Matches a saved plain OCR-language code (e.g. `"fr"`, `"chi_tra"`)
/// against a lang combo now populated with `"Display (code)"` items -
/// `set_combo_sel_by_text` can't be reused here since it matches the whole
/// item text, not just the code portion.
fn set_combo_sel_by_code(hwnd: HWND, id: i32, code: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCOUNT, CB_SETCURSEL};
        let Ok(c) = GetDlgItem(Some(hwnd), id) else { return };
        let count = SendMessageW(c, CB_GETCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        for i in 0..count {
            let item = combo_item_text(c, i as usize);
            if crate::language_packs::code_from_combo_label(&item).eq_ignore_ascii_case(code) {
                let _ = SendMessageW(c, CB_SETCURSEL, Some(WPARAM(i as usize)), Some(LPARAM(0)));
                return;
            }
        }
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}

/// Populates and selects the Keyboard page's Profile combo - mirrors
/// `dialogs::keyboard_manager::populate_profiles` exactly (same source of
/// truth, `db.get_keyboard_profiles()`/`get_active_profile_id()`).
fn populate_kb_profile_combo(hwnd: HWND, db: &crate::preferences_db::PreferencesDb) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), PREF_ID_KB_PROFILE) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        let Ok(profiles) = db.get_keyboard_profiles() else { return };
        for p in &profiles {
            let wide = framework::to_wide(&p.name);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let active_id = db.get_active_profile_id().unwrap_or(0);
        if let Some(idx) = profiles.iter().position(|p| p.id == active_id) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
        } else if !profiles.is_empty() {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn set_combo_sel_by_text(hwnd: HWND, id: i32, text: &str) {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCOUNT, CB_SETCURSEL};
        if let Ok(c) = GetDlgItem(Some(hwnd), id) { let count = SendMessageW(c, CB_GETCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            for i in 0..count { let item = combo_item_text(c, i as usize);
                if item.eq_ignore_ascii_case(text) { let _ = SendMessageW(c, CB_SETCURSEL, Some(WPARAM(i as usize)), Some(LPARAM(0))); return; } } } }
}
fn get_list_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe { use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(l) = GetDlgItem(Some(hwnd), id) { return SendMessageW(l, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32; } }
    -1
}

#[cfg(test)]
mod ai_provider_key_mapping_tests {
    use super::*;
    use scanmaster_core::ai::provider_keys;

    /// Real bug this guards against: the AI provider combo previously
    /// saved `.to_lowercase()` of its own display text as the provider
    /// key, which corrupts "Ollama Cloud" -> "ollama cloud" (space) - a
    /// string `ai_providers::get()` never matches, since the real key is
    /// `provider_keys::OLLAMA_CLOUD` = "ollama_cloud" (underscore).
    #[test]
    fn every_combo_display_string_maps_to_a_real_provider_key() {
        let pairs = [
            ("OpenAI", provider_keys::OPENAI),
            ("Anthropic", provider_keys::ANTHROPIC),
            ("Gemini", provider_keys::GEMINI),
            ("Mistral", provider_keys::MISTRAL),
            ("OpenRouter", provider_keys::OPENROUTER),
            ("Ollama", provider_keys::OLLAMA),
            ("Ollama Cloud", provider_keys::OLLAMA_CLOUD),
            ("HuggingFace", provider_keys::HUGGINGFACE),
        ];
        for (display, key) in pairs {
            let mapped = ai_provider_key_from_display(display);
            assert_eq!(mapped, key, "display {display:?} should map to key {key:?}, got {mapped:?}");
            // Every mapped key must actually resolve to a real provider -
            // the whole point of fixing this bug.
            assert!(crate::ai_providers::get(&mapped).is_some(), "key {mapped:?} should resolve via ai_providers::get");
        }
    }

    #[test]
    fn display_from_key_round_trips_every_real_provider_key() {
        for key in provider_keys::ALL {
            let display = ai_provider_display_from_key(key);
            let back = ai_provider_key_from_display(display);
            assert_eq!(&back, key, "round-trip for {key:?} produced {back:?} via display {display:?}");
        }
    }

    #[test]
    fn ollama_cloud_specifically_does_not_collapse_to_a_space_separated_key() {
        // The exact real bug: naive `.to_lowercase()` of "Ollama Cloud"
        // produces "ollama cloud", not the real "ollama_cloud" key.
        let key = ai_provider_key_from_display("Ollama Cloud");
        assert_ne!(key, "ollama cloud");
        assert_eq!(key, provider_keys::OLLAMA_CLOUD);
    }
}
#[cfg(test)]
mod window_message_tests {
    use super::*;

    /// Real bug this guards against: the AI Tasks "Refresh models" message and the
    /// provider account message were both 0x8032, so the earlier match arm took
    /// both and the refresh never completed.
    #[test]
    fn the_custom_messages_of_the_preferences_window_are_all_different() {
        let messages = [
            ("PREF_WM_AI_MODELS_LOADED", PREF_WM_AI_MODELS_LOADED),
            ("PREF_WM_MISTRAL_MODELS_LOADED", PREF_WM_MISTRAL_MODELS_LOADED),
            ("WM_TASK_MODELS_LOADED", crate::dialogs::ai_tasks_page::WM_TASK_MODELS_LOADED),
            ("WM_ACCOUNT_CHECKED", crate::dialogs::provider_account_section::WM_ACCOUNT_CHECKED),
            ("WM_MODEL_PRICE", crate::dialogs::provider_account_section::WM_MODEL_PRICE),
        ];
        for (i, (name_a, a)) in messages.iter().enumerate() {
            for (name_b, b) in &messages[i + 1..] {
                assert_ne!(a, b, "{name_a} and {name_b} share the message id {a:#x}");
            }
        }
    }
}
