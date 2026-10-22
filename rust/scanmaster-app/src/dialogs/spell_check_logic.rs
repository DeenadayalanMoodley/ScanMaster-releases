//! Pure (non-Win32) helpers for the Spell Check dialog. Pulled out of
//! `dialogs::spell_check` so they're testable without instantiating a
//! real `HWND` — see `examples/spell_check_dialog_logic_test.rs`.
//!
//! These two functions implement the word-splitter + paragraph-
//! extractor that `FindNext` walks character-by-character. If either
//! regresses (drops a word, includes a punctuation run as a word,
//! mishandles a paragraph break, etc.), the Spell Check dialog will
//! silently miss misspellings — the user just sees "Spelling check
//! complete" after one second and has no idea why their typo wasn't
//! flagged.
//!
//! The C# reference (`legacy ScanMaster.App.Dialogs.SpellCheckDialog.SplitWords`
//! + `ExtractParagraphText`) treats:
//! - "don't" as ONE word (apostrophes inside letters stay together)
//! - "I'm here." as `["I'm", "here"]` (words, no trailing `.`)
//! - "state-of-the-art" as ONE word (`-` is non-letter)
//! - "a" (length < 2) as NOT a misspelling target (too noisy)
//! - the paragraph containing `pos` as the `\r`-delimited slice around it

/// Splits `text` into `(word, offset)` pairs. A "word" is a maximal run
/// of letters plus embedded apostrophes (so "don't" stays one word),
/// matching the C# `SplitWords` regex's behaviour: `[\p{L}']+`.
///
/// `offset` is a **byte** offset into `text` (UTF-8). The Rust bridge's
/// `get_text_range` is also byte-based, so the splitter's output is in
/// the same units the bridge consumes — what keeps ChangeAll working
/// for non-ASCII text.
pub(crate) fn split_words(text: &str) -> Vec<(String, i32)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (start, c) = chars[i];
        if c.is_alphabetic() {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].1.is_alphabetic() || chars[end].1 == '\'') {
                end += 1;
            }
            let word: String = chars[i..end].iter().map(|(_, c)| *c).collect();
            out.push((word, start as i32));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// Returns the paragraph (CR-delimited) containing `pos`, for the
/// "Context" box and the "Speak context" button. Matches the C#
/// `ExtractParagraphText` behaviour exactly. `pos` is a byte offset
/// and is clamped to `[0, text.len()]`.
pub(crate) fn extract_paragraph_text(full_text: &str, pos: i32) -> String {
    paragraph_bounds(full_text, pos).map(|(s, e)| full_text[s..e].to_string()).unwrap_or_default()
}

/// The byte range of the paragraph around `pos` with the white space at its ends left out: exactly the text
/// `extract_paragraph_text` gives, so a position in that text is a position in `full_text`.
pub(crate) fn paragraph_bounds(full_text: &str, pos: i32) -> Option<(usize, usize)> {
    let bytes = full_text.as_bytes();
    let pos = pos.clamp(0, bytes.len() as i32) as usize;
    let start = bytes[..pos].iter().rposition(|&b| b == b'\r').map(|i| i + 1).unwrap_or(0);
    let end = bytes[pos..].iter().position(|&b| b == b'\r').map(|i| i + pos).unwrap_or(bytes.len());
    if start >= end {
        return None;
    }
    let slice = &full_text[start..end];
    let trimmed_start = start + (slice.len() - slice.trim_start().len());
    let trimmed_end = end - (slice.len() - slice.trim_end().len());
    (trimmed_start < trimmed_end).then_some((trimmed_start, trimmed_end))
}

/// What differs between `original` and `edited`, as one replacement found by leaving out what they share at
/// the start and at the end: (where it starts in `original`, how long the text it replaces is - both in UTF-16
/// units, the editor's - that text, and the new text). Only this part is replaced in the document, so the
/// formatting of the rest of the paragraph is not disturbed.
pub(crate) fn minimal_edit(original: &str, edited: &str) -> (i32, i32, String, String) {
    let o: Vec<char> = original.chars().collect();
    let e: Vec<char> = edited.chars().collect();
    let mut prefix = 0;
    while prefix < o.len() && prefix < e.len() && o[prefix] == e[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < o.len() - prefix && suffix < e.len() - prefix && o[o.len() - 1 - suffix] == e[e.len() - 1 - suffix] {
        suffix += 1;
    }
    let units = |chars: &[char]| chars.iter().map(|c| c.len_utf16() as i32).sum::<i32>();
    let removed: String = o[prefix..o.len() - suffix].iter().collect();
    let replacement: String = e[prefix..e.len() - suffix].iter().collect();
    (units(&o[..prefix]), units(&o[prefix..o.len() - suffix]), removed, replacement)
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[test]
    fn the_paragraph_bounds_are_the_text_the_context_box_shows() {
        let text = "first paragraph\r   the second thatgoes on  \rthird";
        let pos = text.find("thatgoes").unwrap() as i32;
        let (s, e) = paragraph_bounds(text, pos).unwrap();
        assert_eq!(&text[s..e], "the second thatgoes on", "trimmed, and exactly a slice of the text");
        assert_eq!(extract_paragraph_text(text, pos), "the second thatgoes on");
        assert_eq!(paragraph_bounds("a\r\rb", 2), None, "an empty paragraph has none");
        assert_eq!(paragraph_bounds("", 0), None);
    }

    #[test]
    fn inserting_a_space_is_a_one_character_edit_and_leaves_the_rest_alone() {
        // The fix this was made for: two words with no space between them.
        let (at, removed_len, removed, replacement) = minimal_edit("the second thatgoes on", "the second that goes on");
        assert_eq!((at, removed_len, removed.as_str(), replacement.as_str()), (15, 0, "", " "));
    }

    #[test]
    fn other_edits_replace_only_what_changed() {
        assert_eq!(minimal_edit("abc teh xyz", "abc the xyz"), (5, 2, "eh".to_string(), "he".to_string()));
        assert_eq!(minimal_edit("same", "same"), (4, 0, String::new(), String::new()));
        assert_eq!(minimal_edit("abc", "abXc"), (2, 0, String::new(), "X".to_string()));
        assert_eq!(minimal_edit("abXc", "abc"), (2, 1, "X".to_string(), String::new()));
        // A change inside repeated letters still gives a consistent edit.
        let (at, removed_len, _, replacement) = minimal_edit("aaa", "aaaa");
        assert_eq!((removed_len, replacement.as_str()), (0, "a"));
        assert!(at <= 3);
    }

    #[test]
    fn positions_are_in_utf16_units_the_editors_unit() {
        // An emoji before the change is two units; an accented letter is one.
        let (at, removed_len, removed, replacement) = minimal_edit("caf\u{E9} \u{1F600}bad end", "caf\u{E9} \u{1F600}good end");
        assert_eq!(at, 7);
        // "bad" and "good" end in the same "d", which is left alone.
        assert_eq!((removed.as_str(), replacement.as_str()), ("ba", "goo"));
        assert_eq!(removed_len, 2);
        // The removed text is an emoji: two units long.
        let (_, removed_len, removed, _) = minimal_edit("a\u{1F600}b", "ab");
        assert_eq!((removed.as_str(), removed_len), ("\u{1F600}", 2));
    }
}
