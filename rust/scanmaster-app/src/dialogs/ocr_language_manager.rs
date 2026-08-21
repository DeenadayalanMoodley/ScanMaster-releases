//! OCR Language Manager dialog - real port of
//! `OcrLanguageManagerDialog.xaml.cs`. Real gap fixed: `Scan > Manage OCR
//! Languages` used to be a `println!` stub with no dialog at all. Lists
//! Tesseract `.traineddata` packs in the bundled `tools/tesseract/tessdata`
//! directory (the same path `ocr_tesseract.rs::find_tessdata` resolves
//! against `tesseract.exe`'s own location), with real Add/Remove/Open
//! Folder - not a mock, these are genuine filesystem operations against
//! the same directory Tesseract itself reads from.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterOcrLanguageManagerDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Manage OCR Languages";

pub(crate) const OL_ID_PATH_LABEL: i32 = 5601;
pub(crate) const OL_ID_LIST: i32 = 5602;
pub(crate) const OL_ID_STATUS: i32 = 5603;
pub(crate) const OL_ID_ADD_BTN: i32 = 5604;
pub(crate) const OL_ID_REMOVE_BTN: i32 = 5605;
pub(crate) const OL_ID_OPEN_FOLDER_BTN: i32 = 5606;
pub(crate) const OL_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static FILE_NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Real bug found live while verifying the OCR-language-dropdown fix
/// (`language_packs::installed_codes_for_engine`, which delegates here via
/// `language_packs::tessdata_dir`): same "flat dev-layout" bug already
/// found and fixed in `ocr_tesseract.rs`/`pandoc.rs`/`ffmpeg.rs` (Round 4,
/// see `docs/things-to-do.md`) - looked for `tools/tesseract/tessdata`
/// directly next to `current_exe()`, correct only for a flat dev build,
/// wrong for the real shipped layout where the running binary is
/// `app\ScanMaster.exe` and `tools\` is a SIBLING of `app\`. This
/// particular copy of the bug was invisible in Round 4 because the OCR
/// Language Manager dialog was never part of that report or that live
/// test - confirmed live here: running the real `dist\ScanMaster-rust\
/// app\ScanMaster.exe`, Tesseract's language dropdown showed only the
/// single English fallback despite 116 real `.traineddata` files being
/// genuinely bundled one level up. `AppPaths::resolve()` (already correct,
/// already used by the other three) tried first, falling back to the old
/// flat-layout guess for a dev/cargo-run build.
pub(crate) fn tessdata_dir() -> std::path::PathBuf {
    if let Ok(paths) = crate::app_paths::AppPaths::resolve() {
        let dir = paths.tessdata_directory();
        if dir.is_dir() {
            return dir;
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("tools").join("tesseract").join("tessdata")))
        .unwrap_or_else(|| std::path::PathBuf::from("tools/tesseract/tessdata"))
}

pub(crate) fn show_ocr_language_manager_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    set_text(hwnd, OL_ID_PATH_LABEL, &tessdata_dir().display().to_string());
    refresh_languages(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_ocr_language_manager_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 460, 380,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(ocr language manager) failed")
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
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 420, 18, OL_ID_PATH_LABEL);
    // List height reduced from 240 to make room below for the status
    // label to wrap onto two lines instead of clipping.
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the Remove button below was permanently
    // disabled (never re-enabled on selection) - same class of bug as
    // preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 34, 420, 220, OL_ID_LIST);
    // Widened + given a second line of height - a live screenshot showed
    // the "No language packs installed..." status text clipped mid-word,
    // losing "Tesseract OCR." entirely at 420x18.
    framework::control(hwnd, instance, &static_class, "", 0, 12, 258, 440, 36, OL_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Add…", framework::PUSHBUTTON_STYLE, 12, 306, 90, 24, OL_ID_ADD_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 108, 306, 90, 24, OL_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "&Open Folder", framework::PUSHBUTTON_STYLE, 204, 306, 100, 24, OL_ID_OPEN_FOLDER_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 352, 306, 80, 24, OL_ID_CLOSE_BTN);
}

fn refresh_languages(hwnd: HWND) {
    let dir = tessdata_dir();
    let mut entries: Vec<(String, String, u64)> = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for entry in read.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("traineddata")).unwrap_or(false) {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let code = path.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                entries.push((code, name, size));
            }
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    FILE_NAMES.with(|c| *c.borrow_mut() = entries.iter().map(|(_, name, _)| name.clone()).collect());

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), OL_ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for (code, _, size) in &entries {
                let size_display = if *size > 1_048_576 {
                    format!("{:.1} MB", *size as f64 / 1_048_576.0)
                } else {
                    format!("{:.0} KB", *size as f64 / 1024.0)
                };
                let display = format!("{code}  ({size_display})");
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }

    let status = if !dir.exists() {
        "Tessdata directory does not exist. It will be created when you add a language.".to_string()
    } else if entries.is_empty() {
        "No language packs installed. Add .traineddata files to use Tesseract OCR.".to_string()
    } else {
        format!("{} language pack(s) installed.", entries.len())
    };
    set_text(hwnd, OL_ID_STATUS, &status);
    set_enabled(hwnd, OL_ID_REMOVE_BTN, false);
}

fn selected_index(hwnd: HWND) -> Option<usize> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), OL_ID_LIST) else { return None };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { None } else { Some(sel as usize) }
    }
}

fn do_add(hwnd: HWND) {
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_ALLOWMULTISELECT, OPENFILENAMEW};
    let mut buf = vec![0u16; 32768];
    let filter = framework::to_wide("Tesseract traineddata (*.traineddata)\0*.traineddata\0All Files\0*.*\0\0");
    let title = framework::to_wide("Add Tesseract Language Pack");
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
    let paths = unsafe {
        if !GetOpenFileNameW(&mut ofn).as_bool() {
            return;
        }
        crate::parse_multiselect_paths(&buf)
    };
    if paths.is_empty() {
        return;
    }

    let dir = tessdata_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        let _ = crate::show_message_box(hwnd, &format!("Cannot create tessdata folder: {e}"), "Error");
        return;
    }
    let mut count = 0usize;
    let mut failed: Vec<String> = Vec::new();
    for path in &paths {
        let Some(name) = path.file_name() else { continue };
        let dest = dir.join(name);
        match std::fs::copy(path, &dest) {
            Ok(_) => count += 1,
            Err(e) => failed.push(format!("{}: {e}", path.display())),
        }
    }
    refresh_languages(hwnd);
    if !failed.is_empty() {
        let _ = crate::show_message_box(hwnd, &format!("Added {count} language pack(s). Failures:\n{}", failed.join("\n")), "Add Language Pack");
    }
}

fn do_remove(hwnd: HWND) {
    let Some(idx) = selected_index(hwnd) else { return };
    let file_name = FILE_NAMES.with(|c| c.borrow().get(idx).cloned());
    let Some(file_name) = file_name else { return };

    let confirm = unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            Some(hwnd),
            PCWSTR(framework::to_wide(&format!("Remove language pack '{file_name}'?")).as_ptr()),
            PCWSTR(framework::to_wide("Confirm").as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MB_YESNO | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
        )
    };
    if confirm != windows::Win32::UI::WindowsAndMessaging::IDYES {
        return;
    }
    let path = tessdata_dir().join(&file_name);
    if let Err(e) = std::fs::remove_file(&path) {
        let _ = crate::show_message_box(hwnd, &format!("Cannot remove: {e}"), "Error");
        return;
    }
    refresh_languages(hwnd);
}

fn do_open_folder(hwnd: HWND) {
    let dir = tessdata_dir();
    let _ = std::fs::create_dir_all(&dir);
    unsafe {
        use windows::Win32::UI::Shell::ShellExecuteW;
        let dir_w = framework::to_wide(&dir.display().to_string());
        let verb_w = framework::to_wide("open");
        let result = ShellExecuteW(Some(hwnd), PCWSTR(verb_w.as_ptr()), PCWSTR(dir_w.as_ptr()), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
        if result.0 as isize <= 32 {
            let _ = crate::show_message_box(hwnd, "Cannot open folder.", "Error");
        }
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                OL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                OL_ID_LIST if code == 1 /* LBN_SELCHANGE */ => set_enabled(hwnd, OL_ID_REMOVE_BTN, selected_index(hwnd).is_some()),
                OL_ID_ADD_BTN => do_add(hwnd),
                OL_ID_REMOVE_BTN => do_remove(hwnd),
                OL_ID_OPEN_FOLDER_BTN => do_open_folder(hwnd),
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
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = EnableWindow(child, enabled);
        }
    }
}
