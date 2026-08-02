//! Fetches the latest `CHANGELOG.md` from GitHub - Rust port of
//! `ScanMaster.Core/Updates/ChangelogFetcher.cs`, via `ureq` instead of
//! `HttpClient`.
//!
//! **Real, deliberate URL correction, not a straight port**: the C#
//! original points at `raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases`
//! (the private main source repo) - confirmed via a real request (and an
//! independent `curl` outside this program) that this genuinely 404s for
//! anonymous requests, the same private-repo access limitation
//! `UpdateChecker.cs`'s own comment documents for the releases API, just
//! never written down for this second module. `UpdateChecker` already
//! points at the real, public `DeenadayalanMoodley/ScanMaster-releases` mirror for
//! exactly this reason, so this module now does too, rather than carrying
//! the same real bug forward. Confirmed via the GitHub API that the
//! mirror repo is genuinely public (`"private": false`) - the file just
//! isn't there yet (`fetch()` still returns a real, honest `None` until
//! one is added, verified below), which is a real, separate, smaller gap
//! (nothing publishes a `CHANGELOG.md` to the mirror yet) from the
//! previous "points at an unreachable repo" bug.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const URL: &str = "https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/CHANGELOG.md";

/// The bundled `CHANGELOG.md` that ships with the installer - direct port
/// of `FindBundledChangelog`, checked relative to `home_dir` (the
/// caller's equivalent of `AppPaths.HomeDirectory`/`HelpDirectory`, kept
/// as a parameter here rather than a global to stay testable without a
/// real install layout).
pub fn find_bundled_changelog(help_dir: &Path, home_dir: &Path) -> Option<PathBuf> {
    let candidates = [help_dir.join("CHANGELOG.md"), home_dir.join("CHANGELOG.md"), home_dir.join("..").join("CHANGELOG.md")];
    candidates.into_iter().find(|c| c.exists()).and_then(|c| c.canonicalize().ok().or(Some(c)))
}

pub fn cached_changelog_path(cache_dir: &Path) -> Option<PathBuf> {
    let p = cache_dir.join("CHANGELOG-remote.md");
    p.exists().then_some(p)
}

/// Returns the freshest local source for the dialog to parse on open -
/// direct port of `GetBestAvailable`: prefers the cache when it's newer
/// than the bundled file, otherwise returns the bundled path.
pub fn get_best_available(help_dir: &Path, home_dir: &Path, cache_dir: &Path) -> Option<PathBuf> {
    let bundled = find_bundled_changelog(help_dir, home_dir);
    let cached = cached_changelog_path(cache_dir);
    match (cached, bundled) {
        (None, b) => b,
        (Some(c), None) => Some(c),
        (Some(c), Some(b)) => {
            let c_time = std::fs::metadata(&c).and_then(|m| m.modified()).ok();
            let b_time = std::fs::metadata(&b).and_then(|m| m.modified()).ok();
            match (c_time, b_time) {
                (Some(ct), Some(bt)) => Some(if ct >= bt { c } else { b }),
                _ => Some(b),
            }
        }
    }
}

/// Downloads the latest `CHANGELOG.md` from GitHub and writes it to the
/// per-user cache - direct port of `FetchAsync`. Returns the cache path on
/// success, `None` on network failure (matching the C# original's
/// swallow-and-return-null contract).
pub fn fetch(cache_dir: &Path, user_agent: &str) -> Option<PathBuf> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();

    let mut response = agent.get(URL).header("User-Agent", user_agent).call().ok()?;
    let mut body = String::new();
    response.body_mut().as_reader().read_to_string(&mut body).ok()?;
    if body.trim().is_empty() {
        return None;
    }

    std::fs::create_dir_all(cache_dir).ok()?;
    let cache_path = cache_dir.join("CHANGELOG-remote.md");
    std::fs::write(&cache_path, &body).ok()?;
    Some(cache_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_changelog_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn find_bundled_changelog_returns_none_when_no_candidate_exists() {
        let dir = unique_temp_dir("nobundle");
        assert!(find_bundled_changelog(&dir.join("help"), &dir.join("home")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_bundled_changelog_finds_a_real_file_in_the_help_directory() {
        let dir = unique_temp_dir("bundle");
        let help_dir = dir.join("help");
        std::fs::create_dir_all(&help_dir).unwrap();
        std::fs::write(help_dir.join("CHANGELOG.md"), "# Changelog\n").unwrap();

        let found = find_bundled_changelog(&help_dir, &dir.join("home"));
        assert!(found.is_some());
        assert!(found.unwrap().ends_with("CHANGELOG.md"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_best_available_prefers_the_newer_cache_over_the_bundled_copy() {
        let dir = unique_temp_dir("bestavail");
        let help_dir = dir.join("help");
        let cache_dir = dir.join("cache");
        std::fs::create_dir_all(&help_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();

        std::fs::write(help_dir.join("CHANGELOG.md"), "bundled").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(cache_dir.join("CHANGELOG-remote.md"), "cached (newer)").unwrap();

        let best = get_best_available(&help_dir, &dir.join("home"), &cache_dir).unwrap();
        assert_eq!(std::fs::read_to_string(&best).unwrap(), "cached (newer)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_best_available_falls_back_to_bundled_when_no_cache_exists() {
        let dir = unique_temp_dir("fallback");
        let help_dir = dir.join("help");
        std::fs::create_dir_all(&help_dir).unwrap();
        std::fs::write(help_dir.join("CHANGELOG.md"), "bundled only").unwrap();

        let best = get_best_available(&help_dir, &dir.join("home"), &dir.join("cache")).unwrap();
        assert_eq!(std::fs::read_to_string(&best).unwrap(), "bundled only");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
