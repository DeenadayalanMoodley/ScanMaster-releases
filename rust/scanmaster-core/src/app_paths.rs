//! Central path resolver for ScanMaster - direct port of the pure/portable
//! half of `legacy/ScanMaster.Core/AppPaths.cs`. Two install shapes are
//! supported: Portable (`{HomeDirectory}\portable.marker` present, all
//! user data lives alongside the app) and Installed (no marker;
//! user-writable data lives under a separate, UAC-unprotected data
//! directory). Every function here takes its inputs explicitly (the
//! resolved app-base directory, an optional `LOCALAPPDATA`-equivalent
//! path) rather than reading `AppContext.BaseDirectory`/
//! `Environment.SpecialFolder`/env vars itself - the same "parameterize
//! instead of reading process-global state" pattern already used by
//! `wordnet.rs`'s `dict_dir`/`spell_checker.rs`'s `dict_dir` this
//! session - keeping this module pure and unit-testable. The real
//! `current_exe()`/`%LOCALAPPDATA%`/hardlink-creation calls that supply
//! those inputs live in `scanmaster-app`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub const PORTABLE_MARKER_NAME: &str = "portable.marker";

/// Direct port of `AppPaths.FindHome`: `app_base` is the equivalent of
/// `AppContext.BaseDirectory` (the running executable's own directory).
/// Checks whether `app_base`'s PARENT looks like the install root (has a
/// `tools/` or `help/` subfolder, a `ScanMaster.bat`, or the portable
/// marker) and returns that parent; otherwise falls back to `app_base`
/// itself (running in-place, e.g. `cargo run`).
pub fn find_home(app_base: &Path) -> PathBuf {
    let Some(parent) = app_base.parent() else { return app_base.to_path_buf() };
    if parent.join("tools").is_dir() || parent.join("help").is_dir() || parent.join("ScanMaster.bat").is_file() || parent.join(PORTABLE_MARKER_NAME).is_file() {
        return parent.to_path_buf();
    }
    app_base.to_path_buf()
}

pub fn is_portable(home: &Path) -> bool {
    home.join(PORTABLE_MARKER_NAME).is_file()
}

/// Direct port of `AppPaths.ResolveUserData`. `local_app_data` is the
/// caller's real `%LOCALAPPDATA%` value (or `None` if unavailable/it
/// can't be created) - already resolved to `...\ScanMaster`, i.e. the
/// caller is responsible for the `Path.Combine(LocalAppData, "ScanMaster")`
/// and `Directory.CreateDirectory` steps, and for confirming the directory
/// actually exists after that attempt, matching the C# original's own
/// "fall back to HomeDirectory if CreateDirectory throws" contract.
pub fn resolve_user_data(home: &Path, portable: bool, local_app_data: Option<&Path>) -> PathBuf {
    if portable {
        return home.to_path_buf();
    }
    match local_app_data {
        Some(dir) => dir.to_path_buf(),
        None => home.to_path_buf(),
    }
}

pub fn preferences_db_path(user_data: &Path) -> PathBuf {
    user_data.join("scan_master.db")
}

pub fn cache_directory(user_data: &Path) -> PathBuf {
    user_data.join("cache")
}

pub fn log_file_path(user_data: &Path) -> PathBuf {
    user_data.join("scanmaster.log")
}

pub fn help_directory(home: &Path) -> PathBuf {
    home.join("help")
}

/// Direct port of `AppPaths.FindTool`'s search order, minus the final
/// "assume it's on PATH" step (the caller decides what to do with a
/// not-found tool - matching `pandoc.rs`'s own already-established,
/// slightly-simplified version of this same lookup).
pub fn find_tool(home: &Path, name: &str) -> Option<PathBuf> {
    let tools_dir = home.join("tools");
    let sub_folder = tools_dir.join(name).join(format!("{name}.exe"));
    if sub_folder.is_file() {
        return Some(sub_folder);
    }
    let flat = tools_dir.join(format!("{name}.exe"));
    if flat.is_file() {
        return Some(flat);
    }
    None
}

// Add-ons (speech engines and voices, Docling, ...) are installed under the install root's `speech` and `tools` folders. An
// installed copy in C:\Program Files cannot be written by a normal user, so there the add-ons go to a folder of the user's
// own (the overlay), and every reader looks in both: `addon_path` is the one place that decides which.
static ADDON_OVERLAY: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Sets (or clears) the user folder add-ons are installed into because the install root is read-only.
pub fn set_addon_overlay(dir: Option<PathBuf>) {
    if let Ok(mut o) = ADDON_OVERLAY.write() {
        *o = dir;
    }
}

pub fn addon_overlay() -> Option<PathBuf> {
    ADDON_OVERLAY.read().ok().and_then(|o| o.clone())
}

/// Where the add-on folder `rel` (such as `speech/kokoro`) is: in the overlay if it is there, else in the install root if it
/// is there, else where a new one goes (the overlay when there is one, else the install root).
pub fn addon_path(home: &Path, rel: &str) -> PathBuf {
    let rel = rel.replace('/', std::path::MAIN_SEPARATOR_STR);
    let Some(overlay) = addon_overlay() else { return home.join(rel) };
    let there = overlay.join(&rel);
    if there.exists() {
        return there;
    }
    let here = home.join(&rel);
    if here.exists() {
        return here;
    }
    there
}

/// The `speech` folder an engine's folder lives in (`speech/<engine>` is looked up with `addon_path`).
pub fn speech_dir_for(home: &Path, engine: &str) -> PathBuf {
    addon_path(home, &format!("speech/{engine}")).parent().map(Path::to_path_buf).unwrap_or_else(|| home.join("speech"))
}

/// Whether a normal user can create files in `dir` (tried with a file of its own that is removed at once).
pub fn is_writable_dir(dir: &Path) -> bool {
    let probe = dir.join(format!(".scanmaster-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"x").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

pub fn tessdata_directory(home: &Path) -> PathBuf {
    home.join("tools").join("tesseract").join("tessdata")
}

pub fn writable_tessdata_directory(home: &Path, user_data: &Path, portable: bool) -> PathBuf {
    if portable {
        return tessdata_directory(home);
    }
    user_data.join("tessdata")
}

pub fn dictionary_directory(home: &Path, lang: &str) -> PathBuf {
    home.join("tools").join("dictionaries").join(lang)
}

pub fn paddleocr_directory(home: &Path) -> PathBuf {
    home.join("tools").join("paddleocr")
}

pub fn paddle_model_cache_directory(home: &Path) -> PathBuf {
    paddleocr_directory(home).join("models")
}

/// Legacy pre-v2.15 preferences DB path (sat directly in `HomeDirectory`) -
/// used by the one-time migration check, direct port of the `legacy` path
/// inside `MigrateLegacyPreferencesDb`.
pub fn legacy_preferences_db_path(home: &Path) -> PathBuf {
    home.join("scan_master.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_app_paths_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn find_home_returns_parent_when_sibling_tools_folder_exists() {
        let root = unique_temp_dir("find_home_tools");
        let app_base = root.join("app");
        std::fs::create_dir_all(&app_base).unwrap();
        std::fs::create_dir_all(root.join("tools")).unwrap();

        assert_eq!(find_home(&app_base), root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_home_returns_parent_when_portable_marker_present() {
        let root = unique_temp_dir("find_home_marker");
        let app_base = root.join("app");
        std::fs::create_dir_all(&app_base).unwrap();
        std::fs::write(root.join(PORTABLE_MARKER_NAME), "").unwrap();

        assert_eq!(find_home(&app_base), root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_home_falls_back_to_app_base_when_running_in_place() {
        let root = unique_temp_dir("find_home_inplace");
        let app_base = root.join("app");
        std::fs::create_dir_all(&app_base).unwrap();
        // No tools/, help/, ScanMaster.bat, or portable.marker sibling.

        assert_eq!(find_home(&app_base), app_base);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn is_portable_reflects_the_real_marker_file() {
        let home = unique_temp_dir("is_portable");
        assert!(!is_portable(&home));
        std::fs::write(home.join(PORTABLE_MARKER_NAME), "").unwrap();
        assert!(is_portable(&home));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn resolve_user_data_uses_home_when_portable_regardless_of_local_app_data() {
        let home = Path::new("C:\\ScanMaster");
        let lad = Path::new("C:\\Users\\test\\AppData\\Local\\ScanMaster");
        assert_eq!(resolve_user_data(home, true, Some(lad)), home);
    }

    #[test]
    fn resolve_user_data_uses_local_app_data_when_installed_and_available() {
        let home = Path::new("C:\\Program Files\\ScanMaster");
        let lad = Path::new("C:\\Users\\test\\AppData\\Local\\ScanMaster");
        assert_eq!(resolve_user_data(home, false, Some(lad)), lad);
    }

    #[test]
    fn resolve_user_data_falls_back_to_home_when_installed_and_local_app_data_unavailable() {
        let home = Path::new("C:\\Program Files\\ScanMaster");
        assert_eq!(resolve_user_data(home, false, None), home);
    }

    #[test]
    fn derived_paths_join_correctly() {
        let home = Path::new("C:\\ScanMaster");
        let user_data = Path::new("C:\\Users\\test\\AppData\\Local\\ScanMaster");
        assert_eq!(preferences_db_path(user_data), user_data.join("scan_master.db"));
        assert_eq!(cache_directory(user_data), user_data.join("cache"));
        assert_eq!(log_file_path(user_data), user_data.join("scanmaster.log"));
        assert_eq!(help_directory(home), home.join("help"));
        assert_eq!(tessdata_directory(home), home.join("tools").join("tesseract").join("tessdata"));
        assert_eq!(dictionary_directory(home, "en-US"), home.join("tools").join("dictionaries").join("en-US"));
        assert_eq!(paddleocr_directory(home), home.join("tools").join("paddleocr"));
        assert_eq!(paddle_model_cache_directory(home), home.join("tools").join("paddleocr").join("models"));
        assert_eq!(legacy_preferences_db_path(home), home.join("scan_master.db"));
    }

    #[test]
    fn writable_tessdata_directory_matches_bundled_when_portable_and_diverges_when_installed() {
        let home = Path::new("C:\\ScanMaster");
        let user_data = Path::new("C:\\Users\\test\\AppData\\Local\\ScanMaster");
        assert_eq!(writable_tessdata_directory(home, user_data, true), tessdata_directory(home));
        assert_eq!(writable_tessdata_directory(home, user_data, false), user_data.join("tessdata"));
    }

    #[test]
    fn find_tool_prefers_the_dedicated_subfolder_over_the_flat_layout() {
        let home = unique_temp_dir("find_tool");
        let sub = home.join("tools").join("pandoc");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("pandoc.exe"), "").unwrap();
        std::fs::create_dir_all(home.join("tools")).unwrap();
        std::fs::write(home.join("tools").join("pandoc.exe"), "").unwrap();

        assert_eq!(find_tool(&home, "pandoc"), Some(sub.join("pandoc.exe")));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn find_tool_falls_back_to_flat_layout_when_no_subfolder_exists() {
        let home = unique_temp_dir("find_tool_flat");
        std::fs::create_dir_all(home.join("tools")).unwrap();
        std::fs::write(home.join("tools").join("pandoc.exe"), "").unwrap();

        assert_eq!(find_tool(&home, "pandoc"), Some(home.join("tools").join("pandoc.exe")));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn find_tool_returns_none_when_nothing_is_found() {
        let home = unique_temp_dir("find_tool_none");
        assert_eq!(find_tool(&home, "pandoc"), None);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn add_on_folders_are_found_in_the_overlay_then_the_install_root_and_new_ones_go_to_the_overlay() {
        let _guard = OVERLAY_TEST_LOCK.lock().unwrap();
        let base = unique_temp_dir("addon_path");
        let (home, overlay) = (base.join("home"), base.join("user"));
        std::fs::create_dir_all(home.join("speech").join("old")).unwrap();
        std::fs::create_dir_all(overlay.join("speech").join("new")).unwrap();
        set_addon_overlay(None);
        assert_eq!(addon_path(&home, "speech/old"), home.join("speech").join("old"));
        assert_eq!(addon_path(&home, "speech/none"), home.join("speech").join("none"), "no overlay: the install root");
        set_addon_overlay(Some(overlay.clone()));
        assert_eq!(addon_path(&home, "speech/old"), home.join("speech").join("old"), "one already in the install root is still found");
        assert_eq!(addon_path(&home, "speech/new"), overlay.join("speech").join("new"));
        assert_eq!(addon_path(&home, "speech/none"), overlay.join("speech").join("none"), "a new one goes to the overlay");
        set_addon_overlay(None);
        let _ = std::fs::remove_dir_all(&base);
    }

    static OVERLAY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
}
