//! Reading an OPDS catalogue (an Atom feed of books and of further catalogues, the format Project Gutenberg,
//! Standard Ebooks, Feedbooks, Calibre servers and many libraries publish). Pure parsing: fetching is the
//! app's job. Names are matched by local name (`xmltree` ignores namespace prefixes).

use crate::xmltree::{self, XmlNode};

/// A link in a feed or an entry, with its address made absolute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub rel: String,
    pub kind: String,
    pub href: String,
    pub title: String,
    pub length: Option<u64>,
}

/// A book or a way into more of the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    /// The author(s), from the entry's author elements; for some catalogues only the content says.
    pub author: String,
    /// The description or summary, as plain text with a line per paragraph.
    pub summary: String,
    pub subjects: Vec<String>,
    pub language: String,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    pub title: String,
    pub entries: Vec<Entry>,
    /// The next page of results, if there is one.
    pub next: Option<String>,
    /// How to search this catalogue, as the feed offers it: an OpenSearch description or a search address with
    /// `{searchTerms}` in it.
    pub search: Option<String>,
}

const ACQUISITION: &str = "http://opds-spec.org/acquisition";

impl Entry {
    /// The ways to get the book itself, best first for reading in ScanMaster (EPUB, then HTML, then text).
    pub fn acquisitions(&self) -> Vec<&Link> {
        let mut found: Vec<&Link> = self.links.iter().filter(|l| l.rel.starts_with(ACQUISITION)).collect();
        found.sort_by_key(|l| format_rank(&l.kind, &l.href));
        found
    }

    /// Where a click on this entry goes: another catalogue page (a category, a book's own page).
    pub fn navigation(&self) -> Option<&Link> {
        self.links
            .iter()
            .find(|l| l.kind.contains("opds-catalog") && matches!(l.rel.as_str(), "subsection" | "http://opds-spec.org/sort/popular" | "http://opds-spec.org/sort/new" | "alternate" | "related" | ""))
            .filter(|l| !l.href.is_empty())
    }

    pub fn is_book(&self) -> bool {
        !self.acquisitions().is_empty()
    }
}

/// Lower is better: EPUB, then HTML, then plain text, then the rest; with images before without.
fn format_rank(kind: &str, href: &str) -> u8 {
    let k = kind.to_ascii_lowercase();
    let no_images = href.contains("noimages") || href.contains(".noimages");
    let base = if k.contains("epub") {
        0
    } else if k.contains("html") {
        3
    } else if k.contains("text/plain") {
        5
    } else if k.contains("pdf") {
        7
    } else {
        9
    };
    base + u8::from(no_images)
}

/// The kind of file for a link: "EPUB", "HTML", "Text" ...
pub fn format_name(kind: &str, href: &str) -> &'static str {
    let k = kind.to_ascii_lowercase();
    if k.contains("epub") {
        "EPUB"
    } else if k.contains("html") {
        "HTML"
    } else if k.contains("text/plain") {
        "Text"
    } else if k.contains("pdf") {
        "PDF"
    } else if k.contains("mobi") || href.contains("kindle") {
        "Kindle"
    } else if k.contains("zip") {
        "ZIP"
    } else {
        "File"
    }
}

/// The file extension to save a link as.
pub fn extension_for(kind: &str, href: &str) -> &'static str {
    match format_name(kind, href) {
        "EPUB" => "epub",
        "HTML" => "html",
        "Text" => "txt",
        "PDF" => "pdf",
        "Kindle" => "mobi",
        "ZIP" => "zip",
        _ => "bin",
    }
}

/// Makes `href` absolute against the address of the page it was found in.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    if let Some(stripped) = href.strip_prefix("//") {
        return format!("{scheme}://{stripped}");
    }
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    if href.starts_with('/') {
        return format!("{scheme}://{host}{href}");
    }
    if href.starts_with('?') {
        let path_end = rest.find(['?', '#']).unwrap_or(rest.len());
        return format!("{scheme}://{}{href}", &rest[..path_end]);
    }
    let path = &rest[host_end..];
    let path = path.split(['?', '#']).next().unwrap_or("");
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    format!("{scheme}://{host}{dir}{href}")
}

/// Percent-encodes `text` for use in a query string.
pub fn encode_query(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Plain text of an element and what is inside it: a line per paragraph, white space collapsed.
fn flatten(node: &XmlNode) -> String {
    fn walk(node: &XmlNode, out: &mut String) {
        // A line break inside a paragraph is only white space; paragraphs break lines.
        out.push_str(&node.text.replace(['\n', '\r'], " "));
        for child in &node.children {
            let block = matches!(child.name.as_str(), "p" | "div" | "br" | "li" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "tr");
            if block {
                out.push('\n');
            }
            walk(child, out);
            if block {
                out.push('\n');
            }
        }
    }
    let mut raw = String::new();
    walk(node, &mut raw);
    tidy(&raw)
}

/// Lines trimmed, white space inside a line made one space, blank lines dropped.
pub fn tidy(raw: &str) -> String {
    raw.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn text_of(node: &XmlNode, name: &str) -> String {
    node.child(name).map(|c| tidy(&c.text)).unwrap_or_default()
}

/// Reads one feed. `base` is the address it was fetched from, for relative links.
pub fn parse_feed(xml: &[u8], base: &str) -> Result<Feed, String> {
    let root = xmltree::parse(xml).map_err(|e| format!("not a catalogue feed: {e}"))?;
    if root.name != "feed" {
        return Err("not a catalogue feed (no feed element)".into());
    }
    let link_of = |n: &XmlNode| -> Option<Link> {
        let href = n.attr("href")?;
        // Pictures embedded in the feed itself are of no use here.
        if href.starts_with("data:") {
            return None;
        }
        Some(Link {
            rel: n.attr("rel").unwrap_or("").to_string(),
            kind: n.attr("type").unwrap_or("").to_string(),
            href: resolve(base, href),
            title: n.attr("title").unwrap_or("").to_string(),
            length: n.attr("length").and_then(|l| l.parse().ok()),
        })
    };
    let mut feed = Feed { title: text_of(&root, "title"), ..Default::default() };
    for link in root.children_named("link") {
        match link.attr("rel") {
            Some("next") => feed.next = link_of(link).map(|l| l.href),
            Some("search") if feed.search.is_none() => feed.search = link_of(link).map(|l| l.href),
            _ => {}
        }
    }
    for e in root.children_named("entry") {
        let mut entry = Entry { id: text_of(e, "id"), title: text_of(e, "title"), language: text_of(e, "language"), ..Default::default() };
        entry.author = e.children_named("author").map(|a| text_of(a, "name")).filter(|n| !n.is_empty()).collect::<Vec<_>>().join("; ");
        // A summary element, else the content: some catalogues put the author or the blurb there.
        let summary = e.child("summary").map(flatten).filter(|s| !s.is_empty());
        let content = e.child("content").map(flatten).filter(|s| !s.is_empty());
        entry.summary = summary.or(content).unwrap_or_default();
        entry.subjects = e
            .children_named("category")
            .filter(|c| c.attr("scheme").is_none_or(|s| s.ends_with("LCSH") || s.contains("subject")))
            .filter_map(|c| c.attr("label").or(c.attr("term")))
            .map(str::to_string)
            .collect();
        entry.links = e.children_named("link").filter_map(link_of).collect();
        feed.entries.push(entry);
    }
    Ok(feed)
}

/// The address template of a search from an OpenSearch description (`<Url template="...{searchTerms}...">`),
/// preferring the one that gives an Atom/OPDS answer.
pub fn parse_opensearch(xml: &[u8], base: &str) -> Option<String> {
    let root = xmltree::parse(xml).ok()?;
    let urls: Vec<&XmlNode> = root.children_named("Url").filter(|u| u.attr("template").is_some_and(|t| t.contains("{searchTerms"))).collect();
    let best = urls
        .iter()
        .find(|u| u.attr("type").is_some_and(|t| t.contains("opds") || t.contains("atom")))
        .or_else(|| urls.first())?;
    Some(resolve(base, best.attr("template")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opensearch_description_gives_the_search_template() {
        let xml = r#"<OpenSearchDescription xmlns="http://a9.com/-/spec/opensearch/1.1/"><ShortName>x</ShortName>
          <Url type="text/html" template="/find?q={searchTerms}"/>
          <Url type="application/atom+xml" template="/opds/search?query={searchTerms}&amp;page={startPage?}"/></OpenSearchDescription>"#;
        assert_eq!(parse_opensearch(xml.as_bytes(), "https://x.org/opds/").unwrap(), "https://x.org/opds/search?query={searchTerms}&page={startPage?}");
        assert_eq!(parse_opensearch(b"<a/>", "https://x.org/"), None);
    }

    const LIST: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opds="http://opds-spec.org/2010/catalog">
<title>Books: tom sawyer</title>
<link rel="next" type="application/atom+xml;profile=opds-catalog" href="/ebooks/search.opds/?query=tom+sawyer&amp;start_index=26"/>
<entry><id>https://www.gutenberg.org/ebooks/subjects/search.opds/?query=x</id><title>Subjects</title>
<content type="text">One subject heading matches your search.</content>
<link type="application/atom+xml;profile=opds-catalog" rel="subsection" href="/ebooks/subjects/search.opds/?query=x"/>
<link type="image/png" rel="http://opds-spec.org/image/thumbnail" href="data:image/png;base64,AAAA"/></entry>
<entry><id>https://www.gutenberg.org/ebooks/74.opds</id><title>The Adventures of Tom Sawyer, Complete</title>
<content type="text">Mark Twain</content>
<link type="application/atom+xml;profile=opds-catalog" rel="subsection" href="/ebooks/74.opds"/></entry>
</feed>"#;

    const BOOK: &str = r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dcterms="http://purl.org/dc/terms/"><title>Tom</title>
<entry><title>Tom Sawyer</title>
<content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><p>Title:
Tom Sawyer
</p><p>Summary:
A boy on the Mississippi.
</p><p>Downloads: 49828</p></div></content>
<author><name>Twain, Mark</name></author>
<category scheme="http://purl.org/dc/terms/LCSH" term="Humorous stories"/>
<category scheme="http://purl.org/dc/terms/LCC" term="PS" label="American literature"/>
<dcterms:language>en</dcterms:language>
<link type="application/x-mobipocket-ebook" rel="http://opds-spec.org/acquisition" title="Kindle" length="375256" href="https://www.gutenberg.org/ebooks/74.kindle.noimages"/>
<link type="text/html" rel="http://opds-spec.org/acquisition" href="https://www.gutenberg.org/ebooks/74.html.images"/>
<link type="application/epub+zip" rel="http://opds-spec.org/acquisition" title="EPUB (no images)" length="288680" href="https://www.gutenberg.org/ebooks/74.epub.noimages"/>
<link type="application/epub+zip" rel="http://opds-spec.org/acquisition" title="EPUB" href="https://www.gutenberg.org/ebooks/74.epub.images"/>
</entry></feed>"#;

    #[test]
    fn a_result_list_gives_pages_categories_and_books() {
        let feed = parse_feed(LIST.as_bytes(), "https://www.gutenberg.org/ebooks/search.opds/?query=tom+sawyer").unwrap();
        assert_eq!(feed.title, "Books: tom sawyer");
        assert_eq!(feed.next.as_deref(), Some("https://www.gutenberg.org/ebooks/search.opds/?query=tom+sawyer&start_index=26"));
        assert_eq!(feed.entries.len(), 2);
        let book = &feed.entries[1];
        assert_eq!(book.title, "The Adventures of Tom Sawyer, Complete");
        assert_eq!(book.summary, "Mark Twain");
        assert_eq!(book.navigation().unwrap().href, "https://www.gutenberg.org/ebooks/74.opds");
        // The picture embedded in the feed is dropped.
        assert_eq!(feed.entries[0].links.len(), 1);
    }

    #[test]
    fn a_book_page_gives_description_subjects_and_formats_best_first() {
        let feed = parse_feed(BOOK.as_bytes(), "https://www.gutenberg.org/ebooks/74.opds").unwrap();
        let e = &feed.entries[0];
        assert_eq!(e.author, "Twain, Mark");
        assert_eq!(e.language, "en");
        assert_eq!(e.subjects, vec!["Humorous stories"]);
        assert_eq!(e.summary, "Title: Tom Sawyer\nSummary: A boy on the Mississippi.\nDownloads: 49828");
        assert!(e.is_book());
        let kinds: Vec<&str> = e.acquisitions().iter().map(|l| l.href.rsplit('/').next().unwrap()).collect();
        assert_eq!(kinds, vec!["74.epub.images", "74.epub.noimages", "74.html.images", "74.kindle.noimages"]);
        assert_eq!(e.acquisitions()[1].length, Some(288680));
    }

    #[test]
    fn addresses_are_made_absolute() {
        let base = "https://example.org/opds/catalog/new?page=2";
        assert_eq!(resolve(base, "https://other.org/x"), "https://other.org/x");
        assert_eq!(resolve(base, "//cdn.org/x.epub"), "https://cdn.org/x.epub");
        assert_eq!(resolve(base, "/books/1"), "https://example.org/books/1");
        assert_eq!(resolve(base, "popular"), "https://example.org/opds/catalog/popular");
        assert_eq!(resolve(base, "?page=3"), "https://example.org/opds/catalog/new?page=3");
    }

    #[test]
    fn queries_are_encoded() {
        assert_eq!(encode_query("tom sawyer"), "tom+sawyer");
        assert_eq!(encode_query("caf\u{e9} & co"), "caf%C3%A9+%26+co");
    }

    #[test]
    fn something_that_is_not_a_feed_is_refused() {
        assert!(parse_feed(b"<html><body>403</body></html>", "https://x.org/").is_err());
        assert!(parse_feed(b"not xml at all", "https://x.org/").is_err());
    }

    #[test]
    fn file_kinds_are_named_and_given_extensions() {
        assert_eq!(format_name("application/epub+zip", ""), "EPUB");
        assert_eq!(extension_for("text/html; charset=utf-8", ""), "html");
        assert_eq!(extension_for("application/x-mobipocket-ebook", "x.kindle.noimages"), "mobi");
        assert_eq!(extension_for("application/octet-stream", ""), "bin");
    }
}
