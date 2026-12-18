//! The speech engines Kokoro, Piper and Supertonic, each run as its own program (`kokoro-host`,
//! `piper-host`, `supertonic-host`) that ScanMaster starts and talks to over a named pipe: protocol 1,
//! described in `catalog/ENGINE-HOSTS.md`. They are published as add-ons in the signed catalog, so an engine
//! can be updated without a new ScanMaster.

#![allow(dead_code)]

pub mod engines;
pub mod kokoro_espeak;
pub mod kokoro_inference;
pub mod kokoro_japanese;
pub mod kokoro_synth;
pub mod phonon;
pub mod phonon_logic;
pub mod piper_espeak;
pub mod piper_inference;
pub mod server;
pub mod supertonic_inference;
