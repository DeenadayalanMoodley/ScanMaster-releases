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
//! Mirrors `ScanMaster.App/Dialogs/PdfImportDialog.xaml.cs` in shape (page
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

/// Custom message the background import thread posts back to THIS dialog
/// window (distinct from `crate::WM_APP_PDF_IMPORT_DONE`, which is posted
/// separately to the main frame only on real success - this one fires on
/// both success and failure, so the dialog can re-enable itself either way).
const PDF_WM_IMPORT_DONE: u32 = 0x8011;

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Auto,
    Text,
    Windows,
    Tesseract,
    Paddle,
}

const METHODS: &[(Method, &str)] = &[
    (Method::Auto, "Auto (detect text vs. scanned)"),
    (Method::Text, "Text extraction only"),
    (Method::Windows, "Windows OCR"),
    (Method::Tesseract, "Tesseract"),
    (Method::Paddle, "PaddleOCR"),
];

const DPIS: &[u32] = &[150, 300, 600];

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PDF_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Background-thread outcome, read by the dialog's own `PDF_WM_IMPORT_DONE`
/// handler. Real cross-thread-write fix reused from `main.rs`'s own
/// documented `PENDING_INSERT_TEXT` bug: a `thread_local!` here would write
/// to the background thread's own separate copy and the dialog would never
/// see it, so this has to be a plain `Mutex`-backed `static`.
static PENDING_RESULT: std::sync::Mutex<Option<Result<(), String>>> = std::sync::Mutex::new(None);

pub(crate) fn show_pdf_import_dialog(hwnd_owner: HWND, path: PathBuf) {
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    PDF_PATH.with(|c| *c.borrow_mut() = Some(path.clone()));
    let hwnd = ensure_dialog();
    populate_info(hwnd, &path);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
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

    framework::control(hwnd, instance, &static_class, "&DPI:", 0, 240, 86, 40, 18, 0);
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
        "AI is currently disabled. Configure providers in Preferences > AI."
    };
    set_text(hwnd, PDF_ID_AI_HINT, hint);
}

fn populate_info(hwnd: HWND, path: &std::path::Path) {
    set_text(hwnd, PDF_ID_STATUS, "");
    let Ok(bytes) = std::fs::read(path) else {
        set_text(hwnd, PDF_ID_INFO_LABEL, "Could not read the file.");
        return;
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
/// the full bug this fixes. `Auto` shows Windows OCR's list since
/// `resolve_auto` only ever resolves to `Text` or `Windows`, never
/// Tesseract/Paddle; `Text` (no OCR at all) keeps the same list rather than
/// going empty, since the combo stays visible and the user may switch
/// methods again without reopening the dialog.
fn method_engine_label(method: Method) -> &'static str {
    match method {
        Method::Tesseract => "Tesseract",
        Method::Paddle => "PaddleOCR",
        Method::Windows | Method::Auto | Method::Text => "Windows OCR",
    }
}

fn repopulate_lang_combo(hwnd: HWND, method: Method) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), PDF_ID_LANG_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (code, display) in crate::language_packs::installed_codes_for_engine(method_engine_label(method)) {
            add_combo_item(combo, &crate::language_packs::combo_label(&code, &display));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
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
        PDF_WM_IMPORT_DONE => {
            on_import_done(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                PDF_ID_CANCEL_BTN if !RUNNING.with(Cell::get) => framework::hide_dialog(hwnd),
                PDF_ID_IMPORT_BTN => do_import(hwnd),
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
                    PCWSTR(framework::to_wide(&format!("{engine_name} is not available on this machine.")).as_ptr()),
                    PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK,
                )
            };
            return;
        }
    }

    let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled.pdf").to_string();
    let fallback_title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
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
    let effective_method = resolve_auto(method, &bytes);
    let owner_hwnd_raw = OWNER_HWND.with(|c| c.borrow().map(|h| h.0 as usize)).unwrap_or(0);

    if effective_method == Method::Text {
        // Fast path, unchanged: text extraction is near-instant, no
        // progress dialog needed - matches the C# dialog's own behavior of
        // only showing per-page progress for the OCR path in practice
        // (extraction is fast enough that a progress UI would just flash).
        RUNNING.with(|c| c.set(true));
        set_enabled(hwnd, PDF_ID_IMPORT_BTN, false);
        set_text(hwnd, PDF_ID_STATUS, "Importing…");
        let dialog_hwnd_raw = hwnd.0 as usize;
        std::thread::spawn(move || {
            let outcome = match scanmaster_core::pdf::import_pdf(&bytes, &fallback_title) {
                Ok(doc) => {
                    crate::post_pdf_import_done(owner_hwnd_raw, doc, path, label);
                    Ok(())
                }
                Err(e) => Err(e),
            };
            *PENDING_RESULT.lock().unwrap() = Some(outcome);
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                let _ = PostMessageW(Some(HWND(dialog_hwnd_raw as *mut _)), PDF_WM_IMPORT_DONE, WPARAM(0), LPARAM(0));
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
    let engine = to_engine_choice(effective_method);

    std::thread::spawn(move || {
        let progress_cb = |current: u32, total: u32| super::pdf_progress::report_progress(progress_hwnd_raw, current, total);
        match crate::pdf_render::render_and_ocr_blocking(&bytes, dpi, engine, &lang, progress_cb, &cancel_flag) {
            Ok(outcome) if outcome.cancelled => {
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Cancelled);
            }
            Ok(outcome) => {
                let doc = build_document_from_ocr_pages(outcome.pages, &fallback_title, &ai_opts, &lang);
                crate::post_pdf_import_done(owner_hwnd_raw, doc, path, label);
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => {
                super::pdf_progress::report_finished(progress_hwnd_raw, super::pdf_progress::FinishOutcome::Failed(e));
            }
        }
    });
}

fn to_engine_choice(method: Method) -> crate::pdf_render::OcrEngineChoice {
    match method {
        Method::Windows => crate::pdf_render::OcrEngineChoice::Windows,
        Method::Tesseract => crate::pdf_render::OcrEngineChoice::Tesseract,
        Method::Paddle => crate::pdf_render::OcrEngineChoice::Paddle,
        Method::Auto | Method::Text => unreachable!("to_engine_choice only called after resolve_auto"),
    }
}

/// Real, deliberate simplification vs C#'s `DetectMethod` (which sums real
/// extracted character count against a threshold of 50): "every page
/// already has real text" -> use the text path; otherwise treat the whole
/// document as needing OCR, defaulting to Windows OCR - matches this
/// dialog's own smart-default logic in `populate_info` rather than
/// introducing a second, slightly different heuristic.
fn resolve_auto(method: Method, bytes: &[u8]) -> Method {
    match method {
        Method::Auto => {
            let (total, text_pages) = scanmaster_core::pdf::check_text_pages(bytes);
            if total > 0 && text_pages == total { Method::Text } else { Method::Windows }
        }
        other => other,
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

fn on_import_done(hwnd: HWND) {
    RUNNING.with(|c| c.set(false));
    set_enabled(hwnd, PDF_ID_IMPORT_BTN, true);
    match PENDING_RESULT.lock().unwrap().take() {
        Some(Ok(())) => framework::hide_dialog(hwnd),
        Some(Err(e)) => {
            set_text(hwnd, PDF_ID_STATUS, "Import failed - see the message box.");
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(hwnd),
                    PCWSTR(framework::to_wide(&format!("PDF import failed: {e}")).as_ptr()),
                    PCWSTR(framework::to_wide("Import PDF").as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                )
            };
        }
        None => {}
    }
}

// ---------------------------------------------------------------------------
// Import logic (runs on the background thread)
// ---------------------------------------------------------------------------

fn required_engine_name(method: Method) -> Option<&'static str> {
    match method {
        Method::Windows => Some("Windows OCR"),
        Method::Tesseract => Some("Tesseract"),
        Method::Paddle => Some("PaddleOCR"),
        Method::Auto | Method::Text => None,
    }
}

fn engine_is_available(method: Method) -> bool {
    match method {
        Method::Windows => crate::ocr_windows::is_available(),
        Method::Tesseract => crate::ocr_tesseract::is_available(),
        Method::Paddle => crate::ocr_paddle::is_available(),
        Method::Auto | Method::Text => true,
    }
}

/// Rust port of `ScannedPdfImporter.TextToBlocks`: one paragraph per OCR
/// line, blank lines dropped, so NVDA/JAWS get short navigable units
/// instead of one giant run for the whole page.
fn text_to_blocks(text: &str) -> Vec<scanmaster_core::dom::Block> {
    let mut blocks: Vec<scanmaster_core::dom::Block> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| scanmaster_core::dom::Block {
            block_kind: scanmaster_core::dom::BlockType::Paragraph,
            style: "Normal".to_string(),
            runs: vec![scanmaster_core::dom::Run { text: line.to_string(), ..Default::default() }],
            ..Default::default()
        })
        .collect();
    if blocks.is_empty() {
        blocks.push(scanmaster_core::dom::Block {
            block_kind: scanmaster_core::dom::BlockType::Paragraph,
            style: "Normal".to_string(),
            runs: vec![scanmaster_core::dom::Run { text: String::new(), ..Default::default() }],
            ..Default::default()
        });
    }
    blocks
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

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = EnableWindow(child, enabled);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
