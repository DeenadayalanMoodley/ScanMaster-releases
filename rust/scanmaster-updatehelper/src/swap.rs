//! Replaces the files of a portable install with those of an update zip so that
//! the previous version can always be put back whole.
//!
//! The zip is checked first (every entry has a safe name, the files a working
//! install needs are in it), then unpacked completely into a staging folder.
//! Only when all of it is on disk does anything in the install change: each file
//! it replaces is moved into a backup folder, and the new one is moved in. Every
//! step is written down in a journal, so a failure at any point, or an update
//! that does not start, puts every file back as it was. Nothing is deleted until
//! the new version has been seen to start.

use scanmaster_core::update_swap::{self, Manifest};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Limits for the update zip. A whole install (the portable zip unpacks to about
/// 1.9 GB today) is far larger than a document, so these are not the document limits.
const MAX_UPDATE_ENTRY_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_UPDATE_BYTES: u64 = 16 * 1024 * 1024 * 1024;

/// The files an update must carry, or it is not a working install.
pub const REQUIRED_ENTRIES: &[&str] = &["ScanMaster.exe", "ScanMaster.UpdateHelper.exe", "app/ScanMaster.exe"];

#[derive(Debug)]
enum Action {
    /// `dest` existed and is now at `backup`.
    Replaced { dest: PathBuf, backup: PathBuf },
    /// `dest` (a file or folder) was put in place by the update.
    Added { dest: PathBuf },
    /// A folder the update had to make.
    MadeDir(PathBuf),
}

/// What an update changed, so it can be undone or made final.
#[derive(Debug)]
pub struct Journal {
    actions: Vec<Action>,
    backup_dir: PathBuf,
    stage_dir: PathBuf,
}

impl Journal {
    /// Puts every file back as it was before the update.
    pub fn rollback(&self, log: &mut impl FnMut(&str)) -> bool {
        let mut clean = true;
        for action in self.actions.iter().rev() {
            let outcome = match action {
                Action::Added { dest } => remove_any(dest),
                Action::MadeDir(dir) => std::fs::remove_dir(dir).or_else(|e| if dir.exists() { Err(e) } else { Ok(()) }),
                Action::Replaced { dest, backup } => {
                    if dest.exists() {
                        let _ = remove_any(dest);
                    }
                    std::fs::rename(backup, dest)
                }
            };
            if let Err(e) = outcome {
                clean = false;
                log(&format!("Rollback step {action:?} failed: {e}"));
            }
        }
        if clean {
            let _ = std::fs::remove_dir_all(&self.stage_dir);
            let _ = std::fs::remove_dir_all(&self.backup_dir);
        } else {
            log(&format!("Rollback was not complete: the previous files are in {}", self.backup_dir.display()));
        }
        clean
    }

    /// The update is final: the backup and the staging folder are not needed.
    pub fn finish(&self, log: &mut impl FnMut(&str)) {
        if let Err(e) = std::fs::remove_dir_all(&self.backup_dir) {
            log(&format!("Could not remove the backup folder {} (non-fatal): {e}", self.backup_dir.display()));
        }
        let _ = std::fs::remove_dir_all(&self.stage_dir);
    }
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// A file or folder moved with the retries a file still held by a program that has
/// only just exited needs.
fn move_with_retry(from: &Path, to: &Path, log: &mut impl FnMut(&str)) -> Result<(), String> {
    let mut attempt = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < 10 => {
                attempt += 1;
                log(&format!("moving {} failed (attempt {attempt}), retrying: {e}", from.display()));
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            Err(e) => return Err(format!("could not move {} to {}: {e}", from.display(), to.display())),
        }
    }
}

/// A list of the zip's entries as (path inside the install, index in the zip), after
/// checking them: safe names only, not too many, not too big, and the required files
/// present.
pub fn preflight(zip_path: &Path, required: &[&str]) -> Result<Vec<(String, usize)>, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("could not open the update: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("the update is not a valid zip file: {e}"))?;
    scanmaster_core::limits::check_entry_count(archive.len()).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    let mut total = 0u64;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| format!("the update is damaged: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err(format!("the update holds an entry with an unsafe path ({})", entry.name().unwrap_or_default()));
        };
        if enclosed.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err(format!("the update holds an entry with an unsafe path ({})", entry.name().unwrap_or_default()));
        }
        if entry.is_dir() {
            continue;
        }
        if entry.size() > MAX_UPDATE_ENTRY_BYTES {
            return Err(format!("the update holds a file over the size limit ({})", entry.name().unwrap_or_default()));
        }
        total += entry.size();
        if total > MAX_UPDATE_BYTES {
            return Err("the update is larger than ScanMaster will unpack".to_string());
        }
        entries.push((enclosed.to_string_lossy().replace('\\', "/"), i));
    }
    for need in required {
        if !entries.iter().any(|(name, _)| name.eq_ignore_ascii_case(need)) {
            return Err(format!("the update does not hold {need}, so it would not start"));
        }
    }
    Ok(entries)
}

/// Unpacks the wanted entries into `stage`, each checked against its size. User data
/// that already exists in the install is not unpacked (it is never replaced).
fn unpack(zip_path: &Path, entries: &[(String, usize)], root: &Path, stage: &Path, report: &mut impl FnMut(&str)) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("failed to open update zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("failed to read update zip: {e}"))?;
    report(&format!("Unpacking the update ({} files)...", entries.len()));
    for (rel, index) in entries {
        if update_swap::is_user_data_path(rel) && root.join(rel).is_file() {
            continue;
        }
        let mut entry = archive.by_index(*index).map_err(|e| e.to_string())?;
        let dest = stage.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| format!("failed to write {}: {e}", dest.display()))?;
        let expected = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(expected.saturating_add(1)), &mut out).map_err(|e| format!("failed to unpack {rel}: {e}"))?;
        if copied != expected {
            return Err(format!("{rel} unpacked to {copied} bytes, not the {expected} it should have"));
        }
        out.sync_all().map_err(|e| format!("failed to write {rel}: {e}"))?;
    }
    Ok(())
}

fn files_under(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            files_under(&path, base, out)?;
        } else {
            out.push(path.strip_prefix(base).unwrap_or(&path).to_path_buf());
        }
    }
    Ok(())
}

fn unique_name(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{prefix}-{}-{nanos}", std::process::id())
}

/// The folders in `dir`'s ancestry that do not exist yet, outermost first.
fn missing_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut missing = Vec::new();
    let mut current = Some(dir);
    while let Some(d) = current {
        if d.exists() {
            break;
        }
        missing.push(d.to_path_buf());
        current = d.parent();
    }
    missing.reverse();
    missing
}

/// Replaces the install's files with the update's, under a journal. On any error the
/// install is put back before this returns `Err`.
pub fn swap(m: &Manifest, required: &[&str], own_exe: Option<&Path>, log: &mut impl FnMut(&str), report: &mut impl FnMut(&str)) -> Result<Journal, String> {
    let root = &m.target_root;
    let entries = preflight(&m.source_zip, required)?;
    log(&format!("The update holds {} files and has everything a working install needs.", entries.len()));

    // Leftovers of an update that was interrupted: a staging folder holds nothing
    // of the install and can go; a backup folder may hold the only copy of
    // something, so it is left alone.
    if let Ok(read) = std::fs::read_dir(root) {
        for e in read.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("update-stage-") {
                let _ = std::fs::remove_dir_all(e.path());
            } else if name.starts_with("update-backup-") {
                log(&format!("An older backup folder is still here and was left alone: {name}"));
            }
        }
    }

    let stage_dir = root.join(unique_name("update-stage"));
    let backup_dir = root.join(unique_name("update-backup"));
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("could not make a staging folder in {}: {e}", root.display()))?;
    if let Err(e) = unpack(&m.source_zip, &entries, root, &stage_dir, report) {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(e);
    }
    log("The update is unpacked; the install has not been touched yet.");

    let mut journal = Journal { actions: Vec::new(), backup_dir: backup_dir.clone(), stage_dir: stage_dir.clone() };
    let result = commit(&mut journal, root, &stage_dir, &backup_dir, required, own_exe, log, report);
    match result {
        Ok(()) => Ok(journal),
        Err(e) => {
            log(&format!("Update FAILED while installing: {e}"));
            report("The update failed; putting the previous version back...");
            if journal.rollback(log) {
                log("Rollback complete.");
                Err(e)
            } else {
                Err(format!("{e}\n\nPutting the previous version back did not fully work. Its files are in {}.", backup_dir.display()))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn commit(journal: &mut Journal, root: &Path, stage: &Path, backup: &Path, required: &[&str], own_exe: Option<&Path>, log: &mut impl FnMut(&str), report: &mut impl FnMut(&str)) -> Result<(), String> {
    // (The backup folder itself is removed by `rollback` and `finish`, not journalled.)
    std::fs::create_dir_all(backup).map_err(|e| format!("could not make a backup folder: {e}"))?;

    // The app folder moves as one piece.
    let app_stage = stage.join("app");
    if app_stage.is_dir() {
        report("Installing the new app folder...");
        let app = root.join("app");
        if app.is_dir() {
            move_with_retry(&app, &backup.join("app"), log)?;
            journal.actions.push(Action::Replaced { dest: app.clone(), backup: backup.join("app") });
        }
        move_with_retry(&app_stage, &app, log)?;
        journal.actions.push(Action::Added { dest: app });
    }

    // Everything else, file by file (the folders of tools and help hold files of the
    // user's that stay).
    let mut files = Vec::new();
    files_under(stage, stage, &mut files).map_err(|e| e.to_string())?;
    report(&format!("Installing {} other files...", files.len()));
    for rel in files {
        let from = stage.join(&rel);
        let mut dest = root.join(&rel);
        if own_exe.is_some_and(|exe| paths_equal(&dest, exe)) {
            // The running helper's own file cannot be replaced: a sidecar the
            // launcher puts in place on its next start.
            let mut os = dest.as_os_str().to_os_string();
            os.push(".new");
            dest = PathBuf::from(os);
        }
        if let Some(parent) = dest.parent() {
            if parent.exists() && !parent.is_dir() {
                return Err(format!("{} is a file, but the update needs a folder there", parent.display()));
            }
            for dir in missing_dirs(parent) {
                std::fs::create_dir(&dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
                journal.actions.push(Action::MadeDir(dir));
            }
        }
        if dest.exists() {
            let saved = backup.join(&rel);
            if let Some(parent) = saved.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            move_with_retry(&dest, &saved, log)?;
            journal.actions.push(Action::Replaced { dest: dest.clone(), backup: saved });
        }
        move_with_retry(&from, &dest, log)?;
        journal.actions.push(Action::Added { dest });
    }

    // What is installed now has to be what an install needs.
    for need in required {
        if !root.join(need).is_file() && !root.join(format!("{need}.new")).is_file() {
            return Err(format!("{need} is missing after the update"));
        }
    }
    Ok(())
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// Checks the manifest before anything is done with it.
pub fn validate_manifest(m: &Manifest) -> Result<(), String> {
    if !m.target_root.is_dir() {
        return Err(format!("the install folder {} does not exist", m.target_root.display()));
    }
    let root = m.target_root.canonicalize().map_err(|e| e.to_string())?;
    // The program to restart must be inside the install: a manifest must not be able to
    // start something else.
    let restart_parent = m.restart_exe.parent().and_then(|p| p.canonicalize().ok());
    if !restart_parent.is_some_and(|p| p.starts_with(&root)) {
        return Err(format!("the program to restart ({}) is not inside the install folder", m.restart_exe.display()));
    }
    if !m.source_zip.is_file() {
        return Err(format!("the update file {} is not there", m.source_zip.display()));
    }
    if let Some(expected) = &m.sha256 {
        let actual = scanmaster_core::update_trust::sha256_of_file(&m.source_zip)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("the update file is not the one that was checked: it changed after it was downloaded".to_string());
        }
    }
    Ok(())
}
