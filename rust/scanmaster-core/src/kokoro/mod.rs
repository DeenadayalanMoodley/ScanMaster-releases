//! Kokoro (neural TTS) - pure, OS-independent halves: the from-scratch
//! port of misaki's English G2P phonemizer (number words, vocab,
//! tokenizer, POS tagger, lexicon, G2P orchestration) plus the NPZ/`.npy`
//! voice-pack parser. Direct port of `legacy/ScanMaster.Core/Speech/Kokoro/*.cs`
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

pub mod bantu;
pub mod chinese;
pub mod espeak_map;
pub mod g2p;
pub mod japanese;
pub mod japanese_table;
pub mod language;
pub mod normalize;
pub mod phonemizer;
pub mod lexicon;
pub mod lexicon_data;
pub mod number_words;
pub mod pos_tagger;
pub mod token;
pub mod vocab;
pub mod voice_pack;

pub use g2p::KokoroG2P;
pub use phonemizer::KokoroPhonemizer;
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

/// Real bug fixed here (user-reported: Kokoro voices "speak a foreign
/// language" - not an accent difference, genuinely unintelligible):
/// `load_g2p` (and the G2P module as a whole) was fully built and unit-
/// tested (`examples/kokoro_g2p_test.rs`, real IPA output verified
/// against real prose) but never actually CALLED from the shipping app -
/// `scanmaster-app::speech_manager`'s Kokoro synthesis path fed raw
/// English TEXT directly into `KokoroInference::synthesize`, whose first
/// parameter is documented as already-phonemized IPA. Raw English letters
/// run through a phoneme-symbol tokenizer produce essentially arbitrary,
/// mismatched token IDs - the model still produces SOME audio (it never
/// errors), just not real English speech, matching the report exactly.
///
/// The two lexicon files this needs (`us_gold.json`/`us_silver.json`,
/// misaki's real pronunciation dictionaries, Apache-2.0, ~7.7 MB
/// combined) are bundled directly into this binary via `include_str!`
/// rather than following the on-demand-download pattern the much larger
/// Kokoro ONNX model/voice pack use (`scanmaster_core::addon_catalog::
/// build_kokoro`) - they're small, universally required by ANY Kokoro
/// usage (not a per-voice or per-model choice), and the C# original
/// bundles them the same way (`legacy/ScanMaster.Core/Speech/Kokoro/data/`,
/// staged to `data/kokoro/` in its own build output) rather than
/// downloading them. Embedding here guarantees phonemization can never
/// fail with "lexicon file not found" regardless of what a user has or
/// hasn't downloaded via Plugin Manager.
pub fn load_bundled_g2p() -> Result<KokoroG2P, String> {
    load_bundled_g2p_for(false)
}

/// The bundled dictionaries for American (`false`) or British English (`true`).
pub fn load_bundled_g2p_for(british: bool) -> Result<KokoroG2P, String> {
    if british {
        let golds = lexicon_data::parse(include_str!("../../data/kokoro/gb_gold.json"))?;
        let silvers = lexicon_data::parse(include_str!("../../data/kokoro/gb_silver.json"))?;
        return Ok(KokoroG2P::new(KokoroLexicon::new_british(golds, silvers)));
    }
    let golds = lexicon_data::parse(include_str!("../../data/kokoro/us_gold.json"))?;
    let silvers = lexicon_data::parse(include_str!("../../data/kokoro/us_silver.json"))?;
    Ok(KokoroG2P::new(KokoroLexicon::new(golds, silvers)))
}
