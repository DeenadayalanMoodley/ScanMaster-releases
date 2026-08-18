//! Audio Export dialog - real port of C#'s `AudioExportDialog`/
//! `AudioOptionsPanel`. Real gap fixed: `File > Save as Audio` used to be
//! a single file-save prompt with hardcoded format (WAV, then MP3 if
//! ffmpeg happens to be on PATH) and no way to split a long document into
//! chapters - despite `scanmaster_core::audio_export::{AudioExportOptions,
//! AudioSplitMode, AudioFormat, plan_chapters, plan_chapters_by_page_count}`
//! and `ffmpeg::{encode, write_chapter_metadata}` already existing as a
//! real, fully-working backend that was simply never wired to any UI.
//!
//! This dialog exposes: real format choice (WAV/MP3/M4A/M4B/FLAC/OGG, all
//! genuinely supported by `ffmpeg::encode`), and real split-mode choice
//! (single file, single file with embedded chapter markers, separate
//! files by heading level, separate files by page count) with real
//! heading-level/pages-per-file controls. Rendering is sequential (one
//! chapter's TTS call after another, not parallel) - `AudioExportPriority`
//! is accepted and threaded through but has no real effect on thread
//! count, since no parallel renderer exists in this Rust port; flagged
//! rather than faked.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::audio_export::{AudioFormat, AudioSplitMode};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAudioExportDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Save as Audio";

pub(crate) const AE_ID_FORMAT_COMBO: i32 = 6401;
pub(crate) const AE_ID_SPLIT_COMBO: i32 = 6402;
pub(crate) const AE_ID_HEADING_LEVEL_BOX: i32 = 6403;
pub(crate) const AE_ID_PAGES_PER_FILE_BOX: i32 = 6404;
pub(crate) const AE_ID_OK_BTN: i32 = 1;
pub(crate) const AE_ID_CLOSE_BTN: i32 = 2;

const FORMATS: &[(AudioFormat, &str)] = &[
    (AudioFormat::Wav, "WAV (uncompressed)"),
    (AudioFormat::Mp3, "MP3"),
    (AudioFormat::M4a, "M4A (AAC)"),
    (AudioFormat::M4b, "M4B (AAC audiobook)"),
    (AudioFormat::Flac, "FLAC (lossless)"),
    (AudioFormat::Ogg, "OGG (Vorbis)"),
];

const SPLIT_MODES: &[(AudioSplitMode, &str)] = &[
    (AudioSplitMode::SingleFile, "Single file"),
    (AudioSplitMode::SingleFileWithChapters, "Single file with chapter markers"),
    (AudioSplitMode::SeparateFilesByHeading, "Separate files by heading level"),
    (AudioSplitMode::SeparateFilesByPageCount, "Separate files by page count"),
];

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

/// Result of the dialog, read by the caller after `show_audio_export_dialog`
/// returns `true`.
pub(crate) struct AudioExportChoice {
    pub format: AudioFormat,
    pub split_mode: AudioSplitMode,
    pub heading_level: i32,
    pub pages_per_file: i32,
}

thread_local! {
    static RESULT: std::cell::RefCell<Option<AudioExportChoice>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal-style: shows the dialog and pumps messages until OK/Cancel,
/// matching `show_input_dialog`'s established blocking pattern in
/// `main.rs` (simpler for a one-shot options picker than the hide/show
/// lazy-dialog pattern most other dialogs in this file use, since the
/// caller needs the result synchronously before deciding whether to also
/// prompt for an output path).
pub(crate) fn show_audio_export_dialog(hwnd_owner: HWND) -> Option<AudioExportChoice> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    populate_combos(hwnd);
    set_text(hwnd, AE_ID_HEADING_LEVEL_BOX, "1");
    set_text(hwnd, AE_ID_PAGES_PER_FILE_BOX, "20");

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, TranslateMessage, DispatchMessageW, MSG};
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let _ = EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        framework::hide_dialog(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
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
                CW_USEDEFAULT, CW_USEDEFAULT, 380, 280,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(audio export) failed")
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
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */
        | windows::Win32::UI::WindowsAndMessaging::WS_VSCROLL.0;

    framework::control(hwnd, instance, &static_class, "&Format:", 0, 12, 12, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 120, 10, 240, 200, AE_ID_FORMAT_COMBO);

    framework::control(hwnd, instance, &static_class, "&Split:", 0, 12, 44, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, 120, 42, 240, 200, AE_ID_SPLIT_COMBO);

    framework::control(hwnd, instance, &static_class, "&Heading level (for split by heading):", 0, 12, 84, 340, 18, 0);
    framework::control(hwnd, instance, &edit_class, "1", framework::EDIT_STYLE, 12, 104, 80, 22, AE_ID_HEADING_LEVEL_BOX);

    framework::control(hwnd, instance, &static_class, "&Pages per file (for split by page count):", 0, 12, 136, 340, 18, 0);
    framework::control(hwnd, instance, &edit_class, "20", framework::EDIT_STYLE, 12, 156, 80, 22, AE_ID_PAGES_PER_FILE_BOX);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 172, 210, 85, 26, AE_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 264, 210, 85, 26, AE_ID_CLOSE_BTN);
}

fn populate_combos(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_SETCURSEL, CB_RESETCONTENT};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_FORMAT_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in FORMATS {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(1)), Some(LPARAM(0))); // default MP3
        }
        if let Ok(combo) = GetDlgItem(Some(hwnd), AE_ID_SPLIT_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (_, label) in SPLIT_MODES {
                let wide = framework::to_wide(label);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))); // default Single file
        }
    }
}

fn do_ok(hwnd: HWND) {
    let format_idx = get_combo_sel(hwnd, AE_ID_FORMAT_COMBO);
    let split_idx = get_combo_sel(hwnd, AE_ID_SPLIT_COMBO);
    let format = FORMATS.get(format_idx.max(0) as usize).map(|f| f.0).unwrap_or(AudioFormat::Mp3);
    let split_mode = SPLIT_MODES.get(split_idx.max(0) as usize).map(|s| s.0).unwrap_or(AudioSplitMode::SingleFile);
    let heading_level = get_text(hwnd, AE_ID_HEADING_LEVEL_BOX).trim().parse::<i32>().unwrap_or(1).max(1);
    let pages_per_file = get_text(hwnd, AE_ID_PAGES_PER_FILE_BOX).trim().parse::<i32>().unwrap_or(20).max(1);

    RESULT.with(|c| *c.borrow_mut() = Some(AudioExportChoice { format, split_mode, heading_level, pages_per_file }));
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                AE_ID_CLOSE_BTN => DONE.with(|c| c.set(true)),
                AE_ID_OK_BTN => do_ok(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_combo_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        }
    }
    -1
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
