//! Batch Audio dialog — mirrors `ScanMaster.App/Dialogs/BatchAudioDialog.xaml.cs`:
//! pick several documents, an output folder, and render each one to audio
//! with the same engine/pipeline `main.rs`'s single-document "Save as Audio"
//! already uses (`crate::import_document_from_path` + SAPI5/WinRT synthesis
//! + optional ffmpeg MP3 encode).
//!
//! Scope note vs. C#: the C# dialog has a full options panel (engine, voice,
//! rate, split-by-heading/page-count, priority tuning) driven by
//! `AudioExportSupport`/`AudioExporter`, none of which exist in this Rust
//! port yet - the Rust "Save as Audio" pipeline itself is single-file,
//! whole-document-as-one-WAV only, with no split modes. This dialog matches
//! THAT pipeline's real capabilities (loop the same single-document renderer
//! over N files), not the fuller C# one - building split-mode support here
//! first would be scope creep past what single-document export can do today.
//! Also dropped: C#'s "Add Folder" (recursive directory scan) button - only
//! "Add Files…" (multi-select) is implemented; adding a folder scan is a
//! small, contained follow-up if wanted, not attempted here.

use std::cell::RefCell;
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
pub(crate) const BA_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static FILES: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Custom message posted by the background conversion thread once it's
/// done, so `on_conversion_done` (re-enabling Convert, clearing RUNNING)
/// runs on the UI thread rather than racing with it. Same
/// PostMessageW-plus-real-window-message pattern `main.rs` uses for its own
/// cross-thread completions (`WM_APP_INSERT_TEXT`/`WM_APP_MESSAGE_BOX`), but
/// self-contained here since this dialog is the only thing that needs it -
/// no shared state through main.rs required, unlike the actual message-box
/// text/title which does need `crate::post_message_box`'s shared plumbing.
const BA_WM_CONVERSION_DONE: u32 = 0x8010;

pub(crate) fn show_batch_audio_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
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

    framework::control(hwnd, instance, &static_class, "&Books to convert:", 0, 12, 10, 200, 18, 0);
    // Real bug: `0x0100` was labeled LBS_MULTIPLESEL, but real
    // LBS_MULTIPLESEL is 0x0008 (0x0100 is LBS_NOINTEGRALHEIGHT) - this
    // file list was silently single-select-only despite the multi-select
    // intent. The bare `0x0080` (same recurring mislabel found elsewhere
    // this session) is fixed to the real LBS_NOTIFY value.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | 0x0008 /* LBS_MULTIPLESEL */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 30, 530, 220, BA_ID_FILE_LIST);

    framework::control(hwnd, instance, &button_class, "&Add Files…", framework::PUSHBUTTON_STYLE, 12, 258, 100, 24, BA_ID_ADD_FILES_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 120, 258, 90, 24, BA_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "Remove &All", framework::PUSHBUTTON_STYLE, 218, 258, 90, 24, BA_ID_REMOVE_ALL_BTN);

    framework::control(hwnd, instance, &static_class, "&Output folder:", 0, 12, 296, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 316, 440, 22, BA_ID_OUTPUT_BOX);
    framework::control(hwnd, instance, &button_class, "&Browse…", framework::PUSHBUTTON_STYLE, 458, 315, 84, 24, BA_ID_BROWSE_BTN);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 350, 530, 36, BA_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Convert", framework::PUSHBUTTON_STYLE, 342, 400, 90, 26, BA_ID_CONVERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 442, 400, 100, 26, BA_ID_CLOSE_BTN);
}

unsafe extern "system" fn ba_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if !RUNNING.with(|c| c.get()) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 && !RUNNING.with(|c| c.get()) => {
            framework::hide_dialog(hwnd); LRESULT(0)
        }
        BA_WM_CONVERSION_DONE => {
            on_conversion_done(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                BA_ID_CLOSE_BTN if !RUNNING.with(|c| c.get()) => framework::hide_dialog(hwnd),
                BA_ID_ADD_FILES_BTN => do_add_files(hwnd),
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

fn do_add_files(hwnd: HWND) {
    let paths = show_multi_file_dialog(hwnd);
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

/// Convert every queued file, one at a time, on a background thread -
/// reuses `crate::import_document_from_path` (the same format-dispatch
/// `do_file_open` uses) and the same SAPI5/WinRT + optional-ffmpeg pipeline
/// `crate::do_save_as_audio` uses for a single document, just looped. Real
/// per-file failures are collected and reported in one summary at the end
/// (mirrors C#'s `failures` list in `BatchAudioDialog.Convert_Click`)
/// instead of aborting the whole batch on the first bad file.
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

    RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, BA_ID_CONVERT_BTN, false);
    set_text(hwnd, BA_ID_STATUS, &format!("Converting 0/{}…", files.len()));

    let engine = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_engine"))
        .unwrap_or_else(|| "sapi5".to_string());
    let rate = crate::speech_manager::SPEECH_RATE.with(|c| c.get());
    let volume = crate::speech_manager::SPEECH_VOLUME.with(|c| c.get());
    let hwnd_raw = hwnd.0 as usize;

    std::thread::spawn(move || {
        let mut ok_count = 0usize;
        let mut failures: Vec<String> = Vec::new();

        for file in files.iter() {
            let base_name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("book").to_string();

            let doc = match crate::import_document_from_path(file) {
                Ok(doc) => doc,
                Err(e) => {
                    failures.push(format!("{base_name}: {e}"));
                    continue;
                }
            };
            let text = scanmaster_core::text::export_text(&doc);
            if text.trim().is_empty() {
                failures.push(format!("{base_name}: document is empty"));
                continue;
            }

            let wav_bytes = match engine.to_lowercase().as_str() {
                "winrt" if crate::winrt_tts::is_available() => {
                    let speaking_rate = crate::winrt_tts::sapi_rate_to_speaking_rate(rate);
                    crate::winrt_tts::synthesize_to_wav_blocking(&text, None, speaking_rate)
                        .or_else(|_| crate::synthesize_sapi5_to_wav(&text, rate, volume))
                }
                _ => crate::synthesize_sapi5_to_wav(&text, rate, volume),
            };
            let wav_bytes = match wav_bytes {
                Ok(w) => w,
                Err(e) => {
                    failures.push(format!("{base_name}: {e}"));
                    continue;
                }
            };

            let wav_path = out_dir.join(format!("{base_name}.wav"));
            if let Err(e) = std::fs::write(&wav_path, &wav_bytes) {
                failures.push(format!("{base_name}: failed to write {}: {e}", wav_path.display()));
                continue;
            }

            let ffmpeg = crate::ffmpeg::find_ffmpeg();
            if crate::ffmpeg::is_ffmpeg_available(&ffmpeg) {
                let mp3_path = wav_path.with_extension("mp3");
                let opts = crate::ffmpeg::EncodeOptions::default();
                if crate::ffmpeg::encode(&ffmpeg, &wav_path, &mp3_path, scanmaster_core::audio_export::AudioFormat::Mp3, "128k", &opts).is_ok() {
                    let _ = std::fs::remove_file(&wav_path);
                }
            }

            ok_count += 1;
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

/// Called back on the UI thread (via `crate::post_batch_audio_done`) once
/// the background conversion loop finishes, to re-enable the Convert button.
fn on_conversion_done(hwnd: HWND) {
    RUNNING.with(|c| c.set(false));
    set_enabled(hwnd, BA_ID_CONVERT_BTN, true);
    set_text(hwnd, BA_ID_STATUS, "Done. See the summary dialog for results.");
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
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = EnableWindow(child, enabled);
        }
    }
}

/// Multi-select "Add books" file picker. Correctly parses
/// `OFN_ALLOWMULTISELECT`'s null-separated buffer (directory, then one or
/// more filenames, double-null terminated) - `do_batch_convert`'s own copy
/// of this dialog in `main.rs` doesn't parse it at all, just shows the raw
/// buffer in a message box, which is a separate, already-tracked gap in
/// that other feature, not fixed here.
fn show_multi_file_dialog(hwnd: HWND) -> Vec<PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let filter = framework::to_wide(
        "Documents (*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm)\0*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm\0All Files\0*.*\0\0",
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
pub(crate) fn show_folder_dialog(hwnd: HWND, title: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{SHBrowseForFolderW, SHGetPathFromIDListW, BROWSEINFOW, BIF_RETURNONLYFSDIRS, BIF_NEWDIALOGSTYLE};
    let title_w = framework::to_wide(title);
    let bi = BROWSEINFOW {
        hwndOwner: hwnd,
        pidlRoot: std::ptr::null_mut(),
        pszDisplayName: windows::core::PWSTR::null(),
        lpszTitle: PCWSTR(title_w.as_ptr()),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: None,
        lParam: LPARAM(0),
        iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() { return None; }
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
        windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const _));
        if !ok { return None; }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}
