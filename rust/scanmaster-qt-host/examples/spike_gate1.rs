//! Week-1 spike gate 1 (Rust side): load ScanMaster.Editor.QtHost.dll,
//! open a plain Win32 window, parent the shim's QTextEdit into it,
//! drive Qt events from the Win32 GetMessage pump.
//!
//! Success criteria (visual):
//!   * The window opens with the QTextEdit filling it.
//!   * Typing appears immediately.
//!   * Closing the window returns cleanly (no hangs/crashes).
//!
//! Build (from the workspace root):
//!     cargo build -p scanmaster-qt-host --example spike_gate1 --release
//!
//! Run: copy the Qt runtime DLLs alongside the exe (see scripts/
//! deploy_qt_runtime.ps1) then double-click the exe. Or use the
//! wrapper `native/qt_host/run_spike_rust.ps1`.

use std::cell::RefCell;
use std::ffi::c_void;

use scanmaster_qt_host::{Editor, EventKind, QtHost, SmqhEditor};
use windows::core::BSTR;
use windows::Win32::Foundation::HWND as WinHWND;
use windows::Win32::UI::Accessibility::{
    NotificationKind_Other, NotificationProcessing_MostRecent, UiaHostProviderFromHwnd,
    UiaRaiseNotificationEvent,
};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, KillTimer,
    LoadCursorW, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, CW_USEDEFAULT,
    HCURSOR, HICON, IDC_ARROW, MSG, WINDOW_EX_STYLE, WM_DESTROY, WM_SETFOCUS, WM_SIZE, WM_TIMER,
    WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

struct AppState {
    _host: QtHost,
    editor: Option<Editor>,
    /// Previous text snapshot so the textChanged callback can compute
    /// what was actually typed and announce it via UIA.
    prev_text: String,
    /// The Qt-widget HWND, cached so the callback can raise UIA events
    /// against the correct HWND without going through the editor.
    qt_hwnd: WinHWND,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

const PUMP_TIMER_ID: usize = 1;

fn main() -> anyhow::Result<()> {
    // Loading the shim also calls smqh_init -> creates the QApplication.
    let host = QtHost::load_default().map_err(|e| anyhow::anyhow!("load shim: {e}"))?;

    STATE.with(|s| {
        *s.borrow_mut() = Some(AppState {
            _host: host.clone(),
            editor: None,
            prev_text: String::new(),
            qt_hwnd: WinHWND(std::ptr::null_mut()),
        })
    });

    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("SmqhSpikeRust");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or(HCURSOR::default()),
            hIcon: HICON::default(),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("ScanMaster Qt shim spike (Rust)"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT, CW_USEDEFAULT, 900, 600,
            None, None, Some(hinstance.into()), None,
        )?;

        let mut rc = windows::Win32::Foundation::RECT::default();
        GetClientRect(hwnd, &mut rc)?;
        let editor = host.create_editor(
            hwnd.0 as *mut c_void, 0, 0, rc.right, rc.bottom,
        ).map_err(|e| anyhow::anyhow!("create editor: {e}"))?;
        // Seed real heading blocks via HTML - Qt's rich-text parser
        // sets QTextBlockFormat::headingLevel() from <h1>..<h6>, which
        // is what our patched plugin reads for UIA style-name.
        editor.set_html(
            "<h1>Heading one</h1>\
             <h2>Heading two</h2>\
             <p>Body paragraph with regular text.</p>\
             <h3>Heading three</h3>\
             <p>Another body paragraph. Move to a heading and press NVDA+F.</p>",
        ).ok();

        let qt_hwnd_ptr = editor.hwnd();
        // Option B (2026-09-18): accept Qt's own accessibility
        // exposure and rely on BookMaster's patched qwindows.dll to
        // enrich the formatting attributes NVDA reads. Our custom
        // WM_GETOBJECT provider is left in place behind an env var
        // for future experimentation but is off by default - trying
        // to override Qt's ControlType from a layered provider made
        // NVDA hammer Navigate(Parent) hundreds of times before
        // giving up, without ever announcing "edit".
        match std::env::var("SMQH_UIA_FILTER").as_deref() {
            Ok("noop") => {
                eprintln!("[spike] SMQH_UIA_FILTER=noop (typing isolation test)");
                editor.install_uia_filter(Some(noop_filter), std::ptr::null_mut())
                    .expect("install noop filter");
            }
            Ok("real") => {
                scanmaster_qt_host::qt_uia::seed_provider(WinHWND(qt_hwnd_ptr));
                editor.install_uia_filter(
                    Some(scanmaster_qt_host::qt_uia::qt_native_uia_filter),
                    std::ptr::null_mut(),
                ).expect("install uia filter");
                eprintln!("[spike] SMQH_UIA_FILTER=real (custom provider active)");
            }
            _ => {
                eprintln!("[spike] no UIA filter - relying on Qt+patched qwindows.dll");
            }
        }
        editor.set_event_callback(on_editor_event, std::ptr::null_mut())
            .expect("register callback");
        STATE.with(|s| {
            if let Some(state) = s.borrow_mut().as_mut() {
                state.qt_hwnd = WinHWND(qt_hwnd_ptr);
                state.prev_text = editor.plain_text();
                state.editor = Some(editor);
            }
        });

        // The host's WM_SETFOCUS during CreateWindowExW fired before
        // we set STATE, so forwarding didn't happen then. Do it now
        // explicitly - and pump events so Qt sees the WM_SETFOCUS.
        let _ = SetFocus(Some(WinHWND(qt_hwnd_ptr)));
        for _ in 0..10 { host.pump_events(); }

        // Belt-and-braces: WM_TIMER guarantees Qt keeps ticking even
        // when the message queue is empty, and we also pump right
        // after every DispatchMessage so keystroke reactions are
        // flushed on the same tick.
        SetTimer(Some(hwnd), PUMP_TIMER_ID, 16, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            host.pump_events();
        }

        let _ = KillTimer(Some(hwnd), PUMP_TIMER_ID);
    }
    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM,
) -> LRESULT {
    match msg {
        WM_SETFOCUS => {
            STATE.with(|s| {
                if let Some(state) = s.borrow().as_ref() {
                    if let Some(ed) = state.editor.as_ref() {
                        let child = ed.hwnd();
                        if !child.is_null() {
                            let _ = SetFocus(Some(HWND(child)));
                        }
                    }
                }
            });
            LRESULT(0)
        }
        WM_SIZE => {
            let cx = (l.0 & 0xFFFF) as i32;
            let cy = ((l.0 >> 16) & 0xFFFF) as i32;
            STATE.with(|s| {
                if let Some(state) = s.borrow().as_ref() {
                    if let Some(ed) = state.editor.as_ref() {
                        let _ = ed.set_geometry(0, 0, cx, cy);
                    }
                }
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            STATE.with(|s| {
                if let Some(state) = s.borrow_mut().as_mut() {
                    state.editor.take();
                }
            });
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// silence unused-import lints on stable
#[allow(dead_code)]
fn _use_pcwstr(_p: PCWSTR) {}

/// No-op WM_GETOBJECT filter - always returns 0 (let Qt handle).
/// Used to isolate whether just INSTALLING the filter breaks typing,
/// independent of any provider LRESULT we return.
extern "system" fn noop_filter(
    _hwnd: *mut c_void,
    _wparam: usize,
    _lparam: isize,
    _out_lresult: *mut isize,
    _user: *mut c_void,
) -> i32 {
    0
}

/// Called by the shim on the Qt/UI thread whenever the QTextEdit's
/// text or selection changes. For gate-2 spike, we detect insertions
/// vs. deletions and raise a UIA notification event carrying the
/// delta - if NVDA speaks that text, the UIA plumbing is proven end
/// to end and only the provider surface (control type, ITextProvider)
/// remains to build out.
extern "system" fn on_editor_event(
    _editor: *mut SmqhEditor,
    kind: EventKind,
    _user: *mut c_void,
) {
    if kind != EventKind::TextChanged {
        return;
    }
    STATE.with(|s| {
        let mut borrow = s.borrow_mut();
        let Some(state) = borrow.as_mut() else { return };
        let Some(editor) = state.editor.as_ref() else { return };

        let current = editor.plain_text();
        let delta = diff_delta(&state.prev_text, &current);
        state.prev_text = current;
        let hwnd = state.qt_hwnd;
        drop(borrow); // release before calling into UIA

        if hwnd.0.is_null() {
            return;
        }

        // Raise the real UIA text-changed event on our own provider.
        // NVDA's edit-control hook is what reads the character; this
        // event just wakes NVDA up to peek at the widget.
        scanmaster_qt_host::qt_uia::raise_text_changed();

        // Belt-and-braces: also raise a notification with the delta
        // text, so we can hear SOMETHING even if NVDA isn't yet
        // treating the widget as an edit.
        if !delta.is_empty() {
            unsafe {
                let Ok(provider) = UiaHostProviderFromHwnd(hwnd) else { return };
                let text = BSTR::from(delta.as_str());
                let activity = BSTR::from("SmqhEditor");
                let _ = UiaRaiseNotificationEvent(
                    &provider,
                    NotificationKind_Other,
                    NotificationProcessing_MostRecent,
                    &text,
                    &activity,
                );
            }
        }
    });
}

/// Cheapest useful diff: find the longest common prefix and suffix,
/// return the middle from `new`. Good enough to spot typed characters.
fn diff_delta(old: &str, new: &str) -> String {
    let old_b = old.as_bytes();
    let new_b = new.as_bytes();
    let mut prefix = 0;
    while prefix < old_b.len() && prefix < new_b.len() && old_b[prefix] == new_b[prefix] {
        prefix += 1;
    }
    let mut suf = 0;
    while suf < (old_b.len() - prefix)
        && suf < (new_b.len() - prefix)
        && old_b[old_b.len() - 1 - suf] == new_b[new_b.len() - 1 - suf]
    {
        suf += 1;
    }
    let start = prefix;
    let end = new_b.len().saturating_sub(suf);
    // Ensure UTF-8 boundary - if we split a multibyte codepoint, widen.
    let mut safe_start = start;
    while safe_start > 0 && !new.is_char_boundary(safe_start) {
        safe_start -= 1;
    }
    let mut safe_end = end;
    while safe_end < new.len() && !new.is_char_boundary(safe_end) {
        safe_end += 1;
    }
    if safe_end < safe_start {
        return String::new();
    }
    new[safe_start..safe_end].to_string()
}
