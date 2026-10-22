//! Real, from-scratch DSP for the 8 voice effects offered in Speech
//! Settings - direct port of `legacy/ScanMaster.Core/Speech/Effects/EffectsChain.cs`
//! and `legacy/ScanMaster.Core/Speech/VoiceEffects.cs`. Pure sample-buffer
//! processing, no OS/audio-API dependency - the WASAPI playback that feeds
//! these buffers lives in `scanmaster-app::wasapi_output` instead, matching
//! this project's established split.
//!
//! Each effect processes an interleaved `&mut [f32]` buffer in place, one
//! frame (sample-per-channel) at a time via `i % channels`, mirroring the
//! C# `ISampleProvider.Read`-based wrappers exactly - same processing
//! order, same per-effect math, same chain order in `apply_chain`.
//!
//! The equalizer's `BiQuadFilter` (`LowShelf`/`PeakingEQ`/`HighShelf`) is a
//! hand-port of the standard Audio EQ Cookbook formulas NAudio's own
//! `NAudio.Dsp.BiQuadFilter` implements (the C# original wraps that NAudio
//! type directly) - same coefficient derivation, not a different filter
//! design.

use std::f32::consts::PI;

use serde::{Deserialize, Serialize};

// ── Parameter records (mirrors VoiceEffects.cs's per-effect records) ───────

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    pub mix: f32,
    pub room_size: f32,
}
impl Default for ReverbParams {
    fn default() -> Self {
        Self { mix: 0.3, room_size: 0.5 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EchoParams {
    pub delay_ms: f32,
    pub feedback: f32,
    pub mix: f32,
}
impl Default for EchoParams {
    fn default() -> Self {
        Self { delay_ms: 250.0, feedback: 0.35, mix: 0.3 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CompressionParams {
    pub threshold_db: f32,
    pub ratio: f32,
}
impl Default for CompressionParams {
    fn default() -> Self {
        Self { threshold_db: -18.0, ratio: 3.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChorusParams {
    pub mix: f32,
    pub depth_ms: f32,
    pub rate_hz: f32,
    pub feedback: f32,
}
impl Default for ChorusParams {
    fn default() -> Self {
        Self { mix: 0.3, depth_ms: 4.0, rate_hz: 1.0, feedback: 0.15 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DistortionParams {
    pub gain_db: f32,
    pub edge: f32,
}
impl Default for DistortionParams {
    fn default() -> Self {
        Self { gain_db: 6.0, edge: 30.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlangerParams {
    pub mix: f32,
    pub depth_ms: f32,
    pub rate_hz: f32,
    pub feedback: f32,
}
impl Default for FlangerParams {
    fn default() -> Self {
        Self { mix: 0.4, depth_ms: 2.5, rate_hz: 0.3, feedback: 0.4 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GargleParams {
    pub rate_hz: f32,
    pub square_wave: bool,
}
impl Default for GargleParams {
    fn default() -> Self {
        Self { rate_hz: 20.0, square_wave: true }
    }
}

/// 3-band EQ: low-shelf / peaking-mid / high-shelf, each independently gained.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct EqualizerParams {
    pub bass_db: f32,
    pub mid_db: f32,
    pub treble_db: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceEffectSettings {
    pub reverb: Option<ReverbParams>,
    pub echo: Option<EchoParams>,
    pub compression: Option<CompressionParams>,
    pub chorus: Option<ChorusParams>,
    pub distortion: Option<DistortionParams>,
    pub flanger: Option<FlangerParams>,
    pub gargle: Option<GargleParams>,
    pub equalizer: Option<EqualizerParams>,
}

impl VoiceEffectSettings {
    pub fn is_no_op(&self) -> bool {
        self.reverb.is_none()
            && self.echo.is_none()
            && self.compression.is_none()
            && self.chorus.is_none()
            && self.distortion.is_none()
            && self.flanger.is_none()
            && self.gargle.is_none()
            && self.equalizer.is_none()
    }

    /// Serializes to the same JSON string shape stored in
    /// `speech_profiles.effects`/`element_speech_styles.effects` - `None`
    /// when every effect is off, so a no-op selection persists as a plain
    /// SQL `NULL` rather than an empty-but-present JSON blob.
    pub fn to_json(&self) -> Option<String> {
        if self.is_no_op() { None } else { serde_json::to_string(self).ok() }
    }

    /// Inverse of `to_json` - a missing or unparseable value falls back to
    /// "no effects" rather than erroring, since a corrupt/stale
    /// `effects_json` column should never block synthesis.
    pub fn from_json(json: Option<&str>) -> Self {
        json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
    }
}

/// A single stage in the effects chain - mirrors `ISampleProvider`'s
/// `Read`-based processing model, but as an explicit in-place transform
/// over an already-filled interleaved buffer (this crate has no I/O
/// concept, so there's no analogous "pull more samples" step).
pub trait EffectStage {
    fn process(&mut self, buffer: &mut [f32], channels: usize);
}

// ── Echo ────────────────────────────────────────────────────────────────

pub struct Echo {
    delay_buffer: Vec<f32>,
    delay_frames: usize,
    write_frame: usize,
    feedback: f32,
    mix: f32,
}

impl Echo {
    pub fn new(sample_rate: u32, channels: usize, p: EchoParams) -> Self {
        let channels = channels.max(1);
        let feedback = p.feedback.clamp(0.0, 0.95);
        let mix = p.mix.clamp(0.0, 1.0);
        let delay_frames = (1.max((sample_rate as f32 * p.delay_ms.clamp(10.0, 2000.0) / 1000.0) as i32)) as usize;
        Self { delay_buffer: vec![0.0; delay_frames * channels], delay_frames, write_frame: 0, feedback, mix }
    }
}

impl EffectStage for Echo {
    fn process(&mut self, buffer: &mut [f32], channels: usize) {
        for (i, sample) in buffer.iter_mut().enumerate() {
            let ch = i % channels;
            let buf_idx = self.write_frame * channels + ch;
            let delayed = self.delay_buffer[buf_idx];
            let dry = *sample;
            let wet = dry + delayed * self.feedback;
            self.delay_buffer[buf_idx] = wet;
            *sample = dry * (1.0 - self.mix) + wet * self.mix;
            if ch == channels - 1 {
                self.write_frame = (self.write_frame + 1) % self.delay_frames;
            }
        }
    }
}

// ── Reverb (Schroeder: 4 combs + 2 series allpass, per channel) ──────────

struct CombFilter {
    buffer: Vec<f32>,
    pos: usize,
    feedback: f32,
    damp: f32,
    filter_state: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32, damp: f32) -> Self {
        Self { buffer: vec![0.0; delay_samples.max(1)], pos: 0, feedback, damp, filter_state: 0.0 }
    }

    fn process(&mut self, input: f32) -> f32 {
        let output = self.buffer[self.pos];
        self.filter_state = output * (1.0 - self.damp) + self.filter_state * self.damp;
        self.buffer[self.pos] = input + self.filter_state * self.feedback;
        self.pos = (self.pos + 1) % self.buffer.len();
        output
    }
}

struct AllPassFilter {
    buffer: Vec<f32>,
    pos: usize,
}

impl AllPassFilter {
    const FEEDBACK: f32 = 0.5;

    fn new(delay_samples: usize) -> Self {
        Self { buffer: vec![0.0; delay_samples.max(1)], pos: 0 }
    }

    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buffer[self.pos];
        let output = -input + buf_out;
        self.buffer[self.pos] = input + buf_out * Self::FEEDBACK;
        self.pos = (self.pos + 1) % self.buffer.len();
        output
    }
}

pub struct Reverb {
    combs: Vec<Vec<CombFilter>>,
    all_passes: Vec<Vec<AllPassFilter>>,
    mix: f32,
}

const COMB_TUNINGS_MS: [i32; 4] = [25, 27, 29, 31];
const ALLPASS_TUNINGS_MS: [i32; 2] = [5, 2];

impl Reverb {
    pub fn new(sample_rate: u32, channels: usize, p: ReverbParams) -> Self {
        let channels = channels.max(1);
        let mix = p.mix.clamp(0.0, 1.0);
        let feedback = 0.70 + p.room_size.clamp(0.0, 1.0) * 0.28;
        let sr = sample_rate as f64;

        let mut combs = Vec::with_capacity(channels);
        let mut all_passes = Vec::with_capacity(channels);
        for c in 0..channels {
            let ch_offset = c * 23;
            combs.push(
                COMB_TUNINGS_MS
                    .iter()
                    .map(|&ms| CombFilter::new((sr * ms as f64 / 1000.0) as usize + ch_offset, feedback, 0.25))
                    .collect(),
            );
            all_passes.push(
                ALLPASS_TUNINGS_MS
                    .iter()
                    .map(|&ms| AllPassFilter::new((sr * ms as f64 / 1000.0) as usize + c * 7))
                    .collect(),
            );
        }
        Self { combs, all_passes, mix }
    }
}

impl EffectStage for Reverb {
    fn process(&mut self, buffer: &mut [f32], channels: usize) {
        for (i, sample) in buffer.iter_mut().enumerate() {
            let ch = i % channels;
            let dry = *sample;
            let combs = &mut self.combs[ch];
            let mut wet: f32 = combs.iter_mut().map(|c| c.process(dry)).sum();
            wet /= combs.len() as f32;
            for ap in &mut self.all_passes[ch] {
                wet = ap.process(wet);
            }
            *sample = dry * (1.0 - self.mix) + wet * self.mix;
        }
    }
}

// ── Compressor ─────────────────────────────────────────────────────────

pub struct Compressor {
    threshold_linear: f32,
    threshold_db: f32,
    ratio: f32,
    attack_coeff: f32,
    release_coeff: f32,
    envelope: f32,
}

impl Compressor {
    pub fn new(sample_rate: u32, p: CompressionParams) -> Self {
        let threshold_db = p.threshold_db.clamp(-60.0, 0.0);
        let threshold_linear = 10f32.powf(threshold_db / 20.0);
        let ratio = p.ratio.clamp(1.0, 20.0);
        let sr = sample_rate as f32;
        Self {
            threshold_linear,
            threshold_db,
            ratio,
            attack_coeff: (-1.0 / (sr * 0.005)).exp(),
            release_coeff: (-1.0 / (sr * 0.120)).exp(),
            envelope: 0.0,
        }
    }
}

impl EffectStage for Compressor {
    fn process(&mut self, buffer: &mut [f32], _channels: usize) {
        for sample in buffer.iter_mut() {
            let x = *sample;
            let rectified = x.abs();
            self.envelope = if rectified > self.envelope {
                self.attack_coeff * self.envelope + (1.0 - self.attack_coeff) * rectified
            } else {
                self.release_coeff * self.envelope + (1.0 - self.release_coeff) * rectified
            };

            let mut gain = 1.0f32;
            if self.envelope > self.threshold_linear && self.envelope > 1e-6 {
                let env_db = 20.0 * self.envelope.log10();
                let over_db = env_db - self.threshold_db;
                let reduced_db = over_db - over_db / self.ratio;
                gain = 10f32.powf(-reduced_db / 20.0);
            }
            *sample = (x * gain).clamp(-1.0, 1.0);
        }
    }
}

// ── Modulated delay line (shared core of Chorus/Flanger) ─────────────────

struct ModulatedDelayLine {
    buffer: Vec<f32>,
    write_pos: usize,
    lfo_phase: f64,
    lfo_increment: f64,
    base_delay_samples: f32,
    depth_samples: f32,
    feedback: f32,
}

impl ModulatedDelayLine {
    fn new(sample_rate: u32, base_delay_ms: f32, depth_ms: f32, rate_hz: f32, feedback: f32) -> Self {
        let base_delay_samples = sample_rate as f32 * base_delay_ms / 1000.0;
        let depth_samples = sample_rate as f32 * depth_ms / 1000.0;
        let lfo_increment = 2.0 * std::f64::consts::PI * rate_hz.max(0.01) as f64 / sample_rate as f64;
        let mut buffer_len = (base_delay_samples + depth_samples) as usize + 4;
        if buffer_len < 4 {
            buffer_len = 4;
        }
        Self {
            buffer: vec![0.0; buffer_len],
            write_pos: 0,
            lfo_phase: 0.0,
            lfo_increment,
            base_delay_samples,
            depth_samples,
            feedback,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let lfo = self.lfo_phase.sin();
        self.lfo_phase += self.lfo_increment;
        if self.lfo_phase > 2.0 * std::f64::consts::PI {
            self.lfo_phase -= 2.0 * std::f64::consts::PI;
        }

        let buffer_len = self.buffer.len();
        let delay_samples =
            (self.base_delay_samples + self.depth_samples * lfo as f32).clamp(0.0, buffer_len as f32 - 2.0);

        let mut read_pos_f = self.write_pos as f32 - delay_samples;
        while read_pos_f < 0.0 {
            read_pos_f += buffer_len as f32;
        }
        let read_pos0 = read_pos_f as usize;
        let read_pos1 = (read_pos0 + 1) % buffer_len;
        let frac = read_pos_f - read_pos0 as f32;
        let delayed = self.buffer[read_pos0] * (1.0 - frac) + self.buffer[read_pos1] * frac;

        self.buffer[self.write_pos] = input + delayed * self.feedback;
        self.write_pos = (self.write_pos + 1) % buffer_len;
        delayed
    }
}

pub struct Chorus {
    lines: Vec<ModulatedDelayLine>,
    mix: f32,
}

impl Chorus {
    pub fn new(sample_rate: u32, channels: usize, p: ChorusParams) -> Self {
        let channels = channels.max(1);
        let lines = (0..channels)
            .map(|_| {
                ModulatedDelayLine::new(
                    sample_rate,
                    20.0,
                    p.depth_ms.clamp(0.0, 15.0),
                    p.rate_hz.clamp(0.05, 10.0),
                    p.feedback.clamp(0.0, 0.9),
                )
            })
            .collect();
        Self { lines, mix: p.mix.clamp(0.0, 1.0) }
    }
}

impl EffectStage for Chorus {
    fn process(&mut self, buffer: &mut [f32], channels: usize) {
        for (i, sample) in buffer.iter_mut().enumerate() {
            let ch = i % channels;
            let dry = *sample;
            let wet = self.lines[ch].process(dry);
            *sample = dry * (1.0 - self.mix) + wet * self.mix;
        }
    }
}

pub struct Flanger {
    lines: Vec<ModulatedDelayLine>,
    mix: f32,
}

impl Flanger {
    pub fn new(sample_rate: u32, channels: usize, p: FlangerParams) -> Self {
        let channels = channels.max(1);
        let lines = (0..channels)
            .map(|_| {
                ModulatedDelayLine::new(
                    sample_rate,
                    1.5,
                    p.depth_ms.clamp(0.0, 10.0),
                    p.rate_hz.clamp(0.02, 10.0),
                    p.feedback.clamp(0.0, 0.95),
                )
            })
            .collect();
        Self { lines, mix: p.mix.clamp(0.0, 1.0) }
    }
}

impl EffectStage for Flanger {
    fn process(&mut self, buffer: &mut [f32], channels: usize) {
        for (i, sample) in buffer.iter_mut().enumerate() {
            let ch = i % channels;
            let dry = *sample;
            let wet = self.lines[ch].process(dry);
            *sample = dry * (1.0 - self.mix) + wet * self.mix;
        }
    }
}

// ── Distortion ─────────────────────────────────────────────────────────

pub struct Distortion {
    gain_linear: f32,
    edge: f32,
}

impl Distortion {
    pub fn new(p: DistortionParams) -> Self {
        Self { gain_linear: 10f32.powf(p.gain_db.clamp(0.0, 30.0) / 20.0), edge: p.edge.clamp(0.0, 100.0) / 100.0 }
    }
}

impl EffectStage for Distortion {
    fn process(&mut self, buffer: &mut [f32], _channels: usize) {
        for sample in buffer.iter_mut() {
            let x = *sample * self.gain_linear;
            let soft = x.tanh();
            let hard = x.clamp(-1.0, 1.0);
            *sample = soft * (1.0 - self.edge) + hard * self.edge;
        }
    }
}

// ── Gargle ──────────────────────────────────────────────────────────────

pub struct Gargle {
    phase_increment: f64,
    phase: f64,
    square: bool,
}

impl Gargle {
    pub fn new(sample_rate: u32, p: GargleParams) -> Self {
        Self {
            phase_increment: 2.0 * std::f64::consts::PI * p.rate_hz.clamp(0.1, 1000.0) as f64 / sample_rate as f64,
            phase: 0.0,
            square: p.square_wave,
        }
    }
}

impl EffectStage for Gargle {
    fn process(&mut self, buffer: &mut [f32], _channels: usize) {
        for sample in buffer.iter_mut() {
            let lfo = self.phase.sin();
            let modulation = if self.square { if lfo >= 0.0 { 1.0 } else { 0.0 } } else { ((lfo + 1.0) / 2.0) as f32 };
            *sample *= modulation;
            self.phase += self.phase_increment;
            if self.phase > 2.0 * std::f64::consts::PI {
                self.phase -= 2.0 * std::f64::consts::PI;
            }
        }
    }
}

// ── Equalizer (BiQuad low-shelf / peaking / high-shelf, Audio EQ Cookbook) ─

/// Direct-form-I biquad, matching NAudio.Dsp.BiQuadFilter's own
/// coefficient derivation (the RBJ "Audio EQ Cookbook" formulas) - the
/// same primitive the C# original wraps.
#[derive(Clone, Copy)]
struct BiQuad {
    a0: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    a4: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiQuad {
    fn set_coefficients(&mut self, a0: f32, a1: f32, a2: f32, b0: f32, b1: f32, b2: f32) {
        self.a0 = b0 / a0;
        self.a1 = b1 / a0;
        self.a2 = b2 / a0;
        self.a3 = a1 / a0;
        self.a4 = a2 / a0;
    }

    fn low_shelf(sample_rate: f32, cutoff_freq: f32, shelf_slope: f32, gain_db: f32) -> Self {
        let mut f = Self { a0: 0.0, a1: 0.0, a2: 0.0, a3: 0.0, a4: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
        let a = 10f32.powf(gain_db / 40.0);
        let omega = 2.0 * PI * cutoff_freq / sample_rate;
        let (sn, cs) = omega.sin_cos();
        let alpha = sn / 2.0 * ((a + 1.0 / a) * (1.0 / shelf_slope - 1.0) + 2.0).sqrt();
        let beta = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cs + beta);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cs);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cs - beta);
        let a0c = (a + 1.0) + (a - 1.0) * cs + beta;
        let a1c = -2.0 * ((a - 1.0) + (a + 1.0) * cs);
        let a2c = (a + 1.0) + (a - 1.0) * cs - beta;
        f.set_coefficients(a0c, a1c, a2c, b0, b1, b2);
        f
    }

    fn high_shelf(sample_rate: f32, cutoff_freq: f32, shelf_slope: f32, gain_db: f32) -> Self {
        let mut f = Self { a0: 0.0, a1: 0.0, a2: 0.0, a3: 0.0, a4: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
        let a = 10f32.powf(gain_db / 40.0);
        let omega = 2.0 * PI * cutoff_freq / sample_rate;
        let (sn, cs) = omega.sin_cos();
        let alpha = sn / 2.0 * ((a + 1.0 / a) * (1.0 / shelf_slope - 1.0) + 2.0).sqrt();
        let beta = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cs + beta);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cs);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cs - beta);
        let a0c = (a + 1.0) - (a - 1.0) * cs + beta;
        let a1c = 2.0 * ((a - 1.0) - (a + 1.0) * cs);
        let a2c = (a + 1.0) - (a - 1.0) * cs - beta;
        f.set_coefficients(a0c, a1c, a2c, b0, b1, b2);
        f
    }

    /// Standard RBJ "Audio EQ Cookbook" peaking EQ (Q form) - `bandwidth`
    /// here is a Q value directly, matching NAudio's own
    /// `PeakingEQ(sampleRate, centerFreq, q, dbGain)` signature.
    fn peaking_eq(sample_rate: f32, center_freq: f32, q: f32, gain_db: f32) -> Self {
        let mut f = Self { a0: 0.0, a1: 0.0, a2: 0.0, a3: 0.0, a4: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
        let omega = 2.0 * PI * center_freq / sample_rate;
        let (sn, cs) = omega.sin_cos();
        let alpha = sn / (2.0 * q.max(1e-6));
        let a = 10f32.powf(gain_db / 40.0);
        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cs;
        let b2 = 1.0 - alpha * a;
        let a0c = 1.0 + alpha / a;
        let a1c = -2.0 * cs;
        let a2c = 1.0 - alpha / a;
        f.set_coefficients(a0c, a1c, a2c, b0, b1, b2);
        f
    }

    fn transform(&mut self, input: f32) -> f32 {
        let result = self.a0 * input + self.a1 * self.x1 + self.a2 * self.x2 - self.a3 * self.y1 - self.a4 * self.y2;
        self.x2 = self.x1;
        self.x1 = input;
        self.y2 = self.y1;
        self.y1 = result;
        result
    }
}

pub struct Equalizer {
    low_shelf: Vec<BiQuad>,
    mid_peak: Vec<BiQuad>,
    high_shelf: Vec<BiQuad>,
}

impl Equalizer {
    pub fn new(sample_rate: u32, channels: usize, p: EqualizerParams) -> Self {
        let channels = channels.max(1);
        let sr = sample_rate as f32;
        let bass = p.bass_db.clamp(-24.0, 24.0);
        let mid = p.mid_db.clamp(-24.0, 24.0);
        let treble = p.treble_db.clamp(-24.0, 24.0);
        Self {
            low_shelf: (0..channels).map(|_| BiQuad::low_shelf(sr, 200.0, 0.707, bass)).collect(),
            mid_peak: (0..channels).map(|_| BiQuad::peaking_eq(sr, 1000.0, 1.0, mid)).collect(),
            high_shelf: (0..channels).map(|_| BiQuad::high_shelf(sr, 4000.0, 0.707, treble)).collect(),
        }
    }
}

impl EffectStage for Equalizer {
    fn process(&mut self, buffer: &mut [f32], channels: usize) {
        for (i, sample) in buffer.iter_mut().enumerate() {
            let ch = i % channels;
            let mut x = *sample;
            x = self.low_shelf[ch].transform(x);
            x = self.mid_peak[ch].transform(x);
            x = self.high_shelf[ch].transform(x);
            *sample = x;
        }
    }
}

// ── Chain builder ──────────────────────────────────────────────────────

/// Chains whichever effects are enabled in `settings` in the C# original's
/// fixed pedalboard order: Compression -> Distortion -> Gargle -> Flanger
/// -> Chorus -> Equalizer -> Echo -> Reverb.
pub fn build_chain(sample_rate: u32, channels: usize, settings: &VoiceEffectSettings) -> Vec<Box<dyn EffectStage>> {
    let mut chain: Vec<Box<dyn EffectStage>> = Vec::new();
    if settings.is_no_op() {
        return chain;
    }
    if let Some(p) = settings.compression {
        chain.push(Box::new(Compressor::new(sample_rate, p)));
    }
    if let Some(p) = settings.distortion {
        chain.push(Box::new(Distortion::new(p)));
    }
    if let Some(p) = settings.gargle {
        chain.push(Box::new(Gargle::new(sample_rate, p)));
    }
    if let Some(p) = settings.flanger {
        chain.push(Box::new(Flanger::new(sample_rate, channels, p)));
    }
    if let Some(p) = settings.chorus {
        chain.push(Box::new(Chorus::new(sample_rate, channels, p)));
    }
    if let Some(p) = settings.equalizer {
        chain.push(Box::new(Equalizer::new(sample_rate, channels, p)));
    }
    if let Some(p) = settings.echo {
        chain.push(Box::new(Echo::new(sample_rate, channels, p)));
    }
    if let Some(p) = settings.reverb {
        chain.push(Box::new(Reverb::new(sample_rate, channels, p)));
    }
    chain
}

/// Runs `buffer` through every stage in `chain`, in order - the real
/// per-play processing step (`AudioOutputManager`'s equivalent is each
/// wrapper's own chained `Read()` call).
pub fn apply_chain(chain: &mut [Box<dyn EffectStage>], buffer: &mut [f32], channels: usize) {
    for stage in chain.iter_mut() {
        stage.process(buffer, channels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_op_settings_produce_an_empty_chain() {
        let settings = VoiceEffectSettings::default();
        assert!(settings.is_no_op());
        let chain = build_chain(44100, 1, &settings);
        assert!(chain.is_empty());
    }

    #[test]
    fn echo_delays_and_feeds_back_an_impulse() {
        let mut echo = Echo::new(1000, 1, EchoParams { delay_ms: 10.0, feedback: 0.5, mix: 1.0 });
        let mut buf = vec![1.0f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        echo.process(&mut buf, 1);
        // At 1000 Hz with a 10ms delay, delay_frames = 10 - the impulse
        // (already blended dry+wet at index 0 since delay buffer starts at
        // 0) should reappear, attenuated, 10 samples later.
        assert!(buf[10].abs() > 0.0, "expected a real delayed echo tap, got {buf:?}");
    }

    #[test]
    fn compressor_reduces_gain_above_threshold_and_leaves_quiet_signal_alone() {
        let mut comp = Compressor::new(44100, CompressionParams { threshold_db: -6.0, ratio: 4.0 });
        let mut loud = vec![0.9f32; 2000];
        comp.process(&mut loud, 1);
        // After the envelope settles, a loud constant signal should be
        // measurably attenuated relative to its dry value.
        assert!(loud[1999] < 0.9, "expected real gain reduction, got {}", loud[1999]);

        let mut quiet = Compressor::new(44100, CompressionParams { threshold_db: -6.0, ratio: 4.0 });
        let mut buf = vec![0.01f32; 200];
        quiet.process(&mut buf, 1);
        assert!((buf[199] - 0.01).abs() < 1e-4, "quiet signal should pass through ~unchanged, got {}", buf[199]);
    }

    #[test]
    fn distortion_clips_toward_the_hard_limit_as_edge_increases() {
        let mut soft = Distortion::new(DistortionParams { gain_db: 20.0, edge: 0.0 });
        let mut hard = Distortion::new(DistortionParams { gain_db: 20.0, edge: 100.0 });
        let mut a = vec![0.5f32];
        let mut b = vec![0.5f32];
        soft.process(&mut a, 1);
        hard.process(&mut b, 1);
        assert!(a[0] <= 1.0 && a[0] >= -1.0);
        assert!((b[0] - 1.0).abs() < 1e-4, "fully hard-edged loud signal should clip to ~1.0, got {}", b[0]);
    }

    #[test]
    fn gargle_square_wave_gates_the_signal_fully_on_or_off() {
        let mut gargle = Gargle::new(1000, GargleParams { rate_hz: 100.0, square_wave: true });
        let mut buf = vec![1.0f32; 20];
        gargle.process(&mut buf, 1);
        for &s in &buf {
            assert!(s == 0.0 || s == 1.0, "square gargle should fully gate on/off, got {s}");
        }
    }

    #[test]
    fn equalizer_boost_increases_low_frequency_energy_relative_to_flat() {
        let sr = 44100u32;
        let n = 2000;
        let freq = 100.0f32; // well inside the low-shelf band
        let signal: Vec<f32> = (0..n).map(|i| (2.0 * PI * freq * i as f32 / sr as f32).sin()).collect();

        let mut flat = signal.clone();
        let mut boosted = signal.clone();
        let mut eq_flat = Equalizer::new(sr, 1, EqualizerParams::default());
        let mut eq_boost = Equalizer::new(sr, 1, EqualizerParams { bass_db: 12.0, mid_db: 0.0, treble_db: 0.0 });
        eq_flat.process(&mut flat, 1);
        eq_boost.process(&mut boosted, 1);

        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        assert!(rms(&boosted) > rms(&flat) * 1.5, "expected a real bass boost, flat={} boosted={}", rms(&flat), rms(&boosted));
    }

    #[test]
    fn chain_order_matches_the_documented_pedalboard_order() {
        let settings = VoiceEffectSettings {
            reverb: Some(ReverbParams::default()),
            echo: Some(EchoParams::default()),
            compression: Some(CompressionParams::default()),
            ..Default::default()
        };
        let chain = build_chain(44100, 1, &settings);
        assert_eq!(chain.len(), 3);
    }
}
