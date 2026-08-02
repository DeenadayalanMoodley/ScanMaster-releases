//! Real end-to-end verification for `winrt_tts.rs` - enumerates this
//! machine's actual installed WinRT voices, synthesizes real speech at a
//! non-default rate, and confirms the returned bytes are a genuine
//! RIFF/WAVE stream (not just "didn't error").
//!
//! Usage: cargo run --example winrt_tts_test

#[path = "../src/winrt_tts.rs"]
mod winrt_tts;

fn main() -> windows::core::Result<()> {
    if !winrt_tts::is_available() {
        println!("[test] WinRT SpeechSynthesis not available on this machine.");
        return Ok(());
    }

    let voices = winrt_tts::list_voices()?;
    println!("[test] {} real WinRT voice(s) found.", voices.len());
    for v in &voices {
        println!("  {} ({}, {}, engine={})", v.name, v.language, v.gender, v.engine);
    }

    let voice_name = voices.first().map(|v| v.name.clone());
    let rate = winrt_tts::sapi_rate_to_speaking_rate(5);
    println!("[test] sapi rate 5 -> speaking_rate {rate}");

    let wav = winrt_tts::synthesize_to_wav_blocking(
        "Testing WinRT speech synthesis at a faster rate.",
        voice_name.as_deref(),
        rate,
    )?;
    println!("[test] synthesized {} bytes.", wav.len());
    assert!(wav.len() > 44, "expected a real WAV stream, got only {} bytes", wav.len());
    assert_eq!(&wav[0..4], b"RIFF", "expected a real RIFF header");
    assert_eq!(&wav[8..12], b"WAVE", "expected a real WAVE tag");
    println!("[test] confirmed real RIFF/WAVE header.");

    let ssml = format!(
        "<speak version='1.0' xml:lang='en-US'><voice name='{}'>SSML test.</voice></speak>",
        voice_name.unwrap_or_default()
    );
    let ssml_wav = winrt_tts::synthesize_ssml_to_wav_blocking(&ssml)?;
    assert_eq!(&ssml_wav[0..4], b"RIFF");
    println!("[test] SSML synthesis ok, {} bytes.", ssml_wav.len());

    Ok(())
}
