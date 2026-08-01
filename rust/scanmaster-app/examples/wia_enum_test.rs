//! Real end-to-end verification for `scan_wia.rs` - proves the hand-rolled
//! IDispatch late-binding mechanics work against the real, OS-provided WIA
//! automation layer (`wiaaut.dll`, registered as `WIA.DeviceManager`/
//! `WIA.DeviceManager2`), not a mock.
//!
//! Real, honest limitation like the DTWAIN spike: this sandbox has no
//! physical scanner attached, so 0 devices is the expected, correct
//! result - what this proves is that `CoCreateInstance`, `GetIDsOfNames`,
//! and `Invoke` against the real WIA automation object all work without
//! erroring, not that a real scan is possible here.
//!
//! Usage: cargo run --example wia_enum_test

#[path = "../src/scan_wia.rs"]
mod scan_wia;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    scan_wia::ensure_com_initialized();

    for prog_id in ["WIA.DeviceManager2", "WIA.DeviceManager"] {
        println!("[test] enumerating via {prog_id}...");
        match scan_wia::get_devices(prog_id) {
            Ok(devices) => {
                println!("[test] {} device(s) found via {prog_id}.", devices.len());
                for d in &devices {
                    println!("  {:?} (id={:?})", d.name, d.device_id);
                }
            }
            Err(e) => println!("[test] {prog_id} enumeration failed: {e}"),
        }
    }

    Ok(())
}
