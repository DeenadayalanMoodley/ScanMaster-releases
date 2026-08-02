//! Real, end-to-end verification of `addon_manager` against the actual
//! live GitHub mirror repo (`DeenadayalanMoodley/ScanMaster-releases`) - not a mock.
//! Exercises the full download -> verify -> atomic-install -> status-check
//! -> remove cycle, plus a real pinned-hash mismatch rejection, using a
//! small real file (the mirror's own `README.md`) rather than one of the
//! ~63 MB Piper voice files, to keep this example fast to re-run.
//!
//! Run with: cargo run -p scanmaster-app --example addon_manager_test

#[path = "../src/addon_manager.rs"]
mod addon_manager;

use scanmaster_core::addon_models::{AddonCategory, AddonDescriptor, AddonFile, AddonStatus};

const README_URL: &str = "https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/README.md";
const README_SHA256: &str = "8da3d9ecb7ea16a9c08e596709d1fc9df0e125b1b1321dd882e149bc2f899700";

fn main() {
    let base = std::env::temp_dir().join(format!("scanmaster_addon_manager_example_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();

    println!("== Real download + correct pinned-hash verification ==");
    {
        let addon = AddonDescriptor {
            id: "mirror-readme".to_string(),
            display_name: "Mirror README".to_string(),
            category: AddonCategory::SpeechEngine,
            description: "Real small file from the live mirror repo.".to_string(),
            root_dir: "mirror-readme".to_string(),
            files: vec![AddonFile::new("README.md", README_URL, README_SHA256)],
            estimated_bytes: 0,
            license_note: None,
        };

        assert_eq!(addon_manager::get_status(&base, &addon), AddonStatus::Available);

        let mut progress_calls = 0;
        addon_manager::install(&base, &addon, "ScanMaster-Rust-Test/1.0", |p| {
            progress_calls += 1;
            println!("  progress: {} ({}/{}) file={:.0}% overall={:.0}%", p.file_name, p.file_index, p.total_files, p.file_pct, p.overall_pct);
        })
        .expect("real install against the live mirror repo failed");
        assert!(progress_calls >= 2, "expected at least a 0% and 100% progress callback");

        assert_eq!(addon_manager::get_status(&base, &addon), AddonStatus::Installed);

        let installed_path = addon_manager::root_dir(&base, &addon).join("README.md");
        let content = std::fs::read_to_string(&installed_path).unwrap();
        assert!(content.contains("ScanMaster"), "installed file should be the real mirror README, got: {content:?}");
        println!("  installed {} bytes to {}", content.len(), installed_path.display());

        println!("  re-running install() with the file already present (should skip, not re-download)...");
        addon_manager::install(&base, &addon, "ScanMaster-Rust-Test/1.0", |_| {}).expect("retry install should be a no-op success");

        addon_manager::remove(&base, &addon).expect("remove should succeed");
        assert_eq!(addon_manager::get_status(&base, &addon), AddonStatus::Available);
        println!("  PASS: install -> verify -> status -> retry-skip -> remove, all real");
    }

    println!("== Real download + WRONG pinned hash correctly rejected ==");
    {
        let addon = AddonDescriptor {
            id: "mirror-readme-bad-hash".to_string(),
            display_name: "Mirror README (bad hash)".to_string(),
            category: AddonCategory::SpeechEngine,
            description: "Same real file, deliberately wrong pinned hash.".to_string(),
            root_dir: "mirror-readme-bad-hash".to_string(),
            files: vec![AddonFile::new("README.md", README_URL, "0000000000000000000000000000000000000000000000000000000000000000")],
            estimated_bytes: 0,
            license_note: None,
        };

        let result = addon_manager::install(&base, &addon, "ScanMaster-Rust-Test/1.0", |_| {});
        assert!(result.is_err(), "install with a wrong pinned hash must fail, not silently succeed");
        println!("  correctly rejected: {}", result.unwrap_err());

        let installed_path = addon_manager::root_dir(&base, &addon).join("README.md");
        assert!(!installed_path.exists(), "a hash-mismatched file must not be left on disk at the final path");
        assert_eq!(addon_manager::get_status(&base, &addon), AddonStatus::Available, "status must still say Available after a rejected install");
        println!("  PASS: no corrupt file left behind, status correctly still Available");
    }

    let _ = std::fs::remove_dir_all(&base);
    println!("\nAll real addon_manager checks passed.");
}
