//! Kokoro: text to audio, from sentences to the model's calls. Shared by ScanMaster and the Kokoro engine
//! program (`scanmaster-kokoro-host`), which includes this file, so both speak identically.
//! Only needs `crate::kokoro_inference`, nothing else of the application.

#![allow(dead_code)]

use scanmaster_core::speech_text::{sentences, trim_silence};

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
