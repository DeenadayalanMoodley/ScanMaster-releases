//! The catalog the Plugin Manager shows: the add-ons built into the program, then the signed catalog
//! published outside it (`scanmaster_core::addon_remote`), so new voices, models, tools and engine hosts
//! can be offered without a new release.
//!
//! The catalog is cached in `<home>\addons-catalog\` and checked again every time the Plugin Manager is
//! opened, on a background thread; without a network the cached copy (or just the built-in list) is used.
//! A catalog that is not signed with the release key, or older than the cached one, is never used.

use scanmaster_core::addon_models::AddonDescriptor;
use scanmaster_core::addon_remote::{self, AddonExtras, Merged};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

/// Where the catalog is published: a release of the releases repository that is only used for this file.
pub const CATALOG_URL: &str = "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases/download/catalog/catalog.json";

/// A catalog is a few hundred kilobytes at most; anything bigger is not one.
const MAX_CATALOG_BYTES: u64 = 8 * 1024 * 1024;

static CURRENT: RwLock<Option<Merged>> = RwLock::new(None);

fn url() -> String {
    std::env::var("SCANMASTER_CATALOG_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| CATALOG_URL.to_string())
}

fn cache_dir(home: &Path) -> PathBuf {
    scanmaster_core::app_paths::addon_path(home, "addons-catalog")
}

fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The engine programs of the built-in speech engines (Kokoro, Piper, Supertonic) are part of the program, so they
/// are known without a catalog; a catalog entry for them replaces the add-on but not this.
fn with_builtin_extras(mut m: Merged) -> Merged {
    for addon in &m.addons {
        let Some(host) = scanmaster_core::addon_catalog::builtin_engine(&addon.id) else { continue };
        m.extras.entry(addon.id.clone()).or_default().engine.get_or_insert(host);
    }
    m
}

fn builtin() -> Merged {
    with_builtin_extras(Merged { addons: scanmaster_core::addon_catalog::all(), extras: Default::default() })
}

fn log(line: String) {
    scanmaster_core::logging::log_info("Catalog", &line);
}

/// The add-ons to show now: the built-in ones with the cached catalog's entries merged in.
pub fn catalog() -> Vec<AddonDescriptor> {
    with_current(|m| m.addons.clone())
}

/// One add-on by id.
pub fn find(id: &str) -> Option<AddonDescriptor> {
    with_current(|m| m.addons.iter().find(|d| d.id.eq_ignore_ascii_case(id)).cloned())
}

/// What the catalog says about an add-on besides what is in its descriptor (version, needs, engine).
pub fn extras(id: &str) -> Option<AddonExtras> {
    with_current(|m| m.extras.get(id).cloned())
}

fn with_current<R>(f: impl FnOnce(&Merged) -> R) -> R {
    if let Some(m) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return f(m);
    }
    f(&builtin())
}

fn set_current(m: Merged) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(m);
}

/// Reads the cached catalog (if there is one and it is still validly signed) into what `catalog()` returns.
/// Returns the cached catalog's version, 0 when there is none.
pub fn load_cached(home: &Path) -> u64 {
    let dir = cache_dir(home);
    let (Ok(bytes), Ok(sig)) = (std::fs::read(dir.join("catalog.json")), std::fs::read_to_string(dir.join("catalog.json.sig"))) else {
        set_current(builtin());
        return 0;
    };
    match addon_remote::parse_verified(&scanmaster_core::update_trust::UPDATE_PUBLIC_KEY, &bytes, &sig) {
        Ok(remote) => {
            set_current(with_builtin_extras(addon_remote::merge(scanmaster_core::addon_catalog::all(), &remote, app_version(), log)));
            remote.version
        }
        Err(e) => {
            log(format!("the cached catalog is not used: {e}"));
            set_current(builtin());
            0
        }
    }
}

/// What a refresh found.
#[derive(Debug, PartialEq, Eq)]
pub enum Refreshed {
    /// A newer catalog was fetched and is in use (its version).
    Updated(u64),
    /// The catalog is as new as the cached one.
    Unchanged,
    /// It could not be fetched or was refused; the cached catalog (or the built-in list) stays.
    Failed(String),
}

fn fetch(url: &str, what: &str) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    let mut response = agent.get(url).header("User-Agent", "ScanMaster-Rust").call().map_err(|e| format!("{what}: {e}"))?;
    let mut bytes = Vec::new();
    response.body_mut().as_reader().take(MAX_CATALOG_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{what}: {e}"))?;
    if bytes.len() as u64 > MAX_CATALOG_BYTES {
        return Err(format!("{what} is too big to be a catalog"));
    }
    Ok(bytes)
}

/// Fetches the published catalog, checks it and, if it is newer than the cached one, keeps it and uses it.
/// Blocks for a few seconds at most: call it from a thread.
pub fn refresh(home: &Path) -> Refreshed {
    let cached = load_cached(home);
    let url = url();
    let (bytes, sig) = match (fetch(&url, "catalog.json"), fetch(&format!("{url}.sig"), "catalog.json.sig")) {
        (Ok(b), Ok(s)) => (b, String::from_utf8_lossy(&s).into_owned()),
        (Err(e), _) | (_, Err(e)) => return Refreshed::Failed(e),
    };
    let remote = match addon_remote::parse_verified(&scanmaster_core::update_trust::UPDATE_PUBLIC_KEY, &bytes, &sig) {
        Ok(r) => r,
        Err(e) => {
            log(format!("the published catalog is refused: {e}"));
            return Refreshed::Failed(e);
        }
    };
    if remote.version < cached {
        log(format!("the published catalog ({}) is older than the cached one ({cached}); not used", remote.version));
        return Refreshed::Unchanged;
    }
    if remote.version == cached {
        return Refreshed::Unchanged;
    }
    let dir = cache_dir(home);
    if std::fs::create_dir_all(&dir).is_ok() {
        // The signature is written last: a cache with a catalog and no (or an old) signature is not used.
        let _ = std::fs::remove_file(dir.join("catalog.json.sig"));
        if std::fs::write(dir.join("catalog.json"), &bytes).is_ok() {
            let _ = std::fs::write(dir.join("catalog.json.sig"), sig.trim());
        }
    }
    set_current(with_builtin_extras(addon_remote::merge(scanmaster_core::addon_catalog::all(), &remote, app_version(), log)));
    log(format!("catalog {} in use ({} add-ons)", remote.version, remote.addons.len()));
    Refreshed::Updated(remote.version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::addon_remote::{RemoteAddon, RemoteCatalog, RemoteFile};

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sm-catalog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(id: &str) -> RemoteAddon {
        RemoteAddon {
            id: id.into(),
            name: format!("{id} voice"),
            category: "speech-voice".into(),
            description: "d".into(),
            root_dir: format!("speech/{id}"),
            files: vec![RemoteFile { path: "v.onnx".into(), url: "https://example.com/v.onnx".into(), sha256: "b".repeat(64), extract_zip_to: None }],
            size_bytes: 1,
            license: None,
            version: None,
            min_app_version: None,
            requires: vec![],
            engine: None,
            host_ui: None,
        }
    }

    #[test]
    fn without_a_cache_the_builtin_list_is_shown() {
        let home = temp_home("none");
        assert_eq!(load_cached(&home), 0);
        assert!(catalog().iter().any(|d| d.id == "kokoro"));
    }

    #[test]
    fn a_cached_catalog_with_a_bad_signature_is_not_used() {
        let home = temp_home("bad");
        let dir = cache_dir(&home);
        std::fs::create_dir_all(&dir).unwrap();
        let catalog_json = serde_json::to_vec(&RemoteCatalog { schema: 1, version: 3, addons: vec![entry("zzz-test-voice")] }).unwrap();
        std::fs::write(dir.join("catalog.json"), catalog_json).unwrap();
        std::fs::write(dir.join("catalog.json.sig"), "AAAA").unwrap();
        assert_eq!(load_cached(&home), 0);
        assert!(find("zzz-test-voice").is_none());
    }
}

#[cfg(test)]
mod live_tests {
    /// With a catalog published by `scripts\publish-catalog.ps1 -OutDir <dir>` served at
    /// SCANMASTER_CATALOG_URL (python -m http.server in <dir>): fetches, verifies against the real
    /// release key, caches, and finds the entry `zzz-live-test-voice`; a second refresh finds nothing new.
    ///   cargo test -p scanmaster-app live_refresh -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_refresh() {
        let home = std::env::temp_dir().join(format!("sm-catalog-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let first = super::refresh(&home);
        println!("first refresh: {first:?}");
        assert!(matches!(first, super::Refreshed::Updated(_)), "{first:?}");
        let found = super::find("zzz-live-test-voice").expect("the catalog's entry is in the list");
        assert_eq!(found.display_name, "Live test voice");
        assert_eq!(super::extras("zzz-live-test-voice").unwrap().requires, ["piper"]);
        assert!(super::catalog().iter().any(|d| d.id == "kokoro"), "the built-in ones are still there");
        assert_eq!(super::refresh(&home), super::Refreshed::Unchanged);
        // Offline: only the cache.
        super::set_current(Default::default());
        assert!(super::load_cached(&home) > 0);
        assert!(super::find("zzz-live-test-voice").is_some(), "the cached catalog is used");
        // A cache whose catalog was altered is dropped.
        let path = home.join("addons-catalog").join("catalog.json");
        let text = std::fs::read_to_string(&path).unwrap().replace("Live test voice", "Altered voice");
        std::fs::write(&path, text).unwrap();
        assert_eq!(super::load_cached(&home), 0);
        assert!(super::find("zzz-live-test-voice").is_none());
    }
}

