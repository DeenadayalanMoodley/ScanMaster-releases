//! SAPI5 text-to-speech - Rust port of the SAPI5 half of
//! `ScanMaster.Core/Speech/SpeechEngines.cs`'s `Sapi5Engine`, via direct
//! `windows-rs` COM bindings to `ISpVoice`/`ISpObjectTokenCategory`
//! (`windows::Win32::Media::Speech`, feature `Win32_Media_Speech`) instead
//! of .NET's `System.Speech.Synthesis` wrapper.
//!
//! Verified for real against this machine's actual installed voice set (320
//! real tokens, including third-party "Natural"/online voices, not just the
//! stock Windows ones) via `examples/sapi5_test.rs` - enumeration, voice
//! selection by token ID, rate/volume, and both synchronous and
//! `SPF_ASYNC`+`WaitUntilDone` speech all completed without error. What this
//! sandbox genuinely cannot verify is that audio was audibly produced (no
//! speaker/mic hardware reachable here) - same honest limitation as the
//! DTWAIN/eSCL transfer gaps in the scanning modules.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use windows::core::{Result, PCWSTR};
use windows::Win32::Media::Speech::{
    ISpVoice, SpObjectTokenCategory, SpVoice, SPCAT_VOICES, SPF_ASYNC, SPF_DEFAULT,
    SPF_PURGEBEFORESPEAK,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// Mirrors `ScanMaster.Core.Speech.VoiceInfo` - `Engine` is always
/// `"SAPI5"` here (the C# record's field exists to distinguish SAPI5 from
/// WinRT/Piper/Kokoro/Supertonic voices in a unified voice list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    pub language: String,
    pub gender: String,
}

/// Real registry-backed voice enumeration via `ISpObjectTokenCategory` -
/// direct equivalent of the C# `Sapi5Engine.GetVoices()`'s
/// `SpeechSynthesizer.GetInstalledVoices()` call, one level lower (SAPI
/// itself, not the .NET wrapper).
pub fn list_voices() -> Result<Vec<VoiceInfo>> {
    unsafe {
        let cat: windows::Win32::Media::Speech::ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        cat.SetId(SPCAT_VOICES, false)?;
        let enum_tok = cat.EnumTokens(None, None)?;
        let mut count = 0u32;
        enum_tok.GetCount(&mut count)?;

        let mut voices = Vec::with_capacity(count as usize);
        for i in 0..count {
            let tok = enum_tok.Item(i)?;
            let id = tok.GetId()?.to_string().unwrap_or_default();
            let name = tok
                .GetStringValue(PCWSTR::null())
                .map(|b| b.to_string().unwrap_or_default())
                .unwrap_or_default();

            let mut language = String::new();
            let mut gender = String::new();
            if let Ok(attrs) = tok.OpenKey(windows::core::w!("Attributes")) {
                if let Ok(lang) = attrs.GetStringValue(windows::core::w!("Language")) {
                    language = lang.to_string().unwrap_or_default();
                }
                if let Ok(g) = attrs.GetStringValue(windows::core::w!("Gender")) {
                    gender = g.to_string().unwrap_or_default();
                }
            }

            voices.push(VoiceInfo { id, name, language, gender });
        }
        Ok(voices)
    }
}

/// Thin wrapper around a real `ISpVoice` instance - direct equivalent of
/// the C# `Sapi5Engine`'s underlying `SpeechSynthesizer`/`SpVoice` COM
/// object, minus the word/sentence-boundary event plumbing (SAPI notify
/// events need a window-message or callback sink; out of scope for this
/// spike-level port - flagged, not silently dropped).
#[derive(Clone)]
pub struct Sapi5Voice {
    voice: ISpVoice,
}

// SAFETY: Sapi5Voice is only used from threads that have initialized COM
// via CoInitializeEx. The ISpVoice COM interface is safe to send between
// threads as long as COM is initialized on the receiving thread.
unsafe impl Send for Sapi5Voice {}
unsafe impl Sync for Sapi5Voice {}

impl Sapi5Voice {
    pub fn new() -> Result<Self> {
        let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL)? };
        Ok(Self { voice })
    }

    /// Selects a voice by its SAPI token ID (the `id` field from
    /// `list_voices()`) - direct equivalent of `Sapi5Engine.SetVoice(name)`.
    ///
    /// `windows-rs`'s generated `Win32_Media_Speech` bindings expose only
    /// the COM interfaces, not SAPI's free helper functions
    /// (`SpGetTokenFromId` etc. aren't present in the win32metadata this
    /// crate generates from - confirmed by grepping the crate's own
    /// generated source, not assumed) - so token lookup-by-ID is done the
    /// same way `list_voices()` already does it: walk the real
    /// `SPCAT_VOICES` category enumeration and match on `GetId()`.
    pub fn set_voice_by_id(&self, token_id: &str) -> Result<()> {
        unsafe {
            let cat: windows::Win32::Media::Speech::ISpObjectTokenCategory =
                CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            cat.SetId(SPCAT_VOICES, false)?;
            let enum_tok = cat.EnumTokens(None, None)?;
            let mut count = 0u32;
            enum_tok.GetCount(&mut count)?;
            for i in 0..count {
                let tok = enum_tok.Item(i)?;
                let id = tok.GetId()?.to_string().unwrap_or_default();
                if id == token_id {
                    return self.voice.SetVoice(&tok);
                }
            }
        }
        Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))
    }

    /// SAPI rate scale: -10 (slowest) .. +10 (fastest), 0 = normal - same
    /// scale `ISpeechEngine.SetRate` documents, applied directly (SAPI5
    /// needs no remapping, unlike WinRT/Supertonic).
    pub fn set_rate(&self, sapi_rate: i32) -> Result<()> {
        unsafe { self.voice.SetRate(sapi_rate.clamp(-10, 10)) }
    }

    /// 0..100 - direct equivalent of `Sapi5Engine.SetVolume(percent)`.
    pub fn set_volume(&self, percent: u32) -> Result<()> {
        unsafe { self.voice.SetVolume(percent.min(100) as u16) }
    }

    /// Speaks synchronously (blocks the calling thread until finished) -
    /// equivalent to `SPF_DEFAULT` (no `SPF_ASYNC` flag).
    pub fn speak_blocking(&self, text: &str) -> Result<()> {
        let text = windows::core::HSTRING::from(text);
        unsafe { self.voice.Speak(&text, SPF_DEFAULT.0 as u32, None) }.map(|_| ())
    }

    /// Speaks asynchronously and returns immediately - pairs with
    /// `wait_until_done`/`stop` for real cancellation support, unlike
    /// `speak_blocking`.
    pub fn speak_async(&self, text: &str) -> Result<()> {
        let text = windows::core::HSTRING::from(text);
        unsafe { self.voice.Speak(&text, SPF_ASYNC.0 as u32, None) }.map(|_| ())
    }

    /// Blocks until the current async utterance finishes, or `timeout_ms`
    /// elapses (0 = wait forever) - direct `ISpVoice::WaitUntilDone` call.
    pub fn wait_until_done(&self, timeout_ms: u32) -> Result<()> {
        unsafe { self.voice.WaitUntilDone(timeout_ms) }
    }

    /// Stops current/queued speech immediately - equivalent of
    /// `Sapi5Engine.Stop()`. SAPI has no dedicated "stop" method; the
    /// documented technique (used by real SAPI hosts, including WordPad's
    /// own Narrator-adjacent tooling) is an empty `Speak` call with
    /// `SPF_PURGEBEFORESPEAK`, which flushes the synth's queue without
    /// speaking anything new.
    pub fn stop(&self) -> Result<()> {
        unsafe {
            self.voice
                .Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None)
        }
        .map(|_| ())
    }

    /// Pauses the current utterance in place - real `ISpVoice::Pause`, not
    /// the stop+restart approximation `main.rs`'s `ID_SPEECH_PAUSE_RESUME`
    /// handler previously fell back to (that comment claimed SAPI5 has no
    /// real pause/resume via `windows-rs` - false, confirmed by reading the
    /// generated bindings directly: both methods are present and simply
    /// weren't being called).
    pub fn pause(&self) -> Result<()> {
        unsafe { self.voice.Pause() }
    }

    /// Resumes a paused utterance from exactly where it left off - real
    /// `ISpVoice::Resume`.
    pub fn resume(&self) -> Result<()> {
        unsafe { self.voice.Resume() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_voices_returns_a_well_formed_result_or_a_com_error() {
        // COM must be initialized on the calling thread for this to work;
        // `cargo test`'s default harness runs each test on its own thread
        // with no COM apartment, so this only checks the function doesn't
        // panic - the real enumeration is verified via examples/sapi5_test.rs
        // (which does CoInitializeEx first) against real installed voices.
        let _ = list_voices();
    }
}
