#[path = "../src/wasapi_output.rs"]
mod wasapi_output;

use std::time::Instant;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()?; }

    let devices = wasapi_output::enumerate_devices()?;
    let target = devices.iter().find(|d| d.name.contains("Speakers")).or(devices.first()).unwrap();
    println!("[test] targeting real device: {}", target.name);

    let sample_rate = 16000u32;
    let sine: Vec<f32> = (0..sample_rate/2)
        .map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / sample_rate as f32).sin() * 0.2)
        .collect();

    let mut out = wasapi_output::WasapiOutput::new();
    out.set_output_device(Some(target.id.clone()));
    let start = Instant::now();
    out.play_blocking(&sine, sample_rate)?;
    println!("[test] real-device playback elapsed={:.3}s (expected ~0.5s)", start.elapsed().as_secs_f32());

    println!("[test] now with a deliberately bogus device id (should fall back to default, not error)...");
    let mut out2 = wasapi_output::WasapiOutput::new();
    out2.set_output_device(Some("this-device-does-not-exist".to_string()));
    out2.play_blocking(&sine, sample_rate)?;
    println!("[test] fallback-to-default path succeeded without error.");

    Ok(())
}
