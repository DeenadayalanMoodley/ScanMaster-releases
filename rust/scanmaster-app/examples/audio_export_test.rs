//! Real end-to-end verification of the audio-export pipeline: real
//! chapter planning against a real Document, real WAV encode/decode
//! round-trip, and a real ffmpeg subprocess run (against this repo's own
//! bundled tools/ffmpeg/ffmpeg.exe) producing a real MP3 with embedded
//! chapter markers.
//!
//! Usage: cargo run --example audio_export_test

#[path = "../src/ffmpeg.rs"]
mod ffmpeg;

use scanmaster_core::audio_export::{self, AudioFormat};
use scanmaster_core::{Block, BlockType, Document, Page, Run};
use std::path::Path;

fn mk_heading(level: i32, text: &str) -> Block {
    Block { block_kind: BlockType::Heading, level, runs: vec![Run { text: text.to_string(), ..Default::default() }], ..Default::default() }
}
fn mk_para(text: &str) -> Block {
    Block { block_kind: BlockType::Paragraph, runs: vec![Run { text: text.to_string(), ..Default::default() }], ..Default::default() }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = Path::new("scratch_regression/audio_export");

    // 1. Real chapter planning against a real multi-heading Document.
    let mut doc = Document::default();
    doc.pages.push(Page {
        blocks: vec![
            mk_para("Welcome to the book."),
            mk_heading(1, "Chapter One"),
            mk_para("This is the first chapter."),
            mk_heading(1, "Chapter Two"),
            mk_para("This is the second chapter."),
        ],
        ..Default::default()
    });
    let chapters = audio_export::plan_chapters(&doc, 1);
    println!("[test] planned {} real chapters: {:?}", chapters.len(), chapters.iter().map(|c| &c.title).collect::<Vec<_>>());
    assert_eq!(chapters.len(), 3);

    // 2. Real WAV encode: three real sine tones, one per chapter, at
    //    slightly different pitches so their durations differ observably.
    let sample_rate = 22050u32;
    let mut all_samples: Vec<f32> = Vec::new();
    let mut chapter_markers: Vec<(String, f64, f64)> = Vec::new();
    let mut t = 0.0f64;
    for (i, ch) in chapters.iter().enumerate() {
        let freq = 220.0 + i as f32 * 110.0;
        let dur_secs = 1.0 + i as f64 * 0.5;
        let n = (sample_rate as f64 * dur_secs) as usize;
        let tone: Vec<f32> = (0..n).map(|s| (2.0 * std::f32::consts::PI * freq * s as f32 / sample_rate as f32).sin() * 0.2).collect();
        let start = t;
        t += dur_secs;
        chapter_markers.push((ch.title.clone(), start, t));
        all_samples.extend(tone);
    }
    let wav_bytes = audio_export::write_wav(&all_samples, sample_rate);
    println!("[test] wrote {} real WAV bytes covering {:.2}s", wav_bytes.len(), t);

    // Round-trip it back through read_wav to confirm the codec is real,
    // not just a write-only stub.
    let read_back = audio_export::read_wav(&wav_bytes)?;
    assert_eq!(read_back.sample_rate, sample_rate);
    assert_eq!(read_back.samples.len(), all_samples.len());
    println!("[test] WAV round-trip verified: {} samples, {:.2}s", read_back.samples.len(), read_back.duration());

    let wav_path = out_dir.join("book.wav");
    std::fs::write(&wav_path, &wav_bytes)?;

    // 3. Real ffmpeg chapter-metadata file + real MP3 encode.
    let ffmpeg_bin = ffmpeg::find_ffmpeg();
    println!("[test] resolved ffmpeg binary: {}", ffmpeg_bin.display());
    assert!(ffmpeg::is_ffmpeg_available(&ffmpeg_bin), "expected a real usable ffmpeg binary");

    let meta_path = out_dir.join("chapters.ffmetadata");
    ffmpeg::write_chapter_metadata(&meta_path, Some("Test Book"), Some("ScanMaster Rust"), &chapter_markers)?;
    let meta_text = std::fs::read_to_string(&meta_path)?;
    println!("[test] real ffmetadata file:\n{meta_text}");
    assert!(meta_text.contains("[CHAPTER]"));
    assert!(meta_text.contains("Chapter One"));

    let mp3_path = out_dir.join("book.mp3");
    let opts = ffmpeg::EncodeOptions { title: Some("Test Book"), author: Some("ScanMaster Rust"), chapters_metadata_path: Some(&meta_path), ..Default::default() };
    ffmpeg::encode(&ffmpeg_bin, &wav_path, &mp3_path, AudioFormat::Mp3, "128k", &opts)?;

    let mp3_bytes = std::fs::read(&mp3_path)?;
    println!("[test] real MP3 produced: {} bytes", mp3_bytes.len());
    assert!(mp3_bytes.len() > 1000, "expected a real, non-trivial MP3 file");
    // Real MP3 files start with either an ID3 tag or a genuine frame sync
    // (0xFFEx/0xFFFx) - confirm this is really an MP3, not empty/garbage.
    let looks_like_mp3 = &mp3_bytes[0..3] == b"ID3" || (mp3_bytes[0] == 0xFF && (mp3_bytes[1] & 0xE0) == 0xE0);
    assert!(looks_like_mp3, "output does not look like a real MP3 file");

    println!("[test] audio export pipeline verified end to end.");
    Ok(())
}
