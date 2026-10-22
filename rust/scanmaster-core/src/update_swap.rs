//! Pure logic for the atomic portable-install update swap - direct port of
//! the non-OS-touching parts of `legacy/ScanMaster.UpdateHelper/Program.cs`:
//! manifest parsing, the user-data-preservation path rule, and the
//! required-free-space calculation. The actual directory rename/zip
//! extraction/process-waiting/restart are real OS operations and live in
//! `scanmaster-updatehelper`, matching this session's established
//! core/app split.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub source_zip: PathBuf,
    pub target_root: PathBuf,
    pub restart_exe: PathBuf,
    pub pid: u32,
    pub version: String,
    /// Installed (not portable) mode: once ScanMaster has exited, run this
    /// setup program with `installer_args` instead of swapping files.
    pub installer: Option<PathBuf>,
    pub installer_args: Vec<String>,
    /// SHA-256 (hex) of `source_zip`, checked once more by the helper just before
    /// it uses the file; empty for a manifest from an older version.
    pub sha256: Option<String>,
}

/// Direct port of `Program.ReadManifest`'s JSON shape - `{ sourceZip,
/// targetRoot, restartExe, pid, version }`. `version` is optional
/// (defaults to `""`), matching the C# original's `TryGetProperty`.
pub fn parse_manifest(json: &str) -> Result<Manifest, String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("manifest is not valid JSON: {e}"))?;
    let get_str = |key: &str| -> Result<String, String> { root.get(key).and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| format!("manifest.{key}")) };

    Ok(Manifest {
        source_zip: PathBuf::from(get_str("sourceZip")?),
        target_root: PathBuf::from(get_str("targetRoot")?),
        restart_exe: PathBuf::from(get_str("restartExe")?),
        pid: root.get("pid").and_then(|v| v.as_u64()).and_then(|p| u32::try_from(p).ok()).ok_or("manifest.pid")?,
        version: root.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        installer: root.get("installer").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(PathBuf::from),
        installer_args: root
            .get("installerArgs")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        sha256: root.get("sha256").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string),
    })
}

/// Serializes a `Manifest` to the exact JSON shape `parse_manifest` reads -
/// the write side, used by `scanmaster-app::update_installer` when writing
/// a real manifest for `scanmaster-updatehelper` to consume, matching
/// `UpdateInstaller.cs`'s own anonymous-object `JsonSerializer.Serialize`
/// call.
pub fn manifest_to_json(m: &Manifest) -> String {
    serde_json::json!({
        "sourceZip": path_to_json_string(&m.source_zip),
        "targetRoot": path_to_json_string(&m.target_root),
        "restartExe": path_to_json_string(&m.restart_exe),
        "pid": m.pid,
        "version": m.version,
        "installer": m.installer.as_deref().map(path_to_json_string).unwrap_or_default(),
        "installerArgs": m.installer_args,
        "sha256": m.sha256.clone().unwrap_or_default(),
    })
    .to_string()
}

fn path_to_json_string(p: &std::path::Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Direct port of `Program.IsUserDataPath`: paths whose CONTENT must never
/// be overwritten by an update if a local copy already exists (user
/// preferences DB, downloaded language packs, log files, the portable
/// marker). `rel` is a zip-entry-style path (may use either separator).
pub fn is_user_data_path(rel: &str) -> bool {
    let n = rel.replace('\\', "/");
    let n = n.trim_start_matches('/');
    let lower = n.to_lowercase();
    if lower.ends_with(".log") {
        return true;
    }
    if lower == "portable.marker" {
        return true;
    }
    if lower == "scan_master.db" {
        return true;
    }
    if lower.starts_with("data/") {
        return true;
    }
    if lower.starts_with("tools/dictionaries/") {
        return true;
    }
    if lower.starts_with("tools/paddleocr/models/") {
        return true;
    }
    false
}

/// Direct port of the `required` calculation inside `EnsureFreeSpace`: the
/// uncompressed update size plus a 10% margin, truncated toward zero
/// (matching C#'s `(long)(uncompressed * 1.10)` cast).
pub fn required_space_bytes(uncompressed: u64) -> u64 {
    (uncompressed as f64 * 1.10) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_manifest_reads_a_real_shaped_manifest() {
        let json = r#"{
            "sourceZip": "C:\\Update\\ScanMaster-portable-2.16.0.zip",
            "targetRoot": "C:\\ScanMaster",
            "restartExe": "C:\\ScanMaster\\ScanMaster.exe",
            "pid": 12345,
            "version": "2.16.0"
        }"#;
        let m = parse_manifest(json).unwrap();
        assert_eq!(m.pid, 12345);
        assert_eq!(m.version, "2.16.0");
        assert_eq!(m.target_root, PathBuf::from("C:\\ScanMaster"));
    }

    #[test]
    fn manifest_to_json_then_parse_manifest_round_trips() {
        let original = Manifest { source_zip: PathBuf::from(r"C:\Update\ScanMaster-portable-2.16.0.zip"), target_root: PathBuf::from(r"C:\ScanMaster"), restart_exe: PathBuf::from(r"C:\ScanMaster\ScanMaster.exe"), pid: 54321, version: "2.16.0".to_string(), installer: None, installer_args: Vec::new(), sha256: None };
        let json = manifest_to_json(&original);
        let parsed = parse_manifest(&json).unwrap();
        assert_eq!(parsed, original);
    }

    #[test]
    fn manifest_to_json_produces_the_exact_field_names_the_c_sharp_original_used() {
        let m = Manifest { source_zip: PathBuf::from("a.zip"), target_root: PathBuf::from("root"), restart_exe: PathBuf::from("restart.exe"), pid: 1, version: "1.0".to_string(), installer: None, installer_args: Vec::new(), sha256: None };
        let json = manifest_to_json(&m);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value.get("sourceZip").is_some());
        assert!(value.get("targetRoot").is_some());
        assert!(value.get("restartExe").is_some());
        assert!(value.get("pid").is_some());
        assert!(value.get("version").is_some());
    }

    #[test]
    fn manifest_installer_and_args_round_trip_and_default_to_none() {
        let m = Manifest { source_zip: PathBuf::from("a.zip"), target_root: PathBuf::from("root"), restart_exe: PathBuf::from("r.exe"), pid: 1, version: "1".to_string(), installer: Some(PathBuf::from(r"C:\Temp\Setup.exe")), installer_args: vec!["/SILENT".to_string(), "/RESTARTAPP=1".to_string()], sha256: None };
        assert_eq!(parse_manifest(&manifest_to_json(&m)).unwrap(), m);
        let old = parse_manifest(r#"{"sourceZip":"a","targetRoot":"b","restartExe":"c","pid":1}"#).unwrap();
        assert_eq!((old.installer, old.installer_args.len()), (None, 0), "manifests from older versions have no installer");
    }

    #[test]
    fn parse_manifest_defaults_version_to_empty_when_absent() {
        let json = r#"{"sourceZip":"a","targetRoot":"b","restartExe":"c","pid":1}"#;
        let m = parse_manifest(json).unwrap();
        assert_eq!(m.version, "");
    }

    #[test]
    fn parse_manifest_fails_cleanly_on_a_missing_required_field() {
        let json = r#"{"sourceZip":"a","targetRoot":"b","pid":1}"#;
        assert!(parse_manifest(json).is_err());
    }

    #[test]
    fn is_user_data_path_flags_every_documented_category() {
        assert!(is_user_data_path("scanmaster.log"));
        assert!(is_user_data_path("logs/old.LOG"));
        assert!(is_user_data_path("portable.marker"));
        assert!(is_user_data_path("scan_master.db"));
        assert!(is_user_data_path("data/notes.smdx"));
        assert!(is_user_data_path("tools/dictionaries/en-US/en_US.dic"));
        assert!(is_user_data_path("tools/paddleocr/models/en_PP-OCRv4.onnx"));
        assert!(is_user_data_path(r"data\subfolder\file.txt")); // backslash form
    }

    #[test]
    fn is_user_data_path_does_not_flag_ordinary_app_files() {
        assert!(!is_user_data_path("app/scanmaster-app.exe"));
        assert!(!is_user_data_path("help/index.html"));
        assert!(!is_user_data_path("tools/pandoc.exe"));
        assert!(!is_user_data_path("tools/tesseract/tessdata/eng.traineddata")); // bundled, not downloaded
    }

    #[test]
    fn required_space_bytes_adds_a_real_ten_percent_margin() {
        assert_eq!(required_space_bytes(1_000_000_000), 1_100_000_000);
        assert_eq!(required_space_bytes(0), 0);
    }

    #[test]
    fn a_pid_that_does_not_fit_is_refused_not_truncated() {
        let json = r#"{"sourceZip":"a","targetRoot":"b","restartExe":"c","pid":4294967297,"version":"1"}"#;
        assert!(parse_manifest(json).is_err());
    }

    #[test]
    fn the_checked_hash_travels_in_the_manifest() {
        let m = Manifest { source_zip: PathBuf::from("a.zip"), target_root: PathBuf::from("root"), restart_exe: PathBuf::from("r.exe"), pid: 1, version: "1".to_string(), installer: None, installer_args: Vec::new(), sha256: Some("ab".repeat(32)) };
        assert_eq!(parse_manifest(&manifest_to_json(&m)).unwrap().sha256, m.sha256);
        let none = Manifest { sha256: None, ..m };
        assert_eq!(parse_manifest(&manifest_to_json(&none)).unwrap().sha256, None);
    }
}
