//! Checks the project's GitHub Releases for a newer version of ScanMaster -
//! Rust port of `legacy/ScanMaster.Core/Updates/UpdateChecker.cs`, via `ureq`
//! (already a dependency, used the same way by `scan_escl.rs`) instead of
//! `System.Net.Http.HttpClient`.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::time::Duration;

/// Public mirror repo - the main source repo is private, and GitHub's API
/// 404s anonymous HTTP requests against private repos, so an in-app
/// auto-updater can only ever reach the mirror. Deliberately NOT
/// `/releases/latest` (404s when no release is flagged "Latest", and
/// skips prereleases) - a small page of releases is walked instead,
/// matching the C# original's own documented reasoning.
/// `per_page=30` (not GitHub's default 10, and not the C# original's own
/// `per_page`) - real gap found live: `pick_release_record` now scans
/// every returned entry for the highest parsed version rather than
/// trusting array order (see its own doc comment for why), so a small
/// page risked missing a real newer release entirely if this repo's
/// return order buries it past the first page - confirmed happening for
/// real against the live API, not a hypothetical.
pub const RELEASES_API: &str = "https://api.github.com/repos/DeenadayalanMoodley/ScanMaster-releases/releases?per_page=30";

/// The test feed named by `SCANMASTER_UPDATE_FEED` (a local server, so the whole update path
/// can be tried without publishing a release). Debug builds only: a released program ignores the
/// variable, because a test feed has no signatures and anything able to set a variable could
/// otherwise have ScanMaster install what it liked.
pub(crate) fn test_feed() -> Option<String> {
    test_feed_from(std::env::var("SCANMASTER_UPDATE_FEED").ok(), cfg!(debug_assertions))
}

fn test_feed_from(value: Option<String>, debug_build: bool) -> Option<String> {
    value.filter(|u| debug_build && !u.trim().is_empty())
}

fn releases_url() -> String {
    test_feed().unwrap_or_else(|| RELEASES_API.to_string())
}

/// Whether a release tag is plain enough to be used: letters, digits, `.`, `-`, `+` and `_`
/// only, and no `..`. The tag is text from the release page, and a tag such as
/// `v9.0.0-a\..\..\x.1` used to pass as a newer version.
pub(crate) fn is_safe_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 64 && !tag.contains("..") && tag.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_'))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SimpleVersion {
    pub major: i64,
    pub minor: i64,
    pub build: i64,
    /// False for a pre-release (`-beta.N`): it ranks below the final release
    /// of the same x.y.z, whatever N is (field order is the comparison order).
    pub final_release: bool,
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
        if !is_safe_tag(s) {
            return None;
        }
        let (base, suffix_revision) = match s.split_once('-') {
            Some((base, suffix)) => (base, suffix.rsplit('.').next()?.parse::<i64>().ok()),
            None => (s, None),
        };
        let final_release = !s.contains('-');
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
        Some(Self { major: nums[0], minor: nums[1], build: nums[2], final_release, revision: nums[3] })
    }

    pub fn to_string_full(&self) -> String {
        format!("{}.{}.{}.{}", self.major, self.minor, self.build, self.revision)
    }
}

/// Which releases the updater offers: only final releases (`Stable`), those and release
/// candidates (`v2.23.0-rc.1`, `Candidate`), or those and betas (`v2.23.0-beta.4`, `Beta`).
/// Each channel includes the ones before it, so a beta user also gets stable releases that are
/// newer than the newest beta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Stable,
    Candidate,
    Beta,
}

impl Channel {
    pub fn from_setting(value: &str) -> Option<Channel> {
        match value.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Channel::Stable),
            "candidate" | "rc" => Some(Channel::Candidate),
            "beta" => Some(Channel::Beta),
            _ => None,
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Candidate => "candidate",
            Channel::Beta => "beta",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Candidate => "release candidate",
            Channel::Beta => "beta",
        }
    }

    /// The channel a release tag belongs to, from the tag itself (a `-beta.N` or `-rc.N` suffix),
    /// not from GitHub's prerelease flag: the flag is set by hand at publishing time, and a final
    /// release published with it set hid itself from every stable user once already.
    pub fn of_tag(tag: &str) -> Channel {
        let lower = tag.to_ascii_lowercase();
        match lower.split_once('-') {
            None => Channel::Stable,
            Some((_, suffix)) if suffix.starts_with("rc") || suffix.starts_with("candidate") => Channel::Candidate,
            Some(_) => Channel::Beta,
        }
    }

    /// Whether this channel offers a release of the given channel.
    pub fn admits(self, release: Channel) -> bool {
        release.rank() >= self.rank_floor()
    }

    fn rank(self) -> u8 {
        match self {
            Channel::Beta => 0,
            Channel::Candidate => 1,
            Channel::Stable => 2,
        }
    }

    fn rank_floor(self) -> u8 {
        self.rank()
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
pub fn check_result(current_version: &SimpleVersion, user_agent: &str, channel: Channel) -> CheckResult {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().into();

    let response = agent
        .get(releases_url())
        .header("User-Agent", user_agent)
        .header("Accept", "application/vnd.github+json")
        .call();

    let mut response = match response {
        Ok(r) => r,
        Err(e) => return CheckResult { status: CheckStatus::CheckFailed, info: None, error: Some(e.to_string()) },
    };

    let read = scanmaster_core::limits::read_limited(response.body_mut().as_reader(), scanmaster_core::limits::MAX_HTTP_TEXT_BYTES)
        .map_err(|e| e.to_string())
        .and_then(|bytes| String::from_utf8(bytes).map_err(|_| "the answer is not text".to_string()));
    let body = match read {
        Ok(body) => body,
        Err(e) => return CheckResult { status: CheckStatus::CheckFailed, info: None, error: Some(e) },
    };

    parse_check_result(&body, current_version, channel)
}

fn parse_check_result(json_body: &str, current_version: &SimpleVersion, channel: Channel) -> CheckResult {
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

    let Some((entry, release_ver)) = pick_release_record(releases_array, channel) else {
        return CheckResult { status: CheckStatus::UpToDate, info: None, error: None };
    };

    let tag = entry.get("tag_name").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let body = entry.get("body").and_then(|v| v.as_str()).unwrap_or("").to_string();

    if release_ver <= *current_version {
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

/// Returns the eligible (non-draft, and non-prerelease unless
/// `allow_prerelease`) entry with the HIGHEST parsed version, not just
/// the first one encountered in whatever order the API happened to
/// return.
///
/// Real bug fixed here (user-reported: "I just checked for updates with
/// beta 3 and it says I am on the latest version" - immediately after
/// beta.4 was published): every release this project has ever published
/// under the Rust rewrite is flagged `prerelease: true` on GitHub (they
/// are all betas, by definition), so the old unconditional
/// `!prerelease` filter below discarded every single one of them,
/// unconditionally - the update checker could never have found ANY
/// update, for ANY user, ever, until this project ships an actual
/// non-prerelease version. `allow_prerelease` is threaded in from
/// `check_result`'s caller, which passes `true` exactly when the
/// running binary's own version string is itself a prerelease (contains
/// a `-` suffix) - so a beta build gets offered newer betas, while a
/// hypothetical future stable build is never pushed onto an
/// experimental prerelease automatically.
///
/// Real bug fixed here (found live, via `gh api` directly against the
/// real releases list): this used to be a straight port of C#'s
/// `PickReleaseRecord`, which assumes the API returns releases newest-
/// first and just grabs the first eligible one. That assumption is
/// false for `ScanMaster-releases` specifically - every release there
/// shares the exact same `created_at` (the repo's `main` branch is a
/// static asset-mirror target that never advances, so every tag points
/// at the same commit), and GitHub's tie-break order for identical
/// `created_at` values does NOT reliably match publish recency: a real
/// fetch of the first 10 entries returned `v2.21.6` (published back in
/// July) while `v1.0.0-beta.11` (published today, genuinely the highest
/// release id in the whole repo) didn't appear in that page at all -
/// confirmed directly against the live API, not assumed. Comparing
/// actual parsed versions instead of trusting array order is correct
/// regardless of whatever order the API returns, and also naturally
/// skips non-version tags this repo carries for unrelated purposes
/// (`piper-assets-v1`, `supertonic-assets-v1`) instead of the old code's
/// risk of a hard `CheckFailed` if one of those ever ended up "first".
fn pick_release_record(releases_array: &[serde_json::Value], channel: Channel) -> Option<(&serde_json::Value, SimpleVersion)> {
    releases_array
        .iter()
        .filter(|entry| !entry.get("draft").and_then(|v| v.as_bool()).unwrap_or(false))
        .filter_map(|entry| {
            let tag = entry.get("tag_name").and_then(|v| v.as_str())?;
            if !channel.admits(Channel::of_tag(tag)) {
                return None;
            }
            let ver = SimpleVersion::parse(tag.trim_start_matches(['v', 'V']))?;
            Some((entry, ver, Channel::of_tag(tag).rank()))
        })
        // The highest version; of the same x.y.z, the final release over a candidate over a beta
        // (the revision number alone cannot tell `-rc.1` from `-beta.3`), then the revision.
        .max_by(|(_, a, ar), (_, b, br)| {
            (a.major, a.minor, a.build, a.final_release, *ar, a.revision).cmp(&(b.major, b.minor, b.build, b.final_release, *br, b.revision))
        })
        .map(|(entry, ver, _)| (entry, ver))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_program_ignores_the_test_feed_variable() {
        let feed = Some("http://127.0.0.1:1/releases".to_string());
        assert_eq!(test_feed_from(feed.clone(), false), None);
        assert_eq!(test_feed_from(feed.clone(), true), feed);
        assert_eq!(test_feed_from(Some("  ".to_string()), true), None);
    }

    #[test]
    fn a_tag_with_anything_but_version_characters_is_not_a_version() {
        for bad in [r"9.0.0-a\..\..\x.1", "9.0.0-a/b.1", "9.0.0-..1", "9.0.0 -beta.1", "9.0.0-c:.1", ""] {
            assert_eq!(SimpleVersion::parse(bad), None, "{bad:?}");
        }
        for good in ["2.72.0", "2.22.0-beta.34", "2.23.0-rc.1"] {
            assert!(SimpleVersion::parse(good).is_some(), "{good}");
        }
    }

    #[test]
    fn the_final_release_ranks_above_its_own_betas() {
        let beta = SimpleVersion::parse("2.22.0-beta.34").unwrap();
        let stable = SimpleVersion::parse("2.22.0").unwrap();
        assert!(stable > beta, "{stable:?} vs {beta:?}");
        assert!(SimpleVersion::parse("2.22.1-beta.1").unwrap() > stable);
        assert!(SimpleVersion::parse("2.22.0-beta.35").unwrap() > beta);
    }

    #[test]
    fn simple_version_parses_and_pads_missing_components() {
        let v = SimpleVersion::parse("2.15.10").unwrap();
        assert_eq!(v, SimpleVersion { major: 2, minor: 15, build: 10, final_release: true, revision: 0 });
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
        assert_eq!(v, SimpleVersion { major: 1, minor: 0, build: 0, final_release: false, revision: 10 });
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
        let (picked, _) = pick_release_record(releases.as_array().unwrap(), Channel::Stable).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.15.8");
    }

    #[test]
    fn pick_release_record_with_allow_prerelease_considers_prereleases_too() {
        // Real bug fixed here (user-reported, immediately after
        // publishing v2.22.0-beta.4: "I just checked for updates with
        // beta 3 and it says I am on the latest version") - every real
        // release this project publishes is a GitHub prerelease, so
        // without `allow_prerelease` the checker could never offer ANY
        // of them, ever.
        let releases: serde_json::Value = serde_json::from_str(
            r#"[
                {"tag_name": "v2.22.0-beta.3", "draft": false, "prerelease": true},
                {"tag_name": "v2.22.0-beta.4", "draft": false, "prerelease": true}
            ]"#,
        )
        .unwrap();
        let (picked, _) = pick_release_record(releases.as_array().unwrap(), Channel::Beta).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.22.0-beta.4");
        // Without the flag, both are still correctly excluded - a stable
        // build must never be silently offered an experimental beta.
        assert!(pick_release_record(releases.as_array().unwrap(), Channel::Stable).is_none());
    }

    #[test]
    fn pick_release_record_returns_none_when_nothing_is_eligible() {
        // Real behavior change, deliberate: the old code fell back to
        // returning the first entry even if it was a draft - meaning a
        // draft could be offered as a real update. Nothing eligible now
        // genuinely means nothing eligible.
        let releases: serde_json::Value = serde_json::from_str(r#"[{"tag_name": "v2.16.0", "draft": true}]"#).unwrap();
        assert!(pick_release_record(releases.as_array().unwrap(), Channel::Stable).is_none());
    }

    #[test]
    fn pick_release_record_finds_the_highest_version_regardless_of_array_order() {
        // Real bug fixed here (found live against the real API - see
        // pick_release_record's own doc comment): a real repo can return
        // its newest release anywhere in the array, not necessarily
        // first. Deliberately out of "creation" order here to prove the
        // fix picks by version, not position. Scoped to one version
        // line (2.15.x) - see `pick_release_record_a_lower_major_never_
        // beats_a_higher_major_even_if_newer` for the real, separate
        // problem this project's own 1.0.0-beta.N Rust-rewrite numbering
        // has against the old 2.21.x C# line sharing this same feed.
        let releases: serde_json::Value = serde_json::from_str(
            r#"[
                {"tag_name": "v2.15.6", "draft": false, "prerelease": false},
                {"tag_name": "not-a-real-version-tag", "draft": false, "prerelease": false},
                {"tag_name": "v2.15.11", "draft": false, "prerelease": false},
                {"tag_name": "v2.15.10", "draft": false, "prerelease": false}
            ]"#,
        )
        .unwrap();
        let (picked, ver) = pick_release_record(releases.as_array().unwrap(), Channel::Stable).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.15.11");
        assert_eq!(ver, SimpleVersion { major: 2, minor: 15, build: 11, final_release: true, revision: 0 });
    }

    #[test]
    fn pick_release_record_a_lower_major_never_beats_a_higher_major_even_if_newer() {
        // Real, currently-live problem found while fixing the array-order
        // bug above, NOT something this function can fix on its own: the
        // Rust rewrite's version numbering (1.0.0-beta.N) restarted from
        // 1.0.0, which is numerically LOWER than the old C# line's final
        // release (2.21.6) - sharing one release feed means a purely
        // numeric "highest version wins" comparison will always prefer
        // the old C# release over any new Rust beta, forever, unless the
        // Rust line's version number is bumped past 2.21.6 for real (a
        // product decision, not a parsing bug - flagged here rather than
        // silently worked around with a hidden filter).
        let releases: serde_json::Value = serde_json::from_str(
            r#"[
                {"tag_name": "v2.21.6", "draft": false, "prerelease": false},
                {"tag_name": "v1.0.0-beta.11", "draft": false, "prerelease": false}
            ]"#,
        )
        .unwrap();
        let (picked, _) = pick_release_record(releases.as_array().unwrap(), Channel::Stable).unwrap();
        assert_eq!(picked.get("tag_name").unwrap().as_str().unwrap(), "v2.21.6");
    }

    #[test]
    fn parse_check_result_reports_up_to_date_when_current() {
        let body = r#"[{"tag_name": "v1.0.0", "draft": false, "prerelease": false, "body": "notes"}]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        let result = parse_check_result(body, &current, Channel::Stable);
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
        let result = parse_check_result(body, &current, Channel::Stable);
        assert_eq!(result.status, CheckStatus::UpdateAvailable);
        let info = result.info.unwrap();
        assert_eq!(info.tag_name, "v2.0.0");
        assert_eq!(info.installer_url.as_deref(), Some("https://example.com/setup.exe"));
        assert_eq!(info.zip_url.as_deref(), Some("https://example.com/portable.zip"));
    }

    #[test]
    fn parse_check_result_treats_an_unparseable_tag_as_no_update_found() {
        // Real behavior change, deliberate (see pick_release_record's own
        // doc comment): a non-version tag no longer hard-fails the whole
        // check - this repo genuinely carries non-version release tags
        // (piper-assets-v1, supertonic-assets-v1) that must never block
        // finding a real, valid, newer release elsewhere in the list.
        let body = r#"[{"tag_name": "not-a-version", "draft": false, "prerelease": false}]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        let result = parse_check_result(body, &current, Channel::Stable);
        assert_eq!(result.status, CheckStatus::UpToDate);
    }

    #[test]
    fn parse_check_result_fails_cleanly_on_non_array_json() {
        let result = parse_check_result(r#"{"message": "rate limited"}"#, &SimpleVersion::parse("1.0.0").unwrap(), Channel::Stable);
        assert_eq!(result.status, CheckStatus::CheckFailed);
    }

    fn tags(list: &[&str]) -> serde_json::Value {
        serde_json::Value::Array(list.iter().map(|t| serde_json::json!({"tag_name": t, "draft": false, "prerelease": false})).collect())
    }

    fn picked(list: &[&str], channel: Channel) -> Option<String> {
        let value = tags(list);
        pick_release_record(value.as_array().unwrap(), channel).map(|(e, _)| e["tag_name"].as_str().unwrap().to_string())
    }

    #[test]
    fn each_channel_offers_its_own_releases_and_the_more_stable_ones() {
        let all = ["v2.22.13", "v2.23.0-beta.4", "v2.23.0-rc.1", "v2.22.14"];
        assert_eq!(picked(&all, Channel::Stable).as_deref(), Some("v2.22.14"));
        assert_eq!(picked(&all, Channel::Candidate).as_deref(), Some("v2.23.0-rc.1"));
        assert_eq!(picked(&all, Channel::Beta).as_deref(), Some("v2.23.0-rc.1"), "a candidate outranks a beta of the same version");
        assert_eq!(picked(&["v2.23.0-beta.4", "v2.22.13"], Channel::Beta).as_deref(), Some("v2.23.0-beta.4"));
        assert_eq!(picked(&["v2.23.0-beta.4", "v2.22.13"], Channel::Candidate).as_deref(), Some("v2.22.13"));
        assert_eq!(picked(&["v2.23.0-beta.4"], Channel::Stable), None);
        assert_eq!(picked(&["v2.23.0", "v2.23.0-rc.2", "v2.23.0-beta.9"], Channel::Beta).as_deref(), Some("v2.23.0"), "the final release outranks its candidates and betas");
    }

    #[test]
    fn the_tag_decides_the_channel_not_githubs_prerelease_flag() {
        // A final release published with the prerelease flag set must still reach stable users.
        let body = r#"[{"tag_name": "v9.0.0", "draft": false, "prerelease": true}]"#;
        let current = SimpleVersion::parse("1.0.0").unwrap();
        assert_eq!(parse_check_result(body, &current, Channel::Stable).status, CheckStatus::UpdateAvailable);
        assert_eq!(Channel::of_tag("v2.23.0-rc.1"), Channel::Candidate);
        assert_eq!(Channel::of_tag("v2.23.0-beta.1"), Channel::Beta);
        assert_eq!(Channel::of_tag("v2.23.0"), Channel::Stable);
        assert_eq!(Channel::from_setting("Candidate"), Some(Channel::Candidate));
        assert_eq!(Channel::from_setting("nonsense"), None);
    }
}
