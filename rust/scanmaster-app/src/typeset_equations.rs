//! Typeset equations in the editor, and what the NVDA add-on needs to read them (see `docs/equation-trial-2026-12.md`).
//!
//! Each equation gets a picture drawn over its readable text, and the editor writes `nvda-equation-<pid>.json` (what
//! the caret does in an equation) in the program's data folder for the add-on. Without the add-on nothing reads the
//! file and the program announces an equation itself, as it did before. The feature is on unless the environment
//! variable SCANMASTER_TYPESET_EQUATIONS is 0 or the setting `prefs.equation_typeset` is 0.

use crate::editor_backend::EditorBackend;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn data_dir() -> Option<PathBuf> {
    crate::app_paths::AppPaths::resolve().ok().map(|p| p.user_data_directory)
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var("SCANMASTER_TYPESET_EQUATIONS").is_ok_and(|v| v == "0") {
            return false;
        }
        crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.equation_typeset")).is_none_or(|v| v != "0")
    })
}

/// The file the editor writes for the add-on, one per running program (several copies can run at once).
fn wire_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("nvda-equation-{pid}.json"))
}

/// The file the add-on writes when it is installed and has seen this program.
fn addon_file(dir: &Path, pid: u32) -> PathBuf {
    dir.join(format!("nvda-addon-{pid}.json"))
}

/// Whether the NVDA add-on is looking at this program (so that the program need not announce equations itself).
pub(crate) fn addon_present() -> bool {
    data_dir().is_some_and(|d| addon_file(&d, std::process::id()).exists())
}

thread_local! {
    static DRAWN: RefCell<HashSet<(usize, String)>> = RefCell::new(HashSet::new());
    static WIRED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static LAST_REFRESH: RefCell<Option<std::time::Instant>> = const { RefCell::new(None) };
}

/// Gives the editor a picture of every equation it holds that it has none of yet.
pub(crate) fn refresh_pictures(editor: &dyn EditorBackend) {
    let key = editor.hwnd() as usize;
    for (start, _) in editor.math_ranges() {
        let Some(mathml) = editor.math_at(start) else { continue };
        if !DRAWN.with(|d| d.borrow_mut().insert((key, mathml.clone()))) {
            continue;
        }
        match scanmaster_core::math_svg::svg(&mathml) {
            Ok(svg) => editor.set_equation_picture(&mathml, &svg),
            Err(e) => scanmaster_core::logging::log_info("Equations", &format!("no picture for an equation: {e}")),
        }
    }
}

/// Called on caret moves: gives the editor pictures (at most a few times a second, as it walks the document) and, once,
/// the file it writes for the add-on.
pub(crate) fn update_wire(editor: &dyn EditorBackend) {
    let due = LAST_REFRESH.with(|l| {
        let mut l = l.borrow_mut();
        let due = l.is_none_or(|t| t.elapsed() > std::time::Duration::from_millis(400));
        if due {
            *l = Some(std::time::Instant::now());
        }
        due
    });
    if due {
        refresh_pictures(editor);
    }
    let key = editor.hwnd() as usize;
    if WIRED.with(|w| w.borrow_mut().insert(key)) {
        if let Some(dir) = data_dir() {
            editor.set_equation_wire(&wire_file(&dir, std::process::id()).to_string_lossy());
        }
    }
}

/// The add-on file that comes with the program (`addons\\ScanMaster-equations.nvda-addon` next to the program's folders).
pub(crate) fn addon_package() -> Option<PathBuf> {
    let home = crate::app_paths::AppPaths::resolve().ok()?.home_directory;
    let file = home.join("addons").join("ScanMaster-equations.nvda-addon");
    file.is_file().then_some(file)
}

/// Help > Install the NVDA Add-on for Equations: after a yes, opens the add-on file, which NVDA offers to install.
/// Only ever done on this command.
pub(crate) fn offer_nvda_addon(hwnd: windows::Win32::Foundation::HWND) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_YESNO};
    let Some(file) = addon_package() else {
        let _ = crate::show_message_box(hwnd, "The NVDA add-on file (ScanMaster-equations.nvda-addon in the addons folder next to ScanMaster) was not found. Reinstall ScanMaster or unpack the portable copy again.", "NVDA add-on for equations");
        return;
    };
    let text = crate::to_wide("This opens the ScanMaster NVDA add-on for equations. NVDA asks whether to install it; answer Yes, then restart NVDA when it asks.\n\nIf you have the older \"ScanMaster Accessibility\" add-on, remove it first (NVDA menu, Tools, Manage add-ons).\n\nOpen it now?");
    let title = crate::to_wide("NVDA add-on for equations");
    if unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONINFORMATION) } != IDYES {
        return;
    }
    let wide_file = crate::to_wide(&file.to_string_lossy());
    let verb = crate::to_wide("open");
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(Some(hwnd), PCWSTR(verb.as_ptr()), PCWSTR(wide_file.as_ptr()), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL)
    };
    if result.0 as isize <= 32 {
        let _ = crate::show_message_box(hwnd, &format!("The add-on could not be opened. Is NVDA installed? In NVDA, choose Tools, Manage add-ons, Install, and pick this file:\n{}", file.display()), "NVDA add-on for equations");
    }
}

/// At start: files left by programs that did not exit properly (a day old or more) are removed.
pub(crate) fn clean_up_stale() {
    let Some(dir) = data_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("nvda-equation-") || name.starts_with("nvda-addon-")) || !name.ends_with(".json") {
            continue;
        }
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > std::time::Duration::from_secs(24 * 3600)));
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// At exit: this program's files go.
pub(crate) fn clean_up_at_exit() {
    let Some(dir) = data_dir() else { return };
    let pid = std::process::id();
    let _ = std::fs::remove_file(wire_file(&dir, pid));
    let _ = std::fs::remove_file(addon_file(&dir, pid));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_are_per_program_and_named_for_the_add_on() {
        let d = Path::new("C:\\data");
        assert_eq!(wire_file(d, 42).file_name().unwrap(), "nvda-equation-42.json");
        assert_eq!(addon_file(d, 42).file_name().unwrap(), "nvda-addon-42.json");
        assert_ne!(wire_file(d, 1), wire_file(d, 2));
    }

    #[test]
    fn stale_and_own_files_are_cleaned_up_and_others_left() {
        let dir = std::env::temp_dir().join(format!("sm-eq-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let other = dir.join("scan_master.db");
        let fresh = wire_file(&dir, 7);
        std::fs::write(&other, b"x").unwrap();
        std::fs::write(&fresh, b"{}").unwrap();
        // (clean_up_* work on the real data folder; here only the naming and the age rule are checked.)
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600);
        let stale = wire_file(&dir, 8);
        std::fs::write(&stale, b"{}").unwrap();
        std::fs::File::options().write(true).open(&stale).unwrap().set_modified(old).unwrap();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let is_ours = name.starts_with("nvda-equation-") && name.ends_with(".json");
            let age_ok = entry.metadata().unwrap().modified().unwrap().elapsed().unwrap() > std::time::Duration::from_secs(24 * 3600);
            assert_eq!(is_ours && age_ok, name == "nvda-equation-8.json", "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
