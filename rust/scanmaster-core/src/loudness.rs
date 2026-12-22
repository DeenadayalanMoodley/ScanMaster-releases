//! Loudness levelling for speech: each piece of speech is brought toward the same loudness, whatever voice or
//! engine made it, so a reading does not swell and fade from sentence to sentence.
//!
//! Measured on a speech engine's own output (see `CHANGELOG.md`, 2.92.0): from one sentence to the next the loudness
//! varies by about 1.2 to 2 dB (standard deviation), up to 5 dB between the extremes, and short sentences come out
//! 1 to 2 dB quieter than long ones. There is no drift inside a long piece. So the levelling works piece by piece:
//!
//! - the loudness of a piece is measured over its speech only (the frames within 30 dB of its loudest; the silence
//!   and the quiet breaths do not count), as the RMS in dB below full scale;
//! - the gain that brings it to the target is limited (at most 9 dB down and 6 dB up), is taken only in part for a
//!   short piece (a single word or letter says little about the voice) and leaves a piece of less than a quarter of
//!   a second of speech alone;
//! - a piece's gain differs from the one before by at most 3 dB, and is reached over 40 ms, so the level never jumps;
//! - the gain never takes the peak above -1 dBFS, so nothing is clipped; no sample is ever pushed past that.

/// The loudness every piece is brought to: the speech RMS, dB relative to full scale.
pub const TARGET_DB: f32 = -20.0;
/// How far below a piece's loudest frame a frame still counts as speech.
const GATE_DB: f32 = 30.0;
/// Frames below this are never speech, however quiet the piece is.
const FLOOR_DB: f32 = -60.0;
const FRAME_SECONDS: f32 = 0.02;
const MAX_DOWN_DB: f32 = 9.0;
const MAX_UP_DB: f32 = 6.0;
/// The most one piece's gain may differ from the previous one's.
const MAX_STEP_DB: f32 = 3.0;
/// Speech shorter than this is left as it is.
const MIN_SPEECH_SECONDS: f32 = 0.25;
/// Speech this long or longer takes the whole gain; shorter takes a part of it.
const FULL_SPEECH_SECONDS: f32 = 1.5;
const RAMP_SECONDS: f32 = 0.04;
/// The highest peak after levelling (-1 dBFS).
const CEILING: f32 = 0.891;

/// What a piece of speech measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    /// RMS over the speech frames, dB relative to full scale.
    pub speech_db: f32,
    /// How much speech there is.
    pub speech_seconds: f32,
    /// The highest sample, 0 to 1.
    pub peak: f32,
}

/// The loudness of `pcm` (mono) over its speech, or `None` when it has none (silence).
pub fn measure(pcm: &[f32], sample_rate: u32) -> Option<Measure> {
    let n = ((sample_rate as f32 * FRAME_SECONDS) as usize).max(1);
    let frames: Vec<f32> = pcm.chunks(n).filter(|c| c.len() == n).map(|c| c.iter().map(|s| s * s).sum::<f32>() / n as f32).collect();
    let loudest = frames.iter().copied().fold(0.0f32, f32::max);
    if loudest <= 0.0 {
        return None;
    }
    let to_db = |power: f32| 10.0 * power.max(1e-12).log10();
    let gate = (to_db(loudest) - GATE_DB).max(FLOOR_DB);
    let speech: Vec<f32> = frames.iter().copied().filter(|p| to_db(*p) >= gate).collect();
    if speech.is_empty() {
        return None;
    }
    let mean = speech.iter().sum::<f32>() / speech.len() as f32;
    Some(Measure {
        speech_db: to_db(mean),
        speech_seconds: speech.len() as f32 * FRAME_SECONDS,
        peak: pcm.iter().fold(0.0f32, |m, s| m.max(s.abs())),
    })
}

/// Brings one piece after another to the target loudness; remembers the gain it gave the last, so the next does
/// not differ much from it.
#[derive(Debug, Clone)]
pub struct Leveler {
    target_db: f32,
    last_gain_db: Option<f32>,
}

impl Default for Leveler {
    fn default() -> Self {
        Self::new()
    }
}

impl Leveler {
    pub fn new() -> Self {
        Self { target_db: TARGET_DB, last_gain_db: None }
    }

    /// The gain, dB, `pcm` would be given (without applying it; the state is not changed).
    pub fn gain_for(&self, pcm: &[f32], sample_rate: u32) -> f32 {
        let Some(m) = measure(pcm, sample_rate) else { return self.last_gain_db.unwrap_or(0.0) };
        if m.speech_seconds < MIN_SPEECH_SECONDS {
            return self.last_gain_db.unwrap_or(0.0);
        }
        let weight = (m.speech_seconds / FULL_SPEECH_SECONDS).clamp(0.3, 1.0);
        let mut gain = ((self.target_db - m.speech_db) * weight).clamp(-MAX_DOWN_DB, MAX_UP_DB);
        if let Some(last) = self.last_gain_db {
            gain = gain.clamp(last - MAX_STEP_DB, last + MAX_STEP_DB);
        }
        if m.peak > 0.0 {
            // Never above the ceiling, even if that leaves the piece quieter than the target.
            gain = gain.min(20.0 * (CEILING / m.peak).log10());
        }
        gain
    }

    /// Levels `pcm` (mono) in place.
    pub fn level(&mut self, pcm: &mut [f32], sample_rate: u32) {
        let Some(m) = measure(pcm, sample_rate) else { return };
        if m.speech_seconds < MIN_SPEECH_SECONDS {
            return;
        }
        let gain_db = self.gain_for(pcm, sample_rate);
        let from = 10f32.powf(self.last_gain_db.unwrap_or(gain_db) / 20.0);
        let to = 10f32.powf(gain_db / 20.0);
        let ramp = ((sample_rate as f32 * RAMP_SECONDS) as usize).max(1);
        for (i, s) in pcm.iter_mut().enumerate() {
            let g = if i < ramp { from + (to - from) * (i as f32 / ramp as f32) } else { to };
            *s = (*s * g).clamp(-CEILING, CEILING);
        }
        self.last_gain_db = Some(gain_db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 24000;

    /// A burst of "speech" (a few tones with a syllable-like beat) at about `rms_db`, `seconds` long.
    fn speech(rms_db: f32, seconds: f32) -> Vec<f32> {
        let n = (SR as f32 * seconds) as usize;
        let mut v: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR as f32;
                let beat = 0.6 + 0.4 * (t * 2.0 * std::f32::consts::PI * 4.0).sin();
                beat * ((t * 2.0 * std::f32::consts::PI * 180.0).sin() + 0.5 * (t * 2.0 * std::f32::consts::PI * 540.0).sin())
            })
            .collect();
        let m = measure(&v, SR).unwrap();
        let g = 10f32.powf((rms_db - m.speech_db) / 20.0);
        v.iter_mut().for_each(|s| *s *= g);
        v
    }

    #[test]
    fn a_quiet_piece_is_raised_and_a_loud_one_lowered_toward_the_target() {
        let mut quiet = speech(-26.0, 3.0);
        let mut loud = speech(-14.0, 3.0);
        Leveler::new().level(&mut quiet, SR);
        Leveler::new().level(&mut loud, SR);
        assert!((measure(&quiet, SR).unwrap().speech_db - TARGET_DB).abs() < 0.5);
        assert!((measure(&loud, SR).unwrap().speech_db - TARGET_DB).abs() < 0.5);
    }

    #[test]
    fn silence_between_the_words_does_not_change_the_gain() {
        let talk = speech(-24.0, 2.0);
        let mut spaced = talk.clone();
        spaced.extend(std::iter::repeat_n(0.0, SR as usize * 3));
        spaced.extend(talk.clone());
        let a = Leveler::new().gain_for(&talk, SR);
        let b = Leveler::new().gain_for(&spaced, SR);
        assert!((a - b).abs() < 0.6, "{a} vs {b}");
    }

    #[test]
    fn nothing_is_ever_pushed_past_the_ceiling() {
        // A quiet piece with one sharp peak would be raised past full scale by its loudness alone.
        let mut v = speech(-30.0, 2.0);
        v[1000] = 0.8;
        Leveler::new().level(&mut v, SR);
        assert!(v.iter().all(|s| s.abs() <= CEILING + 1e-6));
    }

    #[test]
    fn a_word_or_a_click_is_left_alone_and_silence_stays_silent() {
        let mut word = speech(-35.0, 0.2);
        let before = word.clone();
        Leveler::new().level(&mut word, SR);
        assert_eq!(word, before);
        let mut silence = vec![0.0f32; SR as usize];
        Leveler::new().level(&mut silence, SR);
        assert!(silence.iter().all(|s| *s == 0.0));
        assert!(measure(&silence, SR).is_none());
    }

    #[test]
    fn a_short_piece_takes_only_part_of_the_gain() {
        let short = speech(-30.0, 0.5);
        let long = speech(-30.0, 3.0);
        let g_short = Leveler::new().gain_for(&short, SR);
        let g_long = Leveler::new().gain_for(&long, SR);
        assert!(g_short > 0.0 && g_short < g_long, "{g_short} {g_long}");
    }

    #[test]
    fn the_gain_never_jumps_more_than_three_decibels_from_one_piece_to_the_next() {
        let mut leveler = Leveler::new();
        let mut gains = Vec::new();
        for db in [-20.0, -32.0, -12.0, -30.0, -18.0] {
            let mut p = speech(db, 2.0);
            leveler.level(&mut p, SR);
            gains.push(leveler.last_gain_db.unwrap());
        }
        assert!(gains.windows(2).all(|w| (w[1] - w[0]).abs() <= MAX_STEP_DB + 1e-4), "{gains:?}");
        assert!(gains.iter().all(|g| *g >= -MAX_DOWN_DB && *g <= MAX_UP_DB));
    }

    #[test]
    fn the_start_of_a_piece_moves_smoothly_from_the_previous_gain() {
        let mut leveler = Leveler::new();
        leveler.level(&mut speech(-22.0, 2.0), SR); // a gain of about +2
        let mut next = speech(-17.0, 2.0); // wants about -3 (5 dB lower, within the 3 dB step: -1)
        let orig = next.clone();
        leveler.level(&mut next, SR);
        let ratio = |i: usize| if orig[i].abs() > 0.01 { next[i] / orig[i] } else { f32::NAN };
        let start = (0..40).map(ratio).find(|r| !r.is_nan()).unwrap();
        let end = (5000..5100).map(ratio).find(|r| !r.is_nan()).unwrap();
        assert!((start - end).abs() > 0.0 && (start - end).abs() < 1.0);
    }

    #[test]
    fn the_spread_between_sentences_shrinks() {
        // The measured spread of one engine's sentences: 1.2 to 2 dB standard deviation.
        let levels = [-23.0, -19.5, -21.5, -24.4, -19.3, -22.0, -20.1, -23.8, -19.9, -21.0];
        let mut leveler = Leveler::new();
        let after: Vec<f32> = levels
            .iter()
            .map(|db| {
                let mut p = speech(*db, 2.5);
                leveler.level(&mut p, SR);
                measure(&p, SR).unwrap().speech_db
            })
            .collect();
        let sd = |v: &[f32]| {
            let m = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
        };
        assert!(sd(&after) < sd(&levels) * 0.6, "{} -> {}", sd(&levels), sd(&after));
    }
}
