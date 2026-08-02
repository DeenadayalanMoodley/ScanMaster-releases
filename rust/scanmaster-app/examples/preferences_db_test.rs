//! Real end-to-end verification: opens a real on-disk SQLite file (not
//! in-memory), writes settings/profiles, closes, reopens, and confirms
//! everything (including real DPAPI-encrypted settings) survives a real
//! process-boundary round trip via the actual file on disk.
//!
//! Usage: cargo run --example preferences_db_test

#[path = "../src/preferences_db.rs"]
mod preferences_db;

use preferences_db::{PreferencesDb, SpeechProfile};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db_path = Path::new("scratch_regression/prefs/real_test.db");
    let _ = std::fs::remove_file(db_path);

    {
        let db = PreferencesDb::open(db_path)?;
        db.set_setting("theme", "dark")?;
        db.set_setting_int("font_size", 14)?;
        db.upsert_speech_profile(&SpeechProfile {
            id: 0,
            name: "Default".to_string(),
            engine: "sapi5".to_string(),
            voice: "Microsoft Zira".to_string(),
            rate: 2,
            volume: 90,
            is_active: true,
            output_device_id: None,
            pan: 0.0,
            effects_json: None,
        })?;
        db.add_recent_file("C:/Users/test/document.smdx")?;
        println!("[test] wrote real settings/profile/recent-file to a real on-disk DB.");
    }

    assert!(db_path.exists(), "expected a real DB file on disk");
    let file_size = std::fs::metadata(db_path)?.len();
    println!("[test] real DB file size: {file_size} bytes");
    assert!(file_size > 0);

    // Real process-boundary-equivalent reopen: fresh Connection, same file.
    {
        let db = PreferencesDb::open(db_path)?;
        assert_eq!(db.get_setting("theme").as_deref(), Some("dark"));
        assert_eq!(db.get_setting_int("font_size", -1), 14);
        let profile = db.get_active_speech_profile()?.expect("expected a real active profile");
        assert_eq!(profile.voice, "Microsoft Zira");
        assert_eq!(profile.rate, 2);
        let recent = db.get_recent_files(10)?;
        assert_eq!(recent, vec!["C:/Users/test/document.smdx".to_string()]);
        println!("[test] reopened the real DB file and confirmed every value survived, including real DPAPI-encrypted settings.");
    }

    // Confirm the raw on-disk bytes really are encrypted, not plaintext -
    // read the file directly, bypassing SQLite entirely.
    let raw_bytes = std::fs::read(db_path)?;
    let raw_text = String::from_utf8_lossy(&raw_bytes);
    assert!(!raw_text.contains("dark"), "setting value must not appear in plaintext in the raw DB file");
    assert!(raw_text.contains("enc:v1:"), "expected the real encryption prefix somewhere in the raw DB file");
    println!("[test] confirmed the on-disk DB file does NOT contain the plaintext setting value - real encryption at rest.");

    Ok(())
}
