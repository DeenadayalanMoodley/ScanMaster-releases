//! Where each word of a spoken text is in its audio, for voices that do not say so themselves (the
//! word-by-word highlighting while reading, which helps people who follow the text as it is read).
//!
//! The audio is cut into stretches of speech at its audible pauses; the text is cut into clauses at its
//! punctuation (a comma, a full stop, a dash...). The two are matched up (when the numbers differ, the
//! weakest pauses or the quietest punctuation are given up first), and inside each stretch the words are
//! spread by their length in syllables. It is an estimate, close enough to follow along with; a voice that
//! reports real word timing should be used instead of it.

/// `(sample index, UTF-16 offset in the text)` of each word, in order, as the speech manager wants them.
pub type Words = Vec<(usize, u32)>;

/// How strongly a mark of punctuation breaks the speech (a comma 1, a colon or semicolon 2, an end of sentence 3).
fn strength(c: char) -> u8 {
    match c {
        '.' | '!' | '?' | '…' | '。' | '！' | '？' | '؟' | '।' | '\n' => 3,
        ';' | ':' | '—' | '–' | '；' | '：' => 2,
        ',' | '、' | '，' | '،' | '(' | ')' => 1,
        _ => 0,
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}')
}

struct Word {
    /// UTF-16 offset of the first letter.
    start: u32,
    /// Roughly how many syllables it takes to say.
    weight: f32,
    /// How strongly the punctuation right after it breaks the speech (0 when none).
    pause_after: u8,
}

/// A word's weight: its vowel groups (each is about a syllable), at least one; a character of a script written
/// without spaces counts as one syllable.
fn weight(word: &str) -> f32 {
    if word.chars().all(is_cjk) {
        return word.chars().count().max(1) as f32;
    }
    if word.chars().all(|c| c.is_ascii_digit()) {
        return (word.len() as f32 * 0.8).max(1.0);
    }
    const VOWELS: &str = "aeiouyàáâãäåæèéêëìíîïòóôõöøùúûüýœāēīōūаеёиоуыэюяіїєαεηιουωάέήίόύώ";
    let mut groups = 0;
    let mut in_vowel = false;
    for c in word.chars() {
        let vowel = c.to_lowercase().any(|l| VOWELS.contains(l));
        if vowel && !in_vowel {
            groups += 1;
        }
        in_vowel = vowel;
    }
    // Scripts whose vowels are not among those letters (Arabic, Hindi...): about one syllable in 2.5 letters.
    let letters = word.chars().filter(|c| c.is_alphanumeric()).count();
    if groups == 0 {
        return (letters as f32 / 2.5).max(1.0);
    }
    groups as f32
}

/// The words of `text` with their positions, weights and the break after each.
fn words_of(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut units = 0u32;
    let mut current = String::new();
    let mut current_start = 0u32;
    let mut flush = |current: &mut String, start: u32, out: &mut Vec<Word>| {
        if !current.is_empty() {
            out.push(Word { start, weight: weight(current), pause_after: 0 });
            current.clear();
        }
    };
    for c in text.chars() {
        let len = c.len_utf16() as u32;
        if is_cjk(c) {
            // Each character of such a script is a word of its own.
            flush(&mut current, current_start, &mut out);
            out.push(Word { start: units, weight: 1.0, pause_after: 0 });
        } else if c.is_alphanumeric() || ((c == '\'' || c == '’' || c == '-' || c == '.') && !current.is_empty() && c != '.') {
            if current.is_empty() {
                current_start = units;
            }
            current.push(c);
        } else {
            flush(&mut current, current_start, &mut out);
            let s = strength(c);
            if s > 0 {
                if let Some(last) = out.last_mut() {
                    last.pause_after = last.pause_after.max(s);
                }
            }
        }
        units += len;
    }
    flush(&mut current, current_start, &mut out);
    out
}

/// Stretches of speech in the audio, as `(start, end)` sample indexes: the sound is split at silences of at
/// least `min_gap` samples (the quiet is relative to the loudest part, so a quiet voice works too).
fn speech_stretches(pcm: &[f32], rate: u32) -> Vec<(usize, usize)> {
    let win = (rate as usize / 100).max(1); // 10 ms
    let env: Vec<f32> = pcm.chunks(win).map(|w| (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32).sqrt()).collect();
    let peak = env.iter().cloned().fold(0.0f32, f32::max);
    if peak <= 1e-4 {
        return Vec::new();
    }
    let threshold = peak * 0.03; // 30 dB below the loudest
    let loud: Vec<bool> = env.iter().map(|&e| e > threshold).collect();
    let Some(first) = loud.iter().position(|&l| l) else { return Vec::new() };
    let last = loud.iter().rposition(|&l| l).unwrap();
    let min_gap_windows = 12; // 120 ms of quiet is a pause
    let mut stretches = Vec::new();
    let mut start = first;
    let mut quiet = 0;
    for i in first..=last {
        if loud[i] {
            if quiet >= min_gap_windows {
                start = i;
            }
            quiet = 0;
        } else {
            quiet += 1;
            if quiet == min_gap_windows {
                stretches.push((start, i + 1 - min_gap_windows));
            }
        }
    }
    stretches.push((start, last + 1));
    stretches.into_iter().map(|(a, b)| (a * win, (b * win).min(pcm.len()))).filter(|(a, b)| b > a).collect()
}

/// The word positions of `text` spoken in `pcm` (mono, `rate` Hz), estimated.
pub fn estimate(text: &str, pcm: &[f32], rate: u32) -> Words {
    let words = words_of(text);
    if words.is_empty() || pcm.is_empty() {
        return Vec::new();
    }
    let mut stretches = speech_stretches(pcm, rate);
    if stretches.is_empty() {
        return Vec::new();
    }
    // The words in clauses: a clause ends at a word followed by punctuation that breaks the speech.
    let mut clauses: Vec<(usize, usize, u8)> = Vec::new(); // (first word, one past the last word, strength of the break after)
    let mut from = 0;
    for (i, w) in words.iter().enumerate() {
        if w.pause_after > 0 || i + 1 == words.len() {
            clauses.push((from, i + 1, w.pause_after));
            from = i + 1;
        }
    }
    // Make the two lists the same length. Fewer stretches than clauses: some break was not audible, so the
    // weakest (then the shortest) clause is joined to the next. More stretches: the stretches with the shortest
    // gap between them are joined.
    while stretches.len() < clauses.len() && clauses.len() > 1 {
        let weight_of = |c: &(usize, usize, u8)| words[c.0..c.1].iter().map(|w| w.weight).sum::<f32>();
        let (weakest, _) = clauses[..clauses.len() - 1]
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 .2, weight_of(a.1)).partial_cmp(&(b.1 .2, weight_of(b.1))).unwrap_or(std::cmp::Ordering::Equal))
            .unwrap();
        let next = clauses.remove(weakest + 1);
        clauses[weakest].1 = next.1;
        clauses[weakest].2 = next.2;
    }
    while stretches.len() > clauses.len() && stretches.len() > 1 {
        let (closest, _) = stretches.windows(2).enumerate().map(|(i, w)| (i, w[1].0 - w[0].1)).min_by_key(|&(_, gap)| gap).unwrap();
        let next = stretches.remove(closest + 1);
        stretches[closest].1 = next.1;
    }
    let mut out: Words = Vec::with_capacity(words.len());
    for (clause, stretch) in clauses.iter().zip(&stretches) {
        let list = &words[clause.0..clause.1];
        let total: f32 = list.iter().map(|w| w.weight).sum();
        let span = (stretch.1 - stretch.0) as f32;
        let mut done = 0.0;
        for w in list {
            out.push((stretch.0 + (span * done / total) as usize, w.start));
            done += w.weight;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    /// Speech made of bursts of tone (one per syllable) and silences: `(syllables, pause after in ms)` per clause.
    /// Returns the audio and the sample where each clause's speech starts.
    fn speech(clauses: &[(usize, u32)]) -> (Vec<f32>, Vec<usize>) {
        let mut pcm = vec![0.0f32; RATE as usize / 5];
        let mut starts = Vec::new();
        for &(syllables, pause) in clauses {
            starts.push(pcm.len());
            for _ in 0..syllables {
                for i in 0..(RATE as usize * 18 / 100) {
                    let t = i as f32 / RATE as f32;
                    let env = (std::f32::consts::PI * i as f32 / (RATE as f32 * 0.18)).sin();
                    pcm.push(env * 0.5 * (2.0 * std::f32::consts::PI * 180.0 * t).sin());
                }
                pcm.extend(std::iter::repeat(0.0).take(RATE as usize * 2 / 100));
            }
            pcm.extend(std::iter::repeat(0.0).take(RATE as usize * pause as usize / 1000));
        }
        pcm.extend(std::iter::repeat(0.0).take(RATE as usize / 5));
        (pcm, starts)
    }

    #[test]
    fn words_are_found_with_their_utf16_offsets_and_breaks() {
        let w = words_of("Hello, wide 😀 world. It's fine");
        let starts: Vec<u32> = w.iter().map(|w| w.start).collect();
        assert_eq!(starts, vec![0, 7, 15, 22, 27], "the emoji is not a word, and counts as two units");
        assert_eq!(w[0].pause_after, 1);
        assert_eq!(w[2].pause_after, 3);
        assert_eq!(w[1].pause_after, 0);
    }

    #[test]
    fn syllables_are_counted_by_vowel_groups() {
        assert_eq!(weight("cat"), 1.0);
        assert_eq!(weight("banana"), 3.0);
        assert_eq!(weight("queue"), 1.0);
        assert!(weight("rhythm") >= 1.0);
        assert_eq!(weight("2026"), 3.2);
        assert_eq!(weight("日本語"), 3.0);
    }

    #[test]
    fn each_clause_starts_where_its_speech_starts() {
        // "One two three, four five." -- 4 syllables, a pause, 3 syllables.
        let (pcm, starts) = speech(&[(4, 400), (3, 0)]);
        let words = estimate("One two three, four five.", &pcm, RATE);
        assert_eq!(words.len(), 5);
        let tolerance = RATE as usize / 25; // 40 ms
        assert!(words[0].0.abs_diff(starts[0]) < tolerance, "first word at {} not {}", words[0].0, starts[0]);
        assert!(words[3].0.abs_diff(starts[1]) < tolerance, "the clause after the comma at {} not {}", words[3].0, starts[1]);
        assert!(words.windows(2).all(|w| w[0].0 <= w[1].0), "in order");
        assert_eq!(words.iter().map(|w| w.1).collect::<Vec<_>>(), vec![0, 4, 8, 15, 20]);
    }

    #[test]
    fn a_comma_that_was_not_spoken_as_a_pause_is_given_up() {
        // The text has a comma, the audio has no pause there: one stretch, the words spread over it by length.
        let (pcm, starts) = speech(&[(6, 0)]);
        let words = estimate("one two, three four five six", &pcm, RATE);
        assert_eq!(words.len(), 6);
        assert!(words[0].0.abs_diff(starts[0]) < 200);
        assert!(words[5].0 > words[2].0 && words[5].0 < pcm.len());
    }

    #[test]
    fn an_extra_pause_in_the_audio_is_joined_to_its_neighbour() {
        let (pcm, _) = speech(&[(2, 300), (2, 300), (2, 0)]);
        let words = estimate("one two three four five six", &pcm, RATE);
        assert_eq!(words.len(), 6);
        assert!(words.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn silence_or_no_words_give_nothing() {
        assert!(estimate("hello", &vec![0.0; 24000], RATE).is_empty());
        assert!(estimate("   ", &vec![0.5; 24000], RATE).is_empty());
        assert!(estimate("hello", &[], RATE).is_empty());
    }
}
