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
pub mod ai_upload;
pub mod audio_export;
pub mod autocorrect;
pub mod batch_audio;
pub mod batch_document_convert;
pub mod borders_shading;
pub mod bullets_numbering;
pub mod camera_capture;
pub mod clips;
pub mod comments;
pub mod describe_image;
pub mod dictionary;
pub mod document_properties;
pub mod nimas_details;
pub mod describe_all_images;
pub mod detect_language;
pub mod effect_presets_page;
pub mod earcons_page;
pub mod sound_pack_import;
pub mod ai_tasks_page;
pub mod cloud_tts_page;
pub mod cloud_tts_edit;
pub mod api_keys_page;
pub mod image_import;
pub mod api_key_edit;
pub mod find_replace;
pub mod find_replace_constants;
pub mod font;
pub mod framework;
pub mod goto_line;
pub mod grammar;
pub mod header_footer;
pub mod accessibility_check;
pub mod equation_explorer;
pub mod equation_web;
pub mod heading_lint;
pub mod help;
pub mod help_map;
pub mod encoding_choice;
pub mod hyperlink;
pub mod hyperlinks_list;
pub mod equation;
pub mod insert_object;
pub mod key_capture;
pub mod language;
pub mod language_packs;
pub mod keyboard_manager;
pub mod manage_bookmarks;
pub mod batch_report;
pub mod ocr_compare;
pub mod page_info;
pub mod photo_folder;
pub mod picture_properties;
pub mod ocr_language_manager;
pub mod output_device;
pub mod paragraph;
pub mod pdf_import;
pub mod pdf_progress;
pub mod page_reorder;
pub mod page_setup;
pub mod engine_settings;
pub mod plugin_manager;
pub mod preferences;
pub mod provider_account_section;
pub mod print_preview;
pub mod release_notes;
pub mod sapi_slider;
pub mod sapi_voice;
pub mod scan;
pub mod scanner_diagnostics;
pub mod sort_lines;
pub mod slider_keys;
pub mod speech_settings;
pub mod spell_check;
pub mod spell_check_constants;
pub mod spell_check_logic;
pub mod bug_report;
pub mod library;
pub mod library_add;
pub mod speaker_detect;
pub mod voice_report;
pub mod split_convert;
pub mod styles;
pub mod symbol;
pub mod table;
pub mod table_form;
pub mod tabs;
pub mod thesaurus;
pub mod update;
pub mod voice_effects;
pub mod word_count;
pub mod zip_picker;