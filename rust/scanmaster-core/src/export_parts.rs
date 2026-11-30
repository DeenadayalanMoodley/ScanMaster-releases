//! The finished pieces of an audio export, kept until the whole export has
//! worked, so that one stopped by a crash, an error or Cancel carries on
//! where it stopped instead of starting again.
//!
//! A piece is known by what it was made from (its text and every setting that
//! changes how it sounds), not by where it came in a document: exporting
//! again with the same voice settings finds it, and a changed paragraph or
//! setting makes it afresh.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

/// What a kept piece holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartInfo {
    pub sample_rate: u32,
    pub duration_secs: f64,
}

/// The name for a piece made from `inputs`, in order.
pub fn key(inputs: &[&str]) -> String {
    let mut hash = Sha256::new();
    for input in inputs {
        // The length first, so that ("ab", "c") and ("a", "bc") differ.
        hash.update((input.len() as u64).to_le_bytes());
        hash.update(input.as_bytes());
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What the WAV file at `path` holds, if it is whole: a piece cut short (a
/// power cut, a full disk) is not.
pub fn wav_info(path: &Path) -> Option<PartInfo> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let mut header = [0u8; 44];
    file.read_exact(&mut header).ok()?;
    let number = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" || &header[36..40] != b"data" {
        return None;
    }
    let (sample_rate, bytes_per_second, data) = (number(24), number(28), number(40));
    if sample_rate == 0 || bytes_per_second == 0 || u64::from(data) + 44 != length {
        return None;
    }
    Some(PartInfo { sample_rate, duration_secs: f64::from(data) / f64::from(bytes_per_second) })
}

/// A second name for the same file where the disk can (no room taken, and it
/// appears all at once), else a copy that appears all at once.
fn link_or_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let partial = to.with_extension(format!("{}-{}.partial", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let copied = std::fs::copy(from, &partial).and_then(|_| std::fs::rename(&partial, to));
    if copied.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    copied
}

pub struct PartStore {
    dir: PathBuf,
}

impl PartStore {
    pub fn new(dir: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.wav"))
    }

    /// Whether a whole piece is kept under `key`.
    pub fn has(&self, key: &str) -> bool {
        wav_info(&self.path(key)).is_some()
    }

    /// Puts the piece kept under `key` at `to`, if there is a whole one.
    pub fn fetch(&self, key: &str, to: &Path) -> Option<PartInfo> {
        let kept = self.path(key);
        let info = wav_info(&kept)?;
        let _ = std::fs::remove_file(to);
        link_or_copy(&kept, to).ok()?;
        // Used again: not old.
        if let Ok(file) = std::fs::File::options().write(true).open(&kept) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(info)
    }

    /// Keeps the finished WAV file at `from` under `key`. `from` stays; it must
    /// not be written to afterwards (remove it first).
    pub fn keep(&self, key: &str, from: &Path) -> std::io::Result<()> {
        let kept = self.path(key);
        if wav_info(&kept).is_some() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&kept);
        match link_or_copy(from, &kept) {
            // Another worker kept the same words first.
            Err(_) if wav_info(&kept).is_some() => Ok(()),
            other => other,
        }
    }

    /// Removes the pieces of an export that has worked.
    pub fn forget<'a>(&self, keys: impl IntoIterator<Item = &'a String>) {
        for key in keys {
            let _ = std::fs::remove_file(self.path(key));
        }
    }

    /// Removes pieces nobody has come back for in `age`.
    pub fn prune(&self, age: Duration) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|since| since > age);
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sm_parts_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn keys_depend_on_every_input_and_where_one_ends() {
        assert_eq!(key(&["a", "b"]), key(&["a", "b"]));
        assert_ne!(key(&["ab", "c"]), key(&["a", "bc"]));
        assert_ne!(key(&["a"]), key(&["a", ""]));
        assert_eq!(key(&[]).len(), 64);
    }

    #[test]
    fn a_kept_piece_comes_back_after_its_file_is_gone() {
        let dir = folder("keep");
        let store = PartStore::new(dir.join("store")).unwrap();
        let wav = crate::audio_export::write_wav_channels(&[0.5; 48000], 24000, 2);
        let made = dir.join("made.wav");
        std::fs::write(&made, &wav).unwrap();
        store.keep("one", &made).unwrap();
        std::fs::remove_file(&made).unwrap();
        let back = dir.join("back.wav");
        assert_eq!(store.fetch("one", &back), Some(PartInfo { sample_rate: 24000, duration_secs: 1.0 }));
        assert_eq!(std::fs::read(&back).unwrap(), wav);
        // Removing what was fetched leaves the kept piece.
        std::fs::remove_file(&back).unwrap();
        assert!(store.has("one"));
        store.prune(Duration::from_secs(3600));
        assert!(store.has("one"));
        store.forget(&["one".to_string()]);
        assert_eq!(store.fetch("one", &back), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_piece_cut_short_is_not_used() {
        let dir = folder("short");
        let store = PartStore::new(dir.join("store")).unwrap();
        let wav = crate::audio_export::write_wav_channels(&[0.5; 100], 24000, 1);
        std::fs::write(dir.join("store").join("cut.wav"), &wav[..wav.len() - 10]).unwrap();
        std::fs::write(dir.join("store").join("zeros.wav"), vec![0u8; 500]).unwrap();
        for name in ["cut", "zeros", "missing"] {
            assert!(!store.has(name), "{name}");
        }
        // A whole one takes its place.
        let made = dir.join("made.wav");
        std::fs::write(&made, &wav).unwrap();
        store.keep("cut", &made).unwrap();
        assert!(store.has("cut"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
