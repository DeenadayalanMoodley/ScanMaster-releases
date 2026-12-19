//! File > Export as PDF: the searchable (tagged, text) PDF, or only the pictures of the scanned
//! pages. The choice is remembered. The document and its file are left as they are.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};

const TITLE: &str = "Export as PDF";
const SETTING: &str = "prefs.export_pdf_pictures";

static RESULT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The file to write and whether it is to hold the pictures only.
fn ask(owner: HWND, stem: &str, pictures_first: bool) -> Option<(std::path::PathBuf, bool)> {
    let mut file = [0u16; 1024];
    let name: Vec<u16> = format!("{stem}.pdf").encode_utf16().take(file.len() - 1).collect();
    file[..name.len()].copy_from_slice(&name);
    let filter = crate::dialogs::framework::to_wide("Searchable PDF, the text tagged for screen readers\0*.pdf\0PDF of the scanned page pictures only\0*.pdf\0");
    let title = crate::dialogs::framework::to_wide(TITLE);
    let extension = crate::dialogs::framework::to_wide("pdf");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: if pictures_first { 2 } else { 1 },
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(extension.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some((std::path::PathBuf::from(String::from_utf16_lossy(&file[..len])), ofn.nFilterIndex == 2))
}

pub(crate) fn start(owner: HWND) {
    let Some(doc) = crate::document_for_checking() else {
        let _ = crate::show_message_box(owner, "No document is open.", TITLE);
        return;
    };
    let stem = crate::with_active_tab(|t| t.file_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned())).flatten().unwrap_or_else(|| "Document".to_string());
    let db = crate::preferences_db_for_dialogs();
    let pictures_first = db.as_ref().is_some_and(|db| db.get_setting_bool(SETTING, false));
    let Some((path, pictures)) = ask(owner, &stem, pictures_first) else { return };
    if let Some(db) = &db {
        let _ = db.set_setting_bool(SETTING, pictures);
    }
    crate::announce_for_screen_reader("Exporting the PDF.".to_string());
    let owner_raw = owner.0 as usize;
    std::thread::spawn(move || {
        let made = if pictures {
            scanmaster_core::picture_pdf::export_picture_pdf(&doc).map(|(bytes, without)| {
                let note = if without > 0 { format!(" {without} page(s) with no scanned picture were left out.") } else { String::new() };
                (bytes, note)
            })
        } else {
            scanmaster_core::tagged_pdf::export_tagged_pdf_dated(&doc, &chrono::Local::now().format("%-d %B %Y").to_string()).map(|(bytes, report)| {
                let note = if report.images_without_alt > 0 { format!(" {} picture(s) have no alternative text.", report.images_without_alt) } else { String::new() };
                (bytes, note)
            })
        };
        let text = match made.and_then(|(bytes, note)| crate::safe_write::write_atomically(&path, &bytes).map(|()| note)) {
            Ok(note) => format!("The PDF was exported to {}.{note}", path.display()),
            Err(e) => format!("The PDF was not exported. {e}"),
        };
        *RESULT.lock().unwrap() = Some(text);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(owner_raw as *mut _)), crate::WM_PDF_EXPORT_DONE, Default::default(), Default::default());
        }
    });
}

/// Shows the result (on the UI thread).
pub(crate) fn finished(owner: HWND) {
    if let Some(text) = RESULT.lock().unwrap().take() {
        let _ = crate::show_message_box(owner, &text, TITLE);
    }
}
