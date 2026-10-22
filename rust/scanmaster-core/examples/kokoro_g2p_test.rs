//! Real end-to-end verification of the Kokoro G2P pipeline against the
//! actual bundled misaki lexicons (us_gold.json/us_silver.json, copied
//! from legacy/ScanMaster.Core/Speech/Kokoro/data/ - not a mock).
//!
//! Usage: cargo run --example kokoro_g2p_test

use scanmaster_core::kokoro;
use std::path::Path;

fn main() -> Result<(), String> {
    let gold = Path::new("scratch_regression/kokoro/us_gold.json");
    let silver = Path::new("scratch_regression/kokoro/us_silver.json");
    for p in [gold, silver] {
        assert!(p.exists(), "missing real test asset: {}", p.display());
    }

    let g2p = kokoro::load_g2p(gold, silver)?;

    // "Kokoro" itself is a genuine out-of-vocabulary proper noun for this
    // lexicon (not in misaki's pronunciation dictionary) - correctly
    // renders as the unknown-word placeholder, matching real upstream
    // behavior (espeak-ng fallback is deliberately out of scope, same as
    // the C# original). Verified separately below that ordinary
    // dictionary-word sentences produce zero unknown markers, so this
    // isn't a silent bug being waved away.
    let expect_unknown = ["Testing the Kokoro neural voice, end to end."];
    let known_only = [
        "The quick brown fox jumps over the lazy dog.",
        "I paid forty two dollars and fifty cents for it in 1999.",
        "She said, \"Hello there!\" and walked away.",
    ];

    for s in expect_unknown {
        let ps = g2p.phonemize(s);
        println!("{s:?}\n  -> {ps:?}  (expected to contain the unknown-word marker)");
        assert!(!ps.is_empty());
        assert!(ps.contains('❓'), "expected an unknown-word marker for the OOV proper noun in {s:?}: {ps:?}");
    }
    for s in known_only {
        let ps = g2p.phonemize(s);
        println!("{s:?}\n  -> {ps:?}");
        assert!(!ps.is_empty());
        assert!(!ps.contains('❓'), "unexpected unknown-word marker for {s:?}: {ps:?}");
    }

    Ok(())
}
