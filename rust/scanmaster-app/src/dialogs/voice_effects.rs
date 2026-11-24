//! Voice Effects picker - a small modal sub-dialog opened from Speech
//! Settings ("Voice Effects…" on the Profile row, "Element Effects…" on
//! the Document Elements tab). For each of the eight effects in
//! `scanmaster_core::audio_effects` it offers one combo box: Off, or one
//! of the named presets made in Preferences > Effect Presets. Effect
//! settings themselves are only edited there.
//!
//! A voice stores the chosen preset's settings, so the combo shows the
//! preset whose settings match; settings that match no preset (made
//! before presets existed, or whose preset was deleted)
//! show as "Custom" and are kept unless another choice is made.
//! `show_voice_effects_dialog` returns the chosen settings on OK or
//! `None` on Cancel/Escape.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, RegisterClassW, SendMessageW, ShowWindow,
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW,
    WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::audio_effects::VoiceEffectSettings;

use super::framework;
use crate::effect_presets;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterVoiceEffectsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Voice Effects";

/// One combo per effect, in `effect_presets::ALL` order (4700..=4707);
/// their labels are 4710..=4717.
const VE_ID_COMBO0: i32 = 4700;
const VE_ID_LABEL0: i32 = 4710;
const VE_ID_NOTE: i32 = 4720;
const VE_ID_OK_BTN: i32 = 1;
const VE_ID_CLOSE_BTN: i32 = 2;

/// Combo labels, with their access keys.
const LABELS: [&str; 8] = ["&Reverb:", "E&cho:", "C&ompression:", "C&horus:", "&Distortion:", "&Flanger:", "&Gargle:", "E&qualizer:"];

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static RESULT: std::cell::RefCell<Option<VoiceEffectSettings>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Per effect, the settings behind each combo item (None = Off).
    static CHOICES: std::cell::RefCell<Vec<Vec<Option<Vec<f32>>>>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Speaks the sample with the effects chosen so far, whenever a choice changes.
    static PREVIEW: std::cell::RefCell<Option<std::rc::Rc<dyn Fn(VoiceEffectSettings)>>> = const { std::cell::RefCell::new(None) };
    static SEED: std::cell::Cell<VoiceEffectSettings> = std::cell::Cell::new(VoiceEffectSettings::default());
}

/// Shows the picker for `current`, pumping messages until OK (returning
/// the chosen settings) or Cancel/Escape (`None`).
pub(crate) fn show_voice_effects_dialog(hwnd_owner: HWND, current: &VoiceEffectSettings, preview: std::rc::Rc<dyn Fn(VoiceEffectSettings)>) -> Option<VoiceEffectSettings> {
    PREVIEW.with(|p| *p.borrow_mut() = Some(preview));
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // The window is made once and reused: give it to this owner, so closing
    // it goes back to the window it was opened from.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowLongPtrW, GWLP_HWNDPARENT};
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, hwnd_owner.0 as isize);
    }
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    SEED.with(|c| c.set(*current));
    fill_combos(hwnd, current);

    unsafe {
        framework::place_dialog(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, TranslateMessage, DispatchMessageW, MSG};
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let _ = EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = EnableWindow(hwnd_owner, true);
        framework::hide_dialog(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 430, 420,
                OWNER_HWND.with(|c| *c.borrow()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(voice effects) failed")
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
    let static_class = framework::to_wide("STATIC");
    let combobox_class = framework::to_wide("COMBOBOX");
    let button_class = framework::to_wide("BUTTON");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x00200000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let mut y = 14;
    for (i, label) in LABELS.iter().enumerate() {
        let i = i as i32;
        framework::control(hwnd, instance, &static_class, label, 0, 16, y + 3, 100, 18, VE_ID_LABEL0 + i);
        framework::control(hwnd, instance, &combobox_class, "", combo_style, 120, y, 270, 240, VE_ID_COMBO0 + i);
        y += 32;
    }
    framework::control(
        hwnd, instance, &static_class,
        "Presets are made in Preferences > Effect Presets. Each choice is played.",
        0, 16, y + 4, 380, 18, VE_ID_NOTE,
    );
    y += 34;
    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 204, y, 90, 26, VE_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 300, y, 90, 26, VE_ID_CLOSE_BTN);
}

/// Fills each effect's combo with Off, its presets and (when the current
/// settings match none) Custom, selecting what `current` uses.
fn fill_combos(hwnd: HWND, current: &VoiceEffectSettings) {
    let db = crate::preferences_db_for_dialogs();
    let mut all_choices = Vec::new();
    for (i, kind) in effect_presets::ALL.into_iter().enumerate() {
        let presets = db.as_ref().map(|db| effect_presets::list(db, kind)).unwrap_or_default();
        let current_values = kind.values_in(current);
        let mut items: Vec<String> = vec!["Off".to_string()];
        let mut choices: Vec<Option<Vec<f32>>> = vec![None];
        let mut selected = 0usize;
        for (name, values) in presets {
            if selected == 0 && current_values.as_deref().is_some_and(|c| effect_presets::same(c, &values)) {
                selected = items.len();
            }
            items.push(name);
            choices.push(Some(values));
        }
        if let (Some(values), 0) = (&current_values, selected) {
            selected = items.len();
            items.push("Custom (no matching preset)".to_string());
            choices.push(Some(values.clone()));
        }
        unsafe {
            if let Ok(combo) = GetDlgItem(Some(hwnd), VE_ID_COMBO0 + i as i32) {
                let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
                for item in &items {
                    let wide = framework::to_wide(item);
                    let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                }
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selected)), None);
            }
        }
        all_choices.push(choices);
    }
    CHOICES.with(|c| *c.borrow_mut() = all_choices);
}

/// The settings the combos stand at now.
fn chosen(hwnd: HWND) -> VoiceEffectSettings {
    let mut s = SEED.with(std::cell::Cell::get);
    CHOICES.with(|c| {
        let choices = c.borrow();
        for (i, kind) in effect_presets::ALL.into_iter().enumerate() {
            let sel = unsafe {
                GetDlgItem(Some(hwnd), VE_ID_COMBO0 + i as i32).map_or(-1, |combo| SendMessageW(combo, CB_GETCURSEL, None, None).0)
            };
            if sel < 0 {
                continue;
            }
            if let Some(choice) = choices.get(i).and_then(|v| v.get(sel as usize)) {
                kind.set_in(&mut s, choice.as_deref());
            }
        }
    });
    s
}

fn do_ok(hwnd: HWND) {
    let s = chosen(hwnd);
    RESULT.with(|c| *c.borrow_mut() = Some(s));
    DONE.with(|c| c.set(true));
}

/// A combo was changed: the sample is spoken with the effects as they now stand.
fn preview(hwnd: HWND) {
    let s = chosen(hwnd);
    if let Some(f) = PREVIEW.with(|p| p.borrow().clone()) {
        f(s);
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match id {
                VE_ID_CLOSE_BTN => DONE.with(|c| c.set(true)),
                VE_ID_OK_BTN => do_ok(hwnd),
                // CBN_SELCHANGE on one of the effect combos
                i if notify == 1 && (VE_ID_COMBO0..VE_ID_COMBO0 + 8).contains(&i) => preview(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
