//! Speech Settings dialog (Tier 1 item 3 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Tabbed dialog mirroring `SpeechSettingsDialog.xaml.cs`. The C#
//! version has 3 tabs: Voice, Pronunciation, Document Elements.
//! This Rust port implements the Voice tab with a TreeView of voices
//! (SAPI5 from `sapi5::list_voices`), Rate/Volume sliders, Test Voice
//! button, and chunk granularity combo; and the Pronunciation tab
//! (scope combo + list + Add/Edit/Delete, backed by the real
//! `preferences_db` pronunciation CRUD). Note: as in the C# app, the
//! pronunciation dictionary is persisted but not actually consulted
//! by any speech engine at synthesis time — that gap is pre-existing
//! in C# too, not introduced here, so it's out of scope for parity
//! work. The Document Elements tab (per-style speech profiles) is
//! still stubbed; it needs the larger per-style voice/rate mapping
//! feature tracked separately in things-to-do.md.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};
use windows::Win32::UI::Controls::HTREEITEM;

/// `TBM_GETPOS` is missing from the windows 0.62 crate; use the raw
/// message ID (1024). See Win32 docs for `TBM_GETPOS`.
const TBM_GETPOS: u32 = 1024;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSpeechSettingsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Speech Settings";

pub(crate) const SS_ID_VOICE_TREE: i32 = 4201;
pub(crate) const SS_ID_SELECTED_LABEL: i32 = 4202;
pub(crate) const SS_ID_RATE_SLIDER: i32 = 4203;
pub(crate) const SS_ID_RATE_LABEL: i32 = 4204;
pub(crate) const SS_ID_VOLUME_SLIDER: i32 = 4205;
pub(crate) const SS_ID_VOLUME_LABEL: i32 = 4206;
pub(crate) const SS_ID_TEST_BTN: i32 = 4207;
pub(crate) const SS_ID_CHUNK_COMBO: i32 = 4208;
pub(crate) const SS_ID_TAB_CTRL: i32 = 4209;
pub(crate) const SS_ID_SCOPE_COMBO: i32 = 4210;
pub(crate) const SS_ID_PRON_LIST: i32 = 4211;
pub(crate) const SS_ID_PRON_ADD_BTN: i32 = 4212;
pub(crate) const SS_ID_PRON_EDIT_BTN: i32 = 4213;
pub(crate) const SS_ID_PRON_DELETE_BTN: i32 = 4214;
pub(crate) const SS_ID_OK_BTN: i32 = 1;
pub(crate) const SS_ID_CLOSE_BTN: i32 = 2;

const PRON_SCOPES: [&str; 3] = ["global", "engine:SAPI5", "language:en-US"];

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static PRON_ENTRIES: std::cell::RefCell<Vec<crate::preferences_db::PronunciationEntry>> = const { std::cell::RefCell::new(Vec::new()) };
    static VOICE_GROUP: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static PRON_GROUP: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Real SAPI token IDs for the voices currently listed in
    /// `SS_ID_VOICE_TREE`, indexed to match `TVITEMW::lParam` on each tree
    /// row - see `populate_voices`'s own doc comment for the bug this
    /// fixes (the tree previously had no way to recover a voice's real ID
    /// from a selection, only its display text).
    static VOICE_IDS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_speech_settings_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_voices(hwnd);
    load_settings(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_speech_settings_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_speech_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 700, 560,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(speech settings) failed")
        };
        create_speech_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_speech_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(speech_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_speech_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let treeview_class = framework::to_wide("SysTreeView32");
    let combobox_class = framework::to_wide("COMBOBOX");
    let listbox_class = framework::to_wide("LISTBOX");
    let tab_class = framework::to_wide("SysTabControl32");
    // Real bug found via a live screenshot: the Rate/Volume sliders were
    // created as `&static_class` ("STATIC") with trackbar style bits
    // (TBS_HORZ/TBS_AUTOTICKS) applied - a plain STATIC control has no
    // idea what those bits mean, so they rendered as a blank line and
    // every `TBM_SETPOS`/`TBM_GETPOS` call elsewhere in this file was
    // silently a no-op against a control that was never really a
    // trackbar. `msctls_trackbar32` (registered at startup via
    // `InitCommonControlsEx`'s `ICC_BAR_CLASSES`, which covers trackbar
    // controls) is the real window class.
    let trackbar_class = framework::to_wide("msctls_trackbar32");

    // Tab strip
    let tab_ctrl = framework::control(hwnd, instance, &tab_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0,
        12, 8, 668, 452, SS_ID_TAB_CTRL);
    populate_tab_strip(tab_ctrl);

    let mut voice_group: Vec<HWND> = Vec::new();
    let mut pron_group: Vec<HWND> = Vec::new();

    // ── Voice tab ────────────────────────────────────────────────────
    voice_group.push(framework::control(hwnd, instance, &static_class, "&Voices:", 0, 24, 40, 300, 18, 0));
    voice_group.push(framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000 /* WS_VSCROLL */
            | 0x0001 /* TVS_HASBUTTONS */
            | 0x0002 /* TVS_HASLINES */
            | 0x0004 /* TVS_LINESATROOT */,
        24, 60, 330, 380, SS_ID_VOICE_TREE));

    // Right side: selected voice, sliders, test, chunk granularity
    voice_group.push(framework::control(hwnd, instance, &static_class, "No voice selected", 0, 366, 40, 330, 36, SS_ID_SELECTED_LABEL));

    // Rate slider
    voice_group.push(framework::control(hwnd, instance, &static_class, "&Rate:", 0, 366, 84, 40, 18, 0));
    // Real bug found via a static audit: real TBS_HORZ is 0x0000 (the
    // default - horizontal is what you get in the absence of TBS_VERT,
    // there's no dedicated bit to set), and real TBS_AUTOTICKS is 0x0001,
    // not 0x0010 (which is TBS_NOTICKS). The old flags accidentally set
    // AUTOTICKS's bit via the mislabeled "TBS_HORZ" AND NOTICKS's bit via
    // the mislabeled "TBS_AUTOTICKS" - the two contradict, and NOTICKS
    // wins, so these sliders never showed tick marks despite the code's
    // own evident intent.
    let rate_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* TBS_AUTOTICKS */,
        366, 104, 280, 24, SS_ID_RATE_SLIDER);
    voice_group.push(rate_slider);
    voice_group.push(framework::control(hwnd, instance, &static_class, "0", 0, 652, 104, 40, 18, SS_ID_RATE_LABEL));

    // Volume slider
    // "Volume:" label widened from 40px - too narrow for its own text,
    // clipped to "Volum" (found via the same live screenshot).
    voice_group.push(framework::control(hwnd, instance, &static_class, "Volu&me:", 0, 366, 134, 70, 18, 0));
    let volume_slider = framework::control(hwnd, instance, &trackbar_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* TBS_AUTOTICKS */,
        366, 154, 280, 24, SS_ID_VOLUME_SLIDER);
    voice_group.push(volume_slider);
    voice_group.push(framework::control(hwnd, instance, &static_class, "100", 0, 652, 154, 40, 18, SS_ID_VOLUME_LABEL));

    // Trackbars default to a 0..100 range - correct for Volume, but Rate
    // is a signed -10..+10 SAPI-scale value (same convention as
    // Preferences' Rate field), so its range needs setting explicitly or
    // negative rates would silently clamp to 0.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::UI::Controls::{TBM_SETRANGEMIN, TBM_SETRANGEMAX};
        use windows::Win32::Foundation::{WPARAM, LPARAM};
        let _ = SendMessageW(rate_slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(-10)));
        let _ = SendMessageW(rate_slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(10)));
        let _ = SendMessageW(volume_slider, TBM_SETRANGEMIN, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = SendMessageW(volume_slider, TBM_SETRANGEMAX, Some(WPARAM(1)), Some(LPARAM(100)));
    }

    // Test button
    voice_group.push(framework::control(hwnd, instance, &button_class, "&Test Voice", framework::PUSHBUTTON_STYLE, 366, 188, 100, 24, SS_ID_TEST_BTN));

    // Chunk granularity
    voice_group.push(framework::control(hwnd, instance, &static_class, "Chunk &granularity:", 0, 366, 224, 100, 18, 0));
    let chunk_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        366, 244, 200, 200, SS_ID_CHUNK_COMBO);
    populate_chunk_combo(chunk_combo);
    voice_group.push(chunk_combo);

    // ── Pronunciation tab ────────────────────────────────────────────
    pron_group.push(framework::control(hwnd, instance, &static_class, "&Scope:", 0, 24, 40, 60, 18, 0));
    let scope_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        90, 38, 220, 200, SS_ID_SCOPE_COMBO);
    populate_scope_combo(scope_combo);
    pron_group.push(scope_combo);

    pron_group.push(framework::control(hwnd, instance, &static_class, "&Pronunciations:", 0, 24, 68, 200, 18, 0));
    pron_group.push(framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        24, 88, 630, 300, SS_ID_PRON_LIST));

    pron_group.push(framework::control(hwnd, instance, &button_class, "&Add…", framework::PUSHBUTTON_STYLE, 24, 396, 90, 24, SS_ID_PRON_ADD_BTN));
    pron_group.push(framework::control(hwnd, instance, &button_class, "&Edit…", framework::PUSHBUTTON_STYLE, 122, 396, 90, 24, SS_ID_PRON_EDIT_BTN));
    pron_group.push(framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 220, 396, 90, 24, SS_ID_PRON_DELETE_BTN));

    VOICE_GROUP.with(|c| *c.borrow_mut() = voice_group);
    PRON_GROUP.with(|c| *c.borrow_mut() = pron_group);
    set_group_visible(hwnd, true);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 500, 500, 100, 24, SS_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 590, 500, 90, 24, SS_ID_CLOSE_BTN);
}

fn populate_tab_strip(tab: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        use windows::Win32::UI::Controls::{TCITEMW, TCIF_TEXT, TCM_INSERTITEMW};
        for (i, label) in ["Voice", "Pronunciation"].iter().enumerate() {
            let mut text = framework::to_wide(label);
            let item = TCITEMW { mask: TCIF_TEXT, pszText: windows::core::PWSTR(text.as_mut_ptr()), ..Default::default() };
            let _ = SendMessageW(tab, TCM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(i)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
        }
    }
}

fn populate_scope_combo(combo: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        for scope in PRON_SCOPES {
            let wide = framework::to_wide(scope);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

/// Show the voice-tab controls or the pronunciation-tab controls
/// depending on which tab is currently selected, mirroring the C#
/// `TabControl`'s single-visible-page behavior with plain Win32
/// `ShowWindow` toggling (this dialog doesn't use real dialog
/// templates/pages).
fn set_group_visible(hwnd: HWND, voice_visible: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let show = if voice_visible { SW_SHOW } else { SW_HIDE };
    let hide = if voice_visible { SW_HIDE } else { SW_SHOW };
    VOICE_GROUP.with(|c| for h in c.borrow().iter() { unsafe { let _ = ShowWindow(*h, show); } });
    PRON_GROUP.with(|c| for h in c.borrow().iter() { unsafe { let _ = ShowWindow(*h, hide); } });
    if !voice_visible {
        populate_pron_list(hwnd);
    }
}

/// Real bug fixed here (user-reported: selecting "Microsoft Andrew" and
/// having it silently keep speaking as "Microsoft David" instead):
/// `TVN_SELCHANGEDW`'s handler could only ever read back a tree item's
/// visible TEXT ("Microsoft Andrew Online (Natural)"), which then got
/// passed straight to `Sapi5Voice::set_voice_by_id` - a function that
/// matches on the voice's real SAPI TOKEN ID (a registry path/GUID-like
/// string, nothing like the display name). That call was therefore
/// GUARANTEED to fail (`E_INVALIDARG`, silently discarded via `let _ =`)
/// for every single voice, every time - selecting a voice in this dialog
/// had literally never worked. Fixed by storing each row's real
/// `voice.id` alongside it (as a `VOICE_IDS` index in `TVITEMW::lParam` -
/// `lParam` is only `isize`-sized, too small for an arbitrary token-ID
/// string directly) so selection can recover the real ID, not just what's
/// on screen.
fn populate_voices(hwnd: HWND) {
    // Populate the TreeView with SAPI5 voices
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return; };

        // Clear existing
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        VOICE_IDS.with(|c| c.borrow_mut().clear());

        // Add SAPI5 voices
        if let Ok(voices) = crate::sapi5::list_voices() {
            // Add engine root node
            let mut engine_name = framework::to_wide("SAPI5");
            let mut item = TVINSERTSTRUCTW::default();
            item.hParent = HTREEITEM(0);
            item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
            item.Anonymous.item.pszText = windows::core::PWSTR(engine_name.as_mut_ptr());
            // Sentinel (out-of-range as a usize index) so selecting this
            // root "SAPI5" grouping node itself doesn't accidentally
            // resolve to voice index 0 via a default lParam of 0.
            item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(-1);
            let eng_handle = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize))).0;

            for (index, voice) in voices.iter().enumerate() {
                let mut name_w = framework::to_wide(&voice.name);
                let mut voice_item = TVINSERTSTRUCTW::default();
                voice_item.hParent = HTREEITEM(eng_handle as isize);
                voice_item.Anonymous.item.mask = TVIF_TEXT | TVIF_PARAM;
                voice_item.Anonymous.item.pszText = windows::core::PWSTR(name_w.as_mut_ptr());
                voice_item.Anonymous.item.lParam = windows::Win32::Foundation::LPARAM(index as isize);
                let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&voice_item as *const _ as isize)));
            }
            VOICE_IDS.with(|c| *c.borrow_mut() = voices.iter().map(|v| v.id.clone()).collect());
        }
    }
}

/// Looks up the real SAPI token ID for a `TVITEMW`'s `lParam` (the
/// `VOICE_IDS` index `populate_voices` assigned it).
fn voice_id_for_lparam(lparam: windows::Win32::Foundation::LPARAM) -> Option<String> {
    let index = lparam.0 as usize;
    VOICE_IDS.with(|c| c.borrow().get(index).cloned())
}

fn populate_chunk_combo(combo: HWND) {
    let items = ["Sentence (default)", "Character", "Word", "Line", "Paragraph", "Page", "Section"];
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING, CB_SETCURSEL};
        for item in &items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
    }
}

fn load_settings(hwnd: HWND) {
    // Load saved rate/volume from preferences
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let rate = db.get_setting_int("prefs.speech_sapi_rate", 0);
        let volume = db.get_setting_int("prefs.speech_volume", 100);
        // Set slider positions
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            use windows::Win32::UI::Controls::TBM_SETPOS;
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let _ = SendMessageW(rate_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(rate as isize)));
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let _ = SendMessageW(vol_slider, TBM_SETPOS, Some(windows::Win32::Foundation::WPARAM(1)), Some(windows::Win32::Foundation::LPARAM(volume as isize)));
            }
            // Set labels
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_RATE_LABEL) {
                let wide = framework::to_wide(&rate.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
            if let Ok(label) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_LABEL) {
                let wide = framework::to_wide(&volume.to_string());
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(label, PCWSTR(wide.as_ptr()));
            }
        }
    }
}

unsafe extern "system" fn speech_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                SS_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SS_ID_OK_BTN => {
                    save_settings(hwnd);
                    framework::hide_dialog(hwnd);
                }
                SS_ID_SCOPE_COMBO if code == 1 /* CBN_SELCHANGE */ => populate_pron_list(hwnd),
                SS_ID_PRON_ADD_BTN => do_pron_add(hwnd),
                SS_ID_PRON_EDIT_BTN => do_pron_edit(hwnd),
                SS_ID_PRON_DELETE_BTN => do_pron_delete(hwnd),
                SS_ID_TEST_BTN => {
                    // Test with the currently selected voice if one is selected
                    let selected = get_selected_voice_id(hwnd);
                    if let Some(id) = selected {
                        // Apply the selected voice for the test
                        if let Ok(voice) = crate::sapi5::Sapi5Voice::new() {
                            let _ = voice.set_voice_by_id(&id);
                            let rate = crate::speech_manager::SPEECH_RATE.with(|c| c.get());
                            let volume = crate::speech_manager::SPEECH_VOLUME.with(|c| c.get());
                            let _ = voice.set_rate(rate);
                            let _ = voice.set_volume(volume as u32);
                            let text = "This is a test of the selected voice.";
                            std::thread::spawn(move || {
                                unsafe {
                                    let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
                                }
                                let _ = voice.speak_blocking(text);
                                unsafe { windows::Win32::System::Com::CoUninitialize() };
                            });
                        }
                    } else {
                        let _ = crate::speak_text_via_main("This is a test of the selected voice.");
                    }
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_NOTIFY => {
            // TVN_SELCHANGEDW fires when the user selects a voice in the tree
            let nmhdr = lparam.0 as *const windows::Win32::UI::Controls::NMHDR;
            if !nmhdr.is_null() {
                let hdr = &*nmhdr;
                if hdr.code == 0xFFFFFE02u32 /* TVN_SELCHANGEDW */ {
                    let nmtv = lparam.0 as *const windows::Win32::UI::Controls::NMTREEVIEWW;
                    if !nmtv.is_null() {
                        let tv = &*nmtv;
                        let item = &tv.itemNew;
                        // Real bug fixed here (user-reported: selecting
                        // "Microsoft Andrew" kept speaking as "Microsoft
                        // David") - `lParam` (the `VOICE_IDS` index
                        // `populate_voices` assigned this row) is always
                        // populated by Windows for `TVN_SELCHANGEDW`,
                        // unlike `pszText` (still used below, display-only,
                        // for the label a screen reader/sighted user sees -
                        // never for anything `set_voice_by_id` consumes).
                        if let Some(id) = voice_id_for_lparam(item.lParam) {
                            // Persist the REAL token ID, not display text.
                            if let Some(db) = crate::preferences_db_for_dialogs() {
                                let _ = db.set_setting("prefs.speech_voice", &id);
                            }
                            // Apply immediately to the live speaking voice
                            // (if one already exists) so the change takes
                            // effect for the very next Read All/Read From
                            // Cursor, not just after restarting the app.
                            crate::apply_saved_speech_voice_to_live_instance(&id);
                        }
                        if !item.pszText.is_null() && item.mask.0 & 0x0001 != 0 /* TVIF_TEXT */ {
                            let mut len = 0usize;
                            let ptr = item.pszText.as_ptr();
                            while *ptr.add(len) != 0 { len += 1; }
                            let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                            let label = format!("Selected: {text}");
                            set_control_text(hwnd, SS_ID_SELECTED_LABEL, &label);
                        }
                    }
                } else if hdr.code as i32 == -551 /* TCN_SELCHANGE */ && hdr.idFrom == SS_ID_TAB_CTRL as usize {
                    use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
                    use windows::Win32::UI::Controls::TCM_GETCURSEL;
                    if let Ok(tab) = GetDlgItem(Some(hwnd), SS_ID_TAB_CTRL) {
                        let sel = SendMessageW(tab, TCM_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
                        set_group_visible(hwnd, sel == 0);
                    }
                }
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn current_scope(hwnd: HWND) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SS_ID_SCOPE_COMBO) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
            if sel >= 0 && (sel as usize) < PRON_SCOPES.len() {
                return PRON_SCOPES[sel as usize].to_string();
            }
        }
    }
    "global".to_string()
}

fn populate_pron_list(hwnd: HWND) {
    let scope = current_scope(hwnd);
    let entries = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_pronunciation_entries(&scope).ok())
        .unwrap_or_default();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), SS_ID_PRON_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            for entry in &entries {
                let display = format!("{} \u{2014} {}", entry.word, entry.phoneme);
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
    PRON_ENTRIES.with(|c| *c.borrow_mut() = entries);
}

fn selected_pron_entry(hwnd: HWND) -> Option<crate::preferences_db::PronunciationEntry> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let list = GetDlgItem(Some(hwnd), SS_ID_PRON_LIST).ok()?;
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return None; }
        PRON_ENTRIES.with(|c| c.borrow().get(sel as usize).cloned())
    }
}

fn do_pron_add(hwnd: HWND) {
    let owner = OWNER_HWND.with(|c| c.borrow().unwrap_or(hwnd));
    let Some(word) = crate::show_input_dialog(owner, "Word:", "Add Pronunciation", "") else { return; };
    let word = word.trim().to_string();
    if word.is_empty() { return; }
    let prompt = format!("Phoneme for \"{word}\":");
    let Some(phoneme) = crate::show_input_dialog(owner, &prompt, "Add Pronunciation", "") else { return; };
    let phoneme = phoneme.trim().to_string();
    if phoneme.is_empty() { return; }
    let scope = current_scope(hwnd);
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.upsert_pronunciation(&scope, &word, &phoneme);
    }
    populate_pron_list(hwnd);
}

fn do_pron_edit(hwnd: HWND) {
    let Some(entry) = selected_pron_entry(hwnd) else { return; };
    let owner = OWNER_HWND.with(|c| c.borrow().unwrap_or(hwnd));
    let prompt = format!("Phoneme for \"{}\":", entry.word);
    let Some(phoneme) = crate::show_input_dialog(owner, &prompt, "Edit Pronunciation", &entry.phoneme) else { return; };
    let phoneme = phoneme.trim().to_string();
    if phoneme.is_empty() || phoneme == entry.phoneme { return; }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.upsert_pronunciation(&entry.scope, &entry.word, &phoneme);
    }
    populate_pron_list(hwnd);
}

fn do_pron_delete(hwnd: HWND) {
    let Some(entry) = selected_pron_entry(hwnd) else { return; };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
        let text = framework::to_wide(&format!("Delete pronunciation for \"{}\"?", entry.word));
        let title = framework::to_wide("Delete Pronunciation");
        let result = MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION);
        if result != IDYES { return; }
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.delete_pronunciation(entry.id);
    }
    populate_pron_list(hwnd);
}

fn save_settings(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
            // TBM_GETPOS is a local const (raw u32 = 1024) since the
            // windows 0.62 crate doesn't expose it.
            if let Ok(rate_slider) = GetDlgItem(Some(hwnd), SS_ID_RATE_SLIDER) {
                let rate = SendMessageW(rate_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_sapi_rate", rate);
            }
            if let Ok(vol_slider) = GetDlgItem(Some(hwnd), SS_ID_VOLUME_SLIDER) {
                let vol = SendMessageW(vol_slider, TBM_GETPOS, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
                let _ = db.set_setting_int("prefs.speech_volume", vol);
            }
        }
    }
}

/// Real SAPI5 voice token ID for the currently selected tree item - fixed
/// alongside `populate_voices` (see its doc comment): this used to read
/// back the item's visible TEXT via `TVIF_TEXT`, which is a display name
/// like "Microsoft Andrew Online (Natural)", not a token ID
/// `set_voice_by_id` could ever actually match. Now reads the real ID via
/// `TVIF_PARAM`'s `lParam` (the `VOICE_IDS` index `populate_voices`
/// assigned each row).
fn get_selected_voice_id(hwnd: HWND) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_GETNEXTITEM, TVGN_CARET, TVITEMW, TVIF_PARAM, TVIF_HANDLE};
        let Ok(tree) = GetDlgItem(Some(hwnd), SS_ID_VOICE_TREE) else { return None; };
        let hitem = SendMessageW(tree, TVM_GETNEXTITEM, Some(windows::Win32::Foundation::WPARAM(TVGN_CARET as usize)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if hitem == 0 { return None; }
        let mut item = TVITEMW::default();
        item.mask = TVIF_PARAM | TVIF_HANDLE;
        item.hItem = windows::Win32::UI::Controls::HTREEITEM(hitem as isize);
        let _ = SendMessageW(tree, windows::Win32::UI::Controls::TVM_GETITEMW, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(&item as *const _ as isize)));
        voice_id_for_lparam(item.lParam)
    }
}

fn set_control_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}