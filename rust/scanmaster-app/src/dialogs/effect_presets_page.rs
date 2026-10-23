//! Preferences > Effect Presets: pick an effect, see its named presets,
//! and create, edit, rename or delete them. A preset holds every setting
//! of its effect. Changes are saved as soon as a button is pressed (not on
//! the dialog's OK), and a profile or document element that uses a preset
//! (chosen in Speech Settings > Effects) follows its edits.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, SendMessageW, ShowWindow, CB_GETCURSEL, CB_SETCURSEL, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT,
    LB_SETCURSEL, SW_HIDE, SW_SHOW,
};

use super::framework;
use crate::effect_presets::{self, EffectKind};

pub(crate) const ID_TYPE: i32 = 4541;
pub(crate) const ID_NAME: i32 = 4542;
pub(crate) const ID_LIST: i32 = 4543;
/// Edit boxes for up to four settings (4544..=4547).
pub(crate) const ID_FIELD0: i32 = 4544;
pub(crate) const ID_YES_NO: i32 = 4548;
pub(crate) const ID_NEW: i32 = 4549;
pub(crate) const ID_SAVE: i32 = 4550;
pub(crate) const ID_RENAME: i32 = 4551;
pub(crate) const ID_DELETE: i32 = 4552;
const ID_LIST_LABEL: i32 = 4756;
/// Labels of the four settings (4757..=4760).
const ID_LABEL0: i32 = 4757;
const ID_NOTE: i32 = 4761;
const MAX_FIELDS: i32 = 4;

/// Every control on the page, for the dialog's page switching.
pub(crate) const PAGE_IDS: &[i32] = &[
    4740, 4741, ID_TYPE, ID_LIST_LABEL, ID_LIST, 4742, ID_NAME,
    ID_LABEL0, ID_FIELD0, ID_LABEL0 + 1, ID_FIELD0 + 1, ID_LABEL0 + 2, ID_FIELD0 + 2, ID_LABEL0 + 3, ID_FIELD0 + 3,
    ID_YES_NO, ID_NEW, ID_SAVE, ID_RENAME, ID_DELETE, ID_NOTE,
];

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let listbox_class = framework::to_wide("LISTBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003; // CBS_DROPDOWNLIST
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "Effect Presets", 0, x, y, 200, 18, 4740);
    framework::control(hwnd, instance, &static_class, "&Effect:", 0, x, y + 30, 80, 18, 4741);
    let combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, x + 90, y + 28, 150, 200, ID_TYPE);
    for kind in effect_presets::ALL {
        let wide = framework::to_wide(kind.label());
        unsafe {
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "&Presets:", 0, x, y + 62, 80, 18, ID_LIST_LABEL);
    // LBS_NOTIFY | LBS_SORT-less | WS_VSCROLL | WS_BORDER
    framework::control(
        hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        x, y + 82, 200, 200, ID_LIST,
    );
    let fx = x + 220;
    framework::control(hwnd, instance, &static_class, "Preset &name:", 0, fx, y + 62, 120, 18, 4742);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, fx, y + 82, 220, 22, ID_NAME);
    for i in 0..MAX_FIELDS {
        let fy = y + 116 + i * 30;
        framework::control(hwnd, instance, &static_class, "", 0, fx, fy + 2, 130, 18, ID_LABEL0 + i);
        framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, fx + 140, fy, 80, 22, ID_FIELD0 + i);
    }
    // The yes/no setting (Gargle's square wave) takes the row of its field.
    framework::control(hwnd, instance, &button_class, "", framework::CHECKBOX_STYLE, fx, y + 146, 200, 20, ID_YES_NO);
    let by = y + 296;
    framework::control(hwnd, instance, &button_class, "Ne&w", framework::PUSHBUTTON_STYLE, x, by, 80, 24, ID_NEW);
    framework::control(hwnd, instance, &button_class, "&Save", framework::PUSHBUTTON_STYLE, x + 90, by, 80, 24, ID_SAVE);
    framework::control(hwnd, instance, &button_class, "&Rename", framework::PUSHBUTTON_STYLE, x + 180, by, 80, 24, ID_RENAME);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, x + 270, by, 80, 24, ID_DELETE);
    framework::control(
        hwnd, instance, &static_class,
        "Presets are saved when you press New, Save, Rename or Delete. Choose them for a voice or a document element in Speech Settings > Effects.",
        0, x, by + 36, 460, 36, ID_NOTE,
    );
}

fn item(hwnd: HWND, id: i32) -> Option<HWND> {
    unsafe { GetDlgItem(Some(hwnd), id).ok() }
}

fn kind(hwnd: HWND) -> EffectKind {
    let sel = item(hwnd, ID_TYPE).map_or(0, |c| unsafe { SendMessageW(c, CB_GETCURSEL, None, None).0 });
    effect_presets::ALL[sel.clamp(0, 7) as usize]
}

fn selected_name(hwnd: HWND) -> Option<String> {
    let list = item(hwnd, ID_LIST)?;
    let sel = unsafe { SendMessageW(list, LB_GETCURSEL, None, None).0 };
    if sel < 0 {
        return None;
    }
    let db = crate::preferences_db_for_dialogs()?;
    effect_presets::list(&db, kind(hwnd)).into_iter().nth(sel as usize).map(|(n, _)| n)
}

fn text(hwnd: HWND, id: i32) -> String {
    item(hwnd, id).map(framework::get_control_text).unwrap_or_default()
}

fn set_text(hwnd: HWND, id: i32, s: &str) {
    if let Some(c) = item(hwnd, id) {
        framework::set_control_text(c, s);
    }
}

fn format_value(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// Called once when the dialog loads its settings.
pub(crate) fn load(hwnd: HWND) {
    if let Some(c) = item(hwnd, ID_TYPE) {
        unsafe {
            if SendMessageW(c, CB_GETCURSEL, None, None).0 < 0 {
                let _ = SendMessageW(c, CB_SETCURSEL, Some(WPARAM(0)), None);
            }
        }
    }
    fill_list(hwnd, None);
    layout_fields(hwnd, false);
}

/// Called after the page is shown: hides the setting rows the chosen
/// effect doesn't have (page switching shows every control).
pub(crate) fn on_shown(hwnd: HWND) {
    layout_fields(hwnd, true);
}

/// Labels the setting rows for the chosen effect; with `visible`, also
/// shows exactly the rows it uses.
fn layout_fields(hwnd: HWND, visible: bool) {
    let fields = kind(hwnd).fields();
    for i in 0..MAX_FIELDS {
        let field = fields.get(i as usize);
        set_text(hwnd, ID_LABEL0 + i, field.map_or("", |f| f.label));
        let (label_shown, edit_shown) = match field {
            Some(f) if f.yes_no => (false, false),
            Some(_) => (true, true),
            None => (false, false),
        };
        if visible {
            for (id, on) in [(ID_LABEL0 + i, label_shown), (ID_FIELD0 + i, edit_shown)] {
                if let Some(c) = item(hwnd, id) {
                    unsafe {
                        let _ = ShowWindow(c, if on { SW_SHOW } else { SW_HIDE });
                    }
                }
            }
        }
    }
    let yes_no = fields.iter().position(|f| f.yes_no);
    if let Some(c) = item(hwnd, ID_YES_NO) {
        if let Some(i) = yes_no {
            framework::set_control_text(c, fields[i].label);
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOSIZE, SWP_NOZORDER};
                // Row `i` of the settings column.
                let mut rc = windows::Win32::Foundation::RECT::default();
                if let Some(e) = item(hwnd, ID_FIELD0 + i as i32) {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(e, &mut rc);
                    let mut pts = [windows::Win32::Foundation::POINT { x: rc.left, y: rc.top }];
                    windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(hwnd), &mut pts);
                    let _ = SetWindowPos(c, None, pts[0].x - framework::dpi_scale(hwnd, 140), pts[0].y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
                }
            }
        }
        if visible {
            unsafe {
                let _ = ShowWindow(c, if yes_no.is_some() { SW_SHOW } else { SW_HIDE });
            }
        }
    }
}

/// Refills the preset list for the chosen effect, selecting `select` (or
/// the first preset), and shows the selected preset.
fn fill_list(hwnd: HWND, select: Option<&str>) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let Some(list) = item(hwnd, ID_LIST) else { return };
    let presets = effect_presets::list(&db, kind(hwnd));
    unsafe {
        let _ = SendMessageW(list, LB_RESETCONTENT, None, None);
        for (name, _) in &presets {
            let wide = framework::to_wide(name);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let idx = select.and_then(|s| presets.iter().position(|(n, _)| n == s)).unwrap_or(0);
        if !presets.is_empty() {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(idx)), None);
        }
    }
    show_selected(hwnd);
}

/// Puts the selected preset's name and settings into the fields.
fn show_selected(hwnd: HWND) {
    let k = kind(hwnd);
    let values = match (selected_name(hwnd), crate::preferences_db_for_dialogs()) {
        (Some(name), Some(db)) => {
            set_text(hwnd, ID_NAME, &name);
            effect_presets::list(&db, k).into_iter().find(|(n, _)| *n == name).map(|(_, v)| v).unwrap_or_else(|| k.defaults())
        }
        _ => {
            set_text(hwnd, ID_NAME, "");
            k.defaults()
        }
    };
    put_values(hwnd, k, &values);
}

fn put_values(hwnd: HWND, k: EffectKind, values: &[f32]) {
    for (i, f) in k.fields().iter().enumerate() {
        let v = values.get(i).copied().unwrap_or(0.0);
        if f.yes_no {
            if let Some(c) = item(hwnd, ID_YES_NO) {
                framework::set_checked(c, v >= 0.5);
            }
            set_text(hwnd, ID_FIELD0 + i as i32, "");
        } else {
            set_text(hwnd, ID_FIELD0 + i as i32, &format_value(v));
        }
    }
    for i in k.fields().len() as i32..MAX_FIELDS {
        set_text(hwnd, ID_FIELD0 + i, "");
    }
}

/// The settings typed in the fields, or a message naming the bad one.
fn read_values(hwnd: HWND, k: EffectKind) -> Result<Vec<f32>, (i32, String)> {
    k.fields()
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if f.yes_no {
                return Ok(if item(hwnd, ID_YES_NO).is_some_and(framework::is_checked) { 1.0 } else { 0.0 });
            }
            let id = ID_FIELD0 + i as i32;
            text(hwnd, id)
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| (id, format!("{} must be a number.", f.label)))
        })
        .collect()
}

fn tell(hwnd: HWND, message: &str) {
    let _ = crate::show_message_box(hwnd, message, "Effect Presets");
}

fn focus(hwnd: HWND, id: i32) {
    if let Some(c) = item(hwnd, id) {
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(c));
        }
    }
}

fn confirm(hwnd: HWND, message: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let text = framework::to_wide(message);
    let title = framework::to_wide("Effect Presets");
    unsafe {
        MessageBoxW(Some(hwnd), windows::core::PCWSTR(text.as_ptr()), windows::core::PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES
    }
}

/// Handles the page's WM_COMMANDs; returns whether `id` was one of them.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    match id {
        ID_TYPE if code == 1 /* CBN_SELCHANGE */ => {
            fill_list(hwnd, None);
            layout_fields(hwnd, true);
        }
        ID_LIST if code == 1 /* LBN_SELCHANGE */ => show_selected(hwnd),
        ID_NEW => do_new(hwnd),
        ID_SAVE => do_save(hwnd),
        ID_RENAME => do_rename(hwnd),
        ID_DELETE => do_delete(hwnd),
        ID_TYPE | ID_LIST => {}
        _ => return false,
    }
    true
}

/// A new preset with the name typed (or "New preset", numbered to be
/// unique) and the effect's default settings.
fn do_new(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let k = kind(hwnd);
    let existing: Vec<String> = effect_presets::list(&db, k).into_iter().map(|(n, _)| n).collect();
    let typed = text(hwnd, ID_NAME).trim().to_string();
    let name = if !typed.is_empty() && !existing.iter().any(|n| n.eq_ignore_ascii_case(&typed)) {
        typed
    } else {
        (1..).map(|i| if i == 1 { "New preset".to_string() } else { format!("New preset {i}") })
            .find(|n| !existing.iter().any(|e| e.eq_ignore_ascii_case(n)))
            .unwrap()
    };
    match effect_presets::save(&db, k, &name, &k.defaults()) {
        Ok(()) => {
            fill_list(hwnd, Some(&name));
            focus(hwnd, ID_NAME);
        }
        Err(e) => tell(hwnd, &format!("Couldn't create the preset: {e}")),
    }
}

/// Saves the fields into the selected preset (or, with none selected, a
/// new one with the typed name).
fn do_save(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let k = kind(hwnd);
    let values = match read_values(hwnd, k) {
        Ok(v) => v,
        Err((id, message)) => {
            tell(hwnd, &message);
            focus(hwnd, id);
            return;
        }
    };
    let typed = text(hwnd, ID_NAME).trim().to_string();
    let selected = selected_name(hwnd);
    let name = match (&selected, typed.is_empty()) {
        (Some(s), _) => s.clone(),
        (None, false) => typed.clone(),
        (None, true) => {
            tell(hwnd, "Type a name for the preset first.");
            focus(hwnd, ID_NAME);
            return;
        }
    };
    let old = effect_presets::list(&db, k).into_iter().find(|(n, _)| *n == name).map(|(_, v)| v);
    if let Err(e) = effect_presets::save(&db, k, &name, &values) {
        tell(hwnd, &format!("Couldn't save the preset: {e}"));
        return;
    }
    let updated = old.map_or(0, |old| effect_presets::propagate(&db, k, &old, &values));
    fill_list(hwnd, Some(&name));
    let mut message = format!("Saved {} preset \"{name}\".", k.label());
    if updated > 0 {
        message.push_str(&format!(" {updated} voice setting(s) using it were updated."));
    }
    if selected.is_some() && !typed.is_empty() && typed != name {
        message.push_str(" To change its name, use Rename.");
    }
    tell(hwnd, &message);
}

fn do_rename(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let k = kind(hwnd);
    let Some(old_name) = selected_name(hwnd) else {
        tell(hwnd, "Select a preset to rename.");
        return;
    };
    let new_name = text(hwnd, ID_NAME).trim().to_string();
    if new_name.is_empty() || new_name == old_name {
        tell(hwnd, "Type the new name in the Preset name box, then press Rename.");
        focus(hwnd, ID_NAME);
        return;
    }
    let presets = effect_presets::list(&db, k);
    if presets.iter().any(|(n, _)| n.eq_ignore_ascii_case(&new_name) && !n.eq_ignore_ascii_case(&old_name)) {
        tell(hwnd, &format!("There is already a {} preset called \"{new_name}\".", k.label()));
        focus(hwnd, ID_NAME);
        return;
    }
    let Some((_, values)) = presets.into_iter().find(|(n, _)| *n == old_name) else { return };
    // Voices refer to a preset by its settings, so a rename changes nothing else.
    let result = effect_presets::save(&db, k, &new_name, &values).and_then(|()| {
        if new_name.eq_ignore_ascii_case(&old_name) { Ok(()) } else { effect_presets::delete(&db, k, &old_name) }
    });
    match result {
        Ok(()) => fill_list(hwnd, Some(&new_name)),
        Err(e) => tell(hwnd, &format!("Couldn't rename the preset: {e}")),
    }
}

fn do_delete(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let k = kind(hwnd);
    let Some(name) = selected_name(hwnd) else {
        tell(hwnd, "Select a preset to delete.");
        return;
    };
    if !confirm(hwnd, &format!("Delete the {} preset \"{name}\"? Voices using it keep its settings.", k.label())) {
        return;
    }
    match effect_presets::delete(&db, k, &name) {
        Ok(()) => {
            fill_list(hwnd, None);
            focus(hwnd, ID_LIST);
        }
        Err(e) => tell(hwnd, &format!("Couldn't delete the preset: {e}")),
    }
}
