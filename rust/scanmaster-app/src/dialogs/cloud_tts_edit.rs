//! Add or edit a cloud text-to-speech provider (Preferences > Cloud TTS):
//! which service, a name for it, and the few settings that service needs. Its
//! API key is not entered here but on the API Keys page, which every online
//! service shares. On Save the service's voices are fetched (so Speech
//! Settings can list them) and the provider is saved.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use scanmaster_core::cloud_tts::{self as core, CloudProvider, CloudVoice, Kind};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW,
    WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterCloudTtsEditClass";

const ID_INFO: i32 = 7801;
const ID_KIND_LABEL: i32 = 7802;
const ID_KIND: i32 = 7803;
const ID_NAME_LABEL: i32 = 7804;
const ID_NAME: i32 = 7805;
const ID_KEY_LABEL: i32 = 7806;
const ID_KEY: i32 = 7807;
const ID_ENDPOINT_LABEL: i32 = 7808;
const ID_ENDPOINT: i32 = 7809;
const ID_MODEL_LABEL: i32 = 7810;
const ID_MODEL: i32 = 7811;
const ID_VOICES_LABEL: i32 = 7812;
const ID_VOICES: i32 = 7813;
const ID_STATUS: i32 = 7814;
const ID_OK: i32 = 7815;
const ID_CANCEL: i32 = 2;

/// Posted when the voices have been fetched.
const WM_VOICES_DONE: u32 = 0x80D0;

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The provider being edited (`None` = a new one).
    static EDITING: RefCell<Option<CloudProvider>> = const { RefCell::new(None) };
    /// The name the box was filled with for the chosen service, so a service
    /// change can replace it while a name the user typed is kept.
    static DEFAULT_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static DONE: RefCell<Option<Box<dyn Fn(HWND, &str)>>> = const { RefCell::new(None) };
    /// The provider being saved while its voices are fetched.
    static PENDING: RefCell<Option<CloudProvider>> = const { RefCell::new(None) };
}

/// The newest fetch; an answer from an older one (the window was closed and
/// reopened meanwhile) is dropped.
static JOB: AtomicU64 = AtomicU64::new(0);
static FETCHED: Mutex<Option<(u64, Result<Vec<CloudVoice>, String>)>> = Mutex::new(None);

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id)).trim().to_string()
}

pub(crate) fn route_cloud_tts_edit_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn info_for(kind: Kind) -> &'static str {
    match kind {
        Kind::OpenAi => "OpenAI's voices. You need an API key from platform.openai.com. It is kept on this computer, protected, and sent only to OpenAI.",
        Kind::OpenAiCompatible => "Any server that speaks OpenAI's text-to-speech API, such as Kokoro-FastAPI, LocalAI or openedai-speech, on this computer or your network. The address ends with /v1. A key is needed only if the server asks for one.",
        Kind::ElevenLabs => "ElevenLabs voices, including the ones you have added to your account. You need an API key from elevenlabs.io.",
        Kind::Azure => "Microsoft's neural voices in many languages. You need the key and the region of a Speech resource from the Azure portal.",
        Kind::Google => "Google's voices in many languages. You need an API key for the Cloud Text-to-Speech API from the Google Cloud console.",
        Kind::Deepgram => "Deepgram's Aura voices (English). You need an API key from console.deepgram.com. Deepgram has no speed setting, so the Rate setting does not change them.",
    }
}

/// Whether the service's key is on the API Keys page, in words.
fn key_state(kind: Kind) -> String {
    let id = scanmaster_core::api_keys::service_for_tts(kind);
    let has = crate::preferences_db_for_dialogs().is_some_and(|db| !crate::api_keys::key_of(&db, id).is_empty());
    match (has, kind.needs_key()) {
        (true, _) => "A key is saved on the API Keys page.".to_string(),
        (false, true) => "No key yet. Add it on the API Keys page, then save this provider.".to_string(),
        (false, false) => "No key saved. A key is needed only if the server asks for one; add it on the API Keys page.".to_string(),
    }
}

fn kind_at(hwnd: HWND) -> Kind {
    let sel = unsafe { SendMessageW(item(hwnd, ID_KIND), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    Kind::ALL[sel.min(Kind::ALL.len() - 1)]
}

fn add_strings(combo: HWND, items: &[&str]) {
    unsafe {
        for s in items {
            let w = framework::to_wide(s);
            SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
}

/// Fits the window to the chosen service: its explanation, the label of the
/// address box, the models offered, and which boxes apply.
fn on_kind_changed(hwnd: HWND) {
    let kind = kind_at(hwnd);
    framework::set_control_text(item(hwnd, ID_INFO), info_for(kind));
    framework::set_control_text(item(hwnd, ID_ENDPOINT_LABEL), kind.endpoint_label());
    framework::set_control_text(item(hwnd, ID_KEY_LABEL), "API key:");
    framework::set_control_text(item(hwnd, ID_KEY), &key_state(kind));
    let model = item(hwnd, ID_MODEL);
    let keep = framework::get_control_text(model);
    unsafe {
        SendMessageW(model, CB_RESETCONTENT, None, None);
    }
    add_strings(model, kind.models());
    // A model typed by the user is kept; one of another service's suggestions is replaced by this service's own.
    let suggested = Kind::ALL.iter().any(|k| k.models().contains(&keep.trim()));
    framework::set_control_text(model, if keep.trim().is_empty() || suggested || !kind.has_models() { kind.default_model() } else { &keep });
    framework::set_enabled(hwnd, ID_MODEL, kind.has_models());
    framework::set_enabled(hwnd, ID_VOICES, kind.voices_typed());
    // The name follows the service until the user types their own.
    let current = text(hwnd, ID_NAME);
    if current.is_empty() || DEFAULT_NAME.with(|d| *d.borrow() == current) {
        framework::set_control_text(item(hwnd, ID_NAME), kind.label());
        DEFAULT_NAME.with(|d| *d.borrow_mut() = kind.label().to_string());
    }
    framework::set_control_text(item(hwnd, ID_STATUS), "");
}

/// Opens the window for a new provider, or for `existing`. `done(owner, name)`
/// is called after the provider is saved.
pub(crate) fn show_cloud_tts_edit_dialog(owner: HWND, existing: Option<CloudProvider>, done: impl Fn(HWND, &str) + 'static) {
    OWNER.with(|c| c.set(Some(owner)));
    DONE.with(|d| *d.borrow_mut() = Some(Box::new(done)));
    let hwnd = ensure_dialog();
    JOB.fetch_add(1, Ordering::SeqCst);
    PENDING.with(|p| *p.borrow_mut() = None);
    framework::set_control_text(hwnd, if existing.is_some() { "Edit cloud voice provider" } else { "Add a cloud voice provider" });
    let kind = existing.as_ref().map_or(Kind::OpenAi, |p| p.kind);
    unsafe {
        SendMessageW(item(hwnd, ID_KIND), CB_SETCURSEL, Some(WPARAM(Kind::ALL.iter().position(|k| *k == kind).unwrap_or(0))), None);
    }
    framework::set_control_text(item(hwnd, ID_NAME), "");
    DEFAULT_NAME.with(|d| d.borrow_mut().clear());
    framework::set_control_text(item(hwnd, ID_MODEL), "");
    on_kind_changed(hwnd);
    if let Some(p) = &existing {
        framework::set_control_text(item(hwnd, ID_NAME), &p.name);
        framework::set_control_text(item(hwnd, ID_ENDPOINT), &p.endpoint);
        if kind.has_models() && !p.model.is_empty() {
            framework::set_control_text(item(hwnd, ID_MODEL), &p.model);
        }
        framework::set_control_text(item(hwnd, ID_VOICES), &if kind.voices_typed() { core::voices_to_text(&p.voices) } else { String::new() });
    } else {
        for id in [ID_ENDPOINT, ID_VOICES] {
            framework::set_control_text(item(hwnd, id), "");
        }
        on_kind_changed(hwnd);
    }
    EDITING.with(|e| *e.borrow_mut() = existing);
    framework::set_enabled(hwnd, ID_OK, true);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_KIND);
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
    let title = framework::to_wide("Add a cloud voice provider");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            540,
            420,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(cloud tts edit) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let edit_class = framework::to_wide("EDIT");
    let combo_class = framework::to_wide("COMBOBOX");
    let list_style = WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let edit_combo_style = WS_TABSTOP.0 | 0x0002 | 0x0040 | 0x0020_0000; // CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL
    // Each box straight after its label (a screen reader names it from that).
    framework::control(hwnd, instance, &static_class, "", 0, 12, 12, 504, 64, ID_INFO);
    framework::control(hwnd, instance, &static_class, "&Service:", 0, 12, 90, 150, 18, ID_KIND_LABEL);
    let kinds = framework::control(hwnd, instance, &combo_class, "", list_style, 170, 86, 346, 200, ID_KIND);
    add_strings(kinds, &Kind::ALL.map(Kind::label));
    framework::control(hwnd, instance, &static_class, "&Name:", 0, 12, 122, 150, 18, ID_NAME_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 170, 118, 346, 22, ID_NAME);
    framework::control(hwnd, instance, &static_class, "API key:", 0, 12, 154, 150, 18, ID_KEY_LABEL);
    framework::control(hwnd, instance, &static_class, "", 0, 170, 154, 346, 28, ID_KEY);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 186, 150, 48, ID_ENDPOINT_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 170, 182, 346, 22, ID_ENDPOINT);
    framework::control(hwnd, instance, &static_class, "&Model:", 0, 12, 246, 150, 18, ID_MODEL_LABEL);
    framework::control(hwnd, instance, &combo_class, "", edit_combo_style, 170, 242, 346, 200, ID_MODEL);
    framework::control(hwnd, instance, &static_class, "&Voice names (optional):", 0, 12, 278, 150, 32, ID_VOICES_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 170, 274, 346, 22, ID_VOICES);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 310, 504, 34, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Save", framework::DEFAULT_PUSHBUTTON_STYLE, 316, 352, 96, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 420, 352, 96, 26, ID_CANCEL);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn close(hwnd: HWND) {
    JOB.fetch_add(1, Ordering::SeqCst);
    framework::hide_dialog(hwnd);
}

/// The provider as the boxes describe it (not yet checked).
fn provider_from_boxes(hwnd: HWND) -> CloudProvider {
    let kind = kind_at(hwnd);
    let editing = EDITING.with(|e| e.borrow().clone());
    let list = crate::cloud_tts::providers();
    let model = if kind.has_models() { text(hwnd, ID_MODEL) } else { String::new() };
    CloudProvider {
        id: editing.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| core::new_id(&list)),
        kind,
        name: text(hwnd, ID_NAME),
        endpoint: text(hwnd, ID_ENDPOINT),
        model: if model == kind.default_model() { String::new() } else { model },
        api_key: crate::preferences_db_for_dialogs().map(|db| crate::api_keys::key_of(&db, scanmaster_core::api_keys::service_for_tts(kind))).unwrap_or_default(),
        voices: if kind.voices_typed() { core::voices_from_text(&text(hwnd, ID_VOICES)) } else { Vec::new() },
    }
}

fn save(hwnd: HWND) {
    let provider = provider_from_boxes(hwnd);
    if let Err(msg) = provider.check() {
        let hint = if provider.kind.needs_key() && provider.api_key.trim().is_empty() { "\n\nAdd the key on the API Keys page first." } else { "" };
        let _ = crate::show_message_box(hwnd, &format!("{msg}{hint}"), "Cloud TTS");
        return;
    }
    let others = crate::cloud_tts::providers();
    if others.iter().any(|p| p.id != provider.id && p.name.eq_ignore_ascii_case(&provider.name)) {
        let _ = crate::show_message_box(hwnd, "Another provider already has that name. Choose a different name.", "Cloud TTS");
        return;
    }
    // Voices typed in, or built in, need no request; otherwise ask the service.
    if (provider.kind.voices_typed() && !provider.voices.is_empty()) || core::voices_request(&provider).is_none() {
        commit(hwnd, provider);
        return;
    }
    framework::set_enabled(hwnd, ID_OK, false);
    framework::set_control_text(item(hwnd, ID_STATUS), &format!("Getting the voices from {}…", provider.name));
    let job = JOB.fetch_add(1, Ordering::SeqCst) + 1;
    PENDING.with(|p| *p.borrow_mut() = Some(provider.clone()));
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = crate::cloud_tts::fetch_voices(&provider);
        *FETCHED.lock().unwrap_or_else(|e| e.into_inner()) = Some((job, result));
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_VOICES_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_voices_fetched(hwnd: HWND) {
    let Some((job, result)) = FETCHED.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if job != JOB.load(Ordering::SeqCst) {
        return; // the window was closed or saved again meanwhile
    }
    let Some(mut provider) = PENDING.with(|p| p.borrow_mut().take()) else { return };
    framework::set_enabled(hwnd, ID_OK, true);
    match result {
        Ok(voices) => {
            provider.voices = voices;
            commit(hwnd, provider);
        }
        Err(e) => {
            framework::set_control_text(item(hwnd, ID_STATUS), &format!("The voices could not be fetched: {e}"));
            let message = format!("The voices could not be fetched.\n\n{e}\n\nSave the provider anyway? Its voices can be fetched later: choose Edit, then Save.");
            if confirm(hwnd, &message) {
                // Keep the voices it had, if it had any.
                if provider.voices.is_empty() {
                    provider.voices = EDITING.with(|e| e.borrow().as_ref().map(|p| p.voices.clone())).unwrap_or_default();
                }
                commit(hwnd, provider);
            } else {
                framework::focus_control(hwnd, ID_NAME);
            }
        }
    }
}

fn confirm(hwnd: HWND, message: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let text = framework::to_wide(message);
    let title = framework::to_wide("Cloud TTS");
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

fn commit(hwnd: HWND, provider: CloudProvider) {
    let mut list = crate::cloud_tts::providers();
    match list.iter_mut().find(|p| p.id == provider.id) {
        Some(slot) => *slot = provider.clone(),
        None => list.push(provider.clone()),
    }
    if let Err(e) = crate::cloud_tts::save_providers(&list) {
        let _ = crate::show_message_box(hwnd, &format!("The provider could not be saved: {e}"), "Cloud TTS");
        return;
    }
    close(hwnd);
    let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
    DONE.with(|d| {
        if let Some(f) = d.borrow().as_ref() {
            f(owner, &provider.name);
        }
    });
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
        WM_VOICES_DONE => {
            framework::guard_action(hwnd, "Saving the provider", || on_voices_fetched(hwnd));
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_OK => {
                    framework::guard_action(hwnd, "Saving the provider", || save(hwnd));
                }
                ID_CANCEL => close(hwnd),
                ID_KIND if code == 1 /* CBN_SELCHANGE */ => on_kind_changed(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [
            ID_INFO, ID_KIND_LABEL, ID_KIND, ID_NAME_LABEL, ID_NAME, ID_KEY_LABEL, ID_KEY, ID_ENDPOINT_LABEL, ID_ENDPOINT, ID_MODEL_LABEL, ID_MODEL,
            ID_VOICES_LABEL, ID_VOICES, ID_STATUS, ID_OK, ID_CANCEL,
        ];
        let mut s = ids.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }

    #[test]
    fn every_service_has_an_explanation_and_the_kind_list_covers_them_all() {
        for kind in Kind::ALL {
            assert!(info_for(kind).len() > 40);
            assert!(!kind.label().is_empty());
        }
    }
}
