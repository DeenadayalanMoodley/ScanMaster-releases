//! File > Library: online libraries to search, read about, preview and download books from. This is the
//! part without windows: which catalogues there are, fetching their feeds, downloading a book into the
//! library folder. The window is `dialogs::library`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use scanmaster_core::opds::{self, Entry, Feed};

const USER_AGENT: &str = "ScanMaster-Rust (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)";

/// One online library.
pub(crate) struct Catalog {
    pub id: &'static str,
    pub name: &'static str,
    /// The catalogue's home page.
    pub root: &'static str,
    /// The address of a search; `{q}` is the encoded words.
    pub search: &'static str,
    /// The ways in the user can pick from: (name, address). The first is shown on opening.
    pub categories: Vec<(String, String)>,
}

const GUTENBERG: &str = "https://www.gutenberg.org";

pub(crate) fn catalogs() -> Vec<Catalog> {
    let search = |q: &str, sort: &str| format!("{GUTENBERG}/ebooks/search.opds/?query={}&sort_order={sort}", opds::encode_query(q));
    let mut categories: Vec<(String, String)> = vec![
        ("Popular".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=downloads")),
        ("Latest".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=release_date")),
        ("Random".into(), format!("{GUTENBERG}/ebooks/search.opds/?sort_order=random")),
        ("Everything the library offers (its home page)".into(), format!("{GUTENBERG}/ebooks.opds/")),
    ];
    for (name, subject) in [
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
    ] {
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
    vec![Catalog {
        id: "gutenberg",
        name: "Project Gutenberg",
        root: "https://www.gutenberg.org/ebooks.opds/",
        search: "https://www.gutenberg.org/ebooks/search.opds/?query={q}&sort_order=downloads",
        categories,
    }]
}

/// Whether a catalogue page address is one book's own page ("/ebooks/74.opds"), where the formats are.
pub(crate) fn is_book_page(href: &str) -> bool {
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

/// Gets a page of a catalogue and reads it. Tries again twice after a passing fault.
pub(crate) fn fetch_feed(url: &str) -> Result<Feed, String> {
    let mut last = String::new();
    for pause in [0u64, 2, 5] {
        if pause > 0 {
            std::thread::sleep(std::time::Duration::from_secs(pause));
        }
        match agent().get(url).header("User-Agent", USER_AGENT).header("Accept", "application/atom+xml, application/xml, text/xml").call() {
            Ok(mut resp) => {
                let status = resp.status().as_u16();
                if status == 200 {
                    use std::io::Read;
                    let mut body = Vec::new();
                    resp.body_mut().as_reader().take(8 * 1024 * 1024).read_to_end(&mut body).map_err(|e| format!("could not read the answer: {e}"))?;
                    return opds::parse_feed(&body, url);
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

/// Downloads `url` to `dest` (through a temporary file, so a half-finished book never looks finished),
/// telling `progress` how far it is (0..1) and stopping if `cancel` is set. Returns the size.
pub(crate) fn download(url: &str, dest: &Path, cancel: &AtomicBool, mut progress: impl FnMut(f64)) -> Result<u64, String> {
    use std::io::{Read, Write};
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create the folder {}: {e}", dir.display()))?;
    }
    let tmp = dest.with_extension(format!("{}.part", dest.extension().and_then(|e| e.to_str()).unwrap_or("tmp")));
    let big = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(600)))
        .accept_encoding(ureq::config::AutoHeaderValue::None)
        .http_status_as_error(false)
        .build();
    let agent: ureq::Agent = big.into();
    let mut response = agent.get(url).header("User-Agent", USER_AGENT).call().map_err(|e| format!("The download failed: {e}"))?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(format!("The library answered HTTP {status} for the download."));
    }
    let total = response.body().content_length();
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

    #[test]
    fn book_pages_are_told_from_categories() {
        assert!(is_book_page("https://www.gutenberg.org/ebooks/74.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/subjects/search.opds/?query=x"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/author/53.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/subject/511.opds"));
        assert!(!is_book_page("https://www.gutenberg.org/ebooks/search.opds/?sort_order=downloads"));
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
    fn gutenberg_has_the_main_categories() {
        let c = &catalogs()[0];
        let names: Vec<&str> = c.categories.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(&names[..3], &["Popular", "Latest", "Random"]);
        assert!(names.contains(&"Subject: Science fiction"));
        assert!(names.contains(&"Language: French"));
        assert!(c.categories.iter().all(|(_, u)| u.starts_with("https://www.gutenberg.org/")));
        assert!(c.search.contains("{q}"));
    }

    #[test]
    fn a_preview_keeps_the_first_paragraphs_only() {
        let mut doc = scanmaster_core::text::import_text(&"Paragraph.\n".repeat(50), "T");
        shorten_for_preview(&mut doc, 10);
        let blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
        assert_eq!(blocks, 10);
    }

    #[test]
    fn sizes_are_readable() {
        assert_eq!(human_size(288_680), "281 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }
}
