//! Scan > Capture from Camera: pages photographed with a webcam or a
//! document camera go straight into the document, as pages.
//!
//! Two ways to take a picture:
//!
//! - **Manual**: press Take Picture (Alt+T) whenever the page is ready.
//! - **Automatic** (the checkbox): the camera is watched, and as soon as the
//!   picture has been still for a second the photo is taken. Turn the page,
//!   take your hand away, and the new page is photographed when it settles; a
//!   page left lying there is taken once. Take Picture still works as well.
//!
//! The camera is also kept viewing. With "Tell me" on, the live picture is
//! looked at every moment and, in a few words (`page_guide`), you are told when
//! the page is in view, which way to move it when it runs off an edge ("Move the
//! page to the left"), when there is no page, and (if pages are not being turned
//! upright for you) when it is upside down or on its side.
//!
//! Every picture makes the camera shutter earcon (`camera_shutter`, one of
//! Preferences > Earcons' events), is cut to the page and straightened if
//! "Detect page edges" is on, is cleaned up as Preferences > Scanning says (a
//! book spread can become two pages), has its text read if asked, and is added
//! as a page the way a scanned page is, at the place chosen: after the current
//! page, before it, at the beginning or at the end.
//!
//! Reading the text is chosen as in the Scan dialog: the OCR engine (Windows
//! OCR, Tesseract, PaddleOCR, the Mistral, Mathpix and Datalab cloud services,
//! or an AI model that reads the picture), its language, and the AI help: proofread
//! the text, and describe a picture that has no text. A picture is cut to the
//! page, turned upright if its text runs sideways or upside down, evened out
//! (shadows and uneven light) for the reading, read, and made into paragraphs,
//! headings and tables. All of that runs on a worker thread, one page after
//! another, so the next page can be turned meanwhile; when the last one is read
//! you are told, and can start reading.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, KillTimer, LoadCursorW, PostMessageW, RegisterClassW, SetTimer, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WM_TIMER, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::camera_capture::{CameraSession, StillnessWatcher};
use crate::page_guide::{Guide, State};
use crate::scanner::{CloudOcrKeys, InsertPosition, OcrEngine};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterCameraCaptureDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Capture from Camera";

pub(crate) const CC_ID_CAMERA_COMBO: i32 = 5701;
pub(crate) const CC_ID_REFRESH_BTN: i32 = 5702;
pub(crate) const CC_ID_CAPTURE_BTN: i32 = 5703;
pub(crate) const CC_ID_OCR_CHECK: i32 = 5704;
pub(crate) const CC_ID_STATUS: i32 = 5705;
pub(crate) const CC_ID_AUTO_CHECK: i32 = 5707;
pub(crate) const CC_ID_PLACE_LABEL: i32 = 5708;
pub(crate) const CC_ID_PLACE_COMBO: i32 = 5709;
pub(crate) const CC_ID_EDGES_CHECK: i32 = 5710;
pub(crate) const CC_ID_ENGINE_LABEL: i32 = 5711;
pub(crate) const CC_ID_ENGINE_COMBO: i32 = 5712;
pub(crate) const CC_ID_LANG_LABEL: i32 = 5713;
pub(crate) const CC_ID_LANG_COMBO: i32 = 5714;
pub(crate) const CC_ID_AI_GROUP: i32 = 5715;
pub(crate) const CC_ID_PROOFREAD_CHECK: i32 = 5716;
pub(crate) const CC_ID_DESCRIBE_CHECK: i32 = 5717;
pub(crate) const CC_ID_ORIENT_CHECK: i32 = 5718;
pub(crate) const CC_ID_GUIDE_CHECK: i32 = 5719;
pub(crate) const CC_ID_CLEANUP_CHECK: i32 = 5720;
pub(crate) const CC_ID_CLOSE_BTN: i32 = 2;

/// A page has been processed: the UI thread adds it to the document.
const CC_WM_PAGES_READY: u32 = WM_APP + 41;
const TIMER_WATCH: usize = 1;
/// How often the camera is looked at in automatic mode.
const WATCH_MS: u32 = 200;
/// How long the picture must be still before the photo is taken, in seconds.
const STILL_SECONDS: f64 = 1.0;

/// How the text of a picture is read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Engine {
    Windows,
    Tesseract,
    Paddle,
    Mistral,
    Mathpix,
    Datalab,
    /// An AI model reads the picture (the provider set for OCR in Preferences > AI Tasks).
    Ai,
}

const ENGINES: &[(Engine, &str)] = &[
    (Engine::Windows, "Windows OCR"),
    (Engine::Tesseract, "Tesseract"),
    (Engine::Paddle, "PaddleOCR"),
    (Engine::Mistral, "Mistral OCR (cloud)"),
    (Engine::Mathpix, "Mathpix (cloud)"),
    (Engine::Datalab, "Datalab (cloud)"),
    (Engine::Ai, "AI vision: an AI model reads the picture"),
];

impl Engine {
    fn scanner_engine(self) -> OcrEngine {
        match self {
            Engine::Tesseract => OcrEngine::Tesseract,
            Engine::Paddle => OcrEngine::Paddle,
            Engine::Mistral => OcrEngine::MistralOcr,
            Engine::Mathpix => OcrEngine::Mathpix,
            Engine::Datalab => OcrEngine::Datalab,
            _ => OcrEngine::Windows,
        }
    }

    /// Whether the engine is told the language (the cloud services and the AI work it out).
    fn uses_language(self) -> bool {
        matches!(self, Engine::Windows | Engine::Tesseract | Engine::Paddle)
    }

    /// The name the installed languages are listed under.
    fn language_list(self) -> &'static str {
        match self {
            Engine::Tesseract => "Tesseract",
            Engine::Paddle => "PaddleOCR",
            _ => "Windows OCR",
        }
    }
}

/// Why the engine cannot be used now, if it cannot.
fn engine_unavailable(engine: Engine) -> Option<String> {
    let missing = |k: &str| super::pdf_import::cloud_ocr_setting(k).is_empty();
    match engine {
        Engine::Windows if !crate::ocr_windows::is_available() => Some("Windows OCR is not available on this computer.".into()),
        Engine::Tesseract if !crate::ocr_tesseract::is_available() => Some("Tesseract is not installed. Choose another OCR engine.".into()),
        Engine::Paddle if !crate::ocr_paddle::is_available() => Some("PaddleOCR is not installed. Install it from Tools > Plugin Manager, or choose another OCR engine.".into()),
        Engine::Mistral if missing("prefs.ocr_mistral_key") => Some("Mistral OCR needs an API key: add it in Preferences > API Keys.".into()),
        Engine::Mathpix if missing("prefs.ocr_mathpix_app_id") || missing("prefs.ocr_mathpix_app_key") => Some("Mathpix needs an app ID and key: add them in Preferences > API Keys.".into()),
        Engine::Datalab if missing("prefs.ocr_datalab_key") => Some("Datalab needs an API key: add it in Preferences > API Keys.".into()),
        Engine::Ai => match crate::ai_tasks::configured(crate::ai_tasks::AiTask::Ocr) {
            Ok(c) if c.vision => None,
            Ok(c) => Some(format!("{} can't read pictures. Choose a model that can see for OCR in Preferences > AI Tasks.", c.provider_name)),
            Err(e) => Some(e),
        },
        _ => None,
    }
}

/// How a picture's text is read, as the dialog had it when the picture was taken.
#[derive(Clone)]
struct OcrJob {
    engine: Engine,
    lang: String,
    keys: CloudOcrKeys,
    proofread: bool,
    describe: bool,
}

/// A picture to cut to the page, clean up, read and add as a page.
struct Job {
    hwnd_raw: usize,
    bytes: Vec<u8>,
    edges: bool,
    orient: bool,
    processing: crate::image_processing::ScanProcessing,
    ocr: Option<OcrJob>,
}

static JOBS: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
/// Pages read and waiting to be added to the document: the picture, and its text.
static READY: Mutex<Vec<(Vec<u8>, String)>> = Mutex::new(Vec::new());
/// Pictures taken and not yet read and added.
static PENDING: AtomicUsize = AtomicUsize::new(0);
/// A check of which way up the page under the camera is, running now / its answer (the turn needed: Some(0) upright).
static ORIENT_BUSY: AtomicBool = AtomicBool::new(false);
static ORIENT_RESULT: Mutex<Option<u32>> = Mutex::new(None);
static STATUS_FROM_WORKER: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CAMERAS: std::cell::RefCell<Vec<crate::camera_capture::CameraDevice>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The camera, held open while the dialog is showing.
    static SESSION: std::cell::RefCell<Option<CameraSession>> = const { std::cell::RefCell::new(None) };
    static WATCHER: std::cell::RefCell<StillnessWatcher> = std::cell::RefCell::new(StillnessWatcher::new(STILL_SECONDS));
    static STARTED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static PAGES_ADDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What is said about the page in view.
    static GUIDE: std::cell::RefCell<Guide> = std::cell::RefCell::new(Guide::new());
    static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The last grey picture seen and how many looks in a row it has not changed (to know the page is still).
    static LAST_GRID: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
    static STILL_TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The picture the page's turn was last checked on, and what that said.
    static CHECKED_GRID: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
    static TURN_HINT: std::cell::RefCell<Option<u32>> = const { std::cell::RefCell::new(None) };
    /// What the page in view looked like at the last look: automatic mode takes no picture of a bare mat or
    /// of a page that is mostly out of view.
    static CURRENT_STATE: std::cell::RefCell<Option<State>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_camera_capture_dialog(hwnd_owner: HWND) {
    AGREED.with(|a| a.borrow_mut().clear());
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    PAGES_ADDED.with(|c| c.set(0));
    let db = crate::preferences_db_for_dialogs();
    // The text is read as the pages are taken unless that is turned off: it is why the pages are taken.
    set_checked(hwnd, CC_ID_OCR_CHECK, db.as_ref().is_none_or(|db| db.get_setting_bool("prefs.camera_ocr", true)));
    set_checked(hwnd, CC_ID_AUTO_CHECK, false);
    set_checked(hwnd, CC_ID_ORIENT_CHECK, db.as_ref().is_none_or(|db| db.get_setting_bool("prefs.camera_orient", true)));
    set_checked(hwnd, CC_ID_GUIDE_CHECK, db.as_ref().is_none_or(|db| db.get_setting_bool("prefs.camera_guide", true)));
    set_checked(hwnd, CC_ID_CLEANUP_CHECK, db.as_ref().is_some_and(|db| db.get_setting_bool("prefs.camera_cleanup", false)));
    set_checked(hwnd, CC_ID_EDGES_CHECK, db.as_ref().is_none_or(|db| db.get_setting_bool("prefs.camera_edges", true)));
    set_combo(hwnd, CC_ID_ENGINE_COMBO, db.as_ref().map_or(0, |db| db.get_setting_int("prefs.camera_engine", 0)).clamp(0, ENGINES.len() as i32 - 1) as usize);
    set_checked(hwnd, CC_ID_PROOFREAD_CHECK, db.as_ref().is_some_and(|db| db.get_setting_bool("prefs.camera_proofread", db.get_setting_bool("prefs.ai_proofread_ocr_default", false))));
    set_checked(hwnd, CC_ID_DESCRIBE_CHECK, db.as_ref().is_some_and(|db| db.get_setting_bool("prefs.camera_describe", db.get_setting_bool("prefs.ai_describe_images_default", false))));
    fill_languages(hwnd, db.as_ref().and_then(|db| db.get_setting("prefs.camera_lang")).as_deref());
    // An engine that is not ready is not switched on silently: the reason is shown when OCR is ticked.
    if get_checked(hwnd, CC_ID_OCR_CHECK) && selected_engine(hwnd).is_some_and(|e| engine_unavailable(e).is_some()) {
        set_checked(hwnd, CC_ID_OCR_CHECK, false);
    }
    update_ocr_controls(hwnd);
    set_combo(hwnd, CC_ID_PLACE_COMBO, db.as_ref().map_or(3, |db| db.get_setting_int("prefs.camera_place", 3)).clamp(0, 3) as usize);
    refresh_cameras(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    // Automatic mode and the guidance are remembered, and start once the camera is ready.
    if CAMERAS.with(|c| !c.borrow().is_empty()) {
        if db.is_some_and(|db| db.get_setting_bool("prefs.camera_auto", false)) {
            set_checked(hwnd, CC_ID_AUTO_CHECK, true);
        }
        start_viewing(hwnd);
    }
}

pub(crate) fn route_camera_capture_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        register_class(instance);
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
                500,
                330,
                OWNER_HWND.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(camera capture) failed")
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
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL

    // Created in tab order, each label just before what it names.
    framework::control(hwnd, instance, &static_class, "&Camera:", 0, 12, 14, 70, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 86, 10, 300, 200, CC_ID_CAMERA_COMBO);
    framework::control(hwnd, instance, &button_class, "&Refresh", framework::PUSHBUTTON_STYLE, 394, 9, 90, 22, CC_ID_REFRESH_BTN);

    framework::control(
        hwnd,
        instance,
        &button_class,
        "&Automatic: take each picture when the page has been still for a second",
        framework::CHECKBOX_STYLE,
        12,
        44,
        470,
        20,
        CC_ID_AUTO_CHECK,
    );
    framework::control(hwnd, instance, &button_class, "&Guide me: say whether the page is in view and which way to move it", framework::CHECKBOX_STYLE, 12, 68, 470, 20, CC_ID_GUIDE_CHECK);
    framework::control(hwnd, instance, &button_class, "Detect page &edges: cut each picture to the page and straighten it", framework::CHECKBOX_STYLE, 12, 92, 470, 20, CC_ID_EDGES_CHECK);
    framework::control(hwnd, instance, &button_class, "T&urn pages upright: detect which way up the page is", framework::CHECKBOX_STYLE, 12, 116, 470, 20, CC_ID_ORIENT_CHECK);

    framework::control(
        hwnd,
        instance,
        &button_class,
        "Appl&y the page clean-up from Preferences > Scanning (made for flatbed scans: it can spoil a camera picture)",
        framework::CHECKBOX_STYLE,
        12,
        140,
        470,
        20,
        CC_ID_CLEANUP_CHECK,
    );

    framework::control(hwnd, instance, &static_class, "&Place pages:", 0, 12, 172, 90, 18, CC_ID_PLACE_LABEL);
    let place = framework::control(hwnd, instance, &combobox_class, "", combo_style, 106, 168, 220, 200, CC_ID_PLACE_COMBO);
    for item in ["After the current page", "Before the current page", "At the beginning", "At the end"] {
        add_combo_item(place, item);
    }

    framework::control(hwnd, instance, &button_class, "Run &OCR on each picture", framework::CHECKBOX_STYLE, 12, 202, 300, 20, CC_ID_OCR_CHECK);
    framework::control(hwnd, instance, &static_class, "OCR e&ngine:", 0, 30, 230, 76, 18, CC_ID_ENGINE_LABEL);
    let engine = framework::control(hwnd, instance, &combobox_class, "", combo_style, 110, 226, 374, 220, CC_ID_ENGINE_COMBO);
    for (_, label) in ENGINES {
        add_combo_item(engine, label);
    }
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 30, 260, 80, 18, CC_ID_LANG_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 110, 256, 220, 220, CC_ID_LANG_COMBO);
    framework::control(hwnd, instance, &button_class, "AI assistance", framework::GROUPBOX_STYLE, 12, 288, 472, 74, CC_ID_AI_GROUP);
    framework::control(hwnd, instance, &button_class, "Proo&fread the text with AI", framework::CHECKBOX_STYLE, 24, 306, 300, 20, CC_ID_PROOFREAD_CHECK);
    framework::control(hwnd, instance, &button_class, "If a picture has no text, de&scribe it with AI", framework::CHECKBOX_STYLE, 24, 330, 400, 20, CC_ID_DESCRIBE_CHECK);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 372, 472, 84, CC_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Take Picture", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 468, 110, 26, CC_ID_CAPTURE_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 394, 468, 90, 26, CC_ID_CLOSE_BTN);
}

fn add_combo_item(combo: HWND, text: &str) {
    let wide = framework::to_wide(text);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            combo,
            windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
}

fn selected_engine(hwnd: HWND) -> Option<Engine> {
    ENGINES.get(get_combo(hwnd, CC_ID_ENGINE_COMBO)).map(|(e, _)| *e)
}

/// The languages the chosen engine offers (the installed ones), with `wanted` (a code) chosen if it is there, else English.
fn fill_languages(hwnd: HWND, wanted: Option<&str>) {
    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_SETCURSEL};
    let engine = selected_engine(hwnd).unwrap_or(Engine::Windows);
    let codes = crate::language_packs::installed_codes_for_engine(engine.language_list());
    unsafe {
        let Ok(combo) = GetDlgItem(Some(hwnd), CC_ID_LANG_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (code, display) in &codes {
            add_combo_item(combo, &crate::language_packs::combo_label(code, display));
        }
        let english = |c: &str| matches!(c.to_ascii_lowercase().as_str(), "en" | "eng" | "en-us" | "en-gb");
        let index = wanted
            .and_then(|w| codes.iter().position(|(c, _)| c.eq_ignore_ascii_case(w)))
            .or_else(|| codes.iter().position(|(c, _)| english(c)))
            .unwrap_or(0);
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
    }
}

fn selected_language(hwnd: HWND) -> String {
    let code = crate::language_packs::code_from_combo_label(&framework::get_control_text(unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), CC_ID_LANG_COMBO).unwrap_or_default()
    }));
    if code.trim().is_empty() { "en".to_string() } else { code }
}

/// What can be chosen depends on whether text is read, and on the engine.
fn update_ocr_controls(hwnd: HWND) {
    let on = get_checked(hwnd, CC_ID_OCR_CHECK);
    let engine = selected_engine(hwnd).unwrap_or(Engine::Windows);
    set_enabled(hwnd, CC_ID_ENGINE_COMBO, on);
    set_enabled(hwnd, CC_ID_LANG_COMBO, on && engine.uses_language());
    set_enabled(hwnd, CC_ID_PROOFREAD_CHECK, on);
    set_enabled(hwnd, CC_ID_DESCRIBE_CHECK, on);
}

/// After OCR is ticked or the engine changed: says why if the engine cannot be used, and switches OCR off.
fn check_engine_ready(hwnd: HWND) {
    if !get_checked(hwnd, CC_ID_OCR_CHECK) {
        return;
    }
    if let Some(why) = selected_engine(hwnd).and_then(engine_unavailable) {
        set_checked(hwnd, CC_ID_OCR_CHECK, false);
        update_ocr_controls(hwnd);
        set_text(hwnd, CC_ID_STATUS, &why);
        let _ = crate::show_message_box(hwnd, &why, "Capture from Camera");
        return;
    }
    // Describing a picture that has no text needs an AI model that can see.
    if get_checked(hwnd, CC_ID_DESCRIBE_CHECK) {
        if let Err(why) = crate::ai_describe::configured().and_then(|c| if c.vision { Ok(()) } else { Err(format!("{} can't read pictures.", c.provider_name)) }) {
            set_checked(hwnd, CC_ID_DESCRIBE_CHECK, false);
            let text = format!("Describing a picture with no text is off: {why}");
            set_text(hwnd, CC_ID_STATUS, &text);
            let _ = crate::show_message_box(hwnd, &text, "Capture from Camera");
        }
    }
}

fn refresh_cameras(hwnd: HWND) {
    drop_session();
    set_text(hwnd, CC_ID_STATUS, "Searching for cameras…");
    match crate::camera_capture::enumerate_cameras_blocking() {
        Ok(cameras) => {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL};
                if let Ok(combo) = GetDlgItem(Some(hwnd), CC_ID_CAMERA_COMBO) {
                    let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
                    for cam in &cameras {
                        let wide = framework::to_wide(&cam.name);
                        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                    }
                    if !cameras.is_empty() {
                        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
                    }
                }
            }
            let count = cameras.len();
            let status = if count > 0 {
                format!("Found {count} camera(s). Press Take Picture, or turn on Automatic and turn the pages.")
            } else {
                "No cameras found. Connect a camera and click Refresh.".to_string()
            };
            set_text(hwnd, CC_ID_STATUS, &status);
            set_enabled(hwnd, CC_ID_CAPTURE_BTN, count > 0);
            set_enabled(hwnd, CC_ID_AUTO_CHECK, count > 0);
            CAMERAS.with(|c| *c.borrow_mut() = cameras);
        }
        Err(e) => {
            set_text(hwnd, CC_ID_STATUS, &format!("Cannot enumerate cameras: {e}"));
            set_enabled(hwnd, CC_ID_CAPTURE_BTN, false);
            set_enabled(hwnd, CC_ID_AUTO_CHECK, false);
        }
    }
}

fn selected_camera_id(hwnd: HWND) -> Option<String> {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), CC_ID_CAMERA_COMBO) else { return None };
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 {
            return None;
        }
        sel as usize
    };
    CAMERAS.with(|c| c.borrow().get(idx).map(|cam| cam.id.clone()))
}

fn drop_session() {
    SESSION.with(|s| *s.borrow_mut() = None);
}

/// The camera, opened if it is not already.
fn ensure_session(hwnd: HWND) -> bool {
    if SESSION.with(|s| s.borrow().is_some()) {
        return true;
    }
    let Some(device_id) = selected_camera_id(hwnd) else {
        set_text(hwnd, CC_ID_STATUS, "Select a camera first.");
        return false;
    };
    set_text(hwnd, CC_ID_STATUS, "Starting the camera…");
    match CameraSession::open(&device_id) {
        Ok(session) => {
            SESSION.with(|s| *s.borrow_mut() = Some(session));
            true
        }
        Err(e) => {
            set_text(hwnd, CC_ID_STATUS, &format!("Cannot start the camera: {e}"));
            false
        }
    }
}

fn position_of(hwnd: HWND) -> InsertPosition {
    match get_combo(hwnd, CC_ID_PLACE_COMBO) {
        0 => InsertPosition::After,
        1 => InsertPosition::Before,
        2 => InsertPosition::Begin,
        _ => InsertPosition::End,
    }
}

/// The page clean-up for a camera picture. The corrections of Preferences > Scanning are made for flatbed scans:
/// on a photograph that is already cut to the page and turned upright they do harm (all on, a page read at a
/// fifth of the words), so only on request. Splitting a book spread into its two pages is page structure, not a
/// correction, so that one follows the preference.
fn camera_processing(everything: bool) -> crate::image_processing::ScanProcessing {
    let from_preferences = crate::image_processing::ScanProcessing::load();
    if everything {
        return from_preferences;
    }
    let mut only_the_split = crate::image_processing::ScanProcessing::default();
    only_the_split.on[0] = from_preferences.on[0];
    only_the_split
}

/// The size of a picture, from its header.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

thread_local! {
    /// What was agreed to be sent since the window opened.
    static AGREED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Asks once each time the window is opened (and again if the choices change) before photos go online.
fn send_allowed(hwnd: HWND) -> bool {
    if !get_checked(hwnd, CC_ID_OCR_CHECK) {
        return true;
    }
    let engine = match selected_engine(hwnd) {
        Some(Engine::Mistral) => Some("Mistral OCR".to_string()),
        Some(Engine::Mathpix) => Some("Mathpix".to_string()),
        Some(Engine::Datalab) => Some("Datalab".to_string()),
        Some(Engine::Ai) => crate::send_review::ai_for(crate::ai_tasks::AiTask::Ocr),
        _ => None,
    };
    let described = get_checked(hwnd, CC_ID_DESCRIBE_CHECK).then(|| crate::send_review::ai_for(crate::ai_tasks::AiTask::Describe)).flatten();
    let key = format!("{engine:?}{described:?}");
    if AGREED.with(|a| *a.borrow() == key) {
        return true;
    }
    let yes = crate::send_review::confirm(hwnd, "each photo you take with this window", vec![engine, described]);
    if yes {
        AGREED.with(|a| *a.borrow_mut() = key);
    }
    yes
}

/// Takes the photo now, with the shutter sound, and sends it off to be cut to the page, turned upright, read and added as a page.
fn take_picture(hwnd: HWND, automatic: bool) {
    if !ensure_session(hwnd) {
        return;
    }
    if !send_allowed(hwnd) {
        // So the automatic capture does not ask again for the same page.
        WATCHER.with(|w| w.borrow_mut().photo_taken());
        return;
    }
    // The sound comes first, so it is heard as the picture is taken.
    crate::earcons::play(&["camera_shutter"]);
    let photo = SESSION.with(|s| s.borrow().as_ref().map(|s| s.photo()));
    let Some(photo) = photo else { return };
    match photo {
        Ok(bytes) => {
            WATCHER.with(|w| w.borrow_mut().photo_taken());
            let size = picture_size(&bytes).map(|(w, h)| format!(" ({w} by {h})")).unwrap_or_default();
            let ocr = get_checked(hwnd, CC_ID_OCR_CHECK).then(|| OcrJob {
                engine: selected_engine(hwnd).unwrap_or(Engine::Windows),
                lang: selected_language(hwnd),
                keys: CloudOcrKeys::load(),
                proofread: get_checked(hwnd, CC_ID_PROOFREAD_CHECK),
                describe: get_checked(hwnd, CC_ID_DESCRIBE_CHECK),
            });
            let job = Job {
                hwnd_raw: hwnd.0 as usize,
                bytes,
                edges: get_checked(hwnd, CC_ID_EDGES_CHECK),
                orient: get_checked(hwnd, CC_ID_ORIENT_CHECK),
                processing: camera_processing(get_checked(hwnd, CC_ID_CLEANUP_CHECK)),
                ocr,
            };
            let reading = job.ocr.is_some();
            let sender = JOBS.get_or_init(|| {
                let (tx, rx) = mpsc::channel::<Job>();
                std::thread::spawn(move || {
                    unsafe {
                        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                    }
                    // One at a time, so pages arrive in the order they were taken.
                    for job in rx {
                        run_job(job);
                    }
                });
                Mutex::new(tx)
            });
            let waiting = PENDING.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = sender.lock().map(|tx| tx.send(job));
            let what = if reading { "being read" } else { "being added" };
            let text = if automatic {
                format!("Picture taken{size}. {waiting} {what} in the background; keep turning pages.")
            } else {
                format!("Picture taken{size}. {waiting} {what} in the background.")
            };
            set_text(hwnd, CC_ID_STATUS, &text);
        }
        Err(e) => {
            set_text(hwnd, CC_ID_STATUS, &format!("Capture failed: {e}"));
            crate::announce_for_screen_reader("Capture failed.".to_string());
        }
    }
}

/// Whether reading found text worth keeping (a few letters or figures at least).
fn has_text(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

/// The text of one picture, read the way `o` says; what went wrong is added to `notes`.
fn read_picture(o: &OcrJob, bytes: &[u8], notes: &mut Vec<String>) -> String {
    crate::barcodes::note_page(bytes);
    let read = match o.engine {
        Engine::Ai => crate::ai_tasks::configured(crate::ai_tasks::AiTask::Ocr).and_then(|c| crate::ai_describe::read_text(&c, bytes, &o.lang)),
        e => crate::scanner::recognize_image(e.scanner_engine(), bytes, &o.lang, &o.keys),
    };
    let mut text = match read {
        Ok(t) => t,
        Err(e) => {
            notes.push(format!("Reading the text failed: {e}."));
            String::new()
        }
    };
    if o.proofread && has_text(&text) {
        if let Some(db) = crate::preferences_db_for_dialogs() {
            let opt = crate::ocr_proofreader::ProofreadOptions { fix_errors: true, preserve_layout: false, describe_images: false, language: &o.lang };
            text = crate::ocr_proofreader::proofread_page(&db, &text, bytes, &opt).text;
        }
    }
    if o.describe && !has_text(&text) {
        let described = crate::ai_describe::configured().and_then(|c| {
            crate::ai_describe::describe(&c, &crate::ai_describe::descriptions(), bytes, None, scanmaster_core::image_classes::Length::Long, "")
        });
        match described {
            Ok((_, description)) => text = super::image_import::plain_text(&description),
            Err(e) => notes.push(format!("The picture has no text, and it could not be described: {e}")),
        }
    }
    text
}

/// On the worker thread: cuts the picture to the page, turns it upright, cleans it up (a book spread can become two
/// pages), reads it if asked, and hands the pages back to the UI thread.
fn run_job(job: Job) {
    let mut notes: Vec<String> = Vec::new();
    let mut bytes = job.bytes.clone();
    if job.edges {
        match crate::image_processing::crop_to_page(&bytes) {
            Ok(Some(cut)) => bytes = cut,
            Ok(None) => notes.push("No page edges were found, so the whole picture was used.".to_string()),
            Err(e) => notes.push(format!("Page edges could not be found: {e}.")),
        }
    }
    if job.orient {
        // Text that runs upside down or sideways is read as nonsense, so a page is turned the right way up first.
        match crate::image_processing::turn_upright(&bytes) {
            Ok(Some((turned, _))) => bytes = turned,
            Ok(None) => {}
            Err(e) => notes.push(format!("Which way up the page is could not be found: {e}.")),
        }
    }
    let images = if job.processing.any() {
        match job.processing.process(&bytes, None) {
            Ok(images) if !images.is_empty() => images,
            _ => vec![bytes.clone()],
        }
    } else {
        vec![bytes.clone()]
    };
    let mut pages = Vec::new();
    for image in images {
        let text = job
            .ocr
            .as_ref()
            .map(|o| {
                read_picture(o, &image, &mut notes)
            })
            .unwrap_or_default();
        pages.push((image, text));
    }
    if !notes.is_empty() {
        if let Ok(mut s) = STATUS_FROM_WORKER.lock() {
            *s = Some(notes.join(" "));
        }
    }
    if let Ok(mut ready) = READY.lock() {
        ready.extend(pages);
    }
    PENDING.fetch_sub(1, Ordering::SeqCst);
    unsafe {
        let _ = PostMessageW(Some(HWND(job.hwnd_raw as *mut _)), CC_WM_PAGES_READY, WPARAM(0), LPARAM(0));
    }
}

/// Puts a page's text at the caret as paragraphs, headings and tables (lines that were only broken by the
/// width of the page are joined back into sentences); the picture alone if there is no text.
pub(crate) fn put_page_content(editor: &dyn crate::editor_backend::EditorBackend, image: &[u8], text: &str) {
    if has_text(text) {
        let blocks = scanmaster_core::pdf::page_text_to_blocks(text);
        let page = scanmaster_core::dom::Page { blocks, ..Default::default() };
        if editor.insert_document_at_caret(&[page], None) {
            return;
        }
        let plain = text.lines().map(str::trim_end).collect::<Vec<_>>().join("\r\n");
        editor.insert_at_caret(plain.trim_matches(['\r', '\n']));
    } else if !image.is_empty() {
        editor.insert_image_at_caret(image, Some("Photographed page"), None, None);
    }
}

/// On the UI thread: adds the finished pages to the document.
fn pages_ready(hwnd: HWND) {
    let pages: Vec<(Vec<u8>, String)> = READY.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default();
    let position = position_of(hwnd);
    let mut last = None;
    let mut last_image: Option<Vec<u8>> = None;
    for (image, text) in pages {
        let put = |editor: &dyn crate::editor_backend::EditorBackend| put_page_content(editor, &image, &text);
        let Some(index) = crate::with_active_editor(|editor| super::scan::insert_page_with(editor, position, &|| put(editor))) else { continue };
        crate::insert_scanned_page_image(index, &image);
        PAGES_ADDED.with(|c| c.set(c.get() + 1));
        last = Some(index + 1);
        last_image = Some(image);
    }
    let Some(number) = last else { return };
    let note = STATUS_FROM_WORKER.lock().ok().and_then(|mut s| s.take());
    let added = PAGES_ADDED.with(|c| c.get());
    let waiting = PENDING.load(Ordering::SeqCst);
    let mut status = if waiting > 0 {
        format!("Added page {number} ({added} added in all). {waiting} more being read in the background.")
    } else {
        format!("Added page {number} ({added} added in all). All the pages are read: you can start reading.")
    };
    if let Some(n) = note {
        status = format!("{status} {n}");
    }
    set_text(hwnd, CC_ID_STATUS, &status);
    let codes = last_image.as_deref().map(crate::barcodes::announcement).unwrap_or_default();
    let said = if waiting > 0 { format!("Page {number} added.") } else { format!("Page {number} added. All pages are ready to read.") };
    crate::announce_for_screen_reader(if codes.is_empty() { said } else { format!("{said} {codes}") });
}

/// The camera is looked at every fifth of a second while automatic mode or the guidance is on.
fn start_viewing(hwnd: HWND) {
    let auto = get_checked(hwnd, CC_ID_AUTO_CHECK);
    let guide = get_checked(hwnd, CC_ID_GUIDE_CHECK);
    if !auto && !guide {
        stop_watching(hwnd);
        return;
    }
    if !ensure_session(hwnd) {
        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
        set_checked(hwnd, CC_ID_GUIDE_CHECK, false);
        return;
    }
    let reason = SESSION.with(|s| s.borrow().as_ref().and_then(|s| s.no_frames.clone()));
    if let Some(reason) = reason {
        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
        set_checked(hwnd, CC_ID_GUIDE_CHECK, false);
        let text = format!("Automatic mode and the guidance are not available with this camera: {reason}. Use Take Picture instead.");
        set_text(hwnd, CC_ID_STATUS, &text);
        let _ = crate::show_message_box(hwnd, &text, "Capture from Camera");
        stop_watching(hwnd);
        return;
    }
    WATCHER.with(|w| w.borrow_mut().reset());
    GUIDE.with(|g| g.borrow_mut().reset());
    TURN_HINT.with(|c| *c.borrow_mut() = None);
    CURRENT_STATE.with(|c| *c.borrow_mut() = None);
    CHECKED_GRID.with(|c| *c.borrow_mut() = None);
    LAST_GRID.with(|c| *c.borrow_mut() = None);
    STILL_TICKS.with(|c| c.set(0));
    TICKS.with(|c| c.set(0));
    STARTED.with(|c| c.set(Some(std::time::Instant::now())));
    unsafe {
        SetTimer(Some(hwnd), TIMER_WATCH, WATCH_MS, None);
    }
    let text = match (auto, guide) {
        (true, true) => "The camera is being watched. Put a page under it; you will be told if it is in view, and when it has been still for a second the picture is taken and added as a page. Turn the page and do it again.",
        (true, false) => "Automatic mode is on. Put a page under the camera and hold it still for a second; the picture is taken, with a shutter sound, and added as a page. Turn the page and do it again.",
        _ => "The camera is being watched. You will be told whether the page is in view and which way to move it.",
    };
    set_text(hwnd, CC_ID_STATUS, text);
}

fn stop_watching(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_WATCH);
    }
}

/// Looks at the camera: takes the picture in automatic mode when the page is still, and says what is worth
/// saying about the page in view.
fn watch_tick(hwnd: HWND) {
    let auto = get_checked(hwnd, CC_ID_AUTO_CHECK);
    let guide = get_checked(hwnd, CC_ID_GUIDE_CHECK);
    if !auto && !guide {
        stop_watching(hwnd);
        return;
    }
    let frame = SESSION.with(|s| s.borrow().as_ref().map(|s| s.live_frame()));
    let frame = match frame {
        Some(Ok(Some(f))) => f,
        Some(Ok(None)) | None => return,
        Some(Err(e)) => {
            stop_watching(hwnd);
            set_checked(hwnd, CC_ID_AUTO_CHECK, false);
            set_checked(hwnd, CC_ID_GUIDE_CHECK, false);
            let text = format!("Lost sight of the camera ({e}). Automatic mode and the guidance are off; use Take Picture, or turn them on again.");
            set_text(hwnd, CC_ID_STATUS, &text);
            crate::announce_for_screen_reader("The camera stopped answering. Automatic mode and the guidance are off.".to_string());
            return;
        }
    };
    let now = STARTED.with(|c| c.get()).map_or(0.0, |t| t.elapsed().as_secs_f64());
    let grid = frame.grid();
    // Has the picture moved since the last look?
    let moved = LAST_GRID.with(|l| {
        let mut l = l.borrow_mut();
        let moved = l.as_deref().is_none_or(|p| crate::camera_capture::changed_fraction(p, &grid) > crate::camera_capture::MOVING_FRACTION);
        *l = Some(grid.clone());
        moved
    });
    STILL_TICKS.with(|c| c.set(if moved { 0 } else { c.get() + 1 }));
    // The page is looked at in either mode: the guidance says what it sees, and automatic mode waits for a page.
    look_at_page(hwnd, &frame, &grid, now, guide);
    if auto && WATCHER.with(|w| w.borrow_mut().feed(&grid, now)) {
        // A picture of a bare mat, or of a page mostly out of view, is not worth taking: wait for the page.
        let worth = CURRENT_STATE.with(|c| c.borrow().as_ref().is_some_and(State::worth_a_picture));
        if !worth {
            if !guide && CURRENT_STATE.with(|c| c.borrow().is_some()) {
                set_text(hwnd, CC_ID_STATUS, "Waiting for a page that is in view. Turn on Guide me to be told where to put it.");
            }
            return;
        }
        take_picture(hwnd, true);
        // Taking the photo took a moment: judge stillness afresh, and the page afresh.
        WATCHER.with(|w| w.borrow_mut().reset());
        TURN_HINT.with(|c| *c.borrow_mut() = None);
        CHECKED_GRID.with(|c| *c.borrow_mut() = None);
    }
}

/// Looks at the page in view: what it shows (kept for automatic mode), and, when `speak` is on, what is worth
/// saying about it: whether it is there, which way to move it, which way up it is.
fn look_at_page(hwnd: HWND, frame: &crate::camera_capture::LiveFrame, grid: &[u8], now: f64, speak: bool) {
    // Looking at the picture takes a moment; every other look is enough.
    let n = TICKS.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    if n % 2 != 0 {
        return;
    }
    let mut state = State::of(crate::page_guide::analyse(&frame.rgb(480)));
    CURRENT_STATE.with(|c| *c.borrow_mut() = Some(state.clone()));
    let page_whole = matches!(state, State::Good | State::Snug);

    // Which way up: only worth asking of a whole page that is lying still, once for each page, and not when
    // pages are turned upright for you anyway.
    let turns_for_you = get_checked(hwnd, CC_ID_ORIENT_CHECK);
    if let Some(turn) = ORIENT_RESULT.lock().ok().and_then(|mut r| r.take()) {
        TURN_HINT.with(|c| *c.borrow_mut() = (turn != 0).then_some(turn));
    }
    if speak && page_whole && !turns_for_you && crate::ocr_tesseract::is_available() {
        let changed = CHECKED_GRID.with(|c| c.borrow().as_deref().is_none_or(|p| crate::camera_capture::changed_fraction(p, grid) > crate::camera_capture::NEW_PAGE_FRACTION));
        if changed {
            TURN_HINT.with(|c| *c.borrow_mut() = None);
            if STILL_TICKS.with(|c| c.get()) >= 3 && !ORIENT_BUSY.swap(true, Ordering::SeqCst) {
                CHECKED_GRID.with(|c| *c.borrow_mut() = Some(grid.to_vec()));
                let picture = frame.rgb(1600);
                std::thread::spawn(move || {
                    // The same decision a picture's turning makes: sure from the orientation, or by reading it both ways.
                    let turn = crate::image_processing::find_turn(&picture).unwrap_or(0);
                    if let Ok(mut r) = ORIENT_RESULT.lock() {
                        *r = Some(turn);
                    }
                    ORIENT_BUSY.store(false, Ordering::SeqCst);
                });
            }
        }
        if let Some(turned) = TURN_HINT.with(|c| *c.borrow()).and_then(State::turn) {
            state = turned;
        }
    } else if !page_whole {
        TURN_HINT.with(|c| *c.borrow_mut() = None);
    }
    if !speak {
        return;
    }
    if let Some(words) = GUIDE.with(|g| g.borrow_mut().feed(state, now)) {
        set_text(hwnd, CC_ID_STATUS, &words);
        crate::announce_for_screen_reader(words);
    }
}

/// Hides the dialog and lets the camera go.
fn close_dialog(hwnd: HWND) {
    stop_watching(hwnd);
    drop_session();
    // Pages still being read carry on, and are added (and announced) when they are done.
    let waiting = PENDING.load(Ordering::SeqCst);
    if waiting > 0 {
        crate::announce_for_screen_reader(format!(
            "{waiting} page{} still being read. ScanMaster will tell you when {} ready.",
            if waiting == 1 { " is" } else { "s are" },
            if waiting == 1 { "it is" } else { "they are" }
        ));
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.camera_auto", get_checked(hwnd, CC_ID_AUTO_CHECK));
        let _ = db.set_setting_bool("prefs.camera_ocr", get_checked(hwnd, CC_ID_OCR_CHECK));
        let _ = db.set_setting_int("prefs.camera_place", get_combo(hwnd, CC_ID_PLACE_COMBO) as i32);
        let _ = db.set_setting_bool("prefs.camera_edges", get_checked(hwnd, CC_ID_EDGES_CHECK));
        let _ = db.set_setting_bool("prefs.camera_orient", get_checked(hwnd, CC_ID_ORIENT_CHECK));
        let _ = db.set_setting_bool("prefs.camera_guide", get_checked(hwnd, CC_ID_GUIDE_CHECK));
        let _ = db.set_setting_bool("prefs.camera_cleanup", get_checked(hwnd, CC_ID_CLEANUP_CHECK));
        let _ = db.set_setting_int("prefs.camera_engine", get_combo(hwnd, CC_ID_ENGINE_COMBO) as i32);
        let _ = db.set_setting_bool("prefs.camera_proofread", get_checked(hwnd, CC_ID_PROOFREAD_CHECK));
        let _ = db.set_setting_bool("prefs.camera_describe", get_checked(hwnd, CC_ID_DESCRIBE_CHECK));
        let _ = db.set_setting("prefs.camera_lang", &selected_language(hwnd));
    }
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            close_dialog(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_WATCH => {
            watch_tick(hwnd);
            LRESULT(0)
        }
        CC_WM_PAGES_READY => {
            pages_ready(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                CC_ID_CLOSE_BTN => close_dialog(hwnd),
                CC_ID_REFRESH_BTN => {
                    stop_watching(hwnd);
                    refresh_cameras(hwnd);
                    // Focus the refreshed list; if it's empty, say so.
                    if CAMERAS.with(|c| c.borrow().is_empty()) {
                        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
                        let _ = crate::show_message_box(hwnd, "No cameras found. Connect a camera and press Refresh.", "Camera Capture");
                    } else {
                        framework::focus_control(hwnd, CC_ID_CAMERA_COMBO);
                        start_viewing(hwnd);
                    }
                }
                CC_ID_CAMERA_COMBO if code == 1 /* CBN_SELCHANGE */ => {
                    // A different camera: let the old one go; the watching carries on with the new one.
                    stop_watching(hwnd);
                    drop_session();
                    start_viewing(hwnd);
                }
                CC_ID_GUIDE_CHECK => {
                    if get_checked(hwnd, CC_ID_GUIDE_CHECK) {
                        start_viewing(hwnd);
                    } else if get_checked(hwnd, CC_ID_AUTO_CHECK) {
                        set_text(hwnd, CC_ID_STATUS, "The guidance is off. Automatic mode is still on.");
                    } else {
                        stop_watching(hwnd);
                        set_text(hwnd, CC_ID_STATUS, "The guidance is off.");
                        crate::announce_for_screen_reader("Guidance off.".to_string());
                    }
                }
                CC_ID_ORIENT_CHECK => {
                    TURN_HINT.with(|c| *c.borrow_mut() = None);
                    CHECKED_GRID.with(|c| *c.borrow_mut() = None);
                    if get_checked(hwnd, CC_ID_ORIENT_CHECK) && !crate::ocr_tesseract::is_available() {
                        let text = "Turning pages upright needs Tesseract, which is not installed; only pages whose lines run sideways are caught without it.";
                        set_text(hwnd, CC_ID_STATUS, text);
                    }
                }
                CC_ID_OCR_CHECK => {
                    check_engine_ready(hwnd);
                    update_ocr_controls(hwnd);
                }
                CC_ID_DESCRIBE_CHECK => check_engine_ready(hwnd),
                CC_ID_ENGINE_COMBO if code == 1 /* CBN_SELCHANGE */ => {
                    fill_languages(hwnd, None);
                    update_ocr_controls(hwnd);
                    check_engine_ready(hwnd);
                }
                CC_ID_AUTO_CHECK => {
                    if get_checked(hwnd, CC_ID_AUTO_CHECK) {
                        start_viewing(hwnd);
                    } else if get_checked(hwnd, CC_ID_GUIDE_CHECK) {
                        set_text(hwnd, CC_ID_STATUS, "Automatic mode is off. The guidance is still on; press Take Picture when a page is ready.");
                        crate::announce_for_screen_reader("Automatic mode off.".to_string());
                    } else {
                        stop_watching(hwnd);
                        set_text(hwnd, CC_ID_STATUS, "Automatic mode is off. Press Take Picture when a page is ready.");
                        crate::announce_for_screen_reader("Automatic mode off.".to_string());
                    }
                }
                CC_ID_CAPTURE_BTN => {
                    take_picture(hwnd, false);
                    // Back on the button, ready for the next page.
                    framework::focus_control(hwnd, CC_ID_CAPTURE_BTN);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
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

fn set_checked(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            framework::set_checked(child, on);
        }
    }
}

fn get_checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::Controls::BST_CHECKED;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(child, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as u32 == BST_CHECKED.0 as u32;
        }
    }
    false
}

fn set_combo(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
}

fn get_combo(hwnd: HWND, id: i32) -> usize {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0.max(0) as usize;
        }
    }
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ids_are_all_different() {
        let ids = [
            CC_ID_CAMERA_COMBO, CC_ID_REFRESH_BTN, CC_ID_CAPTURE_BTN, CC_ID_OCR_CHECK, CC_ID_STATUS, CC_ID_AUTO_CHECK, CC_ID_PLACE_LABEL,
            CC_ID_PLACE_COMBO, CC_ID_EDGES_CHECK, CC_ID_ENGINE_LABEL, CC_ID_ENGINE_COMBO, CC_ID_LANG_LABEL, CC_ID_LANG_COMBO, CC_ID_AI_GROUP,
            CC_ID_PROOFREAD_CHECK, CC_ID_DESCRIBE_CHECK, CC_ID_ORIENT_CHECK, CC_ID_GUIDE_CHECK, CC_ID_CLEANUP_CHECK, CC_ID_CLOSE_BTN,
        ];
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
    }

    #[test]
    fn every_engine_is_listed_once_and_only_local_ones_take_a_language() {
        let mut seen: Vec<Engine> = Vec::new();
        for (e, label) in ENGINES {
            assert!(!seen.contains(e) && !label.is_empty());
            seen.push(*e);
        }
        assert!(Engine::Tesseract.uses_language() && !Engine::Mistral.uses_language() && !Engine::Ai.uses_language());
        assert_eq!(Engine::Paddle.language_list(), "PaddleOCR");
        assert_eq!(Engine::Datalab.scanner_engine(), OcrEngine::Datalab);
    }

    #[test]
    fn a_few_letters_count_as_text_and_noise_does_not() {
        assert!(has_text("Hello") && has_text(" 421 "));
        assert!(!has_text(" .. - ") && !has_text("ab"));
    }
}
