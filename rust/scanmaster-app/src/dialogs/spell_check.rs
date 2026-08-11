//! Spell Check dialog.
//!
//! See `docs/plan-v2.22-phase1-dialogs.md` Tier 1 item 2 for the
//! high-level plan. The dialog UI is hand-laid (one `CreateWindowExW`
//! per control), matching the pattern established by
//! `dialogs::find_replace` and described in `framework.rs`.
//!
//! This file is the *scaffold* for the Spell Check dialog. The full
//! feature set (FindNext, Change/ChangeAll, Undo, Suggestions, Language
//! combo, Pronounce/SpellOut/SpeakContext, Add to Dictionary) lands in
//! follow-up commits — each commit adds one behaviour and verifies
//! the build stays clean, so the diff stays reviewable.
//!
//! For now, this scaffold only:
//!   - declares the dialog's HWND slot
//!   - exposes the `show_spell_check_dialog` and
//!     `route_spell_check_is_dialog_message` entry points main.rs needs
//!
//! The constants the dialog references live in
//! `super::spell_check_constants` and are pinned by the structural
//! test in `examples/spell_check_dialog_test.rs`.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::MSG;

/// Owning HWND for the dialog. Set on every `show_spell_check_dialog`
/// call (cheap: it's just a `RefCell` write) so the lazy-create path
/// can read it. Same pattern as the F/R dialog's `OWNER_HWND`.
thread_local! {
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> =
        const { std::cell::RefCell::new(None) };

    /// The dialog's own top-level HWND. Set to `Some(_)` once the
    /// first `show_spell_check_dialog` call has created the window.
    /// `Option<HWND>` (rather than a dedicated `LazyDialog`) so the
    /// scaffold stays small while we add controls incrementally; once
    /// all children land, swap for `framework::LazyDialog` to gain
    /// the same one-shot create-then-hide behaviour the F/R dialog
    /// already uses.
    static DIALOG: std::cell::RefCell<Option<HWND>> =
        const { std::cell::RefCell::new(None) };
}

/// Open the Spell Check dialog, creating it if this is the first
/// show. Called from `main.rs` when the user invokes
/// `Tools > Spelling...` (F7) or clicks the menu item.
///
/// In the scaffold, this just records the owner HWND. Full child
/// control creation + window creation lands in follow-up commits; the
/// message-pump routing installed in `route_spell_check_is_dialog_message`
/// is already safe to call even while the dialog window itself isn't
/// built yet (it returns `false` until the HWND exists).
pub(crate) fn show_spell_check_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    // TODO(spell-check-scaffold): create the window + all child
    // controls here, then store the HWND in DIALOG and ShowWindow it.
    // Planned for the next commit on this branch.
    let _ = hwnd_owner;
    let _ = DIALOG.with(|cell| cell.borrow().is_some());
}

/// Called from the main message pump loop for every non-`WM_QUIT`
/// message. Returns `true` when `IsDialogMessageW` consumed the
/// message (so the pump should NOT also route it through
/// `TranslateAcceleratorW` / `TranslateMessage` / `DispatchMessageW`).
///
/// Safe to call unconditionally — `IsDialogMessageW` checks
/// internally whether the target window has focus, and only consumes
/// dialog-navigation keys (Tab, Shift+Tab, Enter, Escape), never
/// ordinary typing.
pub(crate) fn route_spell_check_is_dialog_message(msg: &MSG) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsDialogMessageW;
    DIALOG.with(|cell| {
        cell.borrow()
            .map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() })
            .unwrap_or(false)
    })
}
