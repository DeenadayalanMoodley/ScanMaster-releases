//! Read Only (Edit > Read Only): which files open read only, and which commands change a document.
//!
//! A document is read only or not, tab by tab. The setting is never stored in a file. A file that cannot be
//! saved where it is (it has the read-only attribute, or its folder or share does not allow writing) opens read
//! only, and so, if Preferences ask for it, does a file marked as downloaded from the internet. Unchecking
//! Edit > Read Only lets the person edit; saving then says what is in the way and offers Save As.

use std::path::Path;

/// Why a file opened read only, in words for a person.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum Reason {
    /// The file has the read-only attribute.
    Attribute,
    /// Windows refuses to open the file for writing (a read-only share or folder, or permissions).
    NotWritable,
    /// The file carries a "downloaded from the internet" mark (Zone.Identifier, zone 3 or 4).
    Internet,
}

impl Reason {
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Reason::Attribute => "it is marked read only in Windows",
            Reason::NotWritable => "Windows does not allow changes to it where it is stored",
            Reason::Internet => "it was downloaded from the internet or came as an attachment",
        }
    }
}

/// True if the file has the read-only attribute.
pub(crate) fn has_read_only_attribute(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

/// True if Windows refuses to open the file for writing because of permissions (not because another program
/// has it open, which says nothing about whether the person may change it).
pub(crate) fn refuses_writing(path: &Path) -> bool {
    match std::fs::OpenOptions::new().append(true).open(path) {
        Ok(_) => false,
        Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

/// The zone of the "mark of the web" (Zone.Identifier stream) on the file, if it has one.
pub(crate) fn internet_zone(path: &Path) -> Option<u32> {
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    let text = std::fs::read_to_string(std::path::PathBuf::from(stream)).ok()?;
    parse_zone(&text)
}

fn parse_zone(text: &str) -> Option<u32> {
    text.lines().find_map(|l| l.trim().strip_prefix("ZoneId=")).and_then(|z| z.trim().parse().ok())
}

/// Why this file should open read only, given the two preferences; `None` if it should open editable.
pub(crate) fn open_reason(path: &Path, protected_files: bool, internet_files: bool) -> Option<Reason> {
    if protected_files {
        if has_read_only_attribute(path) {
            return Some(Reason::Attribute);
        }
        if refuses_writing(path) {
            return Some(Reason::NotWritable);
        }
    }
    if internet_files && internet_zone(path).is_some_and(|z| z >= 3) {
        return Some(Reason::Internet);
    }
    None
}

/// Removes the read-only attribute (only ever on the person's say-so).
pub(crate) fn clear_read_only_attribute(path: &Path) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions)
}

/// True for the commands that change the document, which Read Only blocks. Reading, searching, selecting,
/// copying, speaking, moving about and exporting are not in it.
pub(crate) fn is_editing_command(id: usize, ids: &EditingIds) -> bool {
    ids.exact.contains(&id) || ids.ranges.iter().any(|(a, b)| (*a..=*b).contains(&id))
}

/// The command numbers `is_editing_command` tests against (built in `main.rs`, which owns the numbers).
pub(crate) struct EditingIds {
    pub(crate) exact: Vec<usize>,
    pub(crate) ranges: Vec<(usize, usize)>,
}

/// Keys that put text into the document or take it out, as the key filter sees them (virtual key codes).
/// `ctrl`, `alt` and `shift` say which modifiers are held.
pub(crate) fn key_changes_text(vk: u16, ctrl: bool, alt: bool, shift: bool, in_table: bool) -> bool {
    if alt && !ctrl {
        return false;
    }
    if ctrl {
        // Paste, cut, undo, redo, bold, italic, underline, and the word deletes, Enter and Backspace.
        // (Every other chord is a menu command, and `handle_command` refuses the ones that change text.)
        return !alt && matches!(vk, 0x56 | 0x58 | 0x5A | 0x59 | 0x42 | 0x49 | 0x55 | 0x08 | 0x2E | 0x0D);
    }
    if shift && matches!(vk, 0x2E | 0x2D) {
        return true; // Shift+Delete cuts, Shift+Insert pastes
    }
    if vk == 0x09 {
        return !in_table; // Tab in a table moves to the next cell
    }
    matches!(vk, 0x08 | 0x0D | 0x20 | 0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sm-readonly-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_plain_file_opens_editable() {
        let p = scratch("plain.md");
        std::fs::write(&p, "# x").unwrap();
        assert_eq!(open_reason(&p, true, true), None);
    }

    #[test]
    fn the_read_only_attribute_opens_read_only_and_can_be_cleared() {
        let p = scratch("attr.md");
        std::fs::write(&p, "# x").unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms).unwrap();
        assert_eq!(open_reason(&p, true, false), Some(Reason::Attribute));
        assert_eq!(open_reason(&p, false, false), None, "the preference turns it off");
        clear_read_only_attribute(&p).unwrap();
        assert_eq!(open_reason(&p, true, false), None);
    }

    #[test]
    fn the_mark_of_the_web_is_read_and_only_matters_when_asked_for() {
        let p = scratch("zone.md");
        std::fs::write(&p, "# x").unwrap();
        std::fs::write(format!("{}:Zone.Identifier", p.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert_eq!(internet_zone(&p), Some(3));
        assert_eq!(open_reason(&p, true, false), None, "default: downloads still open editable");
        assert_eq!(open_reason(&p, true, true), Some(Reason::Internet));
        // The person's own computer and intranet zones (0-2) are not "from the internet".
        std::fs::write(format!("{}:Zone.Identifier", p.display()), "[ZoneTransfer]\r\nZoneId=1\r\n").unwrap();
        assert_eq!(open_reason(&p, true, true), None);
    }

    #[test]
    fn zone_text_is_parsed() {
        assert_eq!(parse_zone("[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=x"), Some(3));
        assert_eq!(parse_zone("garbage"), None);
    }

    #[test]
    fn typing_keys_are_text_changes_and_moving_keys_are_not() {
        assert!(key_changes_text(0x41, false, false, false, false)); // A
        assert!(key_changes_text(0x20, false, false, false, false)); // Space
        assert!(key_changes_text(0x08, false, false, false, false)); // Backspace
        assert!(key_changes_text(0x56, true, false, false, false)); // Ctrl+V
        assert!(key_changes_text(0x58, true, false, false, false)); // Ctrl+X
        assert!(key_changes_text(0x2E, false, false, true, false)); // Shift+Delete
        assert!(!key_changes_text(0x43, true, false, false, false)); // Ctrl+C copies
        assert!(!key_changes_text(0x41, true, false, false, false)); // Ctrl+A selects
        assert!(!key_changes_text(0x25, false, false, false, false)); // Left arrow
        assert!(!key_changes_text(0x28, false, false, true, false)); // Shift+Down selects
        assert!(!key_changes_text(0x70, false, false, false, false)); // F1
        assert!(!key_changes_text(0x46, false, true, false, false)); // Alt+F opens a menu
        assert!(key_changes_text(0x09, false, false, false, false)); // Tab types a tab
        assert!(!key_changes_text(0x09, false, false, false, true)); // Tab in a table moves
    }

    #[test]
    fn editing_commands_match_by_number_and_by_range() {
        let ids = EditingIds { exact: vec![5, 9], ranges: vec![(100, 110)] };
        assert!(is_editing_command(5, &ids));
        assert!(is_editing_command(105, &ids));
        assert!(!is_editing_command(6, &ids));
        assert!(!is_editing_command(111, &ids));
    }
}
