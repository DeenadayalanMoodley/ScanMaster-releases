//! Real end-to-end verification for `sapi5.rs` - enumerates this
//! machine's actual installed SAPI5 voices, selects one by ID, sets
//! rate/volume, and speaks both synchronously and asynchronously.
//!
//! Usage: cargo run --example sapi5_test

#[path = "../src/sapi5.rs"]
mod sapi5;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

fn main() -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }

    let voices = sapi5::list_voices()?;
    println!("[test] {} real SAPI5 voice(s) found.", voices.len());
    for v in voices.iter().take(5) {
        println!("  {} ({}, {})", v.name, v.language, v.gender);
    }
    if voices.len() > 5 {
        println!("  ... and {} more", voices.len() - 5);
    }

    let engine = sapi5::Sapi5Voice::new()?;
    if let Some(first) = voices.first() {
        engine.set_voice_by_id(&first.id)?;
        println!("[test] selected voice by id: {}", first.name);
    }
    engine.set_rate(2)?;
    engine.set_volume(80)?;

    engine.speak_blocking("Testing synchronous SAPI 5 speech.")?;
    println!("[test] synchronous speak ok.");

    engine.speak_async("Testing asynchronous SAPI 5 speech, then stop.")?;
    engine.wait_until_done(5000)?;
    println!("[test] asynchronous speak + wait ok.");

    engine.speak_async("This utterance should be interrupted.")?;
    engine.stop()?;
    println!("[test] stop ok.");

    Ok(())
}
