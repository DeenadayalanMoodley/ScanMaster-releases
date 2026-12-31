//! Finding who says what in a document with an AI model, so each speaker can be given a Speaker style
//! (Tools > Detect Speakers). The document goes to the model a passage at a time; the model names the
//! speaker of each piece of dialogue and gives the words, and each piece is then found in the text to
//! get its position. Nothing here touches the editor: the dialog applies the result.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// A piece of dialogue: where it is in the document (UTF-16 positions, like the editor's) and who says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpokenLine {
    pub start: i32,
    pub end: i32,
    pub speaker: String,
}

/// A speaker found, with how many lines they have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpeakerInfo {
    pub name: String,
    pub lines: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Detection {
    pub lines: Vec<SpokenLine>,
    /// The speakers, the one with most lines first.
    pub speakers: Vec<SpeakerInfo>,
    /// Pieces of dialogue the model reported that could not be found in the text.
    pub not_found: usize,
    /// Passages the model failed on (the rest still count).
    pub failed_parts: usize,
    /// Stopped by the user before the end of the text.
    pub stopped: bool,
    /// Each character's likely accent, where the text gave evidence (by the character's name).
    pub accents: HashMap<String, Accent>,
    /// Why the accent question could not be answered, if it could not.
    pub accent_error: Option<String>,
}

/// The name used for dialogue whose speaker the model could not work out.
pub(crate) const UNKNOWN: &str = "Unknown speaker";

/// The instructions given to the model. Changeable in Preferences (`prefs.ai_speakers_prompt`).
pub(crate) const DEFAULT_PROMPT: &str = "You mark who is speaking in a story or script so that it can be read aloud with a different voice for each character. You are given one passage.\n\
Find every piece of dialogue: words a character says aloud, whether in quotation marks or in a script format such as NAME: words. Leave out narration, descriptions, dialogue tags such as 'he said' or 'she asked', and unspoken thoughts.\n\
For each piece give the speaker's name and the exact words spoken, copied character for character from the passage, without the quotation marks and without the speaker's label. A speech interrupted by a dialogue tag is given as separate pieces, one for each part: never join words that the narration separates, and never give the same words twice.\n\
Use each character's full name as the story gives it, and always the same name for the same character. The characters already met are listed with the passage: use those names for them and add a name only for a new character. Work out who is speaking from the context: who is addressed, who answers, alternating lines, pronouns. If it really cannot be told, use the speaker name Unknown speaker.\n\
Answer with JSON only, in the order the dialogue occurs: {\"lines\":[{\"speaker\":\"Name\",\"text\":\"exact words\"}]}. If the passage has no dialogue, answer {\"lines\":[]}.";

/// The instructions for a passage whose quotations have been found and numbered ([#1] before each opening
/// quotation mark): the model only says who speaks each number, so a small model cannot garble the words and
/// every quotation gets an answer.
pub(crate) const INDEXED_PROMPT: &str = "You mark who is speaking in a story so that it can be read aloud with a different voice for each character. You are given one passage in which every quotation is numbered: a marker such as [#3] stands just before the opening quotation mark of quotation 3.\n\
For every numbered quotation, say who speaks it. Work out the speaker from the context, in this order: a dialogue tag next to the quotation ('said Anna', 'Anna asked'); who is addressed in it or in the quotation before it; a character who has just acted or been mentioned in the same paragraph; then alternating lines between two characters in a conversation, and pronouns. A new paragraph starting with a quotation usually changes speaker. Within one paragraph, a quotation that follows a short tag such as 'Dave asked quickly.' continues the same speaker's speech: give both parts to that speaker, and never leave a quotation out. Use each character's full name as the story gives it, and always the same name for the same character. The characters already met are listed with the passage: use those names for them and add a name only for a new character. If it really cannot be told, use Unknown speaker. If a quotation is not someone speaking aloud (a title, a sign, a word in quotation marks, a thought), use Narrator.\n\
Answer with JSON only, covering every number: {\"speakers\":[{\"n\":1,\"speaker\":\"Name\"},{\"n\":2,\"speaker\":\"Name\"}]}.";

/// About how much of the document goes to the model at a time. Small enough for a modest model to follow.
pub(crate) const PASSAGE_BYTES: usize = 4000;

/// `text` in passages of about `max` bytes, cut at the end of a paragraph (never in the middle of one
/// unless a single paragraph is longer than `max`), as (byte offset, passage).
pub(crate) fn passages(text: &str, max: usize) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end < text.len() {
            // Prefer the end of a paragraph, then the end of a sentence, within the passage.
            let window = &text[start..end];
            let cut = window.rfind(['\n', '\r']).filter(|&i| i > 0).map(|i| i + 1).or_else(|| {
                window.rfind(['.', '!', '?']).filter(|&i| i > 0).map(|i| i + 1)
            });
            if let Some(cut) = cut {
                end = start + cut;
            }
        }
        if end == start {
            end = (start + 1..=text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(text.len());
        }
        out.push((start, &text[start..end]));
        start = end;
    }
    out
}

/// Whether a failure is worth trying again: a busy or overloaded service, a gateway error (Cloudflare's 520-524
/// among them) or a lost connection. A model that does not fit in memory, a wrong key or a missing model is not.
pub(crate) fn is_passing_fault(error: &str) -> bool {
    let e = error.to_lowercase();
    if e.contains("failed to allocate") || e.contains("out of memory") || e.contains("not found") || e.contains("unauthorized") || e.contains("invalid api key") {
        return false;
    }
    ["http 429", "http 500", "http 502", "http 503", "http 504", "http 520", "http 521", "http 522", "http 523", "http 524", "timed out", "timeout", "connection", "overloaded", "rate limit"]
        .iter()
        .any(|m| e.contains(m))
}

/// Runs `call`, and again after 2, 6 and 15 seconds while it fails with a passing fault (stopping at once if
/// the user cancels).
fn complete_with_retries<T>(mut call: impl FnMut() -> Result<T, String>, cancel: &AtomicBool) -> Result<T, String> {
    let mut result = call();
    for pause in [2u64, 6, 15] {
        match &result {
            Err(e) if is_passing_fault(e) && !cancel.load(Ordering::SeqCst) => {
                for _ in 0..pause * 5 {
                    if cancel.load(Ordering::SeqCst) {
                        return result;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                result = call();
            }
            _ => break,
        }
    }
    result
}

/// The service's error with what to do about it, for the failures people meet.
fn explain_failure(error: String) -> String {
    let e = error.to_lowercase();
    if e.contains("failed to allocate") || e.contains("out of memory") {
        format!("{error}

The model needs more memory than this computer has free. Choose a smaller model for Speakers in Preferences > AI, or use a cloud model.")
    } else if is_passing_fault(&error) {
        format!("{error}

The service kept failing after several tries, which is usually a fault on its side. Try again in a few minutes, or choose another provider or model for Speakers in Preferences > AI.")
    } else {
        error
    }
}

/// About the last 600 bytes of `text` before `offset`, from a word start, for the model to read as context.
fn before_context(text: &str, offset: usize) -> Option<&str> {
    if offset == 0 {
        return None;
    }
    let mut from = offset.saturating_sub(600);
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let tail = &text[from..offset];
    let tail = if from > 0 { tail.find(char::is_whitespace).map_or(tail, |i| &tail[i..]) } else { tail };
    let tail = tail.trim();
    (!tail.is_empty()).then_some(tail)
}

/// What goes to the model with a passage.
pub(crate) fn user_prompt(known: &[String], last_speaker: Option<&str>, passage: &str) -> String {
    let mut s = String::new();
    if known.is_empty() {
        s.push_str("Characters met so far: none yet.\n");
    } else {
        s.push_str(&format!("Characters met so far: {}.\n", known.join("; ")));
    }
    if let Some(last) = last_speaker {
        s.push_str(&format!("The last piece of dialogue before this passage was spoken by {last}.\n"));
    }
    s.push_str("\nPassage:\n\"\"\"\n");
    s.push_str(passage);
    s.push_str("\n\"\"\"");
    s
}

/// A speaker's name as it will be listed; `None` for what is not a character.
fn clean_name(raw: &str) -> Option<String> {
    let name = raw.trim().trim_matches(|c: char| c == '"' || c == '\'' || c == '\u{201C}' || c == '\u{201D}' || c == ':').trim();
    let lower = name.to_lowercase();
    if name.is_empty() || matches!(lower.as_str(), "none" | "n/a" | "null" | "narrator") {
        return None;
    }
    if matches!(lower.as_str(), "unknown" | "unknown speaker" | "unclear" | "someone" | "?") {
        return Some(UNKNOWN.to_string());
    }
    Some(name.chars().take(60).collect())
}

/// The text with curly quotes, dashes and odd spaces made plain, and runs of white space made one space,
/// with the byte position in `s` where each resulting character starts (and one past the end).
fn plain(s: &str) -> (Vec<char>, Vec<usize>) {
    let mut chars = Vec::new();
    let mut at = Vec::new();
    let mut last_space = false;
    for (i, c) in s.char_indices() {
        let c = match c {
            '\u{2018}' | '\u{2019}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2012}' => '-',
            '\u{2026}' => '.',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        chars.push(c);
        at.push(i);
    }
    at.push(s.len());
    (chars, at)
}

/// Where `needle` is in `hay` (byte range), looking from byte `from` first. Exact if it can be, else
/// ignoring curly-versus-straight quotes, dashes and spacing (a model often tidies those).
pub(crate) fn locate(hay: &str, needle: &str, from: usize) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let from = from.min(hay.len());
    let from = (from..=hay.len()).find(|&i| hay.is_char_boundary(i)).unwrap_or(hay.len());
    if let Some(i) = hay[from..].find(needle).map(|i| i + from).or_else(|| hay.find(needle)) {
        return Some((i, i + needle.len()));
    }
    let (h, hat) = plain(hay);
    let (n, _) = plain(needle);
    let n: Vec<char> = {
        let mut v = n;
        while v.last() == Some(&' ') { v.pop(); }
        while v.first() == Some(&' ') { v.remove(0); }
        v
    };
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let start_index = hat.iter().position(|&b| b >= from).unwrap_or(0);
    let find = |range: std::ops::Range<usize>| -> Option<usize> {
        range.into_iter().find(|&i| i + n.len() <= h.len() && h[i..i + n.len()] == n[..])
    };
    let i = find(start_index..h.len()).or_else(|| find(0..start_index.min(h.len())))?;
    Some((hat[i], hat[i + n.len()]))
}

/// `text` cut after each comma, full stop, colon, semicolon, question or exclamation mark that is followed by
/// a space: the clauses of a speech, for when a model joined the two halves of a speech that the narration
/// ("she said") splits.
fn clauses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        current.push(*c);
        let ends = matches!(c, ',' | '.' | ';' | ':' | '!' | '?') && chars.get(i + 1).is_some_and(|n| n.is_whitespace());
        if ends {
            if current.trim().chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
                out.push(current.trim().to_string());
            }
            current.clear();
        }
    }
    if current.trim().chars().filter(|c| c.is_alphanumeric()).count() >= 3 {
        out.push(current.trim().to_string());
    }
    out
}

/// Where the model's `text` is in `passage`: all of it in one place if it can be found, else - when the model
/// joined words the narration separates - each of its clauses, in order. Byte ranges, empty if none is found.
fn locate_all(passage: &str, text: &str, from: usize) -> Vec<(usize, usize)> {
    if let Some(r) = locate(passage, text, from) {
        return vec![r];
    }
    let pieces = clauses(text);
    if pieces.len() < 2 {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut at = from;
    for piece in pieces {
        // Each clause must come after the one before it.
        if let Some((s, e)) = locate(passage, &piece, at).filter(|(s, _)| *s >= at) {
            found.push((s, e));
            at = e;
        }
    }
    found
}

/// The dialogue the model reports in `reply` for `passage`, placed in the document (`base` is the passage's
/// UTF-16 position there). Returns the lines in order, and how many reported pieces could not be found.
pub(crate) fn lines_in(passage: &str, reply: &str, base: i32) -> (Vec<SpokenLine>, usize) {
    let json = crate::ocr_proofreader::extract_json(reply);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else { return (Vec::new(), 0) };
    let list = value.get("lines").and_then(|v| v.as_array()).cloned().or_else(|| value.as_array().cloned()).unwrap_or_default();
    let mut out: Vec<SpokenLine> = Vec::new();
    let mut not_found = 0;
    let mut from = 0usize;
    let mut taken_to = 0usize;
    for item in list {
        let field = |keys: &[&str]| keys.iter().find_map(|k| item.get(*k).and_then(|v| v.as_str())).unwrap_or("").to_string();
        let text = field(&["text", "quote", "line", "words"]);
        let Some(speaker) = clean_name(&field(&["speaker", "name", "character"])) else { continue };
        if text.trim().is_empty() {
            continue;
        }
        let places = locate_all(passage, &text, from);
        if places.is_empty() {
            // Words that are in the text but already taken (the model said them twice) are not missing.
            let repeated = locate(passage, &text, 0).is_some() || clauses(&text).iter().any(|c| locate(passage, c, 0).is_some());
            if !repeated {
                not_found += 1;
            }
            continue;
        }
        for (s, e) in places {
            // A piece found inside one already taken, or before it, is the same words again: skip it.
            if s < taken_to {
                continue;
            }
            from = e;
            taken_to = e;
            out.push(SpokenLine {
                start: base + passage[..s].encode_utf16().count() as i32,
                end: base + passage[..e].encode_utf16().count() as i32,
                speaker: speaker.clone(),
            });
        }
    }
    (out, not_found)
}

/// A quotation in a passage (byte positions): where its opening mark is, and the words inside the marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Quote {
    pub open: usize,
    pub start: usize,
    pub end: usize,
}

/// The quotations in `text`, in order: between curly, straight or French double quotation marks. A quotation
/// still open at the end of a paragraph ends there (a long speech opens a quotation in each paragraph and
/// closes only the last). Quotations with no letter or digit in them are left out.
pub(crate) fn quote_spans(text: &str) -> Vec<Quote> {
    fn finish(text: &str, open: (usize, usize, char), end: usize, out: &mut Vec<Quote>) {
        let inner = &text[open.1..end.max(open.1)];
        let lead = inner.len() - inner.trim_start().len();
        let trimmed = inner.trim();
        if trimmed.chars().any(|c| c.is_alphanumeric()) {
            out.push(Quote { open: open.0, start: open.1 + lead, end: open.1 + lead + trimmed.len() });
        }
    }
    let mut out = Vec::new();
    // Where the opening mark is, where the words begin, and the mark that closes it.
    let mut open: Option<(usize, usize, char)> = None;
    // Dialogue set in single curly marks (the British style) is read only when the passage has no double
    // marks, so a scare quote in a book that uses double marks is not taken for speech.
    let singles = !text.contains(['\u{201C}', '\u{201E}', '\u{00AB}', '"']);
    let mut before: Option<char> = None;
    for (i, c) in text.char_indices() {
        let after = text[i + c.len_utf8()..].chars().next();
        let prev = before.replace(c);
        match open {
            None => {
                let closer = match c {
                    '\u{2018}' if singles && prev.is_none_or(|p| p.is_whitespace() || "([\u{2014}\u{2013}-:".contains(p)) && after.is_some_and(char::is_alphanumeric) => Some('\u{2019}'),
                    '\u{201C}' => Some('\u{201D}'),
                    '\u{00AB}' => Some('\u{00BB}'),
                    '\u{201E}' => Some('\u{201C}'),
                    '"' => Some('"'),
                    _ => None,
                };
                if let Some(closer) = closer {
                    open = Some((i, i + c.len_utf8(), closer));
                }
            }
            Some(o) => {
                // A closing single mark followed by a letter is an apostrophe (don't, o'clock), not the end.
                let apostrophe = c == '\u{2019}' && after.is_some_and(char::is_alphanumeric);
                if (c == o.2 && !apostrophe) || (o.2 == '\u{201C}' && c == '\u{201D}') || c == '\n' || c == '\r' {
                    finish(text, o, i, &mut out);
                    open = None;
                }
            }
        }
    }
    if let Some(o) = open {
        finish(text, o, text.len(), &mut out);
    }
    out
}

/// `text` with [#1], [#2] ... put just before each quotation's opening mark.
pub(crate) fn annotate(text: &str, quotes: &[Quote]) -> String {
    let mut out = String::with_capacity(text.len() + quotes.len() * 5);
    let mut last = 0;
    for (n, q) in quotes.iter().enumerate() {
        out.push_str(&text[last..q.open]);
        out.push_str(&format!("[#{}]", n + 1));
        last = q.open;
    }
    out.push_str(&text[last..]);
    out
}

/// Which speaker the model named for each quotation number in `reply`. Empty if it said nothing usable.
pub(crate) fn speakers_by_number(reply: &str) -> HashMap<usize, String> {
    let json = crate::ocr_proofreader::extract_json(reply);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else { return HashMap::new() };
    let mut out = HashMap::new();
    let number = |v: &serde_json::Value| v.as_u64().map(|n| n as usize).or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok()));
    let list = value.get("speakers").or_else(|| value.get("lines")).and_then(|v| v.as_array()).cloned().or_else(|| value.as_array().cloned());
    if let Some(list) = list {
        for item in list {
            let n = ["n", "number", "id", "index", "quote"].iter().find_map(|k| item.get(*k).and_then(number));
            let who = ["speaker", "name", "character"].iter().find_map(|k| item.get(*k).and_then(|v| v.as_str()));
            if let (Some(n), Some(who)) = (n, who) {
                out.insert(n, who.to_string());
            }
        }
    } else if let Some(map) = value.get("speakers").and_then(|v| v.as_object()).or_else(|| value.as_object()) {
        // {"1":"Anna","2":"Ben"}
        for (k, v) in map {
            if let (Some(n), Some(who)) = (k.trim().trim_start_matches('#').parse::<usize>().ok(), v.as_str()) {
                out.insert(n, who.to_string());
            }
        }
    }
    out
}

/// Two quotations in one paragraph with only a short tag between them ("Where?" Dave asked. "Farmer thought...")
/// are one person speaking in two parts: a change of speaker starts a new paragraph. Models often name the
/// first part and miss or mislabel the second, so the second takes the first's speaker. A first part left
/// unnamed takes the speaker of the second.
pub(crate) fn carry_speakers_across_tags(passage: &str, quotes: &[Quote], named: &HashMap<usize, String>) -> HashMap<usize, String> {
    let mut out = named.clone();
    let is_character = |out: &HashMap<usize, String>, n: usize| out.get(&n).and_then(|raw| clean_name(raw)).is_some_and(|s| s != UNKNOWN);
    for i in 1..quotes.len() {
        let gap = &passage[quotes[i - 1].end.min(quotes[i].open)..quotes[i].open];
        let gap = gap.trim_matches(|c: char| c.is_whitespace() || "\"\u{201C}\u{201D}\u{00AB}\u{00BB}\u{2018}\u{2019}".contains(c));
        let one_tag = !gap.is_empty()
            && gap.len() <= 120
            && !gap.contains(['\n', '\r', '"', '\u{201C}', '\u{201D}', '\u{00AB}', '\u{00BB}'])
            && gap.chars().filter(|c| matches!(c, '.' | '!' | '?')).count() <= 1
            && gap.chars().any(char::is_alphabetic);
        if !one_tag || has_own_tag(passage, &quotes[i], quotes.get(i + 1)) {
            continue;
        }
        let (prev, cur) = (i, i + 1);
        if is_character(&out, prev) {
            let who = out[&prev].clone();
            out.insert(cur, who);
        } else if is_character(&out, cur) {
            let who = out[&cur].clone();
            out.insert(prev, who);
        }
    }
    out
}

const SPEECH_VERBS: [&str; 30] = [
    "said", "asked", "replied", "answered", "cried", "shouted", "whispered", "added", "continued", "called", "exclaimed", "murmured",
    "muttered", "snapped", "demanded", "remarked", "observed", "explained", "suggested", "responded", "declared", "protested", "urged",
    "growled", "laughed", "sighed", "says", "asks", "replies", "inquired",
];

/// Whether what follows `quote` up to the end of its sentence is a tag of its own ("said Bo."), which names who
/// speaks it.
fn has_own_tag(passage: &str, quote: &Quote, next: Option<&Quote>) -> bool {
    let after = &passage[quote.end..];
    let after = after.trim_start_matches(|c: char| "\"\u{201C}\u{201D}\u{00AB}\u{00BB}\u{2018}\u{2019}".contains(c));
    let limit = next.map_or(after.len(), |n| n.open.saturating_sub(passage.len() - after.len()).min(after.len()));
    let mut tail = &after[..limit];
    if let Some(end) = tail.find(['\n', '\r', '.', '!', '?']) {
        tail = &tail[..end];
    }
    if tail.len() > 70 {
        return false;
    }
    let lower = tail.to_lowercase();
    lower.split(|c: char| !c.is_alphabetic()).any(|w| SPEECH_VERBS.contains(&w))
}

/// The lines of a passage whose quotations were numbered: each quotation, with the speaker the model named for
/// it ("Unknown speaker" if it left a number out; none for Narrator), placed in the document (`base` = the
/// passage's UTF-16 position).
pub(crate) fn indexed_lines(passage: &str, quotes: &[Quote], named: &HashMap<usize, String>, base: i32) -> Vec<SpokenLine> {
    let named = &carry_speakers_across_tags(passage, quotes, named);
    quotes
        .iter()
        .enumerate()
        .filter_map(|(i, q)| {
            let speaker = match named.get(&(i + 1)) {
                Some(raw) => clean_name(raw)?,
                None => UNKNOWN.to_string(),
            };
            Some(SpokenLine {
                start: base + passage[..q.start].encode_utf16().count() as i32,
                end: base + passage[..q.end].encode_utf16().count() as i32,
                speaker,
            })
        })
        .collect()
}

/// Joins names that are clearly one person: a lone first name (or title and name) that is one word of exactly
/// one longer name ("Harry" and "Harry Potter") becomes the longer name. Names are never merged on a guess
/// beyond that; the review window lets the user merge others.
pub(crate) fn merge_aliases(lines: &mut [SpokenLine]) {
    let mut names: Vec<String> = Vec::new();
    for l in lines.iter() {
        if !names.contains(&l.speaker) {
            names.push(l.speaker.clone());
        }
    }
    let words = |s: &str| -> Vec<String> { s.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| !w.is_empty()).collect() };
    let mut alias: HashMap<String, String> = HashMap::new();
    for short in names.iter().filter(|n| n.as_str() != UNKNOWN) {
        let sw = words(short);
        if sw.len() != 1 {
            continue;
        }
        let longer: Vec<&String> = names.iter().filter(|n| n.as_str() != UNKNOWN && *n != short && words(n).len() > 1 && words(n).contains(&sw[0])).collect();
        if longer.len() == 1 {
            alias.insert(short.clone(), longer[0].clone());
        }
    }
    for l in lines.iter_mut() {
        if let Some(full) = alias.get(&l.speaker) {
            l.speaker = full.clone();
        }
    }
}

/// The speakers in `lines`, most lines first (ties in the order they first speak).
pub(crate) fn speakers_of(lines: &[SpokenLine]) -> Vec<SpeakerInfo> {
    let mut order: Vec<String> = Vec::new();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for l in lines {
        if !order.contains(&l.speaker) {
            order.push(l.speaker.clone());
        }
        *count.entry(l.speaker.as_str()).or_default() += 1;
    }
    let mut out: Vec<SpeakerInfo> = order.iter().map(|n| SpeakerInfo { name: n.clone(), lines: count[n.as_str()] }).collect();
    // Unknown speaker last, whatever its count; the rest by lines.
    out.sort_by(|a, b| (a.name == UNKNOWN).cmp(&(b.name == UNKNOWN)).then(b.lines.cmp(&a.lines)));
    out
}

/// The style a speaker gets by default: Speaker 1, 2, 3 ... in the order of their lines, none for an unknown speaker.
pub(crate) fn default_styles(speakers: &[SpeakerInfo]) -> Vec<Option<String>> {
    let mut n = 0;
    speakers
        .iter()
        .map(|s| {
            if s.name == UNKNOWN {
                None
            } else {
                n += 1;
                Some(format!("Speaker {n}"))
            }
        })
        .collect()
}

// ---- Each character's likely accent -------------------------------------------------------------------

/// What the text says about where a character comes from: the language (as its two or three letter code) and
/// the evidence for it, in the model's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Accent {
    pub language: String,
    pub evidence: String,
}

/// The instructions for the accent question. The model is told to answer "none" without clear evidence, and
/// to give the evidence, so a guess from a name alone is not passed on as a fact.
pub(crate) const ACCENT_PROMPT: &str = "You help to choose voices for the characters of a story that is read aloud. For each character listed, decide from the text given whether the text says or clearly shows that the character speaks with the accent of another language, or has another native language than the language the story is written in: for example that the character is German, a French speaker, or speaks with a Scottish or Indian accent, or that their speech is mixed with words of another language.\n\
Use only what the text says: a nationality, a place they come from, an accent that is described, speech written with another language's words. A name alone is NOT evidence. If the text gives no clear evidence, the language is \"none\".\n\
Give the language as its two letter code (de, fr, es, it, hi, ja, ...), and the evidence as a few words quoted or paraphrased from the text. For an English-language accent such as Scottish or Irish use en-GB or en-IE, and for American en-US; use \"none\" for the story's own language when there is no other accent.\n\
Answer with JSON only: {\"characters\":[{\"name\":\"Name\",\"language\":\"de\",\"evidence\":\"described as the German banker\"}]}. Include every character listed.";

/// How many characters are asked about in one request.
const ACCENT_BATCH: usize = 6;
/// How much of the text goes in about each character.
const ACCENT_SNIPPETS: usize = 4;
const ACCENT_SNIPPET_CHARS: usize = 360;

/// The language codes the page offers, with their names; also what the model's words are turned back into.
pub(crate) const LANGUAGES: &[(&str, &str)] = &[
    ("ar", "Arabic"), ("bg", "Bulgarian"), ("zh", "Chinese"), ("cs", "Czech"), ("da", "Danish"), ("nl", "Dutch"), ("en", "English"),
    ("fi", "Finnish"), ("fr", "French"), ("de", "German"), ("el", "Greek"), ("he", "Hebrew"), ("hi", "Hindi"), ("hu", "Hungarian"),
    ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"), ("ko", "Korean"), ("no", "Norwegian"), ("fa", "Persian"), ("pl", "Polish"),
    ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"), ("sk", "Slovak"), ("es", "Spanish"), ("sw", "Swahili"), ("sv", "Swedish"),
    ("ta", "Tamil"), ("th", "Thai"), ("tr", "Turkish"), ("uk", "Ukrainian"), ("ur", "Urdu"), ("vi", "Vietnamese"), ("zu", "Zulu"),
];

/// The name of a language code (`de-DE` is German), or the code itself.
pub(crate) fn language_name(tag: &str) -> String {
    let primary = scanmaster_core::voice_language::primary(tag);
    LANGUAGES.iter().find(|(c, _)| *c == primary).map_or_else(|| tag.to_string(), |(_, n)| (*n).to_string())
}

/// A language the model named (a code such as `de` or `en-GB`, or its English name) as a tag; `None` for "none",
/// "unknown" and the like.
fn language_of(word: &str) -> Option<String> {
    let w = word.trim().trim_matches('"').to_lowercase();
    if w.is_empty() || matches!(w.as_str(), "none" | "unknown" | "n/a" | "null" | "no accent" | "no" | "same" | "native" | "neutral" | "-") {
        return None;
    }
    if let Some((code, _)) = LANGUAGES.iter().find(|(c, n)| *c == w || n.to_lowercase() == w) {
        return Some((*code).to_string());
    }
    // A tag such as en-GB, de_DE: letters, a dash, letters.
    let mut parts = w.split(['-', '_']);
    let first = parts.next()?;
    let ok_first = (2..=3).contains(&first.len()) && first.chars().all(|c| c.is_ascii_lowercase());
    let rest_ok = parts.all(|p| (2..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphabetic()));
    if ok_first && rest_ok && LANGUAGES.iter().any(|(c, _)| *c == scanmaster_core::voice_language::primary(&w)) {
        let mut tag = w.replace('_', "-");
        if let Some(i) = tag.find('-') {
            let (head, region) = tag.split_at(i + 1);
            tag = format!("{head}{}", region.to_uppercase());
        }
        return Some(tag);
    }
    None
}

/// The accents in the model's reply, by the character's name. A character with no language, or with no
/// evidence given for it, is left out: nothing is guessed.
pub(crate) fn accents_from_reply(reply: &str) -> HashMap<String, Accent> {
    let json = crate::ocr_proofreader::extract_json(reply);
    let list = match serde_json::from_str::<serde_json::Value>(&json) {
        Ok(value) => value.get("characters").or_else(|| value.get("speakers")).and_then(|v| v.as_array()).cloned().or_else(|| value.as_array().cloned()).unwrap_or_default(),
        // Models sometimes break the JSON (two strings where one belongs): read the objects field by field.
        Err(_) => objects_loosely(&json),
    };
    let mut out = HashMap::new();
    for item in list {
        let name = ["name", "character", "speaker"].iter().find_map(|k| item.get(*k).and_then(|v| v.as_str())).map(|s| s.trim().to_string());
        let language = ["language", "accent", "native_language", "lang"].iter().find_map(|k| item.get(*k).and_then(|v| v.as_str())).and_then(language_of);
        let evidence = ["evidence", "reason", "why"].iter().find_map(|k| item.get(*k).and_then(|v| v.as_str())).map(|s| s.trim().to_string()).unwrap_or_default();
        // A model that gives a language but says in the evidence that there is no accent has answered "none".
        let denies = ["no accent", "no evidence", "no clear", "not described", "not stated", "standard english", "no mention", "nothing in the text"].iter().any(|d| evidence.to_lowercase().contains(d));
        let none_like = denies || matches!(evidence.to_lowercase().trim_matches('.'), "" | "none" | "no evidence" | "unknown" | "n/a" | "no clear evidence" | "not stated" | "not specified");
        if let (Some(name), Some(language)) = (name, language) {
            if !none_like && evidence.chars().count() >= 3 {
                out.insert(name, Accent { language, evidence });
            }
        }
    }
    out
}

/// The `{...}` objects in `text`, each read for its first string value of every key, however broken the rest of the JSON is.
fn objects_loosely(text: &str) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for chunk in text.split('{').skip(1) {
        let body = chunk.split('}').next().unwrap_or("");
        let mut map = serde_json::Map::new();
        let mut rest = body;
        while let Some(q) = rest.find('"') {
            let after = &rest[q + 1..];
            let Some(end) = after.find('"') else { break };
            let key = &after[..end];
            let tail = after[end + 1..].trim_start();
            if let Some(value) = tail.strip_prefix(':') {
                let value = value.trim_start();
                if let Some(v) = value.strip_prefix('"') {
                    let close = v.find('"').unwrap_or(v.len());
                    map.entry(key.to_string()).or_insert_with(|| serde_json::Value::String(v[..close].to_string()));
                    rest = &v[(close + 1).min(v.len())..];
                    continue;
                }
            }
            rest = &after[end + 1..];
        }
        if !map.is_empty() {
            out.push(serde_json::Value::Object(map));
        }
    }
    out
}

/// The part of `text` between UTF-16 positions `from` and `to` (counted from the start of `text`).
fn utf16_slice(text: &str, from: usize, to: usize) -> String {
    let mut pos = 0;
    let mut out = String::new();
    for c in text.chars() {
        let w = c.len_utf16();
        if pos >= from && pos + w <= to {
            out.push(c);
        }
        pos += w;
        if pos >= to {
            break;
        }
    }
    out
}

/// A shortened stretch of `text` around byte offset `at`, cut at word boundaries.
fn around(text: &str, at: usize, max_chars: usize) -> String {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let centre = chars.iter().position(|(i, _)| *i >= at).unwrap_or(0);
    let from = centre.saturating_sub(max_chars / 2);
    let to = (centre + max_chars / 2).min(chars.len());
    let s: String = chars[from..to].iter().map(|(_, c)| *c).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{}{}", if from > 0 { "..." } else { "" }, s, if to < chars.len() { "..." } else { "" })
}

/// What is sent about one character: the places in the text where the name occurs (first ones, then spread
/// out), and some of their own lines.
pub(crate) fn character_notes(text: &str, base: i32, name: &str, lines: &[SpokenLine]) -> (Vec<String>, Vec<String>) {
    let mut spots: Vec<usize> = Vec::new();
    let needles: Vec<&str> = std::iter::once(name).chain(name.split_whitespace().filter(|w| w.chars().count() > 2 && name.split_whitespace().count() > 1)).collect();
    for needle in needles {
        for (i, _) in text.match_indices(needle) {
            if !spots.iter().any(|s| s.abs_diff(i) < ACCENT_SNIPPET_CHARS) {
                spots.push(i);
            }
        }
    }
    spots.sort_unstable();
    let picked: Vec<usize> = if spots.len() <= ACCENT_SNIPPETS {
        spots
    } else {
        // The first two, then spread over the rest.
        let rest = &spots[2..];
        let step = rest.len() as f64 / (ACCENT_SNIPPETS - 2) as f64;
        let mut v = vec![spots[0], spots[1]];
        v.extend((0..ACCENT_SNIPPETS - 2).map(|k| rest[((k as f64 + 0.5) * step) as usize % rest.len()]));
        v
    };
    let snippets = picked.into_iter().map(|at| around(text, at, ACCENT_SNIPPET_CHARS)).collect();
    let quotes = lines
        .iter()
        .filter(|l| l.speaker == name)
        .take(3)
        .map(|l| utf16_slice(text, (l.start - base).max(0) as usize, (l.end - base).max(0) as usize))
        .filter(|q| !q.trim().is_empty())
        .collect();
    (snippets, quotes)
}

/// The request for a group of characters.
fn accent_request(text: &str, base: i32, names: &[&SpeakerInfo], lines: &[SpokenLine]) -> String {
    let mut out = String::from("Characters:\n");
    for who in names {
        let (snippets, quotes) = character_notes(text, base, &who.name, lines);
        out.push_str(&format!("\n### {}\n", who.name));
        for s in snippets {
            out.push_str(&format!("Text: {s}\n"));
        }
        for q in quotes {
            out.push_str(&format!("{} says: \"{}\"\n", who.name, q.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
    }
    out
}

/// Asks the model for each character's likely accent. Best effort: a request that fails leaves its characters
/// with no accent (and the error is returned with what was found).
pub(crate) fn detect_accents(
    cfg: &crate::ai_describe::Configured,
    text: &str,
    base: i32,
    detection: &Detection,
    cancel: &AtomicBool,
) -> (HashMap<String, Accent>, Option<String>) {
    let Some(provider) = crate::ai_providers::get(&cfg.provider_key) else { return (HashMap::new(), Some("The AI provider is not recognised.".into())) };
    let named: Vec<&SpeakerInfo> = detection.speakers.iter().filter(|s| s.name != UNKNOWN).collect();
    let mut found = HashMap::new();
    let mut error = None;
    for group in named.chunks(ACCENT_BATCH) {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let req = scanmaster_core::ai::AiCompletionRequest {
            system_prompt: ACCENT_PROMPT.to_string(),
            user_prompt: accent_request(text, base, group, &detection.lines),
            temperature: 0.0,
            max_tokens: 2048,
        };
        match complete_with_retries(|| provider.complete(&req, &cfg.cfg), cancel) {
            Ok(reply) => {
                scanmaster_core::logging::log_info("Speakers", &format!("accent answer: {}", reply.chars().take(600).collect::<String>().replace('\n', " ")));
                let wanted: Vec<&str> = group.iter().map(|s| s.name.as_str()).collect();
                // Only the characters asked about, by the names given.
                found.extend(accents_from_reply(&reply).into_iter().filter(|(n, _)| wanted.contains(&n.as_str())));
            }
            Err(e) => error = Some(explain_failure(e)),
        }
    }
    (found, error)
}

/// Reads `text` (the whole document, or the selection starting at UTF-16 position `base`) with the model.
/// `progress(done, total)` is told before each passage; `cancel` stops it after the passage in hand.
pub(crate) fn detect(
    cfg: &crate::ai_describe::Configured,
    text: &str,
    base: i32,
    cancel: &AtomicBool,
    ask_accents: bool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Detection, String> {
    let provider = crate::ai_providers::get(&cfg.provider_key).ok_or("The AI provider is not recognised.")?;
    let parts = passages(text, PASSAGE_BYTES);
    let total = parts.len();
    let mut lines: Vec<SpokenLine> = Vec::new();
    let mut not_found = 0;
    let mut failed = 0;
    let mut in_a_row = 0;
    let mut stopped = false;
    let mut known: Vec<String> = Vec::new();
    for (i, (offset, part)) in parts.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            stopped = true;
            break;
        }
        progress(i, total);
        if part.trim().is_empty() {
            continue;
        }
        // Quotations are found here and numbered, so the model only says who speaks each; a passage with
        // none (a script, dialogue set off with dashes) is answered in words and found in the text.
        let quotes = quote_spans(part);
        let last = lines.last().map(|l| l.speaker.as_str());
        let (system, user) = if quotes.is_empty() {
            (DEFAULT_PROMPT, user_prompt(&known, last, part))
        } else {
            (INDEXED_PROMPT, user_prompt(&known, last, &annotate(part, &quotes)))
        };
        // The end of the text before this passage, so a conversation that runs across the cut can be followed.
        let user = match before_context(text, *offset) {
            Some(tail) => format!("Text just before this passage (for context only; do not number or list it):\n\"\"\"\n{tail}\n\"\"\"\n\n{user}"),
            None => user,
        };
        let req = scanmaster_core::ai::AiCompletionRequest {
            system_prompt: system.to_string(),
            user_prompt: user,
            temperature: 0.0,
            max_tokens: 4096,
        };
        // Tries again, with pauses, when the service says it is busy or has a passing fault, then gives up on
        // this passage.
        let reply = complete_with_retries(|| provider.complete(&req, &cfg.cfg), cancel);
        match reply {
            Ok(reply) => {
                in_a_row = 0;
                let part_base = base + text[..*offset].encode_utf16().count() as i32;
                let (found, missing) = if quotes.is_empty() {
                    lines_in(part, &reply, part_base)
                } else {
                    let named = speakers_by_number(&reply);
                    if named.is_empty() {
                        // An answer with no speaker in it counts as the passage failing, not as dialogue by nobody.
                        failed += 1;
                        continue;
                    }
                    (indexed_lines(part, &quotes, &named, part_base), 0)
                };
                not_found += missing;
                for l in &found {
                    if l.speaker != UNKNOWN && !known.contains(&l.speaker) {
                        known.push(l.speaker.clone());
                    }
                }
                lines.extend(found);
            }
            Err(e) => {
                failed += 1;
                in_a_row += 1;
                // The first passages failing means nothing will work (a wrong key, no connection): say why.
                if (in_a_row >= 2 && lines.is_empty()) || in_a_row >= 4 {
                    return Err(explain_failure(e));
                }
            }
        }
    }
    progress(total, total);
    merge_aliases(&mut lines);
    let speakers = speakers_of(&lines);
    let mut detection = Detection { lines, speakers, not_found, failed_parts: failed, stopped, accents: HashMap::new(), accent_error: None };
    if !stopped && ask_accents {
        let (accents, error) = detect_accents(cfg, text, base, &detection, cancel);
        detection.accents = accents;
        detection.accent_error = error;
    }
    Ok(detection)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passages_cut_at_paragraph_ends_and_cover_everything() {
        let text = "One one one.\nTwo two two.\nThree three three.\nFour.";
        let parts = passages(text, 30);
        assert!(parts.len() >= 2);
        assert_eq!(parts.iter().map(|(_, p)| *p).collect::<String>(), text, "nothing lost or repeated");
        for (offset, part) in &parts {
            assert_eq!(&text[*offset..*offset + part.len()], *part);
        }
        assert!(parts[0].1.ends_with('\n'), "cut at the end of a paragraph: {:?}", parts[0].1);
    }

    #[test]
    fn passages_survive_a_very_long_paragraph_and_unicode() {
        let text = "\u{201C}Caf\u{00E9}\u{201D} ".repeat(50);
        let parts = passages(&text, 40);
        assert_eq!(parts.iter().map(|(_, p)| *p).collect::<String>(), text);
        assert!(passages("", 40).is_empty());
    }

    #[test]
    fn a_line_is_found_exactly_and_in_the_document_by_utf16_position() {
        let passage = "\u{201C}Where are you going?\u{201D} asked Anna. \u{201C}Home,\u{201D} said Ben.";
        let reply = r#"{"lines":[{"speaker":"Anna","text":"Where are you going?"},{"speaker":"Ben","text":"Home,"}]}"#;
        let (lines, missing) = lines_in(passage, reply, 100);
        assert_eq!(missing, 0);
        assert_eq!(lines.len(), 2);
        // 100 + the opening quote
        assert_eq!((lines[0].start, lines[0].end, lines[0].speaker.as_str()), (101, 101 + 20, "Anna"));
        let at = passage.find("Home,").unwrap();
        assert_eq!(lines[1].start, 100 + passage[..at].encode_utf16().count() as i32);
        assert_eq!(lines[1].speaker, "Ben");
    }

    #[test]
    fn a_line_the_model_tidied_is_still_found() {
        // The text has curly quotes and a long dash; the model answered with straight ones.
        let passage = "She said, \u{201C}It\u{2019}s late \u{2014} go home.\u{201D}";
        let found = locate(passage, "It's late - go home.", 0).unwrap();
        assert_eq!(&passage[found.0..found.1], "It\u{2019}s late \u{2014} go home.");
        let spaced = "He said:  \u{201C}Hello\n there.\u{201D}";
        let found = locate(spaced, "Hello there.", 0).unwrap();
        assert_eq!(&spaced[found.0..found.1], "Hello\n there.");
        assert_eq!(locate("abc", "xyz", 0), None);
        assert_eq!(locate("abc", "  ", 0), None);
    }

    #[test]
    fn what_cannot_be_found_is_counted_and_what_is_not_a_character_is_skipped() {
        let passage = "\"Yes,\" said Tom.";
        let reply = r#"{"lines":[{"speaker":"Tom","text":"Yes,"},{"speaker":"Tom","text":"words that are not there"},{"speaker":"Narrator","text":"said Tom"},{"speaker":"","text":"Yes,"}]}"#;
        let (lines, missing) = lines_in(passage, reply, 0);
        assert_eq!(lines.len(), 1);
        assert_eq!(missing, 1);
    }

    #[test]
    fn the_model_may_reply_with_fenced_json_a_bare_list_or_other_key_names() {
        let passage = "\"One,\" said A. \"Two,\" said B.";
        let fenced = "```json\n{\"lines\":[{\"speaker\":\"A\",\"text\":\"One,\"}]}\n```";
        assert_eq!(lines_in(passage, fenced, 0).0.len(), 1);
        let bare = r#"[{"name":"A","quote":"One,"},{"character":"B","line":"Two,"}]"#;
        let (lines, _) = lines_in(passage, bare, 0);
        assert_eq!(lines.iter().map(|l| l.speaker.as_str()).collect::<Vec<_>>(), vec!["A", "B"]);
        assert_eq!(lines_in(passage, "I could not do that.", 0).0.len(), 0);
    }

    /// Found with a real local model (llama3.1:8b): it joined a speech split by "Mara said" into one piece and
    /// repeated lines.
    #[test]
    fn a_speech_the_model_joined_across_the_narration_is_found_in_its_parts() {
        let passage = "\u{201C}The bus broke down,\u{201D} Mara said. \u{201C}I walked the last two miles.\u{201D}";
        let reply = r#"{"lines":[{"speaker":"Mara","text":"The bus broke down, I walked the last two miles"},{"speaker":"Mara","text":"The bus broke down, I walked the last two miles"}]}"#;
        let (lines, missing) = lines_in(passage, reply, 0);
        assert_eq!(missing, 0);
        assert_eq!(lines.len(), 2, "both halves, once each: {lines:?}");
        let words: Vec<u16> = passage.encode_utf16().collect();
        let said = |l: &SpokenLine| String::from_utf16_lossy(&words[l.start as usize..l.end as usize]);
        assert_eq!(said(&lines[0]), "The bus broke down,");
        assert_eq!(said(&lines[1]), "I walked the last two miles");
    }

    #[test]
    fn clauses_split_after_punctuation_and_skip_scraps() {
        assert_eq!(clauses("Well, I think so. Do you?"), vec!["Well,", "I think so.", "Do you?"]);
        assert_eq!(clauses("one two"), vec!["one two"]);
        assert!(clauses("?? !!").is_empty());
    }

    #[test]
    fn quotations_are_found_between_curly_straight_and_french_marks() {
        let text = "A \u{201C}curly one\u{201D}, a \"straight one\", and \u{00AB} french one \u{00BB}.";
        let quotes = quote_spans(text);
        let words: Vec<&str> = quotes.iter().map(|q| &text[q.start..q.end]).collect();
        assert_eq!(words, vec!["curly one", "straight one", "french one"], "trimmed, without the marks");
        assert!(text[quotes[0].open..].starts_with('\u{201C}'));
        // Nothing to say in them: a lone mark or punctuation.
        assert!(quote_spans("\u{201C}...\u{201D} and \"\"").is_empty());
    }

    #[test]
    fn single_curly_quotation_marks_are_read_when_no_double_marks_are_used() {
        let text = "\u{2018}Where\u{2019}s the key?\u{2019} asked Ann. \u{2018}I don\u{2019}t know,\u{2019} said Bo.";
        let words: Vec<&str> = quote_spans(text).iter().map(|q| &text[q.start..q.end]).collect();
        assert_eq!(words, vec!["Where\u{2019}s the key?", "I don\u{2019}t know,"]);
        // With double marks in the passage, single ones are not dialogue.
        let mixed = "\u{201C}He called it \u{2018}the thing\u{2019} again,\u{201D} said Ann.";
        assert_eq!(quote_spans(mixed).len(), 1);
        // An apostrophe is not an opening mark.
        assert!(quote_spans("It was the boys\u{2019} game, y\u{2019}know.").is_empty());
    }

    #[test]
    fn a_quotation_split_by_a_tag_is_found_in_both_parts() {
        let text = "\"You've heard of von Peiplow, sir?\" Dave asked quickly. \"Farmer, here, thought the name sounded familiar to him. You know him, sir?\"\nThe Squadron Leader smiled.\n\"I've never met the dirty dog in person,\" he said. \"But I know of him, very much. And so do some three hundred and eighty-four thousand members.\"[1]";
        let words: Vec<&str> = quote_spans(text).iter().map(|q| &text[q.start..q.end]).collect();
        assert_eq!(words.len(), 4, "{words:?}");
        assert!(words[1].starts_with("Farmer") && words[1].ends_with("sir?"));
        assert!(words[3].starts_with("But I know"));
    }

    #[test]
    fn the_second_part_of_a_speech_split_by_a_tag_has_the_first_parts_speaker() {
        let text = "\"You've heard of him, sir?\" Dave asked quickly. \"Farmer thought the name sounded familiar.\"\n\"I never met him,\" the Leader said. \"But I know of him.\" He nodded. He smiled. \"Very well.\"";
        let quotes = quote_spans(text);
        assert_eq!(quotes.len(), 5);
        let mut named = HashMap::new();
        named.insert(1, "Dave".to_string());
        named.insert(2, "Narrator".to_string()); // mislabelled
        named.insert(3, "Squadron Leader".to_string());
        // 4 left out by the model; 5 follows two sentences of narration, so is not carried over
        let carried = carry_speakers_across_tags(text, &quotes, &named);
        assert_eq!(carried[&2], "Dave");
        assert_eq!(carried[&4], "Squadron Leader");
        assert!(!carried.contains_key(&5), "a gap of several sentences is left to the model");
        let lines = indexed_lines(text, &quotes, &named, 0);
        assert_eq!(lines.iter().map(|l| l.speaker.as_str()).collect::<Vec<_>>(), vec!["Dave", "Dave", "Squadron Leader", "Squadron Leader", UNKNOWN]);
    }

    #[test]
    fn only_passing_faults_are_tried_again() {
        assert!(is_passing_fault("Provider returned HTTP 520"));
        assert!(is_passing_fault("OpenAI chat HTTP 503: overloaded"));
        assert!(is_passing_fault("operation timed out"));
        assert!(!is_passing_fault("Ollama chat HTTP 500: ggml_backend_cpu_buffer_type_alloc_buffer: failed to allocate buffer"));
        assert!(!is_passing_fault("HTTP 401 unauthorized"));
        let tries = std::cell::Cell::new(0);
        let cancel = AtomicBool::new(true);
        let r: Result<(), String> = complete_with_retries(|| { tries.set(tries.get() + 1); Err("HTTP 520".into()) }, &cancel);
        assert!(r.is_err());
        assert_eq!(tries.get(), 1, "a cancelled run does not wait and try again");
        assert!(explain_failure("x failed to allocate buffer".into()).contains("smaller model"));
    }

    #[test]
    fn the_text_before_a_passage_is_given_as_context() {
        assert_eq!(before_context("abc", 0), None);
        let text = format!("{} end of the last one. ", "word ".repeat(300));
        let tail = before_context(&text, text.len()).unwrap();
        assert!(tail.len() <= 600 && tail.ends_with("end of the last one."), "{tail:?}");
    }

    #[test]
    fn a_quotation_left_open_ends_with_its_paragraph() {
        let text = "\u{201C}First paragraph of a long speech.\n\u{201C}Second paragraph, closed.\u{201D}\nNarration.";
        let words: Vec<&str> = quote_spans(text).iter().map(|q| &text[q.start..q.end]).collect();
        assert_eq!(words, vec!["First paragraph of a long speech.", "Second paragraph, closed."]);
        let unclosed = "He said \u{201C}and never finished";
        assert_eq!(quote_spans(unclosed).len(), 1);
    }

    #[test]
    fn quotations_are_numbered_in_the_text_sent_to_the_model() {
        let text = "\u{201C}Hi,\u{201D} said Ann. \u{201C}Hello,\u{201D} said Bo.";
        let quotes = quote_spans(text);
        assert_eq!(annotate(text, &quotes), "[#1]\u{201C}Hi,\u{201D} said Ann. [#2]\u{201C}Hello,\u{201D} said Bo.");
        assert_eq!(annotate("no quotes", &[]), "no quotes");
    }

    #[test]
    fn the_models_numbered_answer_is_read_in_any_of_its_usual_shapes() {
        let list = r##"{"speakers":[{"n":1,"speaker":"Ann"},{"n":"#2","speaker":"Bo"}]}"##;
        let map = r#"{"speakers":{"1":"Ann","2":"Bo"}}"#;
        let bare = r#"[{"number":1,"name":"Ann"},{"id":2,"character":"Bo"}]"#;
        let fenced = "```json\n{\"speakers\":[{\"n\":1,\"speaker\":\"Ann\"},{\"n\":2,\"speaker\":\"Bo\"}]}\n```";
        for reply in [list, map, bare, fenced] {
            let named = speakers_by_number(reply);
            assert_eq!((named.get(&1).map(String::as_str), named.get(&2).map(String::as_str)), (Some("Ann"), Some("Bo")), "{reply}");
        }
        assert!(speakers_by_number("Sorry, I cannot help with that.").is_empty());
    }

    #[test]
    fn numbered_quotations_become_lines_at_their_utf16_positions() {
        // Non-ASCII before the quotations: positions count UTF-16 units, not bytes.
        let text = "Caf\u{00E9} \u{1F600} \u{201C}Hi,\u{201D} said Ann. \u{201C}Hello,\u{201D} said Bo. \u{201C}Hmm.\u{201D} \u{201C}\u{201D}";
        let quotes = quote_spans(text);
        assert_eq!(quotes.len(), 3);
        let mut named = HashMap::new();
        named.insert(1usize, "Ann".to_string());
        named.insert(2usize, "Narrator".to_string()); // not speech: left out
        // 3 omitted: unknown
        let lines = indexed_lines(text, &quotes, &named, 1000);
        assert_eq!(lines.len(), 2);
        let units: Vec<u16> = text.encode_utf16().collect();
        let said = |l: &SpokenLine| String::from_utf16_lossy(&units[(l.start - 1000) as usize..(l.end - 1000) as usize]);
        assert_eq!((said(&lines[0]).as_str(), lines[0].speaker.as_str()), ("Hi,", "Ann"));
        assert_eq!((said(&lines[1]).as_str(), lines[1].speaker.as_str()), ("Hmm.", UNKNOWN));
    }

    #[test]
    fn the_same_words_twice_do_not_overlap() {
        let passage = "\"Go,\" said X. \"Go,\" said Y.";
        let reply = r#"{"lines":[{"speaker":"X","text":"Go,"},{"speaker":"Y","text":"Go,"}]}"#;
        let (lines, _) = lines_in(passage, reply, 0);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].end <= lines[1].start, "the second is the second 'Go,', not the first again");
    }

    #[test]
    fn a_first_name_joins_the_one_longer_name_it_belongs_to() {
        let mut lines = vec![
            SpokenLine { start: 0, end: 1, speaker: "Harry Potter".into() },
            SpokenLine { start: 2, end: 3, speaker: "Harry".into() },
            SpokenLine { start: 4, end: 5, speaker: "Ron".into() },
        ];
        merge_aliases(&mut lines);
        assert_eq!(lines.iter().map(|l| l.speaker.as_str()).collect::<Vec<_>>(), vec!["Harry Potter", "Harry Potter", "Ron"]);
        // Two longer names share the word: no guess.
        let mut two = vec![
            SpokenLine { start: 0, end: 1, speaker: "Anna Karenina".into() },
            SpokenLine { start: 2, end: 3, speaker: "Anna Smith".into() },
            SpokenLine { start: 4, end: 5, speaker: "Anna".into() },
        ];
        merge_aliases(&mut two);
        assert_eq!(two[2].speaker, "Anna");
    }

    #[test]
    fn speakers_are_ordered_by_lines_with_unknown_last_and_get_numbered_styles() {
        let line = |s: &str| SpokenLine { start: 0, end: 1, speaker: s.to_string() };
        let lines = vec![line("Ben"), line("Anna"), line("Anna"), line(UNKNOWN), line(UNKNOWN), line(UNKNOWN), line("Cy")];
        let speakers = speakers_of(&lines);
        assert_eq!(speakers.iter().map(|s| (s.name.as_str(), s.lines)).collect::<Vec<_>>(), vec![("Anna", 2), ("Ben", 1), ("Cy", 1), (UNKNOWN, 3)]);
        assert_eq!(default_styles(&speakers), vec![Some("Speaker 1".into()), Some("Speaker 2".into()), Some("Speaker 3".into()), None]);
    }

    #[test]
    fn the_prompt_to_the_model_names_the_characters_and_the_last_speaker() {
        let p = user_prompt(&["Anna".to_string(), "Ben".to_string()], Some("Ben"), "Hello.");
        assert!(p.contains("Anna; Ben") && p.contains("spoken by Ben") && p.contains("Hello."), "{p}");
        assert!(user_prompt(&[], None, "x").contains("none yet"));
    }

    /// Live check against a local Ollama model (`cargo test -- --ignored live_speakers`): a short story with
    /// three characters, checked for who gets which lines.
    #[test]
    #[ignore = "needs a local Ollama with llama3.1:8b"]
    fn live_speakers_in_a_short_story() {
        let story = "The kitchen was quiet until Mara came in, shaking rain from her coat.\n\
\u{201C}You are late,\u{201D} said her father, Joseph, without looking up from the stove.\n\
\u{201C}The bus broke down,\u{201D} Mara said. \u{201C}I walked the last two miles.\u{201D}\n\
Her brother Daniel laughed from the doorway. \u{201C}You always have a story,\u{201D} he said.\n\
\u{201C}It is not a story, Daniel,\u{201D} she answered. \u{201C}Look at my shoes.\u{201D}\n\
Joseph finally turned. \u{201C}Sit down, both of you. Supper is ready.\u{201D}\n";
        let cfg = crate::ai_describe::Configured {
            provider_key: "ollama".to_string(),
            provider_name: "Ollama".to_string(),
            cfg: scanmaster_core::ai::AiProviderConfig { api_key: None, base_url: Some("http://localhost:11434".to_string()), model: "llama3.1:8b".to_string() },
            vision: false,
        };
        let cancel = AtomicBool::new(false);
        let found = detect(&cfg, story, 0, &cancel, false, &mut |_, _| {}).expect("the model answered");
        for l in &found.lines {
            let words: Vec<u16> = story.encode_utf16().collect();
            println!("{:>10}: {}", l.speaker, String::from_utf16_lossy(&words[l.start as usize..l.end as usize]));
        }
        println!("speakers: {:?}, not found {}", found.speakers, found.not_found);
        let said_by = |who: &str, words: &str| {
            found.lines.iter().any(|l| {
                let w: Vec<u16> = story.encode_utf16().collect();
                l.speaker.to_lowercase().contains(who) && String::from_utf16_lossy(&w[l.start as usize..l.end as usize]).contains(words)
            })
        };
        assert!(said_by("joseph", "You are late"), "Joseph says 'You are late'");
        assert!(said_by("mara", "The bus broke down"), "Mara says 'The bus broke down'");
        assert!(said_by("daniel", "You always have a story"), "Daniel says 'You always have a story'");
        assert!(found.speakers.len() >= 3, "three characters: {:?}", found.speakers);
    }
}

#[cfg(test)]
mod accent_tests {
    use super::*;

    #[test]
    fn a_language_with_evidence_is_kept_and_the_rest_is_not() {
        let reply = "```json\n{\"characters\":[\
            {\"name\":\"Hans Meier\",\"language\":\"de\",\"evidence\":\"described as the German banker\"},\
            {\"name\":\"Anna\",\"language\":\"none\",\"evidence\":\"\"},\
            {\"name\":\"Pierre\",\"language\":\"French\",\"evidence\":\"says 'mon ami' and comes from Lyon\"},\
            {\"name\":\"Gunther\",\"language\":\"de\",\"evidence\":\"\"},\
            {\"name\":\"Mac\",\"language\":\"en_gb\",\"evidence\":\"a thick Scottish burr\"},\
            {\"name\":\"Zed\",\"language\":\"klingon\",\"evidence\":\"speaks it\"},\
            {\"name\":\"Ola\",\"language\":\"sv\",\"evidence\":\"none\"}]}\n```";
        let got = accents_from_reply(reply);
        assert_eq!(got["Hans Meier"], Accent { language: "de".into(), evidence: "described as the German banker".into() });
        assert_eq!(got["Pierre"].language, "fr");
        assert_eq!(got["Mac"].language, "en-GB");
        for none in ["Anna", "Gunther", "Zed", "Ola"] {
            assert!(!got.contains_key(none), "{none} has no usable accent");
        }
    }

    #[test]
    fn broken_json_with_two_strings_for_the_evidence_is_still_read() {
        let reply = "```json\n{\n \"characters\": [\n {\n \"name\": \"Hans Meier\",\n \"language\": \"de\",\n \"evidence\": \"German banker\", \"heavy German accent\"\n },\n {\n \"name\": \"Anna\",\n \"language\": \"none\",\n \"evidence\": \"\"\n }\n ]\n}\n```";
        let got = accents_from_reply(reply);
        assert_eq!(got["Hans Meier"], Accent { language: "de".into(), evidence: "German banker".into() });
        assert!(!got.contains_key("Anna"));
    }

    #[test]
    fn a_language_whose_evidence_says_there_is_no_accent_is_dropped() {
        let reply = r#"{"characters":[{"name":"Anna","language":"en","evidence":"no accent described; speaks standard English"},{"name":"Hans","language":"de","evidence":"the German banker"}]}"#;
        let got = accents_from_reply(reply);
        assert!(!got.contains_key("Anna") && got.contains_key("Hans"), "{got:?}");
    }

    #[test]
    fn other_shapes_of_answer_and_nonsense() {
        assert_eq!(accents_from_reply("[{\"character\":\"A\",\"accent\":\"Spanish\",\"reason\":\"from Madrid\"}]")["A"].language, "es");
        assert!(accents_from_reply("I cannot tell").is_empty());
        assert!(accents_from_reply("{\"characters\":[]}").is_empty());
    }

    #[test]
    fn what_is_sent_about_a_character_is_the_text_around_the_name_and_their_own_lines() {
        let text = "Intro. Hans Meier, the German banker, came in. \"Guten Tag,\" he said. Later Hans Meier left. ".repeat(3);
        let say = "\"Guten Tag,\"";
        let start = text.find(say).unwrap();
        let (u16_start, u16_end) = (text[..start].encode_utf16().count() as i32, text[..start + say.len()].encode_utf16().count() as i32);
        let lines = vec![SpokenLine { start: u16_start, end: u16_end, speaker: "Hans Meier".into() }, SpokenLine { start: 0, end: 5, speaker: "Anna".into() }];
        let (snippets, quotes) = character_notes(&text, 0, "Hans Meier", &lines);
        assert!(!snippets.is_empty() && snippets.len() <= ACCENT_SNIPPETS);
        assert!(snippets.iter().all(|s| s.contains("Hans Meier") || s.contains("German banker")));
        assert_eq!(quotes, vec!["\"Guten Tag,\"".to_string()]);
        let request = accent_request(&text, 0, &[&SpeakerInfo { name: "Hans Meier".into(), lines: 1 }], &lines);
        assert!(request.contains("### Hans Meier") && request.contains("German banker") && request.contains("Hans Meier says: \"\"Guten Tag,\"\""));
    }

    /// Live check of the accent question against a local Ollama model
    /// (`cargo test -p scanmaster-app live_accents -- --ignored --nocapture`).
    #[test]
    #[ignore = "needs a local Ollama (set SCANMASTER_TEST_OLLAMA_MODEL, default qwen3.5:latest)"]
    fn live_accents_in_a_short_story() {
        let story = "Anna ran the little bakery on the corner, and on Mondays the German banker Hans Meier came in for his bread.\n\
\"Good morning, Hans,\" said Anna. \"The usual?\"\n\
\"Ja, the usual, please,\" said Hans in his heavy German accent. \"Und a little cake for my wife.\"\n\
Pierre, the baker's apprentice, grinned from the back room. \"Mon ami, the cake is for me!\" he called, in the soft accent of his native Lyon.\n\
\"Be quiet, Pierre,\" said Anna. \"Here you are, Hans.\"\n\
Old Tom, who had lived on the corner all his life, only nodded. \"Fine weather,\" he said.\n";
        let model = std::env::var("SCANMASTER_TEST_OLLAMA_MODEL").unwrap_or_else(|_| "qwen3.5:latest".to_string());
        let cfg = crate::ai_describe::Configured {
            provider_key: "ollama".to_string(),
            provider_name: "Ollama".to_string(),
            cfg: scanmaster_core::ai::AiProviderConfig { api_key: None, base_url: Some("http://localhost:11434".to_string()), model },
            vision: false,
        };
        let cancel = AtomicBool::new(false);
        let found = detect(&cfg, story, 0, &cancel, true, &mut |_, _| {}).expect("the model answered");
        println!("speakers: {:?}\naccents: {:?}\nerror: {:?}", found.speakers, found.accents, found.accent_error);
        let accent = |who: &str| found.accents.iter().find(|(n, _)| n.to_lowercase().contains(who)).map(|(_, a)| a.language.clone());
        assert_eq!(accent("hans").as_deref(), Some("de"), "the German banker");
        assert_eq!(accent("pierre").as_deref(), Some("fr"), "native of Lyon");
        assert_eq!(accent("anna"), None, "nothing in the text gives Anna an accent");
        assert_eq!(accent("tom"), None, "nothing in the text gives Tom an accent");
    }

    /// The accent stage alone, with the speakers given (`live_accent_stage`).
    #[test]
    #[ignore = "needs a local Ollama"]
    fn live_accent_stage() {
        let story = "Anna ran the little bakery on the corner, and on Mondays the German banker Hans Meier came in for his bread.\n\
\"Good morning, Hans,\" said Anna. \"The usual?\"\n\
\"Ja, the usual, please,\" said Hans in his heavy German accent.\n\
Pierre, the baker's apprentice, grinned from the back room. \"Mon ami, the cake is for me!\" he called, in the soft accent of his native Lyon.\n\
Old Tom, who had lived on the corner all his life, only nodded. \"Fine weather,\" he said.\n";
        let at = |s: &str| story.find(s).map(|b| story[..b].encode_utf16().count() as i32).unwrap();
        let line = |w: &str, who: &str| SpokenLine { start: at(w), end: at(w) + w.encode_utf16().count() as i32, speaker: who.to_string() };
        let lines = vec![line("\"Good morning, Hans,\"", "Anna"), line("\"Ja, the usual, please,\"", "Hans Meier"), line("\"Mon ami, the cake is for me!\"", "Pierre"), line("\"Fine weather,\"", "Old Tom")];
        let detection = Detection { speakers: speakers_of(&lines), lines, ..Default::default() };
        let model = std::env::var("SCANMASTER_TEST_OLLAMA_MODEL").unwrap_or_else(|_| "qwen3.5:latest".to_string());
        let cfg = crate::ai_describe::Configured {
            provider_key: "ollama".to_string(),
            provider_name: "Ollama".to_string(),
            cfg: scanmaster_core::ai::AiProviderConfig { api_key: None, base_url: Some("http://localhost:11434".to_string()), model },
            vision: false,
        };
        let started = std::time::Instant::now();
        let (accents, error) = detect_accents(&cfg, story, 0, &detection, &AtomicBool::new(false));
        println!("took {:?}\naccents: {accents:?}\nerror: {error:?}", started.elapsed());
        assert_eq!(accents.get("Hans Meier").map(|a| a.language.as_str()), Some("de"));
        assert_eq!(accents.get("Pierre").map(|a| a.language.as_str()), Some("fr"));
        assert!(!accents.contains_key("Anna") && !accents.contains_key("Old Tom"), "{accents:?}");
    }

    #[test]
    fn language_names_come_from_codes() {
        assert_eq!(language_name("de-DE"), "German");
        assert_eq!(language_name("nb"), "Norwegian");
        assert_eq!(language_name("xx"), "xx");
        assert_eq!(language_of("German").as_deref(), Some("de"));
        assert_eq!(language_of("None"), None);
        assert_eq!(language_of("zz-ZZ"), None);
    }
}
