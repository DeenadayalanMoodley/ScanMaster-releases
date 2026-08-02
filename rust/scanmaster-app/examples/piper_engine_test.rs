//! Real end-to-end verification of the full Piper pipeline: real
//! espeak-ng phonemization (via the actual downloaded libespeak-ng.dll +
//! espeak-ng-data, staged in scratch_regression/piper/ from the project's
//! own GitHub release mirror - not a mock), real tokenization, real ONNX
//! inference against the actual en_US-lessac-high.onnx model, and a real
//! WAV file written to disk for manual listening if desired.
//!
//! Usage: cargo run --example piper_engine_test

#[path = "../src/piper_espeak.rs"]
mod piper_espeak;
#[path = "../src/piper_inference.rs"]
mod piper_inference;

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
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    std::fs::write(path, wav)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new("scratch_regression/piper");
    let dll_path = assets.join("libespeak-ng.dll");
    let data_root = assets.join("espeak-ng-data");
    let onnx_path = assets.join("en_US-lessac-high.onnx");
    let json_path = assets.join("en_US-lessac-high.onnx.json");

    for p in [&dll_path, &onnx_path, &json_path] {
        assert!(p.exists(), "missing real test asset: {}", p.display());
    }
    assert!(data_root.exists(), "missing real test asset dir: {}", data_root.display());

    let text = "Testing the Piper neural voice, end to end.";
    println!("[test] phonemizing via real espeak-ng: {text:?}");
    let sentences = piper_espeak::phonemize(&dll_path, &data_root, "en-us", text)?;
    println!("[test] {} sentence(s), first sentence {} phoneme codepoints:", sentences.len(), sentences[0].len());
    println!("  {}", sentences[0].join(""));
    assert!(!sentences.is_empty());
    assert!(!sentences[0].is_empty());

    println!("[test] loading real ONNX model + voice config...");
    let mut engine = piper_inference::PiperInference::load(&onnx_path, &json_path)?;
    println!(
        "[test] voice config: sample_rate={} espeak_voice={} num_speakers={}",
        engine.sample_rate(),
        engine.config.espeak_voice,
        engine.config.num_speakers
    );

    let mut all_samples = Vec::new();
    for sentence in &sentences {
        let samples = engine.synthesize(sentence, None, None)?;
        println!("[test] synthesized {} samples for a {}-phoneme sentence", samples.len(), sentence.len());
        assert!(!samples.is_empty(), "expected real non-empty audio output");
        all_samples.extend(samples);
    }

    let duration_secs = all_samples.len() as f32 / engine.sample_rate() as f32;
    println!("[test] total: {} samples, {:.2}s at {} Hz", all_samples.len(), duration_secs, engine.sample_rate());
    assert!(duration_secs > 0.5, "expected at least half a second of real audio for this sentence, got {duration_secs}s");

    let out_path = assets.join("piper_test_output.wav");
    write_wav(&out_path, &all_samples, engine.sample_rate())?;
    println!("[test] wrote real WAV file to {}", out_path.display());

    Ok(())
}
