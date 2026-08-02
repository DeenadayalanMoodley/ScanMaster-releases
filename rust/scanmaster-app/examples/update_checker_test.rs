//! Real end-to-end verification: queries the actual live GitHub releases
//! API for this project's real mirror repo (DeenadayalanMoodley/ScanMaster-releases)
//! and confirms the real HTTP round-trip, real JSON parsing, and real
//! version comparison all work against genuine data, not a mock server.
//!
//! Usage: cargo run --example update_checker_test

#[path = "../src/update_checker.rs"]
mod update_checker;

use update_checker::{CheckStatus, SimpleVersion};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A deliberately ancient "current version" so any real release on the
    // mirror will report as an available update - proves the real HTTP
    // round-trip and JSON parsing work end to end.
    let ancient = SimpleVersion::parse("0.0.1").unwrap();
    let result = update_checker::check_result(&ancient, "ScanMaster-Rust-Test/0.0.1");

    println!("[test] status: {:?}", result.status);
    if let Some(err) = &result.error {
        println!("[test] error: {err}");
    }

    match result.status {
        CheckStatus::UpdateAvailable => {
            let info = result.info.expect("UpdateAvailable must carry Some(info)");
            println!("[test] real tag: {}", info.tag_name);
            println!("[test] real version: {}", info.version.to_string_full());
            println!("[test] notes (first 100 chars): {:?}", info.notes.chars().take(100).collect::<String>());
            println!("[test] installer_url: {:?}", info.installer_url);
            println!("[test] zip_url: {:?}", info.zip_url);
            assert!(!info.tag_name.is_empty());
        }
        CheckStatus::CheckFailed => {
            // Only acceptable if this sandbox genuinely can't reach GitHub
            // right now - fail loudly otherwise so a real regression isn't
            // silently swallowed.
            panic!("real network check failed: {:?}", result.error);
        }
        CheckStatus::UpToDate => {
            panic!("expected UpdateAvailable against version 0.0.1, got UpToDate - the mirror repo may have no releases");
        }
    }

    println!("[test] real GitHub releases API round-trip verified end to end.");
    Ok(())
}
