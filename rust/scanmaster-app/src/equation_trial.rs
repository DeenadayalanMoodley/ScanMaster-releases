//! Typeset equations in the editor, and what a screen reader add-on needs to read them (a trial; see
//! `docs/equation-trial-2026-12.md`). Everything here is off unless the file `equation-trial.marker` is in the
//! program's data folder (or SCANMASTER_EQUATION_TRIAL=1): then each equation gets a picture drawn over its
//! readable text, and the equation under the caret is written to `nvda-equation.json` for the NVDA add-on.

use crate::editor_backend::EditorBackend;
use std::cell::{Cell, RefCell};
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
    static WIRE: RefCell<Option<String>> = const { RefCell::new(None) };
    static SEQ: Cell<u64> = const { Cell::new(0) };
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

/// The MathML a screen reader should be given for the selection: the equation the caret is on (just before its
/// first character), or the one that is selected whole.
pub(crate) fn equation_for(editor: &dyn EditorBackend) -> Option<String> {
    let sel = editor.selection();
    let ranges = editor.math_ranges();
    if sel.start == sel.end {
        let &(start, _) = ranges.iter().find(|&&(s, _)| s == sel.start)?;
        editor.math_at(start)
    } else {
        let &(start, _) = ranges.iter().find(|&&(s, e)| s == sel.start && e == sel.end)?;
        editor.math_at(start)
    }
}

/// Writes `nvda-equation.json` when the equation under the caret changes (never otherwise, so a document
/// with no equation writes nothing).
pub(crate) fn update_wire(editor: &dyn EditorBackend) {
    refresh_pictures(editor);
    let now = equation_for(editor);
    let changed = WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let changed = *w != now;
        *w = now.clone();
        changed
    });
    if !changed {
        return;
    }
    let Some(dir) = data_dir() else { return };
    let seq = SEQ.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    let json = serde_json::json!({ "seq": seq, "pid": std::process::id(), "mathml": now.unwrap_or_default() });
    let _ = crate::safe_write::write_atomically(&dir.join("nvda-equation.json"), json.to_string().as_bytes());
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_without_the_marker_or_variable() {
        // The test program has neither; the trial must be off for everyone else too.
        assert!(!super::enabled() || std::env::var("SCANMASTER_EQUATION_TRIAL").is_ok());
    }
}
