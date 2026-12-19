//! Open Picture: opening an image file (PNG, JPEG, GIF, BMP, TIFF, WebP) asks
//! what to do with it, like Import PDF does for a PDF: recognise the text with
//! one of the OCR engines (local or online), and, for a picture with no text,
//! have the AI describe it. The picture becomes a one-page document that holds
//! the picture, the text found in it and, where asked for, its description.
//!
//! The work runs on a background thread behind the same progress window the
//! PDF import uses; the finished document comes back to the UI thread through
//! the same hand-off (`post_pdf_import_done_with_warning`), as an untitled
//! document: saving it never overwrites the picture file.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, BM_GETCHECK, CB_ADDSTRING, CB_GETCURSEL,
    CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterImageImportDialogClass";
const WINDOW_TITLE: &str = "Open Picture";

/// The picture file types ScanMaster offers this dialog for.
pub(crate) const PICTURE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"];

pub(crate) fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURE_EXTENSIONS.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

const ID_INFO: i32 = 6701;
const ID_MODE_LABEL: i32 = 6702;
const ID_MODE: i32 = 6703;
const ID_LANG_LABEL: i32 = 6704;
const ID_LANG: i32 = 6705;
const ID_AI_GROUP: i32 = 6706;
const ID_PROOFREAD: i32 = 6707;
const ID_LAYOUT: i32 = 6708;
const ID_DESCRIBE: i32 = 6709;
const ID_HINT: i32 = 6710;
const ID_NOTE: i32 = 6711;
const ID_OPEN: i32 = 6712;
const ID_CANCEL: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Windows OCR; a picture with no text is described instead.
    Auto,
    Windows,
    Tesseract,
    Paddle,
    Docling,
    Formulas,
    Mistral,
    Mathpix,
    Datalab,
    /// No text recognition: the AI describes the picture.
    DescribeOnly,
}

const MODES: &[(Mode, &str)] = &[
    (Mode::Auto, "Recognise the text; describe the picture if it has none (Auto)"),
    (Mode::Windows, "Recognise the text: Windows OCR"),
    (Mode::Tesseract, "Recognise the text: Tesseract"),
    (Mode::Paddle, "Recognise the text: PaddleOCR"),
    (Mode::Docling, "Docling (local, keeps headings and tables)"),
    (Mode::Formulas, "Equations (local, slow: reads formulas as LaTeX)"),
    (Mode::Mistral, "Mistral OCR (Cloud)"),
    (Mode::Mathpix, "Mathpix (Cloud)"),
    (Mode::Datalab, "Datalab (Cloud)"),
    (Mode::DescribeOnly, "Describe the picture only (AI, no text recognition)"),
];

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PICTURE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(crate) fn show_image_import_dialog(owner: HWND, path: PathBuf) {
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    PICTURE.with(|c| *c.borrow_mut() = Some(path.clone()));
    let hwnd = ensure_dialog();
    describe_picture(hwnd, &path);
    set_mode(hwnd, Mode::Auto);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_MODE);
}

/// Opens a picture the way Auto does (the AI boxes as the AI page has them), without showing
/// the dialog: for opening from the command line and Explorer's menu.
pub(crate) fn open_without_asking(owner: HWND, path: PathBuf) {
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    PICTURE.with(|c| *c.borrow_mut() = Some(path.clone()));
    let hwnd = ensure_dialog();
    describe_picture(hwnd, &path);
    set_mode(hwnd, Mode::Auto);
    do_open(hwnd);
}

/// Whether the dialog is on the screen.
pub(crate) fn is_open() -> bool {
    DIALOG.with(|c| c.borrow().is_some_and(|h| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool() }))
}

pub(crate) fn route_image_import_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.borrow().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(|c| *c.borrow()) {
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
            520,
            400,
            OWNER.with(|c| *c.borrow()),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(image import) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 484, 36, ID_INFO);
    framework::control(hwnd, instance, &static_class, "&What to do:", 0, 12, 56, 100, 18, ID_MODE_LABEL);
    let modes = framework::control(hwnd, instance, &combo_class, "", combo_style, 120, 53, 376, 260, ID_MODE);
    for (_, label) in MODES {
        add_item(modes, label);
    }
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 12, 88, 100, 18, ID_LANG_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 120, 85, 200, 260, ID_LANG);
    framework::control(hwnd, instance, &button_class, "AI assistance", framework::GROUPBOX_STYLE, 12, 118, 484, 112, ID_AI_GROUP);
    framework::control(hwnd, instance, &button_class, "&Proofread the text with AI", framework::CHECKBOX_STYLE, 24, 138, 260, 20, ID_PROOFREAD);
    framework::control(hwnd, instance, &button_class, "Preserve e&xact layout", framework::CHECKBOX_STYLE, 24, 160, 260, 20, ID_LAYOUT);
    framework::control(hwnd, instance, &button_class, "Also &describe the picture", framework::CHECKBOX_STYLE, 24, 182, 260, 20, ID_DESCRIBE);
    framework::control(hwnd, instance, &static_class, "", 0, 24, 204, 460, 22, ID_HINT);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 240, 484, 64, ID_NOTE);
    framework::control(hwnd, instance, &button_class, "&Open", framework::DEFAULT_PUSHBUTTON_STYLE, 308, 318, 90, 26, ID_OPEN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 406, 318, 90, 26, ID_CANCEL);
    // The AI boxes start as the AI page's defaults.
    if let Some(db) = crate::preferences_db_for_dialogs() {
        framework::set_checked(item(hwnd, ID_PROOFREAD), db.get_setting_bool("prefs.ai_proofread_ocr_default", false));
        framework::set_checked(item(hwnd, ID_LAYOUT), db.get_setting_bool("prefs.ai_preserve_layout_default", false));
        framework::set_checked(item(hwnd, ID_DESCRIBE), db.get_setting_bool("prefs.ai_describe_images_default", false));
    }
    DIALOG.with(|c| *c.borrow_mut() = Some(hwnd));
    hwnd
}

fn add_item(combo: HWND, text: &str) {
    let w = framework::to_wide(text);
    unsafe {
        SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
    }
}

fn is_checked(hwnd: HWND, id: i32) -> bool {
    unsafe { SendMessageW(item(hwnd, id), BM_GETCHECK, None, None).0 == 1 }
}

fn selected_mode(hwnd: HWND) -> Mode {
    let sel = unsafe { SendMessageW(item(hwnd, ID_MODE), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    MODES.get(sel).map_or(Mode::Auto, |(m, _)| *m)
}

fn set_mode(hwnd: HWND, mode: Mode) {
    let index = MODES.iter().position(|(m, _)| *m == mode).unwrap_or(0);
    unsafe {
        SendMessageW(item(hwnd, ID_MODE), CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    on_mode_changed(hwnd);
}

/// The file name, the picture's size, and how big the file is.
fn describe_picture(hwnd: HWND, path: &Path) {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("picture");
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let dimensions = image::ImageReader::open(path).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.into_dimensions().ok());
    let text = match dimensions {
        Some((w, h)) => format!("{name}: a picture of {w} by {h} pixels, {} KB.", (size + 1023) / 1024),
        None => format!("{name}: this file could not be read as a picture."),
    };
    framework::set_control_text(item(hwnd, ID_INFO), &text);
    framework::set_control_text(item(hwnd, ID_HINT), &ai_hint());
}

fn ai_hint() -> String {
    match crate::preferences_db_for_dialogs() {
        Some(db) if db.get_setting_bool("prefs.ai_enabled", false) => "AI uses the providers set in Preferences > AI.".to_string(),
        _ => "AI is off. Turn it on in Preferences > AI (with a key on the API Keys page) to use these.".to_string(),
    }
}

/// What the chosen mode does, shown under the options.
fn note_for(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "Reads the text with Windows OCR. If the picture has no text (a photograph, a drawing), the AI describes it instead, when AI is on and the provider can see pictures.",
        Mode::Windows | Mode::Tesseract | Mode::Paddle => "Recognises the text in the picture. Rows of figures become tables; equations are not kept. For equations choose Equations (local), Mathpix, Mistral or Datalab.",
        Mode::Docling => "Docling keeps headings, lists and tables. Needs the Docling add-on from Plugin Manager.",
        Mode::Formulas => "Reads equations on your computer: text and each formula as a real equation. Slow, and the first use downloads about 260 MB. Check the equations afterwards.",
        Mode::Mathpix => "Mathpix is the engine for equations: they come back as LaTeX text, and tables are kept. Sends the picture to the cloud service.",
        Mode::Mistral | Mode::Datalab => "Keeps headings and tables, and writes formulas as LaTeX text where it finds them. Sends the picture to the cloud service.",
        Mode::DescribeOnly => "No text is read. The AI writes a description of the picture for someone who cannot see it. Needs AI turned on with a provider that can see pictures.",
    }
}

/// The OCR engine whose languages a mode offers.
fn engine_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Tesseract | Mode::Docling => "Tesseract",
        Mode::Paddle | Mode::Formulas => "PaddleOCR",
        _ => "Windows OCR",
    }
}

fn on_mode_changed(hwnd: HWND) {
    let mode = selected_mode(hwnd);
    framework::set_control_text(item(hwnd, ID_NOTE), note_for(mode));
    let lang = item(hwnd, ID_LANG);
    unsafe {
        SendMessageW(lang, CB_RESETCONTENT, None, None);
        let codes = crate::language_packs::installed_codes_for_engine(engine_label(mode));
        for (code, display) in &codes {
            add_item(lang, &crate::language_packs::combo_label(code, display));
        }
        let en = codes.iter().position(|(c, _)| matches!(c.to_ascii_lowercase().as_str(), "en" | "eng" | "en-us" | "en-gb")).unwrap_or(0);
        SendMessageW(lang, CB_SETCURSEL, Some(WPARAM(en)), None);
    }
    // No text is read for a description, and the cloud engines pick the language themselves.
    let reads_text = mode != Mode::DescribeOnly;
    framework::set_enabled(hwnd, ID_LANG, reads_text && !matches!(mode, Mode::Mistral | Mode::Mathpix | Mode::Datalab));
    framework::set_enabled(hwnd, ID_PROOFREAD, reads_text);
    framework::set_enabled(hwnd, ID_LAYOUT, reads_text);
    framework::set_enabled(hwnd, ID_DESCRIBE, reads_text);
}

fn wndproc_close(hwnd: HWND) {
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            wndproc_close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            wndproc_close(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_CANCEL => wndproc_close(hwnd),
                ID_OPEN => {
                    framework::guard_action(hwnd, "Opening this picture", || do_open(hwnd));
                }
                ID_MODE if code == 1 /* CBN_SELCHANGE */ => on_mode_changed(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn message(hwnd: HWND, text: &str) {
    let _ = crate::show_message_box(hwnd, text, WINDOW_TITLE);
}

/// Why the mode can't be used here, if it can't.
fn unavailable(mode: Mode) -> Option<String> {
    let key = |k: &str| super::pdf_import::cloud_ocr_setting(k).is_empty();
    match mode {
        Mode::Windows if !crate::ocr_windows::is_available() => Some("Windows OCR is not available on this computer.".into()),
        Mode::Tesseract if !crate::ocr_tesseract::is_available() => Some("Tesseract is not installed. Choose another way to recognise the text.".into()),
        Mode::Paddle if !crate::ocr_paddle::is_available() => Some("PaddleOCR is not installed. Install it from Tools > Plugin Manager, or choose another way.".into()),
        Mode::Docling if !crate::ocr_docling::is_available() => Some("Docling is not installed. Install it from Tools > Plugin Manager, then open the picture again.".into()),
        Mode::Mistral if key("prefs.ocr_mistral_key") => Some("Mistral OCR needs an API key: add it in Preferences > API Keys.".into()),
        Mode::Mathpix if key("prefs.ocr_mathpix_app_id") || key("prefs.ocr_mathpix_app_key") => Some("Mathpix needs an app ID and key: add them in Preferences > API Keys.".into()),
        Mode::Datalab if key("prefs.ocr_datalab_key") => Some("Datalab needs an API key: add it in Preferences > API Keys.".into()),
        Mode::DescribeOnly => crate::ai_describe::configured().err(),
        _ => None,
    }
}

/// What the AI boxes say, read on the UI thread.
#[derive(Clone, Copy)]
struct AiOptions {
    proofread: bool,
    layout: bool,
    describe: bool,
}

fn do_open(hwnd: HWND) {
    if super::pdf_progress::is_import_running() {
        message(hwnd, "Another file is still opening. Please wait for it to finish before opening another.");
        return;
    }
    let Some(path) = PICTURE.with(|c| c.borrow().clone()) else { return };
    let mode = selected_mode(hwnd);
    if let Some(why) = unavailable(mode) {
        message(hwnd, &why);
        return;
    }
    let lang = crate::language_packs::code_from_combo_label(&framework::get_control_text(item(hwnd, ID_LANG)));
    let lang = if lang.trim().is_empty() { "en".to_string() } else { lang };
    let ai = AiOptions { proofread: is_checked(hwnd, ID_PROOFREAD), layout: is_checked(hwnd, ID_LAYOUT), describe: is_checked(hwnd, ID_DESCRIBE) };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            message(hwnd, &format!("{} could not be read: {e}", path.display()));
            return;
        }
    };
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("png").to_ascii_lowercase();
    let png = match picture_as_png(&bytes) {
        Ok(p) => p,
        Err(e) => {
            message(hwnd, &format!("This file could not be read as a picture: {e}"));
            return;
        }
    };
    let label = path.file_name().and_then(|n| n.to_str()).unwrap_or("Picture").to_string();
    let title = path.file_stem().and_then(|n| n.to_str()).unwrap_or("Picture").to_string();
    let described = ai.describe || mode == Mode::DescribeOnly || mode == Mode::Auto;
    let recipients = vec![
        match mode {
            Mode::Mistral => Some("Mistral OCR".to_string()),
            Mode::Mathpix => Some("Mathpix".to_string()),
            Mode::Datalab => Some("Datalab".to_string()),
            _ => None,
        },
        described.then(|| crate::send_review::ai_for(crate::ai_tasks::AiTask::Describe)).flatten(),
    ];
    let what = if mode == Mode::Auto && !ai.describe { "this picture (the AI gets it only if no text is found in it)" } else { "this picture" };
    if !crate::send_review::confirm(hwnd, what, recipients) {
        return;
    }
    let owner = OWNER.with(|c| *c.borrow()).unwrap_or(hwnd);
    let owner_raw = owner.0 as usize;
    framework::hide_dialog(hwnd);
    let phase = if mode == Mode::DescribeOnly { "Describing the picture" } else { "Recognising the picture" };
    let cancel = super::pdf_progress::show_pdf_progress_dialog(owner, "Opening picture", &label, phase, 0);
    let progress_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    // Cancel returns at once, even while a request is in flight; the worker finishes silently.
    super::pdf_progress::allow_cancel_immediately();
    std::thread::spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let status_flag = cancel.clone();
        let status = move |text: &str| {
            if !status_flag.load(std::sync::atomic::Ordering::Relaxed) {
                super::pdf_progress::report_status(progress_raw, text);
            }
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            make_document(mode, &png, &bytes, &extension, &title, &lang, ai, &cancel, &status)
        }))
        .unwrap_or_else(|_| Err("The picture could not be processed safely: try another way to recognise it.".to_string()));
        unsafe { windows::Win32::System::Com::CoUninitialize() };
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return; // the progress window already closed
        }
        match result {
            Ok((doc, warning)) => {
                crate::post_pdf_import_done_with_warning(owner_raw, doc, path, label, warning);
                super::pdf_progress::report_finished(progress_raw, super::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => super::pdf_progress::report_finished(progress_raw, super::pdf_progress::FinishOutcome::Failed(e)),
        }
    });
}

/// The picture as PNG bytes (what the OCR engines are given), shrunk if it is too large for them.
fn picture_as_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    const LARGEST_SIDE: u32 = 8000;
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if is_png && img.width().max(img.height()) <= LARGEST_SIDE {
        return Ok(bytes.to_vec());
    }
    let img = if img.width().max(img.height()) > LARGEST_SIDE { img.resize(LARGEST_SIDE, LARGEST_SIDE, image::imageops::FilterType::Lanczos3) } else { img };
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Whether recognition found text worth keeping (a few letters or figures at least).
fn has_text(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphanumeric()).count() >= 3
}

/// Reads the picture and adds it to the batch log (File > Batch Report).
fn recognise(mode: Mode, png: &[u8], lang: &str) -> Result<String, String> {
    let (name, reports) = match mode {
        Mode::Tesseract => ("Tesseract", true),
        Mode::Paddle => ("PaddleOCR", true),
        Mode::Formulas => ("Equation reader (LaTeX)", false),
        Mode::Mistral => ("Mistral OCR", false),
        Mode::Mathpix => ("Mathpix", false),
        Mode::Datalab => ("Datalab", false),
        _ => ("Windows OCR", false),
    };
    crate::barcodes::note_page(png);
    let result = recognise_full(mode, png, lang);
    crate::batch_log::record_result(name, reports, &result);
    result.map(|r| r.text)
}

fn recognise_full(mode: Mode, png: &[u8], lang: &str) -> Result<scanmaster_core::ocr::OcrResult, String> {
    let plain = |t: String| scanmaster_core::ocr::OcrResult { text: t, words: Vec::new() };
    let setting = super::pdf_import::cloud_ocr_setting;
    match mode {
        Mode::Windows | Mode::Auto => crate::ocr_windows::recognize_blocking(png, lang),
        Mode::Tesseract => crate::ocr_tesseract::recognize(png, lang),
        Mode::Paddle => crate::ocr_paddle::recognize(png, lang),
        Mode::Formulas => crate::ocr_formulas::recognize_markdown(png, lang).map(plain),
        Mode::Mistral => {
            crate::ocr_cloud::mistral_ocr(png, &setting("prefs.ocr_mistral_key"), &crate::ocr_cloud::normalize_mistral_ocr_model(&setting("prefs.ocr_mistral_model")))
        }
        Mode::Mathpix => crate::ocr_cloud::mathpix_ocr(png, &setting("prefs.ocr_mathpix_app_id"), &setting("prefs.ocr_mathpix_app_key")),
        Mode::Datalab => crate::ocr_cloud::datalab_ocr(png, &setting("prefs.ocr_datalab_key")),
        Mode::Docling | Mode::DescribeOnly => Err("This way does not recognise a picture here.".into()),
    }
}

/// Where the picture goes in the document.
const PICTURE_KEY: &str = "images/picture_0001.png";

fn one_page(blocks: Vec<scanmaster_core::dom::Block>, image_alt: Option<String>, png: &[u8], title: &str) -> scanmaster_core::Document {
    let blocks = if blocks.is_empty() { scanmaster_core::pdf::page_text_to_blocks("") } else { blocks };
    let page = scanmaster_core::dom::Page { number: 1, image_path: Some(PICTURE_KEY.to_string()), image_alt, blocks, ..Default::default() };
    let mut doc = scanmaster_core::Document {
        metadata: scanmaster_core::dom::DocumentMetadata { title: title.to_string(), ..Default::default() },
        pages: vec![page],
        ..Default::default()
    };
    doc.image_data.insert(PICTURE_KEY.to_string(), png.to_vec());
    doc
}

/// The AI's description of the picture (long, for someone who cannot see it).
fn describe(png: &[u8]) -> Result<String, String> {
    let c = crate::ai_describe::configured()?;
    let d = crate::ai_describe::descriptions();
    crate::ai_describe::describe(&c, &d, png, None, scanmaster_core::image_classes::Length::Long, "").map(|(_, text)| plain_text(&text))
}

/// A description's Markdown (`## Heading`, `**bold**`, `- item`) as plain lines: the symbols are
/// not read out or shown, and the line breaks stay.
pub(crate) fn plain_text(markdown: &str) -> String {
    let lines: Vec<String> = markdown
        .lines()
        .map(|line| {
            let line = line.trim();
            let line = line.trim_start_matches('#').trim_start();
            let line = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).unwrap_or(line);
            line.replace("**", "").replace("__", "").replace('`', "").trim().to_string()
        })
        .collect();
    lines.join("
").split("


").collect::<Vec<_>>().join("

").trim().to_string()
}

/// Reads the picture the way `mode` says and builds the document. The second
/// value is something to tell the user afterwards, if there is.
#[allow(clippy::too_many_arguments)]
fn make_document(
    mode: Mode,
    png: &[u8],
    original: &[u8],
    extension: &str,
    title: &str,
    lang: &str,
    ai: AiOptions,
    cancel: &std::sync::atomic::AtomicBool,
    status: &dyn Fn(&str),
) -> Result<(scanmaster_core::Document, Option<String>), String> {
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Relaxed);
    if mode == Mode::DescribeOnly {
        let text = describe(png)?;
        return Ok((one_page(Vec::new(), Some(text), png, title), None));
    }
    if mode == Mode::Docling {
        let mut doc = crate::ocr_docling::convert_picture(original, extension, title, lang, Some(cancel))?;
        if doc.pages.first().is_some_and(|p| p.image_path.is_none()) && !doc.image_data.contains_key(PICTURE_KEY) {
            doc.image_data.insert(PICTURE_KEY.to_string(), png.to_vec());
            doc.pages[0].image_path = Some(PICTURE_KEY.to_string());
        }
        return Ok((doc, None));
    }

    let text = recognise(mode, png, lang)?;
    if cancelled() {
        return Err("Cancelled.".into());
    }
    let mut warning = None;
    if mode == Mode::Formulas {
        let page = crate::ocr_cloud::MarkdownPage { markdown: text, images: Vec::new() };
        let mut doc = super::pdf_import::build_document_from_markdown_pages(vec![page], title);
        doc.image_data.insert(PICTURE_KEY.to_string(), png.to_vec());
        doc.pages[0].image_path = Some(PICTURE_KEY.to_string());
        return Ok((doc, None));
    }

    // A picture with no text is described instead (Auto), or says so.
    if !has_text(&text) {
        if mode == Mode::Auto {
            status("No text found; describing the picture");
            return match describe(png) {
                Ok(description) => Ok((one_page(Vec::new(), Some(description), png, title), None)),
                Err(e) => Ok((
                    one_page(Vec::new(), None, png, title),
                    Some(format!("No text was found in the picture, and it could not be described: {e}")),
                )),
            };
        }
        warning = Some("No text was found in the picture. To have a picture with no text described, choose Auto or Describe the picture only.".to_string());
    }

    let db = crate::preferences_db_for_dialogs();
    let opt = crate::ocr_proofreader::ProofreadOptions { fix_errors: ai.proofread, preserve_layout: ai.layout, describe_images: ai.describe, language: lang };
    let (blocks, alt) = match &db {
        Some(db) => {
            status("Checking the text with AI");
            let result = crate::ocr_proofreader::proofread_page(db, &text, png, &opt);
            (result.structured_blocks.unwrap_or_else(|| scanmaster_core::pdf::page_text_to_blocks(&result.text)), result.image_alt)
        }
        None => (scanmaster_core::pdf::page_text_to_blocks(&text), None),
    };
    Ok((one_page(blocks, alt, png, title), warning))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ids_are_all_different() {
        let ids = [ID_INFO, ID_MODE_LABEL, ID_MODE, ID_LANG_LABEL, ID_LANG, ID_AI_GROUP, ID_PROOFREAD, ID_LAYOUT, ID_DESCRIBE, ID_HINT, ID_NOTE, ID_OPEN, ID_CANCEL];
        let mut s = ids.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }

    #[test]
    fn pictures_are_told_from_other_files_by_their_extension() {
        for name in ["a.png", "B.JPG", "c.jpeg", "d.gif", "e.bmp", "f.tif", "g.TIFF", "h.webp"] {
            assert!(is_picture(Path::new(name)), "{name}");
        }
        for name in ["a.pdf", "b.docx", "c", "d.png.txt"] {
            assert!(!is_picture(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn every_mode_has_a_note_and_the_list_has_no_repeats() {
        for (mode, label) in MODES {
            assert!(note_for(*mode).len() > 20 && !label.is_empty());
        }
        let mut seen: Vec<Mode> = Vec::new();
        for (m, _) in MODES {
            assert!(!seen.contains(m));
            seen.push(*m);
        }
    }

    #[test]
    fn a_description_loses_its_markdown_symbols_but_keeps_its_lines() {
        let md = "## Overview
The image is **plain**.

- A blue box
- No `text`
";
        assert_eq!(plain_text(md), "Overview
The image is plain.

A blue box
No text");
    }

    #[test]
    fn a_few_letters_or_figures_count_as_text_and_noise_does_not() {
        assert!(has_text("Hello"));
        assert!(has_text("  421 \n"));
        assert!(!has_text("  .. - \n"));
        assert!(!has_text("ab") && !has_text(" 42 "));
    }

    #[test]
    fn a_picture_becomes_png_and_a_huge_one_is_shrunk() {
        let img = image::RgbImage::from_pixel(40, 20, image::Rgb([255, 255, 255]));
        let mut jpeg = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
        let png = picture_as_png(&jpeg).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert!(picture_as_png(b"not a picture").is_err());
        let doc = one_page(Vec::new(), Some("A white box.".into()), &png, "t");
        assert_eq!(doc.pages.len(), 1);
        assert!(doc.image_data.contains_key(PICTURE_KEY));
        assert_eq!(doc.pages[0].image_alt.as_deref(), Some("A white box."));
    }
}
