//! Real verification of `wordnet` against the actual, full WordNet 3.x
//! database checked into `tools/wordnet/dict` - not a mock, and not just
//! the small synthetic fixture the unit tests use.
//!
//! Run with: cargo run -p scanmaster-core --example wordnet_test

use scanmaster_core::wordnet::{Pos, WordNetLookup};

fn main() {
    let dict_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("tools").join("wordnet").join("dict");
    println!("Using real WordNet dict dir: {}", dict_dir.display());

    let lookup = WordNetLookup::new(&dict_dir);
    assert!(lookup.available(), "expected the real, checked-in WordNet database to be available");
    println!("available() = true (real index.noun found)");

    let entry = lookup.lookup("car").expect("real lookup of 'car' should succeed against the real database");
    println!("\n'car': {} sense(s)", entry.senses.len());
    assert!(!entry.senses.is_empty());
    let noun_sense = entry.senses.iter().find(|s| s.pos == Pos::Noun).expect("car should have at least one noun sense");
    println!("  first noun sense: {}", noun_sense.definition);
    assert!(!noun_sense.definition.is_empty());
    assert!(noun_sense.hyponyms.iter().any(|h| h == "sedan" || h == "cab" || h == "compact" || h == "convertible" || h == "coupe"), "expected a real, well-known car hyponym, got {:?}", noun_sense.hyponyms);
    println!("  hyponyms include a real one: {:?}", &noun_sense.hyponyms[..noun_sense.hyponyms.len().min(5)]);

    let good = lookup.lookup("good").expect("'good' should resolve");
    println!("\n'good': {} sense(s) across parts of speech", good.senses.len());
    assert!(good.senses.iter().any(|s| s.pos == Pos::Adjective));
    let adj_sense = good.senses.iter().find(|s| s.pos == Pos::Adjective).unwrap();
    println!("  adjective antonyms: {:?}", adj_sense.antonyms);
    assert!(adj_sense.antonyms.iter().any(|a| a == "bad" || a == "badness" || a == "evil" || a == "evilness"), "expected a real antonym of 'good', got {:?}", adj_sense.antonyms);

    let run = lookup.lookup("run").expect("'run' should resolve");
    assert!(run.senses.iter().any(|s| s.pos == Pos::Verb), "'run' should have at least one verb sense");
    println!("\n'run': {} sense(s), confirmed has a verb sense", run.senses.len());

    assert!(lookup.lookup("zzznotarealenglishword").is_none(), "a nonsense word must not resolve");
    println!("\nunknown word correctly returns None");

    println!("\nAll real WordNet checks passed against the actual database.");
}
