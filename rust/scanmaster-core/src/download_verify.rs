//! Integrity verification for downloaded model/language-pack files - Rust
//! port of `legacy/ScanMaster.Core/Net/DownloadVerifier.cs`, via the `sha2` crate
//! instead of `System.Security.Cryptography.SHA256`. Pure hashing/string
//! logic, no OS-specific dependency, so this lives in `scanmaster-core`
//! (the actual HTTP download that produces the bytes to verify is
//! runtime-dependent and lives in `scanmaster-app::addon_manager`).

use sha2::{Digest, Sha256};

/// Lower-case hex SHA-256 of raw bytes.
pub fn sha256_hex_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex_encode(&hasher.finalize())
}

/// Lower-case hex SHA-256 of a file on disk.
pub fn sha256_hex_file(path: &std::path::Path) -> Result<String, String> {
    let data = std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    Ok(sha256_hex_bytes(&data))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Returns the SHA-256 a content-addressed store advertises for a blob via
/// `ETag`/`X-Linked-ETag`, or `None` if neither header carries one -
/// direct port of `DownloadVerifier.ServerAdvertisedSha256`. Takes the
/// already-extracted header VALUES (the app-side HTTP client is
/// responsible for pulling them off the real response), keeping this
/// function itself independent of any particular HTTP crate's header type.
pub fn server_advertised_sha256<'a>(header_values: impl IntoIterator<Item = &'a str>) -> Option<String> {
    for raw in header_values {
        let mut v = raw.trim().trim_start_matches(['W', '/']).trim().trim_matches('"').to_string();
        if v.to_lowercase().starts_with("sha256:") {
            v = v[7..].to_string();
        }
        if is_sha256_hex(&v) {
            return Some(v.to_lowercase());
        }
    }
    None
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// No expected hash was available; the file is kept, with its computed
    /// hash returned so a caller can log/pin it later.
    NoExpectedHash { computed: String },
    Verified,
    Mismatch { expected: String, actual: String },
}

/// Verifies file bytes against an expected hash - direct port of
/// `DownloadVerifier.Verify`'s decision logic (the pinned hash takes
/// priority over the server-advertised one). Deliberately does NOT delete
/// the file itself on mismatch (unlike the C# original) - that's a real
/// side effect the caller (which owns the actual file path/lifecycle) is
/// responsible for, keeping this function pure.
pub fn verify(actual_hash: &str, pinned_sha256: Option<&str>, server_sha256: Option<&str>) -> VerifyOutcome {
    let expected = pinned_sha256.filter(|s| !s.trim().is_empty()).or(server_sha256.filter(|s| !s.trim().is_empty()));

    match expected {
        None => VerifyOutcome::NoExpectedHash { computed: actual_hash.to_string() },
        Some(expected) => {
            if actual_hash.eq_ignore_ascii_case(expected.trim()) {
                VerifyOutcome::Verified
            } else {
                VerifyOutcome::Mismatch { expected: expected.to_string(), actual: actual_hash.to_string() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_bytes_produces_a_well_formed_64_char_lowercase_hex_digest() {
        let digest = sha256_hex_bytes(b"abc");
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn sha256_hex_bytes_is_deterministic_and_input_sensitive() {
        assert_eq!(sha256_hex_bytes(b"abc"), sha256_hex_bytes(b"abc"));
        assert_ne!(sha256_hex_bytes(b"abc"), sha256_hex_bytes(b"abd"));
        assert_ne!(sha256_hex_bytes(b""), sha256_hex_bytes(b"abc"));
    }

    #[test]
    fn sha256_hex_file_matches_sha256_hex_bytes_for_the_same_content() {
        let dir = std::env::temp_dir().join(format!("scanmaster_sha256_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.bin");
        std::fs::write(&path, b"the quick brown fox").unwrap();

        let from_file = sha256_hex_file(&path).unwrap();
        let from_bytes = sha256_hex_bytes(b"the quick brown fox");
        assert_eq!(from_file, from_bytes);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_advertised_sha256_extracts_from_x_linked_etag_with_prefix() {
        let headers = vec!["\"sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\""];
        assert_eq!(
            server_advertised_sha256(headers),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string())
        );
    }

    #[test]
    fn server_advertised_sha256_strips_weak_etag_prefix() {
        let headers = vec!["W/\"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\""];
        assert_eq!(
            server_advertised_sha256(headers),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string())
        );
    }

    #[test]
    fn server_advertised_sha256_returns_none_for_a_non_hash_etag() {
        let headers = vec!["\"abc123-not-a-real-hash\""];
        assert_eq!(server_advertised_sha256(headers), None);
    }

    #[test]
    fn verify_accepts_a_matching_pinned_hash() {
        let outcome = verify("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", Some("BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD"), None);
        assert_eq!(outcome, VerifyOutcome::Verified);
    }

    #[test]
    fn verify_rejects_a_mismatched_pinned_hash() {
        let outcome = verify("deadbeef", Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"), None);
        assert!(matches!(outcome, VerifyOutcome::Mismatch { .. }));
    }

    #[test]
    fn verify_falls_back_to_server_hash_when_no_pin_exists() {
        let outcome = verify("abc", None, Some("abc"));
        assert_eq!(outcome, VerifyOutcome::Verified);
    }

    #[test]
    fn verify_returns_no_expected_hash_when_neither_is_available() {
        let outcome = verify("some-hash", None, None);
        assert_eq!(outcome, VerifyOutcome::NoExpectedHash { computed: "some-hash".to_string() });
    }
}
