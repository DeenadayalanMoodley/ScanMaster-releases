//! Real end-to-end verification of the full Kokoro pipeline: the
//! from-scratch misaki-derived G2P phonemizer (against the actual bundled
//! us_gold.json/us_silver.json lexicons), real ONNX inference against the
//! actual downloaded kokoro-v1.0.onnx + voices-v1.0.bin, and a real WAV
//! file written to disk.
//!
//! Usage: cargo run --example kokoro_engine_test

#[path = "../src/kokoro_inference.rs"]
mod kokoro_inference;

use scanmaster_core::kokoro;
use std::path::Path;

fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> std::io::Result<()> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let i = (clamped * i16::MAX as f32) as i16;
        pcm.extend_from_slice(&i.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let byte_rate = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    std::fs::write(path, wav)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let lex_dir = Path::new("scratch_regression/kokoro");
    let gold = lex_dir.join("us_gold.json");
    let silver = lex_dir.join("us_silver.json");
    let model = lex_dir.join("kokoro-v1.0.onnx");
    let voices = lex_dir.join("voices-v1.0.bin");
    for p in [&gold, &silver, &model, &voices] {
        assert!(p.exists(), "missing real test asset: {}", p.display());
    }

    println!("[test] loading real misaki lexicons...");
    let g2p = kokoro::load_g2p(&gold, &silver)?;

    let text = "Testing the Kokoro neural voice, end to end.";
    println!("[test] phonemizing: {text:?}");
    let phonemes = g2p.phonemize(text);
    println!("[test] phonemes: {phonemes:?}");
    assert!(!phonemes.is_empty());

    println!("[test] loading real ONNX model + voice pack...");
    let mut engine = kokoro_inference::KokoroInference::load(&model, &voices)?;
    let voice_ids = engine.voice_ids();
    println!("[test] {} real voice(s) in the pack.", voice_ids.len());
    assert!(!voice_ids.is_empty());
    let voice = if voice_ids.contains(&"af_heart") { "af_heart".to_string() } else { voice_ids[0].to_string() };
    println!("[test] using voice: {voice}");

    let samples = engine.synthesize(&phonemes, &voice, 1.0)?;
    println!("[test] synthesized {} samples", samples.len());
    assert!(!samples.is_empty(), "expected real non-empty audio output");

    let duration_secs = samples.len() as f32 / kokoro_inference::SAMPLE_RATE as f32;
    println!("[test] duration: {:.2}s at {} Hz", duration_secs, kokoro_inference::SAMPLE_RATE);
    assert!(duration_secs > 0.5, "expected at least half a second of real audio, got {duration_secs}s");

    let out_path = lex_dir.join("kokoro_test_output.wav");
    write_wav(&out_path, &samples, kokoro_inference::SAMPLE_RATE)?;
    println!("[test] wrote real WAV file to {}", out_path.display());

    Ok(())
}
