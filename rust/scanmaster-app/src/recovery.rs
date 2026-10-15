//! Copies of the documents being edited that have not been saved, kept apart from the
//! files themselves, so that a crash or a power cut does not lose them. Each open,
//! changed document (named or not, in the foreground or not) has one copy; it is
//! removed when the document is saved or closed on purpose, so what is found at the
//! next start belongs to a session that did not end properly.

use crate::safe_write::write_atomically;
use std::path::{Path, PathBuf};

/// What is known about a recovered document besides its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub session: u32,
    pub tab_id: u64,
    pub label: String,
    pub original_path: Option<String>,
    pub saved_unix: u64,
    pub document_file: PathBuf,
    pub meta_file: PathBuf,
}

#[derive(Clone)]
pub(crate) struct RecoveryStore {
    dir: PathBuf,
}

fn stem(session: u32, tab_id: u64) -> String {
    format!("doc-{session}-{tab_id}")
}

impl RecoveryStore {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Writes (replacing the earlier one) the copy of one document: its `.smdx` bytes
    /// and a small file naming it.
    pub(crate) fn write(&self, session: u32, tab_id: u64, label: &str, original_path: Option<&Path>, smdx_bytes: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("could not make the recovery folder: {e}"))?;
        let name = stem(session, tab_id);
        write_atomically(&self.dir.join(format!("{name}.smdx")), smdx_bytes)?;
        let meta = serde_json::json!({
            "label": label,
            "originalPath": original_path.map(|p| p.to_string_lossy().to_string()),
            "savedUnix": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        });
        write_atomically(&self.dir.join(format!("{name}.json")), meta.to_string().as_bytes())
    }

    /// Removes one document's copy.
    pub(crate) fn remove(&self, session: u32, tab_id: u64) {
        let name = stem(session, tab_id);
        let _ = std::fs::remove_file(self.dir.join(format!("{name}.smdx")));
        let _ = std::fs::remove_file(self.dir.join(format!("{name}.json")));
    }

    /// Removes every copy made by this session (it ended properly).
    pub(crate) fn remove_session(&self, session: u32) {
        let prefix = format!("doc-{session}-");
        if let Ok(read) = std::fs::read_dir(&self.dir) {
            for e in read.flatten() {
                if e.file_name().to_string_lossy().starts_with(&prefix) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    /// Copies left by sessions that are not running any more, oldest first.
    pub(crate) fn left_behind(&self, is_running: &dyn Fn(u32) -> bool) -> Vec<Entry> {
        let mut found = Vec::new();
        let Ok(read) = std::fs::read_dir(&self.dir) else { return found };
        for e in read.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            let Some(rest) = file.strip_prefix("doc-").and_then(|r| r.strip_suffix(".smdx")) else { continue };
            let Some((session, tab)) = rest.split_once('-') else { continue };
            let (Ok(session), Ok(tab_id)) = (session.parse::<u32>(), tab.parse::<u64>()) else { continue };
            if is_running(session) {
                continue;
            }
            let meta_file = self.dir.join(format!("{}.json", stem(session, tab_id)));
            let meta: serde_json::Value = std::fs::read_to_string(&meta_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            found.push(Entry {
                session,
                tab_id,
                label: meta.get("label").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or("Untitled").to_string(),
                original_path: meta.get("originalPath").and_then(|v| v.as_str()).map(str::to_string),
                saved_unix: meta.get("savedUnix").and_then(|v| v.as_u64()).unwrap_or(0),
                document_file: e.path(),
                meta_file,
            });
        }
        found.sort_by_key(|e| (e.saved_unix, e.session, e.tab_id));
        found
    }

    pub(crate) fn discard(&self, entry: &Entry) {
        let _ = std::fs::remove_file(&entry.document_file);
        let _ = std::fs::remove_file(&entry.meta_file);
    }
}

/// Whether a program with this process id is running.
pub(crate) fn process_is_running(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let running = GetExitCodeProcess(handle, &mut code).is_ok() && code == STILL_ACTIVE;
        let _ = CloseHandle(handle);
        running
    }
}

/// How long to wait before the next round of copies, given how long this one took, so that
/// a very large document is not copied again and again while it is being typed into.
pub(crate) fn next_delay(took: std::time::Duration) -> std::time::Duration {
    (took * 20).clamp(std::time::Duration::from_secs(45), std::time::Duration::from_secs(600))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (RecoveryStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("scanmaster_recovery_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (RecoveryStore::new(dir.clone()), dir)
    }

    #[test]
    fn a_copy_of_a_session_that_is_gone_is_found_with_its_name_and_file() {
        let (s, dir) = store("found");
        s.write(111, 1, "Chapter notes", Some(Path::new(r"C:\Books\notes.smdx")), b"bytes one").unwrap();
        s.write(111, 2, "Untitled", None, b"bytes two").unwrap();
        s.write(222, 1, "Other session", None, b"running").unwrap();
        let found = s.left_behind(&|pid| pid == 222);
        assert_eq!(found.len(), 2);
        let named = found.iter().find(|e| e.tab_id == 1).unwrap();
        assert_eq!((named.label.as_str(), named.original_path.as_deref(), named.session), ("Chapter notes", Some(r"C:\Books\notes.smdx"), 111));
        assert_eq!(std::fs::read(&named.document_file).unwrap(), b"bytes one");
        let unnamed = found.iter().find(|e| e.tab_id == 2).unwrap();
        assert_eq!((unnamed.label.as_str(), unnamed.original_path.as_deref()), ("Untitled", None));
        assert!(found.iter().all(|e| e.session != 222), "a running session's copies are not left-behind ones");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn writing_again_replaces_and_removing_clears() {
        let (s, dir) = store("replace");
        s.write(1, 1, "A", None, b"first").unwrap();
        s.write(1, 1, "A", None, b"second").unwrap();
        assert_eq!(std::fs::read(dir.join("doc-1-1.smdx")).unwrap(), b"second");
        s.remove(1, 1);
        assert!(s.left_behind(&|_| false).is_empty());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_session_that_ends_properly_removes_only_its_own_copies() {
        let (s, dir) = store("session");
        s.write(5, 1, "A", None, b"a").unwrap();
        s.write(5, 2, "B", None, b"b").unwrap();
        s.write(6, 1, "C", None, b"c").unwrap();
        s.remove_session(5);
        let left = s.left_behind(&|_| false);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].session, 6);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stray_files_and_a_missing_name_file_are_handled() {
        let (s, dir) = store("stray");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("doc-abc-1.smdx"), b"x").unwrap();
        std::fs::write(dir.join("doc-9-7.smdx"), b"content").unwrap();
        let found = s.left_behind(&|_| false);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].session, found[0].tab_id, found[0].label.as_str()), (9, 7, "Untitled"));
        s.discard(&found[0]);
        assert!(s.left_behind(&|_| false).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn this_process_is_running_and_a_made_up_one_is_not() {
        assert!(process_is_running(std::process::id()));
        assert!(!process_is_running(999_999_999));
    }

    #[test]
    fn the_delay_grows_with_the_time_it_took_but_stays_within_bounds() {
        use std::time::Duration;
        assert_eq!(next_delay(Duration::from_millis(50)), Duration::from_secs(45));
        assert_eq!(next_delay(Duration::from_secs(5)), Duration::from_secs(100));
        assert_eq!(next_delay(Duration::from_secs(120)), Duration::from_secs(600));
    }
}
