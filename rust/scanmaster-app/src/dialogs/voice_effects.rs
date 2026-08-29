//! Voice Effects editor - a small modal sub-dialog for configuring the 8
//! DSP effects in `scanmaster_core::audio_effects` (reverb, echo,
//! compression, chorus, distortion, flanger, gargle, 3-band EQ).
//!
//! Real gap closed here (user-reported: "add the effects to the speech
//! settings dialog"): `VoiceEffectSettings`/`effects_json` already existed
//! in the DB schema and `WasapiSession::set_effects` already existed to
//! apply a built chain during playback, but nothing anywhere ever let a
//! user configure one - `speech_settings.rs` always wrote
//! `effects_json: None` when saving a profile or an element style. This
//! dialog is opened from both places (a "Voice Effects…" button on the
//! Profile row and an "Element Effects…" button on the Document Elements
//! tab) via `show_voice_effects_dialog`, seeded with whatever
//! `VoiceEffectSettings` the caller already has, returning the edited
//! settings on OK or `None` on Cancel/Escape - same modal-pump pattern
//! `dialogs::audio_export::show_audio_export_dialog` already established
//! for a one-shot options picker.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::audio_effects::{
    ChorusParams, CompressionParams, DistortionParams, EchoParams, EqualizerParams,
    FlangerParams, GargleParams, ReverbParams, VoiceEffectSettings,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterVoiceEffectsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Voice Effects";

// Reverb
const VE_ID_REVERB_CHECK: i32 = 4700;
const VE_ID_REVERB_MIX: i32 = 4701;
const VE_ID_REVERB_ROOM: i32 = 4702;
// Echo
const VE_ID_ECHO_CHECK: i32 = 4703;
const VE_ID_ECHO_DELAY: i32 = 4704;
const VE_ID_ECHO_FEEDBACK: i32 = 4705;
const VE_ID_ECHO_MIX: i32 = 4706;
// Compression
const VE_ID_COMP_CHECK: i32 = 4707;
const VE_ID_COMP_THRESHOLD: i32 = 4708;
const VE_ID_COMP_RATIO: i32 = 4709;
// Chorus
const VE_ID_CHORUS_CHECK: i32 = 4710;
const VE_ID_CHORUS_MIX: i32 = 4711;
const VE_ID_CHORUS_DEPTH: i32 = 4712;
const VE_ID_CHORUS_RATE: i32 = 4713;
const VE_ID_CHORUS_FEEDBACK: i32 = 4714;
// Distortion
const VE_ID_DIST_CHECK: i32 = 4715;
const VE_ID_DIST_GAIN: i32 = 4716;
const VE_ID_DIST_EDGE: i32 = 4717;
// Flanger
const VE_ID_FLANGER_CHECK: i32 = 4718;
const VE_ID_FLANGER_MIX: i32 = 4719;
const VE_ID_FLANGER_DEPTH: i32 = 4720;
const VE_ID_FLANGER_RATE: i32 = 4721;
const VE_ID_FLANGER_FEEDBACK: i32 = 4722;
// Gargle
const VE_ID_GARGLE_CHECK: i32 = 4723;
const VE_ID_GARGLE_RATE: i32 = 4724;
const VE_ID_GARGLE_SQUARE: i32 = 4725;
// Equalizer
const VE_ID_EQ_CHECK: i32 = 4726;
const VE_ID_EQ_BASS: i32 = 4727;
const VE_ID_EQ_MID: i32 = 4728;
const VE_ID_EQ_TREBLE: i32 = 4729;

const VE_ID_OK_BTN: i32 = 1;
const VE_ID_CLOSE_BTN: i32 = 2;

const CHECKBOX_STYLE: u32 = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* BS_AUTOCHECKBOX */;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static RESULT: std::cell::RefCell<Option<VoiceEffectSettings>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Shows the editor seeded with `current`, pumping messages until OK (in
/// which case the edited `VoiceEffectSettings` is returned) or Cancel/
/// Escape (`None`) - same blocking-modal technique
/// `audio_export::show_audio_export_dialog` uses.
pub(crate) fn show_voice_effects_dialog(hwnd_owner: HWND, current: &VoiceEffectSettings) -> Option<VoiceEffectSettings> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    load_settings(hwnd, current);

    unsafe {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 750, 380,
                OWNER_HWND.with(|c| c.borrow().clone()),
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

/// One field's static label + edit box, at `(x, y)` in a row.
fn field(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, static_class: &[u16], edit_class: &[u16], x: i32, y: i32, label: &str, edit_id: i32) {
    framework::control(hwnd, instance, static_class, label, 0, x, y + 3, 78, 18, 0);
    framework::control(hwnd, instance, edit_class, "0", framework::EDIT_STYLE, x + 80, y, 50, 22, edit_id);
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    const ROW_H: i32 = 34;
    const CHECK_X: i32 = 12;
    const CHECK_W: i32 = 130;
    const COL_X: [i32; 4] = [150, 290, 430, 570];

    let mut y = 12;

    framework::control(hwnd, instance, &button_class, "Re&verb", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_REVERB_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Mix (0-1):", VE_ID_REVERB_MIX);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Room (0-1):", VE_ID_REVERB_ROOM);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "&Echo", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_ECHO_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Delay (ms):", VE_ID_ECHO_DELAY);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Feedback:", VE_ID_ECHO_FEEDBACK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[2], y, "Mix (0-1):", VE_ID_ECHO_MIX);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "&Compression", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_COMP_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Threshold dB:", VE_ID_COMP_THRESHOLD);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Ratio:", VE_ID_COMP_RATIO);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "C&horus", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_CHORUS_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Mix (0-1):", VE_ID_CHORUS_MIX);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Depth (ms):", VE_ID_CHORUS_DEPTH);
    field(hwnd, instance, &static_class, &edit_class, COL_X[2], y, "Rate (Hz):", VE_ID_CHORUS_RATE);
    field(hwnd, instance, &static_class, &edit_class, COL_X[3], y, "Feedback:", VE_ID_CHORUS_FEEDBACK);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "&Distortion", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_DIST_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Gain dB:", VE_ID_DIST_GAIN);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Edge (0-100):", VE_ID_DIST_EDGE);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "Fl&anger", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_FLANGER_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Mix (0-1):", VE_ID_FLANGER_MIX);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Depth (ms):", VE_ID_FLANGER_DEPTH);
    field(hwnd, instance, &static_class, &edit_class, COL_X[2], y, "Rate (Hz):", VE_ID_FLANGER_RATE);
    field(hwnd, instance, &static_class, &edit_class, COL_X[3], y, "Feedback:", VE_ID_FLANGER_FEEDBACK);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "&Gargle", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_GARGLE_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Rate (Hz):", VE_ID_GARGLE_RATE);
    framework::control(hwnd, instance, &button_class, "S&quare wave", CHECKBOX_STYLE, COL_X[1], y, 130, 22, VE_ID_GARGLE_SQUARE);
    y += ROW_H;

    framework::control(hwnd, instance, &button_class, "E&qualizer", CHECKBOX_STYLE, CHECK_X, y, CHECK_W, 22, VE_ID_EQ_CHECK);
    field(hwnd, instance, &static_class, &edit_class, COL_X[0], y, "Bass dB:", VE_ID_EQ_BASS);
    field(hwnd, instance, &static_class, &edit_class, COL_X[1], y, "Mid dB:", VE_ID_EQ_MID);
    field(hwnd, instance, &static_class, &edit_class, COL_X[2], y, "Treble dB:", VE_ID_EQ_TREBLE);
    y += ROW_H + 10;

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 540, y, 90, 26, VE_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 636, y, 90, 26, VE_ID_CLOSE_BTN);
}

fn load_settings(hwnd: HWND, s: &VoiceEffectSettings) {
    let r = s.reverb.unwrap_or_default();
    set_checked(hwnd, VE_ID_REVERB_CHECK, s.reverb.is_some());
    set_text(hwnd, VE_ID_REVERB_MIX, &r.mix.to_string());
    set_text(hwnd, VE_ID_REVERB_ROOM, &r.room_size.to_string());

    let e = s.echo.unwrap_or_default();
    set_checked(hwnd, VE_ID_ECHO_CHECK, s.echo.is_some());
    set_text(hwnd, VE_ID_ECHO_DELAY, &e.delay_ms.to_string());
    set_text(hwnd, VE_ID_ECHO_FEEDBACK, &e.feedback.to_string());
    set_text(hwnd, VE_ID_ECHO_MIX, &e.mix.to_string());

    let c = s.compression.unwrap_or_default();
    set_checked(hwnd, VE_ID_COMP_CHECK, s.compression.is_some());
    set_text(hwnd, VE_ID_COMP_THRESHOLD, &c.threshold_db.to_string());
    set_text(hwnd, VE_ID_COMP_RATIO, &c.ratio.to_string());

    let ch = s.chorus.unwrap_or_default();
    set_checked(hwnd, VE_ID_CHORUS_CHECK, s.chorus.is_some());
    set_text(hwnd, VE_ID_CHORUS_MIX, &ch.mix.to_string());
    set_text(hwnd, VE_ID_CHORUS_DEPTH, &ch.depth_ms.to_string());
    set_text(hwnd, VE_ID_CHORUS_RATE, &ch.rate_hz.to_string());
    set_text(hwnd, VE_ID_CHORUS_FEEDBACK, &ch.feedback.to_string());

    let d = s.distortion.unwrap_or_default();
    set_checked(hwnd, VE_ID_DIST_CHECK, s.distortion.is_some());
    set_text(hwnd, VE_ID_DIST_GAIN, &d.gain_db.to_string());
    set_text(hwnd, VE_ID_DIST_EDGE, &d.edge.to_string());

    let f = s.flanger.unwrap_or_default();
    set_checked(hwnd, VE_ID_FLANGER_CHECK, s.flanger.is_some());
    set_text(hwnd, VE_ID_FLANGER_MIX, &f.mix.to_string());
    set_text(hwnd, VE_ID_FLANGER_DEPTH, &f.depth_ms.to_string());
    set_text(hwnd, VE_ID_FLANGER_RATE, &f.rate_hz.to_string());
    set_text(hwnd, VE_ID_FLANGER_FEEDBACK, &f.feedback.to_string());

    let g = s.gargle.unwrap_or_default();
    set_checked(hwnd, VE_ID_GARGLE_CHECK, s.gargle.is_some());
    set_text(hwnd, VE_ID_GARGLE_RATE, &g.rate_hz.to_string());
    set_checked(hwnd, VE_ID_GARGLE_SQUARE, g.square_wave);

    let eq = s.equalizer.unwrap_or_default();
    set_checked(hwnd, VE_ID_EQ_CHECK, s.equalizer.is_some());
    set_text(hwnd, VE_ID_EQ_BASS, &eq.bass_db.to_string());
    set_text(hwnd, VE_ID_EQ_MID, &eq.mid_db.to_string());
    set_text(hwnd, VE_ID_EQ_TREBLE, &eq.treble_db.to_string());
}

fn parse_f32(hwnd: HWND, id: i32, default: f32) -> f32 {
    get_text(hwnd, id).trim().parse::<f32>().unwrap_or(default)
}

fn do_ok(hwnd: HWND) {
    let mut s = VoiceEffectSettings::default();

    if is_checked(hwnd, VE_ID_REVERB_CHECK) {
        let d = ReverbParams::default();
        s.reverb = Some(ReverbParams {
            mix: parse_f32(hwnd, VE_ID_REVERB_MIX, d.mix),
            room_size: parse_f32(hwnd, VE_ID_REVERB_ROOM, d.room_size),
        });
    }
    if is_checked(hwnd, VE_ID_ECHO_CHECK) {
        let d = EchoParams::default();
        s.echo = Some(EchoParams {
            delay_ms: parse_f32(hwnd, VE_ID_ECHO_DELAY, d.delay_ms),
            feedback: parse_f32(hwnd, VE_ID_ECHO_FEEDBACK, d.feedback),
            mix: parse_f32(hwnd, VE_ID_ECHO_MIX, d.mix),
        });
    }
    if is_checked(hwnd, VE_ID_COMP_CHECK) {
        let d = CompressionParams::default();
        s.compression = Some(CompressionParams {
            threshold_db: parse_f32(hwnd, VE_ID_COMP_THRESHOLD, d.threshold_db),
            ratio: parse_f32(hwnd, VE_ID_COMP_RATIO, d.ratio),
        });
    }
    if is_checked(hwnd, VE_ID_CHORUS_CHECK) {
        let d = ChorusParams::default();
        s.chorus = Some(ChorusParams {
            mix: parse_f32(hwnd, VE_ID_CHORUS_MIX, d.mix),
            depth_ms: parse_f32(hwnd, VE_ID_CHORUS_DEPTH, d.depth_ms),
            rate_hz: parse_f32(hwnd, VE_ID_CHORUS_RATE, d.rate_hz),
            feedback: parse_f32(hwnd, VE_ID_CHORUS_FEEDBACK, d.feedback),
        });
    }
    if is_checked(hwnd, VE_ID_DIST_CHECK) {
        let d = DistortionParams::default();
        s.distortion = Some(DistortionParams {
            gain_db: parse_f32(hwnd, VE_ID_DIST_GAIN, d.gain_db),
            edge: parse_f32(hwnd, VE_ID_DIST_EDGE, d.edge),
        });
    }
    if is_checked(hwnd, VE_ID_FLANGER_CHECK) {
        let d = FlangerParams::default();
        s.flanger = Some(FlangerParams {
            mix: parse_f32(hwnd, VE_ID_FLANGER_MIX, d.mix),
            depth_ms: parse_f32(hwnd, VE_ID_FLANGER_DEPTH, d.depth_ms),
            rate_hz: parse_f32(hwnd, VE_ID_FLANGER_RATE, d.rate_hz),
            feedback: parse_f32(hwnd, VE_ID_FLANGER_FEEDBACK, d.feedback),
        });
    }
    if is_checked(hwnd, VE_ID_GARGLE_CHECK) {
        let d = GargleParams::default();
        s.gargle = Some(GargleParams {
            rate_hz: parse_f32(hwnd, VE_ID_GARGLE_RATE, d.rate_hz),
            square_wave: is_checked(hwnd, VE_ID_GARGLE_SQUARE),
        });
    }
    if is_checked(hwnd, VE_ID_EQ_CHECK) {
        s.equalizer = Some(EqualizerParams {
            bass_db: parse_f32(hwnd, VE_ID_EQ_BASS, 0.0),
            mid_db: parse_f32(hwnd, VE_ID_EQ_MID, 0.0),
            treble_db: parse_f32(hwnd, VE_ID_EQ_TREBLE, 0.0),
        });
    }

    RESULT.with(|c| *c.borrow_mut() = Some(s));
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { DONE.with(|c| c.set(true)); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                VE_ID_CLOSE_BTN => DONE.with(|c| c.set(true)),
                VE_ID_OK_BTN => do_ok(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn is_checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(child, BM_GETCHECK, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 == 1;
        }
    }
    false
}

fn set_checked(hwnd: HWND, id: i32, checked: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_SETCHECK};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(child, BM_SETCHECK, Some(windows::Win32::Foundation::WPARAM(if checked { 1 } else { 0 })), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
}
