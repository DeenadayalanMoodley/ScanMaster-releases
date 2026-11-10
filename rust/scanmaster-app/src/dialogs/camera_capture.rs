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
//! the text, and describe a picture that has no text. Cutting, cleaning up and
//! reading run on a worker thread, so the camera is watched for the next page
//! meanwhile.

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
use crate::scanner::{CloudOcrKeys, InsertPosition, OcrEngine, ScannedPage};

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
    processing: crate::image_processing::ScanProcessing,
    ocr: Option<OcrJob>,
}

static JOBS: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
static READY: Mutex<Vec<ScannedPage>> = Mutex::new(Vec::new());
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
}

pub(crate) fn show_camera_capture_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    PAGES_ADDED.with(|c| c.set(0));
    let db = crate::preferences_db_for_dialogs();
    let default_ocr = db
        .as_ref()
        .map(|db| db.get_setting_bool("prefs.ai_proofread_ocr_default", false) || db.get_setting_bool("prefs.ai_describe_images_default", false))
        .unwrap_or(false);
    set_checked(hwnd, CC_ID_OCR_CHECK, db.as_ref().map_or(default_ocr, |db| db.get_setting_bool("prefs.camera_ocr", default_ocr)));
    set_checked(hwnd, CC_ID_AUTO_CHECK, false);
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
    // Automatic mode is remembered, and starts once the camera is ready.
    if db.is_some_and(|db| db.get_setting_bool("prefs.camera_auto", false)) && CAMERAS.with(|c| !c.borrow().is_empty()) {
        set_checked(hwnd, CC_ID_AUTO_CHECK, true);
        start_watching(hwnd);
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
    framework::control(hwnd, instance, &button_class, "Detect page &edges: cut each picture to the page and straighten it", framework::CHECKBOX_STYLE, 12, 68, 470, 20, CC_ID_EDGES_CHECK);

    framework::control(hwnd, instance, &static_class, "&Place pages:", 0, 12, 100, 90, 18, CC_ID_PLACE_LABEL);
    let place = framework::control(hwnd, instance, &combobox_class, "", combo_style, 106, 96, 220, 200, CC_ID_PLACE_COMBO);
    for item in ["After the current page", "Before the current page", "At the beginning", "At the end"] {
        add_combo_item(place, item);
    }

    framework::control(hwnd, instance, &button_class, "Run &OCR on each picture", framework::CHECKBOX_STYLE, 12, 130, 300, 20, CC_ID_OCR_CHECK);
    framework::control(hwnd, instance, &static_class, "OCR en&gine:", 0, 30, 158, 76, 18, CC_ID_ENGINE_LABEL);
    let engine = framework::control(hwnd, instance, &combobox_class, "", combo_style, 110, 154, 374, 220, CC_ID_ENGINE_COMBO);
    for (_, label) in ENGINES {
        add_combo_item(engine, label);
    }
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 30, 188, 80, 18, CC_ID_LANG_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 110, 184, 220, 220, CC_ID_LANG_COMBO);
    framework::control(hwnd, instance, &button_class, "AI assistance", framework::GROUPBOX_STYLE, 12, 216, 472, 74, CC_ID_AI_GROUP);
    framework::control(hwnd, instance, &button_class, "Proo&fread the text with AI", framework::CHECKBOX_STYLE, 24, 234, 300, 20, CC_ID_PROOFREAD_CHECK);
    framework::control(hwnd, instance, &button_class, "If a picture has no text, de&scribe it with AI", framework::CHECKBOX_STYLE, 24, 258, 400, 20, CC_ID_DESCRIBE_CHECK);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 300, 472, 84, CC_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Take Picture", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 396, 110, 26, CC_ID_CAPTURE_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 394, 396, 90, 26, CC_ID_CLOSE_BTN);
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

/// Takes the photo now, with the shutter sound, and sends it off to be cleaned up and added as a page.
fn take_picture(hwnd: HWND, automatic: bool) {
    if !ensure_session(hwnd) {
        return;
    }
    // The sound comes first, so it is heard as the picture is taken.
    crate::earcons::play(&["camera_shutter"]);
    let photo = SESSION.with(|s| s.borrow().as_ref().map(|s| s.photo()));
    let Some(photo) = photo else { return };
    match photo {
        Ok(bytes) => {
            WATCHER.with(|w| w.borrow_mut().photo_taken());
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
                processing: crate::image_processing::ScanProcessing::load(),
                ocr,
            };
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
            let _ = sender.lock().map(|tx| tx.send(job));
            set_text(hwnd, CC_ID_STATUS, if automatic { "Picture taken. Processing it; keep turning pages." } else { "Picture taken. Processing it…" });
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

/// On the worker thread: cuts the picture to the page, cleans it up (a book spread can become two pages), reads
/// it if asked, and hands the pages back to the UI thread.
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
        let text = job.ocr.as_ref().map(|o| read_picture(o, &image, &mut notes)).unwrap_or_default();
        pages.push(ScannedPage::new(image, &text));
    }
    if !notes.is_empty() {
        if let Ok(mut s) = STATUS_FROM_WORKER.lock() {
            *s = Some(notes.join(" "));
        }
    }
    if let Ok(mut ready) = READY.lock() {
        ready.extend(pages);
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(job.hwnd_raw as *mut _)), CC_WM_PAGES_READY, WPARAM(0), LPARAM(0));
    }
}

/// On the UI thread: adds the finished pages to the document.
fn pages_ready(hwnd: HWND) {
    let pages: Vec<ScannedPage> = READY.lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default();
    let position = position_of(hwnd);
    let mut last = None;
    for page in pages {
        let Some(index) = crate::with_active_editor(|editor| super::scan::insert_scanned_page(editor, &page, position)) else { continue };
        crate::insert_scanned_page_image(index, &page.image_bytes);
        PAGES_ADDED.with(|c| c.set(c.get() + 1));
        last = Some(index + 1);
    }
    let Some(number) = last else { return };
    let note = STATUS_FROM_WORKER.lock().ok().and_then(|mut s| s.take());
    let added = PAGES_ADDED.with(|c| c.get());
    let mut status = format!("Added page {number} ({added} added in all).");
    if let Some(n) = note {
        status = format!("{status} {n}");
    }
    set_text(hwnd, CC_ID_STATUS, &status);
    crate::announce_for_screen_reader(format!("Page {number} added."));
}

/// Automatic mode on: the camera is looked at every fifth of a second.
fn start_watching(hwnd: HWND) {
    if !ensure_session(hwnd) {
        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
        return;
    }
    let reason = SESSION.with(|s| s.borrow().as_ref().and_then(|s| s.no_frames.clone()));
    if let Some(reason) = reason {
        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
        let text = format!("Automatic mode is not available with this camera: {reason}. Use Take Picture instead.");
        set_text(hwnd, CC_ID_STATUS, &text);
        let _ = crate::show_message_box(hwnd, &text, "Capture from Camera");
        return;
    }
    WATCHER.with(|w| w.borrow_mut().reset());
    STARTED.with(|c| c.set(Some(std::time::Instant::now())));
    unsafe {
        SetTimer(Some(hwnd), TIMER_WATCH, WATCH_MS, None);
    }
    let text = "Automatic mode is on. Put a page under the camera and hold it still for a second; the picture is taken, with a shutter sound, and added as a page. Turn the page and do it again.";
    set_text(hwnd, CC_ID_STATUS, text);
    crate::announce_for_screen_reader("Automatic mode on. Hold each page still for a second.".to_string());
}

fn stop_watching(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_WATCH);
    }
}

fn watch_tick(hwnd: HWND) {
    if !get_checked(hwnd, CC_ID_AUTO_CHECK) {
        stop_watching(hwnd);
        return;
    }
    let frame = SESSION.with(|s| s.borrow().as_ref().map(|s| s.motion_frame()));
    match frame {
        Some(Ok(Some(f))) => {
            let now = STARTED.with(|c| c.get()).map_or(0.0, |t| t.elapsed().as_secs_f64());
            if WATCHER.with(|w| w.borrow_mut().feed(&f, now)) {
                take_picture(hwnd, true);
                // Taking the photo took a moment: judge stillness afresh.
                WATCHER.with(|w| w.borrow_mut().reset());
            }
        }
        Some(Ok(None)) | None => {}
        Some(Err(e)) => {
            stop_watching(hwnd);
            set_checked(hwnd, CC_ID_AUTO_CHECK, false);
            let text = format!("Lost sight of the camera ({e}). Automatic mode is off; use Take Picture, or turn it on again.");
            set_text(hwnd, CC_ID_STATUS, &text);
            crate::announce_for_screen_reader("Automatic mode off: the camera stopped answering.".to_string());
        }
    }
}

/// Hides the dialog and lets the camera go.
fn close_dialog(hwnd: HWND) {
    stop_watching(hwnd);
    drop_session();
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.camera_auto", get_checked(hwnd, CC_ID_AUTO_CHECK));
        let _ = db.set_setting_bool("prefs.camera_ocr", get_checked(hwnd, CC_ID_OCR_CHECK));
        let _ = db.set_setting_int("prefs.camera_place", get_combo(hwnd, CC_ID_PLACE_COMBO) as i32);
        let _ = db.set_setting_bool("prefs.camera_edges", get_checked(hwnd, CC_ID_EDGES_CHECK));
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
                    let was_auto = get_checked(hwnd, CC_ID_AUTO_CHECK);
                    stop_watching(hwnd);
                    refresh_cameras(hwnd);
                    // Focus the refreshed list; if it's empty, say so.
                    if CAMERAS.with(|c| c.borrow().is_empty()) {
                        set_checked(hwnd, CC_ID_AUTO_CHECK, false);
                        let _ = crate::show_message_box(hwnd, "No cameras found. Connect a camera and press Refresh.", "Camera Capture");
                    } else {
                        framework::focus_control(hwnd, CC_ID_CAMERA_COMBO);
                        if was_auto {
                            start_watching(hwnd);
                        }
                    }
                }
                CC_ID_CAMERA_COMBO if code == 1 /* CBN_SELCHANGE */ => {
                    // A different camera: let the old one go; automatic mode carries on with the new one.
                    stop_watching(hwnd);
                    drop_session();
                    if get_checked(hwnd, CC_ID_AUTO_CHECK) {
                        start_watching(hwnd);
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
                        start_watching(hwnd);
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
            CC_ID_PROOFREAD_CHECK, CC_ID_DESCRIBE_CHECK, CC_ID_CLOSE_BTN,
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
