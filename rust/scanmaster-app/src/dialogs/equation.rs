//! Insert › Equation (and editing the equation at the cursor): the equation
//! is typed as LaTeX (`x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}`; plain text
//! such as `x^2 + y^2 = z^2` is LaTeX too) and becomes MathML. "Spoken as"
//! shows how MathCAT will read it, updated while typing, so it can be
//! checked by ear before it goes into the document.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SetWindowTextW,
    ShowWindow, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW,
    WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterEquationDialogClass";

pub(crate) const EQ_ID_LATEX: i32 = 4451;
pub(crate) const EQ_ID_DISPLAY: i32 = 4452;
pub(crate) const EQ_ID_SPOKEN: i32 = 4453;
pub(crate) const EQ_ID_NOTE: i32 = 4454;
pub(crate) const EQ_ID_OK: i32 = 1; // IDOK
pub(crate) const EQ_ID_CANCEL: i32 = 2; // IDCANCEL

const EN_CHANGE: usize = 0x0300;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The equation being changed (its range in the document), if any.
    static EDITING: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// Opens the dialog: for the equation at the cursor if there is one, else
/// for a new equation.
pub(crate) fn show_equation_dialog(owner: HWND) {
    let at_caret = crate::with_active_editor(|editor| {
        let sel = editor.selection();
        let range = editor.math_ranges().into_iter().find(|&(s, e)| s <= sel.start && sel.start < e && sel.end <= e)?;
        Some((range, editor.math_at(range.0)?))
    })
    .flatten();
    let hwnd = ensure_dialog(owner);
    EDITING.with(|c| c.set(at_caret.as_ref().map(|(r, _)| *r)));
    let (title, latex, display, note) = match &at_caret {
        Some((_, mathml)) => {
            let latex = scanmaster_core::math::latex_of(mathml);
            let note = if latex.is_some() {
                ""
            } else {
                "This equation came from another document, so its LaTeX isn't known. Type it again to replace it."
            };
            ("Edit Equation", latex.unwrap_or_default(), scanmaster_core::math::is_display(mathml), note)
        }
        None => ("Insert Equation", String::new(), false, ""),
    };
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(framework::to_wide(title).as_ptr()));
    }
    set_text(hwnd, EQ_ID_LATEX, &latex);
    set_text(hwnd, EQ_ID_NOTE, note);
    if let Ok(check) = unsafe { GetDlgItem(Some(hwnd), EQ_ID_DISPLAY) } {
        framework::set_checked(check, display);
    }
    update_spoken(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_equation_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog(owner: HWND) -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(equation_wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let title_w = framework::to_wide("Insert Equation");
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                520,
                330,
                Some(owner),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(equation) failed")
        };
        let st = framework::to_wide("STATIC");
        let ed = framework::to_wide("EDIT");
        let bt = framework::to_wide("BUTTON");
        framework::control(hwnd, instance, &st, "&Equation (LaTeX, for example x^2 + \\frac{a}{b}):", 0, 12, 12, 480, 18, 0);
        framework::control(hwnd, instance, &ed, "", framework::EDIT_STYLE, 12, 32, 480, 24, EQ_ID_LATEX);
        framework::control(hwnd, instance, &bt, "&Display equation (on a line of its own)", framework::CHECKBOX_STYLE, 12, 64, 480, 22, EQ_ID_DISPLAY);
        framework::control(hwnd, instance, &st, "&Spoken as:", 0, 12, 94, 480, 18, 0);
        framework::control(hwnd, instance, &ed, "", framework::MULTILINE_READONLY_STYLE, 12, 114, 480, 96, EQ_ID_SPOKEN);
        framework::control(hwnd, instance, &st, "", 0, 12, 216, 480, 36, EQ_ID_NOTE);
        framework::control(hwnd, instance, &bt, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 286, 258, 100, 24, EQ_ID_OK);
        framework::control(hwnd, instance, &bt, "Cancel", framework::PUSHBUTTON_STYLE, 392, 258, 100, 24, EQ_ID_CANCEL);
        framework::apply_dialog_font(hwnd);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

/// MathML for what is typed, or why it can't be made.
fn current_mathml(hwnd: HWND) -> Result<String, String> {
    let latex = get_text(hwnd, EQ_ID_LATEX);
    let display = unsafe { GetDlgItem(Some(hwnd), EQ_ID_DISPLAY) }.map(framework::is_checked).unwrap_or(false);
    scanmaster_core::math::latex_to_mathml(&latex, display)
}

fn update_spoken(hwnd: HWND) {
    let text = if get_text(hwnd, EQ_ID_LATEX).trim().is_empty() {
        String::new()
    } else {
        match current_mathml(hwnd).and_then(|m| crate::math_speech::speak(&m)) {
            Ok(spoken) => spoken,
            Err(e) => format!("Not a complete equation yet: {e}"),
        }
    };
    set_text(hwnd, EQ_ID_SPOKEN, &text);
}

fn insert(hwnd: HWND) {
    let mathml = match current_mathml(hwnd) {
        Ok(m) => m,
        Err(e) => {
            framework::focus_control(hwnd, EQ_ID_LATEX);
            let _ = crate::show_message_box(hwnd, &format!("The equation can't be used: {e}"), "Equation");
            return;
        }
    };
    let text = scanmaster_core::math::mathml_to_linear(&mathml).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| get_text(hwnd, EQ_ID_LATEX));
    let editing = EDITING.with(|c| c.take());
    framework::hide_dialog(hwnd);
    crate::with_active_editor(|editor| {
        if let Some((start, end)) = editing {
            editor.set_selection(crate::editor_backend::SelectionRange { start, end });
        }
        editor.insert_math(&mathml, &text);
        editor.mark_dirty();
    });
    // Said back, so it can be checked.
    if let Ok(spoken) = crate::math_speech::speak(&mathml) {
        crate::announce_for_screen_reader(format!("Equation {}: {spoken}", if editing.is_some() { "changed" } else { "inserted" }));
    }
}

unsafe extern "system" fn equation_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = (wparam.0 >> 16) & 0xFFFF;
            match id {
                EQ_ID_CANCEL => framework::hide_dialog(hwnd),
                EQ_ID_OK => insert(hwnd),
                EQ_ID_LATEX if code == EN_CHANGE => update_spoken(hwnd),
                EQ_ID_DISPLAY => update_spoken(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe { GetDlgItem(Some(hwnd), id) }.map(framework::get_control_text).unwrap_or_default()
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    if let Ok(child) = unsafe { GetDlgItem(Some(hwnd), id) } {
        framework::set_control_text(child, text);
    }
}
