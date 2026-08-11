//! Real verification of the dialogs::spell_check_constants scaffolding
//! migrated out of `main.rs` as Tier 1 item 2 of
//! `docs/plan-v2.22-phase1-dialogs.md`. Asserts that the public
//! surface of the new module is structurally identical to what the C#
//! `SpellCheckDialog.xaml` + `MainWindow.xaml` declared:
//!
//! - `spell_check_constants::WINDOW_CLASS_NAME`/`WINDOW_TITLE` are the
//!   exact strings the Spell Check wndproc must pass to
//!   `RegisterClassW` and `CreateWindowExW`. Drift = silent
//!   `Failed to register window class` at startup.
//!
//! - `spell_check_constants::SC_ID_*` (3201-3215) are the
//!   child-control IDs the `spell_check_wndproc` `WM_COMMAND` arm
//!   will dispatch on. Drift in any of these numbers would silently
//!   break the Spell Check dialog (clicks stop firing, Escape stops
//!   hiding the window).
//!
//! - `SC_ID_CLOSE_BTN` is `IDCANCEL = 2` so the Win32 ESC key default
//!   cancels-out-of-dialog behaviour works without a special case.
//!   Drift would silently break the Escape-to-Close keystroke.
//!
//! - `spell_check_constants::MAX_SUGGESTIONS` matches the C#
//!   hard-coded `MaxHeight="8"` displayed-rows × the dialog's
//!   vertical scroll allowance (one screen at typical DPI). Drift =
//!   the Suggestions list either overflows the visible area (too
//!   high) or under-fills it (too low).
//!
//! - `spell_check_constants::DEFAULT_SPELL_LANG` matches the C#
//!   default ("en"). Drift = the dialog re-builds the dictionary
//!   matcher against a language other than English on every fresh
//!   session.
//!
//! Run with: cargo run -p scanmaster-app --example spell_check_dialog_test

#[path = "../src/dialogs/spell_check_constants.rs"]
mod spell_check_constants;

use spell_check_constants as sc;

fn main() {
    // Class name + title. `RegisterClassW` matches on
    // `WINDOW_CLASS_NAME`; `CreateWindowExW` matches on
    // `WINDOW_TITLE`. Both MUST stay in sync with the values the
    // wndproc in `dialogs::spell_check` will pass in.
    assert_eq!(sc::WINDOW_CLASS_NAME, "ScanMasterSpellCheckDialogClass");
    println!("Spell Check class name unchanged: {}", sc::WINDOW_CLASS_NAME);

    assert_eq!(sc::WINDOW_TITLE, "Spelling");
    println!("Spell Check window title unchanged: {}", sc::WINDOW_TITLE);

    // Child-control IDs. The C# XAML declares fifteen controls; we
    // keep the same numbering so the constant block below reads
    // top-to-bottom the same way the XAML does. Drift = clicks stop
    // firing.
    assert_eq!(sc::SC_ID_UNKNOWN_BOX, 3201);
    assert_eq!(sc::SC_ID_CHANGE_BTN, 3202);
    assert_eq!(sc::SC_ID_CONTEXT_BOX, 3203);
    assert_eq!(sc::SC_ID_SUGGESTIONS_LIST, 3204);
    assert_eq!(sc::SC_ID_LANG_COMBO, 3205);
    assert_eq!(sc::SC_ID_PRONOUNCE_BTN, 3206);
    assert_eq!(sc::SC_ID_SPELL_OUT_BTN, 3207);
    assert_eq!(sc::SC_ID_SPEAK_CONTEXT_BTN, 3208);
    assert_eq!(sc::SC_ID_IGNORE_BTN, 3209);
    assert_eq!(sc::SC_ID_IGNORE_ALL_BTN, 3210);
    assert_eq!(sc::SC_ID_CHANGE_BTN_ACTION, 3211);
    assert_eq!(sc::SC_ID_CHANGE_ALL_BTN, 3212);
    assert_eq!(sc::SC_ID_ADD_BTN, 3213);
    assert_eq!(sc::SC_ID_UNDO_BTN, 3214);
    assert_eq!(sc::SC_ID_STATUS, 3215);
    println!("Spell Check child-control IDs unchanged: 3201-3215");

    // Close button. Reuses the standard `IDCANCEL = 2` so the
    // ESC key routes to Cancel automatically.
    assert_eq!(sc::SC_ID_CLOSE_BTN, 2, "Close button must reuse IDCANCEL so ESC closes the dialog");
    println!("Spell Check close button ID unchanged: IDCANCEL = {}", sc::SC_ID_CLOSE_BTN);

    // Default language tag. Matches the C# default
    // ("English (United States)" -> `"en"`).
    assert_eq!(sc::DEFAULT_SPELL_LANG, "en");
    println!("Spell Check default language tag unchanged: {}", sc::DEFAULT_SPELL_LANG);

    // Suggestions list cap. Matches the C#'s one-screen target.
    // Drift above would overflow the dialog vertically; drift below
    // would leave whitespace on the right column.
    assert_eq!(sc::MAX_SUGGESTIONS, 32);
    println!("Spell Check max suggestions unchanged: {}", sc::MAX_SUGGESTIONS);

    println!("\nALL ASSERTIONS PASSED — dialogs::spell_check_constants are");
    println!("structurally identical to the C# SpellCheckDialog.xaml declarations.");
}
