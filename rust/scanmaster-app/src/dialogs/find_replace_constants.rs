//! Constants-only child module of `dialogs::find_replace`, extracted so the
//! structural-check example at `examples/find_replace_dialog_test.rs` can
//! import this file alone (via `#[path = "..."]`) without dragging in the
//! rest of `find_replace.rs`, which references `crate::richedit_bridge_clone`
//! — a function defined in the binary crate's `main.rs` that has no
//! analog in the example context.
//!
//! Anything declared here is part of the F/R dialog's public contract:
//! drift in any value silently breaks the F/R dialog (window-class
//! lookup fails, `BM_GETCHECK`/`WM_COMMAND` dispatch stops firing, or
//! `IsDialogMessageW` stops routing Escape to the close button), so the
//! values here are pinned by the structural test.

// Find & Replace dialog's own child controls — a separate top-level
// window with its own WM_COMMAND dispatch, so this ID namespace doesn't
// need to avoid the menu IDs in `main.rs`. Kept in a clearly distinct
// block (3000s) for readability.
pub(crate) const FR_ID_FIND_EDIT: i32 = 3001;
pub(crate) const FR_ID_REPLACE_EDIT: i32 = 3002;
pub(crate) const FR_ID_MATCH_CASE: i32 = 3003;
pub(crate) const FR_ID_WHOLE_WORD: i32 = 3004;
/// Real gap fixed (2026-08-17): `RichEditBridge::find_next`/`replace_all`/
/// `replace_selection_if_matches` already had a real, working `use_regex`
/// parameter (backed by the `regex` crate) - it was just never exposed in
/// the dialog UI, always passed `false`. This checkbox is the only new
/// piece; the regex engine itself was already real.
pub(crate) const FR_ID_USE_REGEX: i32 = 3008;
pub(crate) const FR_ID_FIND_NEXT_BTN: i32 = 3005;
/// Searches backwards: the match before the current selection.
pub(crate) const FR_ID_FIND_PREV_BTN: i32 = 3009;
pub(crate) const FR_ID_REPLACE_BTN: i32 = 3006;
pub(crate) const FR_ID_REPLACE_ALL_BTN: i32 = 3007;
/// Real, deliberate value: Win32's predefined `IDCANCEL` (2), NOT an
/// arbitrary ID in the 3000s block above. `IsDialogMessageW` has its own
/// built-in Escape handling that looks specifically for a control with
/// this exact ID and posts `WM_COMMAND(IDCANCEL)` to it — found via real
/// testing, not assumed: a first version used an arbitrary ID here, and
/// Escape silently did nothing because `IsDialogMessageW` intercepts and
/// "handles" Escape internally (consuming it before the window's own
/// `WM_KEYDOWN` case ever saw it) whenever there's no real `IDCANCEL`
/// control to route it to.
pub(crate) const FR_ID_CLOSE_BTN: i32 = 2;

/// Window-class name registered with `RegisterClassW`. Matched on
/// `CreateWindowExW`; drift = silent `Failed to register window class`
/// at startup.
pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterFindReplaceDialogClass";

/// Window title shown in the dialog's title bar.
pub(crate) const WINDOW_TITLE: &str = "Find and Replace";