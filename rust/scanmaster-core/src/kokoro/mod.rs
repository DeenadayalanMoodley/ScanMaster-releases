//! Kokoro (neural TTS) - pure, OS-independent halves: the from-scratch
//! port of misaki's English G2P phonemizer (number words, vocab,
//! tokenizer, POS tagger, lexicon, G2P orchestration) plus the NPZ/`.npy`
//! voice-pack parser. Direct port of `ScanMaster.Core/Speech/Kokoro/*.cs`
//! (excluding `KokoroEngine.cs`'s playback/chunking orchestration and
//! `KokoroInference.cs`'s ONNX Session call, both of which are
//! runtime-dependent and live in `scanmaster-app` instead, matching this
//! project's established split - same precedent as `piper`/`piper_espeak`/
//! `piper_inference`).
//!
//! **Real, deliberate scope cut carried forward from the C# original, not
//! newly introduced**: this is a rule-based approximation of spaCy's
//! statistical POS tagger (see `pos_tagger`), not a faithful port - it
//! will misjudge heteronyms (e.g. "read" as present vs. past tense) more
//! often than a real statistical tagger would. GB (British) English and
//! the espeak-ng out-of-vocabulary fallback are both out of scope, same as
//! the C# original.

pub mod g2p;
pub mod lexicon;
pub mod lexicon_data;
pub mod number_words;
pub mod pos_tagger;
pub mod token;
pub mod vocab;
pub mod voice_pack;

pub use g2p::KokoroG2P;
pub use lexicon::KokoroLexicon;
pub use voice_pack::KokoroVoicePack;

use std::path::Path;

/// Loads both the gold and silver lexicons and builds a ready-to-use
/// `KokoroG2P` - the real assembly a caller actually wants, mirroring how
/// `KokoroEngine.cs`'s `EnsureLoaded` wires `KokoroLexiconData.LoadGold`/
/// `LoadSilver` into a `KokoroLexicon`/`KokoroG2P` pair.
pub fn load_g2p(gold_path: &Path, silver_path: &Path) -> Result<KokoroG2P, String> {
    let golds = lexicon_data::load(gold_path)?;
    let silvers = lexicon_data::load(silver_path)?;
    Ok(KokoroG2P::new(KokoroLexicon::new(golds, silvers)))
}
