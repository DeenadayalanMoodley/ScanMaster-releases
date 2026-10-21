//! The Internet Archive (archive.org) as a library: its search and item records come as JSON, and are turned
//! into the same `Feed` / `Entry` shapes an OPDS catalogue gives, so one window browses both. Pure parsing
//! and text tidying; fetching is the app's job.

use serde_json::Value;

use crate::opds::{self, Entry, Feed, Link};

pub const SEARCH_PREFIX: &str = "https://archive.org/advancedsearch.php";
pub const METADATA_PREFIX: &str = "https://archive.org/metadata/";
const ROWS: u32 = 25;
/// The EPUB of a scanned book carries the page pictures and can be hundreds of megabytes; only a book's
/// text-sized EPUB is offered.
const MAX_EPUB_BYTES: u64 = 25 * 1024 * 1024;

/// The address of a search: `query` is archive.org search syntax; only books that can be downloaded
/// (not the borrow-only ones) are asked for.
pub fn search_url(query: &str, sort: &str, page: u32) -> String {
    let q = format!("mediatype:texts AND -access-restricted-item:true AND ({query})");
    format!(
        "{SEARCH_PREFIX}?q={}&fl%5B%5D=identifier&fl%5B%5D=title&fl%5B%5D=creator&fl%5B%5D=language&rows={ROWS}&page={page}&sort%5B%5D={}&output=json",
        opds::encode_query(&q),
        opds::encode_query(sort)
    )
}

/// The words a user typed, as a search of titles, authors and subjects.
pub fn words_query(words: &str) -> String {
    let cleaned: String = words.chars().filter(|c| !matches!(c, '(' | ')' | '"' | ':' | '[' | ']' | '{' | '}' | '\\')).collect();
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return "*".into();
    }
    format!("title:({cleaned}) OR creator:({cleaned}) OR subject:({cleaned})")
}

pub fn is_archive_url(url: &str) -> bool {
    url.starts_with(SEARCH_PREFIX) || url.starts_with(METADATA_PREFIX)
}

fn as_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; "),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn page_of(url: &str) -> u32 {
    url.split(['?', '&']).find_map(|p| p.strip_prefix("page=")).and_then(|n| n.parse().ok()).unwrap_or(1)
}

fn with_page(url: &str, page: u32) -> String {
    let mut out: Vec<String> = Vec::new();
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut replaced = false;
    for part in query.split('&').filter(|p| !p.is_empty()) {
        if part.starts_with("page=") {
            out.push(format!("page={page}"));
            replaced = true;
        } else {
            out.push(part.to_string());
        }
    }
    if !replaced {
        out.push(format!("page={page}"));
    }
    format!("{base}?{}", out.join("&"))
}

/// Reads a search answer: one entry per item, each leading to the item's record.
pub fn parse_search(json: &[u8], url: &str) -> Result<Feed, String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| format!("not an Internet Archive answer: {e}"))?;
    let response = v.get("response").ok_or("not an Internet Archive answer (no response)")?;
    let found = response.get("numFound").and_then(Value::as_u64).unwrap_or(0);
    let mut feed = Feed { title: format!("Internet Archive: {found} found"), ..Default::default() };
    for doc in response.get("docs").and_then(Value::as_array).into_iter().flatten() {
        let id = as_text(doc.get("identifier"));
        if id.is_empty() {
            continue;
        }
        let title = as_text(doc.get("title"));
        let link = Link {
            rel: "subsection".into(),
            kind: "application/atom+xml;profile=opds-catalog".into(),
            href: format!("{METADATA_PREFIX}{id}"),
            title: String::new(),
            length: None,
        };
        feed.entries.push(Entry {
            id: id.clone(),
            title: if title.is_empty() { id } else { title },
            author: as_text(doc.get("creator")),
            language: as_text(doc.get("language")),
            links: vec![link],
            ..Default::default()
        });
    }
    let page = page_of(url);
    if u64::from(page) * u64::from(ROWS) < found {
        feed.next = Some(with_page(url, page + 1));
    }
    Ok(feed)
}

/// Descriptions come with HTML in them: plain text, a line per paragraph.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag.trim_start_matches('/').split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_ascii_lowercase();
                if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4") {
                    out.push('\n');
                }
            }
            c if in_tag => tag.push(c),
            c => out.push(c),
        }
    }
    let out = out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&rsquo;", "\u{2019}");
    opds::tidy(&out)
}

/// Reads an item's record: its description, subjects and the files worth offering.
pub fn parse_metadata(json: &[u8], id: &str) -> Result<Feed, String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| format!("not an Internet Archive record: {e}"))?;
    let meta = v.get("metadata").filter(|m| m.is_object()).ok_or("The Internet Archive has no such item.")?;
    let mut entry = Entry {
        id: id.to_string(),
        title: as_text(meta.get("title")),
        author: as_text(meta.get("creator")),
        language: as_text(meta.get("language")),
        subjects: as_text(meta.get("subject")).split("; ").filter(|s| !s.is_empty()).map(str::to_string).collect(),
        ..Default::default()
    };
    let mut lines: Vec<String> = Vec::new();
    let description = html_to_text(&as_text(meta.get("description")));
    if !description.is_empty() {
        lines.push(format!("Summary: {description}"));
    }
    for (label, key) in [("Date", "date"), ("Publisher", "publisher"), ("Language", "language"), ("Rights", "licenseurl")] {
        let t = as_text(meta.get(key));
        if !t.is_empty() {
            lines.push(format!("{label}: {t}"));
        }
    }
    let restricted = matches!(as_text(meta.get("access-restricted-item")).as_str(), "true" | "TRUE");
    if restricted {
        lines.push("This book can only be borrowed on archive.org; it cannot be downloaded here.".into());
    }
    entry.summary = lines.join("\n");
    if !restricted {
        for f in v.get("files").and_then(Value::as_array).into_iter().flatten() {
            let name = as_text(f.get("name"));
            let format = as_text(f.get("format"));
            let size: Option<u64> = as_text(f.get("size")).parse().ok();
            let (kind, label) = match format.as_str() {
                "EPUB" if size.is_none_or(|s| s <= MAX_EPUB_BYTES) => ("application/epub+zip", "EPUB"),
                "DjVuTXT" => ("text/plain", "plain text from the scan"),
                "Text PDF" | "PDF" => ("application/pdf", "PDF"),
                _ => continue,
            };
            entry.links.push(Link {
                rel: "http://opds-spec.org/acquisition".into(),
                kind: kind.into(),
                href: format!("https://archive.org/download/{id}/{}", encode_path(&name)),
                title: label.into(),
                length: size,
            });
        }
    }
    Ok(Feed { title: entry.title.clone(), entries: vec![entry], ..Default::default() })
}

fn encode_path(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Plain text from a scan's OCR (the Archive's "DjVuTXT"): lines of a paragraph joined, words broken by a
/// hyphen at a line end put together, page breaks and stray control characters removed.
pub fn reflow_ocr_text(raw: &str) -> String {
    let raw = raw.replace('\u{c}', "\n\n").replace('\r', "");
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, paragraphs: &mut Vec<String>| {
        let t = current.trim();
        if !t.is_empty() {
            paragraphs.push(t.to_string());
        }
        current.clear();
    };
    for line in raw.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            flush(&mut current, &mut paragraphs);
            continue;
        }
        if current.ends_with('-') && current.chars().rev().nth(1).is_some_and(char::is_alphabetic) && line.chars().next().is_some_and(char::is_lowercase) {
            current.pop();
            current.push_str(line);
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(line);
        }
    }
    flush(&mut current, &mut paragraphs);
    paragraphs.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"{"responseHeader":{"status":0},"response":{"numFound":305,"start":0,"docs":[
      {"creator":"Twain, Mark, 1835-1910","identifier":"adventuresoftoms00twaiiala","language":"eng","title":"The adventures of Tom Sawyer"},
      {"identifier":"noname"},
      {"title":"No id"}]}}"#;

    const ITEM: &str = r#"{"metadata":{"title":"The adventures of Tom Sawyer","creator":"Twain, Mark, 1835-1910","language":"eng","date":"1876",
      "subject":["Adventure and adventurers","Missouri -- Juvenile literature"],"description":"<p>A boy &amp; his friend.</p><p>Second paragraph.</p>"},
      "files":[
      {"name":"x.epub","format":"EPUB","size":"67145607"},
      {"name":"x small.epub","format":"EPUB","size":"900000"},
      {"name":"x_djvu.txt","format":"DjVuTXT","size":"506421"},
      {"name":"x.pdf","format":"Text PDF","size":"22263883"},
      {"name":"x.gif","format":"Animated GIF","size":"297127"}]}"#;

    #[test]
    fn a_search_gives_items_and_the_next_page() {
        let url = search_url("tom sawyer", "downloads desc", 1);
        let feed = parse_search(SEARCH.as_bytes(), &url).unwrap();
        assert_eq!(feed.entries.len(), 2, "an answer with no identifier is skipped");
        let e = &feed.entries[0];
        assert_eq!((e.title.as_str(), e.author.as_str()), ("The adventures of Tom Sawyer", "Twain, Mark, 1835-1910"));
        assert_eq!(e.navigation().unwrap().href, "https://archive.org/metadata/adventuresoftoms00twaiiala");
        assert_eq!(feed.entries[1].title, "noname", "the identifier stands in for a missing title");
        assert!(feed.next.as_deref().unwrap().contains("page=2"));
        let last = parse_search(SEARCH.as_bytes(), &with_page(&url, 13)).unwrap();
        assert!(last.next.is_none(), "305 results fit in 13 pages of 25");
    }

    #[test]
    fn an_item_gives_description_subjects_and_sensible_files() {
        let feed = parse_metadata(ITEM.as_bytes(), "x").unwrap();
        let e = &feed.entries[0];
        assert_eq!(e.summary, "Summary: A boy & his friend.\nSecond paragraph.\nDate: 1876\nLanguage: eng");
        assert_eq!(e.subjects.len(), 2);
        let files: Vec<(&str, &str)> = e.acquisitions().iter().map(|l| (opds::format_name(&l.kind, &l.href), l.href.rsplit('/').next().unwrap())).collect();
        // The 67 MB EPUB (page pictures) is left out; the small one, the text and the PDF are offered, best first.
        assert_eq!(files, vec![("EPUB", "x%20small.epub"), ("Text", "x_djvu.txt"), ("PDF", "x.pdf")]);
    }

    #[test]
    fn a_borrow_only_item_offers_no_download() {
        let json = r#"{"metadata":{"title":"T","access-restricted-item":"true"},"files":[{"name":"a.epub","format":"EPUB","size":"10"}]}"#;
        let e = &parse_metadata(json.as_bytes(), "t").unwrap().entries[0];
        assert!(!e.is_book());
        assert!(e.summary.contains("only be borrowed"));
    }

    #[test]
    fn something_else_is_refused() {
        assert!(parse_search(b"<html>", "https://archive.org/advancedsearch.php").is_err());
        assert!(parse_metadata(b"{}", "x").is_err());
    }

    #[test]
    fn typed_words_become_a_safe_search() {
        assert_eq!(words_query("tom sawyer"), "title:(tom sawyer) OR creator:(tom sawyer) OR subject:(tom sawyer)");
        assert_eq!(words_query("a (b) \"c\": d"), "title:(a b c d) OR creator:(a b c d) OR subject:(a b c d)");
        assert_eq!(words_query("  "), "*");
        assert!(search_url("x", "downloads desc", 3).contains("page=3"));
        assert!(is_archive_url(&search_url("x", "downloads desc", 1)));
        assert!(!is_archive_url("https://www.gutenberg.org/ebooks.opds/"));
    }

    #[test]
    fn scan_text_is_reflowed_into_paragraphs() {
        let raw = "CHAPTER I\n\nTom was a bad boy and the aunt had\nlooked for him in the garden, the cup-\nboard and the shed.\n\u{c}\nThe next page begins here.\n\nLast.";
        assert_eq!(
            reflow_ocr_text(raw),
            "CHAPTER I\n\nTom was a bad boy and the aunt had looked for him in the garden, the cupboard and the shed.\n\nThe next page begins here.\n\nLast."
        );
        assert_eq!(reflow_ocr_text("self-\nEvident"), "self- Evident", "a capital after a hyphen is not a broken word");
    }
}
