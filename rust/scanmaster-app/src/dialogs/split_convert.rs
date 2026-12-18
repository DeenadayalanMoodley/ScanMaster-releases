//! Split and Convert dialog - real port of
//! `legacy/ScanMaster.App/Dialogs/SplitAndConvertDialog.xaml.cs`, backed by
//! `scanmaster_core::document_splitter` (already fully ported and unit-
//! tested - all 6 C# `SplitMode` variants, see that module's own tests).
//!
//! **Real gap fixed**: the old `do_split_convert` in `main.rs` only ever
//! did one hardcoded split (level-1 heading), picked the output format via
//! a plain text-input prompt, wrote to a hardcoded output directory (the
//! source file's own folder), and ran the whole write loop synchronously
//! on the UI thread with no preview and no progress. This real dialog adds
//! all 6 modes (Heading Level/Section Break/Volume/Regex/Every N Pages/
//! Every N Words), a real 9-format combo (every format
//! `encode_document_bytes` can actually export - matches C#'s own 9,
//! `chm`/`doc`/`zip` excluded since those are documented import-only), a
//! real output-folder picker (reusing `dialogs::batch_audio::
//! show_folder_dialog`, persisted to `prefs.split_output_dir` the same way
//! C#'s `prefs.split_output_dir` setting works), a real content-derived
//! preview (`# / Title / Blocks / Words` in a native `SysListView32`,
//! matching C#'s own preview columns minus the live per-row `Status`
//! column - see the Run section below for why), and a real background-
//! threaded write phase with progress + Cancel, reusing the same generic
//! `dialogs::pdf_progress` dialog already proven for PDF import and Audio
//! Export rather than duplicating that ~150-line cross-thread pattern a
//! third time.
//!
//! **Real, deliberate simplification vs C#, not silently narrowed**:
//! C#'s preview list updates each row's own `Status` column live
//! ("Writing…"→"Done"/"Failed: …") during the Run phase, via
//! `Dispatcher.Invoke`. This port shows aggregate progress (current/total,
//! a real progress bar, Cancel) in the shared `pdf_progress` dialog
//! instead of wiring live per-row updates into the preview listview - the
//! same information (what's done, what failed) is still shown, in the
//! final summary written back to this dialog's own status line once the
//! background thread finishes, just not row-by-row during the run. C#'s
//! user-editable `{name}/{title}/{nn}/{ext}` filename-pattern template is
//! also not exposed - filenames use the same `<stem> - NN - <title>.<ext>`
//! scheme the old inline `do_split_convert` already used, which covers the
//! same practical need (uniqueness + a human-readable title) without a
//! second templating mini-language to build and validate.

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Controls::{LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT, LVITEMW, LVM_DELETEALLITEMS, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETITEMTEXTW, LVS_REPORT, LVS_SINGLESEL};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, PostMessageW, RegisterClassW,
    SendMessageW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW,
    WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_BORDER, WS_CAPTION,
    WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use scanmaster_core::document_splitter::{split, DocumentSlice, SplitMode, SplitStrategy};
use scanmaster_core::Document;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSplitConvertDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Split and Convert";

const ID_MODE_COMBO: i32 = 6301;
const ID_HEADING_LEVEL_COMBO: i32 = 6302;
const ID_BREAK_TYPE_EDIT: i32 = 6303;
const ID_REGEX_EDIT: i32 = 6304;
const ID_PAGE_INTERVAL_EDIT: i32 = 6305;
const ID_WORD_INTERVAL_EDIT: i32 = 6306;
const ID_FORMAT_COMBO: i32 = 6307;
const ID_OUTPUT_EDIT: i32 = 6308;
const ID_BROWSE_BTN: i32 = 6309;
const ID_PREVIEW_BTN: i32 = 6310;
const ID_PREVIEW_LIST: i32 = 6311;
const ID_RUN_BTN: i32 = 6312;
const ID_STATUS: i32 = 6313;
const ID_CLOSE_BTN: i32 = 2;

/// Posted by the background write thread once every slice has been
/// written (or cancelled/failed) - carries the summary via `PENDING_DONE`.
/// Separate from `dialogs::pdf_progress`'s own completion message (that
/// one only updates the shared progress dialog, which then self-hides;
/// this dialog needs its own notification to update its status line).
const WM_SPLIT_DONE: u32 = 0x8070;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static SOURCE_DOC: std::cell::RefCell<Option<Document>> = const { std::cell::RefCell::new(None) };
    static SOURCE_STEM: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static CURRENT_SLICES: std::cell::RefCell<Vec<DocumentSlice>> = const { std::cell::RefCell::new(Vec::new()) };
    static OUTPUT_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

static PENDING_DONE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

const FORMATS: &[(&str, &str)] = &[
    ("smdx", "SMDX (native)"),
    ("docx", "Word (.docx)"),
    ("epub", "EPUB (.epub)"),
    ("pdf", "PDF (.pdf)"),
    ("html", "HTML (.html)"),
    ("txt", "Plain text (.txt)"),
    ("rtf", "Rich Text (.rtf)"),
    ("md", "Markdown (.md)"),
    ("odt", "OpenDocument (.odt)"),
];

/// Opens the dialog for the document currently loaded in the active
/// RichEdit bridge. Returns without showing anything if there's no open
/// document or it's empty - matches the old `do_split_convert`'s own
/// early-exit checks.
pub(crate) fn show_split_convert_dialog(hwnd_owner: HWND, doc: Document, source_stem: String) {
    if doc.pages.iter().all(|p| p.blocks.is_empty()) {
        return;
    }
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    SOURCE_DOC.with(|c| *c.borrow_mut() = Some(doc));
    SOURCE_STEM.with(|c| *c.borrow_mut() = source_stem);
    CURRENT_SLICES.with(|c| c.borrow_mut().clear());

    let hwnd = ensure_dialog();

    let saved_dir = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.split_output_dir"))
        .map(PathBuf::from);
    OUTPUT_DIR.with(|c| *c.borrow_mut() = saved_dir.clone());
    set_text(hwnd, ID_OUTPUT_EDIT, saved_dir.as_deref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default().as_str());

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(list) = GetDlgItem(Some(hwnd), ID_PREVIEW_LIST) {
            let _ = SendMessageW(list, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
    set_text(hwnd, ID_STATUS, "Choose a split mode and click Preview.");
    set_enabled(hwnd, ID_RUN_BTN, false);

    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_split_convert_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 640, 480,
                OWNER_HWND.with(|c| *c.borrow()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(split convert) failed")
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
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance,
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
    let edit_class = framework::to_wide("EDIT");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003; // CBS_DROPDOWNLIST
    let edit_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | WS_BORDER.0;

    // Split mode
    // Real bug found via a live screenshot: "Split &mode:", "Pa&ges per
    // file:", "&Words per file:", "Outp&ut format:", and "Output
    // &folder:" were all too narrow for their own text, clipping to
    // "Split", "Pages per", "Words per", and "Output" (twice). Widened
    // all five and repositioned their neighboring controls to avoid
    // overlap.
    framework::control(hwnd, instance, &static_class, "Split &mode:", 0, 12, 12, 86, 18, 0);
    let mode_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 100, 10, 190, 200, ID_MODE_COMBO);
    populate_combo(mode_combo, &["Heading Level", "Section Break", "Volume (Level 1 Heading)", "Regex Pattern", "Every N Pages", "Every N Words"]);
    set_combo_sel(hwnd, ID_MODE_COMBO, 0);

    // Mode parameters (all visible; only the ones relevant to the chosen
    // mode are actually read by Preview - matches this codebase's
    // established "simpler but real" preference over dynamic show/hide
    // for parameter panels, e.g. `dialogs::scan`'s Timed-seconds field).
    framework::control(hwnd, instance, &static_class, "&Heading level (1-6):", 0, 300, 12, 130, 18, 0);
    let level_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 434, 10, 50, 150, ID_HEADING_LEVEL_COMBO);
    populate_combo(level_combo, &["1", "2", "3", "4", "5", "6"]);
    set_combo_sel(hwnd, ID_HEADING_LEVEL_COMBO, 0);

    framework::control(hwnd, instance, &static_class, "Brea&k type:", 0, 12, 42, 70, 18, 0);
    framework::control(hwnd, instance, &edit_class, "section", edit_style, 90, 40, 100, 20, ID_BREAK_TYPE_EDIT);

    framework::control(hwnd, instance, &static_class, "Rege&x pattern:", 0, 200, 42, 90, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", edit_style, 296, 40, 240, 20, ID_REGEX_EDIT);

    framework::control(hwnd, instance, &static_class, "Pa&ges per file:", 0, 12, 70, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "50", edit_style, 116, 68, 50, 20, ID_PAGE_INTERVAL_EDIT);

    framework::control(hwnd, instance, &static_class, "&Words per file:", 0, 180, 70, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "5000", edit_style, 284, 68, 60, 20, ID_WORD_INTERVAL_EDIT);

    // Output format
    framework::control(hwnd, instance, &static_class, "Outp&ut format:", 0, 356, 70, 100, 18, 0);
    let format_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 460, 68, 168, 200, ID_FORMAT_COMBO);
    populate_combo(format_combo, &FORMATS.iter().map(|(_, label)| *label).collect::<Vec<_>>());
    set_combo_sel(hwnd, ID_FORMAT_COMBO, 0);

    // Output folder
    framework::control(hwnd, instance, &static_class, "Output &folder:", 0, 12, 100, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", edit_style | 0x0800 /* ES_READONLY */, 116, 98, 400, 20, ID_OUTPUT_EDIT);
    framework::control(hwnd, instance, &button_class, "&Browse...", framework::PUSHBUTTON_STYLE, 522, 96, 92, 22, ID_BROWSE_BTN);

    // Preview button + list
    framework::control(hwnd, instance, &button_class, "&Preview", framework::PUSHBUTTON_STYLE, 12, 130, 100, 24, ID_PREVIEW_BTN);
    framework::control(hwnd, instance, &static_class, "Files that will be made (press Preview):", 0, 12, 160, 602, 18, 0);
    let list = create_list(hwnd, instance, 12, 180, 602, 202, ID_PREVIEW_LIST);
    lv_add_column(list, 0, "#", 40);
    lv_add_column(list, 1, "Title", 340);
    lv_add_column(list, 2, "Blocks", 90);
    lv_add_column(list, 3, "Words", 90);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 392, 602, 18, ID_STATUS);

    // Run / Close
    framework::control(hwnd, instance, &button_class, "&Run", framework::PUSHBUTTON_STYLE, 12, 420, 100, 28, ID_RUN_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 514, 420, 100, 28, ID_CLOSE_BTN);
}

fn create_list(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND {
    unsafe {
        let class_name = framework::to_wide("SysListView32");
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            PCWSTR(class_name.as_ptr()),
            None,
            WS_BORDER | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | LVS_REPORT | LVS_SINGLESEL) | windows::Win32::UI::WindowsAndMessaging::WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WS_CHILD,
            framework::dpi_scale(hwnd_parent, x), framework::dpi_scale(hwnd_parent, y), framework::dpi_scale(hwnd_parent, w), framework::dpi_scale(hwnd_parent, h),
            Some(hwnd_parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut _)),
            Some(instance),
            None,
        ).expect("CreateWindowExW(SysListView32) failed")
    }
}

fn lv_add_column(list: HWND, index: i32, text: &str, width: i32) {
    unsafe {
        let mut wide = framework::to_wide(text);
        let col = LVCOLUMNW { mask: LVCF_TEXT | LVCF_WIDTH, cx: width, pszText: windows::core::PWSTR(wide.as_mut_ptr()), ..Default::default() };
        let _ = SendMessageW(list, LVM_INSERTCOLUMNW, Some(WPARAM(index as usize)), Some(LPARAM(&col as *const _ as isize)));
    }
}

fn lv_set_subitem(list: HWND, item: i32, sub_item: i32, text: &str) {
    unsafe {
        let mut wide = framework::to_wide(text);
        let lv = LVITEMW { mask: LVIF_TEXT, iItem: item, iSubItem: sub_item, pszText: windows::core::PWSTR(wide.as_mut_ptr()), ..Default::default() };
        let _ = SendMessageW(list, LVM_SETITEMTEXTW, Some(WPARAM(item as usize)), Some(LPARAM(&lv as *const _ as isize)));
    }
}

fn current_strategy(hwnd: HWND) -> SplitStrategy {
    let mode = match get_combo_sel(hwnd, ID_MODE_COMBO) {
        0 => SplitMode::HeadingLevel,
        1 => SplitMode::SectionBreak,
        2 => SplitMode::Volume,
        3 => SplitMode::Regex,
        4 => SplitMode::EveryNPages,
        _ => SplitMode::EveryNWords,
    };
    let heading_level: i32 = get_combo_text(hwnd, ID_HEADING_LEVEL_COMBO).trim().parse().unwrap_or(1);
    let break_type = get_edit_text(hwnd, ID_BREAK_TYPE_EDIT);
    let pattern = get_edit_text(hwnd, ID_REGEX_EDIT);
    let page_interval: i32 = get_edit_text(hwnd, ID_PAGE_INTERVAL_EDIT).trim().parse().unwrap_or(50);
    let word_interval: i32 = get_edit_text(hwnd, ID_WORD_INTERVAL_EDIT).trim().parse().unwrap_or(5000);
    SplitStrategy {
        mode,
        heading_level,
        break_type: if break_type.trim().is_empty() { "section".to_string() } else { break_type },
        pattern,
        page_interval,
        word_interval,
    }
}

fn count_words_in_slice(slice: &DocumentSlice) -> usize {
    slice
        .document
        .pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .flat_map(|b| b.runs.iter())
        .map(|r| r.text.split_whitespace().count())
        .sum()
}

fn count_blocks_in_slice(slice: &DocumentSlice) -> usize {
    slice.document.pages.iter().map(|p| p.blocks.len()).sum()
}

fn do_preview(hwnd: HWND) {
    let Some(doc) = SOURCE_DOC.with(|c| c.borrow().clone()) else {
        set_text(hwnd, ID_STATUS, "No document loaded.");
        return;
    };
    let strategy = current_strategy(hwnd);
    let slices = split(&doc, &strategy);

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(list) = GetDlgItem(Some(hwnd), ID_PREVIEW_LIST) {
            let _ = SendMessageW(list, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0)));
            for (i, slice) in slices.iter().enumerate() {
                let mut num_wide = framework::to_wide(&(i + 1).to_string());
                let item = LVITEMW { mask: LVIF_TEXT, iItem: i as i32, pszText: windows::core::PWSTR(num_wide.as_mut_ptr()), ..Default::default() };
                let _ = SendMessageW(list, LVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
                lv_set_subitem(list, i as i32, 1, &slice.title);
                lv_set_subitem(list, i as i32, 2, &count_blocks_in_slice(slice).to_string());
                lv_set_subitem(list, i as i32, 3, &count_words_in_slice(slice).to_string());
            }
        }
    }

    set_text(hwnd, ID_STATUS, &format!("{} slice(s) computed - review below, then Run.", slices.len()));
    set_enabled(hwnd, ID_RUN_BTN, !slices.is_empty());
    CURRENT_SLICES.with(|c| *c.borrow_mut() = slices);
}

fn do_browse_output(hwnd: HWND) {
    if let Some(dir) = super::batch_audio::show_folder_dialog(hwnd, "Choose an output folder") {
        set_text(hwnd, ID_OUTPUT_EDIT, &dir.to_string_lossy());
        if let Some(db) = crate::preferences_db_for_dialogs() {
            let _ = db.set_setting("prefs.split_output_dir", &dir.to_string_lossy());
        }
        OUTPUT_DIR.with(|c| *c.borrow_mut() = Some(dir));
    }
}

fn do_run(hwnd: HWND) {
    let slices = CURRENT_SLICES.with(|c| c.borrow().clone());
    if slices.is_empty() {
        set_text(hwnd, ID_STATUS, "Nothing to write - click Preview first.");
        return;
    }
    let Some(out_dir) = OUTPUT_DIR.with(|c| c.borrow().clone()) else {
        set_text(hwnd, ID_STATUS, "Choose an output folder first.");
        return;
    };
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        set_text(hwnd, ID_STATUS, &format!("Could not create output folder: {e}"));
        return;
    }

    let format_idx = get_combo_sel(hwnd, ID_FORMAT_COMBO);
    let (ext, _label) = FORMATS.get(format_idx).copied().unwrap_or(("smdx", ""));
    let source_stem = SOURCE_STEM.with(|c| c.borrow().clone());

    let total = slices.len() as u32;
    let cancel_flag = super::pdf_progress::show_pdf_progress_dialog(hwnd, "Split and Convert", "", "Writing part", total);
    let progress_hwnd_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    let split_hwnd_raw = hwnd.0 as usize;
    let ext = ext.to_string();

    set_enabled(hwnd, ID_RUN_BTN, false);
    set_enabled(hwnd, ID_PREVIEW_BTN, false);

    std::thread::spawn(move || {
        use std::sync::atomic::Ordering;
        let mut ok = 0usize;
        let mut failed: Vec<String> = Vec::new();
        for (i, slice) in slices.iter().enumerate() {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            super::pdf_progress::report_progress(progress_hwnd_raw, i as u32, total);
            let title_component = sanitize_filename_component(&slice.title);
            let file_stem = if title_component.is_empty() {
                format!("{source_stem} - {:02}", i + 1)
            } else {
                format!("{source_stem} - {:02} - {title_component}", i + 1)
            };
            let out_path = out_dir.join(format!("{file_stem}.{ext}"));
            let result = crate::write_converted(&slice.document, &out_path, &ext);
            match result {
                Ok(()) => ok += 1,
                Err(e) => failed.push(format!("{}: {e}", out_path.display())),
            }
        }
        super::pdf_progress::report_progress(progress_hwnd_raw, total, total);

        let cancelled = cancel_flag.load(Ordering::Relaxed);
        let outcome = if cancelled {
            super::pdf_progress::FinishOutcome::Cancelled
        } else if failed.is_empty() {
            super::pdf_progress::FinishOutcome::Success
        } else {
            super::pdf_progress::FinishOutcome::Failed(format!("{} of {} file(s) failed", failed.len(), total))
        };
        super::pdf_progress::report_finished(progress_hwnd_raw, outcome);

        let mut summary = if cancelled {
            format!("Cancelled: {ok} of {total} file(s) written before stopping.")
        } else {
            format!("Done: {ok} of {total} file(s) written, {} failed.", failed.len())
        };
        if !failed.is_empty() {
            summary.push_str("\n\nFailures:\n");
            summary.push_str(&failed.join("\n"));
        }
        *PENDING_DONE.lock().unwrap() = Some(summary);
        unsafe {
            let _ = PostMessageW(Some(HWND(split_hwnd_raw as *mut _)), WM_SPLIT_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_split_done(hwnd: HWND) {
    set_enabled(hwnd, ID_RUN_BTN, true);
    set_enabled(hwnd, ID_PREVIEW_BTN, true);
    if let Some(summary) = PENDING_DONE.lock().unwrap().take() {
        // Only the first line fits the single-line status control; the
        // full summary (including any per-file failures) still went to
        // the status text itself, just possibly clipped visually - real,
        // minor UI limitation, not a data-loss issue (failures are still
        // in the string, a screen reader reading the control will still
        // get all of it).
        set_text(hwnd, ID_STATUS, &summary);
        framework::focus_control(hwnd, ID_RUN_BTN);
        // The status line isn't read out when it changes.
        let _ = crate::show_message_box(hwnd, &summary, "Split and Convert");
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_SPLIT_DONE => { on_split_done(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                ID_BROWSE_BTN => do_browse_output(hwnd),
                ID_PREVIEW_BTN => do_preview(hwnd),
                ID_RUN_BTN => do_run(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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
                return String::from_utf16_lossy(&buf[..len]);
            }
        }
    }
    String::new()
}

fn get_edit_text(hwnd: HWND, id: i32) -> String {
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

/// Strips characters Windows filenames can't contain and clamps length -
/// same rules `main.rs::sanitize_filename_component` already established
/// for the old inline splitter, duplicated here rather than exported
/// across the app/dialogs boundary for one small pure function.
fn sanitize_filename_component(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    out = out.trim().to_string();
    if out.chars().count() > 60 {
        out = out.chars().take(60).collect();
    }
    out
}
