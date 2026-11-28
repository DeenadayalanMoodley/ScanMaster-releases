//! Importing Phonon's engine files and voices (Plugin Manager > Phonon > Import) from what the user has: the
//! "Phonon" NVDA add-on (`phonon-*.nvda-addon`), which holds the speech library, the model and its voices, or a
//! single voice file (`.safetensors`). Nothing of it is downloaded or redistributed (the model is licensed
//! for non-commercial use, CC BY-NC 4.0); everything lands under `<home>/speech/phonon/`, so it works from a
//! portable ScanMaster:
//!
//!   phonon-host.exe       the engine program (installed by the Plugin Manager)
//!   bin\, model\          from the add-on
//!   licenses\             the add-on's licences
//!   imported-voices\      voices added by the user, kept when the add-on is removed

use std::path::{Path, PathBuf};

/// The add-on's own limit for an imported voice file.
const VOICE_LIMIT: u64 = 4 * 1024 * 1024;

fn engine_dir(home_dir: &str) -> PathBuf {
    Path::new(home_dir).join("speech").join("phonon")
}

/// Where a file of the add-on goes under the engine's folder; `None` for files that are not needed.
fn target_for(name: &str) -> Option<String> {
    let plain = |rest: &str| !rest.is_empty() && !rest.contains('/');
    if let Some(dll) = name.strip_prefix("synthDrivers/phononLocal/bin/").filter(|r| plain(r)) {
        return Some(format!("bin/{dll}"));
    }
    if let Some(rest) = name.strip_prefix("data/phonon/").filter(|r| !r.is_empty()) {
        return Some(format!("model/{rest}"));
    }
    if let Some(doc) = name.strip_prefix("doc/en/Licenses/").filter(|r| plain(r)) {
        return Some(format!("licenses/{doc}"));
    }
    matches!(name, "LICENSE.txt" | "CATALOGUE-LICENSE.txt").then(|| format!("licenses/{name}"))
}

/// Unpacks the library, the model, the voices and the licences from the add-on. Returns how many files were
/// written.
pub fn import_addon(home_dir: &str, addon: &Path, mut progress: impl FnMut(&str)) -> Result<usize, String> {
    crate::engine_host::stop_all();
    let dir = engine_dir(home_dir);
    let file = std::fs::File::open(addon).map_err(|e| format!("cannot open {}: {e}", addon.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{} is not an NVDA add-on: {e}", addon.display()))?;
    if zip.by_name("synthDrivers/phononLocal/bin/ptts_ffi.dll").is_err() || zip.by_name("data/phonon/model.safetensors").is_err() {
        return Err(format!("{} is not the Phonon add-on (it has no speech library and model).", addon.display()));
    }
    let mut count = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        // Refuses absolute paths and "..".
        let Some(relative) = entry.enclosed_name() else { continue };
        let name = relative.to_string_lossy().replace('\\', "/");
        let Some(target) = target_for(&name) else { continue };
        let target = target.split('/').fold(dir.clone(), |p, part| p.join(part));
        progress(&relative.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        count += 1;
    }
    Ok(count)
}

/// Copies the voices imported in NVDA (the add-on keeps them in the NVDA settings folder) beside the engine,
/// where they travel with a portable ScanMaster. Returns how many were copied; none when there are none.
pub fn copy_nvda_voices(home_dir: &str, nvda_voices: &Path) -> usize {
    let target = engine_dir(home_dir).join("imported-voices");
    let Ok(entries) = std::fs::read_dir(nvda_voices) else { return 0 };
    let mut copied = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let source = entry.path();
        if !name.starts_with("imported-") || !source.is_dir() {
            continue;
        }
        let (meta, tensor) = (source.join("voice.json"), source.join("voice.safetensors"));
        if !meta.is_file() || !tensor.metadata().is_ok_and(|m| m.len() > 0 && m.len() <= VOICE_LIMIT) {
            continue;
        }
        let destination = target.join(&name);
        if std::fs::create_dir_all(&destination).is_ok() && std::fs::copy(&meta, destination.join("voice.json")).is_ok() && std::fs::copy(&tensor, destination.join("voice.safetensors")).is_ok() {
            copied += 1;
        }
    }
    copied
}

/// The folder NVDA's Phonon add-on keeps imported voices in.
pub fn nvda_voices_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("nvda").join("phononLocalVoices"))
}

/// Adds one voice file. The language comes from the name (`Anna.fr_FR.safetensors`), British English without.
pub fn import_voice(home_dir: &str, file: &Path) -> Result<String, String> {
    if !file.extension().is_some_and(|x| x.eq_ignore_ascii_case("safetensors")) {
        return Err("A voice file ends in .safetensors.".into());
    }
    let size = file.metadata().map_err(|e| format!("cannot read {}: {e}", file.display()))?.len();
    if size == 0 || size > VOICE_LIMIT {
        return Err("A Phonon voice file is at most 4 MB.".into());
    }
    let name = file.file_name().ok_or("that file has no name")?;
    let target = engine_dir(home_dir).join("imported-voices");
    std::fs::create_dir_all(&target).map_err(|e| format!("cannot create {}: {e}", target.display()))?;
    crate::engine_host::stop_all();
    std::fs::copy(file, target.join(name)).map_err(|e| format!("cannot copy the voice: {e}"))?;
    Ok(name.to_string_lossy().into_owned())
}

/// Removes the add-on's own files, keeping the voices the user imported.
pub fn remove_keeping_voices(root: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(root) else { return Ok(()) };
    for entry in entries.flatten() {
        if entry.file_name() == "imported-voices" {
            continue;
        }
        let path = entry.path();
        let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        removed.map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
    }
    // Only succeeds when nothing (no imported voice) is left.
    let _ = std::fs::remove_dir(root);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_needed_files_of_the_addon_are_taken_and_never_outside_the_folder() {
        assert_eq!(target_for("synthDrivers/phononLocal/bin/ptts_ffi.dll").as_deref(), Some("bin/ptts_ffi.dll"));
        assert_eq!(target_for("data/phonon/model.safetensors").as_deref(), Some("model/model.safetensors"));
        assert_eq!(target_for("data/phonon/voices/Freya.safetensors").as_deref(), Some("model/voices/Freya.safetensors"));
        assert_eq!(target_for("LICENSE.txt").as_deref(), Some("licenses/LICENSE.txt"));
        for name in ["synthDrivers/phononLocal/__init__.py", "globalPlugins/x/y.py", "manifest.ini", "data/phonon/", "synthDrivers/phononLocal/bin/sub/x.dll"] {
            assert_eq!(target_for(name), None, "{name}");
        }
    }

    #[test]
    fn removing_keeps_imported_voices() {
        let root = std::env::temp_dir().join(format!("sm-phonon-rm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in ["bin/a.dll", "model/m", "phonon-host.exe", "imported-voices/Mine.safetensors"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        remove_keeping_voices(&root).unwrap();
        assert!(root.join("imported-voices/Mine.safetensors").is_file());
        assert!(!root.join("bin").exists() && !root.join("phonon-host.exe").exists());
        std::fs::remove_dir_all(root.join("imported-voices")).unwrap();
        remove_keeping_voices(&root).unwrap();
        assert!(!root.exists());
    }
}

#[cfg(test)]
mod install_tests {
    /// The Plugin Manager's install of the published engine program, then its removal (needs the network):
    ///   cargo test -p scanmaster-app phonon_import::install_tests -- --ignored
    #[test]
    #[ignore]
    fn live_the_published_program_installs_and_removes() {
        let home = std::env::temp_dir().join(format!("sm-phonon-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let addon = scanmaster_core::addon_catalog::find("phonon").unwrap();
        crate::addon_manager::install(&home, &addon, "ScanMaster-test", None, |_| {}).expect("install");
        assert_eq!(crate::addon_manager::get_status(&home, &addon), scanmaster_core::addon_models::AddonStatus::Installed);
        crate::addon_manager::remove(&home, &addon).expect("remove");
        assert!(!home.join("speech/phonon/phonon-host.exe").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
