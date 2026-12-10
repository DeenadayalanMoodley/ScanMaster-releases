//! Preferences > Earcons: turn the sounds on or off, choose the earcon
//! preset, and give each event (a comment, a heading, bold starting...) its
//! sound - a built-in one, a WAV file of your own, or none. Presets can be
//! made (as a copy of another), renamed, deleted, imported and exported as
//! `.smearcons` files to share. The built-in presets can't be changed:
//! changing a sound in one first makes your own copy of it.
//!
//! Sounds and presets are saved as soon as they change; on/off, the preset
//! in use, playing during Read All and the volume are saved with OK.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, SendMessageW, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, LB_ADDSTRING, LB_DELETESTRING,
    LB_GETCURSEL, LB_INSERTSTRING, LB_RESETCONTENT, LB_SETCURSEL,
};

use super::framework;
use crate::earcons::{self, Preset, Sound, EVENTS};

const ID_TITLE: i32 = 5800;
pub(crate) const ID_ENABLED: i32 = 5801;
pub(crate) const ID_READING: i32 = 5802;
const ID_PRESET_LABEL: i32 = 5803;
pub(crate) const ID_PRESET: i32 = 5804;
pub(crate) const ID_NEW: i32 = 5805;
pub(crate) const ID_RENAME: i32 = 5806;
pub(crate) const ID_DELETE: i32 = 5807;
pub(crate) const ID_IMPORT: i32 = 5808;
pub(crate) const ID_EXPORT: i32 = 5809;
const ID_VOLUME_LABEL: i32 = 5810;
pub(crate) const ID_VOLUME: i32 = 5811;
const ID_LIST_LABEL: i32 = 5812;
pub(crate) const ID_LIST: i32 = 5813;
const ID_SOUND_LABEL: i32 = 5814;
pub(crate) const ID_SOUND: i32 = 5815;
pub(crate) const ID_PLAY: i32 = 5816;
pub(crate) const ID_BROWSE: i32 = 5817;
const ID_NOTE: i32 = 5818;

/// Every control on the page, for the dialog's page switching.
pub(crate) const PAGE_IDS: &[i32] = &[
    ID_TITLE, ID_ENABLED, ID_READING, ID_PRESET_LABEL, ID_PRESET, ID_NEW, ID_RENAME, ID_DELETE, ID_IMPORT, ID_EXPORT,
    ID_VOLUME_LABEL, ID_VOLUME, ID_LIST_LABEL, ID_LIST, ID_SOUND_LABEL, ID_SOUND, ID_PLAY, ID_BROWSE, ID_NOTE,
];

thread_local! {
    /// The preset shown (and edited) on the page.
    static SHOWN: std::cell::RefCell<Preset> = std::cell::RefCell::new(Preset::default());
    /// The presets in the combo, in order.
    static NAMES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The sounds in the Sound combo, in order.
    static CHOICES: std::cell::RefCell<Vec<Sound>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let listbox_class = framework::to_wide("LISTBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x00200000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Earcons", 0, x, y, 200, 18, ID_TITLE);
    framework::control(hwnd, instance, &button_class, "&Play earcons", framework::CHECKBOX_STYLE, x, y + 26, 160, 20, ID_ENABLED);
    framework::control(hwnd, instance, &button_class, "Also during Read &All", framework::CHECKBOX_STYLE, x + 170, y + 26, 180, 20, ID_READING);
    framework::control(hwnd, instance, &static_class, "P&reset:", 0, x, y + 58, 50, 18, ID_PRESET_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, x + 55, y + 55, 230, 300, ID_PRESET);
    framework::control(hwnd, instance, &static_class, "&Volume (0-100):", 0, x + 300, y + 58, 95, 18, ID_VOLUME_LABEL);
    framework::control(hwnd, instance, &edit_class, "80", framework::EDIT_STYLE, x + 400, y + 55, 45, 22, ID_VOLUME);
    let by = y + 88;
    for (i, (label, id)) in [("Ne&w...", ID_NEW), ("Rena&me...", ID_RENAME), ("&Delete", ID_DELETE), ("&Import...", ID_IMPORT), ("E&xport...", ID_EXPORT)]
        .into_iter()
        .enumerate()
    {
        framework::control(hwnd, instance, &button_class, label, framework::PUSHBUTTON_STYLE, x + i as i32 * 90, by, 84, 24, id);
    }
    framework::control(hwnd, instance, &static_class, "&Events and their sounds:", 0, x, y + 124, 250, 18, ID_LIST_LABEL);
    framework::control(
        hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        x, y + 144, 370, 250, ID_LIST,
    );
    let sx = x + 382;
    framework::control(hwnd, instance, &static_class, "&Sound:", 0, sx, y + 144, 150, 18, ID_SOUND_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", combo_style, sx, y + 164, 170, 400, ID_SOUND);
    framework::control(hwnd, instance, &button_class, "P&lay", framework::PUSHBUTTON_STYLE, sx, y + 196, 80, 24, ID_PLAY);
    framework::control(hwnd, instance, &button_class, "&Browse...", framework::PUSHBUTTON_STYLE, sx + 90, y + 196, 80, 24, ID_BROWSE);
    framework::control(
        hwnd, instance, &static_class,
        "Choose an event, then its sound (Browse picks a WAV file). The built-in presets can't be changed: changing one makes your own copy. Export saves a preset as a file to share; Import adds one.",
        0, sx, y + 232, 170, 150, ID_NOTE,
    );
}

fn item(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(Some(hwnd), id).ok() }
}

fn send(hwnd: HWND, id: i32, msg: u32, w: usize, l: isize) -> isize {
    item(hwnd, id).map_or(-1, |c| unsafe { SendMessageW(c, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 })
}

fn add_string(hwnd: HWND, id: i32, msg: u32, text: &str) {
    let wide = framework::to_wide(text);
    send(hwnd, id, msg, 0, wide.as_ptr() as isize);
}

fn set_check(hwnd: HWND, id: i32, on: bool) {
    send(hwnd, id, 0x00F1 /* BM_SETCHECK */, on as usize, 0);
}

fn get_check(hwnd: HWND, id: i32) -> bool {
    send(hwnd, id, 0x00F0 /* BM_GETCHECK */, 0, 0) == 1
}

fn message(hwnd: HWND, text: &str, question: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO};
    let text_w = framework::to_wide(text);
    let title_w = framework::to_wide("Earcons");
    let style = if question { MB_YESNO | MB_ICONQUESTION } else { MB_OK | MB_ICONINFORMATION };
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), style) == IDYES }
}

/// Called once when the dialog loads its settings.
pub(crate) fn load(hwnd: HWND) {
    let db = crate::preferences_db_for_dialogs();
    let get = |k: &str| db.as_ref().and_then(|d| d.get_setting(k)).filter(|v| !v.is_empty());
    set_check(hwnd, ID_ENABLED, get("prefs.earcons_enabled").is_none_or(|v| v != "false" && v != "0"));
    set_check(hwnd, ID_READING, get("prefs.earcons_reading").is_none_or(|v| v != "false" && v != "0"));
    if let Some(c) = item(hwnd, ID_VOLUME) {
        framework::set_control_text(c, &get("prefs.earcon_volume").unwrap_or_else(|| "80".into()));
    }
    let active = get("prefs.earcon_preset").unwrap_or_else(|| "Standard".into());
    fill_presets(hwnd, &active);
}

/// Saved with the dialog's OK.
pub(crate) fn save(hwnd: HWND, db: &crate::preferences_db::PreferencesDb) {
    let _ = db.set_setting("prefs.earcons_enabled", if get_check(hwnd, ID_ENABLED) { "true" } else { "false" });
    let _ = db.set_setting("prefs.earcons_reading", if get_check(hwnd, ID_READING) { "true" } else { "false" });
    let volume = item(hwnd, ID_VOLUME).map(framework::get_control_text).and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(80);
    let _ = db.set_setting("prefs.earcon_volume", &volume.clamp(0, 100).to_string());
    let name = SHOWN.with(|p| p.borrow().name.clone());
    if !name.is_empty() {
        let _ = db.set_setting("prefs.earcon_preset", &name);
    }
    earcons::reload();
}

/// Fills the preset combo and shows preset `select`.
fn fill_presets(hwnd: HWND, select: &str) {
    let names = earcons::preset_names();
    send(hwnd, ID_PRESET, CB_RESETCONTENT, 0, 0);
    for n in &names {
        let label = if earcons::is_built_in(n) { format!("{n} (built-in)") } else { n.clone() };
        add_string(hwnd, ID_PRESET, CB_ADDSTRING, &label);
    }
    let index = names.iter().position(|n| n.eq_ignore_ascii_case(select)).unwrap_or(0);
    send(hwnd, ID_PRESET, CB_SETCURSEL, index, 0);
    NAMES.with(|c| *c.borrow_mut() = names);
    show_preset(hwnd);
}

/// Shows the preset chosen in the combo.
fn show_preset(hwnd: HWND) {
    let index = send(hwnd, ID_PRESET, CB_GETCURSEL, 0, 0).max(0) as usize;
    let name = NAMES.with(|c| c.borrow().get(index).cloned()).unwrap_or_else(|| "Standard".into());
    let preset = earcons::load(&name).unwrap_or_default();
    SHOWN.with(|p| *p.borrow_mut() = preset);
    let keep = send(hwnd, ID_LIST, LB_GETCURSEL, 0, 0).max(0) as usize;
    send(hwnd, ID_LIST, LB_RESETCONTENT, 0, 0);
    for e in EVENTS {
        add_string(hwnd, ID_LIST, LB_ADDSTRING, &event_line(e.key, e.label));
    }
    send(hwnd, ID_LIST, LB_SETCURSEL, keep.min(EVENTS.len() - 1), 0);
    show_sound(hwnd);
}

fn event_line(key: &str, label: &str) -> String {
    let sound = SHOWN.with(|p| p.borrow().sound(key));
    format!("{label}: {}", sound.describe())
}

fn selected_event(hwnd: HWND) -> Option<usize> {
    let i = send(hwnd, ID_LIST, LB_GETCURSEL, 0, 0);
    (i >= 0 && (i as usize) < EVENTS.len()).then_some(i as usize)
}

/// Fills the Sound combo for the chosen event, its sound selected.
fn show_sound(hwnd: HWND) {
    let Some(ev) = selected_event(hwnd) else { return };
    let current = SHOWN.with(|p| p.borrow().sound(EVENTS[ev].key));
    let mut choices = vec![Sound::None];
    choices.extend(earcons::built_in_sounds().map(|n| Sound::Builtin(n.into())));
    if matches!(current, Sound::Wav { .. }) {
        choices.push(current.clone());
    }
    send(hwnd, ID_SOUND, CB_RESETCONTENT, 0, 0);
    for c in &choices {
        add_string(hwnd, ID_SOUND, CB_ADDSTRING, &c.describe());
    }
    let index = choices.iter().position(|c| *c == current).unwrap_or(0);
    send(hwnd, ID_SOUND, CB_SETCURSEL, index, 0);
    CHOICES.with(|c| *c.borrow_mut() = choices);
}

/// Gives the chosen event `sound` (in your own copy if the preset is a
/// built-in one), saves the preset and plays the sound.
fn set_sound(hwnd: HWND, sound: Sound) {
    let Some(ev) = selected_event(hwnd) else { return };
    let name = SHOWN.with(|p| p.borrow().name.clone());
    if earcons::is_built_in(&name) {
        let copy_name = earcons::unused_name(&format!("My {name}"));
        match earcons::copy(&name, &copy_name) {
            Ok(_) => {
                fill_presets(hwnd, &copy_name);
                send(hwnd, ID_LIST, LB_SETCURSEL, ev, 0);
                crate::announce_for_screen_reader(format!("{name} is built in, so this change went into your own copy, {copy_name}"));
            }
            Err(e) => {
                message(hwnd, &format!("Couldn't make a copy of {name}: {e}"), false);
                return;
            }
        }
    }
    let result = SHOWN.with(|p| {
        let mut p = p.borrow_mut();
        p.sounds.insert(EVENTS[ev].key.into(), sound.clone());
        earcons::save(&p)
    });
    if let Err(e) = result {
        message(hwnd, &format!("Couldn't save the preset: {e}"), false);
    }
    send(hwnd, ID_LIST, LB_DELETESTRING, ev, 0);
    let line = framework::to_wide(&event_line(EVENTS[ev].key, EVENTS[ev].label));
    send(hwnd, ID_LIST, LB_INSERTSTRING, ev, line.as_ptr() as isize);
    send(hwnd, ID_LIST, LB_SETCURSEL, ev, 0);
    show_sound(hwnd);
    earcons::preview(&sound);
}

fn browse_sound(hwnd: HWND) {
    let Some(path) = file_dialog(hwnd, false, "Choose a sound (WAV file)", "Sound files (*.wav)\0*.wav\0All files\0*.*\0\0", "") else {
        show_sound(hwnd);
        return;
    };
    match earcons::sound_from_file(std::path::Path::new(&path)) {
        Ok(sound) => set_sound(hwnd, sound),
        Err(e) => {
            message(hwnd, &format!("That sound can't be used: {e}."), false);
            show_sound(hwnd);
        }
    }
}

/// An Open or Save dialog; the chosen path.
fn file_dialog(hwnd: HWND, save: bool, title: &str, filter: &str, default_name: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter = framework::to_wide(filter);
    let title = framework::to_wide(title);
    let ext = framework::to_wide(earcons::FILE_EXTENSION);
    let mut buf = [0u16; 1024];
    let initial: Vec<u16> = default_name.encode_utf16().take(1000).collect();
    buf[..initial.len()].copy_from_slice(&initial);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: if save { PCWSTR(ext.as_ptr()) } else { PCWSTR::null() },
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let ok = unsafe { if save { GetSaveFileNameW(&mut ofn).as_bool() } else { GetOpenFileNameW(&mut ofn).as_bool() } };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Handles the page's commands; true when it was one of them.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    const CBN_SELCHANGE: u16 = 1;
    const LBN_SELCHANGE: u16 = 1;
    match id {
        ID_PRESET if code == CBN_SELCHANGE => show_preset(hwnd),
        ID_LIST if code == LBN_SELCHANGE => show_sound(hwnd),
        ID_SOUND if code == CBN_SELCHANGE => {
            let index = send(hwnd, ID_SOUND, CB_GETCURSEL, 0, 0).max(0) as usize;
            if let Some(sound) = CHOICES.with(|c| c.borrow().get(index).cloned()) {
                if Some(&sound) != selected_event(hwnd).map(|ev| SHOWN.with(|p| p.borrow().sound(EVENTS[ev].key))).as_ref() {
                    set_sound(hwnd, sound);
                }
            }
        }
        ID_PLAY => {
            if let Some(ev) = selected_event(hwnd) {
                let sound = SHOWN.with(|p| p.borrow().sound(EVENTS[ev].key));
                if sound == Sound::None {
                    crate::announce_for_screen_reader("No sound".into());
                }
                earcons::preview(&sound);
            }
        }
        ID_BROWSE => browse_sound(hwnd),
        ID_NEW => {
            let from = SHOWN.with(|p| p.borrow().name.clone());
            let suggested = earcons::unused_name("My earcons");
            let Some(name) = crate::show_input_dialog(hwnd, &format!("Name of the new preset (a copy of {from}):"), "New Earcon Preset", &suggested) else { return true };
            let name = name.trim().to_string();
            if name.is_empty() {
                return true;
            }
            if earcons::preset_names().iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                message(hwnd, &format!("There is already a preset called {name}."), false);
                return true;
            }
            match earcons::copy(&from, &name) {
                Ok(_) => fill_presets(hwnd, &name),
                Err(e) => { message(hwnd, &format!("Couldn't make the preset: {e}"), false); }
            }
        }
        ID_RENAME => {
            let old = SHOWN.with(|p| p.borrow().name.clone());
            if earcons::is_built_in(&old) {
                message(hwnd, &format!("{old} is a built-in preset and can't be renamed. Use New to make your own copy."), false);
                return true;
            }
            let Some(name) = crate::show_input_dialog(hwnd, "New name of the preset:", "Rename Earcon Preset", &old) else { return true };
            let name = name.trim().to_string();
            if name.is_empty() || name == old {
                return true;
            }
            if earcons::preset_names().iter().any(|n| n.eq_ignore_ascii_case(&name) && !n.eq_ignore_ascii_case(&old)) {
                message(hwnd, &format!("There is already a preset called {name}."), false);
                return true;
            }
            let mut p = SHOWN.with(|p| p.borrow().clone());
            p.name = name.clone();
            match earcons::save(&p).and_then(|_| if old.eq_ignore_ascii_case(&name) { Ok(()) } else { earcons::delete(&old) }) {
                Ok(()) => fill_presets(hwnd, &name),
                Err(e) => { message(hwnd, &format!("Couldn't rename the preset: {e}"), false); }
            }
        }
        ID_DELETE => {
            let name = SHOWN.with(|p| p.borrow().name.clone());
            if earcons::is_built_in(&name) {
                message(hwnd, &format!("{name} is a built-in preset and can't be deleted."), false);
                return true;
            }
            if !message(hwnd, &format!("Delete the preset {name}?"), true) {
                return true;
            }
            match earcons::delete(&name) {
                Ok(()) => fill_presets(hwnd, "Standard"),
                Err(e) => { message(hwnd, &format!("Couldn't delete the preset: {e}"), false); }
            }
        }
        ID_IMPORT => {
            let filter = format!("Earcon presets (*.{0})\0*.{0}\0All files\0*.*\0\0", earcons::FILE_EXTENSION);
            if let Some(path) = file_dialog(hwnd, false, "Import an earcon preset", &filter, "") {
                match earcons::import(std::path::Path::new(&path)) {
                    Ok(name) => {
                        fill_presets(hwnd, &name);
                        message(hwnd, &format!("Imported the preset {name}. Choose OK to use it."), false);
                    }
                    Err(e) => { message(hwnd, &format!("Couldn't import it: {e}."), false); }
                }
            }
        }
        ID_EXPORT => {
            let name = SHOWN.with(|p| p.borrow().name.clone());
            let filter = format!("Earcon presets (*.{0})\0*.{0}\0\0", earcons::FILE_EXTENSION);
            let default = format!("{name}.{}", earcons::FILE_EXTENSION);
            if let Some(path) = file_dialog(hwnd, true, "Export the earcon preset", &filter, &default) {
                match earcons::export(&name, std::path::Path::new(&path)) {
                    Ok(()) => crate::announce_for_screen_reader(format!("Exported {name}")),
                    Err(e) => { message(hwnd, &format!("Couldn't export it: {e}."), false); }
                }
            }
        }
        _ => return false,
    }
    true
}
