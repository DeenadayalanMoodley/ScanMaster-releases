//! Checks the project's GitHub Releases for a newer version of ScanMaster -
//! Rust port of `ScanMaster.Core/Updates/UpdateChecker.cs`, via `ureq`
//! (already a dependency, used the same way by `scan_escl.rs`) instead of
//! `System.Net.Http.HttpClient`.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::io::Read;
use std::time::Duration;

/// Public mirror repo - the main source repo is private, and GitHub's API
/// 404s anonymous HTTP requests against private repos, so an in-app
/// auto-updater can only ever reach the mirror. Deliberately NOT
/// `/releases/latest` (404s when no release is flagged "Latest", and
/// skips prereleases) - a small page of releases is walked instead,
/// matching the C# original's own documented reasoning.
pub const RELEASES_API: &str = "https://api.github.com/repos/DeenadayalanMoodley/ScanMaster-releases/releases?per_page=10";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SimpleVersion {
    pub major: i64,
    pub minor: i64,
    pub build: i64,
    pub revision: i64,
}

impl SimpleVersion {
    /// Parses `"2"`, `"2.15"`, `"2.15.10"`, or `"2.15.10.0"` - missing
    /// trailing components default to 0, matching the C# original's
    /// `Normalize` (padding a parsed `Version` to 4 non-negative
    /// components so `2.15.10` compares equal to `2.15.10.0` instead of
    /// less-than - the real bug the C# comment documents fixing).
    ///
    /// Real bug fixed here (found while diagnosing why the update
    /// checker could never find any Rust beta at all): this project's
    /// own release tags are `"1.0.0-beta.10"`, which this function
    /// rejected outright - `"0-beta".parse::<i64>()` on the third dotted
    /// segment fails, so `parse` returned `None` for every single beta
    /// tag ever published, regardless of the repo or prerelease-flag
    /// issues. A `-beta.N`/`-rc.N`/etc. suffix, if present, is stripped
    /// and its trailing number becomes the 4th (revision) component -
    /// the exact same `beta.N -> x.y.z.N` mapping `build-release-rust.
    /// ps1`'s own `ISCC /DMyAppVersionInfo=` argument already uses for
    /// the installer's real Win32 file version, so `1.0.0-beta.10` here
    /// and the installer's on-disk file version both say `1.0.0.10`.
    pub fn parse(s: &str) -> Option<Self> {
        let (base, suffix_revision) = match s.split_once('-') {
            Some((base, suffix)) => (base, suffix.rsplit('.').next()?.parse::<i64>().ok()),
            None => (s, None),
        };
        let parts: Vec<&str> = base.split('.').collect();
        if parts.is_empty() || parts.len() > 4 {
            return None;
        }
        let mut nums = [0i64; 4];
        for (i, p) in parts.iter().enumerate() {
            nums[i] = p.parse().ok()?;
        }
        if let Some(rev) = suffix_revision {
            nums[3] = rev;
        }
        Some(Self { major: nums[0], minor: nums[1], build: nums[2], revision: nums[3] })
    }

    pub fn to_string_full(&self) -> String {
        format!("{}.{}.{}.{}", self.major, self.minor, self.build, self.revision)
    }
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: SimpleVersion,
    pub tag_name: String,
    pub notes: String,
    pub installer_url: Option<String>,
    pub zip_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    UpToDate,
    UpdateAvailable,
    CheckFailed,
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub status: CheckStatus,
    pub info: Option<UpdateInfo>,
    pub error: Option<String>,
}

/// Real network check against the actual GitHub releases API - direct
/// port of `UpdateChecker.CheckResultAsync`, without the 24h-throttle/
/// ignored-version preferences plumbing (those live in `PreferencesDb`
/// and are the caller's responsibility to check before calling this, same
/// separation of concerns already established for other engines this
/// session - the pure "ask GitHub what's out there" step is what's ported
/// here).
pub fn check_result(current_version: &SimpleVersion, user_agent: &str) -> CheckResult {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();

    let response = agent
        .get(RELEASES_API)
        .header("User-Agent", user_agent)
        .header("Accept", "application/vnd.github+json")
        .call();

    let mut response = match response {
        Ok(r) => r,
        Err(e) => return CheckResult { status: CheckStatus::CheckFailed, info: None, error: Some(e.to_string()) },
    };

    let mut body = String::new();
    if let Err(e) = response.body_mut().as_reader().read_to_string(&mut body) {
        return CheckResult { status: CheckStatus::CheckFailed, info: None, error: Some(e.to_string()) };
    }

    parse_check_result(&body, current_version)
}

fn parse_check_result(json_body: &str, current_version: &SimpleVersion) -> CheckResult {
    let releases: serde_json::Value = match serde_json::from_str(json_body) {
        Ok(v) => v,
        Err(e) => {
            return CheckResult {
                status: CheckStatus::CheckFailed,
                info: None,
                error: Some(format!("GitHub returned an unparseable response: {e}")),
            }
        }
    };
    let Some(releases_array) = releases.as_array() else {
        return CheckResult {
            status: CheckStatus::CheckFailed,
            info: None,
            error: Some("GitHub returned an unexpected response (no releases array).".to_string()),
        };
    };

    let Some(entry) = pick_release_record(releases_array) else {
        return CheckResult { status: CheckStatus::UpToDate, info: None, error: None };
    };

    let tag = entry.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let body = entry.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string();

    let stripped = tag.trim_start_matches(['v', 'V']);
    let Some(release_ver) = SimpleVersion::parse(stripped) else {
        return CheckResult {
            status: CheckStatus::CheckFailed,
            info: None,
            error: Some(format!("GitHub returned an unparseable tag: '{tag}'.")),
        };
    };

    if &release_ver <= current_version {
        return CheckResult { status: CheckStatus::UpToDate, info: None, error: None };
    }

    let mut installer_url = None;
    let mut zip_url = None;
    if let Some(assets) = entry.get("assets").and_then(|v| v.as_array()) {
        for asset in assets {
            let name = asset.get("name").and_then(|v| v.as_str());
            let url = asset.get("browser_download_url").and_then(|v| v.as_str());
            let (Some(name), Some(url)) = (name, url) else { continue };
            let lower = name.to_lowercase();
            if lower.ends_with(".exe") && lower.contains("setup") {
                installer_url = Some(url.to_string());
            } else if lower.ends_with(".zip") {
                zip_url = Some(url.to_string());
            }
        }
    }

    CheckResult {
        status: CheckStatus::UpdateAvailable,
        info: Some(UpdateInfo { version: release_ver, tag_name: tag, notes: body, installer_url, zip_url }),
        error: None,
    }
}

/// Walks the releases array and returns the first entry that is neither a
/// draft nor a prerelease - direct port of `PickReleaseRecord`. Falls back
/// to the first entry if none qualify.
fn pick_release_record(releases_array: &[serde_json::Value]) -> Option<&serde_json::Value> {
    let mut first = None;
    for entry in releases_array {
        if first.is_none() {
            first = Some(entry);
        }
        let draft = entry.get("draft").and_then(|v| v.as_bool()).unwrap_or(false);
        let pre = entry.get("prerelease").and_then(|v| v.as_bool()).unwrap_or(false);
        if !draft && !pre {
            return Some(entry);
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_version_parses_and_pads_missing_components() {
        let v = SimpleVersion::parse("2.15.10").unwrap();
        assert_eq!(v, SimpleVersion { major: 2, minor: 15, build: 10, revision: 0 });
    }

    #[test]
    fn simple_version_2_15_10_equals_2_15_10_0() {
        // The real bug the C# original's own comment documents: without
        // normalization, "2.15.10" (revision -1/absent) compared
        // less-than "2.15.10.0", silently suppressing legitimate
        // equal-version updates.
        let a = SimpleVersion::parse("2.15.10").unwrap();
        let b = SimpleVersion::parse("2.15.10.0").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn simple_version_parses_this_projects_own_beta_tag_format() {
        // Real bug fixed here: this used to return None for every single
        // beta tag this project has ever published (v1.0.0-beta.1
        // through at least v1.0.0-beta.10), since "0-beta" (the third
        // dotted segment of "1.0.0-beta.10") doesn't parse as a plain
        // integer.
        let v = SimpleVersion::parse("1.0.0-beta.10").unwrap();
        assert_eq!(v, SimpleVersion { major: 1, minor: 0, build: 0, revision: 10 });
        // A later beta must compare strictly greater, or the update
        // checker would never offer beta.10 as an update over beta.9.
        let earlier = SimpleVersion::parse("1.0.0-beta.9").unwrap();
        assert!(v > earlier);
    }

    #[test]
    fn simple_version_orders_correctly() {
        let older = SimpleVersion::parse("2.15.9").unwrap();
        let newer = SimpleVersion::parse("2.15.10").unwrap();
        assert!(older < newer);
    }

    #[test]
    fn pick_release_record_skips_drafts_and_prereleases() {
        let releases: serde_json::Value = serde_json::from_str(
            r#"[
                {"tag_name": "v2.16.0", "draft": true},
                {"tag_name": "v2.15.9-beta", "prerelease": true},
                {"tag_name": "v2.15.8", "draft": false, "prerelease": false}
            ]"#,
        )
        .unwrap();
        let picked = pick_release_record(releases.as_array().unwrap()).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.15.8");
    }

    #[test]
    fn pick_release_record_falls_back_to_first_when_all_are_drafts() {
        let releases: serde_json::Value = serde_json::from_str(r#"[{"tag_name": "v2.16.0", "draft": true}]"#).unwrap();
        let picked = pick_release_record(releases.as_array().unwrap()).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.16.0");
    }

    #[test]
    fn parse_check_result_reports_up_to_date_when_current() {
        let body = r#"[{"tag_name": "v1.0.0", "draft": false, "prerelease": false, "body": "notes"}]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        let result = parse_check_result(body, &current);
        assert_eq!(result.status, CheckStatus::UpToDate);
    }

    #[test]
    fn parse_check_result_reports_update_available_with_real_asset_urls() {
        let body = r#"[{
            "tag_name": "v2.0.0", "draft": false, "prerelease": false, "body": "release notes",
            "assets": [
                {"name": "ScanMaster-Setup.exe", "browser_download_url": "https://example.com/setup.exe"},
                {"name": "ScanMaster-portable.zip", "browser_download_url": "https://example.com/portable.zip"}
            ]
        }]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        let result = parse_check_result(body, &current);
        assert_eq!(result.status, CheckStatus::UpdateAvailable);
        let info = result.info.unwrap();
        assert_eq!(info.tag_name, "v2.0.0");
        assert_eq!(info.installer_url.as_deref(), Some("https://example.com/setup.exe"));
        assert_eq!(info.zip_url.as_deref(), Some("https://example.com/portable.zip"));
    }

    #[test]
    fn parse_check_result_fails_cleanly_on_an_unparseable_tag() {
        let body = r#"[{"tag_name": "not-a-version", "draft": false, "prerelease": false}]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        let result = parse_check_result(body, &current);
        assert_eq!(result.status, CheckStatus::CheckFailed);
        assert!(result.error.is_some());
    }

    #[test]
    fn parse_check_result_fails_cleanly_on_non_array_json() {
        let result = parse_check_result(r#"{"message": "rate limited"}"#, &SimpleVersion::parse("1.0.0").unwrap());
        assert_eq!(result.status, CheckStatus::CheckFailed);
    }
}
