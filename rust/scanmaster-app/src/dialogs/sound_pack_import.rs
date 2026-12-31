//! "Import Sound Pack": the file dialog and the message saying what was
//! imported or why nothing was. Used by Tools > Import Sound Pack,
//! Preferences > Earcons and the Voice Effects window. The reading itself is
//! `crate::sound_pack`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

use super::framework;
use crate::sound_pack::{self, Imported};

const TITLE: &str = "Import Sound Pack";

/// An Open or Save dialog; the chosen path. `default_ext` is added to a
/// saved name typed without one.
pub(crate) fn file_dialog(hwnd: HWND, save: bool, title: &str, filter: &str, default_name: &str, default_ext: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter = framework::to_wide(filter);
    let title = framework::to_wide(title);
    let ext = framework::to_wide(default_ext);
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
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    let ok = unsafe { if save { GetSaveFileNameW(&mut ofn).as_bool() } else { GetOpenFileNameW(&mut ofn).as_bool() } };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// Asks for a file, imports it and says what happened. None when nothing was
/// imported (cancelled, or the file couldn't be used).
pub(crate) fn import_with_dialog(hwnd: HWND) -> Option<Imported> {
    let filter = "Sound packs and earcon presets (*.smpack;*.smearcons)\0*.smpack;*.smearcons\0All files\0*.*\0\0";
    let path = file_dialog(hwnd, false, "Import a sound pack or earcon preset", filter, "", sound_pack::EXTENSION)?;
    let path = std::path::PathBuf::from(path);
    let result = match crate::preferences_db_for_dialogs() {
        Some(db) => sound_pack::import(&path, &db),
        None => Err("the settings database can't be opened".into()),
    };
    match result {
        Ok(done) => {
            let _ = crate::show_message_box(hwnd, &done.summary(), TITLE);
            Some(done)
        }
        Err(e) => {
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            scanmaster_core::logging::log_info("Sound pack", &format!("import of {file} failed: {e}"));
            let _ = crate::show_message_box(hwnd, &format!("Couldn't import {file}: {e}."), TITLE);
            None
        }
    }
}
