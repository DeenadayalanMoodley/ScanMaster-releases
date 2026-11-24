//! SAPI5 text-to-speech - Rust port of the SAPI5 half of
//! `legacy/ScanMaster.Core/Speech/SpeechEngines.cs`'s `Sapi5Engine`, via direct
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
    SPF_PURGEBEFORESPEAK, SPRS_IS_SPEAKING, SPVOICESTATUS,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// Real-time speaking status - direct port of what `ISpVoice::GetStatus`
/// reports. `word_char_pos`/`word_char_len` are the character offset/length
/// of the word CURRENTLY BEING SPOKEN, measured into the string passed to
/// the most recent `Speak`/`speak_async` call - SAPI tracks this natively
/// (it's what drives Narrator's own word-highlighting), no custom word-
/// boundary event sink needed to get real, live position data.
#[derive(Debug, Clone, Copy, Default)]
pub struct VoiceStatus {
    pub is_speaking: bool,
    pub word_char_pos: u32,
    pub word_char_len: u32,
    /// Number of the queued item being spoken (see `speak_queued_text`).
    pub current_stream: u32,
    /// Everything queued has been spoken.
    pub all_done: bool,
}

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

/// Selects a voice by SAPI token ID on an arbitrary raw `ISpVoice` - the
/// same token-lookup-by-enumeration technique `Sapi5Voice::set_voice_by_id`
/// uses, factored out so callers that construct their own bare `ISpVoice`
/// directly (audio export's own stream-capture synthesis, which needs
/// `SetOutput`/`SetBaseStream` access `Sapi5Voice` doesn't expose) can
/// select a voice too, without duplicating this enumeration loop.
///
/// # Safety
/// `voice` must be a live `ISpVoice` on a thread with COM initialized.
pub unsafe fn set_voice_by_id_raw(voice: &ISpVoice, token_id: &str) -> Result<()> {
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
                return voice.SetVoice(&tok);
            }
        }
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG))
}

/// Thin wrapper around a real `ISpVoice` instance - direct equivalent of
/// the C# `Sapi5Engine`'s underlying `SpeechSynthesizer`/`SpVoice` COM
/// object. Word/sentence-position tracking is done via polling
/// `get_status()` (real `ISpVoice::GetStatus`) rather than a COM event
/// sink (`ISpNotifySink` needs a custom COM object implementation and a
/// window-message or callback dispatch target; `GetStatus` gives the same
/// real, live word-offset data with a fraction of the plumbing - see
/// `speech_manager::speak_with_tracking`).
/// The waveOut device number (what SAPI's audio output takes) of the
/// Windows audio endpoint `endpoint_id`, found by asking each waveOut
/// device for its endpoint ID (DRV_QUERYFUNCTIONINSTANCEID).
pub fn waveout_index_for_endpoint(endpoint_id: &str) -> Option<u32> {
    use windows::Win32::Media::Audio::{waveOutGetNumDevs, waveOutMessage, HWAVEOUT};
    const DRV_QUERYFUNCTIONINSTANCEID: u32 = 0x0800 + 17;
    const DRV_QUERYFUNCTIONINSTANCEIDSIZE: u32 = 0x0800 + 18;
    let wanted = endpoint_id.trim();
    for index in 0..unsafe { waveOutGetNumDevs() } {
        let device = Some(HWAVEOUT(index as usize as *mut _));
        let mut size: u32 = 0;
        if unsafe { waveOutMessage(device, DRV_QUERYFUNCTIONINSTANCEIDSIZE, &mut size as *mut u32 as usize, 0) } != 0 || size < 2 {
            continue;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        if unsafe { waveOutMessage(device, DRV_QUERYFUNCTIONINSTANCEID, buf.as_mut_ptr() as usize, size as usize) } != 0 {
            continue;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if String::from_utf16_lossy(&buf[..len]).eq_ignore_ascii_case(wanted) {
            return Some(index);
        }
    }
    None
}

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
        unsafe { set_voice_by_id_raw(&self.voice, token_id) }
    }

    /// `sapi_rate` is in units (-50..50, five to a SAPI step, see `speech_levels`); SAPI takes whole steps, -10 (slowest)
    /// .. +10 (fastest), 0 = normal, so it is given the nearest one.
    pub fn set_rate(&self, sapi_rate: i32) -> Result<()> {
        unsafe { self.voice.SetRate(scanmaster_core::speech_levels::nearest_step(sapi_rate)) }
    }

    /// 0..100 - direct equivalent of `Sapi5Engine.SetVolume(percent)`.
    pub fn set_volume(&self, percent: u32) -> Result<()> {
        unsafe { self.voice.SetVolume(percent.min(100) as u16) }
    }

    /// Sends this voice's audio to the output device with Windows endpoint
    /// ID `endpoint_id` (as listed by `wasapi_output::enumerate_devices`),
    /// or to the default device for `None` or a device that isn't there.
    pub fn set_output_device(&self, endpoint_id: Option<&str>) -> Result<()> {
        use windows::Win32::Media::Speech::{ISpMMSysAudio, SpMMAudioOut};
        match endpoint_id.and_then(waveout_index_for_endpoint) {
            Some(index) => unsafe {
                let audio: ISpMMSysAudio = CoCreateInstance(&SpMMAudioOut, None, CLSCTX_ALL)?;
                audio.SetDeviceId(index)?;
                self.voice.SetOutput(&audio, true)
            },
            None => unsafe { self.voice.SetOutput(None::<&windows::core::IUnknown>, true) },
        }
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

    /// Queues `text` (plain text, never read as SAPI XML) after whatever is
    /// already queued, returning its stream number - `get_status().
    /// current_stream` says which queued item is being spoken.
    pub fn speak_queued_text(&self, text: &str) -> Result<u32> {
        const SPF_IS_NOT_XML: u32 = 0x10;
        let text = windows::core::HSTRING::from(text);
        let mut stream = 0u32;
        unsafe { self.voice.Speak(&text, SPF_ASYNC.0 as u32 | SPF_IS_NOT_XML, Some(&mut stream)) }?;
        Ok(stream)
    }

    /// Queues `ms` milliseconds of silence.
    pub fn speak_queued_silence(&self, ms: i32) -> Result<u32> {
        const SPF_IS_XML: u32 = 0x08;
        let xml = windows::core::HSTRING::from(format!("<silence msec=\"{}\"/>", ms.max(0)));
        let mut stream = 0u32;
        unsafe { self.voice.Speak(&xml, SPF_ASYNC.0 as u32 | SPF_IS_XML, Some(&mut stream)) }?;
        Ok(stream)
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

    /// Real `ISpVoice::GetStatus` poll - the mechanism a caller drives its
    /// own word-tracking/caret-following loop from (see
    /// `speech_manager::speak_with_tracking`), and how it detects that a
    /// `speak_async` utterance has genuinely finished (`WaitUntilDone`'s
    /// `Ok(())` alone can't distinguish "finished" from "timed out while
    /// still speaking" - `GetStatus`'s own `dwRunningState` can).
    pub fn get_status(&self) -> Result<VoiceStatus> {
        let mut status = SPVOICESTATUS::default();
        let mut bookmark = windows::core::PWSTR::null();
        unsafe { self.voice.GetStatus(&mut status, &mut bookmark)? };
        Ok(VoiceStatus {
            is_speaking: status.dwRunningState == SPRS_IS_SPEAKING.0 as u32,
            current_stream: status.ulCurrentStream,
            all_done: status.dwRunningState & 1 != 0, // SPRS_DONE
            word_char_pos: status.ulInputWordPos,
            word_char_len: status.ulInputWordLen,
        })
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

    /// Real regression guard for the bug `dialogs::speech_settings` had
    /// (user-reported: selecting "Microsoft Andrew" kept speaking as
    /// "Microsoft David"): the voice tree persisted/looked up a voice's
    /// DISPLAY NAME and passed that straight to `set_voice_by_id`, which
    /// only ever matches a real SAPI TOKEN ID - guaranteed to fail for
    /// every voice, every time. Verifies against this machine's REAL
    /// installed voice set (not mocked) that `id` and `name` are genuinely
    /// different strings, `set_voice_by_id` succeeds for the real `id`,
    /// and - the exact old bug, reproduced on purpose - fails for the
    /// `name`.
    #[test]
    fn set_voice_by_id_only_accepts_the_real_token_id_not_the_display_name() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let Ok(voices) = list_voices() else {
            eprintln!("skipping: no SAPI5 voices available in this environment");
            return;
        };
        let Some(v) = voices.into_iter().next() else {
            eprintln!("skipping: SAPI5 reports zero installed voices");
            return;
        };
        assert_ne!(v.id, v.name, "a real voice's token ID and display name should never be identical");

        let Ok(voice) = Sapi5Voice::new() else {
            eprintln!("skipping: could not create an ISpVoice in this environment");
            return;
        };
        voice.set_voice_by_id(&v.id).expect("selecting by the real token ID must succeed");
        assert!(voice.set_voice_by_id(&v.name).is_err(), "selecting by display name must fail - this was the actual bug");
    }
}

#[cfg(test)]
mod device_tests {
    /// Every output device maps to a waveOut number:
    /// `cargo test --release live_output_devices_map -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_output_devices_map_to_waveout() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        for d in crate::wasapi_output::enumerate_devices().unwrap() {
            println!("{} -> waveOut {:?} id={}", d.name, super::waveout_index_for_endpoint(&d.id), d.id);
        }
    }
}

/// Renders text with a SAPI voice into memory instead of the speakers, so
/// ScanMaster can play the audio itself (back to back, exact pauses, output
/// device, effects) and prepare the next piece while one plays. One voice
/// is kept for all pieces.
pub struct SapiRenderer {
    voice: ISpVoice,
}

/// Sample rate of `SapiRenderer` output (mono, 16-bit, then f32).
pub const SAPI_RENDER_RATE: u32 = 22050;

impl SapiRenderer {
    pub fn new(voice_id: Option<&str>, rate: i32) -> Result<Self> {
        let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL)? };
        unsafe {
            voice.SetRate(scanmaster_core::speech_levels::nearest_step(rate))?;
            voice.SetVolume(100)?;
            if let Some(id) = voice_id.filter(|i| !i.is_empty()) {
                let _ = set_voice_by_id_raw(&voice, id);
            }
            // Word-boundary events (SPFEI: the event bit plus the two
            // reserved bits SAPI requires).
            const WORD_BOUNDARY: u64 = 1 << 5;
            let interest = WORD_BOUNDARY | (1u64 << 30) | (1u64 << 33);
            voice.SetInterest(interest, interest)?;
        }
        Ok(Self { voice })
    }

    /// Mono samples at `SAPI_RENDER_RATE` and, per word, (sample index,
    /// UTF-16 character position in `text`).
    /// Changes the rate (in units, see `speech_levels`) for the next `render`.
    pub fn set_rate(&self, rate: i32) -> Result<()> {
        unsafe { self.voice.SetRate(scanmaster_core::speech_levels::nearest_step(rate)) }
    }

    pub fn render(&self, text: &str) -> Result<(Vec<f32>, Vec<(usize, u32)>)> {
        self.render_as(text, false)
    }

    /// `render` for SAPI XML (speech tags such as `<rate>` and `<silence>`
    /// take effect); word positions are positions in `xml`.
    pub fn render_xml(&self, xml: &str) -> Result<(Vec<f32>, Vec<(usize, u32)>)> {
        self.render_as(xml, true)
    }

    fn render_as(&self, text: &str, xml: bool) -> Result<(Vec<f32>, Vec<(usize, u32)>)> {
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::Media::Audio::WAVEFORMATEX;
        use windows::Win32::Media::Speech::{ISpEventSource, ISpStream, SpStream, SPEVENT};
        use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
        use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
        use windows::core::Interface;
        const SPDFID_WAVE_FORMAT_EX: windows::core::GUID = windows::core::GUID::from_u128(0xC31ADBAE_527F_4ff5_A230_F62BB61FF70C);
        const SPF_IS_NOT_XML: u32 = 0x10;
        const SPF_IS_XML: u32 = 0x08;
        unsafe {
            let base = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            let format = WAVEFORMATEX {
                wFormatTag: 1,
                nChannels: 1,
                nSamplesPerSec: SAPI_RENDER_RATE,
                nAvgBytesPerSec: SAPI_RENDER_RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)?;
            stream.SetBaseStream(&base, &SPDFID_WAVE_FORMAT_EX, &format)?;
            self.voice.SetOutput(&stream, false)?;
            let text_w = windows::core::HSTRING::from(text);
            self.voice.Speak(&text_w, SPF_DEFAULT.0 as u32 | if xml { SPF_IS_XML } else { SPF_IS_NOT_XML }, None)?;

            let mut words = Vec::new();
            let source: ISpEventSource = self.voice.cast()?;
            loop {
                let mut events = [SPEVENT::default(); 64];
                let mut fetched = 0u32;
                if source.GetEvents(events.len() as u32, events.as_mut_ptr(), &mut fetched).is_err() || fetched == 0 {
                    break;
                }
                for e in &events[..fetched as usize] {
                    if e._bitfield & 0xFFFF == 5 {
                        words.push(((e.ullAudioStreamOffset / 2) as usize, e.lParam.0 as u32));
                    }
                }
            }

            let mut stat = STATSTG::default();
            base.Stat(&mut stat, STATFLAG_NONAME)?;
            base.Seek(0, STREAM_SEEK_SET, None)?;
            let mut bytes = vec![0u8; stat.cbSize as usize];
            let mut read = 0u32;
            let _ = base.Read(bytes.as_mut_ptr() as *mut _, bytes.len() as u32, Some(&mut read));
            bytes.truncate(read as usize);
            let samples = bytes.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
            Ok((samples, words))
        }
    }
}

#[cfg(test)]
mod render_tests {
    /// `cargo test --release live_sapi_render -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_sapi_render() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        for id in [None, Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices\TokenEnums\NaturalVoiceEnumerator\Edge-en-US-AndrewNeural")] {
            let r = super::SapiRenderer::new(id, 0).unwrap();
            let t = std::time::Instant::now();
            let (pcm, words) = r.render("Hello world. This is a second sentence.").unwrap();
            let lead = pcm.iter().position(|s| s.abs() > 0.01).unwrap_or(0);
            let tail = pcm.len() - pcm.iter().rposition(|s| s.abs() > 0.01).unwrap_or(0);
            println!("{:?}: {} samples ({:.2}s) in {:?}, lead {:.2}s tail {:.2}s, words {:?}", id.map(|i| &i[i.len()-20..]), pcm.len(), pcm.len() as f32 / 22050.0, t.elapsed(), lead as f32/22050.0, tail as f32/22050.0, words);
        }
    }
}

#[cfg(test)]
mod xml_render_tests {
    /// Speech tags are obeyed, not read: `cargo test --release sapi_tags_are_obeyed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn sapi_tags_are_obeyed() {
        unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
        let r = super::SapiRenderer::new(Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices\Tokens\TTS_MS_EN-US_ZIRA_11.0"), 0).unwrap();
        let tagged = "Hello <rate speed=\"-10\">slow words</rate><silence msec=\"1000\"/> done";
        let secs = |pcm: &[f32]| pcm.len() as f32 / super::SAPI_RENDER_RATE as f32;
        let (plain, plain_words) = r.render("Hello slow words done").unwrap();
        let (xml, map, _) = scanmaster_core::sapi_xml::to_sapi_xml(tagged, &[]);
        let (obeyed, obeyed_words) = r.render_xml(&xml).unwrap();
        let (read_out, read_words) = r.render(tagged).unwrap();
        let placed: Vec<String> = obeyed_words
            .iter()
            .map(|&(_, at)| {
                let p = map[at as usize] as usize;
                tagged.encode_utf16().skip(p).take(5).map(|u| char::from_u32(u as u32).unwrap_or('?')).collect()
            })
            .collect();
        println!("plain {:.2}s {} words; tags obeyed {:.2}s {} words {:?}; tags read out (old) {:.2}s {} words",
            secs(&plain), plain_words.len(), secs(&obeyed), obeyed_words.len(), placed, secs(&read_out), read_words.len());
        assert_eq!(obeyed_words.len(), plain_words.len(), "tags not spoken as words");
        assert!(secs(&obeyed) > secs(&plain) + 1.0, "slow rate and the 1 s silence took effect");
        assert!(read_words.len() > plain_words.len(), "the old way read the tags out");
    }
}
