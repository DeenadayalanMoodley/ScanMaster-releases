//! Real end-to-end verification for `scan_escl.rs`'s discovery half -
//! `get_capabilities`/`test_connection` are unit-tested against a spec-
//! accurate fixture instead (see `scan_escl.rs`'s own doc comment for why:
//! the real discovered device is network-unreachable from this sandbox).
//!
//! Usage: cargo run --example escl_discover_test

#[path = "../src/scan_escl.rs"]
mod scan_escl;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("[test] discovering eSCL devices via PowerShell PnP query...");
    let devices = scan_escl::discover_devices()?;
    println!("[test] {} device(s) found.", devices.len());
    for d in &devices {
        println!("  {:?} -> {}", d.name, d.url);
    }
    Ok(())
}
