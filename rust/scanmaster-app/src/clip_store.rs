//! Clip Store - reusable text snippets (boilerplate, frequently-used
//! phrases), DPAPI-encrypted on disk - direct port of
//! `legacy/ScanMaster.Core/Clips/ClipStore.cs`. Real DPAPI (`CryptProtectData`/
//! `CryptUnprotectData`) + real file I/O, so this lives in
//! `scanmaster-app` alongside `preferences_db.rs`, which already
//! established this exact DPAPI-blob-with-a-prefix-tag pattern for its own
//! encrypted settings values (duplicated here rather than shared, same
//! precedent as `base64_encode`/`civil_from_days` being duplicated across
//! `preferences_db.rs`/`logging.rs` this session).
//!
//! Now wired to the Clips dialog (`dialogs::clips`).

use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData};

const ENCRYPTED_PREFIX: &str = "enc:v1:";
const CLIPS_ENTROPY: &[u8] = b"ScanMaster.ClipStore.File.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub id: String,
    pub name: String,
    pub content: String,
    pub category: String,
    pub created: String,
}

impl Default for Clip {
    fn default() -> Self {
        Self { id: new_id(), name: "New Clip".to_string(), content: String::new(), category: "General".to_string(), created: now_iso8601() }
    }
}

pub struct ClipStore {
    clips: Vec<Clip>,
    file_path: PathBuf,
    /// Why the last change could not be written to disk.
    save_error: Option<String>,
}

impl ClipStore {
    pub fn new(data_dir: &Path) -> Self {
        let file_path = data_dir.join("clips.json");
        let mut store = Self { clips: Vec::new(), file_path, save_error: None };
        store.load();
        store
    }

    pub fn all(&self) -> &[Clip] {
        &self.clips
    }

    pub fn categories(&self) -> Vec<String> {
        let mut cats: Vec<String> = self.clips.iter().map(|c| c.category.clone()).collect();
        cats.sort();
        cats.dedup();
        cats
    }

    pub fn add(&mut self, clip: Clip) {
        self.clips.push(clip);
        self.save();
    }

    pub fn remove(&mut self, id: &str) {
        self.clips.retain(|c| c.id != id);
        self.save();
    }

    pub fn update(&mut self, updated: Clip) {
        if let Some(existing) = self.clips.iter_mut().find(|c| c.id == updated.id) {
            *existing = updated;
            self.save();
        }
    }

    pub fn find_by_id(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn search(&self, query: &str) -> Vec<&Clip> {
        let q = query.to_lowercase();
        self.clips.iter().filter(|c| c.name.to_lowercase().contains(&q) || c.content.to_lowercase().contains(&q)).collect()
    }

    pub fn by_category(&self, category: &str) -> Vec<&Clip> {
        self.clips.iter().filter(|c| c.category.eq_ignore_ascii_case(category)).collect()
    }

    fn load(&mut self) {
        self.clips.clear();
        let Ok(stored) = std::fs::read_to_string(&self.file_path) else { return };

        let (json, migrated) = if let Some(plain) = try_decrypt(&stored) {
            (plain, false)
        } else if stored.starts_with(ENCRYPTED_PREFIX) {
            // Real, encrypted-but-undecryptable content (corrupt, or
            // encrypted under a different user's DPAPI key) - matching the
            // C# original's "return" (start empty, don't fall through to
            // treating ciphertext as plaintext JSON).
            return;
        } else {
            (stored, true)
        };

        let Ok(list) = serde_json::from_str::<Vec<Clip>>(&json) else { return };
        self.clips = list;
        if migrated {
            self.save();
        }
    }

    fn save(&mut self) {
        self.save_error = self.write().err();
    }

    fn write(&self) -> Result<(), String> {
        if let Some(dir) = self.file_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&self.clips).map_err(|e| e.to_string())?;
        let encrypted = encrypt(&json)?;
        crate::safe_write::write_atomically(&self.file_path, encrypted.as_bytes()).map_err(|e| e.to_string())
    }

    /// Why the last change could not be saved, once.
    pub fn take_save_error(&mut self) -> Option<String> {
        self.save_error.take()
    }
}

fn new_id() -> String {
    let mut bytes = [0u8; 4];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_iso8601() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let days = secs / 86400;
    let secs_of_day = secs % 86400;
    let (h, m, s) = (secs_of_day / 3600, (secs_of_day % 3600) / 60, secs_of_day % 60);
    let (y, mo, d) = civil_from_days(days as i64);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{millis:03}Z")
}

/// Howard Hinnant's `civil_from_days` algorithm - see `preferences_db.rs`'s
/// own copy for the same derivation notes.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn encrypt(plaintext: &str) -> Result<String, String> {
    let plain_bytes = plaintext.as_bytes().to_vec();
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB { cbData: plain_bytes.len() as u32, pbData: plain_bytes.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: CLIPS_ENTROPY.len() as u32, pbData: CLIPS_ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&data_in, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).map_err(|e| format!("DPAPI encrypt failed: {e}"))?;
        let cipher = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Ok(format!("{ENCRYPTED_PREFIX}{}", base64_encode(&cipher)))
    }
}

fn try_decrypt(stored: &str) -> Option<String> {
    let payload = stored.strip_prefix(ENCRYPTED_PREFIX)?;
    let cipher = base64_decode(payload)?;
    unsafe {
        let cipher_blob = CRYPT_INTEGER_BLOB { cbData: cipher.len() as u32, pbData: cipher.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: CLIPS_ENTROPY.len() as u32, pbData: CLIPS_ENTROPY.as_ptr() as *mut u8 };
        let mut plain_out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&cipher_blob, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut plain_out).ok()?;
        let plain = std::slice::from_raw_parts(plain_out.pbData, plain_out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(plain_out.pbData as *mut _)));
        String::from_utf8(plain).ok()
    }
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { B64_ALPHABET[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_ALPHABET[(b2 & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u8> { B64_ALPHABET.iter().position(|&x| x == c).map(|p| p as u8) };
    let clean: Vec<u8> = s.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut buf = [0u8; 4];
        for (i, &c) in chunk.iter().enumerate() {
            buf[i] = val(c)?;
        }
        out.push((buf[0] << 2) | (buf[1] >> 4));
        if chunk.len() > 2 {
            out.push((buf[1] << 4) | (buf[2] >> 2));
        }
        if chunk.len() > 3 {
            out.push((buf[2] << 6) | buf[3]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_clip_store_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn base64_round_trips_arbitrary_bytes() {
        for data in [vec![], vec![1u8], vec![1, 2], vec![1, 2, 3], vec![1, 2, 3, 4], (0..=255u8).collect::<Vec<_>>()] {
            let encoded = base64_encode(&data);
            assert_eq!(base64_decode(&encoded).unwrap(), data);
        }
    }

    #[test]
    fn dpapi_encrypt_then_decrypt_round_trips_and_the_plaintext_is_absent_from_the_ciphertext() {
        let plaintext = "a secret clip about ScanMaster internals";
        let encrypted = encrypt(plaintext).unwrap();
        assert!(encrypted.starts_with(ENCRYPTED_PREFIX));
        assert!(!encrypted.contains(plaintext));
        assert_eq!(try_decrypt(&encrypted).unwrap(), plaintext);
    }

    #[test]
    fn new_store_with_no_file_starts_empty() {
        let dir = unique_temp_dir("empty");
        let store = ClipStore::new(&dir);
        assert!(store.all().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_persists_encrypted_and_survives_a_real_reopen() {
        let dir = unique_temp_dir("persist");
        {
            let mut store = ClipStore::new(&dir);
            store.add(Clip { id: "abc12345".to_string(), name: "Signature".to_string(), content: "Best regards,\nScanMaster".to_string(), category: "Email".to_string(), created: "2026-01-01T00:00:00.000Z".to_string() });
        }

        // Confirm the plaintext content genuinely never hits disk.
        let raw = std::fs::read_to_string(dir.join("clips.json")).unwrap();
        assert!(raw.starts_with(ENCRYPTED_PREFIX));
        assert!(!raw.contains("Best regards"));

        let reopened = ClipStore::new(&dir);
        assert_eq!(reopened.all().len(), 1);
        assert_eq!(reopened.find_by_id("abc12345").unwrap().content, "Best regards,\nScanMaster");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_and_update_and_search_and_by_category_all_work_on_a_real_store() {
        let dir = unique_temp_dir("crud");
        let mut store = ClipStore::new(&dir);
        store.add(Clip { id: "one".to_string(), name: "Greeting".to_string(), content: "Hello there".to_string(), category: "General".to_string(), created: now_iso8601() });
        store.add(Clip { id: "two".to_string(), name: "Farewell".to_string(), content: "Goodbye now".to_string(), category: "Email".to_string(), created: now_iso8601() });

        assert_eq!(store.search("hello").len(), 1);
        assert_eq!(store.by_category("email").len(), 1);
        assert_eq!(store.categories(), vec!["Email".to_string(), "General".to_string()]);

        store.update(Clip { id: "one".to_string(), name: "Greeting".to_string(), content: "Hi there".to_string(), category: "General".to_string(), created: now_iso8601() });
        assert_eq!(store.find_by_id("one").unwrap().content, "Hi there");

        store.remove("two");
        assert_eq!(store.all().len(), 1);

        // Reopen to confirm all mutations were really persisted, not just in-memory.
        let reopened = ClipStore::new(&dir);
        assert_eq!(reopened.all().len(), 1);
        assert_eq!(reopened.find_by_id("one").unwrap().content, "Hi there");
        assert!(reopened.find_by_id("two").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plaintext_json_file_from_before_encryption_migrates_to_encrypted_on_next_save() {
        let dir = unique_temp_dir("migrate");
        let clip = Clip { id: "legacy1".to_string(), name: "Old".to_string(), content: "predates encryption".to_string(), category: "General".to_string(), created: now_iso8601() };
        std::fs::write(dir.join("clips.json"), serde_json::to_string(&vec![clip]).unwrap()).unwrap();

        let store = ClipStore::new(&dir);
        assert_eq!(store.all().len(), 1);
        assert_eq!(store.find_by_id("legacy1").unwrap().content, "predates encryption");

        // Loading a plaintext file should have migrated it to encrypted on disk.
        let raw = std::fs::read_to_string(dir.join("clips.json")).unwrap();
        assert!(raw.starts_with(ENCRYPTED_PREFIX));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_id_produces_8_lowercase_hex_chars() {
        let id = new_id();
        assert_eq!(id.len(), 8);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }
}
