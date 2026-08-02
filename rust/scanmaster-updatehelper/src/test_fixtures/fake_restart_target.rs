//! Test-only fixture: writes a marker file (path from `SCANMASTER_TEST_MARKER`)
//! and exits immediately. Used by `tests/integration.rs` as a real,
//! spawnable stand-in for the app `restart_app()` launches, to prove the
//! restart genuinely happens rather than asserting on internal state.
//! Not part of the shipping product.

fn main() {
    if let Ok(marker) = std::env::var("SCANMASTER_TEST_MARKER") {
        let _ = std::fs::write(marker, b"restarted");
    }
}
