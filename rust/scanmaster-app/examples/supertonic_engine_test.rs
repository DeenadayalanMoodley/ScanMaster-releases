//! Real end-to-end verification of the Supertonic pipeline: real text
//! preprocessing/chunking, real 4-model ONNX inference (duration
//! predictor, text encoder, iterative-denoising vector estimator,
//! vocoder) against the actual downloaded model files, and a real WAV
//! file written to disk.
//!
//! Usage: cargo run --example supertonic_engine_test

#[path = "../src/supertonic_inference.rs"]
mod supertonic_inference;

use std::path::Path;

fn write_wav(path: &Path, samples: &[f32], sample_rate: i64) -> std::io::Result<()> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let i = (clamped * i16::MAX as f32) as i16;
        pcm.extend_from_slice(&i.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let sample_rate = sample_rate as u32;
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
    let dir = Path::new("scratch_regression/supertonic");
    for f in ["duration_predictor.onnx", "text_encoder.onnx", "vector_estimator.onnx", "vocoder.onnx", "tts.json", "unicode_indexer.json", "F1.json"] {
        assert!(dir.join(f).exists(), "missing real test asset: {f}");
    }

    println!("[test] loading real Supertonic ONNX models + config...");
    let mut engine = supertonic_inference::SupertonicInference::load(dir)?;
    println!("[test] sample_rate = {}", engine.sample_rate());

    let style_json = std::fs::read_to_string(dir.join("F1.json"))?;
    let style = supertonic_inference::SupertonicInference::load_style(&style_json)?;
    println!("[test] loaded real voice style: ttl_shape={:?} dp_shape={:?}", style.ttl_shape, style.dp_shape);

    let text = "Testing the Supertonic neural voice, end to end.";
    println!("[test] synthesizing: {text:?}");
    let (samples, duration) = engine.synthesize(text, "en", &style, 8, 1.05, 0.3)?;
    println!("[test] synthesized {} samples, reported duration {:.2}s", samples.len(), duration);
    assert!(!samples.is_empty(), "expected real non-empty audio output");

    let real_duration = samples.len() as f32 / engine.sample_rate() as f32;
    println!("[test] actual sample-derived duration: {:.2}s at {} Hz", real_duration, engine.sample_rate());
    assert!(real_duration > 0.5, "expected at least half a second of real audio, got {real_duration}s");

    let out_path = dir.join("supertonic_test_output.wav");
    write_wav(&out_path, &samples, engine.sample_rate())?;
    println!("[test] wrote real WAV file to {}", out_path.display());

    Ok(())
}
