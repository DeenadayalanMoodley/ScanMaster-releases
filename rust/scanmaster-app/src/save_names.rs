//! What a Save As dialog's name box must say, given the file type chosen in the dialog.
//!
//! The Windows save dialog only adds its default extension to a name that has none, and it never changes
//! the extension when the type is changed. A name offered as "book.epub" therefore stayed "book.epub" after
//! "ScanMaster Documents" was chosen, and saving wrote an EPUB over the original. Here the name follows the
//! type: while the dialog is open (a hook changes the name box when the type is changed) and again when it
//! closes (for a name that has no extension, or a hook that did not run).
//!
//! The type tables are lists of extensions without the dot, one list per entry of the dialog's type list, in
//! the dialog's order. An empty list is an entry that takes any name ("All Files").

/// The longest of `exts` the name ends with (after a dot, with something in front of it), in the case it has
/// in the list. `ncc.html` is a name with a dot in it and is matched as it is.
pub fn matching_ext<'a>(name: &str, exts: &[&'a str]) -> Option<&'a str> {
    let lower = name.to_lowercase();
    let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
    exts.iter()
        .copied()
        .filter(|e| {
            let dotted = format!(".{}", e.to_lowercase());
            file.len() > dotted.len() && file.ends_with(&dotted)
        })
        .max_by_key(|e| e.len())
}

fn all_known<'a>(table: &'a [Vec<String>]) -> Vec<&'a str> {
    table.iter().flatten().map(String::as_str).collect()
}

/// The name with the extension of another listed type replaced by the chosen type's. A name without a
/// listed extension (no extension at all, or a dot that is part of the name, as in "v2.1 report") is left alone.
pub fn retype_known(name: &str, chosen: &[String], table: &[Vec<String>]) -> String {
    if chosen.is_empty() {
        return name.to_string();
    }
    let chosen_refs: Vec<&str> = chosen.iter().map(String::as_str).collect();
    if matching_ext(name, &chosen_refs).is_some() {
        return name.to_string();
    }
    match matching_ext(name, &all_known(table)) {
        Some(other) => {
            let stem = &name[..name.len() - other.len() - 1];
            // A type whose file name has a dot in it (ncc.html) is made from the bare name afterwards.
            if chosen[0].contains('.') { stem.to_string() } else { format!("{stem}.{}", chosen[0]) }
        }
        None => name.to_string(),
    }
}

/// The name for the chosen type: the extension of another listed type replaced, and a name with no listed
/// extension given the chosen type's (added after the whole name, so "v2.1 report" becomes
/// "v2.1 report.smdx", not "v2.smdx").
pub fn fit_extension(name: &str, chosen: &[String], table: &[Vec<String>]) -> String {
    let retyped = retype_known(name, chosen, table);
    let chosen_refs: Vec<&str> = chosen.iter().map(String::as_str).collect();
    if chosen.is_empty() || chosen[0].contains('.') || matching_ext(&retyped, &chosen_refs).is_some() {
        retyped
    } else {
        format!("{retyped}.{}", chosen[0])
    }
}

/// The entry (0-based) of the type list a file name belongs to, by its extension.
pub fn type_of_name(name: &str, table: &[Vec<String>]) -> Option<usize> {
    let ext = matching_ext(name, &all_known(table))?;
    table.iter().position(|exts| exts.iter().any(|e| e.eq_ignore_ascii_case(ext)))
}

/// What a closed Save As dialog means: the final name and the entry of the type list it is saved as.
/// `offered` is the name the dialog was opened with; `picked` what it returned; `filter_index` the 1-based
/// entry chosen.
///
/// - A name the user did not touch, with another type chosen: the name follows the type.
/// - A name the user typed with a listed extension of its own: the extension wins (the type follows it).
/// - A name with no listed extension: the chosen type's is added.
pub fn decide(picked: &str, offered: Option<&str>, filter_index: usize, table: &[Vec<String>]) -> (String, Option<usize>) {
    let chosen_at = filter_index.checked_sub(1).filter(|i| *i < table.len());
    let Some(chosen_at) = chosen_at else {
        // "All Files" or no entry: the name is what was typed.
        return (picked.to_string(), type_of_name(picked, table));
    };
    let chosen = &table[chosen_at];
    let chosen_refs: Vec<&str> = chosen.iter().map(String::as_str).collect();
    if chosen.is_empty() || matching_ext(picked, &chosen_refs).is_some() {
        return (picked.to_string(), Some(chosen_at));
    }
    let untouched = offered.is_some_and(|o| o.eq_ignore_ascii_case(picked));
    if !untouched {
        if let Some(typed) = type_of_name(picked, table) {
            return (picked.to_string(), Some(typed));
        }
    }
    (fit_extension(picked, chosen, table), Some(chosen_at))
}

use windows::core::{implement, w, Ref, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileSaveDialog, IFileDialog, IFileDialogEvents, IFileDialogEvents_Impl, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
    FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};

/// Follows the type list of an open Save As dialog: when the type is changed, the name box takes the new
/// type's extension.
#[implement(IFileDialogEvents)]
struct TypeEvents {
    table: Vec<Vec<String>>,
}

#[allow(non_snake_case)]
impl IFileDialogEvents_Impl for TypeEvents_Impl {
    fn OnFileOk(&self, _: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnFolderChanging(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnFolderChange(&self, _: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSelectionChange(&self, _: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnShareViolation(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> windows::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDE_SHAREVIOLATION_RESPONSE(0))
    }
    fn OnTypeChange(&self, dialog: Ref<'_, IFileDialog>) -> windows::core::Result<()> {
        let Some(dialog) = dialog.as_ref() else { return Ok(()) };
        let index = unsafe { dialog.GetFileTypeIndex()? } as usize;
        let name = unsafe { dialog.GetFileName()? };
        let current = unsafe { name.to_string().unwrap_or_default() };
        unsafe { CoTaskMemFree(Some(name.0 as *const _)) };
        if let Some(chosen) = index.checked_sub(1).and_then(|i| self.table.get(i)) {
            let renamed = retype_known(&current, chosen, &self.table);
            if renamed != current {
                let wide: Vec<u16> = renamed.encode_utf16().chain(std::iter::once(0)).collect();
                unsafe { dialog.SetFileName(PCWSTR(wide.as_ptr()))? };
            }
        }
        Ok(())
    }
    fn OnOverwrite(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> windows::core::Result<FDE_OVERWRITE_RESPONSE> {
        Ok(FDE_OVERWRITE_RESPONSE(0))
    }
}

/// A Save As dialog (the system's own, as File > Save As always had) whose name box follows the type chosen.
/// `types` are the entries of the type list, each a label and its extensions; with `all_files` an
/// "All Files" entry follows them. `offered` is the full name to start from. Returns the path picked and
/// the 1-based entry of the type list chosen (`types.len() + 1` is "All Files"), `Ok(None)` when cancelled.
pub fn pick_save(
    owner: HWND,
    title: Option<&str>,
    offered: Option<&std::path::Path>,
    types: &[(String, Vec<String>)],
    all_files: bool,
    overwrite_prompt: bool,
) -> windows::core::Result<Option<(std::path::PathBuf, usize)>> {
    let mut table: Vec<Vec<String>> = types.iter().map(|(_, e)| e.clone()).collect();
    if all_files {
        table.push(Vec::new());
    }
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut names: Vec<Vec<u16>> = Vec::new();
        let mut specs: Vec<(usize, usize)> = Vec::new();
        for (label, exts) in types {
            let pattern = exts.iter().map(|e| if e.contains('.') { e.clone() } else { format!("*.{e}") }).collect::<Vec<_>>().join(";");
            names.push(label.encode_utf16().chain(std::iter::once(0)).collect());
            names.push(pattern.encode_utf16().chain(std::iter::once(0)).collect());
            specs.push((names.len() - 2, names.len() - 1));
        }
        if all_files {
            names.push("All Files (*.*)".encode_utf16().chain(std::iter::once(0)).collect());
            names.push("*.*".encode_utf16().chain(std::iter::once(0)).collect());
            specs.push((names.len() - 2, names.len() - 1));
        }
        let filter: Vec<COMDLG_FILTERSPEC> = specs
            .iter()
            .map(|(n, p)| COMDLG_FILTERSPEC { pszName: PCWSTR(names[*n].as_ptr()), pszSpec: PCWSTR(names[*p].as_ptr()) })
            .collect();
        dialog.SetFileTypes(&filter)?;
        let offered_text = offered.map(|p| p.to_string_lossy().into_owned());
        let start = offered_text.as_deref().and_then(|o| type_of_name(o, &table)).unwrap_or(0);
        dialog.SetFileTypeIndex(start as u32 + 1)?;
        let mut options = dialog.GetOptions()?;
        options |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if overwrite_prompt {
            options |= FOS_OVERWRITEPROMPT;
        }
        dialog.SetOptions(options)?;
        if let Some(title) = title {
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            dialog.SetTitle(PCWSTR(wide.as_ptr()))?;
        }
        if let Some(path) = offered {
            if let Some(name) = path.file_name() {
                let wide: Vec<u16> = name.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
                dialog.SetFileName(PCWSTR(wide.as_ptr()))?;
            }
            if let Some(folder) = path.parent().filter(|d| d.is_dir()) {
                let wide: Vec<u16> = folder.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) {
                    let _ = dialog.SetFolder(&item);
                }
            }
        }
        let events: IFileDialogEvents = TypeEvents { table: table.clone() }.into();
        let cookie = dialog.Advise(&events)?;
        let shown = dialog.Show(Some(owner));
        let _ = dialog.Unadvise(cookie);
        if shown.is_err() {
            // Cancelled (HRESULT_FROM_WIN32(ERROR_CANCELLED)) is not a failure.
            return match shown {
                Err(e) if e.code().0 as u32 == 0x8007_04C7 => Ok(None),
                Err(e) => Err(e),
                Ok(()) => Ok(None),
            };
        }
        let item = dialog.GetResult()?;
        let path: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let picked = path.to_string().unwrap_or_default();
        CoTaskMemFree(Some(path.0 as *const _));
        let index = dialog.GetFileTypeIndex()? as usize;
        let _ = w!("");
        Ok(Some((std::path::PathBuf::from(picked), index)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Vec<Vec<String>> {
        [&["smdx"][..], &["txt"], &["html", "htm"], &["epub"], &["opf"], &["ncc.html"]]
            .iter()
            .map(|e| e.iter().map(|s| s.to_string()).collect())
            .collect()
    }

    #[test]
    fn changing_the_type_changes_the_extension_of_the_offered_name() {
        let t = table();
        // The reported bug: offered as book.epub, "ScanMaster Documents" chosen, name not touched.
        assert_eq!(decide("C:\\b\\book.epub", Some("C:\\b\\book.epub"), 1, &t), ("C:\\b\\book.smdx".to_string(), Some(0)));
        assert_eq!(decide("C:\\b\\book.epub", Some("C:\\b\\book.epub"), 2, &t).0, "C:\\b\\book.txt");
        assert_eq!(decide("C:\\b\\Book.EPUB", Some("C:\\b\\book.epub"), 1, &t).0, "C:\\b\\Book.smdx");
    }

    #[test]
    fn the_name_already_of_the_chosen_type_is_left_alone() {
        let t = table();
        assert_eq!(decide("C:\\b\\book.htm", Some("C:\\b\\book.epub"), 3, &t), ("C:\\b\\book.htm".to_string(), Some(2)));
        assert_eq!(decide("C:\\b\\book.smdx", None, 1, &t).1, Some(0));
    }

    #[test]
    fn an_extension_the_user_typed_wins_over_the_type_in_the_list() {
        let t = table();
        // The box was changed from the offered name, and says .txt: that is what is written.
        assert_eq!(decide("C:\\b\\other.txt", Some("C:\\b\\book.epub"), 1, &t), ("C:\\b\\other.txt".to_string(), Some(1)));
    }

    #[test]
    fn a_name_with_dots_in_it_gets_the_extension_after_the_whole_name() {
        let t = table();
        assert_eq!(decide("C:\\b\\v2.1 report", None, 1, &t).0, "C:\\b\\v2.1 report.smdx");
        assert_eq!(decide("C:\\b\\v2.1 report", None, 3, &t).0, "C:\\b\\v2.1 report.html");
        assert_eq!(decide("C:\\b\\notes.final", None, 2, &t).0, "C:\\b\\notes.final.txt");
        // ...and one that has a listed extension after the dots changes only that.
        assert_eq!(decide("C:\\b\\v2.1 report.epub", Some("C:\\b\\v2.1 report.epub"), 1, &t).0, "C:\\b\\v2.1 report.smdx");
    }

    #[test]
    fn a_folder_with_a_dot_is_not_taken_for_an_extension() {
        let t = table();
        assert_eq!(matching_ext("C:\\books.epub\\name", &["epub"]), None);
        assert_eq!(decide("C:\\books.epub\\name", None, 1, &t).0, "C:\\books.epub\\name.smdx");
    }

    #[test]
    fn all_files_takes_the_name_as_it_is() {
        let t = table();
        assert_eq!(decide("C:\\b\\book.epub", Some("C:\\b\\book.epub"), 7, &t), ("C:\\b\\book.epub".to_string(), Some(3)));
        assert_eq!(decide("C:\\b\\readme", None, 7, &t), ("C:\\b\\readme".to_string(), None));
    }

    #[test]
    fn a_name_that_is_only_an_extension_is_a_name() {
        let t = table();
        assert_eq!(decide("C:\\b\\.epub", None, 1, &t).0, "C:\\b\\.epub.smdx");
    }

    #[test]
    fn the_name_box_follows_the_type_while_the_dialog_is_open() {
        let t = table();
        assert_eq!(retype_known("book.epub", &t[0], &t), "book.smdx");
        assert_eq!(retype_known("book", &t[0], &t), "book"); // nothing to replace: the extension is added when it closes
        assert_eq!(retype_known("v2.1 report", &t[0], &t), "v2.1 report");
        assert_eq!(retype_known("book.epub", &t[5], &t), "book"); // a DAISY 2.02 book is named by its folder
    }
}
