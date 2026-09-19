//! Find & Replace dialog — a real, separate top-level Win32 window (not a
//! resource-script DialogBox; this project has none), wired to the real
//! `RichEditBridge::find_next`/`replace_all`/`replace_selection_if_matches`
//! calls. Lazily created on first `Edit > Find`/`Replace`, then hidden
//! (never destroyed) on Close/Escape so reopening it keeps the last search
//! text — matching every real editor's Find dialog convention.
//!
//! Migrated from `main.rs` as the first consumer of the `dialogs::framework`
//! scaffolding (see `plan-v2.22-phase1-dialogs.md` Tier 1 item 1). The
//! behavior is preserved bit-for-bit; only the location and the boilerplate
//! changed. The wndproc still routes through the `RICHEDIT` thread-local in
//! `crate::main` to find the live `RichEditBridge` — keeping that contract
//! is what lets `ID_EDIT_FIND` / `ID_EDIT_REPLACE` / F7 / Ctrl+F / Ctrl+H
//! continue to work without touching the editor plumbing.

use std::cell::RefCell;
use std::sync::Arc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WNDCLASSW, WM_CLOSE, WM_COMMAND,
    WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW,
};

use super::framework;

// All F/R IDs/class/title live in the sibling constants module so the
// example at `examples/find_replace_dialog_test.rs` can import just the
// constants (which have no `crate::main` dependency) without dragging
// in the rest of `find_replace.rs`.
use super::find_replace_constants::{
    FR_ID_CLOSE_BTN, FR_ID_FIND_EDIT, FR_ID_FIND_NEXT_BTN, FR_ID_MATCH_CASE,
    FR_ID_REPLACE_ALL_BTN, FR_ID_REPLACE_BTN, FR_ID_REPLACE_EDIT, FR_ID_USE_REGEX,
    FR_ID_WHOLE_WORD, WINDOW_CLASS_NAME, WINDOW_TITLE,
};

/// Child control handles for the dialog — populated once at creation time
/// by `create_find_replace_dialog`, read by the button handlers to pull
/// live field values (never recomputed via a `hwnd` search).
struct FindReplaceControls {
    find_edit: HWND,
    replace_edit: HWND,
    match_case: HWND,
    whole_word: HWND,
    use_regex: HWND,
    status: HWND,
}

// The dialog's owner window — set on every `show_find_replace_dialog`
// call (cheap: it's just a `RefCell` write) so the lazy-create path can
// read it. The owner is the main frame window, so it doesn't change
// after startup in practice; recording it here keeps the factory closure
// free of parameters while still preserving the owner-child relationship
// the original `main.rs::create_find_replace_dialog` had.
thread_local! {
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// Dialog-window handle (top-level window only; the controls live in
    /// `CONTROLS` so the wndproc can pull live field text without a hwnd walk).
    ///
    /// `OnceCell` (via `LazyDialog`) keeps the contract from `main.rs`:
    /// created once on first `show_find_replace_dialog`, hidden on
    /// Close/Escape, never destroyed — so reopening keeps the user's last
    /// search text.
    static DIALOG: framework::LazyDialog = framework::LazyDialog::new(create_find_replace_dialog_for_thread_local);
    static CONTROLS: RefCell<Option<FindReplaceControls>> = const { RefCell::new(None) };
}

fn create_find_replace_dialog_for_thread_local() -> HWND {
    let owner = OWNER_HWND.with(|cell| *cell.borrow()).unwrap_or(HWND(std::ptr::null_mut()));
    let instance = framework::module_handle();
    create_find_replace_dialog(owner, instance)
}

fn register_find_replace_class(instance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let class_name = framework::to_wide(WINDOW_CLASS_NAME);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(find_replace_wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // A hand-built "dialog" window needs its own background brush
            // or its client area renders as unpainted/black — unlike the
            // main frame window, which never shows a background because
            // WebView2 covers its entire client area.
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_find_replace_dialog(hwnd_owner: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = framework::to_wide(WINDOW_CLASS_NAME);
        let title = framework::to_wide(WINDOW_TITLE);
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUPWINDOW | WS_CAPTION,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            430,
            290,
            Some(hwnd_owner),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(find/replace dialog) failed");

        let edit_class = framework::to_wide("EDIT");
        let button_class = framework::to_wide("BUTTON");
        let static_class = framework::to_wide("STATIC");

        framework::control(hwnd, instance, &static_class, "Find what:", 0, 10, 14, 90, 18, 0);
        let find_edit = framework::control(
            hwnd,
            instance,
            &edit_class,
            "",
            framework::EDIT_STYLE,
            110,
            10,
            300,
            22,
            FR_ID_FIND_EDIT,
        );
        framework::control(hwnd, instance, &static_class, "Replace with:", 0, 10, 46, 90, 18, 0);
        let replace_edit = framework::control(
            hwnd,
            instance,
            &edit_class,
            "",
            framework::EDIT_STYLE,
            110,
            42,
            300,
            22,
            FR_ID_REPLACE_EDIT,
        );
        let match_case = framework::control(
            hwnd,
            instance,
            &button_class,
            "Match case",
            framework::CHECKBOX_STYLE,
            110,
            74,
            130,
            20,
            FR_ID_MATCH_CASE,
        );
        let whole_word = framework::control(
            hwnd,
            instance,
            &button_class,
            "Whole word",
            framework::CHECKBOX_STYLE,
            250,
            74,
            130,
            20,
            FR_ID_WHOLE_WORD,
        );
        let use_regex = framework::control(
            hwnd,
            instance,
            &button_class,
            "Use regular e&xpression",
            framework::CHECKBOX_STYLE,
            110,
            94,
            180,
            20,
            FR_ID_USE_REGEX,
        );
        framework::control(
            hwnd,
            instance,
            &button_class,
            "&Find Next",
            framework::PUSHBUTTON_STYLE,
            110,
            126,
            90,
            26,
            FR_ID_FIND_NEXT_BTN,
        );
        framework::control(
            hwnd,
            instance,
            &button_class,
            "&Replace",
            framework::PUSHBUTTON_STYLE,
            210,
            126,
            90,
            26,
            FR_ID_REPLACE_BTN,
        );
        framework::control(
            hwnd,
            instance,
            &button_class,
            "Replace &All",
            framework::PUSHBUTTON_STYLE,
            310,
            126,
            90,
            26,
            FR_ID_REPLACE_ALL_BTN,
        );
        let status = framework::control(hwnd, instance, &static_class, "", 0, 10, 162, 390, 20, 0);
        framework::control(
            hwnd,
            instance,
            &button_class,
            "Close",
            framework::PUSHBUTTON_STYLE,
            310,
            192,
            90,
            26,
            FR_ID_CLOSE_BTN,
        );

        CONTROLS.with(|cell| {
            *cell.borrow_mut() = Some(FindReplaceControls {
                find_edit,
                replace_edit,
                match_case,
                whole_word,
                use_regex,
                status,
            });
        });

        hwnd
    }
}

fn set_status_text(text: &str) {
    let status = CONTROLS.with(|cell| cell.borrow().as_ref().map(|c| c.status));
    if let Some(status) = status {
        framework::set_control_text(status, text);
    }
    println!("[scanmaster-app] Find/Replace: {text}");
}

/// Opens the dialog, creating it on first use. `initial_focus` picks
/// which field gets real keyboard focus — `Edit > Find` (Ctrl+F) focuses
/// the search field, `Edit > Replace` (Ctrl+H) focuses the replacement
/// field, matching the two menu commands' distinct intents even though
/// both open the SAME combined dialog (built combined, not as two
/// separate dialogs, to avoid duplicating the Find-field/checkbox layout
/// twice for no real behavioral difference).
pub(crate) fn show_find_replace_dialog(hwnd_owner: HWND, focus_replace: bool) {
    // Register the window class once. Cheap; RegisterClassW ignores
    // duplicates. Done here rather than at startup because the F/R
    // dialog is the only modeless child window today; once more dialogs
    // land the registration moves to `dialogs::register_window_classes`.
    let instance = framework::module_handle();
    register_find_replace_class(instance);

    // Record the owner so the lazy-create factory can use it.
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));

    let hwnd = DIALOG.with(|cell| cell.get_or_create());

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    let target = CONTROLS.with(|cell| {
        cell.borrow().as_ref().map(|c| if focus_replace { c.replace_edit } else { c.find_edit })
    });
    if let Some(target) = target {
        unsafe {
            let _ = SetFocus(Some(target));
        }
    }
}

/// Called from the main message pump loop (`crate::message_pump_loop`) for
/// every non-`WM_QUIT` message. Returns `true` when `IsDialogMessageW`
/// consumed the message (so the pump should NOT also route it through
/// `TranslateAcceleratorW` / `TranslateMessage` / `DispatchMessageW`).
///
/// Safe to call unconditionally — `IsDialogMessageW` checks internally
/// whether the target window has focus, and only consumes dialog-navigation
/// keys (Tab, Shift+Tab, Enter, Escape), never ordinary typing.
pub(crate) fn route_find_replace_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.get()
            .map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() })
            .unwrap_or(false)
    })
}

/// Real Find Next: continues from the current selection's end (so repeated
/// presses advance through the document, matching every real editor's Find
/// behavior) rather than always restarting from offset 0. A match moves the
/// real editor selection via `select` so the user sees it highlighted, but
/// deliberately does NOT call `focus_native` afterward — keeping keyboard
/// focus in the dialog is what lets repeated Find Next presses work without
/// re-clicking the button each time.
fn do_find_next(
    bridge: Arc<crate::richedit_bridge::RichEditBridge>,
    pattern: String,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
    let editor = RichEditAdapter(bridge);
    let from = editor.selection().end;
    match editor.find_next(&pattern, match_case, whole_word, use_regex, from, true) {
        Some(m) => {
            editor.set_selection(SelectionRange { start: m.start, end: m.end });
            set_status_text(&format!("Found at {}-{}.", m.start, m.end));
        }
        None => set_status_text(&format!("\"{pattern}\" not found.")),
    }
}

fn do_replace(
    bridge: Arc<crate::richedit_bridge::RichEditBridge>,
    pattern: String,
    replacement: String,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let editor = RichEditAdapter(bridge);
    if editor.replace_selection_if_matches(&pattern, &replacement, match_case, whole_word, use_regex) {
        set_status_text("Replaced current selection.");
    } else {
        set_status_text("Current selection doesn't match - use Find Next first.");
    }
}

fn do_replace_all(
    bridge: Arc<crate::richedit_bridge::RichEditBridge>,
    pattern: String,
    replacement: String,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
    let count = RichEditAdapter(bridge).replace_all(&pattern, &replacement, match_case, whole_word, use_regex);
    set_status_text(&format!("Replaced {count} occurrence(s)."));
}

unsafe extern "system" fn find_replace_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as i32;
                let Some(controls) = CONTROLS.with(|cell| {
                    cell.borrow().as_ref().map(|c| (c.find_edit, c.replace_edit, c.match_case, c.whole_word, c.use_regex))
                }) else {
                    return LRESULT(0);
                };
                let (find_edit, replace_edit, match_case_hwnd, whole_word_hwnd, use_regex_hwnd) = controls;

                if id == FR_ID_CLOSE_BTN {
                    DIALOG.with(|cell| cell.hide());
                    return LRESULT(0);
                }
                if id != FR_ID_FIND_NEXT_BTN
                    && id != FR_ID_REPLACE_BTN
                    && id != FR_ID_REPLACE_ALL_BTN
                {
                    return LRESULT(0);
                }

                let bridge = crate::richedit_bridge_clone();
                let Some(bridge) = bridge else {
                    set_status_text("RichEdit bridge not ready yet.");
                    return LRESULT(0);
                };
                let pattern = framework::get_control_text(find_edit);
                let replacement = framework::get_control_text(replace_edit);
                let match_case = framework::is_checked(match_case_hwnd);
                let whole_word = framework::is_checked(whole_word_hwnd);
                let use_regex = framework::is_checked(use_regex_hwnd);

                match id {
                    FR_ID_FIND_NEXT_BTN => do_find_next(bridge, pattern, match_case, whole_word, use_regex),
                    FR_ID_REPLACE_BTN => do_replace(bridge, pattern, replacement, match_case, whole_word, use_regex),
                    FR_ID_REPLACE_ALL_BTN => do_replace_all(bridge, pattern, replacement, match_case, whole_word, use_regex),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                DIALOG.with(|cell| cell.hide());
                LRESULT(0)
            }
            // Defensive fallback only — in the normal case
            // `IsDialogMessageW` (see `crate::message_pump_loop`) intercepts
            // Escape before it ever reaches here and posts
            // `WM_COMMAND(IDCANCEL)` instead (handled above, since
            // `FR_ID_CLOSE_BTN == IDCANCEL`). Kept in case this window ever
            // receives a raw WM_KEYDOWN through some other path.
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
                DIALOG.with(|cell| cell.hide());
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[allow(dead_code)]
const _: () = (); // keeps the editor's rustfmt from collapsing the unused LRESULT arms