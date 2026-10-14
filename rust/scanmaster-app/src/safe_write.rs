//! Writes a file so that the previous version survives any failure: the bytes
//! go to a temporary file beside the target, are flushed to disk, and only then
//! replace the target. Saving used to write straight over the document, so a
//! full disk or a crash halfway left it truncated.

use std::io::Write;
use std::path::{Path, PathBuf};

fn temp_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{}.tmp", std::process::id()));
    target.with_file_name(name)
}

/// Replaces `target` with `bytes`, or leaves it exactly as it was and says why.
pub(crate) fn write_atomically(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = temp_path(target);
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // On Windows this replaces an existing file in one operation.
        std::fs::rename(&tmp, target)
    })();
    match result {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("failed to write {}: {e}", target.display()))
        }
    }
}

/// Copies `target` to `target.bak` when it exists; the error says why not.
pub(crate) fn make_backup(target: &Path) -> Result<(), String> {
    if !target.is_file() {
        return Ok(());
    }
    let mut bak = target.as_os_str().to_os_string();
    bak.push(".bak");
    std::fs::copy(target, &bak).map(|_| ()).map_err(|e| format!("could not back up {} first: {e}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("scanmaster_safe_write_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn replaces_an_existing_file_and_leaves_no_temporary_file() {
        let d = dir("replace");
        let f = d.join("doc.smdx");
        std::fs::write(&f, b"old").unwrap();
        write_atomically(&f, b"new contents").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new contents");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "a temporary file was left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Real bug this guards against: saving wrote over the only copy, so a failed
    /// write left a truncated document.
    #[cfg(windows)]
    #[test]
    fn a_failed_replacement_keeps_the_old_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("fail");
        let f = d.join("doc.smdx");
        std::fs::write(&f, b"precious").unwrap();
        // Hold the target open without sharing: it can't be replaced.
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
        assert!(write_atomically(&f, b"replacement").is_err());
        drop(_lock);
        assert_eq!(std::fs::read(&f).unwrap(), b"precious");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "a temporary file was left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_file_is_created() {
        let d = dir("create");
        let f = d.join("fresh.txt");
        write_atomically(&f, b"x").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn backup_copies_the_file_and_ignores_a_missing_one() {
        let d = dir("backup");
        let f = d.join("doc.txt");
        make_backup(&f).unwrap();
        std::fs::write(&f, b"v1").unwrap();
        make_backup(&f).unwrap();
        assert_eq!(std::fs::read(d.join("doc.txt.bak")).unwrap(), b"v1");
        let _ = std::fs::remove_dir_all(&d);
    }
}
