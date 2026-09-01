"""Real, from-scratch DSP for the 8 voice effects offered in Speech
Settings - direct algorithmic port of `ScanMaster.Core/Speech/Effects/
EffectsChain.cs`'s own Reverb, Echo, Compression, Chorus, Distortion,
Flanger, Gargle, and 3-band Equalizer.

Real, deliberate simplification vs. the C# original, not a narrowing:
the C# version is a chain of `ISampleProvider` wrappers, each pulling a
block at a time from upstream, because NAudio's whole playback pipeline
is itself a streaming pull-based graph. This port's own TTS pipeline
(`sapi5_output.py`'s `speak_to_device`) already buffers an entire
utterance's PCM into one in-memory array before playback starts (a real,
separately-flagged scope boundary from that module's own doc comment) -
so every effect here is instead a plain function taking a full 1-D
`float32` numpy array (samples in [-1, 1]) and returning the processed
array. Same real math as the C# original (feedback delay lines, comb/
allpass reverb, envelope-follower compression, modulated-delay chorus/
flanger, waveshaping distortion, LFO amplitude-modulated gargle, and a
3-band shelf/peaking EQ via `scipy.signal`'s biquad filters in place of
NAudio's `BiQuadFilter`), just applied to a known-length buffer instead
of an unbounded stream - no wrapper classes, no per-block state needed
since numpy vectorizes each effect's per-sample recurrence with a plain
Python loop over the (already short, one-utterance-long) buffer where a
true IIR recurrence is unavoidable (echo/reverb/chorus/flanger/gargle/
compression all have a feedback term, so can't be vectorized away - the
EQ's biquads are the only stage `scipy.signal.lfilter` can vectorize).
"""

from __future__ import annotations

import math
from typing import Optional

import numpy as np

from scanmaster_app.voice_effects import VoiceEffectSettings


def apply_echo(samples: np.ndarray, sample_rate: int, delay_ms: float, feedback: float, mix: float) -> np.ndarray:
    feedback = max(0.0, min(0.95, feedback))
    mix = max(0.0, min(1.0, mix))
    delay_frames = max(1, int(sample_rate * max(10.0, min(2000.0, delay_ms)) / 1000.0))
    delay_buffer = np.zeros(delay_frames, dtype=np.float32)
    out = np.empty_like(samples)
    write_frame = 0
    for i in range(len(samples)):
        dry = samples[i]
        delayed = delay_buffer[write_frame]
        wet = dry + delayed * feedback
        delay_buffer[write_frame] = wet
        out[i] = dry * (1.0 - mix) + wet * mix
        write_frame = (write_frame + 1) % delay_frames
    return out


class _CombFilter:
    """One feedback comb filter with a one-pole damping filter in the
    feedback path - the core building block of a Schroeder/Freeverb-style
    reverberator."""

    def __init__(self, delay_samples: int, feedback: float, damp: float):
        self._buffer = np.zeros(max(1, delay_samples), dtype=np.float32)
        self._pos = 0
        self._feedback = feedback
        self._damp = damp
        self._filter_state = 0.0

    def process(self, x: float) -> float:
        output = self._buffer[self._pos]
        self._filter_state = output * (1 - self._damp) + self._filter_state * self._damp
        self._buffer[self._pos] = x + self._filter_state * self._feedback
        self._pos = (self._pos + 1) % len(self._buffer)
        return output


class _AllPassFilter:
    """Diffuses the comb filters' output into a smoother tail without
    changing the overall frequency response."""

    _FEEDBACK = 0.5

    def __init__(self, delay_samples: int):
        self._buffer = np.zeros(max(1, delay_samples), dtype=np.float32)
        self._pos = 0

    def process(self, x: float) -> float:
        buf_out = self._buffer[self._pos]
        output = -x + buf_out
        self._buffer[self._pos] = x + buf_out * self._FEEDBACK
        self._pos = (self._pos + 1) % len(self._buffer)
        return output


_COMB_TUNINGS_MS = (25, 27, 29, 31)
_ALLPASS_TUNINGS_MS = (5, 2)


def apply_reverb(samples: np.ndarray, sample_rate: int, mix: float, room_size: float) -> np.ndarray:
    """Classic Schroeder reverberator: 4 parallel comb filters summed,
    then fed through 2 series allpass filters, blended with the dry
    signal - matches the C# original's own mono channel (channel offset
    0) exactly, since this port's TTS engines all produce mono."""
    mix = max(0.0, min(1.0, mix))
    feedback = 0.70 + max(0.0, min(1.0, room_size)) * 0.28  # 0.70..0.98
    combs = [_CombFilter(int(sample_rate * ms / 1000.0), feedback, 0.25) for ms in _COMB_TUNINGS_MS]
    allpasses = [_AllPassFilter(int(sample_rate * ms / 1000.0)) for ms in _ALLPASS_TUNINGS_MS]

    out = np.empty_like(samples)
    for i in range(len(samples)):
        dry = samples[i]
        wet = sum(c.process(dry) for c in combs) / len(combs)
        for ap in allpasses:
            wet = ap.process(wet)
        out[i] = dry * (1.0 - mix) + wet * mix
    return out


def apply_compression(samples: np.ndarray, sample_rate: int, threshold_db: float, ratio: float) -> np.ndarray:
    """Feed-forward dynamic-range compressor with a one-pole envelope
    follower (~5ms attack / ~120ms release) and hard-knee gain reduction
    above the threshold."""
    threshold_db = max(-60.0, min(0.0, threshold_db))
    threshold_linear = 10 ** (threshold_db / 20.0)
    ratio = max(1.0, min(20.0, ratio))
    attack_coeff = math.exp(-1.0 / (sample_rate * 0.005))
    release_coeff = math.exp(-1.0 / (sample_rate * 0.120))

    out = np.empty_like(samples)
    envelope = 0.0
    for i in range(len(samples)):
        x = samples[i]
        rectified = abs(x)
        if rectified > envelope:
            envelope = attack_coeff * envelope + (1 - attack_coeff) * rectified
        else:
            envelope = release_coeff * envelope + (1 - release_coeff) * rectified

        gain = 1.0
        if envelope > threshold_linear and envelope > 1e-6:
            env_db = 20.0 * math.log10(envelope)
            over_db = env_db - threshold_db
            reduced_db = over_db - over_db / ratio
            gain = 10 ** (-reduced_db / 20.0)
        out[i] = max(-1.0, min(1.0, x * gain))
    return out


class _ModulatedDelayLine:
    """A single feedback delay line whose length oscillates sinusoidally
    (an LFO modulating read position) - the shared core algorithm behind
    both Chorus and Flanger. Linear-interpolated fractional read avoids
    zipper noise as the LFO sweeps."""

    def __init__(self, sample_rate: int, base_delay_ms: float, depth_ms: float, rate_hz: float, feedback: float):
        self._base_delay_samples = sample_rate * base_delay_ms / 1000.0
        self._depth_samples = sample_rate * depth_ms / 1000.0
        self._feedback = feedback
        self._lfo_increment = 2 * math.pi * max(0.01, rate_hz) / sample_rate
        self._lfo_phase = 0.0
        buffer_len = int(self._base_delay_samples + self._depth_samples) + 4
        self._buffer_len = max(4, buffer_len)
        self._buffer = np.zeros(self._buffer_len, dtype=np.float32)
        self._write_pos = 0

    def process(self, x: float) -> float:
        lfo = math.sin(self._lfo_phase)
        self._lfo_phase += self._lfo_increment
        if self._lfo_phase > 2 * math.pi:
            self._lfo_phase -= 2 * math.pi

        delay_samples = max(0.0, min(self._buffer_len - 2, self._base_delay_samples + self._depth_samples * lfo))

        read_pos_f = self._write_pos - delay_samples
        while read_pos_f < 0:
            read_pos_f += self._buffer_len
        read_pos0 = int(read_pos_f)
        read_pos1 = (read_pos0 + 1) % self._buffer_len
        frac = read_pos_f - read_pos0
        delayed = self._buffer[read_pos0] * (1 - frac) + self._buffer[read_pos1] * frac

        self._buffer[self._write_pos] = x + delayed * self._feedback
        self._write_pos = (self._write_pos + 1) % self._buffer_len
        return delayed


def apply_chorus(samples: np.ndarray, sample_rate: int, mix: float, depth_ms: float, rate_hz: float, feedback: float) -> np.ndarray:
    """A modulated delay line with a longer base delay (~20ms) and gentle
    depth/feedback - thickens the voice without an obvious sweep."""
    mix = max(0.0, min(1.0, mix))
    line = _ModulatedDelayLine(
        sample_rate, base_delay_ms=20.0, depth_ms=max(0.0, min(15.0, depth_ms)),
        rate_hz=max(0.05, min(10.0, rate_hz)), feedback=max(0.0, min(0.9, feedback)),
    )
    out = np.empty_like(samples)
    for i in range(len(samples)):
        dry = samples[i]
        wet = line.process(dry)
        out[i] = dry * (1 - mix) + wet * mix
    return out


def apply_flanger(samples: np.ndarray, sample_rate: int, mix: float, depth_ms: float, rate_hz: float, feedback: float) -> np.ndarray:
    """The same modulated delay line as Chorus, with a much shorter base
    delay (~1.5ms) and typically higher feedback - the short delay
    produces the characteristic "jet plane" comb-filtering sweep."""
    mix = max(0.0, min(1.0, mix))
    line = _ModulatedDelayLine(
        sample_rate, base_delay_ms=1.5, depth_ms=max(0.0, min(10.0, depth_ms)),
        rate_hz=max(0.02, min(10.0, rate_hz)), feedback=max(0.0, min(0.95, feedback)),
    )
    out = np.empty_like(samples)
    for i in range(len(samples)):
        dry = samples[i]
        wet = line.process(dry)
        out[i] = dry * (1 - mix) + wet * mix
    return out


def apply_distortion(samples: np.ndarray, gain_db: float, edge: float) -> np.ndarray:
    """Gain-driven waveshaping, blending a soft tanh clip (Edge=0) with a
    hard clip (Edge=100)."""
    gain_linear = 10 ** (max(0.0, min(30.0, gain_db)) / 20.0)
    edge_frac = max(0.0, min(100.0, edge)) / 100.0
    x = samples * gain_linear
    soft = np.tanh(x)
    hard = np.clip(x, -1.0, 1.0)
    return (soft * (1 - edge_frac) + hard * edge_frac).astype(samples.dtype)


def apply_gargle(samples: np.ndarray, sample_rate: int, rate_hz: float, square_wave: bool) -> np.ndarray:
    """Amplitude-modulates the signal with a low-frequency oscillator
    (triangle/sine or square wave), matching the classic DirectX "Gargle"
    effect's own two parameters - produces a warbling/robotic sound."""
    rate_hz = max(0.1, min(1000.0, rate_hz))
    n = len(samples)
    t = np.arange(n, dtype=np.float64)
    phase = 2 * np.pi * rate_hz * t / sample_rate
    lfo = np.sin(phase)
    if square_wave:
        mod = np.where(lfo >= 0, 1.0, 0.0)
    else:
        mod = (lfo + 1.0) / 2.0
    return (samples * mod.astype(np.float32)).astype(samples.dtype)


def _biquad_transform(samples: np.ndarray, b, a) -> np.ndarray:
    """Direct Form I biquad, sample by sample - the exact same recurrence
    `NAudio.Dsp.BiQuadFilter.Transform` implements per-sample, avoiding a
    new `scipy` dependency (this module ships inside the LibreOffice
    extension bundle, where every added dependency is real install
    weight) purely for a 2nd-order filter this port can hand-roll
    directly from the coefficients already computed below."""
    b0, b1, b2 = b
    _, a1, a2 = a  # a0 already normalized to 1.0 by the coefficient functions
    out = np.empty_like(samples, dtype=np.float64)
    x1 = x2 = y1 = y2 = 0.0
    for i in range(len(samples)):
        x0 = samples[i]
        y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2
        out[i] = y0
        x2, x1 = x1, x0
        y2, y1 = y1, y0
    return out


def apply_equalizer(samples: np.ndarray, sample_rate: int, bass_db: float, mid_db: float, treble_db: float) -> np.ndarray:
    """3-band equalizer (low-shelf / peaking-mid / high-shelf) via hand-
    rolled RBJ biquad filters - fixed band centres (200Hz/1kHz/4kHz)
    matching the C# original's own `NAudio.Dsp.BiQuadFilter`-based
    3-knob tone control exactly, not a full parametric EQ."""
    out = samples.astype(np.float64)
    out = _biquad_transform(out, *_low_shelf_coeffs(sample_rate, 200.0, 0.707, max(-24.0, min(24.0, bass_db))))
    out = _biquad_transform(out, *_peaking_eq_coeffs(sample_rate, 1000.0, 1.0, max(-24.0, min(24.0, mid_db))))
    out = _biquad_transform(out, *_high_shelf_coeffs(sample_rate, 4000.0, 0.707, max(-24.0, min(24.0, treble_db))))
    return out.astype(samples.dtype)


# RBJ Audio EQ Cookbook biquad coefficient formulas - the same standard
# reference NAudio's own `BiQuadFilter.LowShelf/PeakingEQ/HighShelf`
# implement (confirmed via the C# original's own doc comment naming
# those exact NAudio methods).


def _low_shelf_coeffs(sample_rate: float, freq: float, q: float, gain_db: float):
    a = 10 ** (gain_db / 40.0)
    w0 = 2 * math.pi * freq / sample_rate
    cos_w0, sin_w0 = math.cos(w0), math.sin(w0)
    alpha = sin_w0 / (2 * q)
    sqrt_a = math.sqrt(a)

    b0 = a * ((a + 1) - (a - 1) * cos_w0 + 2 * sqrt_a * alpha)
    b1 = 2 * a * ((a - 1) - (a + 1) * cos_w0)
    b2 = a * ((a + 1) - (a - 1) * cos_w0 - 2 * sqrt_a * alpha)
    a0 = (a + 1) + (a - 1) * cos_w0 + 2 * sqrt_a * alpha
    a1 = -2 * ((a - 1) + (a + 1) * cos_w0)
    a2 = (a + 1) + (a - 1) * cos_w0 - 2 * sqrt_a * alpha
    return np.array([b0, b1, b2]) / a0, np.array([1.0, a1 / a0, a2 / a0])


def _high_shelf_coeffs(sample_rate: float, freq: float, q: float, gain_db: float):
    a = 10 ** (gain_db / 40.0)
    w0 = 2 * math.pi * freq / sample_rate
    cos_w0, sin_w0 = math.cos(w0), math.sin(w0)
    alpha = sin_w0 / (2 * q)
    sqrt_a = math.sqrt(a)

    b0 = a * ((a + 1) + (a - 1) * cos_w0 + 2 * sqrt_a * alpha)
    b1 = -2 * a * ((a - 1) + (a + 1) * cos_w0)
    b2 = a * ((a + 1) + (a - 1) * cos_w0 - 2 * sqrt_a * alpha)
    a0 = (a + 1) - (a - 1) * cos_w0 + 2 * sqrt_a * alpha
    a1 = 2 * ((a - 1) - (a + 1) * cos_w0)
    a2 = (a + 1) - (a - 1) * cos_w0 - 2 * sqrt_a * alpha
    return np.array([b0, b1, b2]) / a0, np.array([1.0, a1 / a0, a2 / a0])


def _peaking_eq_coeffs(sample_rate: float, freq: float, q: float, gain_db: float):
    a = 10 ** (gain_db / 40.0)
    w0 = 2 * math.pi * freq / sample_rate
    cos_w0, sin_w0 = math.cos(w0), math.sin(w0)
    alpha = sin_w0 / (2 * q)

    b0 = 1 + alpha * a
    b1 = -2 * cos_w0
    b2 = 1 - alpha * a
    a0 = 1 + alpha / a
    a1 = -2 * cos_w0
    a2 = 1 - alpha / a
    return np.array([b0, b1, b2]) / a0, np.array([1.0, a1 / a0, a2 / a0])


# ── Chain ────────────────────────────────────────────────────────────────

# Fixed pedalboard-style order matching EffectsChainBuilder.Apply exactly:
# Compression -> Distortion -> Gargle -> Flanger -> Chorus -> Equalizer ->
# Echo -> Reverb (dynamics/character effects first, tone shaping next,
# time-based ambience last so delay/reverb tails carry the fully-shaped
# signal rather than a raw one).


def apply_effects_chain(samples: np.ndarray, sample_rate: int, settings: Optional[VoiceEffectSettings]) -> np.ndarray:
    """Applies whichever effects are enabled in `settings` to a 1-D
    `float32` array of samples in [-1, 1], in the C# original's own fixed
    order. Returns `samples` unchanged when `settings` is `None` or a
    no-op - no allocation, matching `EffectsChainBuilder.Apply`'s own
    early-return."""
    if settings is None or settings.is_no_op:
        return samples

    out = samples
    if settings.compression_enabled and settings.compression is not None:
        p = settings.compression
        out = apply_compression(out, sample_rate, p.ThresholdDb, p.Ratio)

    if settings.distortion_enabled and settings.distortion is not None:
        p = settings.distortion
        out = apply_distortion(out, p.GainDb, p.Edge)

    if settings.gargle_enabled and settings.gargle is not None:
        p = settings.gargle
        out = apply_gargle(out, sample_rate, p.RateHz, p.SquareWave)

    if settings.flanger_enabled and settings.flanger is not None:
        p = settings.flanger
        out = apply_flanger(out, sample_rate, p.Mix, p.DepthMs, p.RateHz, p.Feedback)

    if settings.chorus_enabled and settings.chorus is not None:
        p = settings.chorus
        out = apply_chorus(out, sample_rate, p.Mix, p.DepthMs, p.RateHz, p.Feedback)

    if settings.equalizer_enabled and settings.equalizer is not None:
        p = settings.equalizer
        out = apply_equalizer(out, sample_rate, p.BassDb, p.MidDb, p.TrebleDb)

    if settings.echo_enabled and settings.echo is not None:
        p = settings.echo
        out = apply_echo(out, sample_rate, p.DelayMs, p.Feedback, p.Mix)

    if settings.reverb_enabled and settings.reverb is not None:
        p = settings.reverb
        out = apply_reverb(out, sample_rate, p.Mix, p.RoomSize)

    return out
