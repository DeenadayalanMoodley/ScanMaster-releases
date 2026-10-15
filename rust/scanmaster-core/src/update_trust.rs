//! Who may publish an update. Every file an update installs (the setup program,
//! the portable zip) is signed by the key of whoever makes the release, and the
//! program carries the matching public key. A release page can be edited, or a
//! file on it replaced, by anyone who gets into the account; they cannot sign.
//!
//! What is signed is not the file but a short statement about it: the version,
//! the file's name and its SHA-256, so a signature for one file cannot be used
//! for another, or for another version.

use base64::Engine as _;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// The public half of the release signing key (Ed25519).
pub const UPDATE_PUBLIC_KEY: [u8; 32] = [
    0x36, 0xbe, 0x94, 0x38, 0x7c, 0xde, 0x4f, 0x8b, 0x54, 0x50, 0x78, 0x63, 0xb8, 0xdf, 0x65, 0x34,
    0xd1, 0xb6, 0x58, 0x37, 0x76, 0xa0, 0x73, 0x5d, 0xea, 0x69, 0x1b, 0xb8, 0x4f, 0xa3, 0xc5, 0x8d,
];

/// The text that is signed for one release file.
pub fn signed_statement(version: &str, file_name: &str, sha256_hex: &str) -> Vec<u8> {
    format!("scanmaster-update-v1\nversion={version}\nfile={file_name}\nsha256={sha256_hex}\n").into_bytes()
}

/// The SHA-256 of a file, as lower-case hex, read in pieces.
pub fn sha256_of_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("could not open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(|e| format!("could not read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether `signature_b64` (base64 of a 64-byte Ed25519 signature) signs
/// `statement` with `public_key`.
pub fn verify_statement(public_key: &[u8; 32], statement: &[u8], signature_b64: &str) -> bool {
    let Ok(signature) = base64::engine::general_purpose::STANDARD.decode(signature_b64.trim()) else { return false };
    UnparsedPublicKey::new(&ED25519, public_key).verify(statement, &signature).is_ok()
}

/// Checks a downloaded file against its signature and returns its SHA-256 (which
/// the update helper checks again just before it uses the file).
pub fn verify_file(public_key: &[u8; 32], path: &Path, version: &str, signature_b64: &str) -> Result<String, String> {
    // A release's tag is `v2.22.12` but it is signed as `2.22.12`: the updater hands over the tag,
    // and every signed update was refused as "does not match" until the `v` was dropped here.
    let version = version.trim().trim_start_matches(['v', 'V']);
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("the downloaded file has no name")?;
    let sha = sha256_of_file(path)?;
    if verify_statement(public_key, &signed_statement(version, &release_name(name, version), &sha), signature_b64) {
        Ok(sha)
    } else {
        Err("the update's signature does not match the file".to_string())
    }
}

/// The name a release file has on the release page. A downloaded copy may have been
/// renamed (`ScanMaster-Setup-2.22.9.exe` for `ScanMasterSetup-2.22.9.exe`), so the
/// signed name is the one with the version, not the name on disk.
fn release_name(downloaded: &str, version: &str) -> String {
    if downloaded.to_ascii_lowercase().ends_with(".exe") {
        format!("ScanMasterSetup-{version}.exe")
    } else {
        format!("ScanMaster-rust-{version}.zip")
    }
}

/// The name under which a release file is signed, for the signing tool.
pub fn release_file_name(path: &Path, version: &str) -> String {
    release_name(path.file_name().and_then(|n| n.to_str()).unwrap_or(""), version)
}

/// A new key: (seed as base64, public key). The seed is the private key.
pub fn generate_key() -> Result<(String, [u8; 32]), String> {
    let rng = ring::rand::SystemRandom::new();
    let mut seed = [0u8; 32];
    ring::rand::SecureRandom::fill(&rng, &mut seed).map_err(|_| "no random numbers".to_string())?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|e| e.to_string())?;
    let mut public = [0u8; 32];
    public.copy_from_slice(pair.public_key().as_ref());
    Ok((base64::engine::general_purpose::STANDARD.encode(seed), public))
}

/// Signs `statement` with the key whose seed is `seed_b64`; returns the base64 signature.
pub fn sign_statement(seed_b64: &str, statement: &[u8]) -> Result<String, String> {
    let seed = base64::engine::general_purpose::STANDARD.decode(seed_b64.trim()).map_err(|e| format!("the key file is not base64: {e}"))?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|e| format!("the key file is not a valid key: {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(pair.sign(statement).as_ref()))
}

/// The public key belonging to a seed.
pub fn public_key_of(seed_b64: &str) -> Result<[u8; 32], String> {
    let seed = base64::engine::general_purpose::STANDARD.decode(seed_b64.trim()).map_err(|e| e.to_string())?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed).map_err(|e| e.to_string())?;
    let mut public = [0u8; 32];
    public.copy_from_slice(pair.public_key().as_ref());
    Ok(public)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_trust_{}_{:?}_{name}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_signed_file_verifies_and_anything_else_does_not() {
        let (seed, public) = generate_key().unwrap();
        assert_eq!(public_key_of(&seed).unwrap(), public);
        let file = temp_file("ScanMasterSetup-9.9.9.exe", b"the setup program");
        let sha = sha256_of_file(&file).unwrap();
        let signature = sign_statement(&seed, &signed_statement("9.9.9", "ScanMasterSetup-9.9.9.exe", &sha)).unwrap();
        assert_eq!(verify_file(&public, &file, "9.9.9", &signature).as_deref(), Ok(sha.as_str()));

        // A different version, a changed file, another key and garbage are all refused.
        assert!(verify_file(&public, &file, "9.9.8", &signature).is_err());
        std::fs::write(&file, b"the setup program, changed").unwrap();
        assert!(verify_file(&public, &file, "9.9.9", &signature).is_err());
        let (_, other_public) = generate_key().unwrap();
        std::fs::write(&file, b"the setup program").unwrap();
        assert!(verify_file(&other_public, &file, "9.9.9", &signature).is_err());
        assert!(verify_file(&public, &file, "9.9.9", "not base64!").is_err());
        assert!(verify_file(&public, &file, "9.9.9", "").is_err());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_signature_for_one_file_is_not_good_for_another_file_name() {
        let (seed, public) = generate_key().unwrap();
        let installer = temp_file("ScanMasterSetup-9.9.9.exe", b"same bytes");
        let zip = temp_file("ScanMaster-rust-9.9.9.zip", b"same bytes");
        let sha = sha256_of_file(&installer).unwrap();
        let for_installer = sign_statement(&seed, &signed_statement("9.9.9", "ScanMasterSetup-9.9.9.exe", &sha)).unwrap();
        assert!(verify_file(&public, &installer, "9.9.9", &for_installer).is_ok());
        assert!(verify_file(&public, &zip, "9.9.9", &for_installer).is_err(), "an installer's signature must not pass for the zip");
        let _ = std::fs::remove_dir_all(installer.parent().unwrap());
        let _ = std::fs::remove_dir_all(zip.parent().unwrap());
    }

    /// Real bug (2.22.12): the updater passes the release TAG (`v9.9.9`) while releases are signed
    /// as `9.9.9`, so every real update was refused as "does not match".
    #[test]
    fn the_release_tag_with_a_v_checks_like_the_bare_version() {
        let (seed, public) = generate_key().unwrap();
        let file = temp_file("ScanMasterSetup-9.9.9.exe", b"setup");
        let sha = sha256_of_file(&file).unwrap();
        let signature = sign_statement(&seed, &signed_statement("9.9.9", "ScanMasterSetup-9.9.9.exe", &sha)).unwrap();
        assert!(verify_file(&public, &file, "v9.9.9", &signature).is_ok());
        assert!(verify_file(&public, &file, "9.9.9", &signature).is_ok());
        assert!(verify_file(&public, &file, "v9.9.8", &signature).is_err());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    #[test]
    fn a_renamed_download_still_checks_against_its_release_name() {
        let (seed, public) = generate_key().unwrap();
        let renamed = temp_file("ScanMaster-Setup-9.9.9.exe", b"setup");
        let sha = sha256_of_file(&renamed).unwrap();
        let signature = sign_statement(&seed, &signed_statement("9.9.9", "ScanMasterSetup-9.9.9.exe", &sha)).unwrap();
        assert!(verify_file(&public, &renamed, "9.9.9", &signature).is_ok());
        let _ = std::fs::remove_dir_all(renamed.parent().unwrap());
    }
}
