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
    let types = vec![
        ("Web page (*.html)".to_string(), vec!["html".to_string()]),
        ("Spreadsheet, CSV (*.csv)".to_string(), vec!["csv".to_string()]),
    ];
    let table: Vec<Vec<String>> = types.iter().map(|(_, e)| e.clone()).collect();
    let offered = std::path::PathBuf::from(format!("{stem}.html"));
    let confirm = crate::preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.confirm_overwrite", true)).unwrap_or(true);
    let (picked, index) = crate::save_names::pick_save(owner, Some("Save batch report"), Some(&offered), &types, false, confirm).ok().flatten()?;
    // The name follows the type chosen; a dot inside the name ("v2.1 report") is not an extension.
    let (name, _) = crate::save_names::decide(&picked.to_string_lossy(), Some(&offered.to_string_lossy()), index, &table);
    Some(std::path::PathBuf::from(name))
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
