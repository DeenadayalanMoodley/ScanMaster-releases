//! Win32 dialog module for the ScanMaster Rust rewrite.
//!
//! Houses every hand-laid dialog (Find & Replace, plus all the Tier 1-3
//! dialogs from `docs/plan-v2.22-phase1-dialogs.md`). Each dialog lives in
//! its own sibling file; this `mod.rs` just declares the submodules and
//! re-exports the two public entry points the main shell calls.
//!
//! See `framework.rs` for the shared scaffolding (control factory,
//! `LazyDialog`, text/checkbox helpers, `IsDialogMessageW` wrapper). See
//! `find_replace.rs` for the first consumer and the existing-template that
//! every later dialog is built from.

pub mod about;
pub mod ai_assistant;
pub mod autocorrect;
pub mod find_replace;
pub mod find_replace_constants;
pub mod font;
pub mod framework;
pub mod grammar;
pub mod paragraph;
pub mod plugin_manager;
pub mod preferences;
pub mod speech_settings;
pub mod spell_check;
pub mod spell_check_constants;
pub mod spell_check_logic;
pub mod word_count;