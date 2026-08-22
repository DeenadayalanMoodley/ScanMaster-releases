//! Speech manager — coordinates TTS engine dispatch, speech navigation,
//! and rate/volume/pitch state. Direct port of the C# `MainWindow.xaml.cs`
//! speech-related methods (`SpeakAtCaret`, `NavigateAndSpeak`,
//! `AdjustSpeechRate`, `AdjustSpeechVolume`, `AdjustSpeechPitch`,
//! `PauseSpeech`, etc.).
//!
//! Currently only SAPI5 is wired (the same `Sapi5Voice` the existing
//! `do_speech_read_all`/`do_speech_stop` already use). WinRT, Piper,
//! Kokoro, and Supertonic engines exist as back-end modules but are not
//! yet dispatched through this manager — they'll be added by reading
//! `prefs.speech_engine` from `preferences_db` and constructing the
//! appropriate engine. For now, SAPI5 is the default and only engine.
//!
//! ## Speech navigation
//!
//! The C# version uses `NavigateAndSpeak(NavigateUnit)` which moves the
//! caret by one unit (char/word/line/sentence/paragraph) and then speaks
//! the text at the new caret position. Line/Sentence/Paragraph are all
//! approximated as "the enclosing RichEdit paragraph" (delimited by `\r`),
//! matching the C# `GetParagraphAtCaretNative` approximation.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::richedit_bridge::RichEditBridge;
use crate::sapi5::Sapi5Voice;

// -----------------------------------------------------------------------
// Speech state (mirrors C# `_speechRate`, `_speechVolume`, `_speechPitch`,
// `_speechState`, `_continuousReading`)
// -----------------------------------------------------------------------

thread_local! {
    pub(crate) static SPEECH_RATE: Cell<i32> = const { Cell::new(0) };
    pub(crate) static SPEECH_VOLUME: Cell<i32> = const { Cell::new(100) };
    pub(crate) static SPEECH_PITCH: Cell<i32> = const { Cell::new(0) };
}

/// Ensure the SAPI voice exists and has the current rate/volume applied.
/// Returns a cloned `Sapi5Voice` ready to speak on a background thread.
pub(crate) fn ensure_voice_for_speaking() -> Option<Sapi5Voice> {
    if !crate::ensure_sapi_voice() {
        return None;
    }
    crate::SAPI_VOICE.with(|cell| {
        let cell = cell.borrow();
        let voice = cell.as_ref()?;
        // Apply current rate/volume
        let rate = SPEECH_RATE.with(|c| c.get());
        let volume = SPEECH_VOLUME.with(|c| c.get());
        let _ = voice.set_rate(rate);
        let _ = voice.set_volume(volume as u32);
        Some(voice.clone())
    })
}

/// Real fix for three related, user-reported bugs at once: Read All/Read
/// From Cursor not tracking the caret as they read, Stop/F4 not actually
/// stopping speech, and the app "not responding" while speech plays. Root
/// cause of the latter two: the previous implementation spawned a plain
/// `std::thread` and called `speak_blocking` on a CLONED `ISpVoice`
/// pointer WITHOUT that thread ever calling `CoInitializeEx` - an illegal
/// cross-apartment COM call. `ISpVoice::Speak`/`Stop`/`GetStatus` ARE
/// documented safe to call concurrently from a different, PROPERLY
/// initialized thread (that's the standard way real SAPI hosts implement
/// interruptible speech) - but from a thread with no COM apartment at
/// all, behavior is undefined, and in practice this manifested as the
/// UI thread's own `Stop` call (a synchronous `Speak(purge)`) blocking
/// indefinitely on the same underlying COM object's internal state.
///
/// This function: initializes COM properly on its own dedicated thread,
/// starts the utterance with `speak_async` (returns immediately - SAPI's
/// own engine renders audio on its own internal thread from here), then
/// polls `Sapi5Voice::get_status()` (real `ISpVoice::GetStatus`, ~10×/sec)
/// for `word_char_pos` - the character offset of the word CURRENTLY being
/// spoken, which SAPI tracks natively - and posts `base_offset + pos` back
/// to the UI thread via `WM_APP_SPEECH_CARET` so the caret visibly follows
/// along (real per-word tracking, not a COM event sink, and never touches
/// the RichEdit TOM object directly from this thread - only the UI thread
/// that owns it may, same constraint as the SAPI voice itself). `cancel`
/// is checked every poll; Stop (`do_speech_stop`) sets it AND calls
/// `voice.stop()` directly for an immediate audio cutoff, not just a
/// "notice it next iteration" flag.
pub(crate) fn speak_with_tracking(voice: Sapi5Voice, text: String, base_offset: i32, hwnd_raw: usize, cancel: Arc<AtomicBool>) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }

    if let Err(e) = voice.speak_async(&text) {
        scanmaster_core::logging::log_error("Speech", &format!("speak_async failed: {e:?}"));
        crate::post_speech_done(hwnd_raw);
        unsafe { windows::Win32::System::Com::CoUninitialize() };
        return;
    }

    // Real race fixed here: `SpeakAsync` returns before SAPI's engine has
    // actually started rendering - `GetStatus` can genuinely report
    // `is_speaking == false` for the first poll or two while the
    // utterance is still queuing. Treating that as "already finished"
    // (this loop's first, naive version did) meant the loop broke
    // immediately, before ever reporting a single position - Read All/
    // Read From Cursor LOOKED like they weren't tracking anything because
    // the tracking loop had already exited. Only treat `is_speaking ==
    // false` as real completion once speech has been observed to have
    // actually started, or after a bounded startup grace window (a
    // genuine failure to start at all shouldn't spin this thread forever).
    let mut ever_started_speaking = false;
    let mut startup_grace_polls = 0u32;
    const MAX_STARTUP_GRACE_POLLS: u32 = 20; // ~2s at 100ms/poll
    let mut last_reported_pos: i32 = -1;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = voice.stop();
            break;
        }
        match voice.get_status() {
            Ok(status) if status.is_speaking => {
                ever_started_speaking = true;
                let pos = base_offset + status.word_char_pos as i32;
                if pos != last_reported_pos {
                    crate::post_speech_caret_update(hwnd_raw, pos);
                    last_reported_pos = pos;
                }
            }
            Ok(_) if ever_started_speaking => break, // genuinely finished
            Ok(_) => {
                startup_grace_polls += 1;
                if startup_grace_polls > MAX_STARTUP_GRACE_POLLS {
                    scanmaster_core::logging::log_warn("Speech", "speak_async never reported is_speaking within the startup grace window");
                    break;
                }
            }
            Err(e) => {
                scanmaster_core::logging::log_error("Speech", &format!("get_status failed: {e:?}"));
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    crate::post_speech_done(hwnd_raw);
    unsafe { windows::Win32::System::Com::CoUninitialize() };
}

/// Speak text on a background thread (non-blocking). Dispatches to the
/// correct TTS engine based on `prefs.speech_engine`. Direct port of the
/// C# `SpeechEngines.UseEngine` dispatch.
pub(crate) fn speak_async(text: &str) {
    if text.trim().is_empty() { return; }

    // Determine which engine to use from preferences
    let engine = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_engine"))
        .unwrap_or_else(|| "sapi5".to_string());

    match engine.to_lowercase().as_str() {
        "sapi5" | "" => speak_async_sapi5(text),
        "winrt" => speak_async_winrt(text),
        "piper" => speak_async_neural(text, NeuralEngine::Piper),
        "kokoro" => speak_async_neural(text, NeuralEngine::Kokoro),
        "supertonic" => speak_async_neural(text, NeuralEngine::Supertonic),
        _ => speak_async_sapi5(text), // fallback
    }
}

/// SAPI5 speech — the default engine.
fn speak_async_sapi5(text: &str) {
    let Some(voice) = ensure_voice_for_speaking() else { return; };
    let text = text.to_string();
    std::thread::spawn(move || {
        // Same real fix as `speak_with_tracking`: this thread must
        // initialize COM before touching the cloned `ISpVoice` pointer -
        // see that function's own doc comment for the full story.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let _ = voice.speak_blocking(&text);
        unsafe { windows::Win32::System::Com::CoUninitialize() };
    });
}

/// WinRT neural speech — synthesizes to WAV then plays via WASAPI.
fn speak_async_winrt(text: &str) {
    if !crate::winrt_tts::is_available() {
        // Fall back to SAPI5 if WinRT is not available
        speak_async_sapi5(text);
        return;
    }
    let rate = SPEECH_RATE.with(|c| c.get());
    let speaking_rate = crate::winrt_tts::sapi_rate_to_speaking_rate(rate);
    let voice_name = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_voice"));
    let text = text.to_string();
    std::thread::spawn(move || {
        match crate::winrt_tts::synthesize_to_wav_blocking(&text, voice_name.as_deref(), speaking_rate) {
            Ok(wav_bytes) => {
                // Play the WAV bytes through WASAPI
                if let Err(e) = play_wav_bytes(&wav_bytes) {
                    eprintln!("[speech] WinRT playback failed: {e}, falling back to SAPI5");
                    speak_async_sapi5(&text);
                }
            }
            Err(e) => {
                eprintln!("[speech] WinRT synthesis failed: {e:?}, falling back to SAPI5");
                speak_async_sapi5(&text);
            }
        }
    });
}

/// Neural TTS engines (Piper, Kokoro, Supertonic) — synthesize raw PCM
/// then play through WASAPI.
fn speak_async_neural(text: &str, engine: NeuralEngine) {
    let rate = SPEECH_RATE.with(|c| c.get());
    let _volume = SPEECH_VOLUME.with(|c| c.get());
    let text = text.to_string();
    std::thread::spawn(move || {
        // Resolve the model paths from app_paths
        let app_paths = match crate::app_paths_for_dialogs() {
            Ok(p) => p,
            Err(_) => {
                eprintln!("[speech] Failed to resolve app paths, falling back to SAPI5");
                speak_async_sapi5(&text);
                return;
            }
        };

        // Synthesize to PCM samples
        let home_dir = app_paths.home_directory.to_string_lossy().into_owned();
        let (pcm, sample_rate) = match engine.synthesize(&text, &home_dir, rate) {
            Ok(result) => result,
            Err(e) => {
                eprintln!("[speech] {:?} synthesis failed: {e}, falling back to SAPI5", engine);
                speak_async_sapi5(&text);
                return;
            }
        };

        // Convert PCM f32 samples to WAV bytes
        let wav_bytes = pcm_to_wav(&pcm, sample_rate);
        if let Err(e) = play_wav_bytes(&wav_bytes) {
            eprintln!("[speech] {:?} playback failed: {e}, falling back to SAPI5", engine);
            speak_async_sapi5(&text);
        }
    });
}

#[derive(Debug, Clone, Copy)]
enum NeuralEngine {
    Piper,
    Kokoro,
    Supertonic,
}

impl NeuralEngine {
    /// Synthesize text to PCM samples. Returns `(f32_samples, sample_rate)`.
    fn synthesize(&self, text: &str, home_dir: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32), String> {
        let speed = 1.0 + (sapi_rate as f32) * 0.1;
        match self {
            NeuralEngine::Piper => {
                let model_dir = std::path::Path::new(home_dir).join("tools").join("piper");
                // Find the first available voice model
                let onnx = model_dir.join("en_US-amy-low.onnx");
                let json = model_dir.join("en_US-amy-low.onnx.json");
                if !onnx.exists() {
                    return Err("Piper voice model not found. Download via Plugin Manager.".into());
                }
                let mut inference = crate::piper_inference::PiperInference::load(&onnx, &json)?;
                let dll_path = model_dir.join("libespeak-ng.dll");
                let data_root = model_dir.join("espeak-ng-data");
                let sentences = crate::piper_espeak::phonemize(
                    &dll_path,
                    &data_root,
                    &inference.config.espeak_voice,
                    text,
                )?;
                // Piper's length_scale is a duration multiplier (bigger =
                // slower), the inverse of the "speed" concept every other
                // engine here uses (bigger = faster).
                let length_scale_override = if speed > 0.0 { Some(1.0 / speed) } else { None };
                let mut pcm = Vec::new();
                for sentence in &sentences {
                    pcm.extend(inference.synthesize(sentence, None, length_scale_override)?);
                }
                Ok((pcm, inference.sample_rate()))
            }
            NeuralEngine::Kokoro => {
                let model_dir = std::path::Path::new(home_dir).join("tools").join("kokoro");
                let model = model_dir.join("kokoro.onnx");
                let voices = model_dir.join("voices.json");
                if !model.exists() {
                    return Err("Kokoro model not found. Download via Plugin Manager.".into());
                }
                let mut inference = crate::kokoro_inference::KokoroInference::load(&model, &voices)?;
                let voice_id = inference.voice_ids().first().copied().unwrap_or("af_heart").to_string();
                let pcm = inference.synthesize(text, &voice_id, speed)?;
                Ok((pcm, 24000)) // Kokoro uses 24kHz
            }
            NeuralEngine::Supertonic => {
                let model_dir = std::path::Path::new(home_dir).join("tools").join("supertonic");
                if !model_dir.exists() {
                    return Err("Supertonic model not found. Download via Plugin Manager.".into());
                }
                let mut inference = crate::supertonic_inference::SupertonicInference::load(&model_dir)?;
                let style_json = "{}"; // default style
                let style = crate::supertonic_inference::SupertonicInference::load_style(style_json)?;
                let (pcm, _duration) = inference.synthesize(text, "en", &style, 8, speed, 0.3)?;
                Ok((pcm, inference.sample_rate() as u32))
            }
        }
    }
}

/// Convert f32 PCM samples to a WAV file (16-bit, mono).
fn pcm_to_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let num_samples = samples.len();
    let bytes_per_sample = 2i32;
    let channels = 1i32;
    let data_size = (num_samples * bytes_per_sample as usize) as u32;
    let byte_rate = sample_rate * (bytes_per_sample as u32) * (channels as u32);
    let block_align = (bytes_per_sample * channels) as u16;
    let bits_per_sample = (bytes_per_sample * 8) as u16;

    let mut wav = Vec::with_capacity(44 + data_size as usize);
    // RIFF header
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_size).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    // fmt chunk
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // chunk size
    wav.extend_from_slice(&1u16.to_le_bytes());   // PCM format
    wav.extend_from_slice(&(channels as u16).to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());
    // data chunk
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    // Convert f32 to i16
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let i16_sample = (clamped * 32767.0) as i16;
        wav.extend_from_slice(&i16_sample.to_le_bytes());
    }
    wav
}

/// Play WAV bytes through WASAPI output.
fn play_wav_bytes(wav_bytes: &[u8]) -> Result<(), String> {
    // Parse the WAV header to extract PCM samples and sample rate
    if wav_bytes.len() < 44 {
        return Err("WAV data too short".into());
    }
    if &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err("Not a valid WAV file".into());
    }

    // Find the fmt chunk
    let mut pos = 12;
    let mut sample_rate = 24000u32;
    let mut channels = 1u16;
    let mut bits_per_sample = 16u16;
    let mut data_offset = 0usize;
    let mut data_len = 0usize;

    while pos + 8 <= wav_bytes.len() {
        let chunk_id = &wav_bytes[pos..pos+4];
        let chunk_size = u32::from_le_bytes([wav_bytes[pos+4], wav_bytes[pos+5], wav_bytes[pos+6], wav_bytes[pos+7]]) as usize;
        if chunk_id == b"fmt " {
            if pos + 8 + chunk_size <= wav_bytes.len() {
                let fmt = &wav_bytes[pos+8..];
                channels = u16::from_le_bytes([fmt[2], fmt[3]]);
                sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);
            }
        } else if chunk_id == b"data" {
            data_offset = pos + 8;
            data_len = chunk_size;
            break;
        }
        pos += 8 + chunk_size;
        if chunk_size % 2 != 0 { pos += 1; } // padding
    }

    if data_offset == 0 || data_len == 0 {
        return Err("No data chunk in WAV".into());
    }

    // Convert 16-bit PCM to f32 samples
    let data = &wav_bytes[data_offset..data_offset + data_len.min(wav_bytes.len() - data_offset)];
    let samples: Vec<f32> = if bits_per_sample == 16 {
        data.chunks_exact(2)
            .map(|c| {
                let v = i16::from_le_bytes([c[0], c[1]]);
                v as f32 / 32768.0
            })
            .collect()
    } else {
        return Err(format!("Unsupported bits per sample: {bits_per_sample}"));
    };

    // Play through WASAPI
    let output = crate::wasapi_output::WasapiOutput::new();
    output.play_blocking(&samples, sample_rate)
        .map_err(|e| format!("WASAPI playback failed: {e}"))?;

    Ok(())
}

/// Stop all speech immediately.
pub(crate) fn stop_speech() {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.stop();
        }
    });
    SPEECH_PAUSED.with(|c| c.set(false));
}

thread_local! {
    /// Whether the last `pause_resume_speech()` call left SAPI5 paused -
    /// `ISpVoice` has no "am I paused" query of its own, so this is tracked
    /// here, the same way `main.rs`'s other toggle-menu-item state is
    /// tracked in a thread-local next to the state it mirrors.
    static SPEECH_PAUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Toggles SAPI5 playback between paused and resumed - real
/// `ISpVoice::Pause`/`Resume`, not the stop+restart approximation this
/// previously fell back to (the comment at that call site claimed
/// `windows-rs` has no SAPI5 pause/resume bindings; false, confirmed by
/// reading the generated bindings directly - both methods are present).
/// Neural engines (Piper/Kokoro/Supertonic) don't go through `ISpVoice` at
/// all - they render to WAV and play via `wasapi_output`, which has no
/// pause primitive yet; toggling Pause/Resume while a neural voice is
/// speaking is a no-op for now, flagged here rather than silently wrong.
pub(crate) fn pause_resume_speech() {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let paused = SPEECH_PAUSED.with(|c| c.get());
            if paused {
                let _ = voice.resume();
                SPEECH_PAUSED.with(|c| c.set(false));
            } else {
                let _ = voice.pause();
                SPEECH_PAUSED.with(|c| c.set(true));
            }
        }
    });
}

// -----------------------------------------------------------------------
// Speech navigation — direct port of C# `NavigateAndSpeak` + `SpeakAtCaret`
// -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SpeakUnit {
    Char,
    Word,
    Line,
    Sentence,
    Paragraph,
    Page,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavDirection {
    Previous,
    Current,
    Next,
}

/// Move the caret by one unit in the given direction and speak the text
/// at the new position. Direct port of `NavigateAndSpeak`.
pub(crate) fn navigate_and_speak(bridge: &Arc<RichEditBridge>, unit: SpeakUnit, dir: NavDirection) {
    if dir == NavDirection::Current {
        speak_at_caret(bridge, unit);
        return;
    }
    let forward = dir == NavDirection::Next;
    let full = bridge.get_text_range(0, -1);
    let (caret, _) = bridge.get_selection();
    let new_caret = move_caret(&full, caret, unit, forward);
    bridge.select(new_caret, new_caret);
    bridge.focus();
    speak_at_caret(bridge, unit);
}

/// Speak the text at the current caret position for the given unit.
/// Direct port of `SpeakAtCaret`.
pub(crate) fn speak_at_caret(bridge: &Arc<RichEditBridge>, unit: SpeakUnit) {
    let caret = bridge.get_selection().0;
    let total = bridge.get_document_length();
    let full = bridge.get_text_range(0, -1);

    let text = match unit {
        SpeakUnit::Char => {
            let end = (caret + 1).min(total);
            bridge.get_text_range(caret, end)
        }
        SpeakUnit::Word => {
            if let Some((_, _, word)) = bridge.get_word_at(caret) {
                word
            } else {
                String::new()
            }
        }
        SpeakUnit::Line | SpeakUnit::Sentence | SpeakUnit::Paragraph => {
            // All three are approximated as "the enclosing RichEdit paragraph"
            // (delimited by '\r'), matching the C# `GetParagraphAtCaretNative`.
            get_paragraph_at(&full, caret)
        }
        SpeakUnit::Page => {
            // Single-page model: read the whole document
            full.clone()
        }
    };

    if !text.trim().is_empty() {
        speak_async(&text);
    }
}

/// Compute the new caret offset one unit forward/backward from the current
/// position. Direct port of `MoveNativeCaret`.
fn move_caret(full: &str, caret: i32, unit: SpeakUnit, forward: bool) -> i32 {
    let len = full.len() as i32;
    let caret = caret.clamp(0, len);
    match unit {
        SpeakUnit::Char => {
            (caret + if forward { 1 } else { -1 }).clamp(0, len)
        }
        SpeakUnit::Word => {
            let chars: Vec<char> = full.chars().collect();
            let ci = caret as usize;
            if forward {
                let mut i = ci;
                while i < chars.len() && chars[i].is_alphanumeric() { i += 1; }
                while i < chars.len() && !chars[i].is_alphanumeric() { i += 1; }
                i as i32
            } else {
                if ci == 0 { return 0; }
                let mut i = ci - 1;
                while i > 0 && !chars[i].is_alphanumeric() { i -= 1; }
                while i > 0 && chars[i - 1].is_alphanumeric() { i -= 1; }
                i as i32
            }
        }
        SpeakUnit::Line | SpeakUnit::Sentence | SpeakUnit::Paragraph => {
            // All approximated as paragraph (delimited by '\r')
            if forward {
                let idx = full[caret as usize..].find('\r');
                match idx {
                    Some(i) => (caret + i as i32 + 1).min(len),
                    None => len,
                }
            } else {
                if caret == 0 { return 0; }
                let before = &full[..caret as usize];
                let idx = before.rfind('\r');
                match idx {
                    Some(i) => i as i32 + 1,
                    None => 0,
                }
            }
        }
        SpeakUnit::Page => caret, // no page navigation in single-page model
    }
}

/// Get the paragraph (line delimited by '\r') containing the given offset.
/// Direct port of `GetParagraphAtCaretNative`.
fn get_paragraph_at(full: &str, caret: i32) -> String {
    let caret = caret.clamp(0, full.len() as i32) as usize;
    let start = full[..caret].rfind('\r').map(|i| i + 1).unwrap_or(0);
    let end = full[caret..].find('\r').map(|i| caret + i).unwrap_or(full.len());
    full[start..end].to_string()
}

// -----------------------------------------------------------------------
// Rate / Volume / Pitch — direct port of C# `AdjustSpeechRate` etc.
// -----------------------------------------------------------------------

/// Adjust the speech rate by `delta` (clamped to -10..+10). Applies to the
/// live SAPI voice and persists to `prefs.speech_rate`.
pub(crate) fn adjust_rate(delta: i32) {
    let new_rate = (SPEECH_RATE.with(|c| c.get()) + delta).clamp(-10, 10);
    SPEECH_RATE.with(|c| c.set(new_rate));
    apply_rate_to_voice(new_rate);
    save_rate_pref(new_rate);
}

pub(crate) fn reset_rate() {
    SPEECH_RATE.with(|c| c.set(0));
    apply_rate_to_voice(0);
    save_rate_pref(0);
}

pub(crate) fn set_rate(value: i32) {
    let value = value.clamp(-10, 10);
    SPEECH_RATE.with(|c| c.set(value));
    apply_rate_to_voice(value);
    save_rate_pref(value);
}

/// Adjust the volume by `delta` (clamped to 0..100).
pub(crate) fn adjust_volume(delta: i32) {
    let new_vol = (SPEECH_VOLUME.with(|c| c.get()) + delta).clamp(0, 100);
    SPEECH_VOLUME.with(|c| c.set(new_vol));
    apply_volume_to_voice(new_vol);
    save_volume_pref(new_vol);
}

pub(crate) fn reset_volume() {
    SPEECH_VOLUME.with(|c| c.set(100));
    apply_volume_to_voice(100);
    save_volume_pref(100);
}

pub(crate) fn set_volume(value: i32) {
    let value = value.clamp(0, 100);
    SPEECH_VOLUME.with(|c| c.set(value));
    apply_volume_to_voice(value);
    save_volume_pref(value);
}

/// Adjust the pitch by `delta` (clamped to -100..+100). Pitch is a
/// UI-level offset (the C# version stores it but SAPI5 has no direct
/// pitch API — it's used for SSML pitch tags in the SAPI Tags submenu).
pub(crate) fn adjust_pitch(delta: i32) {
    let new_pitch = (SPEECH_PITCH.with(|c| c.get()) + delta).clamp(-100, 100);
    SPEECH_PITCH.with(|c| c.set(new_pitch));
}

pub(crate) fn reset_pitch() {
    SPEECH_PITCH.with(|c| c.set(0));
}

pub(crate) fn set_pitch(value: i32) {
    let value = value.clamp(-100, 100);
    SPEECH_PITCH.with(|c| c.set(value));
}

fn apply_rate_to_voice(rate: i32) {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.set_rate(rate);
        }
    });
}

fn apply_volume_to_voice(volume: i32) {
    crate::SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.set_volume(volume as u32);
        }
    });
}

fn save_rate_pref(rate: i32) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting_int("prefs.speech_rate", rate);
    }
}

fn save_volume_pref(volume: i32) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting_int("prefs.speech_volume", volume);
    }
}

/// Load saved rate/volume from preferences on startup.
pub(crate) fn load_speech_prefs() {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let rate = db.get_setting_int("prefs.speech_rate", 0).clamp(-10, 10);
        let volume = db.get_setting_int("prefs.speech_volume", 100).clamp(0, 100);
        SPEECH_RATE.with(|c| c.set(rate));
        SPEECH_VOLUME.with(|c| c.set(volume));
    }
}

// -----------------------------------------------------------------------
// Quoted text navigation — find next/prev block of quoted text
// (paragraphs styled as "Quote"). Direct port of the C# SAPI Tags >
// Find Next/Previous Quoted Text.
// -----------------------------------------------------------------------

/// Find the next/previous quoted paragraph (style == "Quote") and move
/// the caret there, optionally speaking it.
pub(crate) fn find_quoted_text(bridge: &Arc<RichEditBridge>, forward: bool) {
    let ranges = bridge.get_paragraph_style_ranges();
    let (caret, _) = bridge.get_selection();
    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && style == "Quote")
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && style == "Quote")
    };
    if let Some((start, end, _)) = target {
        bridge.select(*start, *end);
        bridge.focus();
        let text = bridge.get_text_range(*start, *end);
        speak_async(&text);
    }
}

// -----------------------------------------------------------------------
// Status bar update — mirrors C# `UpdateSpeechStatus`
// -----------------------------------------------------------------------

/// Build the speech status string for the status bar.
pub(crate) fn speech_status_string() -> String {
    let rate = SPEECH_RATE.with(|c| c.get());
    let volume = SPEECH_VOLUME.with(|c| c.get());
    let pitch = SPEECH_PITCH.with(|c| c.get());
    format!("Rate:{rate:+}  Vol:{volume}%  Pitch:{pitch:+}")
}