//! PDF Import progress dialog - real port of `Dialogs/PdfProgressDialog.xaml.cs`.
//! User-reported gap: the OCR path of `dialogs::pdf_import` ran silently on
//! a background thread with only a static "Importing…" label in the
//! selection dialog - no current-page/total, no elapsed/remaining time, no
//! progress bar, no Cancel, unlike the C# app's real `PdfProgressDialog`.
//!
//! Shows current page / total pages, a real `msctls_progress32` progress
//! bar, elapsed and estimated-remaining time (updated once a second via a
//! real `SetTimer`, same as `PdfProgressDialog`'s `DispatcherTimer`), and a
//! Cancel button that sets a shared `AtomicBool` the background render/OCR
//! loop (`pdf_render::render_and_ocr_blocking`) polls between pages -
//! mirrors the C# dialog's `CancellationTokenSource` used the same way.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, KillTimer, RegisterClassW, SetTimer, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_TIMER, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPdfProgressDialogClass";

pub(crate) const PROG_ID_FILENAME: i32 = 6201;
pub(crate) const PROG_ID_PAGE_LABEL: i32 = 6202;
pub(crate) const PROG_ID_BAR: i32 = 6203;
pub(crate) const PROG_ID_ELAPSED: i32 = 6204;
pub(crate) const PROG_ID_ETA: i32 = 6205;
pub(crate) const PROG_ID_CANCEL_BTN: i32 = 6206;

const TIMER_ID: usize = 1;
/// One-shot delay before `show_pdf_progress_dialog_delayed` actually
/// reveals the window - see that function's own doc comment.
const SHOW_DELAY_TIMER_ID: usize = 2;

/// Posted by the background render/OCR thread each time it finishes a page
/// (`report_progress`) - carries `(current, total)`.
const PROG_WM_REPORT: u32 = 0x8012;
/// Posted once the background thread returns, successfully, with an error,
/// or because it noticed cancellation - carries the outcome via
/// `PENDING_FINISH`.
const PROG_WM_FINISHED: u32 = 0x8013;
/// A status line from the background work (e.g. "retrying in 60 seconds").
const PROG_WM_STATUS: u32 = 0x8018;

pub(crate) enum FinishOutcome {
    Success,
    /// Finished, with something to tell (a talking book's check, say).
    Done(String),
    Cancelled,
    Failed(String),
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static START: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static TOTAL: Cell<u32> = const { Cell::new(0) };
    static PHASE: RefCell<String> = const { RefCell::new(String::new()) };
    static TITLE: RefCell<String> = const { RefCell::new(String::new()) };
    static CANCEL_FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    /// Cancel closes the dialog at once instead of waiting for the work to
    /// stop (see `allow_cancel_immediately`).
    static QUICK_CANCEL: Cell<bool> = const { Cell::new(false) };
    /// Set once `Complete`/cancel/fail has actually finished, so `WM_CLOSE`
    /// (Alt+F4 / the window's own X button) doesn't let the user dismiss the
    /// dialog while the background thread is still mid-import - same
    /// "can't close while running" invariant the C# dialog gets for free
    /// from `ShowDialog()` not returning until `DialogResult` is set.
    static IMPORT_RUNNING: Cell<bool> = const { Cell::new(false) };
}

/// Cross-thread progress/finish payloads - real `Mutex`-backed statics, not
/// `thread_local!`s, for the same reason `main.rs`'s own `PENDING_INSERT_TEXT`
/// doc comment documents: a `thread_local!` write from the background
/// thread would land in that thread's own separate copy, never seen by the
/// UI thread's message handler.
static PENDING_PROGRESS: std::sync::Mutex<Option<(u32, u32)>> = std::sync::Mutex::new(None);
static PENDING_FINISH: std::sync::Mutex<Option<FinishOutcome>> = std::sync::Mutex::new(None);
static PENDING_STATUS: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Shows the progress dialog and returns a fresh cancellation flag for the
/// caller to pass into `pdf_render::render_and_ocr_blocking` and to check
/// after the background thread returns.
///
/// Real gap fixed alongside `dialogs/audio_export.rs`: despite the module
/// name, this dialog's actual UI (filename/phase-label/progress-bar/
/// elapsed/eta/cancel) was already fully generic - only the window title
/// ("Importing PDF", hardcoded) and the initial label ("Preparing page 0 /
/// N", hardcoded to say "page") were PDF-specific. Rather than duplicate
/// ~150 lines of working `PostMessage`-based cross-thread progress
/// reporting for Audio Export, both are now parameters.
/// Real gap fixed here: plain PDF text extraction (no OCR) ran on a
/// background thread with nothing but a static "Importing…" label in the
/// selection dialog itself - no progress bar, no elapsed time, nothing
/// visibly moving. User-reported: "you get the feeling the application has
/// crashed." `scanmaster_core::pdf::import_pdf` has no per-page callback
/// to drive a real N/total bar with (it's one synchronous parse call, not
/// a chunked loop like the OCR path), so `total == 0` here means
/// "indeterminate": the progress bar switches to `PBS_MARQUEE` (a real
/// moving marquee, not a static bar frozen at 0%) and Cancel is disabled,
/// since there's no chunked checkpoint for a cancel flag to interrupt -
/// offering a Cancel button with no real effect would be a worse UX than
/// not offering one. Elapsed time still ticks via the same real `SetTimer`
/// every other caller of this dialog gets.
pub(crate) fn show_pdf_progress_dialog(hwnd_owner: HWND, title: &str, filename: &str, phase: &str, total: u32) -> Arc<AtomicBool> {
    let (hwnd, cancel_flag) = setup_progress_dialog(hwnd_owner, title, filename, phase, total);
    unsafe {
        super::framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(
            windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), PROG_ID_CANCEL_BTN).ok(),
        );
    }
    cancel_flag
}

/// Real bug fixed here (user-reported: opening a very large EPUB "took a
/// number of seconds" and the editor lost keyboard focus afterward,
/// requiring an Alt-Tab away and back to regain it): the generic file-open
/// path (`main.rs::open_document_at_path`'s plain-import branch - TXT/RTF/
/// HTML/Markdown/DOCX/EPUB/CHM/ODT/SMDX) parsed AND loaded the document
/// entirely on the UI thread with zero feedback, same class of bug as the
/// PDF text-extraction fix above - except worse here, since a genuinely
/// huge document (a 725,000-entry dictionary EPUB) can block the message
/// loop long enough that Windows' own hung-window handling kicks in
/// (a temporary "ghost window" takes over Alt-Tab/input while the real
/// window isn't pumping messages), which is the most likely real mechanism
/// behind the focus not coming back cleanly once the import finally
/// finished - not something `main.rs`'s own code could "un-hang" after
/// the fact, since by then the window was never actually unresponsive at
/// the Win32 level, just running one very long synchronous call.
///
/// This variant does NOT show the window immediately - fast opens (a
/// plain .txt, a small .docx) would otherwise get an unwanted modal flash
/// for an operation that finishes before a human could even react to it.
/// Instead it arms a one-shot `SHOW_DELAY_TIMER_ID` timer; the window only
/// actually appears if the import is STILL running when that timer fires
/// (see the `WM_TIMER` case below) - genuinely fast imports finish and
/// `report_finished` hides/no-ops the still-hidden window before the
/// delay ever elapses, so nothing flashes at all.
pub(crate) fn show_pdf_progress_dialog_delayed(hwnd_owner: HWND, title: &str, filename: &str, phase: &str, delay_ms: u32) -> Arc<AtomicBool> {
    let (hwnd, cancel_flag) = setup_progress_dialog(hwnd_owner, title, filename, phase, 0);
    unsafe {
        let _ = SetTimer(Some(hwnd), SHOW_DELAY_TIMER_ID, delay_ms, None);
    }
    cancel_flag
}

fn setup_progress_dialog(hwnd_owner: HWND, title: &str, filename: &str, phase: &str, total: u32) -> (HWND, Arc<AtomicBool>) {
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog(hwnd_owner, title);
    // `ensure_dialog` only sets the title at first-ever creation - if this
    // dialog's window was already created for a DIFFERENT caller earlier in
    // the same app session (e.g. PDF import, then later Audio Export), the
    // cached window would otherwise keep showing the first caller's title.
    unsafe {
        let title_w = framework::to_wide(title);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(title_w.as_ptr()));
    }

    let cancel_flag = Arc::new(AtomicBool::new(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel_flag.clone()));
    START.with(|c| *c.borrow_mut() = Some(Instant::now()));
    TOTAL.with(|c| c.set(total));
    PHASE.with(|c| *c.borrow_mut() = phase.to_string());
    TITLE.with(|c| *c.borrow_mut() = title.to_string());
    IMPORT_RUNNING.with(|c| c.set(true));
    QUICK_CANCEL.with(|c| c.set(false));

    set_text(hwnd, PROG_ID_FILENAME, filename);
    set_progress_range(hwnd, total.max(1));
    set_progress_pos(hwnd, 0);
    if total == 0 {
        set_text(hwnd, PROG_ID_PAGE_LABEL, &format!("{phase}…"));
        set_text(hwnd, PROG_ID_ELAPSED, "Elapsed: 0:00");
        set_text(hwnd, PROG_ID_ETA, "");
        set_indeterminate(hwnd, true);
        set_enabled(hwnd, PROG_ID_CANCEL_BTN, false);
    } else {
        set_text(hwnd, PROG_ID_PAGE_LABEL, &format!("Preparing... 0 / {total}"));
        set_text(hwnd, PROG_ID_ELAPSED, "Elapsed: 0:00");
        set_text(hwnd, PROG_ID_ETA, "Remaining: calculating…");
        set_indeterminate(hwnd, false);
        set_enabled(hwnd, PROG_ID_CANCEL_BTN, true);
    }

    unsafe {
        let _ = SetTimer(Some(hwnd), TIMER_ID, 1000, None);
    }
    (hwnd, cancel_flag)
}

/// Enables Cancel on a dialog opened without a known total (where it starts
/// disabled), for work that can actually stop part-way - e.g. Docling, whose
/// process is killed when the cancel flag is set. UI thread only.
pub(crate) fn allow_cancel() {
    if let Some(hwnd) = dialog_hwnd() {
        set_enabled(hwnd, PROG_ID_CANCEL_BTN, true);
    }
}

/// Like `allow_cancel`, for work that may be stuck in a long network call:
/// Cancel sets the flag and closes the dialog immediately, returning to the
/// editor. The worker must then finish silently - check the cancel flag and
/// report nothing (no progress, no outcome, no document). UI thread only.
pub(crate) fn allow_cancel_immediately() {
    QUICK_CANCEL.with(|c| c.set(true));
    allow_cancel();
}

/// Shows a status line from the background work in place of the page count
/// (e.g. why it is waiting). Any thread.
pub(crate) fn report_status(dialog_hwnd_raw: usize, text: &str) {
    *PENDING_STATUS.lock().unwrap() = Some(text.to_string());
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(dialog_hwnd_raw as *mut _)), PROG_WM_STATUS, WPARAM(0), LPARAM(0));
    }
}

/// Called from the background render/OCR thread after each page.
pub(crate) fn report_progress(dialog_hwnd_raw: usize, current: u32, total: u32) {
    *PENDING_PROGRESS.lock().unwrap() = Some((current, total));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(dialog_hwnd_raw as *mut _)), PROG_WM_REPORT, WPARAM(0), LPARAM(0));
    }
}

/// Called from the background thread exactly once, when it's done (success,
/// real failure, or noticed cancellation).
pub(crate) fn report_finished(dialog_hwnd_raw: usize, outcome: FinishOutcome) {
    *PENDING_FINISH.lock().unwrap() = Some(outcome);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(dialog_hwnd_raw as *mut _)), PROG_WM_FINISHED, WPARAM(0), LPARAM(0));
    }
}

/// The dialog's own real hwnd, for the caller to pass its raw value into
/// the background thread's `report_progress`/`report_finished` calls.
pub(crate) fn dialog_hwnd() -> Option<HWND> {
    DIALOG.with(|c| *c.borrow())
}

/// Whether a background import is already using this dialog - real gap
/// closed here, user-reported: "opening two large documents leaves the
/// application non-responsive." Every generic file-open AND the PDF
/// Import dialog share this ONE dialog instance and its `PENDING_PROGRESS`/
/// `PENDING_FINISH`/`CANCEL_FLAG`/`TOTAL`/`PHASE`/`TITLE` state - none of
/// it is per-operation. Starting a second import (e.g. opening a second
/// large file before the first one's background thread has finished)
/// silently overwrote all of that state with the second operation's own
/// values, AND (in `main.rs::open_document_at_path`) both operations'
/// completion handlers post to the SAME single-slot `PENDING_PDF_IMPORT`
/// mutex - whichever background thread finishes second overwrites
/// whichever finished first, so the first document's tab could be
/// silently dropped entirely, with the progress dialog left in
/// whichever of the two operations' state happened to win the race -
/// exactly what "leaves the application non-responsive" looks like from
/// the outside (a document that appears to vanish, a progress dialog
/// that may never correctly report done). No public setter is exposed
/// alongside this - callers should refuse to start a second import
/// rather than trying to queue or interleave with this dialog's real
/// single-instance design.
pub(crate) fn is_import_running() -> bool {
    IMPORT_RUNNING.with(Cell::get)
}

fn ensure_dialog(hwnd_owner: HWND, title: &str) -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(title);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 420, 220,
                Some(hwnd_owner), None, Some(instance), None,
            ).expect("CreateWindowExW(pdf progress) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, PROGRESS_CLASSW};
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let progress_class_w: Vec<u16> = {
        // PROGRESS_CLASSW is a PCWSTR pointing at a static wide string -
        // framework::control expects an owned `&[u16]`, so copy it out
        // rather than changing that helper's signature for one caller.
        unsafe {
            let mut v = Vec::new();
            let mut p = PROGRESS_CLASSW.0;
            loop {
                let c = *p;
                v.push(c);
                if c == 0 { break; }
                p = p.add(1);
            }
            v
        }
    };

    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 380, 18, PROG_ID_FILENAME);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 36, 380, 18, PROG_ID_PAGE_LABEL);
    framework::control(
        hwnd, instance, &progress_class_w, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0,
        12, 62, 380, 22, PROG_ID_BAR,
    );
    framework::control(hwnd, instance, &static_class, "", 0, 12, 96, 185, 18, PROG_ID_ELAPSED);
    framework::control(hwnd, instance, &static_class, "", 0, 207, 96, 185, 18, PROG_ID_ETA);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 300, 140, 92, 26, PROG_ID_CANCEL_BTN);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            // Can't be dismissed by Alt+F4/the title-bar X while the
            // background import is still running - same invariant the C#
            // dialog gets automatically from `ShowDialog()` blocking until
            // `DialogResult` is set. Cancel is the only way out while running.
            if !IMPORT_RUNNING.with(Cell::get) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ID => {
            refresh_time_labels(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == SHOW_DELAY_TIMER_ID => {
            let _ = KillTimer(Some(hwnd), SHOW_DELAY_TIMER_ID);
            // Only reveal the window if the import is STILL running - if
            // it already finished, `on_finished` already hid/no-op'd this
            // (still-hidden) window, and showing it now would flash a
            // completed/stale dialog for no reason.
            if IMPORT_RUNNING.with(Cell::get) {
                framework::place_dialog(hwnd);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(
                    windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), PROG_ID_CANCEL_BTN).ok(),
                );
            }
            LRESULT(0)
        }
        PROG_WM_REPORT => {
            if let Some((current, total)) = PENDING_PROGRESS.lock().unwrap().take() {
                if IMPORT_RUNNING.with(Cell::get) {
                    apply_progress(hwnd, current, total);
                }
            }
            LRESULT(0)
        }
        PROG_WM_STATUS => {
            if let Some(text) = PENDING_STATUS.lock().unwrap().take() {
                if IMPORT_RUNNING.with(Cell::get) {
                    set_text(hwnd, PROG_ID_PAGE_LABEL, &text);
                }
            }
            LRESULT(0)
        }
        PROG_WM_FINISHED => {
            if let Some(outcome) = PENDING_FINISH.lock().unwrap().take() {
                on_finished(hwnd, outcome);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            if id == PROG_ID_CANCEL_BTN && IMPORT_RUNNING.with(Cell::get) {
                if let Some(flag) = CANCEL_FLAG.with(|c| c.borrow().clone()) {
                    flag.store(true, Ordering::Relaxed);
                }
                if QUICK_CANCEL.with(Cell::get) {
                    // Back to the editor now; the worker finishes silently.
                    on_finished(hwnd, FinishOutcome::Cancelled);
                } else {
                    set_enabled(hwnd, PROG_ID_CANCEL_BTN, false);
                    set_text(hwnd, PROG_ID_PAGE_LABEL, "Cancelling…");
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_progress(hwnd: HWND, current: u32, total: u32) {
    // Opened without a known total (marquee), and the work has now reported
    // one (Docling's page count, Mistral's part count): switch to a real bar.
    if TOTAL.with(Cell::get) != total && total > 0 {
        TOTAL.with(|c| c.set(total));
        set_indeterminate(hwnd, false);
        set_progress_range(hwnd, total);
    }
    let phase = PHASE.with(|c| c.borrow().clone());
    set_text(hwnd, PROG_ID_PAGE_LABEL, &format!("{phase} {current} / {total}"));
    set_progress_pos(hwnd, current);
    refresh_time_labels(hwnd);
}

fn on_finished(hwnd: HWND, outcome: FinishOutcome) {
    IMPORT_RUNNING.with(|c| c.set(false));
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_ID);
        let _ = KillTimer(Some(hwnd), SHOW_DELAY_TIMER_ID);
    }
    match outcome {
        FinishOutcome::Success => {
            let total = TOTAL.with(Cell::get);
            let phase = PHASE.with(|c| c.borrow().clone());
            if total == 0 {
                set_text(hwnd, PROG_ID_PAGE_LABEL, &format!("{phase} complete."));
            } else {
                set_text(hwnd, PROG_ID_PAGE_LABEL, &format!("Done — {total} / {total} ({phase} complete)."));
                set_progress_pos(hwnd, total);
            }
            set_text(hwnd, PROG_ID_ETA, "Complete");
            framework::hide_dialog(hwnd);
        }
        FinishOutcome::Done(message) => {
            framework::hide_dialog(hwnd);
            let title = TITLE.with(|c| c.borrow().clone());
            let owner = OWNER_HWND.with(|c| *c.borrow()).unwrap_or(hwnd);
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(owner),
                    PCWSTR(framework::to_wide(&message).as_ptr()),
                    PCWSTR(framework::to_wide(&title).as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION,
                )
            };
        }
        FinishOutcome::Cancelled => {
            framework::hide_dialog(hwnd);
        }
        FinishOutcome::Failed(e) => {
            framework::hide_dialog(hwnd);
            // Real bug fixed here (found live via Audio Export, which
            // reuses this dialog per its own doc comment): this message
            // and its title were hardcoded to say "PDF import failed" /
            // "Import PDF" regardless of which real caller's background
            // task actually failed - a real audio-synthesis error was
            // shown to the user as a confusing, wrong "PDF import failed"
            // message. Both now use the real title this invocation was
            // shown with.
            let title = TITLE.with(|c| c.borrow().clone());
            // Owned by the main window, not this dialog: this dialog has just
            // been hidden, and a message box owned by a hidden window could
            // end up out of sight, leaving ScanMaster looking frozen.
            let owner = OWNER_HWND.with(|c| *c.borrow()).unwrap_or(hwnd);
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(owner),
                    PCWSTR(framework::to_wide(&format!("{title} failed: {e}")).as_ptr()),
                    PCWSTR(framework::to_wide(&title).as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                )
            };
        }
    }
}

fn refresh_time_labels(hwnd: HWND) {
    let Some(start) = START.with(|c| *c.borrow()) else { return };
    let elapsed = start.elapsed();
    set_text(hwnd, PROG_ID_ELAPSED, &format!("Elapsed: {}", format_time(elapsed)));

    let current = get_progress_pos(hwnd) as f64;
    let total = TOTAL.with(Cell::get) as f64;
    if total == 0.0 {
        // Indeterminate (no per-page callback to estimate from) - leave
        // the ETA label blank rather than a permanently-stuck "calculating…".
    } else if current > 0.0 && total > 0.0 {
        let fraction = current / total;
        let est_total_secs = elapsed.as_secs_f64() / fraction;
        let remaining_secs = (est_total_secs - elapsed.as_secs_f64()).max(0.0);
        let text = if remaining_secs > 0.5 {
            format!("Remaining: {}", format_time(std::time::Duration::from_secs_f64(remaining_secs)))
        } else {
            "Remaining: almost done…".to_string()
        };
        set_text(hwnd, PROG_ID_ETA, &text);
    } else {
        set_text(hwnd, PROG_ID_ETA, "Remaining: calculating…");
    }
}

fn format_time(d: std::time::Duration) -> String {
    let total_secs = d.as_secs();
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours >= 1 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

// ---------------------------------------------------------------------------
// Control helpers
// ---------------------------------------------------------------------------

fn set_indeterminate(hwnd: HWND, on: bool) {
    unsafe {
        use windows::Win32::UI::Controls::{PBM_SETMARQUEE, PBS_MARQUEE};
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE};
        let Ok(bar) = GetDlgItem(Some(hwnd), PROG_ID_BAR) else { return };
        let style = GetWindowLongPtrW(bar, GWL_STYLE);
        let new_style = if on { style | (PBS_MARQUEE as isize) } else { style & !(PBS_MARQUEE as isize) };
        if new_style != style {
            SetWindowLongPtrW(bar, GWL_STYLE, new_style);
        }
        let _ = SendMessageW(bar, PBM_SETMARQUEE, Some(WPARAM(if on { 1 } else { 0 })), Some(LPARAM(30)));
    }
}

fn set_progress_range(hwnd: HWND, max: u32) {
    unsafe {
        use windows::Win32::UI::Controls::PBM_SETRANGE32;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), PROG_ID_BAR) {
            let _ = SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(max as isize)));
        }
    }
}

fn set_progress_pos(hwnd: HWND, pos: u32) {
    unsafe {
        use windows::Win32::UI::Controls::PBM_SETPOS;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), PROG_ID_BAR) {
            let _ = SendMessageW(bar, PBM_SETPOS, Some(WPARAM(pos as usize)), Some(LPARAM(0)));
        }
    }
}

fn get_progress_pos(hwnd: HWND) -> u32 {
    unsafe {
        use windows::Win32::UI::Controls::PBM_GETPOS;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), PROG_ID_BAR) {
            return SendMessageW(bar, PBM_GETPOS, Some(WPARAM(0)), Some(LPARAM(0))).0 as u32;
        }
    }
    0
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
            // Real MSAA/UIA name-change notification so a screen reader can
            // pick up the update on this plain STATIC control - no custom
            // UIA provider exists for it, so `UiaRaiseNotificationEvent`
            // (this codebase's usual mechanism, see `main.rs`'s tab-switch
            // announcement) isn't available here; `EVENT_OBJECT_NAMECHANGE`
            // is the standard MSAA-era equivalent for a plain native
            // control's accessible Name (which for STATIC IS its window
            // text). Flagged as real but NOT yet verified with a screen
            // reader - unlike the tab-notification mechanism, this hasn't
            // been confirmed to actually produce an audible announcement
            // for a non-focused background dialog control.
            if id == PROG_ID_PAGE_LABEL {
                windows::Win32::UI::Accessibility::NotifyWinEvent(
                    windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_NAMECHANGE,
                    child,
                    windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0,
                    windows::Win32::UI::WindowsAndMessaging::CHILDID_SELF as i32,
                );
            }
        }
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}
