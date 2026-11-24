//! Text helpers for speech: sentence splitting (UTF-16 positions, as the editor counts), slicing by those
//! positions, and trimming the silence an engine puts around an utterance. Shared by ScanMaster and the engine
//! programs.

/// Splits `text` into `(start_utf16, end_utf16, ends_paragraph)` chunks
/// at sentence boundaries (`.`/`!`/`?` followed by whitespace or
/// end-of-text) and paragraph boundaries (`\r`/`\n`, matching this
/// module's own "paragraph = the RichEdit `\r`-delimited unit"
/// approximation - see this file's own top-level doc comment). Offsets
/// are UTF-16 code-unit positions, matching every other position this
/// module tracks (`utf16_slice`, `speak_one_segment`'s `base_offset`).
pub fn split_into_pause_chunks(text: &str) -> Vec<(i32, i32, bool)> {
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
pub fn utf16_slice(s: &str, start_u16: i32, end_u16: i32) -> String {
    let units: Vec<u16> = s
        .encode_utf16()
        .skip(start_u16.max(0) as usize)
        .take((end_u16 - start_u16).max(0) as usize)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Drops the silence an engine puts before and after an utterance (keeping
/// a short natural edge), shifting word positions to match.
pub fn trim_silence(pcm: Vec<f32>, rate: u32, words: Vec<(usize, u32)>) -> (Vec<f32>, Vec<(usize, u32)>) {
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
pub fn sentences(text: &str) -> Vec<String> {
    split_into_pause_chunks(text)
        .into_iter()
        .map(|(s, e, _)| utf16_slice(text, s, e).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

