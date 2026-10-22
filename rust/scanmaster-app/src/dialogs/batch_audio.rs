//! Batch Audio dialog — mirrors `legacy/ScanMaster.App/Dialogs/BatchAudioDialog.xaml.cs`.
//! Real rewrite (user-reported gap: "batch convert audio is not fully
//! implemented, does not follow the pattern of the C# application"):
//! previously this flattened each document to one giant string via
//! `scanmaster_core::text::export_text` and made a single hardcoded-MP3
//! SAPI5/WinRT call per file, ignoring engine/voice/rate/split-mode choice
//! entirely and pulling engine/rate/volume from whatever the global prefs
//! happened to be. It now shows the same options dialog "Save as Audio"
//! uses ONCE before the batch starts (mirroring C#'s own pattern of
//! applying one `AudioOptionsPanel` choice to every queued file) and
//! renders each file through the shared `audio_export_runner` pipeline -
//! same chapter planning, same parallel/per-style/metadata handling, same
//! bounded-memory output.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
use crate::audio_export_runner::{self, AudioOutputTarget, AudioRenderSettings};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterBatchAudioDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Batch Convert to Audio";

pub(crate) const BA_ID_FILE_LIST: i32 = 5901;
pub(crate) const BA_ID_ADD_FILES_BTN: i32 = 5902;
pub(crate) const BA_ID_REMOVE_BTN: i32 = 5903;
pub(crate) const BA_ID_REMOVE_ALL_BTN: i32 = 5904;
pub(crate) const BA_ID_OUTPUT_BOX: i32 = 5905;
pub(crate) const BA_ID_BROWSE_BTN: i32 = 5906;
pub(crate) const BA_ID_STATUS: i32 = 5907;
pub(crate) const BA_ID_CONVERT_BTN: i32 = 5908;
pub(crate) const BA_ID_ADD_FOLDER_BTN: i32 = 5909;
pub(crate) const BA_ID_CLOSE_BTN: i32 = 2;

/// Same document extensions `show_multi_file_dialog`'s filter already
/// lists - reused by the recursive "Add Folder" scan so both entry points
/// accept the identical set of importable formats.
const SUPPORTED_EXTENSIONS: &[&str] = &[
    "smdx", "docx", "epub", "pdf", "html", "htm", "txt", "rtf", "md", "odt", "doc", "chm", "pptx", "xlsx", "xls",
];

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CANCEL_FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Custom messages posted by the background conversion thread so all UI
/// updates (status text, re-enabling Convert) run on the UI thread rather
/// than racing with it - same pattern `main.rs` uses for its own
/// cross-thread completions.
const BA_WM_CONVERSION_DONE: u32 = 0x8010;
const BA_WM_STATUS_UPDATE: u32 = 0x8012;

pub(crate) fn show_batch_audio_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_batch_audio_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_ba_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 460,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(batch audio) failed")
        };
        create_ba_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_ba_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(ba_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_ba_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "Boo&ks to convert:", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0008 /* LBS_MULTIPLESEL */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 30, 530, 220, BA_ID_FILE_LIST);

    framework::control(hwnd, instance, &button_class, "&Add Files…", framework::PUSHBUTTON_STYLE, 12, 258, 100, 24, BA_ID_ADD_FILES_BTN);
    framework::control(hwnd, instance, &button_class, "Add &Folder…", framework::PUSHBUTTON_STYLE, 118, 258, 100, 24, BA_ID_ADD_FOLDER_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 224, 258, 90, 24, BA_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "Remove A&ll", framework::PUSHBUTTON_STYLE, 320, 258, 90, 24, BA_ID_REMOVE_ALL_BTN);

    framework::control(hwnd, instance, &static_class, "&Output folder:", 0, 12, 296, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 316, 440, 22, BA_ID_OUTPUT_BOX);
    framework::control(hwnd, instance, &button_class, "&Browse…", framework::PUSHBUTTON_STYLE, 458, 315, 84, 24, BA_ID_BROWSE_BTN);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 350, 530, 36, BA_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Convert…", framework::PUSHBUTTON_STYLE, 342, 400, 90, 26, BA_ID_CONVERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 442, 400, 100, 26, BA_ID_CLOSE_BTN);
}

unsafe extern "system" fn ba_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if RUNNING.with(|c| c.get()) {
                request_cancel();
            } else {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            if RUNNING.with(|c| c.get()) { request_cancel(); } else { framework::hide_dialog(hwnd); }
            LRESULT(0)
        }
        BA_WM_CONVERSION_DONE => {
            on_conversion_done(hwnd);
            LRESULT(0)
        }
        BA_WM_STATUS_UPDATE => {
            let text = STATUS_TEXT.lock().unwrap_or_else(|e| e.into_inner()).clone();
            set_text(hwnd, BA_ID_STATUS, &text);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                BA_ID_CLOSE_BTN => {
                    if RUNNING.with(|c| c.get()) { request_cancel(); } else { framework::hide_dialog(hwnd); }
                }
                BA_ID_ADD_FILES_BTN => do_add_files(hwnd),
                BA_ID_ADD_FOLDER_BTN => do_add_folder(hwnd),
                BA_ID_REMOVE_BTN => do_remove_selected(hwnd),
                BA_ID_REMOVE_ALL_BTN => do_remove_all(hwnd),
                BA_ID_BROWSE_BTN => do_browse_output(hwnd),
                BA_ID_CONVERT_BTN => do_convert(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn request_cancel() {
    CANCEL_FLAG.with(|c| {
        if let Some(flag) = c.borrow().as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    });
}

fn do_add_files(hwnd: HWND) {
    let paths = show_multi_file_dialog(hwnd);
    add_files(hwnd, paths);
}

/// Recursive folder scan for the 12 supported document extensions - real
/// gap closed here (C# has "Add Folder…", the old Rust dialog only had
/// "Add Files…"). Symlinks aren't followed (`fs::read_dir` doesn't follow
/// them for the entries it yields as directories vs files on Windows
/// junctions/reparse points in the common case), matching a conservative,
/// non-looping scan.
fn do_add_folder(hwnd: HWND) {
    let Some(dir) = show_folder_dialog(hwnd, "Add a folder of books") else { return };
    let mut found = Vec::new();
    scan_folder_recursive(&dir, &mut found);
    add_files(hwnd, found);
}

fn scan_folder_recursive(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_folder_recursive(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if SUPPORTED_EXTENSIONS.iter().any(|s| s.eq_ignore_ascii_case(ext)) {
                out.push(path);
            }
        }
    }
}

fn add_files(hwnd: HWND, paths: Vec<PathBuf>) {
    let mut added = 0;
    FILES.with(|cell| {
        let mut files = cell.borrow_mut();
        for p in paths {
            if !files.iter().any(|existing| existing == &p) {
                files.push(p);
                added += 1;
            }
        }
    });
    if added > 0 {
        refresh_list(hwnd);
    }
}

fn do_remove_selected(hwnd: HWND) {
    let selected = get_selected_indices(hwnd);
    if selected.is_empty() { return; }
    FILES.with(|cell| {
        let mut files = cell.borrow_mut();
        for &idx in selected.iter().rev() {
            if (idx as usize) < files.len() {
                files.remove(idx as usize);
            }
        }
    });
    refresh_list(hwnd);
}

fn do_remove_all(hwnd: HWND) {
    FILES.with(|cell| cell.borrow_mut().clear());
    refresh_list(hwnd);
}

fn do_browse_output(hwnd: HWND) {
    if let Some(folder) = show_folder_dialog(hwnd, "Choose output folder") {
        set_text(hwnd, BA_ID_OUTPUT_BOX, &folder.to_string_lossy());
    }
}

/// Convert every queued file, one at a time, on a background thread.
/// Shows the same "Save as Audio" options dialog ONCE up front (engine,
/// voice, rate, volume, bitrate, split mode, priority, per-style) and
/// applies that one choice to every file via the shared
/// `audio_export_runner::render_document_to_audio`, exactly mirroring C#'s
/// own "one `AudioOptionsPanel` choice applied to the whole batch" pattern
/// - real gap closed vs. the old per-file hardcoded-engine/rate/MP3-only
/// version. Real per-file failures are collected and reported in one
/// summary at the end, real cancellation is checked between (and, via
/// `render_document_to_audio`'s own `on_progress`, within) files.
fn do_convert(hwnd: HWND) {
    if RUNNING.with(|c| c.get()) { return; }
    let files = FILES.with(|c| c.borrow().clone());
    if files.is_empty() {
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                Some(hwnd), PCWSTR(framework::to_wide("Add at least one book to convert.").as_ptr()),
                PCWSTR(framework::to_wide("Batch Convert").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            )
        };
        return;
    }
    let out_dir_text = get_text(hwnd, BA_ID_OUTPUT_BOX);
    let out_dir = PathBuf::from(out_dir_text.trim());
    if out_dir_text.trim().is_empty() || !out_dir.is_dir() {
        let _ = unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                Some(hwnd), PCWSTR(framework::to_wide("Choose a valid output folder.").as_ptr()),
                PCWSTR(framework::to_wide("Batch Convert").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            )
        };
        return;
    }

    let Some(choice) = super::audio_export::show_audio_export_dialog(hwnd, None) else {
        return;
    };
    let (book, zip_folder) = (choice.book, choice.zip_folder);
    let settings = AudioRenderSettings::from(&choice);
    let separate_files = matches!(
        choice.split_mode,
        scanmaster_core::audio_export::AudioSplitMode::SeparateFilesByHeading
            | scanmaster_core::audio_export::AudioSplitMode::SeparateFilesByPageCount
    );
    let ext = choice.format.extension().to_string();

    let cancel_flag = Arc::new(AtomicBool::new(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel_flag.clone()));

    RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, BA_ID_CONVERT_BTN, false);
    set_text(hwnd, BA_ID_STATUS, &format!("Converting 0/{}…", files.len()));

    let hwnd_raw = hwnd.0 as usize;
    let total_files = files.len();

    std::thread::spawn(move || {
        let mut ok_count = 0usize;
        let mut failures: Vec<String> = Vec::new();

        for (i, file) in files.iter().enumerate() {
            if cancel_flag.load(Ordering::Relaxed) {
                failures.push("cancelled by user".to_string());
                break;
            }
            let base_name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("book").to_string();
            post_status(hwnd_raw, &format!("Converting {base_name} ({}/{total_files})…", i + 1));

            let doc = match crate::import_document_from_path(file) {
                // A page's AI description (PDF import) is read too.
                Ok(mut doc) => {
                    doc.show_page_descriptions();
                    doc
                }
                Err(e) => { failures.push(format!("{base_name}: {e}")); continue; }
            };
            let has_content = doc.pages.iter().flat_map(|p| &p.blocks)
                .any(|b| !scanmaster_core::audio_export::block_text(b).trim().is_empty());
            if !has_content {
                failures.push(format!("{base_name}: document is empty"));
                continue;
            }

            // Separate files and DAISY books: a folder named after the book.
            let output = if separate_files || matches!(book, Some(scanmaster_core::talking_book::BookKind::Daisy202 | scanmaster_core::talking_book::BookKind::Daisy3)) {
                let dir = audio_export_runner::fresh_folder(out_dir.join(sanitize_book_folder_name(&base_name)));
                AudioOutputTarget::Folder(dir)
            } else if book.is_some() {
                AudioOutputTarget::SingleFile(out_dir.join(format!("{base_name}.epub")))
            } else {
                AudioOutputTarget::SingleFile(out_dir.join(format!("{base_name}.{}", ext.trim_start_matches('.'))))
            };
            let folder = match &output {
                AudioOutputTarget::Folder(dir) => Some(dir.clone()),
                _ => None,
            };

            let hwnd_raw2 = hwnd_raw;
            let file_label = base_name.clone();
            let on_progress = move |done: u32, chapter_total: u32| {
                post_status(hwnd_raw2, &format!(
                    "Converting {file_label} ({}/{total_files}): part {done} of {chapter_total}…", i + 1
                ));
            };
            let result = match (book, &output) {
                (Some(kind), AudioOutputTarget::Folder(path) | AudioOutputTarget::SingleFile(path)) => {
                    // A book whose check found problems is listed in the summary.
                    audio_export_runner::render_talking_book(&doc, &settings, kind, path, &cancel_flag, &on_progress).map(|report| {
                        if !report.contains("no problems found") {
                            failures.push(format!("{base_name}: made, but {}", report.trim_start_matches("Checked with ").replacen(": ", " found ", 1)));
                        }
                        let issues = scanmaster_core::talking_book::heading_issues(&doc);
                        if !issues.is_empty() {
                            failures.push(format!("{base_name}: made, but its headings have {} problem(s) (Review > Check Heading Structure): {}", issues.len(), issues[0]));
                        }
                    })
                }
                (None, _) => audio_export_runner::render_document_to_audio(&doc, &settings, output, &cancel_flag, &on_progress),
            };
            let result = match (result, &folder) {
                (Ok(()), Some(dir)) if zip_folder => audio_export_runner::zip_folder(dir).map(|_| ()),
                (r, _) => r,
            };
            match result {
                Ok(()) => ok_count += 1,
                Err(e) if e == "cancelled" => { failures.push(format!("{base_name}: cancelled")); break; }
                Err(e) => failures.push(format!("{base_name}: {e}")),
            }
        }

        let summary = if failures.is_empty() {
            format!("Done — converted {ok_count} book(s).")
        } else {
            format!("Finished: {ok_count} succeeded, {} failed.\n\n{}", failures.len(), failures.join("\n"))
        };
        crate::post_message_box(hwnd_raw, &summary, "Batch Convert to Audio");
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), BA_WM_CONVERSION_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

/// The status line's text, set by the conversion thread for the UI thread.
/// (It was a thread-local, so the conversion thread wrote its own copy and
/// the status line never changed during a batch.)
static STATUS_TEXT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Posts a status-text update to the dialog's UI thread - the background
/// conversion thread never touches the HWND's text directly.
fn post_status(hwnd_raw: usize, text: &str) {
    *STATUS_TEXT.lock().unwrap_or_else(|e| e.into_inner()) = text.to_string();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), BA_WM_STATUS_UPDATE, WPARAM(0), LPARAM(0));
    }
}

fn sanitize_book_folder_name(name: &str) -> String {
    audio_export_runner::sanitize_for_filename(name)
}

fn refresh_list(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        let Ok(list) = GetDlgItem(Some(hwnd), BA_ID_FILE_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        FILES.with(|cell| {
            for path in cell.borrow().iter() {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("(unknown)");
                let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
                let display = format!("{name}   —   {folder}");
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        });
    }
    set_text(hwnd, BA_ID_STATUS, &FILES.with(|c| format!("{} file(s) queued.", c.borrow().len())));
}

fn get_selected_indices(hwnd: HWND) -> Vec<i32> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETSELCOUNT, LB_GETSELITEMS};
        let Ok(list) = GetDlgItem(Some(hwnd), BA_ID_FILE_LIST) else { return Vec::new() };
        let count = SendMessageW(list, LB_GETSELCOUNT, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if count <= 0 { return Vec::new(); }
        let mut buf = vec![0i32; count as usize];
        SendMessageW(list, LB_GETSELITEMS, Some(WPARAM(count as usize)), Some(LPARAM(buf.as_mut_ptr() as isize)));
        buf
    }
}

/// Called back on the UI thread once the background conversion loop
/// finishes, to re-enable the Convert button and clear the cancel flag.
fn on_conversion_done(hwnd: HWND) {
    RUNNING.with(|c| c.set(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = None);
    set_enabled(hwnd, BA_ID_CONVERT_BTN, true);
    set_text(hwnd, BA_ID_STATUS, "Done. See the summary dialog for results.");
    framework::focus_control(hwnd, BA_ID_CONVERT_BTN);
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

/// Multi-select "Add books" file picker. Correctly parses
/// `OFN_ALLOWMULTISELECT`'s null-separated buffer (directory, then one or
/// more filenames, double-null terminated).
fn show_multi_file_dialog(hwnd: HWND) -> Vec<PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let filter = framework::to_wide(
        "Documents (*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm;*.pptx;*.xlsx;*.xls)\0*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm;*.pptx;*.xlsx;*.xls\0All Files\0*.*\0\0",
    );
    let title = framework::to_wide("Add books");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        hInstance: windows::Win32::Foundation::HINSTANCE::default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrCustomFilter: windows::core::PWSTR::null(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrFileTitle: windows::core::PWSTR::null(),
        nMaxFileTitle: 0,
        lpstrInitialDir: windows::core::PCWSTR::null(),
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST,
        nFileExtension: 0,
        lpstrDefExt: windows::core::PCWSTR::null(),
        ..Default::default()
    };
    let mut results = Vec::new();
    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            // Split the buffer on embedded NULs; a trailing empty string
            // marks the double-NUL terminator.
            let mut parts: Vec<String> = Vec::new();
            let mut start = 0usize;
            for i in 0..buf.len() {
                if buf[i] == 0 {
                    if i == start { break; } // double NUL = end
                    parts.push(String::from_utf16_lossy(&buf[start..i]));
                    start = i + 1;
                }
            }
            if parts.len() == 1 {
                // Single file selected: the whole string is the full path.
                results.push(PathBuf::from(&parts[0]));
            } else if parts.len() > 1 {
                let dir = PathBuf::from(&parts[0]);
                for name in &parts[1..] {
                    results.push(dir.join(name));
                }
            }
        }
    }
    results
}

/// Folder picker via the classic Shell `SHBrowseForFolderW` API. Made
/// `pub(crate)` so `dialogs::audio_export` can reuse it too, instead of
/// duplicating this ~25-line block for the "separate files" split modes'
/// output-folder prompt.
/// The standard Windows folder picker (the Open dialog choosing folders):
/// a Folder box to type or paste a path into, plus the usual navigation.
/// (It used to be the old "Browse for Folder" tree, which had no box to
/// type a path and was hard to use with a screen reader.)
pub(crate) fn show_folder_dialog(hwnd: HWND, title: &str) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let title_w = framework::to_wide(title);
        let _ = dialog.SetTitle(PCWSTR(title_w.as_ptr()));
        dialog.Show(Some(hwnd)).ok()?; // an error when cancelled
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}
