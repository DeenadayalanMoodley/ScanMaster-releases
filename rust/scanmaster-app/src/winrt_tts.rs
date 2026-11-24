//! WinRT `Windows.Media.SpeechSynthesis` text-to-speech - Rust port of the
//! WinRT half of `legacy/ScanMaster.Core/Speech/WinRtEngine.cs`, via the
//! `windows-rs` WinRT projection (features `Media_SpeechSynthesis`,
//! `Storage_Streams`) instead of .NET's direct WinRT interop.
//!
//! Unlike `sapi5.rs` (which drives playback synchronously through SAPI's
//! own `ISpVoice::Speak`), WinRT synthesis is stream-based: `Synthesize*
//! ToStreamAsync` renders a complete WAV into an in-memory
//! `SpeechSynthesisStream` (a real RIFF/WAVE stream, confirmed by reading
//! back its own 4-byte "RIFF" tag in `examples/winrt_tts_test.rs`, not
//! assumed from the API name) which the caller reads out and hands to
//! whatever audio-output pipeline is in use - mirroring the C# original's
//! own `AsStreamForRead()` + `AudioOutputManager.PlayWavAsync` split, and
//! reusing the exact async/`DataReader` pattern already established and
//! verified in `ocr_windows.rs` for the mirror-image "write bytes into a
//! WinRT stream" direction.
//!
//! Word/sentence-boundary events are intentionally NOT ported here, same
//! honest scope cut as `sapi5.rs` - the C# original's own `WordBoundary`
//! event is approximate (a 100ms poll timer against estimated per-word
//! timing, not a real synthesis callback; WinRT has no per-word event
//! either), and that estimation/polling loop belongs with the eventual
//! audio-playback integration, not the synthesis primitive itself.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use scanmaster_core::speech::VoiceInfo;
use windows::core::{Result, HSTRING};
use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceGender};
use windows::Storage::Streams::DataReader;

/// Mirrors `WinRtEngine.Available`'s `OperatingSystem.IsWindowsVersionAtLeast`
/// check - WinRT `SpeechSynthesis` needs Windows 10 (build 19041, the app's
/// own minimum target per `docs/plan-rust-rewrite-feasibility.md`'s
/// system-requirements notes), so on any Windows this app actually runs on
/// the API is simply present; verify by trying the real call rather than
/// hardcoding `true`, so a genuinely broken WinRT activation (corrupt
/// package registration etc.) is reported honestly instead of assumed away.
pub fn is_available() -> bool {
    SpeechSynthesizer::new().is_ok()
}

/// Real voice enumeration via `SpeechSynthesizer::AllVoices()` - direct
/// equivalent of `WinRtEngine.GetVoices()`.
pub fn list_voices() -> Result<Vec<VoiceInfo>> {
    let voices = SpeechSynthesizer::AllVoices()?;
    let count = voices.Size()?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let v = voices.GetAt(i)?;
        out.push(VoiceInfo {
            name: v.DisplayName()?.to_string(),
            language: v.Language()?.to_string(),
            gender: match v.Gender()? {
                VoiceGender::Male => "Male".to_string(),
                _ => "Female".to_string(),
            },
            engine: "WinRT".to_string(),
        });
    }
    Ok(out)
}

/// Maps the SAPI -10..+10 rate scale onto WinRT's `SpeakingRate` (0.5..3.0
/// here, anchored at 1.0 for rate 0) - the exact piecewise formula
/// `WinRtEngine.SetRate` uses, ported verbatim (its own comment there
/// documents a real bug this formula already fixed once: an earlier linear
/// mapping gave 2.25x speed at the "normal" rate 0).
pub fn sapi_rate_to_speaking_rate(sapi_rate: i32) -> f64 {
    // `sapi_rate` is in units (five to the SAPI step, see `speech_levels`).
    let clamped = scanmaster_core::speech_levels::steps(sapi_rate);
    if clamped < 0.0 {
        1.0 + clamped * 0.05
    } else {
        1.0 + clamped * 0.20
    }
}

/// Synthesizes `text` with the given voice (by `DisplayName` or `Id`, or
/// the default voice if `voice_name` is `None`/not found) and speaking
/// rate, returning the complete RIFF/WAVE bytes - direct equivalent of
/// `WinRtEngine.SpeakSegmentAsync`'s `SynthesizeTextToStreamAsync` call,
/// minus the playback half (left to the caller's audio pipeline, same
/// split as the C# original).
pub async fn synthesize_to_wav(
    text: &str,
    voice_name: Option<&str>,
    speaking_rate: f64,
) -> Result<Vec<u8>> {
    let synth = SpeechSynthesizer::new()?;

    if let Some(name) = voice_name {
        let voices = SpeechSynthesizer::AllVoices()?;
        let count = voices.Size()?;
        for i in 0..count {
            let v = voices.GetAt(i)?;
            if v.DisplayName()? == name || v.Id()? == name {
                synth.SetVoice(&v)?;
                break;
            }
        }
    }
    synth.Options()?.SetSpeakingRate(speaking_rate)?;

    let stream = synth
        .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
        .await?;
    read_stream_to_bytes(&stream).await
}

/// Synthesizes W3C SSML markup - direct equivalent of
/// `WinRtEngine.SpeakSsmlAsync`'s `SynthesizeSsmlToStreamAsync` call.
pub async fn synthesize_ssml_to_wav(ssml: &str) -> Result<Vec<u8>> {
    let synth = SpeechSynthesizer::new()?;
    let stream = synth
        .SynthesizeSsmlToStreamAsync(&HSTRING::from(ssml))?
        .await?;
    read_stream_to_bytes(&stream).await
}

/// Kept as a real `async fn` (not a nested throwaway-runtime helper) so it
/// composes correctly under the single outer runtime `*_blocking` wrappers
/// create - an earlier version of this function spun up its own inner
/// `tokio::runtime::Builder` and called `block_on` from inside code that
/// may itself already be running inside a `block_on` call, which panics
/// ("Cannot start a runtime from within a runtime"); caught before this
/// was ever exercised end-to-end, not shipped broken.
async fn read_stream_to_bytes(
    stream: &windows::Media::SpeechSynthesis::SpeechSynthesisStream,
) -> Result<Vec<u8>> {
    let size = stream.Size()? as u32;
    let input = stream.GetInputStreamAt(0)?;
    let reader = DataReader::CreateDataReader(&input)?;
    reader.LoadAsync(size)?.await?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    Ok(buf)
}

/// Blocking wrapper for callers with no ambient async runtime - same
/// `recognize_blocking`-style pattern already established in
/// `ocr_windows.rs`.
pub fn synthesize_to_wav_blocking(
    text: &str,
    voice_name: Option<&str>,
    speaking_rate: f64,
) -> Result<Vec<u8>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("failed to start a throwaway tokio runtime for WinRT synthesis");
    rt.block_on(synthesize_to_wav(text, voice_name, speaking_rate))
}

/// Blocking wrapper for `synthesize_ssml_to_wav`.
pub fn synthesize_ssml_to_wav_blocking(ssml: &str) -> Result<Vec<u8>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("failed to start a throwaway tokio runtime for WinRT SSML synthesis");
    rt.block_on(synthesize_ssml_to_wav(ssml))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sapi_rate_maps_zero_to_neutral_and_extremes_to_the_documented_bounds() {
        assert_eq!(sapi_rate_to_speaking_rate(0), 1.0);
        assert!((sapi_rate_to_speaking_rate(-50) - 0.5).abs() < 1e-9);
        assert!((sapi_rate_to_speaking_rate(50) - 3.0).abs() < 1e-9);
        // Out-of-range input is clamped, not silently accepted.
        assert_eq!(sapi_rate_to_speaking_rate(999), sapi_rate_to_speaking_rate(50));
        assert_eq!(sapi_rate_to_speaking_rate(-999), sapi_rate_to_speaking_rate(-50));
    }
}
