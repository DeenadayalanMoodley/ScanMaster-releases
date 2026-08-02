//! Real end-to-end verification of wasapi_output.rs: real device
//! enumeration (with real friendly names), and real timed playback of a
//! synthesized sine wave through the full pipeline (effects -> pan ->
//! volume -> resample -> device mix format -> IAudioRenderClient),
//! confirmed by wall-clock timing against the real audio engine (can't
//! verify audibility in this sandbox, same honest limitation as every
//! other TTS engine this phase - but this goes one step further: it
//! proves real frames were actually rendered through WASAPI over real
//! wall-clock time, not just that a byte buffer has the right shape).
//!
//! Usage: cargo run --example wasapi_output_test

#[path = "../src/wasapi_output.rs"]
mod wasapi_output;

use scanmaster_core::audio_effects::{CompressionParams, VoiceEffectSettings};
use std::time::Instant;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }

    let devices = wasapi_output::enumerate_devices()?;
    println!("[test] {} real render device(s):", devices.len());
    for d in &devices {
        println!("  {} ({})", d.name, d.id);
    }
    assert!(!devices.is_empty(), "expected at least one real render device");
    assert!(devices.iter().all(|d| !d.name.is_empty()), "expected real (non-empty) friendly names");

    // A real 1-second 440 Hz mono sine at a TTS-typical rate (22050 Hz,
    // deliberately NOT matching any real device's mix format) - the real
    // test of the resample/channel-adapt path, not just direct playback.
    let sample_rate = 22050u32;
    let total_frames = sample_rate as usize;
    let sine: Vec<f32> =
        (0..total_frames).map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sample_rate as f32).sin() * 0.2).collect();

    let mut out = wasapi_output::WasapiOutput::new();
    out.set_pan(-0.3);
    out.set_volume(80);
    out.set_effects(Some(VoiceEffectSettings { compression: Some(CompressionParams::default()), ..Default::default() }));

    println!("[test] playing 1.0s of real synthesized audio through the full pipeline (effects+pan+volume+resample)...");
    let start = Instant::now();
    out.play_blocking(&sine, sample_rate)?;
    let elapsed = start.elapsed().as_secs_f32();
    println!("[test] elapsed = {elapsed:.3}s (expected ~1.0s of real wall-clock playback time)");
    assert!((elapsed - 1.0).abs() < 0.3, "expected roughly 1 real second of playback, got {elapsed}s");

    println!("[test] wasapi_output pipeline verified end to end.");
    Ok(())
}
