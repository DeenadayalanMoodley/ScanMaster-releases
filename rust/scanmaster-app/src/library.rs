//! File > Library: online libraries to search, read about, preview and download books from. This is the
//! part without windows: which libraries there are (Project Gutenberg, the Internet Archive, and the OPDS
//! catalogues the user adds), fetching their pages, downloading a book into the library folder. The window
//! is `dialogs::library`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use scanmaster_core::archive;
use scanmaster_core::opds::{self, Entry, Feed};

const USER_AGENT: &str = "ScanMaster-Rust (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)";

/// A user name and password for a library that needs signing in (HTTP Basic).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Auth {
    pub user: String,
    pub password: String,
}

impl Auth {
    fn header(&self) -> String {
        use base64::Engine;
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.user, self.password)))
    }
}

/// One online library.
#[derive(Clone)]
pub(crate) struct Catalog {
    pub id: String,
    pub name: String,
    /// The library's home page.
    pub root: String,
    /// The address of a search with `{q}` for the words; empty until the library says how (OPDS catalogues the
    /// user added tell us on their first page).
    pub search: String,
    /// The ways in the user can pick from: (name, address). The first is shown on opening.
    pub categories: Vec<(String, String)>,
    pub auth: Option<Auth>,
    /// Added by the user (so it can be removed and signed in to).
    pub custom: bool,
}

impl Catalog {
    /// The address that searches this library for `words`; none if the library has not said how.
    pub fn search_url(&self, words: &str) -> Option<String> {
        if self.id == "archive" {
            return Some(archive::search_url(&archive::words_query(words), "downloads desc", 1));
        }
        (!self.search.is_empty()).then(|| self.search.replace("{q}", &opds::encode_query(words)))
    }

    /// The sign-in to send with a request to `url`: only to the library's own site, never anywhere else.
    pub fn auth_for(&self, url: &str) -> Option<Auth> {
        let auth = self.auth.as_ref()?;
        (host_of(url) == host_of(&self.root)).then(|| auth.clone())
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("").to_ascii_lowercase()
}

const GUTENBERG: &str = "https://www.gutenberg.org";

/// The subjects offered as ready-made searches: (label, search word).
const SUBJECTS: [(&str, &str); 23] = [
    ("Fiction", "fiction"),
    ("Science fiction", "science fiction"),
    ("Mystery and detective", "detective"),
    ("Adventure", "adventure"),
    ("Fantasy", "fantasy"),
    ("Horror and ghosts", "horror"),
    ("Romance and love", "love stories"),
    ("Humour", "humor"),
    ("Children's literature", "juvenile"),
    ("Poetry", "poetry"),
    ("Drama and plays", "drama"),
    ("History", "history"),
    ("Biography", "biography"),
    ("Philosophy", "philosophy"),
    ("Religion", "religion"),
    ("Science", "science"),
    ("Travel", "voyages and travels"),
    ("Cooking", "cooking"),
    ("Music", "music"),
    ("Art", "art"),
    ("Education", "education"),
    ("Law and politics", "politics"),
    ("Nature and animals", "natural history"),
];

fn gutenberg() -> Catalog {
    let search = |q: &str, sort: &str| format!("{GUTENBERG}/ebooks/search.opds/?query={}&sort_order={sort}", opds::encode_query(q));
    let mut categories: Vec<(String, String)> = vec![
        ("Popular".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=downloads")),
        ("Latest".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=release_date")),
        ("Random".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=random")),
        ("Everything the library offers (its home page)".into(), format!("{GUTENBERG}/ebooks.opds/")),
    ];
    for (name, subject) in SUBJECTS {
        categories.push((format!("Subject: {name}"), search(&format!("s.{subject}"), "downloads")));
    }
    for (name, code) in [
        ("English", "en"),
        ("French", "fr"),
        ("German", "de"),
        ("Spanish", "es"),
        ("Italian", "it"),
        ("Portuguese", "pt"),
        ("Dutch", "nl"),
        ("Finnish", "fi"),
        ("Swedish", "sv"),
        ("Danish", "da"),
        ("Latin", "la"),
        ("Greek", "el"),
        ("Chinese", "zh"),
        ("Esperanto", "eo"),
        ("Hungarian", "hu"),
        ("Polish", "pl"),
        ("Russian", "ru"),
        ("Japanese", "ja"),
    ] {
        categories.push((format!("Language: {name}"), search(&format!("l.{code}"), "downloads")));
    }
    Catalog {
        id: "gutenberg".into(),
        name: "Project Gutenberg".into(),
        root: "https://www.gutenberg.org/ebooks.opds/".into(),
        search: "https://www.gutenberg.org/ebooks/search.opds/?query={q}&sort_order=downloads".into(),
        categories,
        auth: None,
        custom: false,
    }
}

fn internet_archive() -> Catalog {
    // Ready-made lists are drawn from two collections of books that can be downloaded freely; a typed
    // search looks at everything that can be downloaded.
    const FREE: &str = "collection:(americana OR gutenberg)";
    let list = |extra: &str, sort: &str| {
        let q = if extra.is_empty() { FREE.to_string() } else { format!("{FREE} AND ({extra})") };
        archive::search_url(&q, sort, 1)
    };
    let mut categories: Vec<(String, String)> = vec![
        ("Popular".into(), list("", "downloads desc")),
        ("Latest".into(), list("", "publicdate desc")),
        ("Project Gutenberg copies".into(), archive::search_url("collection:gutenberg", "downloads desc", 1)),
        ("American libraries collection".into(), archive::search_url("collection:americana", "downloads desc", 1)),
    ];
    for (name, subject) in SUBJECTS {
        categories.push((format!("Subject: {name}"), list(&format!("subject:({subject})"), "downloads desc")));
    }
    for (name, code) in [("English", "eng"), ("French", "fre"), ("German", "ger"), ("Spanish", "spa"), ("Italian", "ita"), ("Latin", "lat")] {
        categories.push((format!("Language: {name}"), list(&format!("language:{code}"), "downloads desc")));
    }
    Catalog {
        id: "archive".into(),
        name: "Internet Archive".into(),
        root: "https://archive.org/".into(),
        search: String::new(),
        categories,
        auth: None,
        custom: false,
    }
}

/// An OPDS library added by the user.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct CustomCatalog {
    pub name: String,
    pub url: String,
    pub user: String,
}

const CUSTOM_KEY: &str = "prefs.library_catalogs";

fn password_key(name: &str) -> String {
    let safe: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    format!("prefs.library_pw_{safe}")
}

pub(crate) fn custom_catalogs() -> Vec<CustomCatalog> {
    let Some(json) = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(CUSTOM_KEY)) else { return Vec::new() };
    parse_custom(&json)
}

pub(crate) fn parse_custom(json: &str) -> Vec<CustomCatalog> {
    let Ok(serde_json::Value::Array(list)) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    list.iter()
        .filter_map(|v| {
            let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            let (name, url) = (text("name"), text("url"));
            (!name.trim().is_empty() && url.starts_with("http")).then(|| CustomCatalog { name, url, user: text("user") })
        })
        .collect()
}

fn custom_json(list: &[CustomCatalog]) -> String {
    serde_json::Value::Array(list.iter().map(|c| serde_json::json!({"name": c.name, "url": c.url, "user": c.user})).collect()).to_string()
}

/// Adds a library, or replaces the one with the same name (and its sign-in).
pub(crate) fn save_custom(entry: CustomCatalog, password: &str) -> Result<(), String> {
    let db = crate::preferences_db_for_dialogs().ok_or("The settings could not be opened.")?;
    let mut list = custom_catalogs();
    list.retain(|c| !c.name.eq_ignore_ascii_case(&entry.name));
    let name = entry.name.clone();
    let has_user = !entry.user.trim().is_empty();
    list.push(entry);
    db.set_setting(CUSTOM_KEY, &custom_json(&list))?;
    // A blank password would not overwrite a stored one, so a library with no sign-in has it removed by a marker.
    db.set_setting(&password_key(&name), if has_user { password } else { "-" })?;
    Ok(())
}

pub(crate) fn remove_custom(name: &str) -> Result<(), String> {
    let db = crate::preferences_db_for_dialogs().ok_or("The settings could not be opened.")?;
    let mut list = custom_catalogs();
    list.retain(|c| !c.name.eq_ignore_ascii_case(name));
    db.set_setting(CUSTOM_KEY, &custom_json(&list))?;
    let _ = db.set_setting(&password_key(name), "-");
    Ok(())
}

fn catalog_of(c: &CustomCatalog) -> Catalog {
    let password = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(&password_key(&c.name))).filter(|p| p != "-").unwrap_or_default();
    let auth = (!c.user.trim().is_empty()).then(|| Auth { user: c.user.clone(), password });
    Catalog {
        id: format!("custom:{}", c.name),
        name: c.name.clone(),
        root: c.url.clone(),
        search: String::new(),
        categories: vec![("Home page".into(), c.url.clone())],
        auth,
        custom: true,
    }
}

/// All the libraries: the built-in ones, then the user's.
pub(crate) fn catalogs() -> Vec<Catalog> {
    let mut all = vec![gutenberg(), internet_archive()];
    all.extend(custom_catalogs().iter().map(catalog_of));
    all
}

/// Whether a catalogue page address is one book's own page, where the formats are: Gutenberg's
/// ".../ebooks/74.opds" or an Internet Archive item record.
pub(crate) fn is_book_page(href: &str) -> bool {
    if href.starts_with(archive::METADATA_PREFIX) {
        return true;
    }
    let path = href.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.rsplit('/');
    let last = parts.next().unwrap_or("");
    // ".../ebooks/74.opds" is a book; ".../ebooks/author/53.opds" lists an author's books.
    last.strip_suffix(".opds").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) && parts.next() == Some("ebooks")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .accept_encoding(ureq::config::AutoHeaderValue::None)
        .http_status_as_error(false)
        .build()
        .into()
}

/// A passing fault of the service or the connection, worth trying again.
fn passing_fault(status: Option<u16>, error: &str) -> bool {
    match status {
        Some(s) => s == 429 || s >= 500,
        None => {
            let e = error.to_lowercase();
            e.contains("timed out") || e.contains("timeout") || e.contains("connection") || e.contains("reset")
        }
    }
}

/// Gets the body of a page (at most 8 MB). Tries again twice after a passing fault.
fn fetch_bytes(url: &str, accept: &str, auth: Option<&Auth>) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for pause in [0u64, 2, 5] {
        if pause > 0 {
            std::thread::sleep(std::time::Duration::from_secs(pause));
        }
        let mut request = agent().get(url).header("User-Agent", USER_AGENT).header("Accept", accept);
        if let Some(a) = auth {
            request = request.header("Authorization", a.header());
        }
        match request.call() {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if status == 200 {
                    use std::io::Read;
                    let mut body = Vec::new();
                    resp.body_mut().as_reader().take(8 * 1024 * 1024).read_to_end(&mut body).map_err(|e| format!("could not read the answer: {e}"))?;
                    return Ok(body);
                }
                if status == 401 || status == 403 {
                    return Err(if auth.is_some() {
                        "The library did not accept the user name and password. Use Sign in to correct them.".to_string()
                    } else {
                        "This library asks you to sign in. Use Sign in to give your user name and password.".to_string()
                    });
                }
                last = format!("The library answered HTTP {status}.");
                if !passing_fault(Some(status), "") {
                    return Err(last);
                }
            }
            Err(e) => {
                last = format!("Could not reach the library: {e}");
                if !passing_fault(None, &e.to_string()) {
                    return Err(last);
                }
            }
        }
    }
    Err(last)
}

/// Gets a page of a library and reads it: an OPDS feed, or an Internet Archive search or item record.
pub(crate) fn fetch_feed(url: &str, auth: Option<&Auth>) -> Result<Feed, String> {
    if archive::is_archive_url(url) {
        let body = fetch_bytes(url, "application/json", None)?;
        return match url.strip_prefix(archive::METADATA_PREFIX) {
            Some(id) => archive::parse_metadata(&body, id.split(['?', '#']).next().unwrap_or(id)),
            None => archive::parse_search(&body, url),
        };
    }
    let body = fetch_bytes(url, "application/atom+xml, application/xml, text/xml", auth)?;
    opds::parse_feed(&body, url)
}

/// The search address of a library, from what its first page offered: used as it is, or read from the
/// OpenSearch description it points to. `{q}` stands for the words.
pub(crate) fn search_template(feed: &Feed, auth: Option<&Auth>) -> Option<String> {
    let offered = feed.search.as_ref()?;
    let template = if offered.contains("{searchTerms") {
        offered.clone()
    } else {
        let body = fetch_bytes(offered, "application/opensearchdescription+xml, application/xml, text/xml", auth).ok()?;
        opds::parse_opensearch(&body, offered)?
    };
    // {searchTerms} -> {q}; the optional paging parameters ({startPage?} and the like) are left out.
    let template = template.replace("{searchTerms}", "{q}");
    let mut out = String::new();
    let mut rest = template.as_str();
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        match after.find('}') {
            Some(j) => {
                if &after[..=j] == "{q}" {
                    out.push_str("{q}");
                }
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(after);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    // A parameter whose value was left out ("page=") goes too.
    let (base, query) = out.split_once('?').unwrap_or((out.as_str(), ""));
    let kept: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !p.ends_with('=')).collect();
    Some(if kept.is_empty() { base.to_string() } else { format!("{base}?{}", kept.join("&")) })
}

/// Downloads `url` to `dest` (through a temporary file, so a half-finished book never looks finished),
/// telling `progress` how far it is (0..1) and stopping if `cancel` is set. Returns the size. The OCR text
/// of an Internet Archive scan is reflowed into paragraphs.
pub(crate) fn download(url: &str, dest: &Path, cancel: &AtomicBool, auth: Option<&Auth>, mut progress: impl FnMut(f64)) -> Result<u64, String> {
    use std::io::{Read, Write};
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create the folder {}: {e}", dir.display()))?;
    }
    let tmp = dest.with_extension(format!("{}.part", dest.extension().and_then(|e| e.to_str()).unwrap_or("tmp")));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .accept_encoding(ureq::config::AutoHeaderValue::None)
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", USER_AGENT);
    if let Some(a) = auth {
        request = request.header("Authorization", a.header());
    }
    let mut response = request.call().map_err(|e| format!("The download failed: {e}"))?;
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        return Err("The library did not allow this download. You may need to sign in.".into());
    }
    if status != 200 {
        return Err(format!("The library answered HTTP {status} for the download."));
    }
    let total = response.body().content_length();
    let max = scanmaster_core::limits::MAX_LIBRARY_DOWNLOAD_BYTES;
    let too_large = || format!("The download was stopped: it is larger than {} GB, which is more than ScanMaster accepts from a library.", max / (1024 * 1024 * 1024));
    if total.is_some_and(|t| t > max) {
        return Err(too_large());
    }
    let written = {
        let mut reader = response.body_mut().as_reader();
        let mut file = std::fs::File::create(&tmp).map_err(|e| format!("could not create {}: {e}", tmp.display()))?;
        let mut buf = [0u8; 65536];
        let mut written: u64 = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                return Err("cancelled".into());
            }
            let n = reader.read(&mut buf).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("The download was interrupted: {e}")
            })?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
            written += n as u64;
            if written > max {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                return Err(too_large());
            }
            if let Some(total) = total {
                progress(written as f64 / total.max(1) as f64);
            }
        }
        written
    };
    if written == 0 || total.is_some_and(|t| t != written) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("The download was incomplete ({written} bytes{}).", total.map(|t| format!(" of {t}")).unwrap_or_default()));
    }
    if url.starts_with("https://archive.org/download/") && url.ends_with("_djvu.txt") {
        let raw = std::fs::read(&tmp).map_err(|e| format!("could not read the download: {e}"))?;
        let text = archive::reflow_ocr_text(&String::from_utf8_lossy(&raw));
        std::fs::write(&tmp, text).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    }
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&tmp, dest).map_err(|e| format!("could not save {}: {e}", dest.display()))?;
    progress(1.0);
    Ok(written)
}

/// A name that is safe to use as a file or folder name.
pub(crate) fn safe_name(text: &str) -> String {
    let cleaned: String = text.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    let cleaned: String = cleaned.chars().take(90).collect();
    let cleaned = cleaned.trim_end().to_string();
    let reserved = ["con", "prn", "aux", "nul"];
    if cleaned.is_empty() {
        "Untitled".to_string()
    } else if reserved.contains(&cleaned.to_ascii_lowercase().as_str()) || (cleaned.len() == 4 && (cleaned.to_ascii_lowercase().starts_with("com") || cleaned.to_ascii_lowercase().starts_with("lpt"))) {
        format!("{cleaned}_")
    } else {
        cleaned
    }
}

/// Where a book is kept: `<library folder>\<author>\<title>.<ext>`.
pub(crate) fn book_path(folder: &Path, entry: &Entry, extension: &str) -> PathBuf {
    let author = if entry.author.trim().is_empty() { "Unknown author".to_string() } else { safe_name(&entry.author) };
    folder.join(author).join(format!("{}.{extension}", safe_name(&entry.title)))
}

/// The library folder: the one chosen (`prefs.library_folder`), else `Library` in ScanMaster's data folder.
pub(crate) fn library_folder() -> PathBuf {
    if let Some(chosen) = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.library_folder")).filter(|s| !s.trim().is_empty()) {
        return PathBuf::from(chosen);
    }
    match crate::app_paths_for_dialogs() {
        Ok(paths) => paths.user_data_directory.join("Library"),
        Err(_) => PathBuf::from("Library"),
    }
}

pub(crate) fn set_library_folder(path: &Path) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting("prefs.library_folder", &path.to_string_lossy());
    }
}

/// Keeps the first `max_blocks` paragraphs of a document, for a preview.
pub(crate) fn shorten_for_preview(doc: &mut scanmaster_core::Document, max_blocks: usize) {
    let mut left = max_blocks;
    for page in &mut doc.pages {
        if left == 0 {
            page.blocks.clear();
        } else if page.blocks.len() > left {
            page.blocks.truncate(left);
            left = 0;
        } else {
            left -= page.blocks.len();
        }
    }
    doc.pages.retain(|p| !p.blocks.is_empty());
    doc.notes.clear();
}

/// The file to fetch for a preview: the smallest of the ones that read as text (EPUB, HTML, plain text), so a
/// sample does not mean a long download.
pub(crate) fn preview_link(entry: &Entry) -> Option<&opds::Link> {
    let acquisitions = entry.acquisitions();
    let textual = |l: &opds::Link| matches!(opds::format_name(&l.kind, &l.href), "EPUB" | "HTML" | "Text");
    acquisitions
        .iter()
        .copied()
        .filter(|l| textual(l))
        .min_by_key(|l| l.length.unwrap_or(u64::MAX / 2))
        .or_else(|| acquisitions.first().copied())
}

/// Where the user can choose a format: the book's links, each with what it is and its size.
pub(crate) fn format_choices(entry: &Entry) -> Vec<(String, String, String)> {
    entry
        .acquisitions()
        .into_iter()
        .map(|l| {
            let name = opds::format_name(&l.kind, &l.href);
            let size = l.length.map(|n| format!(", {}", human_size(n))).unwrap_or_default();
            let note = if l.title.is_empty() { String::new() } else { format!(" ({})", l.title) };
            (format!("{name}{note}{size}"), l.href.clone(), opds::extension_for(&l.kind, &l.href).to_string())
        })
        .collect()
}

pub(crate) fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", (bytes / 1024).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::opds::Link;

    #[test]
    fn book_pages_are_told_from_categories() {
        assert!(is_book_page("https://www.gutenberg.org/ebooks/74.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/subjects/search.opds/?query=x"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/author/53.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/subject/511.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/search.opds/?sort_order=downloads"));
        assert!(is_book_page("https://archive.org/metadata/adventuresoftoms00twaiiala"));
        assert!(!is_book_page("https://archive.org/advancedsearch.php?q=x"));
    }

    #[test]
    fn names_are_safe_for_files() {
        assert_eq!(safe_name("Twain, Mark"), "Twain, Mark");
        assert_eq!(safe_name("What? A \"title\": part/1"), "What A title part 1");
        assert_eq!(safe_name("   ...  "), "Untitled");
        assert_eq!(safe_name("CON"), "CON_");
        assert!(safe_name(&"x".repeat(300)).len() <= 90);
    }

    #[test]
    fn a_book_is_kept_under_its_author() {
        let entry = Entry { title: "The Adventures of Tom Sawyer".into(), author: "Twain, Mark".into(), ..Default::default() };
        let p = book_path(Path::new("C:\\Library"), &entry, "epub");
        assert_eq!(p, Path::new("C:\\Library").join("Twain, Mark").join("The Adventures of Tom Sawyer.epub"));
        let nameless = Entry { title: "Anon".into(), ..Default::default() };
        assert!(book_path(Path::new("L"), &nameless, "txt").to_string_lossy().contains("Unknown author"));
    }

    #[test]
    fn the_built_in_libraries_have_categories_and_a_search() {
        let all = [gutenberg(), internet_archive()];
        for c in &all {
            let url = c.search_url("tom sawyer").unwrap();
            assert!(url.starts_with("https://"), "{}: {url}", c.name);
            assert!(c.categories.len() > 20, "{}", c.name);
            assert_eq!(c.categories[0].0, "Popular");
            assert_eq!(c.categories[1].0, "Latest");
        }
        assert!(all[0].categories.iter().any(|(n, _)| n == "Subject: Science fiction"));
        assert!(all[1].categories.iter().all(|(_, u)| u.starts_with("https://archive.org/advancedsearch.php")));
        assert!(all[0].search_url("tom sawyer").unwrap().contains("query=tom+sawyer"));
        assert!(all[1].search_url("tom sawyer").unwrap().starts_with("https://archive.org/advancedsearch.php?q="));
        let custom = Catalog { search: String::new(), ..all[0].clone() };
        assert_eq!(custom.search_url("x"), None, "a library that has not said how to search");
    }

    #[test]
    fn a_preview_keeps_the_first_paragraphs_only() {
        let mut doc = scanmaster_core::text::import_text(&"Paragraph.\n".repeat(50), "T");
        shorten_for_preview(&mut doc, 10);
        let blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
        assert_eq!(blocks, 10);
    }

    #[test]
    fn a_preview_takes_the_smallest_text_like_file() {
        let link = |kind: &str, href: &str, len: Option<u64>| Link { rel: "http://opds-spec.org/acquisition".into(), kind: kind.into(), href: href.into(), title: String::new(), length: len };
        let e = Entry {
            links: vec![link("application/epub+zip", "a.epub", Some(5_000_000)), link("text/plain", "a.txt", Some(500_000)), link("application/pdf", "a.pdf", Some(100))],
            ..Default::default()
        };
        assert_eq!(preview_link(&e).unwrap().href, "a.txt");
        let only_pdf = Entry { links: vec![link("application/pdf", "a.pdf", None)], ..Default::default() };
        assert_eq!(preview_link(&only_pdf).unwrap().href, "a.pdf");
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(human_size(288_680), "281 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn the_sign_in_goes_only_to_the_librarys_own_site() {
        let c = Catalog {
            id: "x".into(),
            name: "X".into(),
            root: "https://books.example.org/opds/".into(),
            search: String::new(),
            categories: vec![],
            auth: Some(Auth { user: "u".into(), password: "p".into() }),
            custom: true,
        };
        assert!(c.auth_for("https://books.example.org/download/1.epub").is_some());
        assert!(c.auth_for("https://BOOKS.example.org/x").is_some(), "host names are not case sensitive");
        assert!(c.auth_for("https://cdn.elsewhere.net/1.epub").is_none());
        assert_eq!(c.auth.as_ref().unwrap().header(), "Basic dTpw");
    }

    #[test]
    fn the_users_libraries_are_read_and_written_as_json() {
        let list = vec![
            CustomCatalog { name: "My Calibre".into(), url: "http://192.168.1.5:8080/opds".into(), user: "me".into() },
            CustomCatalog { name: "Feedbooks".into(), url: "https://www.feedbooks.com/publicdomain/catalog.atom".into(), user: String::new() },
        ];
        assert_eq!(parse_custom(&custom_json(&list)), list);
        // Entries without a name or a web address are dropped; junk is ignored.
        assert_eq!(parse_custom(r#"[{"name":"","url":"http://x"},{"name":"a","url":"ftp://x"},{"name":"b","url":"https://b.org/"}]"#).len(), 1);
        assert!(parse_custom("not json").is_empty());
    }

    #[test]
    fn a_search_template_is_made_from_what_the_feed_offers() {
        let direct = Feed { search: Some("https://x.org/opds/search?q={searchTerms}&page={startPage?}&count={count?}".into()), ..Default::default() };
        assert_eq!(search_template(&direct, None).unwrap(), "https://x.org/opds/search?q={q}");
        assert_eq!(search_template(&Feed::default(), None), None);
    }
}
