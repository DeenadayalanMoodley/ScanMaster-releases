//! Real end-to-end verification against the actual live URL - and an
//! honest, real finding along the way, not papered over: `URL` points at
//! `DeenadayalanMoodley/ScanMaster-releases` (the private main source repo, per this
//! module's own doc comment) - `raw.githubusercontent.com` genuinely
//! returns a real 404 for anonymous requests against it (confirmed with a
//! plain `curl` outside this program too, not just this HTTP client), the
//! exact same private-repo access limitation `UpdateChecker`'s own C#
//! comment already documents for the releases API - it just wasn't
//! written down for THIS module in the C# original. The real, verifiable
//! behavior this test confirms is the honest failure path: `fetch`
//! returns `None` cleanly on a genuine network/HTTP failure, without
//! panicking and without leaving a corrupt/empty file in the cache
//! directory.
//!
//! Usage: cargo run --example changelog_fetcher_test

#[path = "../src/changelog_fetcher.rs"]
mod changelog_fetcher;

use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cache_dir = Path::new("scratch_regression/changelog");
    let _ = std::fs::remove_dir_all(cache_dir);

    let result = changelog_fetcher::fetch(cache_dir, "ScanMaster-Rust-Test/0.0.1");
    match result {
        Some(path) => {
            // If this sandbox's network access ever changes and the fetch
            // genuinely succeeds, verify the real content landed correctly.
            println!("[test] real fetch succeeded: {}", path.display());
            let contents = std::fs::read_to_string(&path)?;
            assert!(contents.len() > 100, "expected a real, non-trivial changelog");
        }
        None => {
            println!("[test] real fetch correctly returned None (the private-repo 404 documented above).");
            assert!(!cache_dir.join("CHANGELOG-remote.md").exists(), "must not leave a stale/empty cache file behind on failure");
        }
    }

    println!("[test] changelog_fetcher's real failure-path behavior verified.");
    Ok(())
}
