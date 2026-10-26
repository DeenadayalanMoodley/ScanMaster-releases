//! AI Assistant dialog (Tier 2 item 15 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Wraps `ai_providers`. Mirrors `AiAssistantDialog.xaml.cs`.
//!
//! Behaviour parity with the C# original:
//! - **Provider info.** Reads `prefs.ai_provider` / `prefs.ai_model` from
//!   `preferences_db` and displays the active provider + model.
//! - **Send.** Builds an `AiCompletionRequest` with a system prompt and
//!   the user's prompt box text, dispatches via `ai_providers::get(key)`,
//!   and displays the response. The C# version is async; this Rust port
//!   is synchronous (blocking the UI thread) — acceptable for a spike,
//!   flagged for production (a background thread + `PostMessageW` to
//!   deliver the result would be the real fix).
//! - **Quick Action buttons.** The C# version has Summarise/Simplify/
//!   Formalise/Fix Grammar/Expand/Translate buttons that prepend their
//!   instruction above the prompt. This port adds the same buttons.
//! - **Insert at Cursor.** Inserts the response text at the caret via
//!   `richedit_bridge::insert_text_at_caret`.
//! - **Ctrl+Enter** sends; **Esc** closes (matching the C# version).

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAiAssistantDialogClass";
pub(crate) const WINDOW_TITLE: &str = "AI Assistant";

pub(crate) const AI_ID_PROVIDER_INFO: i32 = 4000;
pub(crate) const AI_ID_PROMPT_BOX: i32 = 4001;
pub(crate) const AI_ID_SEND_BTN: i32 = 4002;
pub(crate) const AI_ID_RESPONSE_BOX: i32 = 4003;
pub(crate) const AI_ID_STATUS: i32 = 4004;
pub(crate) const AI_ID_INSERT_BTN: i32 = 4005;
pub(crate) const AI_ID_CLEAR_BTN: i32 = 4006;
pub(crate) const AI_ID_SUMMARISE_BTN: i32 = 4007;
pub(crate) const AI_ID_SIMPLIFY_BTN: i32 = 4008;
pub(crate) const AI_ID_FORMALISE_BTN: i32 = 4009;
pub(crate) const AI_ID_FIX_GRAMMAR_BTN: i32 = 4010;
pub(crate) const AI_ID_EXPAND_BTN: i32 = 4011;
pub(crate) const AI_ID_EXPLAIN_BTN: i32 = 4012;
pub(crate) const AI_ID_CLOSE_BTN: i32 = 2;

/// Posted to the dialog when a request finishes (result in `AI_RESULT`).
const AI_WM_DONE: u32 = 0x8090;

/// The finished request: (provider name, reply or error).
static AI_RESULT: std::sync::Mutex<Option<(String, Result<String, String>)>> = std::sync::Mutex::new(None);
static AI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_ai_assistant_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Real staleness bug fixed here: `ensure_dialog` only creates the
    // window (and calls `update_provider_info` as part of that) the FIRST
    // time this dialog is shown - every later `show_ai_assistant_dialog`
    // call just re-`ShowWindow`s the same already-built window, so
    // changing the provider/model in Preferences and reopening AI
    // Assistant without restarting the app kept showing the provider info
    // label from whenever the dialog was first opened, not the current
    // setting.
    update_provider_info(hwnd);
    framework::place_dialog(hwnd);
    fit_to_screen(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    // Real gap closed here (user-reported: "it should be the prompt
    // field first" - matching C#'s own explicit `PromptBox.Focus()` on
    // load, `AiAssistantDialog.xaml.cs`): `focus_first_control` would
    // land on whichever control happens to be first in Z/tab order (the
    // Summarise quick-action button), not the prompt box specifically.
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(prompt) = GetDlgItem(Some(hwnd), AI_ID_PROMPT_BOX) {
            let _ = SetFocus(Some(prompt));
        } else {
            framework::focus_first_control(hwnd);
        }
    }
}

/// Makes sure every control is on the screen: when the window is taller than the screen's work area
/// (a small or very scaled screen), the response box and then the prompt box give up height, and
/// the controls under them move up, so the buttons at the bottom (Insert at Cursor, Close) are never
/// cut off.
fn fit_to_screen(hwnd: HWND) {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MapWindowPoints, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetDlgItem, GetWindow, GetWindowRect, SetWindowPos, GW_CHILD, GW_HWNDNEXT, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    };
    unsafe {
        let mut window = RECT::default();
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(hwnd, &mut window).is_err() || !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            return;
        }
        let mut excess = (window.bottom - window.top) - (info.rcWork.bottom - info.rcWork.top);
        if excess <= 0 {
            return;
        }
        let client_rect = |c: HWND| {
            let mut r = RECT::default();
            let _ = GetWindowRect(c, &mut r);
            let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
            MapWindowPoints(None, Some(hwnd), &mut pts);
            RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y }
        };
        let mut shrunk_total = 0;
        for (id, least) in [(AI_ID_RESPONSE_BOX, 60), (AI_ID_PROMPT_BOX, 50)] {
            if excess <= 0 {
                break;
            }
            let Ok(boxc) = GetDlgItem(Some(hwnd), id) else { continue };
            let r = client_rect(boxc);
            let by = excess.min(((r.bottom - r.top) - framework::dpi_scale(hwnd, least)).max(0));
            if by == 0 {
                continue;
            }
            let _ = SetWindowPos(boxc, None, 0, 0, r.right - r.left, (r.bottom - r.top) - by, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            // Everything that was below the box moves up with its bottom edge.
            let mut child = GetWindow(hwnd, GW_CHILD).ok();
            while let Some(c) = child {
                let cr = client_rect(c);
                if c != boxc && cr.top >= r.bottom {
                    let _ = SetWindowPos(c, None, cr.left, cr.top - by, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                child = GetWindow(c, GW_HWNDNEXT).ok();
            }
            excess -= by;
            shrunk_total += by;
        }
        if shrunk_total > 0 {
            let _ = SetWindowPos(hwnd, None, 0, 0, window.right - window.left, (window.bottom - window.top) - shrunk_total, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

pub(crate) fn route_ai_assistant_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_ai_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 540, 560,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(ai assistant) failed")
        };
        create_ai_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_ai_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(ai_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_ai_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Provider info
    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 516, 18, AI_ID_PROVIDER_INFO);

    // Quick action buttons
    framework::control(hwnd, instance, &button_class, "Su&mmarise", framework::PUSHBUTTON_STYLE, 12, 34, 80, 22, AI_ID_SUMMARISE_BTN);
    framework::control(hwnd, instance, &button_class, "Simplif&y", framework::PUSHBUTTON_STYLE, 98, 34, 80, 22, AI_ID_SIMPLIFY_BTN);
    framework::control(hwnd, instance, &button_class, "&Formalise", framework::PUSHBUTTON_STYLE, 184, 34, 80, 22, AI_ID_FORMALISE_BTN);
    framework::control(hwnd, instance, &button_class, "Fix &Grammar", framework::PUSHBUTTON_STYLE, 270, 34, 90, 22, AI_ID_FIX_GRAMMAR_BTN);
    framework::control(hwnd, instance, &button_class, "&Expand", framework::PUSHBUTTON_STYLE, 366, 34, 70, 22, AI_ID_EXPAND_BTN);
    framework::control(hwnd, instance, &button_class, "E&xplain", framework::PUSHBUTTON_STYLE, 442, 34, 70, 22, AI_ID_EXPLAIN_BTN);

    // Prompt - real gap closed here (user-reported: "when you tab to the
    // prompt field, the tab key is trapped and you cannot get out that
    // editbox. Also, the taborder is wrong... Follow the C# AI assistant
    // dialog"). Two real, separate bugs:
    //
    // 1. Tab-trap: a multiline EDIT control's default WM_GETDLGCODE
    //    answer includes DLGC_WANTTAB (it wants literal Tab characters
    //    for indenting), so IsDialogMessageW never got a chance to move
    //    focus off it - Tab just typed a tab character into the prompt,
    //    forever. `framework::control`'s own doc comment already
    //    documents this exact mechanism and already fixes it for
    //    read-only multiline boxes automatically, but deliberately
    //    leaves EDITABLE ones alone since text entry may legitimately
    //    want Tab - not true for THIS box specifically: C#'s own
    //    `PromptBox` sets `AcceptsTab="False"` explicitly
    //    (`AiAssistantDialog.xaml`), so this Rust port needs the same
    //    per-control override, not the general default.
    // 2. Tab order: C#'s XAML declares Send/Clear (inside the same
    //    DockPanel as the Prompt label) BEFORE the PromptBox itself, so
    //    Win32's Z-order-follows-creation-order tab sequence needs Send/
    //    Clear created before the prompt box too, matching exactly -
    //    this used to create the prompt box first.
    framework::control(hwnd, instance, &static_class, "&Prompt (Ctrl+Enter to send):", 0, 12, 66, 220, 18, 0);
    // Same row as the label, right-aligned to the prompt box's own right
    // edge (12 + 516 = 528) - Clear then Send, matching the C# DockPanel's
    // visual result (both docked right, Send added second so it lands
    // rightmost).
    // Real bug found via a live screenshot of the Help dialog (same
    // underlying cause here): `EDIT_STYLE` carries ES_AUTOHSCROLL, which
    // suppresses a multiline box's automatic word-wrap - `MULTILINE_STYLE`
    // is built without it so long lines actually wrap.
    // Created straight after its label (screen readers name a box from the
    // text just before it in tab order; with Clear/Send in between it was
    // announced unnamed), then Clear and Send.
    let prompt_box = framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_STYLE,
        12, 90, 516, 100, AI_ID_PROMPT_BOX);
    framework::disable_tab_capture(prompt_box);
    framework::control(hwnd, instance, &button_class, "C&lear", framework::PUSHBUTTON_STYLE, 378, 62, 70, 22, AI_ID_CLEAR_BTN);
    framework::control(hwnd, instance, &button_class, "&Send", framework::PUSHBUTTON_STYLE, 458, 62, 70, 22, AI_ID_SEND_BTN);

    // Response
    framework::control(hwnd, instance, &static_class, "Response:", 0, 12, 224, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        12, 244, 516, 200, AI_ID_RESPONSE_BOX);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 450, 516, 18, AI_ID_STATUS);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Insert at Cursor", framework::PUSHBUTTON_STYLE, 12, 480, 120, 24, AI_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 428, 480, 100, 24, AI_ID_CLOSE_BTN);

    // Populate provider info
    update_provider_info(hwnd);
    // Pre-fill with current selection
    if let Some(text) = crate::with_active_editor(|editor| editor.selected_text()) {
        if !text.is_empty() {
            set_text(hwnd, AI_ID_PROMPT_BOX, &text);
        }
    }
}

unsafe extern "system" fn ai_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                AI_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                AI_ID_SEND_BTN => do_send(hwnd),
                AI_ID_INSERT_BTN => {
                    let response = get_text(hwnd, AI_ID_RESPONSE_BOX);
                    if !response.is_empty() {
                        crate::with_active_editor(|editor| {
                            editor.insert_at_caret(&response);
                        });
                    }
                }
                AI_ID_CLEAR_BTN => {
                    set_text(hwnd, AI_ID_PROMPT_BOX, "");
                    set_text(hwnd, AI_ID_RESPONSE_BOX, "");
                    set_status(hwnd, "Prompt cleared.");
                }
                AI_ID_SUMMARISE_BTN => prepend_and_send(hwnd, "Summarise the following text concisely:"),
                AI_ID_SIMPLIFY_BTN => prepend_and_send(hwnd, "Simplify the following text for easier reading:"),
                AI_ID_FORMALISE_BTN => prepend_and_send(hwnd, "Rewrite the following text in a formal tone:"),
                AI_ID_FIX_GRAMMAR_BTN => prepend_and_send(hwnd, "Fix grammar and spelling in the following text:"),
                AI_ID_EXPAND_BTN => prepend_and_send(hwnd, "Expand and elaborate on the following text:"),
                AI_ID_EXPLAIN_BTN => {
                    // Explains what is in the prompt box, so there has to be something there.
                    if get_text(hwnd, AI_ID_PROMPT_BOX).trim().is_empty() {
                        set_status(hwnd, "Type or paste the text to explain into the prompt box first.");
                        framework::focus_control(hwnd, AI_ID_PROMPT_BOX);
                    } else {
                        prepend_and_send(hwnd, "Explain what the following text says and means, clearly and simply, in plain language. If it is a quotation, an equation, code or a technical passage, say what it is first:");
                    }
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        AI_WM_DONE => { on_send_done(hwnd); windows::Win32::Foundation::LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Prepend a quick-action instruction above the existing prompt text and send.
fn prepend_and_send(hwnd: HWND, instruction: &str) {
    let existing = get_text(hwnd, AI_ID_PROMPT_BOX);
    let combined = if existing.trim().is_empty() {
        instruction.to_string()
    } else {
        format!("{instruction}\n\n{existing}")
    };
    set_text(hwnd, AI_ID_PROMPT_BOX, &combined);
    do_send(hwnd);
}

/// Send the prompt to the configured AI provider. Direct port of the C#
/// `SendRequestAsync`, but synchronous (blocks the UI thread — flagged).
fn do_send(hwnd: HWND) {
    let prompt = get_text(hwnd, AI_ID_PROMPT_BOX);
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        set_status(hwnd, "Enter a prompt.");
        return;
    }

    // The provider and model set for the AI Assistant (Tools > Preferences > AI Tasks).
    let configured = match crate::ai_tasks::configured(crate::ai_tasks::AiTask::Assistant) {
        Ok(c) => c,
        Err(e) => {
            set_status(hwnd, &e);
            return;
        }
    };
    let provider_key = configured.provider_key.clone();
    let cfg = configured.cfg.clone();
    let Some(provider) = crate::ai_providers::get(&provider_key) else {
        set_status(hwnd, &format!("Provider '{provider_key}' not recognised."));
        return;
    };

    set_status(hwnd, &format!("Waiting for {} ({})...", provider.display_name(), cfg.model));
    set_text(hwnd, AI_ID_RESPONSE_BOX, "");

    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt: "You are a helpful writing/research assistant. If the user's message contains a block of text to transform, apply their instruction to it; otherwise answer their question directly.".to_string(),
        user_prompt: prompt,
        temperature: 0.3,
        max_tokens: 2048,
    };

    // The request runs on a worker thread: it used to run here on the UI
    // thread, freezing the whole app (and hiding this status) until the
    // reply came.
    if AI_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        set_status(hwnd, "Still waiting for the previous answer.");
        return;
    }
    let name = provider.display_name().to_string();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = match crate::ai_providers::get(&provider_key) {
            Some(provider) => provider.complete(&req, &cfg).map_err(|e| e.to_string()),
            None => Err(format!("Provider '{provider_key}' not recognised.")),
        };
        *AI_RESULT.lock().unwrap() = Some((name, result));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), AI_WM_DONE,
                windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0),
            );
        }
    });
}

/// Shows a finished request and puts focus on the answer (or the error),
/// so a screen reader reads it next.
fn on_send_done(hwnd: HWND) {
    AI_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((name, result)) = AI_RESULT.lock().unwrap().take() else { return };
    match result {
        Ok(reply) => {
            set_text(hwnd, AI_ID_RESPONSE_BOX, &normalise_line_endings(&reply));
            set_status(hwnd, &format!("Response received from {name}."));
        }
        Err(e) => {
            set_text(hwnd, AI_ID_RESPONSE_BOX, &format!("Error from {name}: {e}"));
            set_status(hwnd, &format!("Error: {e}"));
        }
    }
    framework::focus_control(hwnd, AI_ID_RESPONSE_BOX);
}

/// Normalise line endings to Windows \r\n and collapse consecutive breaks,
/// matching the C# `NormaliseForTextBox` — prevents NVDA double-reading.
fn normalise_line_endings(text: &str) -> String {
    let s = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut result = String::with_capacity(s.len());
    let mut prev_newline = false;
    for ch in s.chars() {
        if ch == '\n' {
            if !prev_newline {
                result.push_str("\r\n");
            }
            prev_newline = true;
        } else {
            result.push(ch);
            prev_newline = false;
        }
    }
    result
}

/// Update the provider info label from preferences.
fn update_provider_info(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let (provider_key, model) = crate::ai_tasks::resolve(&db, crate::ai_tasks::AiTask::Assistant);
        let model = if model.is_empty() { "(no model selected)".to_string() } else { model };
        if let Some(provider) = crate::ai_providers::get(&provider_key) {
            set_text(hwnd, AI_ID_PROVIDER_INFO, &format!("Provider: {}    Model: {}", provider.display_name(), model));
        } else {
            set_text(hwnd, AI_ID_PROVIDER_INFO, "Provider not configured. Open Preferences > AI Tasks to set one up.");
        }
    } else {
        set_text(hwnd, AI_ID_PROVIDER_INFO, "Preferences not available.");
    }
}

fn set_status(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), AI_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
}