//! Generic model for the Plugin/Addon Manager - direct port of
//! `legacy/ScanMaster.Core/Addons/AddonModels.cs`. Pure data, no OS dependency;
//! the actual download/install logic lives in
//! `scanmaster-app::addon_manager`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddonCategory {
    SpeechEngine,
    SpeechVoice,
    /// Document conversion tools (Docling).
    DocumentTool,
    /// An engine that is a separate program the app starts and talks to (see `addon_remote::EngineHost`).
    EngineHost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddonStatus {
    Installed,
    Available,
    Downloading,
    Error,
    NotAvailable,
}

/// One file that must be present on disk for an addon to be considered
/// installed. `sha256_hex` is the pinned hash to enforce; when `None`,
/// verification falls back to the server-advertised (LFS ETag) hash.
///
/// When `extract_zip_to` is set, `url` is downloaded as a zip (hashed
/// against `sha256_hex` as the zip itself, not its contents), then
/// extracted into that subfolder of the addon's root and the temporary
/// zip is deleted. `relative_path` in that case is not itself downloaded -
/// it must instead name a real file that will exist after extraction.
#[derive(Debug, Clone)]
pub struct AddonFile {
    pub relative_path: String,
    pub url: String,
    pub sha256_hex: Option<String>,
    pub extract_zip_to: Option<String>,
}

impl AddonFile {
    pub fn new(relative_path: impl Into<String>, url: impl Into<String>, sha256_hex: impl Into<String>) -> Self {
        Self { relative_path: relative_path.into(), url: url.into(), sha256_hex: Some(sha256_hex.into()), extract_zip_to: None }
    }
}

/// Static description of a downloadable addon. `root_dir` is relative to
/// the app's own base directory; every file in `files` is resolved under
/// it.
#[derive(Debug, Clone)]
pub struct AddonDescriptor {
    pub id: String,
    pub display_name: String,
    pub category: AddonCategory,
    pub description: String,
    pub root_dir: String,
    pub files: Vec<AddonFile>,
    pub estimated_bytes: i64,
    pub license_note: Option<String>,
}
