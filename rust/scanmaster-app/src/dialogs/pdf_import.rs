//! PDF Import dialog - real fix for a confirmed user-reported bug: opening
//! a scanned/image-only PDF produced nothing but blank paragraphs ("just
//! carriage returns"), because `main.rs`'s `open_document_at_path` used to
//! send every `.pdf` straight through `scanmaster_core::pdf::import_pdf`
//! (plain PDF-content-stream text extraction, real but legitimately empty
//! for a page with no text layer) with no dialog and no OCR fallback at
//! all - despite this app already having three real, working local OCR
//! engines (`ocr_windows.rs`/`ocr_tesseract.rs`/`ocr_paddle.rs`, already
//! proven via the editor's "Recognize Only" command) that PDF import never
//! reached.
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/PdfImportDialog.xaml.cs` in shape (page
//! info line, method choice, language, DPI, AI assistance group, Import
//! button).
//!
//! **Real gap closed (2026-08-20, user-confirmed: "the AI features is not
//! in that dialog... it is not a true reflection from the C# port")**: the
//! "AI assistance" group (Proofread with AI / Preserve exact layout /
//! Describe embedded images, `PdfImportDialog.xaml` ~92-109) was
//! previously entirely absent - not a deliberate cut, a real, unflagged
//! gap. Now backed by a real port of `OcrProofreader.cs`
//! (`crate::ocr_proofreader`), run per-page on the OCR path only (matching
//! that module's own "optional AI step that runs after OCR" framing - the
//! fast text-extraction path has no OCR errors to fix and is left alone,
//! same scope line C#'s `OcrProofreader` doc comment implies).
//!
//! Two real, deliberate scope cuts remain vs the C# original, both
//! flagged rather than hidden:
//!   - No cloud OCR engines (Mistral/Mathpix/Datalab/Doctly/Tensorlake) -
//!     those don't exist anywhere in this Rust port yet (tracked separately
//!     in `docs/things-to-do.md` Phase C, Cloud OCR). Only the three local
//!     engines already real in this codebase are offered.
//!   - No "append to current document" option - multi-tab architecture
//!     means every opened file already gets its own tab; C#'s
//!     single-document model needed that choice, this one doesn't.
//!
//! Import runs on a background thread (rendering N pages via WinRT then
//! running OCR per page can take real time) - same "background thread +
//! `PostMessageW` back to the UI thread" pattern already established by
//! `dialogs::batch_audio` and `main.rs`'s own OCR-at-caret command, not a
//! new one invented here.

use std::cell::{Cell, RefCell};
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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPdfImportDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Import PDF";

pub(crate) const PDF_ID_INFO_LABEL: i32 = 6101;
pub(crate) const PDF_ID_METHOD_COMBO: i32 = 6102;
pub(crate) const PDF_ID_LANG_COMBO: i32 = 6103;
pub(crate) const PDF_ID_DPI_COMBO: i32 = 6104;
pub(crate) const PDF_ID_STATUS: i32 = 6105;
pub(crate) const PDF_ID_IMPORT_BTN: i32 = 6106;
pub(crate) const PDF_ID_CANCEL_BTN: i32 = 2;
pub(crate) const PDF_ID_AI_GROUP: i32 = 6107;
pub(crate) const PDF_ID_AI_PROOFREAD_CHECK: i32 = 6108;
pub(crate) const PDF_ID_AI_LAYOUT_CHECK: i32 = 6109;
pub(crate) const PDF_ID_AI_DESCRIBE_CHECK: i32 = 6110;
pub(crate) const PDF_ID_AI_HINT: i32 = 6111;

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Auto,
    Text,
    Windows,
    Tesseract,
    Paddle,
    /// Docling (local layout analysis; Plugin Manager add-on).
    Docling,
    /// Local page analysis that reads equations as LaTeX (`ocr_formulas.rs`).
    Formulas,
    // Real gap closed: these three used to not exist at all in this Rust
    // port (the module doc comment above used to flag this as a
    // deliberate, tracked scope cut) - `ocr_cloud.rs` now has real,
    // working clients for all three, so they're offered here exactly like
    // the three local engines.
    Mistral,
    Mathpix,
    Datalab,
}

const METHODS: &[(Method, &str)] = &[
    (Method::Auto, "Auto (Docling when installed, otherwise detect text vs. scanned)"),
    (Method::Text, "Text extraction only"),
    (Method::Windows, "Windows OCR"),
    (Method::Tesseract, "Tesseract"),
    (Method::Paddle, "PaddleOCR"),
    (Method::Docling, "Docling (local, keeps headings and tables)"),
    (Method::Formulas, "Equations (local, slow: reads formulas as LaTeX)"),
    (Method::Mistral, "Mistral OCR (Cloud)"),
    (Method::Mathpix, "Mathpix (Cloud)"),
    (Method::Datalab, "Datalab (Cloud)"),
];

const DPIS: &[u32] = &[150, 300, 600];

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PDF_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn show_pdf_import_dialog(hwnd_owner: HWND, path: PathBuf) {
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    PDF_PATH.with(|c| *c.borrow_mut() = Some(path.clone()));
    let hwnd = ensure_dialog();
    populate_info(hwnd, &path);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

/// Imports a PDF with the settings the dialog would start with (the method chosen
/// from what the PDF holds, the default language and the AI defaults), without
/// showing the dialog: for opening from the command line and Explorer's menu.
pub(crate) fn import_without_asking(hwnd_owner: HWND, path: PathBuf) {
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    PDF_PATH.with(|c| *c.borrow_mut() = Some(path.clone()));
    let hwnd = ensure_dialog();
    populate_info(hwnd, &path);
    do_import(hwnd);
}

/// Whether the dialog is on the screen.
pub(crate) fn is_open() -> bool {
    DIALOG.with(|c| c.borrow().is_some_and(|h| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool() }))
}

pub(crate) fn route_pdf_import_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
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
                CW_USEDEFAULT, CW_USEDEFAULT, 460, 400,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(pdf import) failed")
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
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003; // CBS_DROPDOWNLIST

    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 420, 36, PDF_ID_INFO_LABEL);

    framework::control(hwnd, instance, &static_class, "Import &method:", 0, 12, 56, 100, 18, 0);
    let method_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 120, 54, 300, 200, PDF_ID_METHOD_COMBO);
    for (_, label) in METHODS {
        add_combo_item(method_combo, label);
    }

    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 12, 86, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 120, 84, 100, 200, PDF_ID_LANG_COMBO);
    // Real content installed below by `repopulate_lang_combo` once the
    // method combo's real default (set by `populate_info`, which needs the
    // actual PDF's content) is known - see that function's own call.

    framework::control(hwnd, instance, &static_class, "&Resolution (DPI):", 0, 240, 86, 40, 18, 0);
    let dpi_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 280, 84, 80, 200, PDF_ID_DPI_COMBO);
    for dpi in DPIS {
        add_combo_item(dpi_combo, &dpi.to_string());
    }
    set_combo_sel(hwnd, PDF_ID_DPI_COMBO, 1); // 300

    // AI assistance group - real gap closed, direct port of C#'s
    // "AI assistance" GroupBox (`PdfImportDialog.xaml` ~92-109). Applies
    // to the OCR path only (see this module's own doc comment for why) -
    // still shown regardless of the currently-selected method, matching
    // C#'s own always-visible placement (the method combo can be changed
    // after these are set without losing the choice).
    framework::control(hwnd, instance, &button_class, "AI assistance", framework::GROUPBOX_STYLE, 12, 116, 420, 130, PDF_ID_AI_GROUP);
    let proofread_check = framework::control(hwnd, instance, &button_class, "&Proofread with AI", framework::CHECKBOX_STYLE, 24, 136, 200, 20, PDF_ID_AI_PROOFREAD_CHECK);
    let layout_check = framework::control(hwnd, instance, &button_class, "Preserve e&xact layout", framework::CHECKBOX_STYLE, 24, 160, 200, 20, PDF_ID_AI_LAYOUT_CHECK);
    let describe_check = framework::control(hwnd, instance, &button_class, "&Describe embedded images", framework::CHECKBOX_STYLE, 24, 184, 220, 20, PDF_ID_AI_DESCRIBE_CHECK);
    framework::control(hwnd, instance, &static_class, "", 0, 24, 210, 396, 30, PDF_ID_AI_HINT);

    apply_ai_defaults(hwnd, proofread_check, layout_check, describe_check);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 254, 420, 36, PDF_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Import", framework::PUSHBUTTON_STYLE, 258, 320, 90, 26, PDF_ID_IMPORT_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 358, 320, 90, 26, PDF_ID_CANCEL_BTN);
}

/// Direct port of C#'s `ApplyAiDefaults` (`PdfImportDialog.xaml.cs`
/// ~195-206): reads the same `prefs.ai_*` default keys C# uses (already
/// consulted elsewhere in this port for an unrelated purpose - see
/// `dialogs::camera_capture`'s own read of two of these same keys) and
/// sets the hint text based on whether AI is globally enabled. Checkbox
/// defaults are read regardless of `prefs.ai_enabled` - matches C#: the
/// actual proofread call gracefully no-ops if AI turns out to be
/// disabled, so there's no harm in the checkbox itself defaulting on.
fn apply_ai_defaults(hwnd: HWND, proofread: HWND, layout: HWND, describe: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    framework::set_checked(proofread, db.get_setting_bool("prefs.ai_proofread_ocr_default", false));
    framework::set_checked(layout, db.get_setting_bool("prefs.ai_preserve_layout_default", false));
    framework::set_checked(describe, db.get_setting_bool("prefs.ai_describe_images_default", false));

    let hint = if db.get_setting_bool("prefs.ai_enabled", false) {
        "AI features use the provider configured in Preferences > AI."
    } else {
        "AI is currently disabled. Add a provider key in Preferences > API Keys."
    };
    set_text(hwnd, PDF_ID_AI_HINT, hint);
}

thread_local! {
    /// The passwords typed for PDFs this session, by file: kept in memory only, so one file is asked for once.
    static PDF_PASSWORDS: RefCell<std::collections::HashMap<PathBuf, String>> = RefCell::new(Default::default());
}

enum UnlockFail {
    Read(String),
    NeedsPassword,
    Cancelled,
}

/// Reads a PDF and takes its protection off (see `scanmaster_core::pdf_lock`): a PDF that forbids copying or
/// assistive technology opens as it is meant to for a reader that reads it aloud; one with a password to open asks
/// for it (when `ask_from` is a window to ask from), again if it was wrong, and stops if that is cancelled.
fn read_unlocked(path: &std::path::Path, ask_from: Option<HWND>) -> Result<Vec<u8>, UnlockFail> {
    use scanmaster_core::pdf_lock::LockError;
    let raw = std::fs::read(path).map_err(|e| UnlockFail::Read(e.to_string()))?;
    let mut password = PDF_PASSWORDS.with(|m| m.borrow().get(path).cloned()).unwrap_or_default();
    let mut asked = false;
    loop {
        match scanmaster_core::pdf_lock::unlock(&raw, &password) {
            Ok(bytes) => {
                if !password.is_empty() {
                    PDF_PASSWORDS.with(|m| m.borrow_mut().insert(path.to_path_buf(), password.clone()));
                }
                return Ok(bytes);
            }
            Err(LockError::Other(e)) => return Err(UnlockFail::Read(e)),
            Err(_) => {
                let Some(owner) = ask_from else { return Err(UnlockFail::NeedsPassword) };
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("This PDF");
                let prompt = if asked {
                    format!("That password did not open {name}. Enter the password again:")
                } else {
                    format!("{name} is protected with a password. Enter the password to open it:")
                };
                match crate::show_password_dialog(owner, &prompt, "PDF password") {
                    Some(p) if !p.is_empty() => {
                        password = p;
                        asked = true;
                    }
                    _ => return Err(UnlockFail::Cancelled),
                }
            }
        }
    }
}

fn populate_info(hwnd: HWND, path: &std::path::Path) {
    set_text(hwnd, PDF_ID_STATUS, "");
    let bytes = match read_unlocked(path, None) {
        Ok(b) => b,
        Err(UnlockFail::NeedsPassword) => {
            set_text(hwnd, PDF_ID_INFO_LABEL, "This PDF is protected with a password. You will be asked for it when you import.");
            return;
        }
        Err(_) => {
            set_text(hwnd, PDF_ID_INFO_LABEL, "Could not read the file.");
            return;
        }
    };
    // Real bug found via manual click-through testing (2026-08-16): for an
    // image-only PDF with zero text operators at all, `pdf_extract`'s own
    // page-segmentation heuristic (built around detecting vertical gaps
    // between TEXT positions) degenerates badly and can report a wildly
    // wrong page count (a real 1-page scanned PDF showed as "Found 584
    // page(s)"). The real, authoritative page count is the one
    // `Windows.Data.Pdf` itself reports (`pdf_render::page_count_blocking`)
    // - the same count the OCR import loop actually iterates over - so
    // that's used for the displayed total. `check_text_pages`'s own
    // `text_pages` figure is kept for the "how many have real extractable
    // text" signal (and the Auto-detect default below), since that's a
    // real question `Windows.Data.Pdf`'s API doesn't answer at all - only
    // its unreliable TOTAL page count needed replacing, not the whole
    // function.
    let real_total = crate::pdf_render::page_count_blocking(&bytes).unwrap_or(0) as usize;
    let (_extract_total, text_pages) = scanmaster_core::pdf::check_text_pages(&bytes);
    let text_pages = text_pages.min(real_total);
    let image_pages = real_total.saturating_sub(text_pages);
    set_text(
        hwnd,
        PDF_ID_INFO_LABEL,
        &format!("Found {real_total} page(s): {text_pages} with extractable text, {image_pages} image-only (scanned)."),
    );
    let total = real_total;

    // Smart default, matching the C# dialog's own logic: all-text -> Text
    // only; zero-text -> Windows OCR; anything mixed -> Auto (detect).
    let default_idx = if total > 0 && text_pages == total {
        1 // Text extraction only
    } else if text_pages == 0 {
        2 // Windows OCR
    } else {
        0 // Auto
    };
    set_combo_sel(hwnd, PDF_ID_METHOD_COMBO, default_idx);
    repopulate_lang_combo(hwnd, METHODS[default_idx].0);
}

/// Real per-engine language list, replacing what used to be the same
/// hardcoded 10-code list regardless of which OCR method was selected -
/// see `language_packs::installed_codes_for_engine`'s own doc comment for
/// the full bug this fixes. `Auto` shows Windows OCR's list since it only
/// ever runs Windows OCR for whichever pages need OCR at all (see
/// `AutoResolution`), never Tesseract/Paddle; `Text` (no OCR at all)
/// keeps the same list rather than going empty, since the combo stays
/// visible and the user may switch methods again without reopening the
/// dialog.
fn method_engine_label(method: Method) -> &'static str {
    match method {
        // Docling OCRs scans with Tesseract, so it offers Tesseract's languages.
        Method::Tesseract | Method::Docling => "Tesseract",
        Method::Paddle | Method::Formulas => "PaddleOCR",
        // Cloud engines auto-detect language server-side and don't take a
        // language-pack argument at all (`ocr_cloud.rs`'s three functions
        // ignore `lang` entirely) - reusing Windows OCR's broad list here
        // just keeps the combo populated with something sensible rather
        // than going empty if the user switches methods without reopening
        // the dialog.
        // Auto hands everything to Docling when it's installed.
        Method::Auto if crate::ocr_docling::is_available() => "Tesseract",
        Method::Windows | Method::Auto | Method::Text | Method::Mistral | Method::Mathpix | Method::Datalab => "Windows OCR",
    }
}

/// Real gap closed here (found while comparing against
/// `PdfImportDialog.xaml.cs`'s own `PopulateLangs`): the C# original
/// searches the populated list for an English entry
/// (en/eng/en-US/en-GB) and only falls back to index 0 if none is found;
/// this port always selected index 0 outright, which only happens to
/// pick English when the underlying language-pack list happens to be
/// sorted that way.
/// What the chosen import method keeps, so a user who needs tables or
/// equations can pick an engine that has them (shown under the options).
fn method_note(method: Method) -> &'static str {
    match method {
        Method::Auto => "Auto: uses the PDF's own text where it is readable and recognises the rest. Rows of figures become tables; equations are not kept.",
        Method::Text => "Text only: uses the PDF's own text. Rows of figures become tables; headings are found only in capital letters; equations are not kept.",
        Method::Windows | Method::Tesseract | Method::Paddle => "Recognises each page image. Rows of figures become tables; equations are not kept. For equations choose Equations (local), Mathpix, Mistral or Datalab.",
        Method::Formulas => "Reads equations on your computer: headings, text and each formula as a real equation. Slow (about 15 seconds a page) and the first use downloads about 260 MB. Check the equations afterwards; any it cannot read are marked.",
        Method::Docling => "Docling keeps headings, lists and tables. Needs the Docling add-on from Plugin Manager.",
        Method::Mathpix => "Mathpix is the engine for equations: they come back as LaTeX text, and tables are kept. Sends the document to the cloud service.",
        Method::Mistral | Method::Datalab => "Keeps headings and tables, and writes formulas as LaTeX text where it finds them. Sends the document to the cloud service.",
    }
}

fn repopulate_lang_combo(hwnd: HWND, method: Method) {
    set_text(hwnd, PDF_ID_STATUS, method_note(method));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), PDF_ID_LANG_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        let codes = crate::language_packs::installed_codes_for_engine(method_engine_label(method));
        for (code, display) in &codes {
            add_combo_item(combo, &crate::language_packs::combo_label(code, display));
        }
        let en_idx = codes
            .iter()
            .position(|(code, _)| matches!(code.to_ascii_lowercase().as_str(), "en" | "eng" | "en-us" | "en-gb"))
            .unwrap_or(0);
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(en_idx)), Some(LPARAM(0)));
    }
}

fn repopulate_lang_combo_from_current_method(hwnd: HWND) {
    let method_idx = get_combo_sel(hwnd, PDF_ID_METHOD_COMBO);
    let method = METHODS.get(method_idx).map(|(m, _)| *m).unwrap_or(Method::Auto);
    repopulate_lang_combo(hwnd, method);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if !RUNNING.with(Cell::get) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 && !RUNNING.with(Cell::get) => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                PDF_ID_CANCEL_BTN if !RUNNING.with(Cell::get) => framework::hide_dialog(hwnd),
                PDF_ID_IMPORT_BTN => {
                    framework::guard_action(hwnd, "Importing this PDF", || do_import(hwnd));
                }
                PDF_ID_METHOD_COMBO if code == 1 /* CBN_SELCHANGE */ => repopulate_lang_combo_from_current_method(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn do_import(hwnd: HWND) {
    if RUNNING.with(Cell::get) { return; }
    // Real bug fixed here (part of the same audit as `pdf_progress::
    // is_import_running`'s own doc comment): `RUNNING` above only guards
    // against double-clicking Import within THIS dialog - it says nothing
    // about `main.rs::open_document_at_path`'s generic file-open path,
    // which shares the exact same single-instance progress dialog and
    // `PENDING_PDF_IMPORT` hand-off slot. Opening a large EPUB via File >
    // Open, then opening THIS dialog for a different PDF and clicking
    // Import before the first one finishes, would race the same way -
    // caught here too.
    if super::pdf_progress::is_import_running() {
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                Some(hwnd),
                PCWSTR(framework::to_wide("Another file is still opening. Please wait for it to finish before importing another.").as_ptr()),
                PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
        return;
    }
    let Some(path) = PDF_PATH.with(|c| c.borrow().clone()) else { return };
    let method_idx = get_combo_sel(hwnd, PDF_ID_METHOD_COMBO);
    let method = METHODS.get(method_idx).map(|(m, _)| *m).unwrap_or(Method::Auto);
    let lang = crate::language_packs::code_from_combo_label(&get_combo_text(hwnd, PDF_ID_LANG_COMBO));
    let lang = if lang.is_empty() { "en".to_string() } else { lang };
    let dpi: u32 = get_combo_text(hwnd, PDF_ID_DPI_COMBO).parse().unwrap_or(300);
    let ai_opts = PdfAiOptions {
        fix_errors: is_checked_id(hwnd, PDF_ID_AI_PROOFREAD_CHECK),
        preserve_layout: is_checked_id(hwnd, PDF_ID_AI_LAYOUT_CHECK),
        describe_images: is_checked_id(hwnd, PDF_ID_AI_DESCRIBE_CHECK),
    };

    if let Some(engine_name) = required_engine_name(method) {
        if !engine_is_available(method) {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(hwnd),
                    PCWSTR(framework::to_wide(&if method == Method::Docling {
                        "Docling is not installed. Install it from Tools > Plugin Manager, then import again.".to_string()
                    } else {
                        format!("{engine_name} is not available on this machine.")
                    }).as_ptr()),
                    PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK,
                )
            };
            return;
        }
    }

    let recipients = vec![
        match method {
            Method::Mistral => Some("Mistral OCR".to_string()),
            Method::Mathpix => Some("Mathpix".to_string()),
            Method::Datalab => Some("Datalab".to_string()),
            _ => None,
        },
        ai_opts.describe_images.then(|| crate::send_review::ai_for(crate::ai_tasks::AiTask::Describe)).flatten(),
    ];
    let what = format!("pictures of the pages of {}", path.file_name().and_then(|s| s.to_str()).unwrap_or("the PDF"));
    if !crate::send_review::confirm(hwnd, &what, recipients) {
        return;
    }

    let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled.pdf").to_string();
    let fallback_title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let bytes = match read_unlocked(&path, Some(hwnd)) {
        Ok(b) => b,
        Err(UnlockFail::Cancelled | UnlockFail::NeedsPassword) => return,
        Err(UnlockFail::Read(e)) => {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(hwnd),
                    PCWSTR(framework::to_wide(&format!("Could not read {}: {e}", path.display())).as_ptr()),
                    PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                )
            };
            return;
        }
    };
    let owner_hwnd_raw = OWNER_HWND.with(|c| c.borrow().map(|h| h.0 as usize)).unwrap_or(0);

    // Real gap closed here (user-reported: "if it is auto, and we have a
    // mix of text pages and scanned pages, only the scanned pages should
    // run through recognition"): Auto now classifies EVERY page
    // individually via `scanmaster_core::pdf::page_has_text` instead of
    // collapsing the whole document to one method - a real mix used to
    // fall back to running OCR "recognition" on every page, including
    // ones that already had perfectly good extractable text (confirmed
    // live: a real 387-page book with only 1 scanned page took ~3
    // minutes of unnecessary OCR). An all-text or all-scanned document
    // still takes the existing, simpler single-method paths below -
    // nothing to mix, no reason to pay the extra per-page bookkeeping.
    //
    // With the Docling add-on installed, Auto uses it for everything: it
    // handles text, scanned and mixed pages itself and keeps headings,
    // lists and tables, which plain text extraction and page OCR don't.
    let method = if method == Method::Auto && crate::ocr_docling::is_available() { Method::Docling } else { method };
    let auto_pages_text = (method == Method::Auto).then(|| scanmaster_core::pdf::extract_pages_text(&bytes).ok()).flatten();
    let auto_resolution = auto_pages_text.as_ref().map(|pages_text| classify_for_auto(pages_text));

    if matches!(auto_resolution, Some(AutoResolution::Mixed)) {
        let pages_text = auto_pages_text.unwrap();
        let total = match crate::pdf_render::page_count_blocking(&bytes) {
            Ok(n) => n,
            Err(e) => {
                let _ = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                        Some(hwnd),
                        PCWSTR(framework::to_wide(&format!("Could not open the PDF: {e}")).as_ptr()),
                        PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                        windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                    )
                };
                return;
            }
        };
        framework::hide_dialog(hwnd);
        let owner_hwnd = OWNER_HWND.with(|c| c.borrow().unwrap());
        let cancel_flag = super::pdf_progress::show_pdf_progress_dialog(owner_hwnd, "Importing PDF", &label, "Processing page", total);
        let progress_hwnd_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
        // Auto's OCR fallback is always Windows OCR, matching the
        // existing all-scanned default (`AutoResolution::AllScanned`
        // below resolves to `Method::Windows` too) - Tesseract/PaddleOCR
        // remain explicit user choices, never something Auto picks for you.
        let engine = crate::pdf_render::OcrEngineChoice::Windows;
        std::thread::spawn(move || {
            let progress_cb = |current: u32, total: u32| super::pdf_progress::report_progress(progress_hwnd_raw, current, total);
            match crate::pdf_render::render_and_ocr_mixed_blocking(&bytes, dpi, engine, &lang, &pages_text, progress_cb, &cancel_flag) {
                Ok(outcome) if outcome.cancelled => {
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Cancelled);
                }
                Ok(outcome) => {
                    let warning = ocr_failure_warning(outcome.failed_pages, outcome.pages.len(), outcome.first_error.as_deref());
                    let doc = build_document_from_mixed_pages(outcome.pages, &fallback_title, &ai_opts, &lang);
                    crate::post_pdf_import_done_with_warning(owner_hwnd_raw, doc, path, label, warning);
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Success);
                }
                Err(e) => {
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Failed(e));
                }
            }
        });
        return;
    }

    let effective_method = match auto_resolution {
        Some(AutoResolution::AllText) => Method::Text,
        Some(AutoResolution::AllScanned) => Method::Windows,
        Some(AutoResolution::Mixed) => unreachable!("handled above, returned already"),
        None => method,
    };

    // Real gap closed here (user-reported: a 584-page cloud-OCR import
    // came back completely blank - see `pdf_render::PdfOcrOutcome`'s own
    // doc comment for that bug, since fixed with retries; this is the
    // BETTER fix the user asked for on top of it): Mistral/Mathpix/
    // Datalab all separately accept a whole PDF directly and return every
    // page's text in ONE response - no `Windows.Data.Pdf` rendering, no
    // per-page HTTP call, no per-page rate-limit exposure at all. Tried
    // first for any of the three cloud engines; a real failure here
    // (provider-side size/page limit, bad credentials, network outage)
    // surfaces as a normal error message rather than silently falling
    // back to the slower per-page path - the user picked this engine
    // explicitly and should know if it genuinely didn't work, same as
    // any other Import failure.
    if let Some(mut cloud_call) = to_engine_choice(effective_method).and_then(|engine| crate::ocr_cloud::cloud_document_mode(&engine)) {
        framework::hide_dialog(hwnd);
        let owner_hwnd = OWNER_HWND.with(|c| c.borrow().unwrap());
        let phase = if effective_method == Method::Docling { "Analysing pages with Docling" } else { "Sending document to cloud OCR" };
        let cancel_flag = super::pdf_progress::show_pdf_progress_dialog(owner_hwnd, "Importing PDF", &label, phase, 0);
        let progress_hwnd_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
        if let crate::ocr_cloud::CloudDocumentCall::Docling { lang: l, title, cancel } = &mut cloud_call {
            *l = lang.clone();
            *title = fallback_title.clone();
            *cancel = Some(cancel_flag.clone()); // kills the Docling process
        }
        // Cancel always works and returns to the editor at once, even while a
        // request is in flight or a rate-limit retry is waiting (user report:
        // a failing Mistral import could not be cancelled and ScanMaster
        // looked frozen for minutes). The worker then finishes silently.
        super::pdf_progress::allow_cancel_immediately();
        let is_docling = effective_method == Method::Docling;
        let cancel_for_thread = cancel_flag.clone();
        std::thread::spawn(move || {
            let is_cancelled = || cancel_for_thread.load(std::sync::atomic::Ordering::Relaxed);
            let on_part = |done: u32, total: u32| {
                if !is_cancelled() {
                    super::pdf_progress::report_progress(progress_hwnd_raw, done, total);
                }
            };
            let status_flag = cancel_for_thread.clone();
            let status = Box::new(move |text: &str| {
                if !status_flag.load(std::sync::atomic::Ordering::Relaxed) {
                    super::pdf_progress::report_status(progress_hwnd_raw, text);
                }
            });
            let mut warning: Option<String> = None;
            let run = crate::ocr_cloud::with_context(cancel_for_thread.clone(), status, || cloud_call.run(&bytes, &on_part));
            if is_cancelled() {
                return; // the dialog already closed; drop whatever came back
            }
            let result = run.and_then(|(result, partial)| {
                warning = partial;
                match result {
                    crate::ocr_cloud::CloudDocumentResult::Pages(page_texts) => {
                        let pages: Vec<(Option<Vec<u8>>, String)> = page_texts.into_iter().map(|t| (None, t)).collect();
                        Ok(build_document_from_mixed_pages(pages, &fallback_title, &ai_opts, &lang))
                    }
                    crate::ocr_cloud::CloudDocumentResult::Markdown(pages) => {
                        let mut doc = build_document_from_markdown_pages(pages, &fallback_title);
                        // The figures the service cut out of the pages get real
                        // descriptions (for their type) instead of "Image on page N".
                        if ai_opts.describe_images && !doc.image_data.is_empty() && !is_cancelled() {
                            let status_flag = cancel_for_thread.clone();
                            let report = move |done: usize, total: usize| {
                                if !status_flag.load(std::sync::atomic::Ordering::Relaxed) && total > 0 {
                                    super::pdf_progress::report_status(progress_hwnd_raw, &format!("Describing figures ({done} of {total})"));
                                }
                            };
                            if let Err(e) = crate::ai_describe::configured().and_then(|c| crate::ai_describe::describe_document_figures(&c, &mut doc, &report)) {
                                warning = Some(format!("The figures could not be described: {e}"));
                            }
                        }
                        Ok(doc)
                    }
                    crate::ocr_cloud::CloudDocumentResult::Structured(mut doc) => {
                        // Docling's figures get descriptions for their type too.
                        if ai_opts.describe_images && !doc.image_data.is_empty() && !is_cancelled() {
                            let status_flag = cancel_for_thread.clone();
                            let report = move |done: usize, total: usize| {
                                if !status_flag.load(std::sync::atomic::Ordering::Relaxed) && total > 0 {
                                    super::pdf_progress::report_status(progress_hwnd_raw, &format!("Describing figures ({done} of {total})"));
                                }
                            };
                            if let Err(e) = crate::ai_describe::configured().and_then(|c| crate::ai_describe::describe_document_figures(&c, &mut doc, &report)) {
                                warning = Some(format!("The figures could not be described: {e}"));
                            }
                        }
                        Ok(doc)
                    }
                    crate::ocr_cloud::CloudDocumentResult::Docx(docx) => scanmaster_core::docx::read_docx(&docx, &fallback_title)
                        .map(|mut doc| {
                            promote_visual_headings(&mut doc);
                            doc
                        })
                        .map_err(|e| format!("The Word document returned by the OCR service could not be read: {e}")),
                }
            });
            match result {
                Ok(doc) => {
                    crate::post_pdf_import_done_with_warning(owner_hwnd_raw, doc, path, label, warning);
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Success);
                }
                Err(e) if is_docling => {
                    super::pdf_progress::report_finished(
                        progress_hwnd_raw,
                        super::pdf_progress::FinishOutcome::Failed(format!("{e}\n\nTry again, or pick a different Import method.")),
                    );
                }
                Err(e) => {
                    super::pdf_progress::report_finished(
                        progress_hwnd_raw,
                        super::pdf_progress::FinishOutcome::Failed(format!(
                            "{e}\n\nTry again, pick a different Import method, or check this engine's credentials in Preferences > API Keys."
                        )),
                    );
                }
            }
        });
        return;
    }

    if effective_method == Method::Text {
        // Real bug fixed here (user-reported: "there is no progress bar
        // letting you know what is happening. you get the feeling the
        // application has crashed"): this used to run silently on a
        // background thread with only a static "Importing…" label and no
        // visible activity - fine for a small PDF, but `pdf_extract`'s
        // parse has no chunking/callback to hook a real N/total bar into,
        // and for a large or complex real-world PDF it can genuinely take
        // long enough that a frozen, unchanging dialog looks hung. Reuses
        // the same real progress dialog the OCR path already has, in its
        // indeterminate/marquee mode (`pdf_progress::show_pdf_progress_dialog`
        // with `total: 0`) - a visibly moving bar and ticking elapsed time,
        // not a static label, so a long extraction still reads as "working"
        // rather than "crashed".
        framework::hide_dialog(hwnd);
        let owner_hwnd = OWNER_HWND.with(|c| c.borrow().unwrap());
        let cancel_flag = super::pdf_progress::show_pdf_progress_dialog(owner_hwnd, "Importing PDF", &label, "Extracting text", 0);
        let progress_hwnd_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
        let _ = cancel_flag; // no chunked checkpoint to poll for this synchronous parse - Cancel is disabled in indeterminate mode.
        std::thread::spawn(move || {
            match scanmaster_core::pdf::import_pdf(&bytes, &fallback_title) {
                Ok(doc) => {
                    crate::post_pdf_import_done(owner_hwnd_raw, doc, path, label);
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Success);
                }
                Err(e) => {
                    super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Failed(e));
                }
            }
        });
        return;
    }

    // OCR path: hide the selection dialog and hand off to the real
    // progress dialog (current page/total, elapsed/remaining, Cancel) -
    // user-reported gap, this dialog previously just said "Importing…"
    // with no feedback for what can be a genuinely slow multi-page render+
    // OCR loop.
    let total = match crate::pdf_render::page_count_blocking(&bytes) {
        Ok(n) => n,
        Err(e) => {
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(hwnd),
                    PCWSTR(framework::to_wide(&format!("Could not open the PDF: {e}")).as_ptr()),
                    PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                )
            };
            return;
        }
    };
    framework::hide_dialog(hwnd);

    let owner_hwnd = OWNER_HWND.with(|c| c.borrow().unwrap());
    let phase_label = if method == Method::Text { "Extracting page" } else { "Recognising page" };
    let cancel_flag = super::pdf_progress::show_pdf_progress_dialog(owner_hwnd, "Importing PDF", &label, phase_label, total);
    let progress_hwnd_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    let engine = to_engine_choice(effective_method).unwrap_or(crate::pdf_render::OcrEngineChoice::Windows);

    std::thread::spawn(move || {
        let progress_cb = |current: u32, total: u32| super::pdf_progress::report_progress(progress_hwnd_raw, current, total);
        match crate::pdf_render::render_and_ocr_blocking(&bytes, dpi, engine, &lang, progress_cb, &cancel_flag) {
            Ok(outcome) if outcome.cancelled => {
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Cancelled);
            }
            Ok(outcome) => {
                let warning = ocr_failure_warning(outcome.failed_pages, outcome.pages.len(), outcome.first_error.as_deref());
                let doc = if effective_method == Method::Formulas {
                    // Each page came back as Markdown with its equations as LaTeX.
                    let pages = outcome.pages.into_iter().map(|(_, markdown)| crate::ocr_cloud::MarkdownPage { markdown, images: Vec::new() }).collect();
                    build_document_from_markdown_pages(pages, &fallback_title)
                } else {
                    build_document_from_ocr_pages(outcome.pages, &fallback_title, &ai_opts, &lang)
                };
                crate::post_pdf_import_done_with_warning(owner_hwnd_raw, doc, path, label, warning);
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => {
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Failed(e));
            }
        }
    });
}

/// Builds a Document from per-page Markdown OCR output (Mistral, Datalab).
/// Each page goes through `scanmaster_core::markdown::import_markdown`, so
/// `#` headings, lists, `|` tables and `**bold**` become real structure
/// instead of symbols a screen reader reads out (seen live: a real book's
/// Mistral output imported as literal "# bash Quick Reference" and pipe-
/// delimited table rows).
///
/// Images the provider returned are embedded under a page-prefixed key -
/// Mistral numbers images per request (`img-0.jpeg`), so parts of a split
/// book would otherwise collide - with "Image on page N" as the
/// description instead of the meaningless file-name alt text. References to
/// images that weren't returned are removed rather than left as broken
/// images.
pub(crate) fn build_document_from_markdown_pages(pages: Vec<crate::ocr_cloud::MarkdownPage>, fallback_title: &str) -> scanmaster_core::Document {
    let image_ref = regex::Regex::new(r"!\[[^\]]*\]\(([^)\s]*)\)").expect("static regex is valid");
    let mut image_data = std::collections::HashMap::new();
    let mut out_pages = Vec::with_capacity(pages.len());
    for (i, page) in pages.into_iter().enumerate() {
        let number = i + 1;
        let mut keys = std::collections::HashMap::new();
        for (id, bytes) in page.images {
            let key = format!("images/ocr_p{number:04}_{id}");
            keys.insert(id, key.clone());
            image_data.insert(key, bytes);
        }
        let markdown = image_ref.replace_all(&page.markdown, |caps: &regex::Captures| match keys.get(&caps[1]) {
            Some(key) => format!("![Image on page {number}]({key})"),
            None => String::new(),
        });
        let sub = scanmaster_core::markdown::import_markdown(&markdown, fallback_title);
        let mut blocks: Vec<scanmaster_core::dom::Block> = sub.pages.into_iter().flat_map(|p| p.blocks).collect();
        if blocks.is_empty() {
            blocks = text_to_blocks("");
        }
        out_pages.push(scanmaster_core::dom::Page { number: number as i32, blocks, ..Default::default() });
    }
    if out_pages.is_empty() {
        out_pages.push(scanmaster_core::dom::Page { number: 1, blocks: text_to_blocks(""), ..Default::default() });
    }
    let mut doc = scanmaster_core::Document {
        metadata: scanmaster_core::dom::DocumentMetadata { title: fallback_title.to_string(), ..Default::default() },
        pages: out_pages,
        ..Default::default()
    };
    doc.image_data = image_data;
    doc
}

/// Mathpix's DOCX marks headings only with direct formatting (bold plus a
/// larger font size) rather than Heading styles - confirmed on a real
/// Mathpix DOCX, where a heading was `<w:b/><w:sz w:val="42"/>` on an
/// ordinary paragraph. Without real headings a screen-reader user loses
/// heading navigation, so short, fully bold paragraphs clearly larger than
/// body text are promoted to headings, levels ranked by size (largest =
/// level 1). Body size is the most common run size (runs with no explicit
/// size count as the 12pt default), capped at 12pt so a document that is
/// nothing but a heading still gets one. Only used for OCR-service DOCX
/// output, never for Word files the user opens themselves.
pub(crate) fn promote_visual_headings(doc: &mut scanmaster_core::Document) {
    use scanmaster_core::dom::BlockType;
    const DEFAULT_HALF_POINTS: i32 = 24;
    let size_of = |r: &scanmaster_core::dom::Run| r.font_size.unwrap_or(DEFAULT_HALF_POINTS);

    let mut counts: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for block in doc.pages.iter().flat_map(|p| p.blocks.iter()) {
        for run in &block.runs {
            *counts.entry(size_of(run)).or_default() += run.text.trim().chars().count();
        }
    }
    let Some(mode) = counts.into_iter().max_by_key(|(size, n)| (*n, -*size)).map(|(size, _)| size) else { return };
    let body = mode.min(DEFAULT_HALF_POINTS);
    let threshold = body * 5 / 4;

    let is_candidate = |block: &scanmaster_core::dom::Block| {
        let text: String = block.runs.iter().map(|r| r.text.as_str()).collect();
        let text = text.trim();
        block.block_kind == BlockType::Paragraph
            && !text.is_empty()
            && text.chars().count() <= 150
            && block.runs.iter().filter(|r| !r.text.trim().is_empty()).all(|r| r.bold && size_of(r) >= threshold)
    };
    let block_size = |block: &scanmaster_core::dom::Block| block.runs.iter().filter(|r| !r.text.trim().is_empty()).map(size_of).max().unwrap_or(0);

    let mut sizes: Vec<i32> =
        doc.pages.iter().flat_map(|p| p.blocks.iter()).filter(|b| is_candidate(b)).map(block_size).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes.dedup();

    for block in doc.pages.iter_mut().flat_map(|p| p.blocks.iter_mut()) {
        if is_candidate(block) {
            let level = sizes.iter().position(|s| *s == block_size(block)).map_or(6, |i| (i + 1).min(6)) as i32;
            block.block_kind = BlockType::Heading;
            block.level = level;
            block.style = format!("Heading {level}");
        }
    }
}

/// Builds the warning shown after import when one or more pages' OCR
/// call failed (rate limit, network error, bad credentials, etc.) - see
/// `pdf_render::PdfOcrOutcome`'s own doc comment for the real 584-page
/// silently-blank-import bug this closes.
fn ocr_failure_warning(failed_pages: u32, total_pages: usize, first_error: Option<&str>) -> Option<String> {
    if failed_pages == 0 {
        return None;
    }
    let first_error = first_error.unwrap_or("unknown error");
    Some(format!(
        "OCR failed on {failed_pages} of {total_pages} page(s) - those pages were imported blank.\n\n\
         First error: {first_error}\n\n\
         This is often a temporary rate limit or network issue - try Import again, or check the engine's credentials in Preferences > API Keys."
    ))
}

/// `None` for the methods that run no OCR engine (text extraction, and Auto
/// before it has been resolved). Callers used to hit an `unreachable!` here,
/// which aborted the app on every text-only import.
fn to_engine_choice(method: Method) -> Option<crate::pdf_render::OcrEngineChoice> {
    Some(match method {
        Method::Windows => crate::pdf_render::OcrEngineChoice::Windows,
        Method::Tesseract => crate::pdf_render::OcrEngineChoice::Tesseract,
        Method::Paddle => crate::pdf_render::OcrEngineChoice::Paddle,
        // The language is filled in by `do_import`, which has it.
        Method::Docling => crate::pdf_render::OcrEngineChoice::Docling { lang: String::new() },
        Method::Formulas => crate::pdf_render::OcrEngineChoice::Formulas,
        Method::Mistral => crate::pdf_render::OcrEngineChoice::Mistral {
            api_key: cloud_ocr_setting("prefs.ocr_mistral_key"),
            model: crate::ocr_cloud::normalize_mistral_ocr_model(&cloud_ocr_setting("prefs.ocr_mistral_model")),
        },
        Method::Mathpix => crate::pdf_render::OcrEngineChoice::Mathpix {
            app_id: cloud_ocr_setting("prefs.ocr_mathpix_app_id"),
            app_key: cloud_ocr_setting("prefs.ocr_mathpix_app_key"),
        },
        Method::Datalab => crate::pdf_render::OcrEngineChoice::Datalab { api_key: cloud_ocr_setting("prefs.ocr_datalab_key") },
        Method::Auto | Method::Text => return None,
    })
}

/// What Auto resolves to once every page has been individually classified
/// via `scanmaster_core::pdf::page_has_text` - see `do_import`'s own
/// "mix of text pages and scanned pages" doc comment for the real bug
/// this replaces (Auto used to collapse straight to `Method::Text` or
/// `Method::Windows` for the WHOLE document, running unnecessary OCR on
/// every already-has-text page whenever even one page in the document
/// was scanned).
enum AutoResolution {
    AllText,
    AllScanned,
    Mixed,
}

fn classify_for_auto(pages_text: &[String]) -> AutoResolution {
    let total = pages_text.len();
    let text_pages = pages_text.iter().filter(|t| scanmaster_core::pdf::page_has_text(t)).count();
    if total == 0 || text_pages == 0 {
        AutoResolution::AllScanned
    } else if text_pages == total {
        AutoResolution::AllText
    } else {
        AutoResolution::Mixed
    }
}

/// The three AI checkboxes' state, read once on the UI thread in
/// `do_import` and moved into the background thread - matches
/// `PdfImportDialog`'s own `AiProofread`/`AiPreserveLayout`/
/// `AiDescribeImages` result properties (`PdfImportDialog.xaml.cs`
/// ~20-22).
struct PdfAiOptions {
    fix_errors: bool,
    preserve_layout: bool,
    describe_images: bool,
}

fn build_document_from_ocr_pages(pages: Vec<(Vec<u8>, String)>, fallback_title: &str, ai: &PdfAiOptions, lang: &str) -> scanmaster_core::Document {
    // Real gap closed: previously every page's raw OCR text went straight
    // to `text_to_blocks` with zero post-processing. `OcrProofreader`
    // ("optional AI step that runs after OCR") only has real work to do
    // when at least one checkbox is on and a provider is actually
    // configured - `preferences_db_for_dialogs()` returning `None` (or
    // AI being disabled/unconfigured) is exactly the pre-existing
    // graceful-degrade path `ocr_proofreader::proofread_page` itself
    // already handles, so this doesn't need its own separate check here.
    let db = crate::preferences_db_for_dialogs();
    let opt = crate::ocr_proofreader::ProofreadOptions {
        fix_errors: ai.fix_errors,
        preserve_layout: ai.preserve_layout,
        describe_images: ai.describe_images,
        language: lang,
    };

    let mut out_pages = Vec::with_capacity(pages.len());
    let mut image_data = std::collections::HashMap::new();
    for (i, (png, text)) in pages.into_iter().enumerate() {
        let image_key = format!("images/page_{:04}.png", i + 1);

        let (blocks, image_alt) = if let Some(db) = &db {
            let result = crate::ocr_proofreader::proofread_page(db, &text, &png, &opt);
            let blocks = result.structured_blocks.unwrap_or_else(|| text_to_blocks(&result.text));
            (blocks, result.image_alt)
        } else {
            (text_to_blocks(&text), None)
        };

        image_data.insert(image_key.clone(), png);
        out_pages.push(scanmaster_core::dom::Page {
            number: (i + 1) as i32,
            image_path: Some(image_key),
            image_alt,
            blocks,
            ..Default::default()
        });
    }
    if out_pages.is_empty() {
        out_pages.push(scanmaster_core::dom::Page { number: 1, blocks: text_to_blocks(""), ..Default::default() });
    }
    let mut doc = scanmaster_core::Document {
        metadata: scanmaster_core::dom::DocumentMetadata { title: fallback_title.to_string(), ..Default::default() },
        pages: out_pages,
        ..Default::default()
    };
    doc.image_data = image_data;
    doc
}

/// Same idea as `build_document_from_ocr_pages`, for
/// `render_and_ocr_mixed_blocking`'s output: a page with `None` already
/// had a real text layer (no image, no OCR ever ran, so no AI
/// proofreading either - matches this module's own doc comment scoping
/// proofreading to genuinely OCR'd pages) and goes straight through
/// `scanmaster_core::pdf::page_text_to_blocks` (the same control-
/// character-stripped conversion `import_pdf` itself uses); `Some(png)`
/// is a genuinely scanned page and takes the identical render+OCR+
/// proofread+image path `build_document_from_ocr_pages` already does.
fn build_document_from_mixed_pages(
    pages: Vec<(Option<Vec<u8>>, String)>,
    fallback_title: &str,
    ai: &PdfAiOptions,
    lang: &str,
) -> scanmaster_core::Document {
    let db = crate::preferences_db_for_dialogs();
    let opt = crate::ocr_proofreader::ProofreadOptions {
        fix_errors: ai.fix_errors,
        preserve_layout: ai.preserve_layout,
        describe_images: ai.describe_images,
        language: lang,
    };

    let mut out_pages = Vec::with_capacity(pages.len());
    let mut image_data = std::collections::HashMap::new();
    for (i, (png, text)) in pages.into_iter().enumerate() {
        match png {
            None => {
                out_pages.push(scanmaster_core::dom::Page {
                    number: (i + 1) as i32,
                    blocks: scanmaster_core::pdf::page_text_to_blocks(&text),
                    ..Default::default()
                });
            }
            Some(png) => {
                let image_key = format!("images/page_{:04}.png", i + 1);
                let (blocks, image_alt) = if let Some(db) = &db {
                    let result = crate::ocr_proofreader::proofread_page(db, &text, &png, &opt);
                    let blocks = result.structured_blocks.unwrap_or_else(|| text_to_blocks(&result.text));
                    (blocks, result.image_alt)
                } else {
                    (text_to_blocks(&text), None)
                };
                image_data.insert(image_key.clone(), png);
                out_pages.push(scanmaster_core::dom::Page {
                    number: (i + 1) as i32,
                    image_path: Some(image_key),
                    image_alt,
                    blocks,
                    ..Default::default()
                });
            }
        }
    }
    if out_pages.is_empty() {
        out_pages.push(scanmaster_core::dom::Page { number: 1, blocks: text_to_blocks(""), ..Default::default() });
    }
    let mut doc = scanmaster_core::Document {
        metadata: scanmaster_core::dom::DocumentMetadata { title: fallback_title.to_string(), ..Default::default() },
        pages: out_pages,
        ..Default::default()
    };
    doc.image_data = image_data;
    doc
}

// ---------------------------------------------------------------------------
// Import logic (runs on the background thread)
// ---------------------------------------------------------------------------

fn required_engine_name(method: Method) -> Option<&'static str> {
    match method {
        Method::Windows => Some("Windows OCR"),
        Method::Tesseract => Some("Tesseract"),
        Method::Paddle => Some("PaddleOCR"),
        Method::Docling => Some("Docling"),
        Method::Formulas => None,
        Method::Mistral => Some("Mistral OCR"),
        Method::Mathpix => Some("Mathpix"),
        Method::Datalab => Some("Datalab"),
        Method::Auto | Method::Text => None,
    }
}

/// For the three local engines this is a real installed-on-this-machine
/// check; for the three cloud engines "available" means "Preferences >
/// Cloud OCR has the credential(s) this provider needs saved" - a cheap
/// DB read, not a network call (that happens for real, and can fail for
/// real even when a key is present, once Import actually runs).
fn engine_is_available(method: Method) -> bool {
    match method {
        Method::Windows => crate::ocr_windows::is_available(),
        Method::Tesseract => crate::ocr_tesseract::is_available(),
        Method::Paddle => crate::ocr_paddle::is_available(),
        Method::Docling => crate::ocr_docling::is_available(),
        Method::Formulas => true,
        Method::Mistral => !cloud_ocr_setting("prefs.ocr_mistral_key").is_empty(),
        Method::Mathpix => {
            !cloud_ocr_setting("prefs.ocr_mathpix_app_id").is_empty() && !cloud_ocr_setting("prefs.ocr_mathpix_app_key").is_empty()
        }
        Method::Datalab => !cloud_ocr_setting("prefs.ocr_datalab_key").is_empty(),
        Method::Auto | Method::Text => true,
    }
}

pub(crate) fn cloud_ocr_setting(key: &str) -> String {
    crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting(key))
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Rust port of `ScannedPdfImporter.TextToBlocks`: one paragraph per OCR
/// line, blank lines dropped, so NVDA/JAWS get short navigable units
/// instead of one giant run for the whole page.
fn text_to_blocks(text: &str) -> Vec<scanmaster_core::dom::Block> {
    scanmaster_core::pdf::page_text_to_blocks(text)
}

// ---------------------------------------------------------------------------
// Small control helpers (same shapes as `dialogs::scan`/`dialogs::batch_audio`)
// ---------------------------------------------------------------------------

fn add_combo_item(combo: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        let wide = framework::to_wide(text);
        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
    }
}

fn set_combo_sel(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
}

fn get_combo_sel(hwnd: HWND, id: i32) -> usize {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
            if sel >= 0 { return sel as usize; }
        }
    }
    0
}

fn get_combo_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL, CB_GETLBTEXT};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 64];
                let len = SendMessageW(combo, CB_GETLBTEXT, Some(WPARAM(sel as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                if len > 0 && len <= buf.len() {
                    return String::from_utf16_lossy(&buf[..len]);
                }
            }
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

fn is_checked_id(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        GetDlgItem(Some(hwnd), id).map(framework::is_checked).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn para(text: &str, bold: bool, size: Option<i32>) -> scanmaster_core::dom::Block {
        scanmaster_core::dom::Block {
            runs: vec![scanmaster_core::dom::Run { text: text.to_string(), bold, font_size: size, ..Default::default() }],
            ..Default::default()
        }
    }

    fn doc_of(blocks: Vec<scanmaster_core::dom::Block>) -> scanmaster_core::Document {
        scanmaster_core::Document { pages: vec![scanmaster_core::dom::Page { blocks, ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn markdown_pages_become_real_structure_with_embedded_images() {
        use scanmaster_core::dom::BlockType;
        let pages = vec![
            crate::ocr_cloud::MarkdownPage {
                markdown: "# bash Quick Reference\n\nSome **bold** text.\n\n![img-0.jpeg](img-0.jpeg)\n\n![img-9.jpeg](img-9.jpeg)\n\n| a | b |\n|---|---|\n| 1 | 2 |\n".to_string(),
                images: vec![("img-0.jpeg".to_string(), vec![0x89, b'P', b'N', b'G'])],
            },
            crate::ocr_cloud::MarkdownPage { markdown: "## Contents\n\n- one\n- two\n".to_string(), images: Vec::new() },
            crate::ocr_cloud::MarkdownPage { markdown: String::new(), images: Vec::new() },
        ];
        let doc = build_document_from_markdown_pages(pages, "Book");
        assert_eq!(doc.pages.len(), 3);

        let p1 = &doc.pages[0].blocks;
        assert_eq!(p1[0].block_kind, BlockType::Heading);
        assert_eq!(p1[0].level, 1);
        let text: String = p1[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "bash Quick Reference", "no literal '#' left in the heading");
        assert!(p1.iter().any(|b| b.runs.iter().any(|r| r.bold && r.text == "bold")), "**bold** must become a bold run");
        let images: Vec<_> = p1.iter().filter(|b| b.block_kind == BlockType::Image).collect();
        assert_eq!(images.len(), 1, "the image with no returned data must be dropped, not left broken");
        assert_eq!(images[0].image_path.as_deref(), Some("images/ocr_p0001_img-0.jpeg"));
        assert_eq!(images[0].image_alt.as_deref(), Some("Image on page 1"));
        assert!(doc.image_data.contains_key("images/ocr_p0001_img-0.jpeg"));
        assert!(p1.iter().any(|b| b.block_kind == BlockType::Table), "pipe table must become a real table");

        let p2 = &doc.pages[1].blocks;
        assert_eq!((p2[0].block_kind.clone(), p2[0].level), (BlockType::Heading, 2));
        assert!(p2.iter().any(|b| b.block_kind == BlockType::List));

        assert!(!doc.pages[2].blocks.is_empty(), "an empty page still gets a blank paragraph");
    }

    #[test]
    fn promote_visual_headings_ranks_bold_large_paragraphs_by_size() {
        let mut doc = doc_of(vec![
            para("Chapter One", true, Some(42)),
            para("Section heading", true, Some(32)),
            para("Ordinary body text that runs on for a while.", false, Some(22)),
            para("More body text here.", false, Some(22)),
            para("Bold but body-sized", true, Some(22)),
        ]);
        promote_visual_headings(&mut doc);
        use scanmaster_core::dom::BlockType::*;
        let kinds: Vec<(scanmaster_core::dom::BlockType, Option<i32>)> = doc.pages[0]
            .blocks
            .iter()
            .map(|b| (b.block_kind.clone(), (b.block_kind == Heading).then_some(b.level)))
            .collect();
        assert_eq!(kinds, vec![(Heading, Some(1)), (Heading, Some(2)), (Paragraph, None), (Paragraph, None), (Paragraph, None)]);
    }

    #[test]
    fn promote_visual_headings_handles_a_document_that_is_only_a_heading() {
        // The real Mathpix DOCX shape from live testing: one bold 21pt
        // paragraph and nothing else.
        let mut doc = doc_of(vec![para("ACCESSIBILITY CLOUD OCR TEST", true, Some(42))]);
        promote_visual_headings(&mut doc);
        assert_eq!(doc.pages[0].blocks[0].block_kind, scanmaster_core::dom::BlockType::Heading);
        assert_eq!(doc.pages[0].blocks[0].level, 1);
    }

    #[test]
    fn promote_visual_headings_leaves_long_bold_large_paragraphs_alone() {
        let long = "x".repeat(200);
        let mut doc = doc_of(vec![para(&long, true, Some(42)), para("body", false, Some(22))]);
        promote_visual_headings(&mut doc);
        assert_eq!(doc.pages[0].blocks[0].block_kind, scanmaster_core::dom::BlockType::Paragraph);
    }

    #[test]
    fn ocr_failure_warning_is_none_when_nothing_failed() {
        assert!(ocr_failure_warning(0, 10, None).is_none());
    }

    #[test]
    fn ocr_failure_warning_reports_count_and_first_error_when_something_failed() {
        let warning = ocr_failure_warning(584, 584, Some("Page 1: Mistral OCR HTTP 429: rate_limited")).unwrap();
        assert!(warning.contains("584 of 584"), "should report the failure count: {warning}");
        assert!(warning.contains("rate_limited"), "should include the first real error: {warning}");
    }

    /// Needs the equation models and a PDF path in SCANMASTER_FORMULA_PDF; run with `--ignored`.
    #[test]
    #[ignore]
    fn formulas_engine_imports_real_equations_from_a_pdf() {
        let bytes = std::fs::read(std::env::var("SCANMASTER_FORMULA_PDF").expect("SCANMASTER_FORMULA_PDF")).unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let outcome = crate::pdf_render::render_and_ocr_blocking(&bytes, 200, crate::pdf_render::OcrEngineChoice::Formulas, "en", |_, _| {}, &cancel).unwrap();
        assert_eq!(outcome.failed_pages, 0, "{:?}", outcome.first_error);
        if let Ok(dir) = std::env::var("SCANMASTER_FORMULA_DUMP") { std::fs::write(dir, outcome.pages.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>().join("
=====PAGE=====
")).unwrap(); }
        let pages = outcome.pages.into_iter().map(|(_, markdown)| crate::ocr_cloud::MarkdownPage { markdown, images: Vec::new() }).collect();
        let doc = build_document_from_markdown_pages(pages, "t");
        let runs = doc.pages.iter().flat_map(|p| p.blocks.iter()).flat_map(|b| b.runs.iter());
        let maths: Vec<&str> = runs.filter(|r| r.math.is_some()).map(|r| r.text.as_str()).collect();
        println!("{} equations: {maths:?}", maths.len());
        assert!(maths.len() >= 3);
    }

    #[test]
    fn text_and_unresolved_auto_have_no_ocr_engine_instead_of_panicking() {
        assert!(to_engine_choice(Method::Text).is_none());
        assert!(to_engine_choice(Method::Auto).is_none());
        assert!(to_engine_choice(Method::Windows).is_some());
        assert!(to_engine_choice(Method::Tesseract).is_some());
    }

    #[test]
    fn text_to_blocks_splits_lines_and_drops_blanks() {
        let blocks = text_to_blocks("First line\n\nSecond line\n  \nThird");
        let texts: Vec<String> = blocks
            .iter()
            .map(|b| b.runs.iter().map(|r| r.text.as_str()).collect::<String>())
            .collect();
        assert_eq!(texts, vec!["First line", "Second line", "Third"]);
    }

    #[test]
    fn text_to_blocks_on_empty_text_still_returns_one_blank_paragraph() {
        let blocks = text_to_blocks("");
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].runs[0].text.is_empty());
    }

    /// Real regression test for the bug this session fixed: Auto used to
    /// collapse a document with even one scanned page mixed among many
    /// real text pages into full-document OCR. `classify_for_auto` is the
    /// per-page classifier that replaced that all-or-nothing collapse.
    #[test]
    fn classify_for_auto_detects_all_text_all_scanned_and_a_real_mix() {
        let long_text = "This is a real paragraph with plenty of extractable text content.".to_string();
        let short_or_empty = String::new();

        assert!(matches!(
            classify_for_auto(&[long_text.clone(), long_text.clone()]),
            AutoResolution::AllText
        ));
        assert!(matches!(
            classify_for_auto(&[short_or_empty.clone(), short_or_empty.clone()]),
            AutoResolution::AllScanned
        ));
        assert!(matches!(
            classify_for_auto(&[long_text, short_or_empty]),
            AutoResolution::Mixed
        ));
        // No pages extracted at all (extraction failed/empty PDF) - treat
        // as scanned rather than dividing by zero or panicking.
        assert!(matches!(classify_for_auto(&[]), AutoResolution::AllScanned));
    }

    /// Real regression test: a mixed-pipeline text-layer page (`None`
    /// image) must produce real blocks straight from its own extracted
    /// text with no image and no proofreading call, while a genuinely
    /// scanned page (`Some(png)`) keeps the existing image+OCR-result
    /// shape - proving `build_document_from_mixed_pages` actually wires
    /// the two cases to the right output, not just that it compiles.
    #[test]
    fn build_document_from_mixed_pages_keeps_text_pages_image_free_and_scanned_pages_imaged() {
        let ai = PdfAiOptions { fix_errors: false, preserve_layout: false, describe_images: false };
        let pages = vec![
            (None, "Real extracted text for page one.".to_string()),
            (Some(vec![0x89, b'P', b'N', b'G']), "OCR text for page two.".to_string()),
        ];
        let doc = build_document_from_mixed_pages(pages, "fallback", &ai, "en");

        assert_eq!(doc.pages.len(), 2);
        assert!(doc.pages[0].image_path.is_none(), "a text-layer page must not get a synthetic image");
        let page1_text: String = doc.pages[0].blocks.iter().flat_map(|b| b.runs.iter()).map(|r| r.text.as_str()).collect();
        assert!(page1_text.contains("Real extracted text"), "got: {page1_text:?}");

        assert!(doc.pages[1].image_path.is_some(), "a genuinely scanned page must keep its rendered image");
        assert_eq!(doc.image_data.len(), 1, "only the scanned page's image should be stored");
    }

    /// The actual end-to-end fix for the reported bug, exercised for real:
    /// a PDF page rendered to a bitmap (`pdf_render::render_all_blocking`)
    /// then run through the real Windows OCR engine
    /// (`ocr_windows::recognize_blocking`) recovers real text - proving the
    /// render -> OCR pipeline this dialog's `Method::Windows` branch
    /// (now `pdf_render::render_and_ocr_blocking`) depends on actually
    /// works, not just that each half compiles.
    /// Skips itself (doesn't fail the suite) if this machine has no
    /// Windows OCR language pack installed, matching how `ocr_windows.rs`'s
    /// own module doc comment already frames "no language pack" as a real,
    /// expected environment difference rather than a bug.
    #[test]
    fn render_then_ocr_recovers_real_text_from_a_rendered_pdf_page() {
        if !crate::ocr_windows::is_available() {
            eprintln!("skipping: Windows OCR language pack not available on this machine");
            return;
        }
        use scanmaster_core::dom::{Block, BlockType, Document, Page, Run};
        let doc = Document {
            pages: vec![Page {
                number: 1,
                blocks: vec![Block {
                    block_kind: BlockType::Heading,
                    level: 1,
                    runs: vec![Run { text: "ACCESSIBILITY".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let pdf_bytes = scanmaster_core::pdf::export_pdf(&doc).expect("export_pdf should succeed");

        let pages_png = crate::pdf_render::render_all_blocking(&pdf_bytes, 300)
            .expect("render_all_blocking should succeed on a real PDF");
        assert!(!pages_png.is_empty());

        let text = crate::ocr_windows::recognize_blocking(&pages_png[0], "en")
            .expect("Windows OCR should succeed on a real rendered page")
            .text;
        assert!(
            text.to_uppercase().contains("ACCESSIBILITY"),
            "expected the rendered heading text to be recognized, got: {text:?}"
        );
    }
}
