//! Help: the help pages (help\*.html, shipped next to the program) open in
//! the default web browser, as real HTML - headings, links, lists and tables
//! a screen reader moves through in browse mode, and the browser's own find.
//! The help used to be shown in a window of its own as plain text, without
//! headings or links to move by (and with each page's style sheet as text).

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;

use super::framework;

/// Opens the manual's first page (`index`).
pub(crate) fn show_help_dialog(hwnd_owner: HWND) {
    show_help_topic(hwnd_owner, None);
}

/// Opens help page `topic` (its file name without ".html", such as
/// "keyboard_shortcuts"), or the first page, in the default browser.
pub(crate) fn show_help_topic(hwnd_owner: HWND, topic: Option<&str>) {
    show_help_section(hwnd_owner, topic, "");
}

/// Opens help page `topic` at the section with id `section` ("" for the page).
pub(crate) fn show_help_section(hwnd_owner: HWND, topic: Option<&str>, section: &str) {
    let page = format!("{}.html", topic.unwrap_or("index"));
    let Some(path) = find_help_dir().map(|dir| dir.join(&page)).filter(|p| p.is_file()) else {
        let _ = crate::show_message_box(hwnd_owner, &format!("The help page {page} is missing: the help folder should be next to Scan Master's program folder."), "Help");
        return;
    };
    let target = super::help_map::target_for(&path, section);
    // Test hook: write the address to a file instead of opening a browser.
    if let Ok(log) = std::env::var("SCANMASTER_TEST_HELP_LOG") {
        if !log.is_empty() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                let _ = writeln!(f, "{target}");
            }
            return;
        }
    }
    let file = framework::to_wide(&target);
    let verb = framework::to_wide("open");
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            Some(hwnd_owner),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    // ShellExecute returns a value above 32 when it worked.
    if result.0 as isize <= 32 {
        let _ = crate::show_message_box(hwnd_owner, &format!("The help couldn't be opened in a web browser. The page is {}", path.display()), "Help");
    }
}

/// F1 in a dialog opens that dialog's help section. A hook on this thread's
/// message queue sees the key whichever loop is running (the main one or a
/// dialog's own), and swallows it when the window it is for has an entry in
/// the help map. The main window keeps its own F1 (the User Manual).
pub(crate) fn install_f1_hook() {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_GETMESSAGE};
    unsafe {
        let thread = windows::Win32::System::Threading::GetCurrentThreadId();
        let _ = SetWindowsHookExW(WH_GETMESSAGE, Some(f1_hook), None, thread);
    }
}

/// The class name of window `hwnd`.
fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

unsafe extern "system" fn f1_hook(code: i32, wparam: windows::Win32::Foundation::WPARAM, lparam: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F1, VK_MENU, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, GetAncestor, GA_ROOT, MSG, PM_REMOVE, WM_KEYDOWN, WM_NULL};
    // Only a message being taken off the queue (PM_REMOVE), not one peeked at.
    if code >= 0 && wparam.0 as u32 == PM_REMOVE.0 && lparam.0 != 0 {
        let msg = &mut *(lparam.0 as *mut MSG);
        if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_F1.0 as usize {
            let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| GetKeyState(vk.0 as i32) < 0;
            if !down(VK_CONTROL) && !down(VK_SHIFT) && !down(VK_MENU) {
                let root = GetAncestor(msg.hwnd, GA_ROOT);
                if !root.0.is_null() {
                    let class = class_of(root);
                    // Pressing F1 to assign it as a shortcut must reach the capture window.
                    if class != "ScanMasterKeyCaptureClass" {
                        if let Some((page, section)) = super::help_map::help_for_class(&class) {
                            let section = if class == "ScanMasterPreferencesDialogClass" {
                                super::preferences::current_category(root).map(super::help_map::preferences_section).unwrap_or_default()
                            } else {
                                section.to_string()
                            };
                            msg.message = WM_NULL;
                            show_help_section(root, Some(page), &section);
                        }
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// The help folder: next to the program's folder (`help` beside `app`), in
/// it, or (when run from the build folders) up from the working folder.
fn find_help_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)) {
        candidates.push(exe_dir.join("..").join("help"));
        candidates.push(exe_dir.join("help"));
        candidates.push(exe_dir.join("..").join("..").join("..").join("help"));
    }
    candidates.extend([PathBuf::from("help"), PathBuf::from("../help"), PathBuf::from("../../help")]);
    candidates
        .into_iter()
        .find(|c| c.join("index.html").is_file())
        .map(|c| std::fs::canonicalize(&c).map(|p| PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"))).unwrap_or(c))
}

#[cfg(test)]
mod tests {
    /// Every help page: a language, a title, the shared style sheet, one h1,
    /// headings that never skip a level, unique ids, and every link going to
    /// a page that exists (and to an id on it).
    #[test]
    fn help_pages_are_sound() {
        let dir = super::find_help_dir().expect("help folder");
        let pages: Vec<(String, String)> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("html"))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(e.path()).unwrap()))
            .collect();
        assert!(pages.len() >= 13, "pages: {}", pages.len());
        let id_re = regex::Regex::new(r#"\sid="([^"]+)""#).unwrap();
        let ids: std::collections::HashMap<&str, std::collections::HashSet<String>> =
            pages.iter().map(|(n, h)| (n.as_str(), id_re.captures_iter(h).map(|c| c[1].to_string()).collect())).collect();
        let heading_re = regex::Regex::new(r"<h([1-6])[\s>]").unwrap();
        let href_re = regex::Regex::new(r#"href="([^"]+)""#).unwrap();
        let mut problems = Vec::new();
        for (name, html) in &pages {
            if !html.contains("<html lang=\"en\">") {
                problems.push(format!("{name}: no language"));
            }
            if !html.contains("<title>") || !html.contains("href=\"help.css\"") {
                problems.push(format!("{name}: no title or style sheet"));
            }
            if html.contains("<style>") {
                problems.push(format!("{name}: has its own style block"));
            }
            let levels: Vec<u32> = heading_re.captures_iter(html).map(|c| c[1].parse().unwrap()).collect();
            if levels.iter().filter(|&&l| l == 1).count() != 1 || levels.first() != Some(&1) {
                problems.push(format!("{name}: must start with exactly one h1 ({levels:?})"));
            }
            for pair in levels.windows(2) {
                if pair[1] > pair[0] + 1 {
                    problems.push(format!("{name}: an h{} follows an h{}", pair[1], pair[0]));
                }
            }
            let all_ids: Vec<String> = id_re.captures_iter(html).map(|c| c[1].to_string()).collect();
            if all_ids.len() != ids[name.as_str()].len() {
                problems.push(format!("{name}: an id is used twice"));
            }
            for c in href_re.captures_iter(html) {
                let href = &c[1];
                // #display-settings opens the display settings panel (help.js).
                if href.contains("://") || href.starts_with("mailto:") || href.ends_with(".css") || href == "#display-settings" {
                    continue;
                }
                let (file, frag) = href.split_once('#').unwrap_or((href, ""));
                let target = if file.is_empty() { name.as_str() } else { file };
                match ids.get(target) {
                    None => problems.push(format!("{name}: link to missing page {href}")),
                    Some(set) if !frag.is_empty() && !set.contains(frag) => problems.push(format!("{name}: link to missing section {href}")),
                    _ => {}
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    /// The help as committed is what scripts/build-help.py makes (its
    /// contents, ids and links are generated): run it after changing a page.
    #[test]
    fn help_is_built() {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-help.py");
        let Ok(out) = std::process::Command::new("python").arg(&script).arg("--check").output() else { return };
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn the_help_folder_is_found_from_the_build() {
        let dir = super::find_help_dir().expect("help folder");
        assert!(dir.join("keyboard_shortcuts.html").is_file());
        assert!(!dir.to_string_lossy().starts_with(r"\\?\"), "a plain path the browser can open: {}", dir.display());
    }
}
