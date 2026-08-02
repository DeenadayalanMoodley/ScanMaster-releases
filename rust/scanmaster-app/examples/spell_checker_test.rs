//! Real verification of `spell_checker` against the actual Hunspell
//! dictionary files checked into `tools/dictionaries/en-US` - not a
//! synthetic fixture.
//!
//! Run with: cargo run -p scanmaster-app --example spell_checker_test

#[path = "../src/spell_checker.rs"]
mod spell_checker;

use spell_checker::SpellChecker;

fn main() {
    let dict_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tools").join("dictionaries");
    println!("Using real dictionary root: {}", dict_dir.display());

    let checker = SpellChecker::new("en-US", &dict_dir);
    assert!(checker.available(), "expected the real, checked-in en-US Hunspell dictionary to load");
    println!("available() = true (real en-US.aff/.dic loaded)");

    assert!(checker.check("hello"), "'hello' should be spelled correctly");
    assert!(checker.check("dictionary"), "'dictionary' should be spelled correctly");
    println!("real correctly-spelled words pass check()");

    assert!(!checker.check("helllo"), "'helllo' should be flagged as misspelled");
    assert!(!checker.check("recieve"), "'recieve' should be flagged as misspelled");
    println!("real misspellings correctly fail check()");

    let suggestions = checker.suggest("helllo");
    println!("suggest(\"helllo\") = {suggestions:?}");
    assert!(!suggestions.is_empty(), "expected real suggestions for a real misspelling");
    assert!(suggestions.iter().any(|s| s.eq_ignore_ascii_case("hello")), "expected 'hello' among real suggestions for 'helllo', got {suggestions:?}");

    let mut checker = checker;
    assert!(!checker.check("scanmastertest12345"));
    checker.add_word("scanmastertest12345");
    assert!(checker.check("scanmastertest12345"), "a word added this session should check as correct");
    println!("add_word() session dictionary works");

    // Regional fallback: requesting the bare "en" tag should resolve to
    // whichever regional variant is actually installed (en-US here),
    // matching CandidateNames' real fallback behavior.
    let base_checker = SpellChecker::new("en", &dict_dir);
    assert!(base_checker.available(), "bare 'en' should fall back to an installed regional variant");
    assert!(base_checker.check("hello"));
    println!("bare 'en' tag correctly falls back to an installed regional dictionary");

    let missing = SpellChecker::new("xx-ZZ", &dict_dir);
    assert!(!missing.available());
    assert!(missing.check("literally anything"), "an unavailable dictionary should treat everything as correct");
    println!("missing-language dictionary degrades gracefully");

    println!("\nAll real spell_checker checks passed against the actual Hunspell dictionaries.");
}
