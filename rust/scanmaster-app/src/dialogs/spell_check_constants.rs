//! Constants for the Spell Check dialog.
//!
//! Every value is `pub(crate)` so the dialog implementation can
//! refer to them directly without an extra mapping layer, and so the
//! structural test in `examples/spell_check_dialog_test.rs` can pin
//! them against accidental drift.
//!
//! `WINDOW_CLASS_NAME` and `WINDOW_TITLE` MUST stay in sync with the
//! values used by the C# Win32 side (`MainWindow.xaml.cs` registers
//! the same class name for tests that call into this dialog directly).
//!
//! ## Child control IDs (3201-3215)
//!
//! The C# `SpellCheckDialog.xaml` declares fifteen named controls;
//! we keep the same `SC_ID_*` numbering so the constant block below
//! reads top-to-bottom the same way the XAML does. The "Close" button
//! reuses the standard `IDCANCEL = 2` so the Win32 ESC key default
//! cancels-out-of-dialog behaviour works without a special case.
//!
//! `SC_ID_UNDO_BTN = 3214` is `&Undo change` (matches the C# button
//! label verbatim); `SC_ID_STATUS = 3215` is the static text below
//! the Suggestions list that displays progress messages
//! ("Spelling check complete", "Restarting check...", etc.).

/// Window class registered for the Spell Check dialog. Keep in sync
/// with the C# side and with the `LazyDialog` registration in
/// `dialogs::spell_check`.
pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSpellCheckDialogClass";

/// Dialog window title. Matches the C# `Title="Spelling"` so screen
/// readers and accessibility tools that cache window titles keep
/// working during the Rust port.
pub(crate) const WINDOW_TITLE: &str = "Spelling";

/// Child control IDs, in the order the C# XAML declares them.
pub(crate) const SC_ID_UNKNOWN_BOX: i32 = 3201;
pub(crate) const SC_ID_CHANGE_BTN: i32 = 3202;
pub(crate) const SC_ID_CONTEXT_BOX: i32 = 3203;
pub(crate) const SC_ID_SUGGESTIONS_LIST: i32 = 3204;
pub(crate) const SC_ID_LANG_COMBO: i32 = 3205;
pub(crate) const SC_ID_PRONOUNCE_BTN: i32 = 3206;
pub(crate) const SC_ID_SPELL_OUT_BTN: i32 = 3207;
pub(crate) const SC_ID_SPEAK_CONTEXT_BTN: i32 = 3208;
pub(crate) const SC_ID_IGNORE_BTN: i32 = 3209;
pub(crate) const SC_ID_IGNORE_ALL_BTN: i32 = 3210;
pub(crate) const SC_ID_CHANGE_BTN_ACTION: i32 = 3211;
pub(crate) const SC_ID_CHANGE_ALL_BTN: i32 = 3212;
pub(crate) const SC_ID_ADD_BTN: i32 = 3213;
pub(crate) const SC_ID_UNDO_BTN: i32 = 3214;
pub(crate) const SC_ID_STATUS: i32 = 3215;

/// Close button. Reuses the standard `IDCANCEL = 2` so the ESC key
/// routes to Cancel automatically. See
/// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enddialog>
/// for why this works without a special case in our `WM_COMMAND`
/// dispatch.
pub(crate) const SC_ID_CLOSE_BTN: i32 = 2;

/// Default dictionary language tag. Matches the C#
/// `SpellCheckDialog`'s default selection (`"English (United States)"`).
/// Honoured when `prefs.spell_lang` is unset, OR when no
/// `prefs.spell_lang` preference row exists at all.
pub(crate) const DEFAULT_SPELL_LANG: &str = "en";

/// Maximum number of suggestions shown in the Suggestions list. Caps
/// the work the Hunspell-backed `SpellChecker::suggest` does on each
/// miss (Hunspell can return dozens for some inputs); matches the C#
/// hard-coded `MaxHeight="8"` displayed-rows × the dialog's vertical
/// scroll allowance, so the list stays one-screen for typical input.
pub(crate) const MAX_SUGGESTIONS: usize = 32;
