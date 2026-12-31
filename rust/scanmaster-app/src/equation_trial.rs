//! Typeset equations in the editor, and what a screen reader add-on needs to read them (a trial; see
//! `docs/equation-trial-2026-12.md`). Everything here is off unless the file `equation-trial.marker` is in the
//! program's data folder (or SCANMASTER_EQUATION_TRIAL=1): then each equation gets a picture drawn over its
//! readable text, and the editor writes `nvda-equation.json` (what the caret does in an equation) for the NVDA add-on.

use crate::editor_backend::EditorBackend;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;

fn data_dir() -> Option<PathBuf> {
    crate::app_paths::AppPaths::resolve().ok().map(|p| p.user_data_directory)
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("SCANMASTER_EQUATION_TRIAL").is_ok_and(|v| v == "1") || data_dir().is_some_and(|d| d.join("equation-trial.marker").exists()))
}

thread_local! {
    static DRAWN: RefCell<HashSet<(usize, String)>> = RefCell::new(HashSet::new());
    static WIRED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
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

/// Gives the editor a picture of every equation it holds that it has none of yet, and (once) the file it writes for
/// the NVDA add-on whenever the caret is in or has just left an equation. Called on every caret move; does nothing
/// for a document with no equation.
pub(crate) fn update_wire(editor: &dyn EditorBackend) {
    refresh_pictures(editor);
    let key = editor.hwnd() as usize;
    if WIRED.with(|w| w.borrow_mut().insert(key)) {
        if let Some(dir) = data_dir() {
            editor.set_equation_wire(&dir.join("nvda-equation.json").to_string_lossy());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_without_the_marker_or_variable() {
        // The test program has neither; the trial must be off for everyone else too.
        assert!(!super::enabled() || std::env::var("SCANMASTER_EQUATION_TRIAL").is_ok());
    }
}
