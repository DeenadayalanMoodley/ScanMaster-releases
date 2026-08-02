//! Real end-to-end verification against the actual live URL - `URL` now
//! points at the real, public `DeenadayalanMoodley/ScanMaster-releases` mirror
//! (confirmed genuinely public via the GitHub API, `"private": false`,
//! not just assumed), same as `update_checker.rs` already does. As of
//! this test, no `CHANGELOG.md` has actually been published to that repo
//! yet, so `fetch()` still returns a real, honest `None` - but for a
//! materially different, smaller reason than before (a real 404 for a
//! not-yet-published file in a reachable public repo, not an unreachable
//! private one). This test verifies the real failure-path contract either
//! way: `fetch` returns `None` cleanly without panicking and without
//! leaving a corrupt/empty file in the cache directory, and picks up a
//! real successful fetch automatically once a `CHANGELOG.md` is added to
//! the mirror.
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
            println!("[test] real fetch correctly returned None (no CHANGELOG.md published to the mirror repo yet).");
            assert!(!cache_dir.join("CHANGELOG-remote.md").exists(), "must not leave a stale/empty cache file behind on failure");
        }
    }

    println!("[test] changelog_fetcher's real failure-path behavior verified.");
    Ok(())
}
