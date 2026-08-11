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
//! The C# reference (`ScanMaster.App.Dialogs.SpellCheckDialog.SplitWords`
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
    let bytes = full_text.as_bytes();
    let pos = pos.clamp(0, bytes.len() as i32) as usize;
    let start = bytes[..pos].iter().rposition(|&b| b == b'\r').map(|i| i + 1).unwrap_or(0);
    let end = bytes[pos..].iter().position(|&b| b == b'\r').map(|i| i + pos).unwrap_or(bytes.len());
    if start < end {
        full_text[start..end].trim().to_string()
    } else {
        String::new()
    }
}
