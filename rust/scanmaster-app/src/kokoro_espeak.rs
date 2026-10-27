//! espeak-ng for Kokoro: the library the Piper add-on installs, used to
//! phonemise Kokoro's non-English voices and the English words its
//! dictionary lacks.

use scanmaster_core::kokoro::espeak_map::Espeak;
use std::path::PathBuf;

pub struct KokoroEspeak {
    dll: PathBuf,
    data: PathBuf,
}

impl KokoroEspeak {
    /// espeak-ng from the Piper add-on folder, or `None` when it is not installed.
    pub fn in_dir(piper_dir: &std::path::Path) -> Option<Self> {
        let dll = piper_dir.join("libespeak-ng.dll");
        let data = piper_dir.join("espeak-ng-data");
        (dll.exists() && data.is_dir()).then_some(Self { dll, data })
    }
}

impl Espeak for KokoroEspeak {
    fn phonemes(&self, voice: &str, text: &str) -> Result<String, String> {
        crate::piper_espeak::ipa_with_ties(&self.dll, &self.data, voice, text)
    }
}
