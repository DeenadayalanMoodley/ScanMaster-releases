//! Preferences > Cloud TTS: the cloud voice services you have set up. Add one
//! (OpenAI, ElevenLabs, Azure, Google, Deepgram, Mistral Voxtral or any OpenAI-compatible
//! server), edit or remove it. Its voices then appear in Speech Settings,
//! can be saved in speech profiles, and are used for reading and audio
//! export. Changes are saved as soon as they are made (not on the dialog's OK).

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, MessageBoxW, SendMessageW, IDYES, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT, LB_SETCURSEL, MB_ICONQUESTION, MB_YESNO,
};

use super::framework;

const ID_TITLE: i32 = 5420;
const ID_INTRO: i32 = 5421;
const ID_LIST_LABEL: i32 = 5422;
const ID_LIST: i32 = 5423;
const ID_ADD: i32 = 5424;
const ID_EDIT: i32 = 5425;
const ID_REMOVE: i32 = 5426;
const ID_STATUS: i32 = 5427;

/// Every control on the page, for the dialog's page switching.
pub(crate) const PAGE_IDS: &[i32] = &[ID_TITLE, ID_INTRO, ID_LIST_LABEL, ID_LIST, ID_ADD, ID_EDIT, ID_REMOVE, ID_STATUS];

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Cloud TTS", 0, x, y, 200, 18, ID_TITLE);
    framework::control(
        hwnd, instance, &static_class,
        "Add the cloud voice services you use. Their voices then appear in Speech Settings, where you can choose them and save them in speech profiles; reading and audio export use them too. The service bills you for the speech it makes.",
        0, x, y + 22, 530, 50, ID_INTRO,
    );
    framework::control(hwnd, instance, &static_class, "&Providers:", 0, x, y + 82, 200, 18, ID_LIST_LABEL);
    // LBS_NOTIFY | WS_VSCROLL | WS_BORDER
    framework::control(
        hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x0020_0000,
        x, y + 102, 530, 150, ID_LIST,
    );
    let by = y + 264;
    framework::control(hwnd, instance, &button_class, "&Add…", framework::PUSHBUTTON_STYLE, x, by, 90, 24, ID_ADD);
    framework::control(hwnd, instance, &button_class, "&Edit…", framework::PUSHBUTTON_STYLE, x + 100, by, 90, 24, ID_EDIT);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, x + 200, by, 90, 24, ID_REMOVE);
    framework::control(hwnd, instance, &static_class, "", 0, x, by + 34, 530, 36, ID_STATUS);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

/// How a provider is listed: name, service, and how many voices it offers.
fn row_text(p: &scanmaster_core::cloud_tts::CloudProvider) -> String {
    let voices = p.voices_or_builtin().len();
    let voices = match voices {
        0 => "no voices yet".to_string(),
        1 => "1 voice".to_string(),
        n => format!("{n} voices"),
    };
    format!("{}, {}, {voices}", p.name, p.kind.label())
}

fn selected_index(hwnd: HWND) -> Option<usize> {
    let sel = unsafe { SendMessageW(item(hwnd, ID_LIST), LB_GETCURSEL, None, None).0 };
    (sel >= 0).then_some(sel as usize)
}

fn fill_list(hwnd: HWND, select_id: Option<&str>) {
    let providers = crate::cloud_tts::providers();
    let list = item(hwnd, ID_LIST);
    let keep = select_id.map(str::to_string).or_else(|| selected_index(hwnd).and_then(|i| crate::cloud_tts::providers().get(i).map(|p| p.id.clone())));
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, None, None);
        for p in &providers {
            let w = framework::to_wide(&row_text(p));
            SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let index = keep.and_then(|k| providers.iter().position(|p| p.id == k)).or(if providers.is_empty() { None } else { Some(0) });
        if let Some(i) = index {
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(i)), None);
        }
    }
    framework::set_enabled(hwnd, ID_EDIT, !providers.is_empty());
    framework::set_enabled(hwnd, ID_REMOVE, !providers.is_empty());
    framework::set_control_text(
        item(hwnd, ID_STATUS),
        if providers.is_empty() { "No provider is set up yet. Choose Add." } else { "" },
    );
}

/// Called when the dialog loads its settings.
pub(crate) fn load(hwnd: HWND) {
    fill_list(hwnd, None);
}

/// After a provider was added, changed or removed: the lists that offer
/// providers or their voices (the Speech page's Engine and Voice lists) follow.
fn changed(hwnd: HWND, select_id: Option<&str>) {
    fill_list(hwnd, select_id);
    super::preferences::refresh_speech_lists(hwnd);
}

fn after_saved(owner: HWND, name: &str) {
    let id = crate::cloud_tts::providers().into_iter().find(|p| p.name == name).map(|p| p.id);
    changed(owner, id.as_deref());
    framework::focus_control(owner, ID_LIST);
    framework::set_control_text(item(owner, ID_STATUS), &format!("{name} is saved. Its voices are in Speech Settings."));
}

fn edit_selected(hwnd: HWND) {
    let Some(provider) = selected_index(hwnd).and_then(|i| crate::cloud_tts::providers().into_iter().nth(i)) else { return };
    super::cloud_tts_edit::show_cloud_tts_edit_dialog(hwnd, Some(provider), after_saved);
}

fn remove_selected(hwnd: HWND) {
    let Some(provider) = selected_index(hwnd).and_then(|i| crate::cloud_tts::providers().into_iter().nth(i)) else { return };
    let text = framework::to_wide(&format!(
        "Remove {}?\n\nSpeech profiles that use its voices will read with SAPI 5 until you choose another voice.",
        provider.name
    ));
    let title = framework::to_wide("Cloud TTS");
    let yes = unsafe { MessageBoxW(Some(hwnd), windows::core::PCWSTR(text.as_ptr()), windows::core::PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES };
    if !yes {
        return;
    }
    let remaining: Vec<_> = crate::cloud_tts::providers().into_iter().filter(|p| p.id != provider.id).collect();
    if let Err(e) = crate::cloud_tts::save_providers(&remaining) {
        let _ = crate::show_message_box(hwnd, &format!("The provider could not be removed: {e}"), "Cloud TTS");
        return;
    }
    changed(hwnd, None);
    framework::focus_control(hwnd, ID_LIST);
    framework::set_control_text(item(hwnd, ID_STATUS), &format!("{} is removed.", provider.name));
}

/// Handles this page's commands; `true` if it was one of them.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    match id {
        ID_ADD => super::cloud_tts_edit::show_cloud_tts_edit_dialog(hwnd, None, after_saved),
        ID_EDIT => edit_selected(hwnd),
        ID_REMOVE => remove_selected(hwnd),
        ID_LIST if code == 2 /* LBN_DBLCLK */ => edit_selected(hwnd),
        ID_LIST => {}
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::cloud_tts::{CloudProvider, CloudVoice, Kind};

    #[test]
    fn a_row_says_the_name_the_service_and_the_number_of_voices() {
        let mut p = CloudProvider { id: "c1".into(), kind: Kind::ElevenLabs, name: "My voices".into(), endpoint: String::new(), model: String::new(), api_key: "k".into(), voices: Vec::new() };
        assert_eq!(row_text(&p), "My voices, ElevenLabs, no voices yet");
        p.voices = vec![CloudVoice { id: "a".into(), name: "A".into(), language: String::new(), gender: String::new() }];
        assert_eq!(row_text(&p), "My voices, ElevenLabs, 1 voice");
        p.kind = Kind::OpenAi;
        p.voices.clear();
        assert_eq!(row_text(&p), "My voices, OpenAI, 13 voices", "a service with built-in voices lists them");
    }

    #[test]
    fn the_page_control_ids_are_all_different() {
        let mut s = PAGE_IDS.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), PAGE_IDS.len());
    }
}
