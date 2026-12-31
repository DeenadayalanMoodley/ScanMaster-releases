//! Insert › Equation (and editing the equation at the cursor): the equation is typed in one of two
//! formats, chosen with the radio buttons - LaTeX (`x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}`; plain text
//! such as `x^2 + y^2 = z^2` is LaTeX too) or Word's linear format, UnicodeMath (`x=(-b±√(b^2-4ac))/2a`) -
//! and becomes MathML. "Spoken as" shows how MathCAT will read it, updated while typing, so it can be
//! checked by ear before it goes into the document.
//!
//! An equation can always be shown as linear text, so one that came from another document (which has no
//! LaTeX) opens in the linear format. LaTeX can be turned into linear text but not the other way, so
//! switching back to LaTeX after changing the linear text clears the LaTeX box (and says so).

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
pub(crate) const EQ_ID_FORMAT_LATEX: i32 = 4455;
pub(crate) const EQ_ID_FORMAT_LINEAR: i32 = 4456;
pub(crate) const EQ_ID_LABEL: i32 = 4457;
pub(crate) const EQ_ID_OK: i32 = 1; // IDOK
pub(crate) const EQ_ID_CANCEL: i32 = 2; // IDCANCEL

const EN_CHANGE: usize = 0x0300;
const BN_CLICKED: usize = 0;
const WS_GROUP: u32 = 0x0002_0000;

const LABEL_LATEX: &str = "&Equation (LaTeX, for example x^2 + \\frac{a}{b}):";
const LABEL_LINEAR: &str = "&Equation (linear, as in Word, for example x^2 + a/b):";
const FORMAT_PREFERENCE: &str = "prefs.math_input_format";

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The equation being changed (its range in the document), if any.
    static EDITING: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
    /// What the box held in each format: (LaTeX, linear). The box shows the one of the format chosen.
    static TEXTS: std::cell::RefCell<(String, String)> = const { std::cell::RefCell::new((String::new(), String::new())) };
    /// Whether the linear text was changed since it was last made from the LaTeX.
    static LINEAR_EDITED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set while the dialog itself fills the box, so that is not taken for typing.
    static FILLING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn is_linear(hwnd: HWND) -> bool {
    unsafe { GetDlgItem(Some(hwnd), EQ_ID_FORMAT_LINEAR) }.map(framework::is_checked).unwrap_or(false)
}

/// Opens the dialog: for the equation at the cursor if there is one, else for a new equation.
pub(crate) fn show_equation_dialog(owner: HWND) {
    let at_caret = crate::with_active_editor(|editor| {
        let sel = editor.selection();
        let range = editor.math_ranges().into_iter().find(|&(s, e)| s <= sel.start && sel.start < e && sel.end <= e)?;
        Some((range, editor.math_at(range.0)?))
    })
    .flatten();
    let hwnd = ensure_dialog(owner);
    EDITING.with(|c| c.set(at_caret.as_ref().map(|(r, _)| *r)));
    let (title, display, note, linear_format, latex, linear) = match &at_caret {
        Some((_, mathml)) => {
            let latex = scanmaster_core::math::latex_of(mathml);
            let linear = scanmaster_core::unicodemath_parse::unicodemath_of(mathml)
                .or_else(|| scanmaster_core::unicodemath::mathml_to_unicodemath(mathml))
                .unwrap_or_default();
            let note = if latex.is_some() { "" } else { "This equation has no LaTeX (it came from another document or was typed in the linear format), so it is shown as linear text." };
            ("Edit Equation", scanmaster_core::math::is_display(mathml), note, latex.is_none(), latex.unwrap_or_default(), linear)
        }
        None => {
            let linear_format = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(FORMAT_PREFERENCE)).as_deref() == Some("linear");
            ("Insert Equation", false, "", linear_format, String::new(), String::new())
        }
    };
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(framework::to_wide(title).as_ptr()));
    }
    TEXTS.with(|t| *t.borrow_mut() = (latex.clone(), linear.clone()));
    LINEAR_EDITED.with(|c| c.set(false));
    show_format(hwnd, linear_format, if linear_format { &linear } else { &latex });
    set_text(hwnd, EQ_ID_NOTE, note);
    if let Ok(check) = unsafe { GetDlgItem(Some(hwnd), EQ_ID_DISPLAY) } {
        framework::set_checked(check, display);
    }
    update_spoken(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, EQ_ID_LATEX);
}

/// Chooses the format (radio buttons and the box's label) and puts `text` in the box.
fn show_format(hwnd: HWND, linear: bool, text: &str) {
    TEXTS_FORMAT_IS_LINEAR.with(|c| c.set(linear));
    for (id, on) in [(EQ_ID_FORMAT_LATEX, !linear), (EQ_ID_FORMAT_LINEAR, linear)] {
        if let Ok(radio) = unsafe { GetDlgItem(Some(hwnd), id) } {
            framework::set_checked(radio, on);
        }
    }
    set_text(hwnd, EQ_ID_LABEL, if linear { LABEL_LINEAR } else { LABEL_LATEX });
    FILLING.with(|c| c.set(true));
    set_text(hwnd, EQ_ID_LATEX, text);
    FILLING.with(|c| c.set(false));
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
                380,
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
        // The format, as a pair of radio buttons named by the label before them.
        framework::control(hwnd, instance, &st, "Type the equation as:", 0, 12, 12, 150, 18, 0);
        framework::control(hwnd, instance, &bt, "&LaTeX", framework::RADIO_STYLE | WS_GROUP, 170, 10, 80, 22, EQ_ID_FORMAT_LATEX);
        framework::control(hwnd, instance, &bt, "Linear (as in &Word)", framework::RADIO_STYLE, 256, 10, 200, 22, EQ_ID_FORMAT_LINEAR);
        framework::control(hwnd, instance, &st, LABEL_LATEX, 0, 12, 42, 480, 18, EQ_ID_LABEL);
        framework::control(hwnd, instance, &ed, "", framework::EDIT_STYLE, 12, 62, 480, 24, EQ_ID_LATEX);
        framework::control(hwnd, instance, &bt, "&Display equation (on a line of its own)", framework::CHECKBOX_STYLE, 12, 94, 480, 22, EQ_ID_DISPLAY);
        framework::control(hwnd, instance, &st, "&Spoken as:", 0, 12, 124, 480, 18, 0);
        framework::control(hwnd, instance, &ed, "", framework::MULTILINE_READONLY_STYLE, 12, 144, 480, 96, EQ_ID_SPOKEN);
        framework::control(hwnd, instance, &st, "", 0, 12, 246, 480, 36, EQ_ID_NOTE);
        framework::control(hwnd, instance, &bt, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 286, 288, 100, 24, EQ_ID_OK);
        framework::control(hwnd, instance, &bt, "Cancel", framework::PUSHBUTTON_STYLE, 392, 288, 100, 24, EQ_ID_CANCEL);
        framework::apply_dialog_font(hwnd);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

/// MathML for what is typed, in the format chosen, or why it can't be made.
fn current_mathml(hwnd: HWND) -> Result<String, String> {
    let text = get_text(hwnd, EQ_ID_LATEX);
    let display = unsafe { GetDlgItem(Some(hwnd), EQ_ID_DISPLAY) }.map(framework::is_checked).unwrap_or(false);
    if is_linear(hwnd) {
        scanmaster_core::unicodemath_parse::unicodemath_to_mathml(&text, display)
    } else {
        scanmaster_core::math::latex_to_mathml(&text, display)
    }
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

/// The box was typed in: remembered for the format it is in.
fn typed(hwnd: HWND) {
    if FILLING.with(|c| c.get()) {
        return;
    }
    let text = get_text(hwnd, EQ_ID_LATEX);
    if is_linear(hwnd) {
        TEXTS.with(|t| t.borrow_mut().1 = text);
        LINEAR_EDITED.with(|c| c.set(true));
    } else {
        TEXTS.with(|t| t.borrow_mut().0 = text);
    }
    update_spoken(hwnd);
}

/// A radio button was chosen: the box changes to the other format.
fn format_chosen(hwnd: HWND, linear: bool) {
    if linear == TEXTS_FORMAT_IS_LINEAR.with(|c| c.get()) {
        return;
    }
    TEXTS_FORMAT_IS_LINEAR.with(|c| c.set(linear));
    let (latex, current_linear) = TEXTS.with(|t| t.borrow().clone());
    let mut note = String::new();
    let text = if linear {
        // LaTeX can always be made linear (when it is complete).
        if latex.trim().is_empty() {
            current_linear
        } else {
            match scanmaster_core::math::latex_to_mathml(&latex, false).ok().and_then(|m| scanmaster_core::unicodemath::mathml_to_unicodemath(&m)) {
                Some(converted) => {
                    TEXTS.with(|t| t.borrow_mut().1 = converted.clone());
                    LINEAR_EDITED.with(|c| c.set(false));
                    converted
                }
                None => {
                    note = "The LaTeX is not a complete equation yet, so it could not be turned into linear text.".into();
                    current_linear
                }
            }
        }
    } else if LINEAR_EDITED.with(|c| c.get()) && !current_linear.trim().is_empty() {
        // Linear text can't be turned back into LaTeX, and the LaTeX no longer matches it.
        TEXTS.with(|t| t.borrow_mut().0 = String::new());
        note = "LaTeX can't be made from linear text, so the LaTeX box is empty. Type the equation again in LaTeX, or go on in the linear format.".into();
        String::new()
    } else {
        latex
    };
    show_format(hwnd, linear, &text);
    set_text(hwnd, EQ_ID_NOTE, &note);
    update_spoken(hwnd);
    framework::focus_control(hwnd, EQ_ID_LATEX);
}

thread_local! {
    /// The format the box is in now (the radio buttons say the same; this is what a click is compared with).
    static TEXTS_FORMAT_IS_LINEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(FORMAT_PREFERENCE, if is_linear(hwnd) { "linear" } else { "latex" });
    }
    let editing = EDITING.with(|c| c.take());
    framework::hide_dialog(hwnd);
    crate::with_active_editor(|editor| {
        if let Some((start, end)) = editing {
            editor.set_selection(crate::editor_backend::SelectionRange { start, end });
        }
        editor.insert_math(&mathml, &text);
        if crate::typeset_equations::enabled() {
            crate::typeset_equations::refresh_pictures(editor);
        }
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
                EQ_ID_LATEX if code == EN_CHANGE => typed(hwnd),
                EQ_ID_DISPLAY => update_spoken(hwnd),
                EQ_ID_FORMAT_LATEX if code == BN_CLICKED => format_chosen(hwnd, false),
                EQ_ID_FORMAT_LINEAR if code == BN_CLICKED => format_chosen(hwnd, true),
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
