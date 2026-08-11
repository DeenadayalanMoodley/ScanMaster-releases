//! Logic-level verification of the Spell Check dialog's pure (non-Win32)
//! helpers — `split_words` and `extract_paragraph_text`. Pulled out of
//! `dialogs::spell_check` into `dialogs::spell_check_logic` so they
//! can be tested without instantiating a real `HWND` or pulling in the
//! full Win32 dialog scaffolding.
//!
//! These two functions implement the Word-splitter algorithm that
//! `FindNext` walks character-by-character. If either regresses (drops
//! a word, includes a punctuation run as a word, mishandles a
//! paragraph break, etc.), the Spell Check dialog will silently miss
//! misspellings — the user just sees "Spelling check complete" after
//! one second and has no idea why their typo wasn't flagged.
//!
//! The C# reference (`ScanMaster.App.Dialogs.SpellCheckDialog.SplitWords`
//! + `ExtractParagraphText`) treats:
//! - "don't" as ONE word (apostrophes inside letters stay together)
//! - "I'm here." as `["I'm", "here"]` (words, no trailing `.`)
//! - "state-of-the-art" as ONE word (`-` is non-letter)
//! - "a" (length < 2) as NOT a misspelling target (too noisy)
//! - the paragraph containing `pos` as the `\r`-delimited slice around it
//!
//! Run with: cargo run -p scanmaster-app --example spell_check_dialog_logic_test

#[path = "../src/dialogs/spell_check_logic.rs"]
mod spell_check_logic;

use spell_check_logic::{extract_paragraph_text, split_words};

fn main() {
    // -------------------------------------------------------------------------
    // split_words: the C# regex analogue was `[\p{L}']+`.
    // -------------------------------------------------------------------------

    // Empty string -> no words.
    let words = split_words("");
    assert!(words.is_empty(), "empty string should produce zero words");
    println!("split_words(\"\") -> [] (OK)");

    // Single word, no punctuation.
    let words = split_words("hello");
    assert_eq!(words.len(), 1, "single-word input should yield exactly one word");
    assert_eq!(words[0].0, "hello");
    assert_eq!(words[0].1, 0);
    println!("split_words(\"hello\") -> [(\"hello\", 0)] (OK)");

    // Apostrophe INSIDE a word stays one word ("don't", not "don" + "t").
    let words = split_words("don't");
    assert_eq!(words.len(), 1, "apostrophe inside a word must not split it");
    assert_eq!(words[0].0, "don't");
    assert_eq!(words[0].1, 0);
    println!("split_words(\"don't\") -> [(\"don't\", 0)] (OK)");

    // Trailing punctuation: "hello." -> one word "hello" at offset 0.
    let words = split_words("hello.");
    assert_eq!(words.len(), 1, "trailing punctuation should not become a word");
    assert_eq!(words[0].0, "hello");
    println!("split_words(\"hello.\") -> [(\"hello\", 0)] (OK)");

    // Hyphen: "state-of-the-art" -> FOUR words (hyphen is non-letter,
    // so the splitter treats each sub-word separately). Matches the
    // C# regex `[\p{L}']+` exactly.
    let words = split_words("state-of-the-art");
    assert_eq!(words.len(), 4, "hyphens split a compound word");
    assert_eq!(words[0].0, "state");
    assert_eq!(words[1].0, "of");
    assert_eq!(words[2].0, "the");
    assert_eq!(words[3].0, "art");
    println!("split_words(\"state-of-the-art\") -> four words (OK)");

    // Two words separated by whitespace: offsets must point at the
    // first byte of each word (NOT the start of the next whitespace
    // gap), so ChangeAll auto-replaces hit the right character.
    let words = split_words("foo bar");
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].0, "foo");
    assert_eq!(words[0].1, 0);
    assert_eq!(words[1].0, "bar");
    assert_eq!(words[1].1, 4, "second word must start at the byte after the space");
    println!("split_words(\"foo bar\") -> [(foo, 0), (bar, 4)] (OK)");

    // UTF-8 multi-byte: "café" must report offsets as BYTE offsets
    // (the same units the C# StringBuilder uses), not codepoint offsets.
    // The Rust bridge's get_text_range is also byte-based, so the
    // offsets the splitter produces and the offsets the bridge consumes
    // are in the same units — this is what keeps ChangeAll working
    // for non-ASCII text.
    let words = split_words("café");
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].0, "café");
    assert_eq!(words[0].1, 0);
    let words2 = split_words("a café");
    assert_eq!(words2.len(), 2);
    assert_eq!(words2[1].0, "café");
    assert_eq!(words2[1].1, 2, "second word starts at byte 2 (after 'a ')");
    println!("split_words UTF-8 offsets are byte-based (OK)");

    // Paragraph boundaries: `\r` must separate words, not merge them.
    let words = split_words("foo\rbar");
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].0, "foo");
    assert_eq!(words[1].0, "bar");
    assert_eq!(words[1].1, 4);
    println!("split_words honours \\r as a paragraph break (OK)");

    // -------------------------------------------------------------------------
    // extract_paragraph_text: returns the `\r`-delimited paragraph
    // containing `pos`. This is what populates the "Context" box so
    // screen-reader users can hear the word in its sentence.
    // -------------------------------------------------------------------------

    let doc = "First paragraph here.\rSecond paragraph with a typo.\rThird paragraph.";
    let first_para = extract_paragraph_text(doc, 5);
    assert_eq!(first_para, "First paragraph here.");
    println!("extract_paragraph_text(first-paragraph word) -> first paragraph (OK)");

    let middle = extract_paragraph_text(doc, 30);
    assert_eq!(middle, "Second paragraph with a typo.");
    println!("extract_paragraph_text(middle-paragraph word) -> middle paragraph (OK)");

    let last = extract_paragraph_text(doc, doc.len() as i32 - 5);
    assert_eq!(last, "Third paragraph.");
    println!("extract_paragraph_text(last-paragraph word) -> last paragraph (OK)");

    // Pos at the start of the document must return the first paragraph.
    let at_start = extract_paragraph_text(doc, 0);
    assert_eq!(at_start, "First paragraph here.");
    println!("extract_paragraph_text(pos=0) -> first paragraph (OK)");

    // Pos past the end must clamp to the last paragraph (no panic).
    let past_end = extract_paragraph_text(doc, 99999);
    assert_eq!(past_end, "Third paragraph.");
    println!("extract_paragraph_text(pos=past-end) clamps safely (OK)");

    // Document with no `\r` at all: the whole text is one paragraph.
    let single_para = extract_paragraph_text("hello world", 6);
    assert_eq!(single_para, "hello world");
    println!("extract_paragraph_text(no-\\r doc) -> whole text (OK)");

    println!("\nALL ASSERTIONS PASSED — split_words and extract_paragraph_text");
    println!("are byte-correct, paragraph-aware, and UTF-8-safe.");
}
