//! Scan > Batch Report: saves one table for every page of the batch just
//! scanned or imported (`crate::batch_log`) as an accessible HTML page or a
//! CSV file, announces what was saved, and offers to open it.
//!
//! The file type is chosen in the Save dialog's "Save as type" list (HTML
//! first). `SCANMASTER_TEST_BATCH_REPORT_PATH` (test hook) saves straight to
//! that path with no dialogs, for the end-to-end test.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

use super::framework;

const TITLE: &str = "Batch Report";

pub(crate) fn run(owner: HWND) {
    let Some((source, _, _)) = crate::batch_log::snapshot() else {
        let _ = crate::show_message_box(
            owner,
            "There are no pages in a batch yet. Scan pages with Scan and Recognize, import a PDF, or open a picture first: the report covers the pages read since then.",
            TITLE,
        );
        return;
    };
    if let Ok(path) = std::env::var("SCANMASTER_TEST_BATCH_REPORT_PATH") {
        match crate::batch_log::save(std::path::Path::new(&path)) {
            Ok(msg) => {
                scanmaster_core::logging::log_info("BatchReport", &msg);
                crate::announce_for_screen_reader(msg);
            }
            Err(e) => scanmaster_core::logging::log_warn("BatchReport", &e),
        }
        return;
    }
    let stem = format!("Batch report {}", source.replace(['/', '\\', ':'], "-"));
    let Some(path) = ask_path(owner, &stem) else { return };
    match crate::batch_log::save(&path) {
        Ok(msg) => {
            crate::announce_for_screen_reader(msg.clone());
            if ask_open(owner, &format!("{msg}.\n\nOpen it now?")) {
                open_file(owner, &path);
            }
        }
        Err(e) => {
            let _ = crate::show_message_box(owner, &e, TITLE);
        }
    }
}

fn ask_path(owner: HWND, stem: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let mut buf = [0u16; 520];
    let suggested: Vec<u16> = format!("{stem}.html").encode_utf16().take(buf.len() - 1).collect();
    buf[..suggested.len()].copy_from_slice(&suggested);
    // The filter list is pairs of text ending in a double NUL.
    let filter: Vec<u16> = "Web page (*.html)\0*.html\0Spreadsheet, CSV (*.csv)\0*.csv\0\0".encode_utf16().collect::<Vec<_>>();
    let def_ext = framework::to_wide("html");
    let title = framework::to_wide("Save batch report");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_EXPLORER,
        ..Default::default()
    };
    unsafe {
        if !GetSaveFileNameW(&mut ofn).as_bool() {
            return None;
        }
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let mut path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    // The type chosen in the list wins when the name has no matching extension.
    let has_ext = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("csv"));
    if !has_ext {
        path.set_extension(if ofn.nFilterIndex == 2 { "csv" } else { "html" });
    }
    Some(path)
}

fn ask_open(owner: HWND, text: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let t = framework::to_wide(text);
    let title = framework::to_wide(TITLE);
    unsafe { MessageBoxW(Some(owner), PCWSTR(t.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

fn open_file(owner: HWND, path: &std::path::Path) {
    let file = framework::to_wide(&path.to_string_lossy());
    let verb = framework::to_wide("open");
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(Some(owner), PCWSTR(verb.as_ptr()), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL)
    };
    if result.0 as isize <= 32 {
        let _ = crate::show_message_box(owner, &format!("The report couldn't be opened. It is saved at {}", path.display()), TITLE);
    }
}
