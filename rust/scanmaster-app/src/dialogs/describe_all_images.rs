//! Format > Describe All Images with AI: describes every image in the open
//! document (opened, pasted or inserted - not only scanned or imported ones)
//! with the prompt for its type of graphic, as Describe Image does for one.
//! Short alt text is set on each image; a long description is added after
//! it. Runs in the background; each result is applied as it arrives, so
//! stopping keeps the ones already done.

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::image_classes::Length;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDescribeAllImagesDialogClass";
const WINDOW_TITLE: &str = "Describe All Images with AI";

const ID_LENGTH: i32 = 7201;
const ID_ONLY_MISSING: i32 = 7202;
const ID_PROMPT: i32 = 7203;
const ID_STATUS: i32 = 7204;
const ID_START: i32 = 7205;
const ID_CLOSE: i32 = 2;

/// One image described (result in `PENDING`).
const WM_ONE_DONE: u32 = 0x8096;
/// The run finished or was stopped.
const WM_ALL_DONE: u32 = 0x8097;

/// (job index, description or error) waiting to be applied on the UI thread.
static PENDING: std::sync::Mutex<Vec<(usize, Result<String, String>)>> = std::sync::Mutex::new(Vec::new());
static CANCEL: AtomicBool = AtomicBool::new(false);

/// An image to describe: where it was, and a fingerprint of its picture to
/// find it again if the document changed meanwhile.
struct Job {
    position: i32,
    fingerprint: u64,
    had_alt: bool,
}

#[derive(Default)]
struct Run {
    jobs: Vec<Job>,
    length: Option<Length>,
    done: usize,
    failed: usize,
    first_error: Option<String>,
    provider: String,
    /// Images in the document when the run began.
    image_count: usize,
}

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static RUN: RefCell<Run> = RefCell::new(Run::default());
}

pub(crate) fn show_describe_all_images_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    if !RUNNING.with(Cell::get) {
        let (total, missing) = count_images();
        set(
            hwnd,
            ID_STATUS,
            &match total {
                0 => "This document has no images.".to_string(),
                _ => format!("{total} image(s) in the document, {missing} without alt text."),
            },
        );
    }
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_describe_all_images_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(Cell::get) {
        return h;
    }
    let instance = framework::module_handle();
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            520,
            330,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(describe all images) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0020_0000;
    // Each control straight after its label (screen readers name it from that).
    framework::control(hwnd, instance, &static_class, "&Kind of description:", 0, 12, 16, 130, 18, 0);
    let length = framework::control(hwnd, instance, &combo_class, "", combo_style, 150, 14, 346, 120, ID_LENGTH);
    for label in ["Short alt text (set on each image)", "Long description (added after each image)"] {
        let w = framework::to_wide(label);
        unsafe {
            let _ = SendMessageW(length, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    unsafe {
        let _ = SendMessageW(length, CB_SETCURSEL, Some(WPARAM(0)), None);
    }
    framework::control(hwnd, instance, &button_class, "&Only images without alt text", framework::CHECKBOX_STYLE, 12, 48, 300, 20, ID_ONLY_MISSING);
    framework::set_checked(item(hwnd, ID_ONLY_MISSING), true);
    framework::control(hwnd, instance, &static_class, "Additional &prompt (optional):", 0, 12, 80, 300, 18, 0);
    let prompt = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE, 12, 100, 484, 60, ID_PROMPT);
    framework::disable_tab_capture(prompt);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 170, 484, 52, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Describe All", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 240, 130, 26, ID_START);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 396, 240, 100, 26, ID_CLOSE);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), text);
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// Positions of the images in the active document.
fn image_positions(editor: &dyn crate::editor_backend::EditorBackend) -> Vec<i32> {
    editor.elements().unwrap_or_default().into_iter().filter(|e| e.1 == 3).map(|e| e.0).collect()
}

/// (images, images without alt text) in the active document.
fn count_images() -> (usize, usize) {
    crate::with_active_editor(|editor| {
        let positions = image_positions(editor);
        let missing = positions.iter().filter(|p| editor.image_at(**p).is_some_and(|i| i.alt_text.as_deref().unwrap_or("").trim().is_empty())).count();
        (positions.len(), missing)
    })
    .unwrap_or((0, 0))
}

fn message(hwnd: HWND, text: &str) {
    set(hwnd, ID_STATUS, text);
    let _ = crate::show_message_box(hwnd, text, WINDOW_TITLE);
}

fn start(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        return;
    }
    let configured = match crate::ai_describe::configured() {
        Ok(c) if !c.vision => return message(hwnd, &format!("{} can't read images. Choose a vision-capable provider in Tools > Preferences > AI.", c.provider_name)),
        Ok(c) => c,
        Err(e) => return message(hwnd, &e),
    };
    let length = if unsafe { SendMessageW(item(hwnd, ID_LENGTH), CB_GETCURSEL, None, None).0 } == 1 { Length::Long } else { Length::Short };
    let only_missing = framework::is_checked(item(hwnd, ID_ONLY_MISSING));
    let extra = framework::get_control_text(item(hwnd, ID_PROMPT));

    // Last image first: a long description added after an image then never
    // moves the images still to do.
    let mut images: Vec<(i32, Vec<u8>, bool)> = crate::with_active_editor(|editor| {
        image_positions(editor)
            .into_iter()
            .filter(|p| editor.picture_purpose_at(*p) != scanmaster_core::picture_purpose::Purpose::Decorative)
            .filter_map(|p| editor.image_at(p).map(|i| (p, i.bytes, !i.alt_text.as_deref().unwrap_or("").trim().is_empty())))
            .collect()
    })
    .unwrap_or_default();
    if images.is_empty() {
        return message(hwnd, "This document has no images.");
    }
    let image_count = images.len();
    if only_missing {
        images.retain(|i| !i.2);
        if images.is_empty() {
            return message(hwnd, "Every image already has alt text. Clear \"Only images without alt text\" to describe them again.");
        }
    }
    if !crate::send_review::confirm(hwnd, &format!("{} picture(s) from this document", images.len()), vec![crate::send_review::ai(&configured)]) {
        return;
    }
    images.sort_by_key(|i| std::cmp::Reverse(i.0));

    RUN.with(|r| {
        *r.borrow_mut() = Run {
            jobs: images.iter().map(|(p, b, had)| Job { position: *p, fingerprint: fingerprint(b), had_alt: *had }).collect(),
            length: Some(length),
            provider: format!("{} ({})", configured.provider_name, configured.cfg.model),
            image_count,
            ..Default::default()
        }
    });
    let total = images.len();
    RUNNING.with(|c| c.set(true));
    CANCEL.store(false, Ordering::SeqCst);
    PENDING.lock().unwrap().clear();
    framework::set_enabled(hwnd, ID_START, false);
    set(hwnd, ID_CLOSE, "&Stop");
    set(hwnd, ID_STATUS, &format!("Describing {total} image(s) with {} {}: working out each one's type first…", configured.provider_name, configured.cfg.model));

    let hwnd_raw = hwnd.0 as usize;
    let pictures: Vec<Vec<u8>> = images.into_iter().map(|i| i.1).collect();
    std::thread::spawn(move || {
        let post = |msg: u32| unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        };
        let descriptions = crate::ai_describe::descriptions();
        let mut succeeded = 0;
        for (index, picture) in pictures.iter().enumerate() {
            if CANCEL.load(Ordering::SeqCst) {
                break;
            }
            let result = crate::ai_describe::describe(&configured, &descriptions, picture, None, length, &extra).map(|(_, text)| text);
            let failed = result.is_err();
            succeeded += usize::from(!failed);
            PENDING.lock().unwrap().push((index, result));
            post(WM_ONE_DONE);
            // A first failure (no key, model can't see images, server down)
            // would fail every image the same way: stop there.
            if failed && succeeded == 0 {
                break;
            }
        }
        post(WM_ALL_DONE);
    });
}

/// Finds a job's image now: where it was, or wherever its picture moved.
fn locate(editor: &dyn crate::editor_backend::EditorBackend, job: &Job, image_count: usize) -> Option<i32> {
    let matches = |p: i32| editor.image_at(p).is_some_and(|i| fingerprint(&i.bytes) == job.fingerprint);
    if matches(job.position) {
        return Some(job.position);
    }
    if let Some(p) = image_positions(editor).into_iter().find(|p| matches(*p)) {
        return Some(p);
    }
    // The editor hands back an image's bytes in another encoding once it has
    // drawn the picture (the original file before, a PNG after), so the
    // fingerprint no longer matches although it is the same image: when no
    // image has come or gone, the picture is still where it was.
    (image_positions(editor).len() == image_count && editor.image_at(job.position).is_some()).then_some(job.position)
}

fn apply_pending(hwnd: HWND) {
    let items: Vec<_> = std::mem::take(&mut *PENDING.lock().unwrap());
    for (index, result) in items {
        RUN.with(|r| {
            let mut run = r.borrow_mut();
            let text = match result {
                Ok(t) if !t.trim().is_empty() => t,
                Ok(_) => {
                    run.failed += 1;
                    return;
                }
                Err(e) => {
                    run.failed += 1;
                    run.first_error.get_or_insert(e);
                    return;
                }
            };
            let Some(job) = run.jobs.get(index) else { return };
            let length = run.length.unwrap_or(Length::Short);
            let image_count = run.image_count;
            let applied = crate::with_active_editor(|editor| {
                let position = locate(editor, job, image_count)?;
                if length == Length::Short {
                    return Some(editor.set_image_alt_text_at(position, text.trim()));
                }
                if !job.had_alt {
                    editor.set_image_alt_text_at(position, "Described in the text after the image.");
                }
                // Insert after the image's paragraph, then put the caret back
                // where it was (moved along if the text went in before it).
                let caret = editor.selection();
                let before = editor.document_length();
                editor.set_selection(crate::editor_backend::SelectionRange { start: position, end: position });
                let inserted = crate::char_styles::insert_image_description(editor, &super::describe_image::long_description_html(&text));
                let grown = editor.document_length() - before;
                let shift = |p: i32| if p > position { p + grown } else { p };
                editor.set_selection(crate::editor_backend::SelectionRange { start: shift(caret.start), end: shift(caret.end) });
                Some(inserted)
            })
            .flatten();
            if applied == Some(true) {
                run.done += 1;
            } else {
                run.failed += 1;
                run.first_error.get_or_insert_with(|| "an image was no longer in the document".to_string());
            }
        });
    }
    RUN.with(|r| {
        let run = r.borrow();
        let finished = run.done + run.failed;
        set(hwnd, ID_STATUS, &format!("Described {} of {} image(s) with {}{}…", run.done, run.jobs.len(), run.provider, if run.failed > 0 { format!(" ({finished} tried, {} failed)", run.failed) } else { String::new() }));
    });
}

fn on_all_done(hwnd: HWND) {
    apply_pending(hwnd);
    RUNNING.with(|c| c.set(false));
    framework::set_enabled(hwnd, ID_START, true);
    set(hwnd, ID_CLOSE, "Close");
    let summary = RUN.with(|r| {
        let run = r.borrow();
        let total = run.jobs.len();
        let kind = if run.length == Some(Length::Long) { "Long descriptions were added after" } else { "Alt text was set on" };
        let mut s = if run.done == 0 {
            "No image was described.".to_string()
        } else {
            format!("{kind} {} of {total} image(s).", run.done)
        };
        if CANCEL.load(Ordering::SeqCst) && run.done + run.failed < total {
            s.push_str(" Stopped before the rest.");
        }
        if let Some(e) = &run.first_error {
            s.push_str(&format!(" Problem: {e}"));
        }
        if run.done > 0 {
            crate::with_active_editor(|e| e.mark_dirty());
        }
        s
    });
    if !DIALOG.with(Cell::get).is_some_and(|d| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(d).as_bool() }) {
        return;
    }
    framework::focus_control(hwnd, ID_START);
    message(hwnd, &summary);
}

fn close(hwnd: HWND) {
    if RUNNING.with(Cell::get) {
        // Stop after the image being described; the done ones stay.
        CANCEL.store(true, Ordering::SeqCst);
        set(hwnd, ID_STATUS, "Stopping after the image being described…");
        return;
    }
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            close(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_START => start(hwnd),
                ID_CLOSE => close(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_ONE_DONE => {
            apply_pending(hwnd);
            LRESULT(0)
        }
        WM_ALL_DONE => {
            on_all_done(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
