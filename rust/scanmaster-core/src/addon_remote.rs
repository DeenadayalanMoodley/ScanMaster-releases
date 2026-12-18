//! The add-on catalog that is published outside the program, so a new voice, model, tool or engine host can
//! be offered in the Plugin Manager without a new release.
//!
//! The catalog is one JSON file (`catalog.json`) beside a signature (`catalog.json.sig`). It is signed with
//! the release key (see `update_trust`): an entry makes the program download files and unpack zips, so an
//! unsigned or altered catalog is never used. What is signed is a short statement with the catalog's own
//! version number and the SHA-256 of its bytes.
//!
//! Entries of the catalog win over the ones built into the program that have the same id (a wrong address or
//! hash can be fixed without a release), and the built-in ones stay as the fallback when there is no network
//! and no cached copy. An entry can need a newer program (`min_app_version`), and then older programs leave
//! it out.

use crate::addon_models::{AddonCategory, AddonDescriptor, AddonFile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The newest format of the file this program understands. A catalog of a newer format is ignored.
pub const SCHEMA: u32 = 1;

/// The newest engine host protocol this program speaks (see `EngineHost`).
pub const ENGINE_PROTOCOL: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteCatalog {
    pub schema: u32,
    /// Goes up with every publication. A catalog older than the one already cached is refused, so an old
    /// (but validly signed) file cannot be put back to undo a fix.
    pub version: u64,
    pub addons: Vec<RemoteAddon>,
}

/// An engine that is a separate program (a host) the program starts and talks to over a pipe, like Neural
/// Voices: the catalog entry says which file is the program and which protocol it speaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineHost {
    /// The version of the pipe protocol the host speaks (`ENGINE_PROTOCOL`).
    pub protocol: u32,
    /// The host program, relative to the add-on's folder (one of its files, or inside its zip).
    pub exe: String,
    /// Arguments for it; `{dir}` stands for the add-on's folder.
    #[serde(default)]
    pub args: Vec<String>,
}

/// How an engine program is shown and set up, said by its catalog entry so ScanMaster names no engine itself.
/// Every field is optional; an older ScanMaster ignores the whole thing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostUi {
    /// The voice the engine starts with when none is chosen (when it offers it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_voice: Option<String>,
    /// Names for groups of voices by their locale in Speech Settings (`"en"` -> "English Character Voices").
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub voice_groups: std::collections::BTreeMap<String, String>,
    /// An Import button in the Plugin Manager: the chosen file is put in the add-on's `folder`, and the engine
    /// program takes it in when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<HostImport>,
    /// Names inside the add-on's folder that removing the add-on leaves alone (the user's own voices).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostImport {
    /// A folder name inside the add-on's folder.
    pub folder: String,
    /// The button's label (`&` marks its key).
    pub button: String,
    /// What the file chooser asks for.
    pub title: String,
    /// File name extensions it accepts, without the dot (`nvda-addon`).
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteFile {
    pub path: String,
    pub url: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_zip_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteAddon {
    pub id: String,
    pub name: String,
    /// `speech-engine`, `speech-voice`, `document-tool` or `engine-host`.
    pub category: String,
    pub description: String,
    pub root_dir: String,
    pub files: Vec<RemoteFile>,
    pub size_bytes: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// The add-on's own version, so the manager can say an installed one has an update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The lowest program version that can use it; older programs leave it out of the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_app_version: Option<String>,
    /// Ids of add-ons it needs (a voice needs its engine).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineHost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_ui: Option<HostUi>,
}

/// What the catalog says about an add-on beyond what `AddonDescriptor` holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddonExtras {
    pub version: Option<String>,
    pub requires: Vec<String>,
    pub engine: Option<EngineHost>,
    pub host_ui: Option<HostUi>,
}

/// The catalog the Plugin Manager shows: the descriptors in order, and the extras by id.
#[derive(Debug, Clone, Default)]
pub struct Merged {
    pub addons: Vec<AddonDescriptor>,
    pub extras: HashMap<String, AddonExtras>,
}

pub fn category_name(c: AddonCategory) -> &'static str {
    match c {
        AddonCategory::SpeechEngine => "speech-engine",
        AddonCategory::SpeechVoice => "speech-voice",
        AddonCategory::DocumentTool => "document-tool",
        AddonCategory::EngineHost => "engine-host",
    }
}

fn parse_category(name: &str) -> Option<AddonCategory> {
    Some(match name {
        "speech-engine" => AddonCategory::SpeechEngine,
        "speech-voice" => AddonCategory::SpeechVoice,
        "document-tool" => AddonCategory::DocumentTool,
        "engine-host" => AddonCategory::EngineHost,
        _ => return None,
    })
}

/// A built-in descriptor as a catalog entry (to start a catalog from what the program already has).
pub fn export(d: &AddonDescriptor) -> RemoteAddon {
    RemoteAddon {
        id: d.id.clone(),
        name: d.display_name.clone(),
        category: category_name(d.category).to_string(),
        description: d.description.clone(),
        root_dir: d.root_dir.clone(),
        files: d
            .files
            .iter()
            .map(|f| RemoteFile { path: f.relative_path.clone(), url: f.url.clone(), sha256: f.sha256_hex.clone().unwrap_or_default(), extract_zip_to: f.extract_zip_to.clone() })
            .collect(),
        size_bytes: d.estimated_bytes,
        license: d.license_note.clone(),
        version: None,
        min_app_version: None,
        requires: Vec::new(),
        engine: None,
        host_ui: None,
    }
}

/// The text that is signed for a catalog.
pub fn signed_statement(version: u64, sha256_hex: &str) -> Vec<u8> {
    format!("scanmaster-catalog-v1\nversion={version}\nsha256={sha256_hex}\n").into_bytes()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Signs catalog bytes with the key whose seed is `seed_b64`; returns the base64 signature.
pub fn sign(seed_b64: &str, catalog_bytes: &[u8]) -> Result<String, String> {
    let catalog: RemoteCatalog = serde_json::from_slice(catalog_bytes).map_err(|e| format!("not a catalog: {e}"))?;
    crate::update_trust::sign_statement(seed_b64, &signed_statement(catalog.version, &sha256_hex(catalog_bytes)))
}

/// Checks the signature of `bytes` and reads the catalog. Fails (and the catalog must not be used) when the
/// signature does not match or the format is newer than this program knows.
pub fn parse_verified(public_key: &[u8; 32], bytes: &[u8], signature_b64: &str) -> Result<RemoteCatalog, String> {
    let catalog: RemoteCatalog = serde_json::from_slice(bytes).map_err(|e| format!("the catalog could not be read: {e}"))?;
    if !crate::update_trust::verify_statement(public_key, &signed_statement(catalog.version, &sha256_hex(bytes)), signature_b64) {
        return Err("the catalog's signature does not match".to_string());
    }
    if catalog.schema > SCHEMA {
        return Err(format!("the catalog is format {}, newer than this program reads ({SCHEMA})", catalog.schema));
    }
    Ok(catalog)
}

/// Whether `app_version` (`2.54.2`) is at least `min` (`2.55`). Parts that are not numbers count as 0.
pub fn version_at_least(app_version: &str, min: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map(|p| p.parse().unwrap_or(0)).collect() };
    let (a, m) = (parts(app_version), parts(min));
    for i in 0..a.len().max(m.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), m.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    true
}

/// Why an entry cannot be offered, or `None` if it is sound. Everything an entry names is downloaded and
/// unpacked, so the checks are strict: pinned hashes, https only, and paths that stay inside the folder.
pub fn problem_with(a: &RemoteAddon) -> Option<String> {
    let safe_path = |p: &str| !p.is_empty() && !p.starts_with(['/', '\\']) && !p.contains(':') && !p.split(['/', '\\']).any(|s| s == "..");
    if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Some(format!("the id {:?} is not allowed", a.id));
    }
    if parse_category(&a.category).is_none() {
        return Some(format!("the category {:?} is not known", a.category));
    }
    if !safe_path(&a.root_dir) {
        return Some(format!("the folder {:?} is not allowed", a.root_dir));
    }
    if a.files.is_empty() {
        return Some("it has no files".to_string());
    }
    for f in &a.files {
        if !safe_path(&f.path) || f.extract_zip_to.as_deref().is_some_and(|d| !d.is_empty() && !safe_path(d)) {
            return Some(format!("the path {:?} is not allowed", f.path));
        }
        if !f.url.starts_with("https://") {
            return Some(format!("{} is not an https address", f.url));
        }
        if f.sha256.len() != 64 || !f.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(format!("{} has no valid SHA-256", f.path));
        }
    }
    if let Some(e) = &a.engine {
        if a.category != "engine-host" && a.category != "speech-engine" {
            return Some("only an engine-host or a speech-engine can have an engine".to_string());
        }
        if !safe_path(&e.exe) {
            return Some(format!("the host program {:?} is not allowed", e.exe));
        }
    } else if a.category == "engine-host" {
        return Some("an engine-host needs its engine description".to_string());
    }
    if let Some(ui) = &a.host_ui {
        let simple = |n: &str| !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) && !n.starts_with('.');
        if a.engine.is_none() {
            return Some("only an engine program can have host_ui".to_string());
        }
        if let Some(i) = &ui.import {
            if !simple(&i.folder) || i.extensions.is_empty() || i.extensions.iter().any(|e| !simple(e)) || i.button.is_empty() || i.title.is_empty() {
                return Some("its import description is not allowed".to_string());
            }
        }
        if ui.keep.iter().any(|k| !simple(k)) {
            return Some("its keep list is not allowed".to_string());
        }
    }
    None
}

/// The catalog to show: the built-in entries, each replaced by a catalog entry with the same id, then the
/// catalog's new ones. Entries that need a newer program or protocol, or are not sound, are left out (the
/// built-in entry then stays, if there is one). `log` gets a line for each entry that was refused.
pub fn merge(builtin: Vec<AddonDescriptor>, remote: &RemoteCatalog, app_version: &str, mut log: impl FnMut(String)) -> Merged {
    let mut merged = Merged { addons: builtin, extras: HashMap::new() };
    for a in &remote.addons {
        if let Some(min) = &a.min_app_version {
            if !version_at_least(app_version, min) {
                continue;
            }
        }
        if a.engine.as_ref().is_some_and(|e| e.protocol > ENGINE_PROTOCOL) {
            continue;
        }
        if let Some(problem) = problem_with(a) {
            log(format!("catalog entry {} left out: {problem}", a.id));
            continue;
        }
        let descriptor = AddonDescriptor {
            id: a.id.clone(),
            display_name: a.name.clone(),
            category: parse_category(&a.category).expect("checked above"),
            description: a.description.clone(),
            root_dir: a.root_dir.clone(),
            files: a
                .files
                .iter()
                .map(|f| AddonFile { relative_path: f.path.clone(), url: f.url.clone(), sha256_hex: Some(f.sha256.to_ascii_lowercase()), extract_zip_to: f.extract_zip_to.clone() })
                .collect(),
            estimated_bytes: a.size_bytes,
            license_note: a.license.clone(),
        };
        merged.extras.insert(a.id.clone(), AddonExtras { version: a.version.clone(), requires: a.requires.clone(), engine: a.engine.clone(), host_ui: a.host_ui.clone() });
        match merged.addons.iter().position(|d| d.id.eq_ignore_ascii_case(&a.id)) {
            Some(i) => merged.addons[i] = descriptor,
            None => merged.addons.push(descriptor),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> RemoteFile {
        RemoteFile { path: path.into(), url: format!("https://example.com/{path}"), sha256: "a".repeat(64), extract_zip_to: None }
    }

    fn entry(id: &str) -> RemoteAddon {
        RemoteAddon {
            id: id.into(),
            name: format!("{id} name"),
            category: "speech-voice".into(),
            description: "d".into(),
            root_dir: format!("speech/{id}"),
            files: vec![file("voice.onnx")],
            size_bytes: 10,
            license: None,
            version: Some("1".into()),
            min_app_version: None,
            requires: vec!["piper".into()],
            engine: None,
            host_ui: None,
        }
    }

    fn builtin(id: &str) -> AddonDescriptor {
        merge(Vec::new(), &RemoteCatalog { schema: 1, version: 1, addons: vec![entry(id)] }, "1.0", |_| {}).addons.remove(0)
    }

    fn signed(catalog: &RemoteCatalog) -> (Vec<u8>, String, [u8; 32]) {
        let (seed, public) = crate::update_trust::generate_key().unwrap();
        let bytes = serde_json::to_vec_pretty(catalog).unwrap();
        let sig = sign(&seed, &bytes).unwrap();
        (bytes, sig, public)
    }

    #[test]
    fn host_ui_is_kept_and_checked() {
        let mut e = entry("eng");
        e.category = "speech-engine".into();
        e.engine = Some(EngineHost { protocol: 1, exe: "h.exe".into(), args: vec![] });
        e.host_ui = Some(HostUi {
            default_voice: Some("Freya".into()),
            voice_groups: [("en".to_string(), "Characters".to_string())].into(),
            import: Some(HostImport { folder: "import".into(), button: "Import &engine...".into(), title: "Pick it".into(), extensions: vec!["nvda-addon".into()] }),
            keep: vec!["imported-voices".into()],
        });
        assert_eq!(problem_with(&e), None);
        let catalog = RemoteCatalog { schema: SCHEMA, version: 1, addons: vec![e.clone()] };
        let merged = merge(vec![], &catalog, "9.0.0", |_| {});
        assert_eq!(merged.extras["eng"].host_ui.as_ref().unwrap().default_voice.as_deref(), Some("Freya"));
        // A folder that climbs out, a program without an engine, and a bad keep name are refused.
        let mut bad = e.clone();
        bad.host_ui.as_mut().unwrap().import.as_mut().unwrap().folder = "../x".into();
        assert!(problem_with(&bad).is_some());
        let mut bad = e.clone();
        bad.host_ui.as_mut().unwrap().keep = vec!["a/b".into()];
        assert!(problem_with(&bad).is_some());
        let mut bad = e;
        bad.engine = None;
        bad.category = "speech-voice".into();
        assert!(problem_with(&bad).is_some());
    }

    #[test]
    fn a_signed_catalog_is_read_and_anything_else_is_refused() {
        let cat = RemoteCatalog { schema: 1, version: 7, addons: vec![entry("a")] };
        let (bytes, sig, public) = signed(&cat);
        assert_eq!(parse_verified(&public, &bytes, &sig).unwrap().version, 7);
        // altered after signing
        let altered = String::from_utf8(bytes.clone()).unwrap().replace("a name", "b name");
        assert!(parse_verified(&public, altered.as_bytes(), &sig).is_err());
        // another key
        let (_, other) = crate::update_trust::generate_key().unwrap();
        assert!(parse_verified(&other, &bytes, &sig).is_err());
        // a signature that is not one
        assert!(parse_verified(&public, &bytes, "nonsense").is_err());
        // a newer format than this program reads, even when signed
        let (bytes, sig, public) = signed(&RemoteCatalog { schema: SCHEMA + 1, version: 1, addons: vec![] });
        assert!(parse_verified(&public, &bytes, &sig).is_err());
    }

    #[test]
    fn the_version_is_part_of_what_is_signed() {
        let cat = RemoteCatalog { schema: 1, version: 7, addons: vec![] };
        let (bytes, sig, public) = signed(&cat);
        let changed = String::from_utf8(bytes).unwrap().replace("\"version\": 7", "\"version\": 8");
        assert!(parse_verified(&public, changed.as_bytes(), &sig).is_err());
    }

    #[test]
    fn remote_entries_replace_builtin_ones_and_add_new_ones() {
        let old = builtin("x");
        let mut newer = entry("x");
        newer.name = "x, fixed".into();
        let remote = RemoteCatalog { schema: 1, version: 2, addons: vec![newer, entry("y")] };
        let m = merge(vec![old, builtin("z")], &remote, "2.54.2", |_| {});
        let names: Vec<&str> = m.addons.iter().map(|d| d.display_name.as_str()).collect();
        assert_eq!(names, ["x, fixed", "z name", "y name"], "replaced in place, new ones at the end");
        assert_eq!(m.extras["y"].requires, ["piper"]);
    }

    #[test]
    fn entries_for_a_newer_program_or_protocol_are_left_out() {
        let mut needs_new = entry("n");
        needs_new.min_app_version = Some("2.60.0".into());
        let mut host = entry("h");
        host.category = "engine-host".into();
        host.engine = Some(EngineHost { protocol: ENGINE_PROTOCOL + 1, exe: "h.exe".into(), args: vec![] });
        let remote = RemoteCatalog { schema: 1, version: 1, addons: vec![needs_new, host, entry("ok")] };
        let m = merge(Vec::new(), &remote, "2.54.2", |_| {});
        assert_eq!(m.addons.len(), 1);
        assert_eq!(m.addons[0].id, "ok");
    }

    #[test]
    fn unsound_entries_are_refused_with_a_reason() {
        let mut cases: Vec<(RemoteAddon, &str)> = Vec::new();
        let mut a = entry("a");
        a.files[0].url = "http://example.com/x".into();
        cases.push((a, "https"));
        let mut a = entry("a");
        a.files[0].sha256 = "short".into();
        cases.push((a, "SHA-256"));
        let mut a = entry("a");
        a.files[0].path = "../evil.dll".into();
        cases.push((a, "not allowed"));
        let mut a = entry("a");
        a.root_dir = "C:\\Windows".into();
        cases.push((a, "not allowed"));
        let mut a = entry("a");
        a.id = "a b".into();
        cases.push((a, "id"));
        let mut a = entry("a");
        a.category = "mystery".into();
        cases.push((a, "category"));
        let mut a = entry("a");
        a.category = "engine-host".into();
        cases.push((a, "engine description"));
        let mut a = entry("a");
        a.engine = Some(EngineHost { protocol: 1, exe: "x.exe".into(), args: vec![] });
        cases.push((a, "can have an engine"));
        let mut a = entry("a");
        a.files.clear();
        cases.push((a, "no files"));
        for (a, expect) in cases {
            let mut lines = Vec::new();
            let m = merge(Vec::new(), &RemoteCatalog { schema: 1, version: 1, addons: vec![a] }, "1.0", |l| lines.push(l));
            assert!(m.addons.is_empty(), "{expect}");
            assert!(lines.iter().any(|l| l.contains(expect)), "{expect}: {lines:?}");
        }
    }

    #[test]
    fn a_sound_engine_host_is_accepted() {
        let mut host = entry("kokoro-host");
        host.category = "engine-host".into();
        host.engine = Some(EngineHost { protocol: 1, exe: "kokoro-host.exe".into(), args: vec!["--dir".into(), "{dir}".into()] });
        let m = merge(Vec::new(), &RemoteCatalog { schema: 1, version: 1, addons: vec![host] }, "2.54.2", |_| {});
        assert_eq!(m.addons[0].category, AddonCategory::EngineHost);
        assert_eq!(m.extras["kokoro-host"].engine.as_ref().unwrap().exe, "kokoro-host.exe");
    }

    #[test]
    fn program_versions_compare_by_number() {
        assert!(version_at_least("2.54.2", "2.54.2"));
        assert!(version_at_least("2.54.2", "2.9"));
        assert!(!version_at_least("2.54.2", "2.55"));
        assert!(version_at_least("2.54.2", "v2.54"));
        assert!(!version_at_least("2.54", "2.54.1"));
    }

    #[test]
    fn the_builtin_catalog_exports_to_entries_that_are_sound() {
        for d in crate::addon_catalog::all() {
            if d.files.iter().any(|f| f.sha256_hex.is_none()) {
                continue; // an unpinned built-in cannot be published as it is
            }
            assert_eq!(problem_with(&export(&d)), None, "{}", d.id);
        }
    }
}
