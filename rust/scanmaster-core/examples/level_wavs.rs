//! Levels 16-bit mono WAV files one after another, as reading does, and prints each piece's speech loudness
//! before and after: `cargo run --release -p scanmaster-core --example level_wavs -- a.wav b.wav ...`
use scanmaster_core::loudness::{measure, Leveler};

fn read(path: &str) -> (Vec<f32>, u32) {
    let b = std::fs::read(path).expect("read");
    let rate = u32::from_le_bytes(b[24..28].try_into().unwrap());
    let pcm = b[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    (pcm, rate)
}

fn main() {
    let mut leveler = Leveler::new();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for path in std::env::args().skip(1) {
        let (mut pcm, rate) = read(&path);
        let b = measure(&pcm, rate).expect("speech");
        leveler.level(&mut pcm, rate);
        let a = measure(&pcm, rate).expect("speech");
        println!("{path}: {:.1} -> {:.1} dB, peak {:.2} -> {:.2}", b.speech_db, a.speech_db, b.peak, a.peak);
        before.push(b.speech_db);
        after.push(a.speech_db);
    }
    let sd = |v: &[f32]| {
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
    };
    println!("spread (sd) {:.2} dB -> {:.2} dB; range {:.1} -> {:.1} dB", sd(&before), sd(&after),
        before.iter().cloned().fold(f32::MIN, f32::max) - before.iter().cloned().fold(f32::MAX, f32::min),
        after.iter().cloned().fold(f32::MIN, f32::max) - after.iter().cloned().fold(f32::MAX, f32::min));
}
