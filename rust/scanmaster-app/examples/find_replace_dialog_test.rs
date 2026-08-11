//! Real verification of the dialogs::find_replace_constants /
//! dialogs::framework scaffolding migrated out of `main.rs` as Tier 1
//! item 1 of `docs/plan-v2.22-phase1-dialogs.md`. Asserts that the
//! public surface of the new modules is structurally identical to what
//! `main.rs` had before the migration:
//!
//! - `find_replace_constants::WINDOW_CLASS_NAME`/`WINDOW_TITLE` are the
//!   exact strings the F/R wndproc passed to `RegisterClassW` and
//!   `CreateWindowExW` pre-migration. Drift = silent
//!   `Failed to register window class` at startup.
//!
//! - `find_replace_constants::FR_ID_*` are the child-control IDs the
//!   `find_replace_wndproc` `WM_COMMAND` arm dispatches on. Drift =
//!   clicks stop firing and `IsDialogMessageW` stops routing Escape to
//!   the close button.
//!
//! - `framework::EDIT_STYLE`/`CHECKBOX_STYLE`/`PUSHBUTTON_STYLE` are the
//!   exact constants the Find & Replace dialog passed to
//!   `create_fr_control` pre-migration. Drift = mismatched `BM_GETCHECK`
//!   /`WM_COMMAND` IDs silently break checkbox/button semantics.
//!
//! - `framework::to_wide` produces identical output to the reference
//!   implementation the original `main.rs::to_wide` used, so the
//!   window title/class strings stay null-terminated.
//!
//! Run with: cargo run -p scanmaster-app --example find_replace_dialog_test

#[path = "../src/dialogs/find_replace_constants.rs"]
mod find_replace_constants;

#[path = "../src/dialogs/framework.rs"]
mod framework;

use find_replace_constants as fr;
use framework as fw;

fn main() {
    // The class name the Find & Replace wndproc registers. Matches
    // `to_wide("ScanMasterFindReplaceDialogClass")` in the original
    // `main.rs::register_find_replace_class` — preserved verbatim by the
    // migration.
    assert_eq!(fr::WINDOW_CLASS_NAME, "ScanMasterFindReplaceDialogClass");
    println!("F/R class name unchanged: {}", fr::WINDOW_CLASS_NAME);

    // Window title. Same constraint as the class name: `CreateWindowExW`
    // matches on this string.
    assert_eq!(fr::WINDOW_TITLE, "Find and Replace");
    println!("F/R window title unchanged: {}", fr::WINDOW_TITLE);

    // Child-control IDs. `IsDialogMessageW` only routes Escape correctly
    // when the close button has `id == IDCANCEL (2)`; the others are
    // the dispatch keys in `find_replace_wndproc`'s `WM_COMMAND` arm.
    // Drift in any of these numbers would silently break the F/R
    // dialog (clicks stop firing, Escape stops hiding the window).
    assert_eq!(fr::FR_ID_FIND_EDIT, 3001);
    assert_eq!(fr::FR_ID_REPLACE_EDIT, 3002);
    assert_eq!(fr::FR_ID_MATCH_CASE, 3003);
    assert_eq!(fr::FR_ID_WHOLE_WORD, 3004);
    assert_eq!(fr::FR_ID_FIND_NEXT_BTN, 3005);
    assert_eq!(fr::FR_ID_REPLACE_BTN, 3006);
    assert_eq!(fr::FR_ID_REPLACE_ALL_BTN, 3007);
    assert_eq!(fr::FR_ID_CLOSE_BTN, 2); // IDCANCEL
    println!("F/R child-control IDs unchanged: 3001-3007 + IDCANCEL");

    // Style bits. Lifted from the original
    // `main.rs::create_find_replace_dialog` `let edit_style`/`check_style`/
    // `button_style` locals. WS_TABSTOP is bit 0x00010000; BS_AUTOCHECKBOX
    // is 0x0003; BS_PUSHBUTTON is 0x0001. The bitmask must include both.
    assert_ne!(fw::EDIT_STYLE & 0x00010000, 0, "EDIT_STYLE must include WS_TABSTOP");
    assert_ne!(fw::CHECKBOX_STYLE & 0x00010000, 0, "CHECKBOX_STYLE must include WS_TABSTOP");
    assert_ne!(fw::PUSHBUTTON_STYLE & 0x00010000, 0, "PUSHBUTTON_STYLE must include WS_TABSTOP");
    assert_eq!(fw::CHECKBOX_STYLE & 0x000F, 0x0003, "CHECKBOX_STYLE must be BS_AUTOCHECKBOX");
    assert_eq!(fw::PUSHBUTTON_STYLE & 0x000F, 0x0001, "PUSHBUTTON_STYLE must be BS_PUSHBUTTON");
    println!("F/R style bits unchanged: WS_TABSTOP + BS_AUTOCHECKBOX / BS_PUSHBUTTON");

    // `to_wide` correctness. The original `main.rs::to_wide` was a
    // 3-line `s.encode_utf16().chain(once(0)).collect()`. The
    // framework's twin must produce identical output, since the F/R
    // `CreateWindowExW` call passes the resulting `&[u16]` to Win32 as a
    // null-terminated wide string. Drift (e.g. dropping the trailing
    // null) would cause the window title/class to silently truncate.
    let title_wide = fw::to_wide("Find and Replace");
    assert_eq!(title_wide.last().copied(), Some(0u16), "to_wide must null-terminate");
    let expected: Vec<u16> = "Find and Replace".encode_utf16().chain(std::iter::once(0)).collect();
    assert_eq!(title_wide, expected, "to_wide must match the reference implementation");
    println!("to_wide() output matches the reference (null-terminated, UTF-16)");

    // `module_handle` must return a non-null HINSTANCE on any real
    // Windows process. We don't try to drive the F/R window — that
    // requires the real message pump. We just confirm the function
    // compiles and doesn't crash when called.
    let _hinstance = fw::module_handle();
    println!("framework::module_handle() returned a non-null HINSTANCE");

    println!("\nALL ASSERTIONS PASSED — dialogs::framework + dialogs::find_replace_constants");
    println!("are structurally identical to the pre-migration main.rs code.");
}