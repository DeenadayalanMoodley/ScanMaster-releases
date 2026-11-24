//! Kokoro: text to audio, from sentences to the model's calls. Shared by ScanMaster and the Kokoro engine
//! program (`scanmaster-kokoro-host`), which includes this file, so both speak identically.
//! Only needs `crate::kokoro_inference`, nothing else of the application.

#![allow(dead_code)]

/// Splits `text` into `(start_utf16, end_utf16, ends_paragraph)` chunks
/// at sentence boundaries (`.`/`!`/`?` followed by whitespace or
/// end-of-text) and paragraph boundaries (`\r`/`\n`, matching this
/// module's own "paragraph = the RichEdit `\r`-delimited unit"
/// approximation - see this file's own top-level doc comment). Offsets
/// are UTF-16 code-unit positions, matching every other position this
/// module tracks (`utf16_slice`, `speak_one_segment`'s `base_offset`).
pub(crate) fn split_into_pause_chunks(text: &str) -> Vec<(i32, i32, bool)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut chunks: Vec<(i32, i32, bool)> = Vec::new();
    let mut chunk_start = 0usize;
    let mut i = 0usize;
    while i < units.len() {
        let ch = char::from_u32(units[i] as u32).unwrap_or(' ');
        if ch == '\r' || ch == '\n' {
            if i > chunk_start {
                chunks.push((chunk_start as i32, i as i32, true));
            } else if let Some(last) = chunks.last_mut() {
                last.2 = true;
            }
            let mut j = i + 1;
            while j < units.len() && matches!(char::from_u32(units[j] as u32).unwrap_or(' '), '\r' | '\n') {
                j += 1;
            }
            chunk_start = j;
            i = j;
            continue;
        }
        let next_is_space = units.get(i + 1).map(|&u| u == b' ' as u16 || u == b'\t' as u16).unwrap_or(true);
        // Full-width sentence ends (Chinese, Japanese, Hindi) need no space after them.
        if matches!(ch, '。' | '！' | '？' | '।') || (matches!(ch, '.' | '!' | '?') && next_is_space) {
            let end = i + 1;
            chunks.push((chunk_start as i32, end as i32, false));
            chunk_start = end;
        }
        i += 1;
    }
    if chunk_start < units.len() {
        chunks.push((chunk_start as i32, units.len() as i32, false));
    }
    chunks
}

/// `rel_start`/`rel_end` (from `get_paragraph_style_ranges`, TOM
/// character offsets) are UTF-16 code-unit positions, not UTF-8 byte
/// offsets - Rust `String` slicing needs the latter, so this walks
/// `encode_utf16()` to find the matching UTF-8 byte range rather than
/// slicing `full_text` directly (which would panic or silently
/// misalign on any non-ASCII text).
pub(crate) fn utf16_slice(s: &str, start_u16: i32, end_u16: i32) -> String {
    let units: Vec<u16> = s
        .encode_utf16()
        .skip(start_u16.max(0) as usize)
        .take((end_u16 - start_u16).max(0) as usize)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Drops the silence an engine puts before and after an utterance (keeping
/// a short natural edge), shifting word positions to match.
pub(crate) fn trim_silence(pcm: Vec<f32>, rate: u32, words: Vec<(usize, u32)>) -> (Vec<f32>, Vec<(usize, u32)>) {
    const THRESHOLD: f32 = 0.004;
    let Some(first) = pcm.iter().position(|s| s.abs() > THRESHOLD) else { return (pcm, words) };
    let last = pcm.iter().rposition(|s| s.abs() > THRESHOLD).unwrap_or(pcm.len() - 1);
    let keep_lead = rate as usize / 50; // 20 ms
    let keep_tail = rate as usize / 10; // 100 ms
    let start = first.saturating_sub(keep_lead);
    let end = (last + keep_tail).min(pcm.len());
    let words = words.into_iter().map(|(sample, pos)| (sample.saturating_sub(start), pos)).collect();
    (pcm[start..end].to_vec(), words)
}

/// The sentences of `text`, trimmed, without empty ones.
pub(crate) fn sentences(text: &str) -> Vec<String> {
    split_into_pause_chunks(text)
        .into_iter()
        .map(|(s, e, _)| utf16_slice(text, s, e).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Kokoro's phonemes for `text` in pieces it can take in one call (at most
/// 510 phonemes): split at the comma, semicolon, colon or dash nearest the
/// middle, or else between the words nearest the middle, until each fits.
pub(crate) fn kokoro_phoneme_pieces(g2p: &scanmaster_core::kokoro::KokoroPhonemizer, text: &str) -> Vec<String> {
    const MAX: usize = 500;
    let phonemes = g2p.phonemize(text);
    if phonemes.chars().count() <= MAX {
        return vec![phonemes];
    }
    let mid = text.len() / 2;
    let cut_after = |pred: &dyn Fn(char) -> bool| {
        text.char_indices()
            .filter(|&(_, c)| pred(c))
            .map(|(i, c)| i + c.len_utf8())
            .filter(|&i| !text[..i].trim().is_empty() && !text[i..].trim().is_empty())
            .min_by_key(|&i| i.abs_diff(mid))
    };
    let cut = cut_after(&|c| matches!(c, ',' | ';' | ':' | '–' | '—' | '，' | '；' | '：' | '、'))
        .or_else(|| cut_after(&|c| c.is_whitespace()))
        // Chinese has no spaces: cut between two characters near the middle.
        .or_else(|| cut_after(&|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c)));
    match cut {
        Some(i) => {
            let mut out = kokoro_phoneme_pieces(g2p, text[..i].trim());
            out.extend(kokoro_phoneme_pieces(g2p, text[i..].trim()));
            out
        }
        None => vec![phonemes],
    }
}


/// Speaks `text` with the loaded model: a sentence at a time, as Piper does. Kokoro takes at most 510
/// phonemes per call and used to cut a longer paragraph off there. A sentence that is still too long is split
/// at a comma (or between words) near its middle. Every call comes back with about 0.3 s of silence before the
/// speech and 0.5 s after it, so that is trimmed and the pieces joined with a short gap inside a sentence and
/// a normal one between sentences - 0.8 s of silence at each join was heard as a pause in the middle of the
/// sentence. `speed` is 1.0 for normal. Returns 24 kHz mono audio.
pub(crate) fn speak(
    inference: &mut crate::kokoro_inference::KokoroInference,
    phonemizer: &scanmaster_core::kokoro::KokoroPhonemizer,
    voice_id: &str,
    text: &str,
    speed: f32,
) -> Result<(Vec<f32>, u32), String> {
    const RATE: u32 = crate::kokoro_inference::SAMPLE_RATE;
    let mut pcm = Vec::new();
    let sentences = sentences(text);
    for (i, sentence) in sentences.iter().enumerate() {
        let pieces = kokoro_phoneme_pieces(phonemizer, sentence);
        for (j, phonemes) in pieces.iter().enumerate() {
            let piece = inference.synthesize(phonemes, scanmaster_core::kokoro::language::Lang::model_voice(voice_id), speed)?;
            pcm.extend(trim_silence(piece, RATE, Vec::new()).0);
            let gap = if j + 1 < pieces.len() {
                0.12
            } else if i + 1 < sentences.len() {
                0.25
            } else {
                0.1
            };
            pcm.extend(std::iter::repeat_n(0.0f32, (gap * RATE as f64) as usize));
        }
    }
    Ok((pcm, RATE))
}
