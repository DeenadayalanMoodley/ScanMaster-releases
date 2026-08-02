//! Pure logic for the atomic portable-install update swap - direct port of
//! the non-OS-touching parts of `ScanMaster.UpdateHelper/Program.cs`:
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
        pid: root.get("pid").and_then(|v| v.as_u64()).ok_or("manifest.pid")? as u32,
        version: root.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string(),
    })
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
}
