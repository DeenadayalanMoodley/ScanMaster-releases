//! Real OS-facing half of `AppPaths.cs` - resolves the actual running
//! executable's directory (`current_exe()`) and the real `%LOCALAPPDATA%`
//! environment variable, then delegates every actual decision to the pure,
//! portable logic in `scanmaster_core::app_paths`. Also owns the one real
//! Win32 call (`CreateHardLinkW`) and the directory-creation/migration
//! side effects the C# original performs, none of which belong in the
//! pure crate.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use scanmaster_core::app_paths as pure;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::CreateHardLinkW;
use windows::core::PCWSTR;

pub struct AppPaths {
    pub home_directory: PathBuf,
    pub is_portable: bool,
    pub user_data_directory: PathBuf,
}

/// An installed copy whose install folder a normal user cannot write (C:\Program Files) keeps its add-ons in the user's data
/// folder (`addons` under it); every reader goes through `scanmaster_core::app_paths::addon_path`, which looks there and in the
/// install folder. Portable copies and per-user installs write beside the program as before. Decided once per run.
/// SCANMASTER_ADDON_ROOT forces a folder (for tests).
fn configure_addon_root(home: &Path, portable: bool, user_data: &Path) {
    static DECIDED: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let overlay = DECIDED.get_or_init(|| {
        if let Some(forced) = std::env::var_os("SCANMASTER_ADDON_ROOT").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(forced));
        }
        if portable || pure::is_writable_dir(home) {
            return None;
        }
        Some(user_data.join("addons"))
    });
    pure::set_addon_overlay(overlay.clone());
}

impl AppPaths {
    /// Resolves real paths from the actual running executable's location -
    /// direct port of the static-property initialization order in
    /// `AppPaths.cs` (`HomeDirectory` -> `IsPortable` -> `UserDataDirectory`).
    pub fn resolve() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe() failed: {e}"))?;
        let app_base = exe.parent().ok_or_else(|| "current_exe() has no parent directory".to_string())?;
        Self::resolve_from(app_base)
    }

    /// Same resolution, but from an explicit app-base directory - the seam
    /// `examples/app_paths_test.rs` uses to verify against a real, disposable
    /// temp directory tree instead of this dev binary's own (non-install-
    /// shaped) location.
    pub fn resolve_from(app_base: &Path) -> Result<Self, String> {
        let home_directory = pure::find_home(app_base);
        let is_portable = pure::is_portable(&home_directory);

        let local_app_data = real_local_app_data_scanmaster_dir();
        let user_data_directory = pure::resolve_user_data(&home_directory, is_portable, local_app_data.as_deref());

        configure_addon_root(&home_directory, is_portable, &user_data_directory);
        Ok(Self { home_directory, is_portable, user_data_directory })
    }

    pub fn preferences_db_path(&self) -> PathBuf {
        pure::preferences_db_path(&self.user_data_directory)
    }

    pub fn cache_directory(&self) -> PathBuf {
        let dir = pure::cache_directory(&self.user_data_directory);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    pub fn log_file_path(&self) -> PathBuf {
        pure::log_file_path(&self.user_data_directory)
    }

    pub fn help_directory(&self) -> PathBuf {
        pure::help_directory(&self.home_directory)
    }

    pub fn find_tool(&self, name: &str) -> PathBuf {
        pure::find_tool(&self.home_directory, name).unwrap_or_else(|| PathBuf::from(name))
    }

    pub fn tessdata_directory(&self) -> PathBuf {
        pure::tessdata_directory(&self.home_directory)
    }

    pub fn dictionary_directory(&self, lang: &str) -> PathBuf {
        pure::dictionary_directory(&self.home_directory, lang)
    }

    pub fn paddle_model_cache_directory(&self) -> PathBuf {
        pure::paddle_model_cache_directory(&self.home_directory)
    }

    /// Real, best-effort one-time migration of a pre-v2.15 prefs DB sitting
    /// directly in `HomeDirectory` - direct port of `MigrateLegacyPreferencesDb`.
    pub fn migrate_legacy_preferences_db(&self) {
        let legacy = pure::legacy_preferences_db_path(&self.home_directory);
        let target = self.preferences_db_path();
        if legacy == target || !legacy.is_file() || target.is_file() {
            return;
        }
        let Some(parent) = target.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        if std::fs::copy(&legacy, &target).is_err() {
            return;
        }
        for suffix in ["-wal", "-shm"] {
            let src = append_suffix(&legacy, suffix);
            if src.is_file() {
                let dst = append_suffix(&target, suffix);
                let _ = std::fs::copy(&src, &dst);
            }
        }
    }

    /// Real, best-effort hardlink-or-copy mirroring of bundled `.traineddata`
    /// files into the writable tessdata directory - direct port of
    /// `MirrorBundledTessdataOnce` (minus the `_tessdataMirrored` static
    /// once-guard, which the caller is expected to provide if calling this
    /// repeatedly matters - kept out of this struct to avoid hidden global
    /// mutable state, unlike the C# original's `volatile bool`).
    pub fn writable_tessdata_directory(&self) -> PathBuf {
        if self.is_portable {
            return self.tessdata_directory();
        }
        let writable = self.user_data_directory.join("tessdata");
        if std::fs::create_dir_all(&writable).is_err() {
            return writable;
        }
        self.mirror_bundled_tessdata_once(&writable);
        writable
    }

    fn mirror_bundled_tessdata_once(&self, writable: &Path) {
        let bundled = self.tessdata_directory();
        if !bundled.is_dir() || writable == bundled {
            return;
        }

        for sub in ["configs", "tessconfigs"] {
            let src = bundled.join(sub);
            let dst = writable.join(sub);
            if src.is_dir() && !dst.is_dir() {
                if std::fs::create_dir_all(&dst).is_err() {
                    continue;
                }
                if let Ok(entries) = std::fs::read_dir(&src) {
                    for entry in entries.filter_map(|e| e.ok()) {
                        let name = entry.file_name();
                        let dst_file = dst.join(&name);
                        if !dst_file.exists() {
                            let _ = std::fs::copy(entry.path(), dst_file);
                        }
                    }
                }
            }
        }

        if let Ok(entries) = std::fs::read_dir(&bundled) {
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("traineddata") {
                    continue;
                }
                let dst = writable.join(entry.file_name());
                if dst.exists() {
                    continue;
                }
                if !try_create_hard_link(&dst, &path) {
                    let _ = std::fs::copy(&path, &dst);
                }
            }
        }
    }
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn real_local_app_data_scanmaster_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let dir = Path::new(&base).join("ScanMaster");
    std::fs::create_dir_all(&dir).ok()?;
    dir.is_dir().then_some(dir)
}

fn to_wide(s: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

fn try_create_hard_link(dst: &Path, src: &Path) -> bool {
    let dst_wide = to_wide(dst);
    let src_wide = to_wide(src);
    unsafe { CreateHardLinkW(PCWSTR(dst_wide.as_ptr()), PCWSTR(src_wide.as_ptr()), None).is_ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_app_paths_app_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_from_finds_the_real_install_root_and_detects_portable_mode() {
        let root = unique_temp_dir("resolve_portable");
        let app_base = root.join("app");
        std::fs::create_dir_all(&app_base).unwrap();
        std::fs::create_dir_all(root.join("tools")).unwrap();
        std::fs::write(root.join(pure::PORTABLE_MARKER_NAME), "").unwrap();

        let paths = AppPaths::resolve_from(&app_base).unwrap();
        assert_eq!(paths.home_directory, root);
        assert!(paths.is_portable);
        assert_eq!(paths.user_data_directory, root);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_preferences_db_copies_a_real_pre_v2_15_db_file() {
        let root = unique_temp_dir("migrate");
        let app_base = root.join("app");
        std::fs::create_dir_all(&app_base).unwrap();
        std::fs::create_dir_all(root.join("tools")).unwrap();
        std::fs::write(root.join(pure::PORTABLE_MARKER_NAME), "").unwrap();
        std::fs::write(root.join("scan_master.db"), b"legacy sqlite bytes").unwrap();

        let paths = AppPaths::resolve_from(&app_base).unwrap();
        assert!(paths.is_portable); // portable: user_data == home, so migrate should no-op (legacy == target)
        paths.migrate_legacy_preferences_db();
        // In portable mode legacy and target are the SAME path, so no copy
        // should have happened and the original file must be untouched.
        assert_eq!(std::fs::read_to_string(root.join("scan_master.db")).unwrap(), "legacy sqlite bytes");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_legacy_preferences_db_real_copy_when_user_data_diverges_from_home() {
        // Simulate "installed" mode by resolving with a distinct user-data
        // directory directly (bypassing LOCALAPPDATA env lookup, which
        // this test environment may not have set the way a real install
        // would) - constructs the AppPaths struct fields directly to
        // exercise the real migrate_legacy_preferences_db copy logic.
        let root = unique_temp_dir("migrate_installed");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("scan_master.db"), b"legacy bytes to migrate").unwrap();
        let user_data = unique_temp_dir("migrate_installed_userdata");

        let paths = AppPaths { home_directory: root.clone(), is_portable: false, user_data_directory: user_data.clone() };
        paths.migrate_legacy_preferences_db();

        let migrated = user_data.join("scan_master.db");
        assert!(migrated.is_file(), "expected a real migrated copy at {}", migrated.display());
        assert_eq!(std::fs::read_to_string(&migrated).unwrap(), "legacy bytes to migrate");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&user_data);
    }

    #[test]
    fn writable_tessdata_directory_real_hardlinks_or_copies_bundled_traineddata() {
        let root = unique_temp_dir("tessdata");
        let bundled = root.join("tools").join("tesseract").join("tessdata");
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::write(bundled.join("eng.traineddata"), b"fake trained model bytes").unwrap();
        std::fs::create_dir_all(bundled.join("configs")).unwrap();
        std::fs::write(bundled.join("configs").join("pdf"), b"pdf config").unwrap();

        let user_data = unique_temp_dir("tessdata_userdata");
        let paths = AppPaths { home_directory: root.clone(), is_portable: false, user_data_directory: user_data.clone() };

        let writable = paths.writable_tessdata_directory();
        assert!(writable.join("eng.traineddata").is_file());
        assert_eq!(std::fs::read(writable.join("eng.traineddata")).unwrap(), b"fake trained model bytes");
        assert!(writable.join("configs").join("pdf").is_file());

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&user_data);
    }
}
