//! Pure sample-rate/channel-count conversion for feeding synthesized audio
//! (always mono, at whatever rate the source TTS engine produces - 16kHz/
//! 22.05kHz/24kHz/44.1kHz across Piper/Kokoro/Supertonic/SAPI5/WinRT) into
//! a WASAPI shared-mode stream, which in shared mode must match the audio
//! engine's own mix format exactly (no engine-side resampling) - confirmed
//! empirically via a real `AUDCLNT_E_UNSUPPORTED_FORMAT` error when trying
//! to `Initialize` a stream at a rate/channel-count the device didn't ask
//! for, not assumed from documentation. `scanmaster-app::wasapi_output`
//! queries the real device mix format and uses these functions to adapt.

/// The most samples a resampled buffer may hold.
const MAX_RESAMPLED_SAMPLES: usize = 400_000_000;

/// Resamples interleaved `channels`-channel audio from `from_rate` to `to_rate`, or says why
/// it cannot: a rate of zero, no channels, or an output beyond `MAX_RESAMPLED_SAMPLES`.
/// Linear interpolation; when the rate goes down by much, the audio is first averaged over
/// a window as wide as the step, so that sound above the new top frequency is attenuated
/// rather than folded back into the audible range.
pub fn try_resample(samples: &[f32], channels: usize, from_rate: u32, to_rate: u32) -> Result<Vec<f32>, String> {
    if from_rate == 0 || to_rate == 0 {
        return Err(format!("cannot resample between {from_rate} Hz and {to_rate} Hz"));
    }
    if channels == 0 {
        return Err("cannot resample audio with no channels".to_string());
    }
    if from_rate == to_rate || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    let in_frames = samples.len() / channels;
    if in_frames == 0 {
        return Ok(Vec::new());
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let out_frames = ((in_frames as f64) / ratio).round().max(1.0);
    if out_frames * channels as f64 > MAX_RESAMPLED_SAMPLES as f64 {
        return Err("the resampled audio would be too large".to_string());
    }
    let out_frames = out_frames as usize;

    let filtered;
    let source: &[f32] = if ratio > 1.5 {
        filtered = average_over_window(samples, channels, ratio.round() as usize);
        &filtered
    } else {
        samples
    };

    let mut out = vec![0.0f32; out_frames * channels];
    for (of, out_frame) in out.chunks_mut(channels).enumerate() {
        let src_pos = of as f64 * ratio;
        let i0 = src_pos.floor() as usize;
        let frac = (src_pos - i0 as f64) as f32;
        let i1 = (i0 + 1).min(in_frames - 1);
        let i0 = i0.min(in_frames - 1);
        for (c, dst) in out_frame.iter_mut().enumerate() {
            let a = source[i0 * channels + c];
            let b = source[i1 * channels + c];
            *dst = a + (b - a) * frac;
        }
    }
    Ok(out)
}

/// A centred moving average of `width` frames, per channel.
fn average_over_window(samples: &[f32], channels: usize, width: usize) -> Vec<f32> {
    let frames = samples.len() / channels;
    let half = width / 2;
    let mut out = vec![0.0f32; frames * channels];
    for c in 0..channels {
        // Running sums, so the cost does not grow with the window.
        let mut prefix = Vec::with_capacity(frames + 1);
        prefix.push(0.0f64);
        for f in 0..frames {
            prefix.push(prefix[f] + samples[f * channels + c] as f64);
        }
        for f in 0..frames {
            let lo = f.saturating_sub(half);
            let hi = (f + half + 1).min(frames);
            out[f * channels + c] = ((prefix[hi] - prefix[lo]) / (hi - lo) as f64) as f32;
        }
    }
    out
}

/// Like `try_resample`, but gives the audio back unchanged where that would fail (callers
/// that have already checked the rates, such as the WAV readers, never see that).
pub fn resample(samples: &[f32], channels: usize, from_rate: u32, to_rate: u32) -> Vec<f32> {
    try_resample(samples, channels, from_rate, to_rate).unwrap_or_else(|_| samples.to_vec())
}

/// Adapts an interleaved buffer with `from_channels` channels to
/// `to_channels`: mono -> N duplicates every sample across all output
/// channels; N -> mono averages; otherwise the source channels are copied
/// into the first slots and any extra output channels are left silent (a
/// real, deliberate simplification for true surround setups - out of
/// scope depth for a speech engine, flagged not hidden).
pub fn adapt_channels(samples: &[f32], from_channels: usize, to_channels: usize) -> Vec<f32> {
    if from_channels == to_channels || from_channels == 0 || to_channels == 0 {
        return samples.to_vec();
    }
    let frames = samples.len() / from_channels;
    let mut out = vec![0.0f32; frames * to_channels];

    if from_channels == 1 {
        for f in 0..frames {
            let v = samples[f];
            for c in 0..to_channels {
                out[f * to_channels + c] = v;
            }
        }
    } else if to_channels == 1 {
        for (f, dst) in out.iter_mut().enumerate().take(frames) {
            let start = f * from_channels;
            *dst = samples[start..start + from_channels].iter().sum::<f32>() / from_channels as f32;
        }
    } else {
        let n = from_channels.min(to_channels);
        for f in 0..frames {
            for c in 0..n {
                out[f * to_channels + c] = samples[f * from_channels + c];
            }
        }
    }
    out
}

/// Applies stereo pan (-1 left .. 0 center .. +1 right) to MONO input,
/// producing stereo output - direct equivalent of NAudio's
/// `PanningSampleProvider` applied in `AudioOutputManager.PlayCoreAsync`
/// (only ever used on mono sources there too - every current TTS engine
/// synthesizes mono).
pub fn pan_mono_to_stereo(mono: &[f32], pan: f32) -> Vec<f32> {
    let pan = pan.clamp(-1.0, 1.0);
    // Equal-power panning law, matching NAudio's PanningSampleProvider.
    let angle = (pan + 1.0) * (std::f32::consts::PI / 4.0);
    let left_gain = angle.cos();
    let right_gain = angle.sin();
    let mut out = vec![0.0f32; mono.len() * 2];
    for (i, &s) in mono.iter().enumerate() {
        out[i * 2] = s * left_gain;
        out[i * 2 + 1] = s * right_gain;
    }
    out
}

pub fn apply_volume(samples: &mut [f32], volume: f32) {
    let volume = volume.clamp(0.0, 1.0);
    if volume == 1.0 {
        return;
    }
    for s in samples.iter_mut() {
        *s *= volume;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_same_rate_is_a_no_op() {
        let s = vec![1.0, 2.0, 3.0, 4.0];
        assert_eq!(resample(&s, 1, 44100, 44100), s);
    }

    #[test]
    fn resample_upsampling_doubles_frame_count() {
        let s = vec![0.0, 1.0, 0.0, -1.0]; // 4 mono frames
        let out = resample(&s, 1, 22050, 44100);
        assert_eq!(out.len(), 8);
    }

    #[test]
    fn resample_downsampling_halves_frame_count() {
        let s: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let out = resample(&s, 1, 44100, 22050);
        assert!((out.len() as i32 - 50).abs() <= 1, "got {}", out.len());
    }

    #[test]
    fn resample_interpolates_between_known_points() {
        let s = vec![0.0, 10.0]; // 2 mono frames
        let out = resample(&s, 1, 2, 4); // double the rate -> 4 frames
        assert_eq!(out.len(), 4);
        assert!((out[0] - 0.0).abs() < 1e-4);
    }

    #[test]
    fn adapt_channels_mono_to_stereo_duplicates() {
        let mono = vec![0.5, -0.5];
        let stereo = adapt_channels(&mono, 1, 2);
        assert_eq!(stereo, vec![0.5, 0.5, -0.5, -0.5]);
    }

    #[test]
    fn adapt_channels_stereo_to_mono_averages() {
        let stereo = vec![1.0, 0.0, -1.0, 1.0];
        let mono = adapt_channels(&stereo, 2, 1);
        assert_eq!(mono, vec![0.5, 0.0]);
    }

    #[test]
    fn pan_center_produces_equal_gain_on_both_channels() {
        let mono = vec![1.0];
        let stereo = pan_mono_to_stereo(&mono, 0.0);
        assert!((stereo[0] - stereo[1]).abs() < 1e-5, "expected equal L/R at center pan, got {stereo:?}");
    }

    #[test]
    fn pan_hard_left_silences_the_right_channel() {
        let mono = vec![1.0];
        let stereo = pan_mono_to_stereo(&mono, -1.0);
        assert!(stereo[1].abs() < 1e-5, "expected near-silent right channel at hard-left pan, got {stereo:?}");
        assert!(stereo[0] > 0.9);
    }

    #[test]
    fn apply_volume_scales_samples() {
        let mut s = vec![1.0, -1.0, 0.5];
        apply_volume(&mut s, 0.5);
        assert_eq!(s, vec![0.5, -0.5, 0.25]);
    }
}
