//! DAISY books: opening DAISY 2.02, DAISY 3 (NISO Z39.86) and NIMAS books to read,
//! edit and describe the pictures of, and saving a book as DAISY 3 / NIMAS text.
//!
//! - **DAISY 2.02** (`ncc.html`, XHTML content, SMIL, audio): the text is read from the content
//!   files in reading order (the order the SMIL files give); the audio is not kept.
//! - **DAISY 3 / NISO Z39.86 and NIMAS** (`.opf` package, DTBook XML content, images, and
//!   for DAISY 3 also NCX, SMIL and audio): the DTBook is read; the structure is kept as the
//!   document's own: heading levels, lists (nested), tables with header rows, pictures with their
//!   captions and producer notes (the place for picture descriptions), page numbers, notes,
//!   sidebars, poems, definition lists, block quotes, emphasis, links and equations.
//! - Saving writes a DTBook 2005-3 fileset (`.opf`, `.xml`, `images/`) that reads back to the same
//!   document (and is what NIMAS asks for as its content file).
//!
//! The books are read through [`BookFiles`], so the same code opens a folder or a ZIP.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use crate::dom::{Block, BlockType, DocComment, Document, DocumentMetadata, Note, Page, Run, Style};
use crate::stylesheet;
use crate::html::{self, HtmlNode};

// ---------------------------------------------------------------------------
// Where the book's files come from
// ---------------------------------------------------------------------------

/// The files of a book, by path (forward slashes, relative to the book's root).
pub trait BookFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

/// A book in a folder.
pub struct FolderFiles {
    pub root: PathBuf,
}

impl BookFiles for FolderFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let clean = normalize(path);
        if clean.is_empty() || clean.starts_with("../") {
            return None;
        }
        let full = self.root.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR));
        let meta = std::fs::metadata(&full).ok()?;
        if !meta.is_file() || meta.len() > crate::safe_markup::MAX_IMPORTED_IMAGE_BYTES.max(256 * 1024 * 1024) as u64 {
            return None;
        }
        std::fs::read(full).ok()
    }
}

/// A book in a ZIP archive.
pub struct ZipFiles {
    bytes: Vec<u8>,
    /// Lower-case path -> the entry's own name.
    names: HashMap<String, String>,
}

impl ZipFiles {
    pub fn new(bytes: Vec<u8>) -> Result<Self, String> {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).map_err(|e| format!("not a ZIP file: {e}"))?;
        crate::limits::check_entry_count(archive.len()).map_err(|e| e.to_string())?;
        let names = archive.file_names().filter_map(Result::ok).map(|n| (normalize(&n).to_lowercase(), n.into_owned())).collect();
        Ok(Self { bytes, names })
    }

    /// Every entry's path.
    pub fn paths(&self) -> Vec<String> {
        let mut v: Vec<String> = self.names.values().map(|n| normalize(n)).collect();
        v.sort();
        v
    }
}

impl BookFiles for ZipFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let name = self.names.get(&normalize(path).to_lowercase())?;
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&self.bytes)).ok()?;
        let entry = archive.by_name(name).ok()?;
        crate::limits::read_archive_entry(entry).ok()
    }
}

/// A path with `.` and `..` resolved, forward slashes, no fragment or query, percent-escapes decoded.
pub fn normalize(path: &str) -> String {
    let path = path.split(['#', '?']).next().unwrap_or("");
    let decoded = percent_decode(path).replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && s.is_char_boundary(i + 1) && s.is_char_boundary(i + 3) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn dir_of(path: &str) -> String {
    match normalize(path).rsplit_once('/') {
        Some((dir, _)) => dir.to_string(),
        None => String::new(),
    }
}

/// `href` (as written in a file in `base_dir`) as a path from the book's root.
fn resolve(base_dir: &str, href: &str) -> String {
    if base_dir.is_empty() { normalize(href) } else { normalize(&format!("{base_dir}/{href}")) }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `path` names the navigation file of a DAISY 2.02 book.
pub fn is_ncc(path: &str) -> bool {
    file_name(&normalize(path)).eq_ignore_ascii_case("ncc.html")
}

/// Whether `path` is a package file (`.opf`).
pub fn is_package(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".opf")
}

// ---------------------------------------------------------------------------
// Styles the books use
// ---------------------------------------------------------------------------

pub const TITLE: &str = "Title";
pub const COVER_TITLE: &str = "Cover Title";
pub const AUTHOR: &str = "Author";
pub const PAGE_NUMBER: &str = "Page Number";
pub const SIDEBAR: &str = "Sidebar";
pub const SIDEBAR_HEADING: &str = "Sidebar Heading";
pub const PRODUCER_NOTE: &str = "Producer Note";
pub const POEM_TITLE: &str = "Poem Title";
pub const POEM_AUTHOR: &str = "Poem Author";
pub const POEM_LINE: &str = "Poem Line";
pub const BRIDGEHEAD: &str = "Bridgehead";
pub const DEFINITION_TERM: &str = "Definition Term";
pub const DEFINITION: &str = "Definition";
pub const CITATION: &str = "Citation";
pub const EPIGRAPH: &str = "Epigraph";
pub const ANNOTATION: &str = "Annotation";
pub const NOTE: &str = "Note";
pub const CAPTION: &str = "Caption";
/// A page break as the web page writer puts it.
const PAGE_BREAK: &str = "<hr class=\"smx-page\" />";

/// `<meta>` names in a book ScanMaster wrote: players pass over them.
const OWN_BOOK: &str = "scanmaster:book";
const COMMENTS_META: &str = "scanmaster:comments";
const STYLES_META: &str = "scanmaster:styles";

fn custom_style(name: &str) -> Style {
    let mut s = crate::builtin_styles::all().into_iter().find(|s| s.name == "Normal").unwrap_or_else(|| Style { name: "Normal".into(), ..Default::default() });
    s.name = name.to_string();
    s.based_on = Some("Normal".to_string());
    s.style_type = "paragraph".to_string();
    match name {
        TITLE | COVER_TITLE => {
            s.bold = Some(true);
            s.font_size = Some(40);
            s.alignment = Some("center".into());
        }
        AUTHOR => s.alignment = Some("center".into()),
        PAGE_NUMBER => {
            s.italic = Some(true);
            s.alignment = Some("right".into());
            s.font_size = Some(20);
        }
        SIDEBAR | EPIGRAPH | ANNOTATION | PRODUCER_NOTE | NOTE => {
            s.indent_left = Some(360);
            s.italic = Some(name != SIDEBAR && name != NOTE);
        }
        SIDEBAR_HEADING | BRIDGEHEAD | DEFINITION_TERM | POEM_TITLE => s.bold = Some(true),
        POEM_LINE | POEM_AUTHOR => s.indent_left = Some(360),
        DEFINITION => s.indent_left = Some(360),
        CITATION => s.italic = Some(true),
        _ => {}
    }
    s
}

/// Adds the styles the blocks use that the document does not have yet.
fn add_styles(doc: &mut Document) {
    let mut used: HashSet<String> = HashSet::new();
    fn walk(blocks: &[Block], used: &mut HashSet<String>) {
        for b in blocks {
            used.insert(b.style.clone());
            if let Some(rows) = &b.table_rows {
                for cell in rows.iter().flatten() {
                    walk(cell, used);
                }
            }
        }
    }
    for p in &doc.pages {
        walk(&p.blocks, &mut used);
    }
    for name in used {
        if !doc.styles.contains_key(&name) && is_book_style(&name) {
            doc.styles.insert(name.clone(), custom_style(&name));
        }
    }
    if doc.styles.is_empty() {
        doc.styles = crate::builtin_styles::create_default();
    }
}

fn is_book_style(name: &str) -> bool {
    matches!(
        name,
        TITLE | COVER_TITLE | AUTHOR | PAGE_NUMBER | SIDEBAR | SIDEBAR_HEADING | PRODUCER_NOTE | POEM_TITLE | POEM_AUTHOR | POEM_LINE | BRIDGEHEAD | DEFINITION_TERM | DEFINITION | CITATION | EPIGRAPH | ANNOTATION | NOTE
    )
}

// ---------------------------------------------------------------------------
// Helpers over the parsed XML
// ---------------------------------------------------------------------------

fn name_of(n: &HtmlNode) -> &str {
    match n {
        HtmlNode::Element { name, .. } => name.as_str(),
        HtmlNode::Text(_) => "",
    }
}

fn children_of(n: &HtmlNode) -> &[HtmlNode] {
    match n {
        HtmlNode::Element { children, .. } => children,
        HtmlNode::Text(_) => &[],
    }
}

fn attr<'a>(n: &'a HtmlNode, name: &str) -> Option<&'a str> {
    html::attr_of(n, name)
}

fn find<'a>(n: &'a HtmlNode, name: &str) -> Option<&'a HtmlNode> {
    if name_of(n).eq_ignore_ascii_case(name) {
        return Some(n);
    }
    children_of(n).iter().find_map(|c| find(c, name))
}

fn find_all<'a>(n: &'a HtmlNode, name: &str, out: &mut Vec<&'a HtmlNode>) {
    if name_of(n).eq_ignore_ascii_case(name) {
        out.push(n);
    }
    for c in children_of(n) {
        find_all(c, name, out);
    }
}

fn text_of(n: &HtmlNode) -> String {
    html::element_value(n).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn element(name: &str, attrs: Vec<(String, String)>, children: Vec<HtmlNode>) -> HtmlNode {
    HtmlNode::Element { name: name.to_string(), attrs, children }
}

// ---------------------------------------------------------------------------
// Opening: DAISY 3 / Z39.86 / NIMAS
// ---------------------------------------------------------------------------

/// What a package file says about the book.
#[derive(Default, Debug)]
struct PackageInfo {
    metadata: DocumentMetadata,
    /// The DTBook files, in reading order (paths from the book's root).
    content: Vec<String>,
}

fn read_package(files: &dyn BookFiles, opf_path: &str, fallback_title: &str) -> Result<PackageInfo, String> {
    let bytes = files.read(opf_path).ok_or_else(|| format!("{opf_path} could not be read"))?;
    let root = html::parse_ordered(&bytes).map_err(|e| format!("the package file is not valid XML: {e}"))?;
    let base = dir_of(opf_path);
    let dc = |name: &str| -> Vec<String> {
        let mut found = Vec::new();
        find_all(&root, name, &mut found);
        found.into_iter().map(text_of).filter(|t| !t.is_empty()).collect()
    };
    let mut info = PackageInfo::default();
    info.metadata.title = dc("Title").into_iter().next().unwrap_or_else(|| fallback_title.to_string());
    info.metadata.author = dc("Creator").join(", ");
    info.metadata.subject = dc("Subject").join("; ");
    info.metadata.publisher = dc("Publisher").into_iter().next().unwrap_or_default();
    info.metadata.publication_date = dc("Date").into_iter().next().unwrap_or_default();
    info.metadata.description = dc("Description").into_iter().next().unwrap_or_default();
    if let Some(lang) = dc("Language").into_iter().next() {
        info.metadata.lang = lang;
    }
    info.metadata.isbn = dc("Identifier").into_iter().find(|i| i.to_ascii_lowercase().contains("isbn")).map(|i| i.trim_start_matches("urn:isbn:").trim_start_matches("urn:ISBN:").to_string()).unwrap_or_default();

    let mut items: Vec<&HtmlNode> = Vec::new();
    find_all(&root, "item", &mut items);
    let mut by_id: HashMap<&str, (&str, &str)> = HashMap::new();
    let mut manifest_order: Vec<(&str, &str)> = Vec::new();
    for item in &items {
        if let (Some(id), Some(href)) = (attr(item, "id"), attr(item, "href")) {
            let media = attr(item, "media-type").unwrap_or("");
            by_id.insert(id, (href, media));
            manifest_order.push((href, media));
        }
    }
    let is_dtbook = |href: &str, media: &str| {
        media.to_ascii_lowercase().contains("dtbook") || (href.to_ascii_lowercase().ends_with(".xml") && files.read(&resolve(&base, href)).is_some_and(|b| sniff_dtbook(&b)))
    };
    let mut spine: Vec<&HtmlNode> = Vec::new();
    find_all(&root, "itemref", &mut spine);
    let mut content: Vec<String> = Vec::new();
    for r in spine {
        if let Some((href, media)) = attr(r, "idref").and_then(|id| by_id.get(id)) {
            if is_dtbook(href, media) {
                let p = resolve(&base, href);
                if !content.contains(&p) {
                    content.push(p);
                }
            }
        }
    }
    // DAISY 3's spine lists SMIL files, and NIMAS's lists the content: either way, any
    // DTBook the manifest names that the spine did not is read after.
    for (href, media) in manifest_order {
        if is_dtbook(href, media) {
            let p = resolve(&base, href);
            if !content.contains(&p) {
                content.push(p);
            }
        }
    }
    info.content = content;
    Ok(info)
}

fn sniff_dtbook(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    String::from_utf8_lossy(head).contains("<dtbook")
}

/// Opens the DTBook files of a DAISY 3 or NIMAS package.
pub fn import_package(files: &dyn BookFiles, opf_path: &str, fallback_title: &str) -> Result<Document, String> {
    let info = read_package(files, opf_path, fallback_title)?;
    if info.content.is_empty() {
        return Err("The package has no DTBook content file (this may be an audio-only book, or not a DAISY 3 or NIMAS book).".to_string());
    }
    let mut doc = Document { metadata: info.metadata, ..Default::default() };
    let mut converter = Converter::new(files);
    for path in &info.content {
        let bytes = files.read(path).ok_or_else(|| format!("{path} could not be read"))?;
        converter.add_dtbook(&bytes, path)?;
    }
    converter.finish_into(&mut doc);
    if doc.metadata.title.trim().is_empty() {
        doc.metadata.title = fallback_title.to_string();
    }
    add_styles(&mut doc);
    // A NIMAS book keeps its details in the package, and its page numbering in the content.
    if let Some(opf) = files.read(opf_path) {
        let opf = String::from_utf8_lossy(&opf);
        crate::nimas::read_package(&opf, &mut doc);
        if opf.contains("<dc:Format>NIMAS") {
            for path in &info.content {
                if let Some(content) = files.read(path) {
                    crate::nimas::read_pages(&String::from_utf8_lossy(&content), &mut doc.metadata.nimas);
                }
            }
        }
    }
    Ok(doc)
}

/// Opens a DTBook file on its own.
pub fn import_dtbook(files: &dyn BookFiles, path: &str, fallback_title: &str) -> Result<Document, String> {
    let bytes = files.read(path).ok_or_else(|| format!("{path} could not be read"))?;
    let mut doc = Document::default();
    let mut converter = Converter::new(files);
    converter.add_dtbook(&bytes, path)?;
    converter.finish_into(&mut doc);
    if doc.metadata.title.trim().is_empty() {
        doc.metadata.title = fallback_title.to_string();
    }
    add_styles(&mut doc);
    Ok(doc)
}

/// DTBook -> blocks.
struct Converter<'a> {
    files: &'a dyn BookFiles,
    /// The folder of the DTBook being read.
    base: String,
    pages: Vec<Page>,
    blocks: Vec<Block>,
    image_data: HashMap<String, Vec<u8>>,
    /// Resolved path of a picture -> its key in `image_data`.
    image_keys: HashMap<String, String>,
    notes: Vec<Note>,
    /// Ids of notes that are shown at their reference instead of in the text.
    note_ids: HashSet<String>,
    style_stack: Vec<&'static str>,
    depth: i32,
    title_from_book: String,
    author_from_book: String,
    /// A book ScanMaster wrote: its pages are the marked page numbers, not its parts.
    own: bool,
    /// The first marked page number has been passed.
    seen_break: bool,
    comments: Vec<DocComment>,
    styles: HashMap<String, Style>,
    header_footer: Option<String>,
}

impl<'a> Converter<'a> {
    fn new(files: &'a dyn BookFiles) -> Self {
        Self {
            files,
            base: String::new(),
            pages: Vec::new(),
            blocks: Vec::new(),
            image_data: HashMap::new(),
            image_keys: HashMap::new(),
            notes: Vec::new(),
            note_ids: HashSet::new(),
            style_stack: Vec::new(),
            depth: 0,
            title_from_book: String::new(),
            author_from_book: String::new(),
            own: false,
            seen_break: false,
            comments: Vec::new(),
            styles: HashMap::new(),
            header_footer: None,
        }
    }

    fn add_dtbook(&mut self, bytes: &[u8], path: &str) -> Result<(), String> {
        let text = String::from_utf8_lossy(bytes);
        // The DOCTYPE names an external DTD; a parser that does not load it would choke on the
        // entities the DTD defines, which DTBook does not use. Taking the line out keeps it plain.
        let text = strip_doctype(&text);
        let root = html::parse_ordered(text.as_bytes()).map_err(|e| format!("{path} is not valid XML: {e}"))?;
        self.base = dir_of(path);
        let own = self.own || text.contains(NIMAS_MARK.trim_end()) || {
            let mut metas = Vec::new();
            if let Some(head) = find(&root, "head") {
                find_all(head, "meta", &mut metas);
            }
            metas.iter().any(|m| attr(m, "name") == Some(OWN_BOOK))
        };
        self.own |= text.contains(NIMAS_MARK.trim_end());
        let root = rewrite(&root, own);
        // Notes the text refers to move out of the text.
        let mut refs: Vec<&HtmlNode> = Vec::new();
        find_all(&root, "span", &mut refs);
        let referenced: HashSet<String> = refs.iter().filter_map(|n| attr(n, "data-noteref")).map(str::to_string).collect();
        let mut notes: Vec<&HtmlNode> = Vec::new();
        find_all(&root, "note", &mut notes);
        for n in notes {
            if let Some(id) = attr(n, "id").filter(|id| referenced.contains(*id)) {
                let mut runs: Vec<Run> = Vec::new();
                for part in note_paragraphs(n) {
                    if !runs.is_empty() {
                        runs.push(Run { text: " ".into(), ..Default::default() });
                    }
                    runs.extend(html::inline_runs(&part, html::InlineFmt::default()));
                }
                self.note_ids.insert(id.to_string());
                let unique = if self.notes.iter().any(|x| x.id == id) { format!("{id}_{}", self.notes.len()) } else { id.to_string() };
                self.notes.push(Note { id: unique, kind: "footnote".into(), runs });
            }
        }
        if let Some(head) = find(&root, "head") {
            let mut metas = Vec::new();
            find_all(head, "meta", &mut metas);
            for m in metas {
                match (attr(m, "name").map(str::to_ascii_lowercase).as_deref(), attr(m, "content")) {
                    (Some("dc:title"), Some(c)) if self.title_from_book.is_empty() => self.title_from_book = c.trim().to_string(),
                    (Some("dc:creator"), Some(c)) if self.author_from_book.is_empty() => self.author_from_book = c.trim().to_string(),
                    (Some(OWN_BOOK), _) => self.own = true,
                    (Some(COMMENTS_META), Some(c)) => self.comments.extend(serde_json::from_str::<Vec<DocComment>>(c).unwrap_or_default()),
                    (Some(STYLES_META), Some(c)) => self.styles.extend(serde_json::from_str::<HashMap<String, Style>>(c).unwrap_or_default()),
                    (Some(crate::extras::HEADER_FOOTER), Some(c)) => self.header_footer = Some(c.to_string()),
                    _ => {}
                }
            }
        }
        self.node(&root);
        self.fix_images();
        Ok(())
    }

    fn finish_into(mut self, doc: &mut Document) {
        if self.seen_break || !self.blocks.is_empty() {
            self.end_page();
        }
        if self.pages.is_empty() {
            self.pages.push(Page { number: 1, ..Default::default() });
        }
        for (i, p) in self.pages.iter_mut().enumerate() {
            p.number = i as i32 + 1;
        }
        doc.pages = std::mem::take(&mut self.pages);
        doc.image_data = std::mem::take(&mut self.image_data);
        doc.notes = std::mem::take(&mut self.notes);
        doc.comments = std::mem::take(&mut self.comments);
        if !self.styles.is_empty() {
            doc.styles = std::mem::take(&mut self.styles);
        }
        if let Some(json) = self.header_footer.take() {
            crate::extras::apply_header_footer_json(doc, &json);
        }
        if doc.metadata.title.trim().is_empty() {
            doc.metadata.title = self.title_from_book.clone();
        }
        if doc.metadata.author.trim().is_empty() {
            doc.metadata.author = self.author_from_book.clone();
        }
    }

    /// A new page at a part of someone else's book.
    fn new_page(&mut self) {
        if !self.own && !self.blocks.is_empty() {
            self.end_page();
        }
    }

    fn end_page(&mut self) {
        let blocks = std::mem::take(&mut self.blocks);
        self.pages.push(Page { number: self.pages.len() as i32 + 1, blocks, ..Default::default() });
    }

    fn default_style(&self) -> &'static str {
        self.style_stack.last().copied().unwrap_or("Normal")
    }

    /// A paragraph from `el`'s content, in `style` (`""` = the surrounding style).
    fn paragraph(&mut self, el: &HtmlNode, style: &str) {
        let style = if style.is_empty() { self.default_style().to_string() } else { style.to_string() };
        let mut attrs: Vec<(String, String)> = vec![("data-style".to_string(), style.clone())];
        for key in ["lang", "xml:lang", "dir"] {
            if let Some(v) = attr(el, key) {
                attrs.push((key.to_string(), v.to_string()));
            }
        }
        let p = element("p", attrs, children_of(el).to_vec());
        let mut out = Vec::new();
        html::parse_element(&p, &mut out);
        out.iter_mut().for_each(|b| apply_block_marks(el, b));
        // A paragraph that is all <code> is a code block (how the writer writes one).
        let content: Vec<&HtmlNode> = children_of(el).iter().filter(|c| !matches!(c, HtmlNode::Text(t) if t.trim().is_empty())).collect();
        if matches!(content.as_slice(), [only] if name_of(only) == "code") {
            for b in &mut out {
                b.block_kind = BlockType::Code;
                // (the monospaced font is what a code block is, not formatting of its own)
                b.runs.iter_mut().filter(|r| r.font_face.as_deref() == Some("Courier New")).for_each(|r| r.font_face = None);
            }
        }
        self.blocks.append(&mut out);
    }

    fn heading(&mut self, el: &HtmlNode, level: i32) {
        let level = level.clamp(1, 6);
        let h = element(&format!("h{level}"), Vec::new(), children_of(el).to_vec());
        let mut out = Vec::new();
        html::parse_element(&h, &mut out);
        for b in &mut out {
            apply_block_marks(el, b);
            if let Some(lang) = attr(el, "xml:lang").or_else(|| attr(el, "lang")) {
                b.lang = Some(lang.to_string());
            }
        }
        self.blocks.append(&mut out);
    }

    fn node(&mut self, n: &HtmlNode) {
        let HtmlNode::Element { name, children, .. } = n else { return };
        let tag = name.to_ascii_lowercase();
        match tag.as_str() {
            "head" | "meta" | "link" | "style" | "script" => {}
            "frontmatter" | "bodymatter" | "rearmatter" => {
                self.new_page();
                self.children(children);
            }
            "level1" => {
                self.new_page();
                let saved = self.depth;
                self.depth = 1;
                self.children(children);
                self.depth = saved;
            }
            "level2" | "level3" | "level4" | "level5" | "level6" => {
                let saved = self.depth;
                self.depth = tag[5..].parse().unwrap_or(self.depth + 1);
                self.children(children);
                self.depth = saved;
            }
            "level" => {
                let saved = self.depth;
                self.depth += 1;
                self.children(children);
                self.depth = saved;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading(n, tag[1..].parse().unwrap_or(1)),
            "hd" => {
                if self.style_stack.last() == Some(&SIDEBAR) {
                    self.paragraph(n, SIDEBAR_HEADING);
                } else {
                    let level = self.depth.max(1);
                    self.heading(n, level);
                }
            }
            // What the writer put in because a book must have it, not part of the document.
            "doctitle" | "docauthor" if has_class(n, "sm-auto") => {}
            "doctitle" => self.paragraph(n, TITLE),
            "covertitle" => self.paragraph(n, COVER_TITLE),
            "docauthor" | "byline" => self.paragraph(n, AUTHOR),
            "bridgehead" => self.paragraph(n, BRIDGEHEAD),
            // A page break of ScanMaster's: the first marks where page 1 begins.
            "pagenum" if has_class(n, "sm-break") => {
                if std::mem::replace(&mut self.seen_break, true) {
                    self.end_page();
                }
                if has_class(n, "sm-keep") {
                    self.paragraph(n, PAGE_NUMBER);
                }
            }
            "pagenum" => self.paragraph(n, PAGE_NUMBER),
            "p" | "address" | "dateline" => self.paragraph(n, ""),
            "line" => self.paragraph(n, POEM_LINE),
            "dt" => self.paragraph(n, DEFINITION_TERM),
            "dd" => self.paragraph(n, DEFINITION),
            "cite" => self.paragraph(n, CITATION),
            "title" => self.paragraph(n, if self.in_poem() { POEM_TITLE } else { TITLE }),
            "author" => self.paragraph(n, if self.in_poem() { POEM_AUTHOR } else { AUTHOR }),
            "prodnote" => self.styled_container(n, PRODUCER_NOTE),
            "sidebar" => self.styled_container(n, SIDEBAR),
            "epigraph" => self.styled_container(n, EPIGRAPH),
            "annotation" => self.styled_container(n, ANNOTATION),
            "note" => {
                // Notes the text refers to are in `Document::notes`; any other stays where it is.
                if !attr(n, "id").is_some_and(|id| self.note_ids.contains(id)) {
                    self.styled_container(n, NOTE);
                }
            }
            "blockquote" => {
                self.style_stack.push("Quote");
                self.children(children);
                self.style_stack.pop();
            }
            "poem" | "linegroup" => {
                self.style_stack.push(POEM_LINE);
                self.poem(n);
                self.style_stack.pop();
            }
            "list" => self.list(n, 1),
            "dl" => self.children(children),
            "table" => self.table(n),
            "imggroup" => self.imggroup(n),
            "img" => {
                let mut out = Vec::new();
                html::parse_element(n, &mut out);
                self.blocks.append(&mut out);
            }
            "math" => {
                let mut out = Vec::new();
                html::parse_element(n, &mut out);
                self.blocks.append(&mut out);
            }
            "div" if has_class(n, "sm-newpage") => {
                if std::mem::replace(&mut self.seen_break, true) {
                    self.end_page();
                }
            }
            "div" | "book" | "dtbook" | "html" | "body" => self.children(children),
            _ => {
                // Anything else with text of its own is a paragraph; with only elements, a container.
                if children.iter().any(|c| matches!(c, HtmlNode::Text(t) if !t.trim().is_empty())) {
                    self.paragraph(n, "");
                } else {
                    self.children(children);
                }
            }
        }
    }

    fn in_poem(&self) -> bool {
        self.style_stack.contains(&POEM_LINE)
    }

    fn children(&mut self, children: &[HtmlNode]) {
        for c in children {
            self.node(c);
        }
    }

    /// An element holding blocks (or just text) whose paragraphs get `style`.
    fn styled_container(&mut self, n: &HtmlNode, style: &'static str) {
        let children = children_of(n);
        let has_blocks = children.iter().any(|c| matches!(name_of(c), "p" | "list" | "dl" | "table" | "imggroup" | "img" | "blockquote" | "hd" | "pagenum" | "line" | "linegroup"));
        if has_blocks {
            self.style_stack.push(style);
            self.children(children);
            self.style_stack.pop();
        } else {
            self.paragraph(n, style);
        }
    }

    fn poem(&mut self, n: &HtmlNode) {
        self.children(children_of(n));
    }

    fn list(&mut self, n: &HtmlNode, depth: i32) {
        let kind = attr(n, "type").unwrap_or("ul").to_ascii_lowercase();
        let ordered = kind == "ol";
        let list_style = if !ordered {
            "bullet"
        } else {
            match attr(n, "enum").unwrap_or("1") {
                "a" => "lcletter",
                "A" => "ucletter",
                "i" => "lcroman",
                "I" => "ucroman",
                _ => "arabic",
            }
        };
        let start: i32 = attr(n, "start").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
        let mut first = true;
        for child in children_of(n) {
            match name_of(child) {
                "li" => {
                    // The item's own text (and its paragraphs'), without the lists nested in it.
                    let own: Vec<HtmlNode> = children_of(child).iter().filter(|c| name_of(c) != "list").cloned().collect();
                    let mut runs: Vec<Run> = Vec::new();
                    let mut paragraphs: Vec<Vec<HtmlNode>> = vec![Vec::new()];
                    for c in own {
                        if name_of(&c) == "p" {
                            if !paragraphs.last().is_some_and(Vec::is_empty) {
                                paragraphs.push(Vec::new());
                            }
                            paragraphs.last_mut().unwrap().extend(children_of(&c).to_vec());
                            paragraphs.push(Vec::new());
                        } else {
                            paragraphs.last_mut().unwrap().push(c);
                        }
                    }
                    for part in paragraphs.into_iter().filter(|p| !p.is_empty()) {
                        if !runs.is_empty() {
                            runs.push(Run { text: " ".into(), ..Default::default() });
                        }
                        runs.extend(html::inline_runs(&element("li", Vec::new(), part), html::InlineFmt::default()));
                    }
                    if runs.is_empty() {
                        runs.push(Run::default());
                    }
                    let mut item = Block {
                        block_kind: BlockType::List,
                        level: depth.min(9),
                        is_ordered: ordered,
                        list_style: list_style.to_string(),
                        list_start: if first { start } else { 1 },
                        lang: attr(child, "xml:lang").map(str::to_string),
                        runs,
                        ..Default::default()
                    };
                    apply_block_marks(child, &mut item);
                    self.blocks.push(item);
                    first = false;
                    for nested in children_of(child).iter().filter(|c| name_of(c) == "list") {
                        self.list(nested, depth + 1);
                    }
                }
                "hd" => self.paragraph(child, SIDEBAR_HEADING),
                "pagenum" => self.paragraph(child, PAGE_NUMBER),
                "prodnote" => self.paragraph(child, PRODUCER_NOTE),
                _ => {}
            }
        }
    }

    fn table(&mut self, n: &HtmlNode) {
        if let Some(caption) = children_of(n).iter().find(|c| name_of(c) == "caption") {
            self.paragraph(caption, CAPTION);
        }
        let mut out = Vec::new();
        html::parse_element(n, &mut out);
        self.blocks.append(&mut out);
    }

    fn imggroup(&mut self, n: &HtmlNode) {
        for c in children_of(n) {
            match name_of(c) {
                "img" => {
                    let mut out = Vec::new();
                    html::parse_element(c, &mut out);
                    self.blocks.append(&mut out);
                }
                "caption" => self.paragraph(c, CAPTION),
                "prodnote" => self.paragraph(c, PRODUCER_NOTE),
                "pagenum" => self.paragraph(c, PAGE_NUMBER),
                _ => {}
            }
        }
    }

    /// Gives each picture block its bytes: the file is read and stored under a key of its own.
    fn fix_images(&mut self) {
        let mut blocks = std::mem::take(&mut self.blocks);
        let mut pages = std::mem::take(&mut self.pages);
        self.fix_in(&mut blocks);
        for p in &mut pages {
            self.fix_in(&mut p.blocks);
        }
        self.blocks = blocks;
        self.pages = pages;
    }

    fn fix_in(&mut self, blocks: &mut [Block]) {
        for b in blocks {
            if let Some(rows) = b.table_rows.as_mut() {
                for cell in rows.iter_mut().flatten() {
                    self.fix_in(cell);
                }
            }
            if b.block_kind != BlockType::Image {
                continue;
            }
            let Some(src) = b.image_path.clone().filter(|s| !s.is_empty()) else { continue };
            if self.image_data.contains_key(&src) {
                continue;
            }
            let resolved = resolve(&self.base, &src);
            if let Some(key) = self.image_keys.get(&resolved) {
                b.image_path = Some(key.clone());
                continue;
            }
            let Some(bytes) = self.files.read(&resolved).filter(|b| b.len() <= crate::safe_markup::MAX_IMPORTED_IMAGE_BYTES) else { continue };
            let (ext, _) = html::image_ext_mime(&bytes, &src);
            let key = format!("images/image{}.{ext}", self.image_data.len() + 1);
            self.image_data.insert(key.clone(), bytes);
            self.image_keys.insert(resolved, key.clone());
            b.image_path = Some(key);
        }
    }
}

/// The paragraphs of a note (its `p` children, or the note itself when it has none).
fn note_paragraphs(n: &HtmlNode) -> Vec<HtmlNode> {
    let ps: Vec<HtmlNode> = children_of(n).iter().filter(|c| name_of(c) == "p").cloned().collect();
    if ps.is_empty() { vec![element("p", Vec::new(), children_of(n).to_vec())] } else { ps }
}

/// A paragraph's style, alignment, indentation, spacing and direction, from its element's marks.
fn apply_block_marks(el: &HtmlNode, b: &mut Block) {
    if let Some(style) = attr(el, "data-style").filter(|s| !s.is_empty()) {
        b.style = style.to_string();
    }
    if attr(el, "style").is_some() {
        *b = html::with_block_fmt(std::mem::take(b), el);
    }
    if let Some(dir) = attr(el, "dir").filter(|d| matches!(*d, "rtl" | "ltr")) {
        b.direction = Some(dir.to_string());
    }
}

fn has_class(n: &HtmlNode, class: &str) -> bool {
    attr(n, "class").is_some_and(|c| c.split_whitespace().any(|x| x == class))
}

/// What ScanMaster's classes say, as the attributes and elements the text reader knows.
fn marked(name: &str, attrs: &[(String, String)], mut children: Vec<HtmlNode>, own: bool) -> HtmlNode {
    let mut attrs: Vec<(String, String)> = attrs.to_vec();
    let classes = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("class")).map(|(_, v)| v.clone()).unwrap_or_default();
    let mut css = String::new();
    for token in classes.split_whitespace() {
        // The formatting classes mean something only in a book this program wrote.
        if own {
            if let Some(declaration) = stylesheet::declaration(token) {
                css.push_str(&declaration);
                continue;
            }
            if let Some(v) = token.strip_prefix("style-").and_then(stylesheet::decode) {
                attrs.push(("data-style".to_string(), v));
                continue;
            }
            if let Some(v) = token.strip_prefix("char-").and_then(stylesheet::decode) {
                attrs.push(("data-char-style".to_string(), v));
                continue;
            }
            if token == "underline" || token == "strike" {
                let name = if token == "underline" { "u" } else { "s" };
                children = vec![element(name, Vec::new(), std::mem::take(&mut children))];
                continue;
            }
        }
        let mut add = |key: &str, value: &str| attrs.push((key.to_string(), unclass(value)));
        if let Some(v) = token.strip_prefix("sm-css-") {
            add("style", v);
        } else if let Some(v) = token.strip_prefix("sm-ps-") {
            add("data-style", v);
        } else if let Some(v) = token.strip_prefix("sm-cs-") {
            add("data-char-style", v);
        } else if let Some(v) = token.strip_prefix("sm-bm-") {
            add("data-bookmark", v);
        } else if let Some(v) = token.strip_prefix("sm-cm-") {
            add("data-comment", v);
        } else if token == "table-center" || token == "table-right" {
            add("align", &token[6..]);
        } else if token == "sm-u" || token == "sm-s" {
            children = vec![element(&token[3..], Vec::new(), std::mem::take(&mut children))];
        }
    }
    if !css.is_empty() {
        attrs.push(("style".to_string(), css));
    }
    HtmlNode::Element { name: name.to_string(), attrs, children }
}

/// The classes for a paragraph's or run's CSS; a value with no class of its own is kept as it is.
fn format_classes(css: &str) -> Vec<String> {
    if css.is_empty() {
        return Vec::new();
    }
    stylesheet::classes_for(css).unwrap_or_else(|| vec![format!("sm-css-{}", class_value(css))])
}

/// A value as one class name (and back): only the space that separates classes, and `%`, are encoded.
fn class_value(v: &str) -> String {
    v.replace('%', "%25").replace([' ', '\t', '\r', '\n'], "%20")
}

fn unclass(v: &str) -> String {
    v.replace("%20", " ").replace("%25", "%")
}

/// `noteref` becomes a span the text reader knows (`data-noteref`: the note's id).
fn rewrite(n: &HtmlNode, own: bool) -> HtmlNode {
    match n {
        HtmlNode::Text(t) => HtmlNode::Text(t.clone()),
        HtmlNode::Element { name, attrs, children } => {
            let children: Vec<HtmlNode> = children.iter().map(|c| rewrite(c, own)).collect();
            // An equation's fallback picture is made again when the book is saved.
            if name.rsplit(':').next() == Some("math") {
                let attrs: Vec<(String, String)> = attrs.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("altimg")).cloned().collect();
                return marked(name, &attrs, children, own);
            }
            if name.eq_ignore_ascii_case("noteref") {
                let id = attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case("idref")).map(|(_, v)| v.trim_start_matches('#').to_string()).unwrap_or_default();
                return element("span", vec![("data-noteref".to_string(), id)], children);
            }
            marked(name, attrs, children, own)
        }
    }
}

fn strip_doctype(text: &str) -> String {
    match (text.find("<!DOCTYPE"), text.find("<!doctype")) {
        (Some(i), _) | (None, Some(i)) => {
            // An internal subset ("[ ... ]") has '>' of its own.
            let rest = &text[i..];
            let end = match (rest.find('['), rest.find('>')) {
                (Some(open), Some(first)) if open < first => rest.find("]>").map_or(i, |e| i + e + 2),
                (_, first) => first.map_or(i, |e| i + e + 1),
            };
            format!("{}{}", &text[..i], &text[end..])
        }
        _ => text.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Opening: DAISY 2.02
// ---------------------------------------------------------------------------

fn attr_values(text: &str, pattern: &regex::Regex) -> Vec<String> {
    pattern.captures_iter(text).filter_map(|c| c.get(1)).map(|m| m.as_str().to_string()).collect()
}

/// Opens a DAISY 2.02 book from its `ncc.html`.
pub fn import_daisy202(files: &dyn BookFiles, ncc_path: &str, fallback_title: &str) -> Result<Document, String> {
    let ncc_bytes = files.read(ncc_path).ok_or_else(|| format!("{ncc_path} could not be read"))?;
    let ncc = String::from_utf8_lossy(&ncc_bytes).into_owned();
    let base = dir_of(ncc_path);

    let meta = |name: &str| -> Vec<String> {
        let re = regex::Regex::new(&format!(r#"(?is)<meta\s[^>]*name\s*=\s*["']{}["'][^>]*>"#, regex::escape(name))).expect("valid regex");
        let content = regex::Regex::new(r#"(?is)content\s*=\s*"([^"]*)"|content\s*=\s*'([^']*)'"#).expect("valid regex");
        re.find_iter(&ncc)
            .filter_map(|m| content.captures(m.as_str()).and_then(|c| c.get(1).or_else(|| c.get(2)).map(|v| decode_entities(v.as_str().trim()))))
            .filter(|v| !v.is_empty())
            .collect()
    };
    let mut metadata = DocumentMetadata::default();
    metadata.title = meta("dc:title").into_iter().next().unwrap_or_else(|| fallback_title.to_string());
    metadata.author = meta("dc:creator").join(", ");
    metadata.subject = meta("dc:subject").join("; ");
    metadata.publisher = meta("dc:publisher").into_iter().next().unwrap_or_default();
    metadata.publication_date = meta("dc:date").into_iter().next().unwrap_or_default();
    metadata.description = meta("dc:description").into_iter().next().unwrap_or_default();
    if let Some(lang) = meta("dc:language").into_iter().next() {
        metadata.lang = lang;
    }

    // The navigation points: each links to a SMIL file (or, in a text-only book, straight to content).
    let link = regex::Regex::new(r#"(?is)<h[1-6][^>]*>\s*<a\s[^>]*href\s*=\s*["']([^"']+)["']"#).expect("valid regex");
    let mut targets: Vec<String> = Vec::new();
    for href in attr_values(&ncc, &link) {
        let path = resolve(&base, &href);
        if !path.is_empty() && !targets.contains(&path) {
            targets.push(path);
        }
    }
    // Page numbers and other navigation items link too.
    let any_link = regex::Regex::new(r#"(?is)<span[^>]*>\s*<a\s[^>]*href\s*=\s*["']([^"']+)["']"#).expect("valid regex");
    for href in attr_values(&ncc, &any_link) {
        let path = resolve(&base, &href);
        if !path.is_empty() && !targets.contains(&path) {
            targets.push(path);
        }
    }

    let text_src = regex::Regex::new(r#"(?is)<text\s[^>]*src\s*=\s*["']([^"']+)["']"#).expect("valid regex");
    let mut content: Vec<String> = Vec::new();
    let mut push = |p: String, content: &mut Vec<String>| {
        if !content.contains(&p) {
            content.push(p);
        }
    };
    for target in &targets {
        let lower = target.to_ascii_lowercase();
        if lower.ends_with(".smil") {
            if let Some(bytes) = files.read(target) {
                let smil = String::from_utf8_lossy(&bytes);
                let smil_dir = dir_of(target);
                for src in attr_values(&smil, &text_src) {
                    let p = resolve(&smil_dir, &src);
                    if !p.is_empty() && !p.to_ascii_lowercase().ends_with(".smil") {
                        push(p, &mut content);
                    }
                }
            }
        } else if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".xhtml") {
            if !is_ncc(target) {
                push(target.clone(), &mut content);
            }
        }
    }
    if content.is_empty() {
        return Err("The book's navigation file does not lead to any text content (it may be an audio-only DAISY 2.02 book).".to_string());
    }

    let mut doc = Document { metadata, ..Default::default() };
    doc.styles = crate::builtin_styles::create_default();
    let page_number = regex::Regex::new(r#"(?is)<span\s[^>]*class\s*=\s*["']page-(?:normal|front|special)["'][^>]*>"#).expect("valid regex");
    let own_break = regex::Regex::new(r#"<span class="page-normal sm-break" id="smpg\d+">(\d+)</span>"#).expect("valid regex");
    for (n, path) in content.iter().enumerate() {
        let Some(bytes) = files.read(path) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        // A page number is marked, so it can be told from the text around it.
        let text = own_break.replace_all(&text, |c: &regex::Captures| if &c[1] == "1" { "" } else { PAGE_BREAK }).into_owned();
        let text = page_number.replace_all(&text, r#"<span data-char-style="Page Number">"#).into_owned();
        let mut part = html::import_html(&text, &doc.metadata.title);
        let dir = dir_of(path);
        html::resolve_html_images(&mut part, &|src| files.read(&resolve(&dir, src)));
        doc.notes.append(&mut part.notes);
        doc.comments.append(&mut part.comments);
        if part.header_footer != Default::default() {
            doc.header_footer = std::mem::take(&mut part.header_footer);
        }
        // The pictures of this file get names no other file's can have.
        let mut renamed: HashMap<String, String> = HashMap::new();
        for (key, bytes) in part.image_data {
            let new_key = format!("images/f{}_{}", n + 1, key.trim_start_matches("images/"));
            renamed.insert(key, new_key.clone());
            doc.image_data.insert(new_key, bytes);
        }
        // A file with page breaks keeps its pages, even empty ones.
        let broken = part.pages.len() > 1;
        for mut page in part.pages {
            rename_images(&mut page.blocks, &renamed);
            if page.blocks.is_empty() && !broken {
                continue;
            }
            page.number = doc.pages.len() as i32 + 1;
            doc.pages.push(page);
        }
        for part in [&mut doc.header_footer.header, &mut doc.header_footer.footer, &mut doc.header_footer.even_header, &mut doc.header_footer.even_footer, &mut doc.header_footer.first_header, &mut doc.header_footer.first_footer] {
            rename_images(part, &renamed);
        }
    }
    if doc.pages.is_empty() {
        return Err("The book's content files could not be read.".to_string());
    }
    if doc.pages.iter().flat_map(|p| p.blocks.iter()).any(|b| b.runs.iter().any(|r| r.char_style.as_deref() == Some("Page Number"))) {
        let mut s = custom_style("Page Number");
        s.style_type = "character".to_string();
        s.italic = Some(true);
        doc.styles.insert("Page Number".to_string(), s);
    }
    Ok(doc)
}

fn rename_images(blocks: &mut [Block], map: &HashMap<String, String>) {
    for b in blocks {
        if let Some(rows) = b.table_rows.as_mut() {
            for cell in rows.iter_mut().flatten() {
                rename_images(cell, map);
            }
        }
        if let Some(new_key) = b.image_path.as_ref().and_then(|p| map.get(p)) {
            b.image_path = Some(new_key.clone());
        }
    }
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

/// Finds the entry of a book among the files of a ZIP: its `ncc.html` (DAISY 2.02), or else a package
/// file that names a DTBook. `None` when the archive is not a DAISY book.
pub fn find_entry(zip: &ZipFiles) -> Option<String> {
    let paths = zip.paths();
    let ncc = paths.iter().filter(|p| is_ncc(p)).min_by_key(|p| p.matches('/').count());
    if let Some(p) = ncc {
        return Some(p.clone());
    }
    let mut opfs: Vec<&String> = paths.iter().filter(|p| is_package(p)).collect();
    opfs.sort_by_key(|p| p.matches('/').count());
    for p in opfs {
        if read_package(zip, p, "").is_ok_and(|i| !i.content.is_empty()) {
            return Some(p.clone());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Saving: DTBook 2005-3
// ---------------------------------------------------------------------------

/// The files of a DAISY 3 / NIMAS text book for `doc`: (path from the book's folder, bytes).
/// `base` names the package and content files (`base.opf`, `base.xml`); pictures go in `images/`.
pub fn export_fileset(doc: &Document, base: &str, identifier: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    fileset(doc, base, identifier, false)
}

/// The same book as a DAISY 3 (ANSI/NISO Z39.86-2005) text book: `export_fileset`'s files and a navigation
/// control file (`{base}.ncx`) listing the headings, so a DAISY player can move by heading.
pub fn export_daisy3_fileset(doc: &Document, base: &str, identifier: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    fileset(doc, base, identifier, true)
}

fn fileset(doc: &Document, base: &str, identifier: &str, with_navigation: bool) -> Result<Vec<(String, Vec<u8>)>, String> {
    let base: String = base.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.') { c } else { '_' }).collect();
    let base = base.trim().trim_matches('.').to_string();
    let base = if base.is_empty() { "book".to_string() } else { base };
    let mut writer = DtbWriter::new(doc);
    // Without navigation the book is a NIMAS file set, which has rules of its own (see `nimas`).
    writer.nimas = !with_navigation;
    let dtbook = writer.write(identifier);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut images: Vec<(String, String)> = Vec::new(); // (path in the fileset, media type)
    for (name, bytes) in &writer.images_out {
        let mime = if name.ends_with(".svg") { "image/svg+xml" } else { html::image_ext_mime(bytes, name).1 };
        images.push((format!("images/{name}"), mime.to_string()));
        files.push((format!("images/{name}"), bytes.clone()));
    }
    if !with_navigation {
        // A NIMAS file set holds the content, the package, a PDF of the title pages and the pictures:
        // no style sheet.
        let mut listed: Vec<(String, String)> = vec![(format!("{base}.xml"), "application/x-dtbook+xml".to_string())];
        files.push((format!("{base}.xml"), dtbook.into_bytes()));
        let pages = crate::nimas::page_selection(&doc.metadata.nimas.title_pages, doc.pages.len()).unwrap_or_else(|| vec![1]);
        let mut title_pages = doc.clone();
        title_pages.pages = pages.iter().filter_map(|n| doc.pages.get(n - 1).cloned()).collect();
        let (pdf, _) = crate::tagged_pdf::export_tagged_pdf(&title_pages).map_err(|e| format!("the PDF of the title page could not be made: {e}"))?;
        listed.push((format!("{base}_title_page.pdf"), "application/pdf".to_string()));
        files.push((format!("{base}_title_page.pdf"), pdf));
        listed.extend(images);
        let package = crate::nimas::package(doc, &listed, identifier, &today());
        files.push((format!("{base}.opf"), package.into_bytes()));
        return Ok(files);
    }
    // The style sheet, linked as Z39.86-2005 section 12.2 asks (an XML-Style instruction with `media`).
    // A player that shows no text, or ignores style sheets, reads the book the same.
    let css = format!("{DTBOOK_CSS}{}", stylesheet::rules(&stylesheet::classes_in(&dtbook), &doc.styles));
    let instruction = format!("<?xml-stylesheet href=\"{}.css\" type=\"text/css\" media=\"all\"?>\n", href(&base));
    let dtbook = dtbook.replacen("?>\n", &format!("?>\n{instruction}"), 1);
    files.push((format!("{base}.css"), css.into_bytes()));
    files.push((format!("{base}.xml"), dtbook.into_bytes()));
    if with_navigation {
        files.push((format!("{base}.ncx"), ncx_xml(doc, &base, identifier, &writer.headings, &writer.page_numbers).into_bytes()));
    }
    files.push((format!("{base}.opf"), package_xml(doc, &base, identifier, &images).into_bytes()));
    Ok(files)
}

/// How a DTBook looks in a program that shows it: DTBook's element names mean nothing to CSS by themselves.
const DTBOOK_CSS: &str = "head { display: none; }\n\
book, frontmatter, bodymatter, rearmatter, level, level1, level2, level3, level4, level5, level6, doctitle, docauthor, covertitle, bridgehead, h1, h2, h3, h4, h5, h6, p, list, div, blockquote, poem, linegroup, line, note, prodnote, sidebar, imggroup, caption, pagenum { display: block; }\n\
body, book { font-family: serif; margin: 1em; }\n\
doctitle, h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }\n\
h2 { font-size: 1.5em; font-weight: bold; margin: 0.75em 0; }\n\
h3 { font-size: 1.17em; font-weight: bold; margin: 0.83em 0; }\n\
h4, h5, h6 { font-weight: bold; margin: 1em 0; }\n\
p, list, blockquote { margin: 0.5em 0; }\n\
list { padding-left: 2em; }\n\
li { display: list-item; }\n\
blockquote { margin-left: 2em; }\n\
strong { font-weight: bold; }\n\
em { font-style: italic; }\n\
sup { vertical-align: super; font-size: smaller; }\n\
sub { vertical-align: sub; font-size: smaller; }\n\
table { display: table; border-collapse: collapse; }\n\
thead { display: table-header-group; }\n\
tbody { display: table-row-group; }\n\
tr { display: table-row; }\n\
th, td { display: table-cell; border: 1px solid #999; padding: 0.25em; }\n\
th { font-weight: bold; }\n";

/// A file name as the target of a link.
fn href(name: &str) -> String {
    html::esc_attr(&name.replace('%', "%25").replace(' ', "%20"))
}

/// The package file of a DAISY 3 book.
fn package_xml(doc: &Document, base: &str, identifier: &str, images: &[(String, String)]) -> String {
    let m = &doc.metadata;
    let esc = html::esc;
    let mut opf = String::new();
    opf.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE package PUBLIC \"+//ISBN 0-9673008-1-9//DTD OEB 1.2 Package//EN\" \"http://openebook.org/dtds/oeb-1.2/oebpkg12.dtd\">\n");
    opf.push_str("<package xmlns=\"http://openebook.org/namespaces/oeb-package/1.0/\" unique-identifier=\"uid\">\n<metadata>\n");
    opf.push_str("<dc-metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:oebpackage=\"http://openebook.org/namespaces/oeb-package/1.0/\">\n");
    opf.push_str(&format!("<dc:Title>{}</dc:Title>\n", esc(&m.title)));
    for creator in m.author.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        opf.push_str(&format!("<dc:Creator>{}</dc:Creator>\n", esc(creator)));
    }
    if !m.publisher.trim().is_empty() {
        opf.push_str(&format!("<dc:Publisher>{}</dc:Publisher>\n", esc(&m.publisher)));
    }
    if !m.publication_date.trim().is_empty() {
        opf.push_str(&format!("<dc:Date>{}</dc:Date>\n", esc(&m.publication_date)));
    }
    for subject in m.subject.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        opf.push_str(&format!("<dc:Subject>{}</dc:Subject>\n", esc(subject)));
    }
    if !m.description.trim().is_empty() {
        opf.push_str(&format!("<dc:Description>{}</dc:Description>\n", esc(&m.description)));
    }
    opf.push_str("<dc:Format>ANSI/NISO Z39.86-2005</dc:Format>\n");
    opf.push_str(&format!("<dc:Identifier id=\"uid\">{}</dc:Identifier>\n<dc:Language>{}</dc:Language>\n</dc-metadata>\n", esc(identifier), esc(&m.lang)));
    opf.push_str("<x-metadata>\n<meta name=\"dtb:multimediaType\" content=\"textNCX\" />\n<meta name=\"dtb:multimediaContent\" content=\"text\" />\n");
    opf.push_str("</x-metadata>\n</metadata>\n<manifest>\n");
    opf.push_str(&format!("<item id=\"opf\" href=\"{}.opf\" media-type=\"text/xml\" />\n", html::esc_attr(base)));
    opf.push_str(&format!("<item id=\"dtbook\" href=\"{}.xml\" media-type=\"application/x-dtbook+xml\" />\n", html::esc_attr(base)));
    opf.push_str(&format!("<item id=\"css\" href=\"{}.css\" media-type=\"text/css\" />\n", html::esc_attr(base)));
    {
        opf.push_str(&format!("<item id=\"ncx\" href=\"{}.ncx\" media-type=\"application/x-dtbncx+xml\" />\n", html::esc_attr(base)));
    }
    for (i, (path, mime)) in images.iter().enumerate() {
        opf.push_str(&format!("<item id=\"img{}\" href=\"{}\" media-type=\"{mime}\" />\n", i + 1, html::esc_attr(path)));
    }
    opf.push_str("</manifest>\n<spine>\n<itemref idref=\"dtbook\" />\n</spine>\n</package>\n");
    opf
}

/// The navigation control file of a DAISY 3 text book: one navigation point per heading, nested by level.
fn ncx_xml(doc: &Document, base: &str, identifier: &str, headings: &[(i32, String, String, usize)], pages: &[(String, String, usize)]) -> String {
    let m = &doc.metadata;
    let esc = html::esc;
    let lang = if m.lang.trim().is_empty() { "en" } else { m.lang.as_str() };
    let mut levels: Vec<i32> = Vec::new();
    let mut previous = 0;
    for (depth, ..) in headings {
        let level = (*depth).clamp(1, 6).min(previous + 1);
        levels.push(level);
        previous = level;
    }
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE ncx PUBLIC \"-//NISO//DTD ncx 2005-1//EN\" \"http://www.daisy.org/z3986/2005/ncx-2005-1.dtd\">\n");
    x.push_str(&format!("<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\" xml:lang=\"{}\">\n<head>\n", html::esc_attr(lang)));
    for (name, value) in [
        ("dtb:uid", identifier.to_string()),
        ("dtb:depth", levels.iter().copied().max().unwrap_or(1).to_string()),
        ("dtb:generator", format!("ScanMaster {}", env!("CARGO_PKG_VERSION"))),
        ("dtb:totalPageCount", pages.len().to_string()),
        ("dtb:maxPageNumber", pages.iter().filter_map(|p| p.0.parse::<u32>().ok()).max().unwrap_or(0).to_string()),
    ] {
        x.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", html::esc_attr(&value)));
    }
    x.push_str(&format!("</head>\n<docTitle><text>{}</text></docTitle>\n", esc(&m.title)));
    if !m.author.trim().is_empty() {
        x.push_str(&format!("<docAuthor><text>{}</text></docAuthor>\n", esc(&m.author)));
    }
    x.push_str("<navMap>\n");
    if headings.is_empty() {
        x.push_str(&format!(
            "<navPoint id=\"nav1\" class=\"book\" playOrder=\"1\">\n<navLabel><text>{}</text></navLabel>\n<content src=\"{}.xml\" />\n</navPoint>\n",
            esc(&m.title),
            html::esc_attr(base)
        ));
    }
    // The order everything navigated to comes in (a book without headings starts at its beginning).
    let mut places: Vec<usize> = headings.iter().map(|h| h.3).chain(pages.iter().map(|p| p.2)).collect();
    places.sort_unstable();
    let first = if headings.is_empty() { 2 } else { 1 };
    let order = |place: usize| places.binary_search(&place).unwrap_or(0) + first;
    let mut open: Vec<i32> = Vec::new();
    for (n, ((_, text, id, place), level)) in headings.iter().zip(&levels).enumerate() {
        while open.last().is_some_and(|l| l >= level) {
            x.push_str("</navPoint>\n");
            open.pop();
        }
        x.push_str(&format!(
            "<navPoint id=\"nav{}\" class=\"h{level}\" playOrder=\"{}\">\n<navLabel><text>{}</text></navLabel>\n<content src=\"{}.xml#{id}\" />\n",
            n + 1,
            order(*place),
            esc(text),
            html::esc_attr(base)
        ));
        open.push(*level);
    }
    for _ in open {
        x.push_str("</navPoint>\n");
    }
    x.push_str("</navMap>\n");
    if !pages.is_empty() {
        x.push_str("<pageList>\n<navLabel><text>Pages</text></navLabel>\n");
        for (n, (number, id, place)) in pages.iter().enumerate() {
            let value = number.parse::<u32>().map(|v| format!(" value=\"{v}\"")).unwrap_or_default();
            x.push_str(&format!(
                "<pageTarget id=\"page{}\" type=\"normal\"{value} playOrder=\"{}\">\n<navLabel><text>{}</text></navLabel>\n<content src=\"{}.xml#{id}\" />\n</pageTarget>\n",
                n + 1,
                order(*place),
                esc(number),
                html::esc_attr(base)
            ));
        }
        x.push_str("</pageList>\n");
    }
    x.push_str("</ncx>\n");
    x
}

/// Today's date as YYYY-MM-DD (UTC).
fn today() -> String {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The style sheet of a DAISY 2.02 book (a name no other file of the folder is likely to have).
const DAISY202_CSS: &str = "daisy-book.css";

/// A DAISY 2.02 text book (no audio): `ncc.html` (the navigation control centre), `content.html` (the whole
/// text, with the book's styles and layout), a SMIL file for each part from one heading to the next (the
/// navigation points at these, as DAISY 2.02 has it; here they hold the text only), `master.smil` and the
/// pictures as `images/...`. The text is the web-page export, so what that keeps (formatting, lists, tables,
/// styles, alt text, notes, languages) is kept here.
pub fn export_daisy202_text(doc: &Document, identifier: &str) -> Vec<(String, Vec<u8>)> {
    let m = &doc.metadata;
    let esc = html::esc;
    let esc_a = html::esc_attr;
    let lang = if m.lang.trim().is_empty() { "en" } else { m.lang.as_str() };
    let generator = format!("ScanMaster {}", env!("CARGO_PKG_VERSION"));
    let date = if m.publication_date.trim().is_empty() { today() } else { m.publication_date.trim().to_string() };
    let mut parts = html::export_html_parts(doc);
    // Page breaks as page numbers, which a player can go to (silent ones, `<hr>`, when the
    // book has printed numbers of its own).
    if doc.pages.len() > 1 && !has_page_numbers(doc) {
        let mark = |n: usize| format!("<span class=\"page-normal sm-break\" id=\"smpg{n}\">{n}</span>\n");
        let mut pieces = parts.body.split(PAGE_BREAK);
        let mut body = mark(1);
        body.push_str(pieces.next().unwrap_or_default());
        for (i, piece) in pieces.enumerate() {
            body.push_str(&mark(i + 2));
            body.push_str(piece);
        }
        parts.body = body;
    }

    // An id on every paragraph-level element outside a table (the SMIL files point at these); a heading
    // starts a new part.
    let element = regex::Regex::new(r#"(?is)(</?table\b[^>]*>)|<(p|li|blockquote|pre|h[1-6])\b([^>]*)>|<span class="page-normal sm-break" id="(smpg\d+)">"#).expect("valid regex");
    let id_attr = regex::Regex::new(r#"(?is)\bid\s*=\s*"([^"]*)""#).expect("valid regex");
    let mut table_depth = 0;
    let mut counter = 0;
    // (id, heading level when it is a heading)
    let mut items: Vec<(String, Option<i32>)> = Vec::new();
    let body = element
        .replace_all(&parts.body, |c: &regex::Captures| {
            if let Some(table) = c.get(1) {
                let t = table.as_str();
                if t.starts_with("</") {
                    table_depth -= 1;
                    return t.to_string();
                }
                table_depth += 1;
                if table_depth > 1 {
                    return t.to_string();
                }
                counter += 1;
                let id = format!("sm{counter}");
                items.push((id.clone(), None));
                return format!("<table id=\"{id}\"{}", &t["<table".len()..]);
            }
            if let Some(page) = c.get(4) {
                items.push((page.as_str().to_string(), None));
                return c[0].to_string();
            }
            let tag = c[2].to_ascii_lowercase();
            let attrs = c.get(3).map_or("", |a| a.as_str());
            if table_depth > 0 {
                return c[0].to_string();
            }
            let level = tag.strip_prefix('h').and_then(|l| l.parse::<i32>().ok());
            if let Some(existing) = id_attr.captures(attrs) {
                items.push((existing[1].to_string(), level));
                return c[0].to_string();
            }
            counter += 1;
            let id = format!("sm{counter}");
            items.push((id.clone(), level));
            format!("<{tag} id=\"{id}\"{attrs}>")
        })
        .into_owned();

    // The headings' texts.
    let heading = regex::Regex::new(r##"(?is)<h[1-6]\b[^>]*\bid\s*=\s*"([^"]*)"[^>]*>(.*?)</h[1-6]>"##).expect("valid regex");
    let tags = regex::Regex::new(r"(?s)<[^>]*>").expect("valid regex");
    let heading_text: HashMap<String, String> = heading
        .captures_iter(&body)
        .map(|c| (c[1].to_string(), decode_entities(&tags.replace_all(&c[2], "")).split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect();

    // Parts: the start (the book's title), then one from each heading.
    struct Part {
        title: String,
        level: i32,
        ids: Vec<String>,
    }
    let mut book_parts: Vec<Part> = vec![Part { title: m.title.clone(), level: 1, ids: vec!["sm0".to_string()] }];
    let mut previous = 1;
    for (id, level) in &items {
        if let Some(l) = level {
            let level = (*l).clamp(1, 6).min(previous + 1);
            previous = level;
            book_parts.push(Part { title: heading_text.get(id).cloned().unwrap_or_default(), level, ids: Vec::new() });
        }
        book_parts.last_mut().expect("a part").ids.push(id.clone());
    }
    let smil_name = |n: usize| format!("s{:04}.smil", n + 1);
    let par_id = |n: usize, k: usize| format!("p{}_{}", n + 1, k + 1);

    let mut content = String::new();
    content.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n");
    content.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{}\" xml:lang=\"{}\">\n<head>\n", esc_a(lang), esc_a(lang)));
    content.push_str(&format!("<meta http-equiv=\"Content-type\" content=\"text/html; charset=utf-8\" />\n<title>{}</title>\n", esc(&m.title)));
    content.push_str(&format!(
        "<meta name=\"dc:title\" content=\"{}\" />\n<meta name=\"dc:identifier\" content=\"{}\" />\n<meta name=\"dc:format\" content=\"Daisy 2.02\" />\n",
        esc_a(&m.title),
        esc_a(identifier)
    ));
    // Headers and footers, kept where a player does not read them.
    content.push_str(&html::header_footer_meta(doc));
    // DAISY 2.02 section 2.1.13.2: style sheets are linked with <link>, naming the medium.
    let stylesheet_link = format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{DAISY202_CSS}\" media=\"all\" />\n");
    content.push_str(&format!("<meta name=\"{}\" content=\"1\" />\n{stylesheet_link}</head>\n<body>\n<a id=\"sm0\"></a>\n{body}\n</body>\n</html>\n", stylesheet::CLASSES_META));

    let mut files: Vec<(String, Vec<u8>)> = vec![(DAISY202_CSS.to_string(), parts.css.clone().into_bytes())];

    // The navigation: the first entry is the book's title, then every heading, one level deeper at most each time.
    let mut ncc = String::new();
    ncc.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n");
    ncc.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{}\" xml:lang=\"{}\">\n<head>\n", esc_a(lang), esc_a(lang)));
    ncc.push_str(&format!("<meta http-equiv=\"Content-type\" content=\"text/html; charset=utf-8\" />\n<title>{}</title>\n", esc(&m.title)));
    let mut entries = String::new();
    let mut max_level = 1;
    let mut page_count = 0;
    for (n, part) in book_parts.iter().enumerate() {
        max_level = max_level.max(part.level);
        let class = if n == 0 { " class=\"title\"" } else { "" };
        entries.push_str(&format!("<h{0}{class} id=\"n{n}\"><a href=\"{1}#{2}\">{3}</a></h{0}>\n", part.level, smil_name(n), par_id(n, 0), esc(&part.title)));
        for (k, id) in part.ids.iter().enumerate() {
            if let Some(number) = id.strip_prefix("smpg") {
                page_count += 1;
                entries.push_str(&format!("<span class=\"page-normal\" id=\"n{id}\"><a href=\"{}#{}\">{number}</a></span>\n", smil_name(n), par_id(n, k)));
            }
        }
    }
    let meta = [
        ("dc:title", m.title.clone()),
        ("dc:creator", m.author.clone()),
        ("dc:date", date.clone()),
        ("dc:format", "Daisy 2.02".to_string()),
        ("dc:identifier", identifier.to_string()),
        ("dc:language", lang.to_string()),
        ("dc:publisher", if m.publisher.trim().is_empty() { generator.clone() } else { m.publisher.clone() }),
        ("ncc:charset", "utf-8".to_string()),
        ("ncc:depth", max_level.to_string()),
        ("ncc:files", (4 + book_parts.len() + parts.images.len()).to_string()),
        ("ncc:footnotes", "0".to_string()),
        ("ncc:generator", generator.clone()),
        ("ncc:kByteSize", "0".to_string()),
        ("ncc:maxPageNormal", page_count.to_string()),
        ("ncc:multimediaType", "textNcc".to_string()),
        ("ncc:pageFront", "0".to_string()),
        ("ncc:pageNormal", page_count.to_string()),
        ("ncc:pageSpecial", "0".to_string()),
        ("ncc:prodNotes", "0".to_string()),
        ("ncc:setInfo", "1 of 1".to_string()),
        ("ncc:sidebars", "0".to_string()),
        ("ncc:tocItems", (book_parts.len() + page_count).to_string()),
        ("ncc:totalTime", "00:00:00".to_string()),
    ];
    for (name, value) in meta {
        if value.trim().is_empty() {
            continue;
        }
        ncc.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_a(&value)));
    }
    ncc.push_str(&format!("{stylesheet_link}</head>\n<body>\n{entries}</body>\n</html>\n"));
    files.push(("ncc.html".to_string(), ncc.into_bytes()));
    files.push(("content.html".to_string(), content.into_bytes()));

    // A SMIL file for each part, pointing at its text.
    for (n, part) in book_parts.iter().enumerate() {
        let mut smil = String::new();
        smil.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE smil PUBLIC \"-//W3C//DTD SMIL 1.0//EN\" \"http://www.w3.org/TR/REC-smil/SMIL10.dtd\">\n<smil>\n<head>\n");
        for (name, value) in [
            ("dc:format", "Daisy 2.02".to_string()),
            ("dc:title", part.title.clone()),
            ("dc:identifier", identifier.to_string()),
            ("ncc:generator", generator.clone()),
            ("ncc:totalElapsedTime", "0:00:00".to_string()),
            ("ncc:timeInThisSmil", "0:00:00".to_string()),
        ] {
            smil.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_a(&value)));
        }
        smil.push_str("<layout>\n<region id=\"txtView\" />\n</layout>\n</head>\n<body>\n<seq dur=\"0s\">\n");
        for (k, id) in part.ids.iter().enumerate() {
            smil.push_str(&format!("<par endsync=\"last\" id=\"{}\">\n<text src=\"content.html#{}\" id=\"x{}_{}\" />\n</par>\n", par_id(n, k), esc_a(id), n + 1, k + 1));
        }
        smil.push_str("</seq>\n</body>\n</smil>\n");
        files.push((smil_name(n), smil.into_bytes()));
    }
    let mut master = String::new();
    master.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE smil PUBLIC \"-//W3C//DTD SMIL 1.0//EN\" \"http://www.w3.org/TR/REC-smil/SMIL10.dtd\">\n<smil>\n<head>\n");
    for (name, value) in [
        ("dc:format", "Daisy 2.02".to_string()),
        ("dc:title", m.title.clone()),
        ("dc:identifier", identifier.to_string()),
        ("ncc:generator", generator.clone()),
        ("ncc:timeInThisSmil", "0:00:00".to_string()),
    ] {
        master.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_a(&value)));
    }
    master.push_str("<layout>\n<region id=\"txtView\" />\n</layout>\n</head>\n<body>\n");
    for (n, part) in book_parts.iter().enumerate() {
        master.push_str(&format!("<ref src=\"{}\" title=\"{}\" id=\"ms{}\" />\n", smil_name(n), esc_a(&part.title), n + 1));
    }
    master.push_str("</body>\n</smil>\n");
    files.push(("master.smil".to_string(), master.into_bytes()));
    files.extend(parts.images);
    files
}

struct DtbWriter<'a> {
    doc: &'a Document,
    out: String,
    /// Picture key -> the file name it is written under.
    image_names: HashMap<String, String>,
    images_out: Vec<(String, Vec<u8>)>,
    /// Writing a NIMAS file set; `equations` counts its equation pictures.
    nimas: bool,
    equations: u32,
    next_id: usize,
    /// Ids of the notes the text refers to.
    noted: HashSet<String>,
    /// The headings written: (depth, text, id, place among all that is navigated to).
    headings: Vec<(i32, String, String, usize)>,
    /// The page numbers written: (number, id, place), for the navigation file's page list.
    page_numbers: Vec<(String, String, usize)>,
    places: usize,
    /// Page breaks still to be marked: (the block each comes before, its number).
    breaks: VecDeque<(usize, usize)>,
    /// The next page number paragraph is also where its page begins.
    break_here: bool,
    silent_breaks: bool,
    /// Bookmarks that have their id.
    bookmarked: HashSet<String>,
}

type Flat<'b> = Vec<&'b Block>;

impl<'a> DtbWriter<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            out: String::new(),
            image_names: HashMap::new(),
            images_out: Vec::new(),
            nimas: false,
            equations: 0,
            next_id: 0,
            noted: HashSet::new(),
            headings: Vec::new(),
            page_numbers: Vec::new(),
            places: 0,
            breaks: VecDeque::new(),
            break_here: false,
            silent_breaks: false,
            bookmarked: HashSet::new(),
        }
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }

    fn write(&mut self, identifier: &str) -> String {
        let doc = self.doc;
        let m = &doc.metadata;
        let esc = html::esc;
        let esc_a = html::esc_attr;
        // The blocks in order, pages joined.
        let blocks: Flat = doc.pages.iter().flat_map(|p| p.blocks.iter()).collect();
        let mut title: Option<&Block> = None;
        let mut cover: Option<&Block> = None;
        let mut authors: Vec<&Block> = Vec::new();
        let mut rest: Flat = Vec::new();
        let mut seen_heading = false;
        // How many blocks come before each page: where its number is marked.
        let mut page_starts: Vec<usize> = Vec::new();
        let mut count = 0;
        // NIMAS numbers every page, the only one of a one-page book too.
        if doc.pages.len() > 1 || self.nimas {
            for p in &doc.pages {
                page_starts.push(count);
                count += p.blocks.len();
            }
        }
        self.silent_breaks = has_page_numbers(doc);
        for (index, b) in blocks.iter().enumerate() {
            for (page, _) in page_starts.iter().enumerate().filter(|(_, s)| **s == index) {
                self.breaks.push_back((rest.len(), page + 1));
            }
            if b.block_kind == BlockType::Heading {
                seen_heading = true;
            }
            if !seen_heading && b.style == TITLE && title.is_none() {
                title = Some(b);
            } else if !seen_heading && b.style == COVER_TITLE && cover.is_none() {
                cover = Some(b);
            } else if !seen_heading && b.style == AUTHOR {
                authors.push(b);
            } else {
                rest.push(b);
            }
        }
        // Pages with nothing in them at the end of the book.
        for (page, _) in page_starts.iter().enumerate().filter(|(_, s)| **s == blocks.len()) {
            self.breaks.push_back((rest.len(), page + 1));
        }
        for n in &doc.notes {
            self.noted.insert(n.id.clone());
        }

        let lang = if m.lang.trim().is_empty() { "en" } else { m.lang.as_str() };
        let mut s = String::new();
        s.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE dtbook PUBLIC \"-//NISO//DTD dtbook 2005-3//EN\" \"http://www.daisy.org/z3986/2005/dtbook-2005-3.dtd\"");
        // NIMAC's "MathML: Preparing NIMAS File Sets": the declaration for MathML 3.0.
        if self.nimas && has_math(doc) {
            s.push_str(MATHML_SUBSET);
        }
        s.push_str(">\n");
        let lang = if self.nimas { lang.split([';', ',']).next().unwrap_or(lang).trim() } else { lang };
        if self.nimas {
            // Says the classes are ScanMaster's own: a NIMAS <head> stays empty.
            s.push_str(NIMAS_MARK);
            // Which pages made the title page PDF, so a reopened book makes the same one.
            let pages = &doc.metadata.nimas.title_pages;
            if crate::nimas::page_selection(pages, doc.pages.len()).is_some() && !pages.trim().is_empty() {
                s.push_str(&format!("<?scanmaster title-pages {}?>\n", pages.trim()));
            }
        }
        s.push_str(&format!(
            "<dtbook xmlns=\"http://www.daisy.org/z3986/2005/dtbook/\"{} version=\"2005-3\" xml:lang=\"{}\">\n<head>\n",
            if has_math(doc) { " xmlns:m=\"http://www.w3.org/1998/Math/MathML\"" } else { "" },
            esc_a(lang)
        ));
        let head_at = s.len();
        s.push_str(&format!("<meta name=\"dtb:uid\" content=\"{}\" />\n<meta name=\"dc:Title\" content=\"{}\" />\n", esc_a(identifier), esc_a(&m.title)));
        if !m.author.trim().is_empty() {
            s.push_str(&format!("<meta name=\"dc:Creator\" content=\"{}\" />\n", esc_a(&m.author)));
        }
        if !m.publication_date.trim().is_empty() {
            s.push_str(&format!("<meta name=\"dc:Date\" content=\"{}\" />\n", esc_a(&m.publication_date)));
        }
        s.push_str(&format!("<meta name=\"dc:Identifier\" content=\"{}\" />\n<meta name=\"dc:Language\" content=\"{}\" />\n", esc_a(identifier), esc_a(lang)));
        // What DTBook has no element for, where a player does not read it.
        let meta = |name: &str, value: &str| format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_a(value));
        s.push_str(&meta(OWN_BOOK, "1"));
        if !doc.comments.is_empty() {
            s.push_str(&crate::extras::safe_json(&doc.comments).map(|j| meta(COMMENTS_META, &j)).unwrap_or_default());
        }
        if !doc.styles.is_empty() {
            let styles: BTreeMap<&String, &Style> = doc.styles.iter().collect();
            s.push_str(&crate::extras::safe_json(&styles).map(|j| meta(STYLES_META, &j)).unwrap_or_default());
        }
        if let Some(json) = crate::extras::header_footer_json(doc) {
            s.push_str(&meta(crate::extras::HEADER_FOOTER, &json));
        }
        // NIMAS: metadata is only in the package (NIMAC Metadata Guidelines, introduction).
        if self.nimas {
            s.truncate(head_at);
        }
        s.push_str("</head>\n<book>\n");

        // Front matter: the title (required), cover title, authors.
        let runs_xml = |w: &mut Self, b: &Block| w.inline(&b.runs);
        s.push_str("<frontmatter>\n");
        match title {
            Some(b) => {
                let t = runs_xml(self, b);
                s.push_str(&format!("<doctitle{}>{t}</doctitle>\n", block_class(b, &[TITLE])));
            }
            None => s.push_str(&format!("<doctitle class=\"sm-auto\">{}</doctitle>\n", esc(&m.title))),
        }
        if let Some(b) = cover {
            let t = runs_xml(self, b);
            s.push_str(&format!("<covertitle{}>{t}</covertitle>\n", block_class(b, &[COVER_TITLE])));
        }
        if authors.is_empty() && !m.author.trim().is_empty() {
            // NIMAS: one for each author.
            let names = if self.nimas { crate::nimas::list(&m.author) } else { vec![m.author.clone()] };
            for name in names {
                s.push_str(&format!("<docauthor class=\"sm-auto\">{}</docauthor>\n", esc(&name)));
            }
        }
        for b in authors {
            let t = runs_xml(self, b);
            s.push_str(&format!("<docauthor{}>{t}</docauthor>\n", block_class(b, &[AUTHOR])));
        }
        // A NIMAS book says which pages are front and back matter; anything else is all body.
        let details = &doc.metadata.nimas;
        let (front, back) = if self.nimas { (details.front_pages as usize, details.back_matter_page as usize) } else { (0, 0) };
        let back = if back > front && back <= doc.pages.len() { back } else { usize::MAX };
        let breaks = std::mem::take(&mut self.breaks);
        let start_of = |page: usize| breaks.iter().find(|(_, p)| *p >= page).map_or(rest.len(), |(at, _)| *at);
        let front_end = if front == 0 { 0 } else { start_of(front + 1) };
        let back_start = if back == usize::MAX { rest.len() } else { start_of(back) }.max(front_end);
        let mut part = |w: &mut Self, from: usize, to: usize, pages: std::ops::Range<usize>| -> String {
            w.breaks = breaks.iter().filter(|(_, p)| pages.contains(p)).map(|(at, p)| (at - from, *p)).collect();
            if from == to && w.breaks.is_empty() {
                return String::new();
            }
            w.out.clear();
            w.body(&rest[from..to].to_vec());
            std::mem::take(&mut w.out)
        };
        let front_xml = part(self, 0, front_end, 1..front + 1);
        let body_xml = part(self, front_end, back_start, front + 1..back);
        let back_xml = if back == usize::MAX { String::new() } else { part(self, back_start, rest.len(), back..usize::MAX) };
        s.push_str(&front_xml);
        s.push_str("</frontmatter>\n");
        if !body_xml.is_empty() {
            s.push_str(&format!("<bodymatter>\n{body_xml}</bodymatter>\n"));
        }

        // The back matter, and the notes the text refers to.
        if !back_xml.is_empty() || !doc.notes.is_empty() {
            s.push_str(&format!("<rearmatter>\n{back_xml}"));
        }
        if !doc.notes.is_empty() {
            s.push_str("<level1 class=\"notes\">\n");
            for n in &doc.notes {
                let id = esc_a(&n.id);
                let body = self.inline(&n.runs);
                s.push_str(&format!("<note id=\"{id}\"><p>{body}</p></note>\n"));
            }
            s.push_str("</level1>\n");
        }
        if !back_xml.is_empty() || !doc.notes.is_empty() {
            s.push_str("</rearmatter>\n");
        }
        s.push_str("</book>\n</dtbook>\n");
        s
    }

    /// The blocks as levels: a heading opens a level of its depth, closing the ones at or below it.
    fn body(&mut self, blocks: &Flat) {
        let mut open: i32 = 0;
        let mut i = 0;
        // Text before the first heading is in a level of its own.
        let first_heading = blocks.iter().position(|b| b.block_kind == BlockType::Heading);
        let preface_end = first_heading.unwrap_or(blocks.len());
        if preface_end > 0 || blocks.is_empty() {
            self.out.push_str("<level1>\n");
            open = 1;
            self.paged(blocks, 0, preface_end);
            i = preface_end;
            if first_heading.is_some() {
                self.out.push_str("</level1>\n");
                open = 0;
            }
        }
        while i < blocks.len() {
            let b = blocks[i];
            if b.block_kind == BlockType::Heading {
                let level = b.level.clamp(1, 6);
                while open >= level {
                    self.out.push_str(&format!("</level{open}>\n"));
                    open -= 1;
                }
                while open < level - 1 {
                    open += 1;
                    self.out.push_str(&format!("<level{open}>\n"));
                }
                open += 1;
                let text = self.inline(&b.runs);
                let lang = lang_attr(b.lang.as_deref());
                let id = format!("h{}", self.headings.len() + 1);
                let plain: String = b.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("");
                self.out.push_str(&format!("<level{open}>\n"));
                self.mark_pages(i, None);
                self.places += 1;
                self.headings.push((open, plain.split_whitespace().collect::<Vec<_>>().join(" "), id.clone(), self.places));
                self.out.push_str(&format!("<h{open} id=\"{id}\"{lang}{}>{text}</h{open}>\n", block_class(b, &[])));
                i += 1;
                continue;
            }
            let end = blocks[i..].iter().position(|x| x.block_kind == BlockType::Heading).map_or(blocks.len(), |p| i + p);
            self.paged(blocks, i, end);
            i = end;
        }
        self.mark_pages(usize::MAX, None);
        while open > 0 {
            self.out.push_str(&format!("</level{open}>\n"));
            open -= 1;
        }
    }

    /// `blocks[from..to]` (no heading among them), with the page numbers that fall in it.
    fn paged(&mut self, blocks: &Flat, from: usize, to: usize) {
        let mut at = from;
        while at < to {
            self.mark_pages(at, Some(blocks[at]));
            let end = self.breaks.front().map_or(to, |(p, _)| (*p).clamp(at + 1, to));
            let group = blocks[at..end].to_vec();
            self.blocks_xml(&group);
            at = end;
        }
    }

    /// Writes the page numbers that come before block `at` (`first`).
    fn mark_pages(&mut self, at: usize, first: Option<&Block>) {
        while self.breaks.front().is_some_and(|(p, _)| *p <= at) {
            let Some((_, number)) = self.breaks.pop_front() else { return };
            let last = !self.breaks.front().is_some_and(|(p, _)| *p <= at);
            // A page that begins with its own number has it already.
            if last && first.is_some_and(|b| b.style == PAGE_NUMBER && b.block_kind == BlockType::Paragraph) {
                self.break_here = true;
                return;
            }
            // Numbers of ScanMaster's own would clash with the printed ones a book already has.
            if self.silent_breaks {
                self.out.push_str("<div class=\"sm-newpage\"><p></p></div>\n");
                continue;
            }
            let id = self.id("pg");
            self.places += 1;
            let label = if self.nimas { crate::nimas::page_label(&self.doc.metadata.nimas, number) } else { number.to_string() };
            let kind = crate::nimas::page_kind(&label);
            self.page_numbers.push((label.clone(), id.clone(), self.places));
            self.out.push_str(&format!("<pagenum id=\"{id}\" page=\"{kind}\" class=\"sm-break\">{label}</pagenum>\n"));
        }
    }

    /// A run of blocks with no heading among them.
    fn blocks_xml(&mut self, blocks: &[&Block]) {
        let mut i = 0;
        while i < blocks.len() {
            let b = blocks[i];
            match b.block_kind {
                BlockType::Image => {
                    i += self.imggroup(&blocks[i..]);
                    continue;
                }
                BlockType::List => {
                    let end = blocks[i..].iter().position(|x| x.block_kind != BlockType::List).map_or(blocks.len(), |p| i + p);
                    self.list(&blocks[i..end]);
                    i = end;
                    continue;
                }
                BlockType::Table => self.table(b, None),
                BlockType::Break => {}
                // A caption just before a table is the table's own.
                _ if b.style == CAPTION && b.block_kind == BlockType::Paragraph && blocks.get(i + 1).is_some_and(|n| n.block_kind == BlockType::Table) => {
                    self.table(blocks[i + 1], Some(b));
                    i += 2;
                    continue;
                }
                _ => {
                    let used = self.styled(&blocks[i..]);
                    i += used;
                    continue;
                }
            }
            i += 1;
        }
    }

    /// Paragraph-like blocks by style; returns how many blocks were used (groups take several).
    fn styled(&mut self, blocks: &[&Block]) -> usize {
        let b = blocks[0];
        // A quotation is one by its kind as much as by its style.
        let style = if b.block_kind == BlockType::Quote { "Quote" } else { b.style.as_str() };
        let same = |s: &[&str]| blocks.iter().take_while(|x| s.contains(&x.style.as_str()) && x.block_kind != BlockType::Image && x.block_kind != BlockType::Table).count();
        match style {
            "Quote" => {
                let n = blocks.iter().take_while(|x| x.block_kind == BlockType::Quote || x.style == "Quote").count();
                self.out.push_str("<blockquote>\n");
                for q in &blocks[..n] {
                    let t = self.inline(&q.runs);
                    let lang = lang_attr(q.lang.as_deref());
                    self.out.push_str(&format!("<p{lang}{}>{t}</p>\n", block_class(q, &["Quote"])));
                }
                self.out.push_str("</blockquote>\n");
                n
            }
            SIDEBAR | SIDEBAR_HEADING => {
                let n = same(&[SIDEBAR, SIDEBAR_HEADING]);
                self.out.push_str("<sidebar render=\"optional\">\n");
                for q in &blocks[..n] {
                    let t = self.inline(&q.runs);
                    let class = block_class(q, &[SIDEBAR, SIDEBAR_HEADING]);
                    if q.style == SIDEBAR_HEADING {
                        self.out.push_str(&format!("<hd{class}>{t}</hd>\n"));
                    } else {
                        self.out.push_str(&format!("<p{class}>{t}</p>\n"));
                    }
                }
                self.out.push_str("</sidebar>\n");
                n
            }
            POEM_TITLE | POEM_AUTHOR | POEM_LINE => {
                let n = same(&[POEM_TITLE, POEM_AUTHOR, POEM_LINE]);
                self.out.push_str("<poem>\n");
                let mut in_group = false;
                for q in &blocks[..n] {
                    let t = self.inline(&q.runs);
                    let class = block_class(q, &[POEM_TITLE, POEM_AUTHOR, POEM_LINE]);
                    match q.style.as_str() {
                        POEM_TITLE => self.out.push_str(&format!("<title{class}>{t}</title>\n")),
                        POEM_AUTHOR => self.out.push_str(&format!("<author{class}>{t}</author>\n")),
                        _ => {
                            if !in_group {
                                self.out.push_str("<linegroup>\n");
                                in_group = true;
                            }
                            self.out.push_str(&format!("<line{class}>{t}</line>\n"));
                        }
                    }
                }
                if in_group {
                    self.out.push_str("</linegroup>\n");
                }
                self.out.push_str("</poem>\n");
                n
            }
            DEFINITION_TERM | DEFINITION => {
                let n = same(&[DEFINITION_TERM, DEFINITION]);
                self.out.push_str("<dl>\n");
                for q in &blocks[..n] {
                    let t = self.inline(&q.runs);
                    let tag = if q.style == DEFINITION_TERM { "dt" } else { "dd" };
                    self.out.push_str(&format!("<{tag}{}>{t}</{tag}>\n", block_class(q, &[DEFINITION_TERM, DEFINITION])));
                }
                self.out.push_str("</dl>\n");
                n
            }
            PAGE_NUMBER => {
                let t = self.plain(&b.runs);
                let id = self.id("pg");
                self.places += 1;
                self.page_numbers.push((b.runs.iter().map(|r| r.text.as_str()).collect::<String>().trim().to_string(), id.clone(), self.places));
                let marks = if std::mem::take(&mut self.break_here) { " class=\"sm-break sm-keep\"" } else { "" };
                let kind = crate::nimas::page_kind(&b.runs.iter().map(|r| r.text.as_str()).collect::<String>());
                self.out.push_str(&format!("<pagenum id=\"{id}\" page=\"{kind}\"{marks}>{t}</pagenum>\n"));
                1
            }
            BRIDGEHEAD => {
                let t = self.inline(&b.runs);
                self.out.push_str(&format!("<bridgehead{}>{t}</bridgehead>\n", block_class(b, &[BRIDGEHEAD])));
                1
            }
            EPIGRAPH | ANNOTATION | PRODUCER_NOTE | NOTE => {
                let t = self.inline(&b.runs);
                let class = block_class(b, &[EPIGRAPH, ANNOTATION, PRODUCER_NOTE, NOTE]);
                match style {
                    EPIGRAPH => self.out.push_str(&format!("<epigraph><p{class}>{t}</p></epigraph>\n")),
                    ANNOTATION => self.out.push_str(&format!("<annotation><p{class}>{t}</p></annotation>\n")),
                    PRODUCER_NOTE => self.out.push_str(&format!("<prodnote render=\"optional\"{class}>{t}</prodnote>\n")),
                    _ => {
                        let id = self.id("note");
                        self.out.push_str(&format!("<note id=\"{id}\"><p{class}>{t}</p></note>\n"));
                    }
                }
                1
            }
            _ => {
                if b.block_kind == BlockType::Code {
                    let t = self.inline(&b.runs);
                    if !t.trim().is_empty() {
                        self.out.push_str(&format!("<p{}><code>{t}</code></p>\n", block_class(b, &["Code"])));
                    }
                    return 1;
                }
                let t = self.inline(&b.runs);
                if b.runs.iter().all(|r| r.text.trim().is_empty() && r.math.is_none()) {
                    return 1; // an empty paragraph is spacing, which a book does not have
                }
                let lang = lang_attr(b.lang.as_deref());
                let cite = style == CITATION;
                let t = if cite { format!("<cite>{t}</cite>") } else { t };
                self.out.push_str(&format!("<p{lang}{}>{t}</p>\n", block_class(b, &[CITATION])));
                1
            }
        }
    }

    fn image_file(&mut self, key: &str) -> Option<String> {
        if let Some(n) = self.image_names.get(key) {
            return Some(n.clone());
        }
        let mut bytes = self.doc.image_data.get(key)?.clone();
        let (mut ext, mime) = html::image_ext_mime(&bytes, key);
        if self.nimas {
            // NIMAS pictures are SVG, PNG or JPEG.
            if crate::nimas::is_svg(&bytes) {
                ext = "svg";
            } else if !matches!(mime, "image/png" | "image/jpeg") {
                let mut png = std::io::Cursor::new(Vec::new());
                if image::load_from_memory(&bytes).and_then(|i| i.write_to(&mut png, image::ImageFormat::Png)).is_ok() {
                    bytes = png.into_inner();
                    ext = "png";
                }
            }
        }
        let stem: String = if self.nimas {
            // Named by page and place on it, as "Creating NIMAS Files" recommends (p004-002).
            let uses = |b: &Block| b.image_path.as_deref() == Some(key) || b.table_rows.iter().flatten().flatten().flatten().any(|c| c.image_path.as_deref() == Some(key));
            let page = self.doc.pages.iter().position(|p| p.blocks.iter().any(uses)).map_or(0, |i| i + 1);
            let prefix = format!("p{page:03}-");
            format!("{prefix}{:03}", self.images_out.iter().filter(|(n, _)| n.starts_with(&prefix)).count() + 1)
        } else {
            let raw = key.rsplit('/').next().unwrap_or(key);
            let raw = raw.rsplit_once('.').map_or(raw, |(s, _)| s);
            let s: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
            if s.is_empty() { "image".to_string() } else { s }
        };
        let mut name = format!("{stem}.{ext}");
        let mut n = 1;
        while self.images_out.iter().any(|(x, _)| x.eq_ignore_ascii_case(&name)) {
            n += 1;
            name = format!("{stem}_{n}.{ext}");
        }
        self.images_out.push((name.clone(), bytes));
        self.image_names.insert(key.to_string(), name.clone());
        Some(name)
    }

    /// A picture with the caption and producer note(s) (and picture descriptions) that follow it.
    fn imggroup(&mut self, blocks: &[&Block]) -> usize {
        let b = blocks[0];
        let mut used = 1;
        let file = b.image_path.as_deref().and_then(|k| self.image_file(k));
        let src = file.map(|f| format!("images/{f}")).unwrap_or_else(|| b.image_path.clone().unwrap_or_default());
        let alt = html::image_alt_for_export(b).to_string();
        let id = self.id("img");
        let mut group = format!("<imggroup>\n<img id=\"{id}\" src=\"{}\" alt=\"{}\" />\n", html::esc_attr(&src), html::esc_attr(&alt));
        while used < blocks.len() {
            let n = blocks[used];
            if n.block_kind == BlockType::Image || n.block_kind == BlockType::List || n.block_kind == BlockType::Table || n.block_kind == BlockType::Heading {
                break;
            }
            let is_caption = n.style == CAPTION;
            let is_note = n.style == PRODUCER_NOTE;
            let is_description = !n.runs.is_empty() && n.runs.iter().all(|r| r.char_style.as_deref() == Some(crate::builtin_styles::IMAGE_DESCRIPTION) || r.text.trim().is_empty());
            if !(is_caption || is_note || is_description) {
                break;
            }
            let t = self.inline(&n.runs);
            if is_caption {
                group.push_str(&format!("<caption imgref=\"{id}\"{}>{t}</caption>\n", block_class(n, &[CAPTION])));
            } else {
                group.push_str(&format!("<prodnote render=\"optional\" imgref=\"{id}\"{}>{t}</prodnote>\n", block_class(n, &[PRODUCER_NOTE])));
            }
            used += 1;
        }
        group.push_str("</imggroup>\n");
        self.out.push_str(&group);
        used
    }

    /// Consecutive list items, nested by their levels.
    fn list(&mut self, items: &[&Block]) {
        let mut stack: Vec<(i32, bool)> = Vec::new(); // (level, ordered) of the open lists
        for (i, b) in items.iter().enumerate() {
            let level = b.level.clamp(1, 9);
            // Close lists deeper than this item, and a list of another kind at its depth.
            while let Some(&(l, ord)) = stack.last() {
                if l > level || (l == level && ord != b.is_ordered) {
                    self.out.push_str("</li>\n</list>\n");
                    stack.pop();
                } else {
                    break;
                }
            }
            match stack.last() {
                Some(&(l, _)) if l == level => self.out.push_str("</li>\n"),
                _ => {
                    // A deeper list opens inside the open item.
                    let mut attrs = format!(" type=\"{}\"", if b.is_ordered { "ol" } else { "ul" });
                    if b.is_ordered {
                        let e = match b.list_style.as_str() {
                            "lcletter" => "a",
                            "ucletter" => "A",
                            "lcroman" => "i",
                            "ucroman" => "I",
                            _ => "1",
                        };
                        attrs.push_str(&format!(" enum=\"{e}\""));
                        if b.list_start > 1 && i == 0 || b.list_start > 1 {
                            attrs.push_str(&format!(" start=\"{}\"", b.list_start));
                        }
                    }
                    self.out.push_str(&format!("<list{attrs}>\n"));
                    stack.push((level, b.is_ordered));
                }
            }
            let t = self.inline(&b.runs);
            let lang = lang_attr(b.lang.as_deref());
            self.out.push_str(&format!("<li{lang}{}>{t}", block_class(b, &[])));
            // The next item deeper than this one nests inside it; otherwise the item closes on the next turn.
            let next_deeper = items.get(i + 1).is_some_and(|n| n.level.clamp(1, 9) > level);
            if !next_deeper {
                // closed by the next iteration or at the end
            } else {
                self.out.push('\n');
            }
        }
        while stack.pop().is_some() {
            self.out.push_str("</li>\n</list>\n");
        }
    }

    fn table(&mut self, b: &Block, caption: Option<&Block>) {
        let Some(rows) = &b.table_rows else { return };
        if rows.is_empty() {
            return;
        }
        let header = (b.table_header_rows.max(0) as usize).min(rows.len());
        // The description is the table's summary (its alternative text).
        // Its look: DTBook's own `border` for no borders, a class for where it sits.
        let mut table_attrs = String::new();
        if b.table_no_borders {
            table_attrs.push_str(" border=\"0\"");
        }
        match b.table_align.as_deref() {
            Some("center") => table_attrs.push_str(" class=\"table-center\""),
            Some("right") => table_attrs.push_str(" class=\"table-right\""),
            _ => {}
        }
        let mut s = match b.table_description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            Some(d) => format!("<table summary=\"{}\"{table_attrs}>\n", html::esc_attr(d)),
            None => format!("<table{table_attrs}>\n"),
        };
        if let Some(c) = caption {
            let t = self.inline(&c.runs);
            s.push_str(&format!("<caption>{t}</caption>\n"));
        } else if let Some(t) = b.table_title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            s.push_str(&format!("<caption>{}</caption>\n", html::esc_attr(t)));
        }
        // The columns' widths (after the caption, before the rows).
        if let Some(widths) = b.table_col_widths.as_ref().filter(|w| w.iter().any(|x| *x > 0)) {
            s.push_str("<colgroup>");
            for x in widths {
                if *x > 0 {
                    s.push_str(&format!("<col width=\"{}\"/>", html::css_points(*x)));
                } else {
                    s.push_str("<col/>");
                }
            }
            s.push_str("</colgroup>\n");
        }
        let mut row_xml = |w: &mut Self, row: &Vec<Vec<Block>>, th: bool, r_index: usize| -> String {
            let mut r = String::from("<tr>");
            for (j, cell) in row.iter().enumerate() {
                let row_header = !th && j == 0 && b.table_first_column_header;
                let tag = if th || row_header { "th" } else { "td" };
                let props = b.cell_props(r_index, j);
                let mut attrs = String::new();
                if row_header {
                    attrs.push_str(" scope=\"row\"");
                }
                if props.col_span > 1 {
                    attrs.push_str(&format!(" colspan=\"{}\"", props.col_span));
                }
                if props.row_span > 1 {
                    attrs.push_str(&format!(" rowspan=\"{}\"", props.row_span));
                }
                if matches!(props.valign.as_str(), "middle" | "bottom") {
                    attrs.push_str(&format!(" valign=\"{}\"", props.valign));
                }
                if !props.shade.is_empty() {
                    let classes = format_classes(&format!("background-color:#{}", props.shade));
                    attrs.push_str(&format!(" class=\"{}\"", html::esc_attr(&classes.join(" "))));
                }
                let mut inner = String::new();
                let paragraphs: Vec<&Block> = cell.iter().filter(|c| c.block_kind != BlockType::Table).collect();
                if paragraphs.len() > 1 {
                    // Several paragraphs stay several, each with its own look.
                    for p in &paragraphs {
                        let t = w.inline(&p.runs);
                        inner.push_str(&format!("<p{}>{t}</p>", block_class(p, &[])));
                    }
                } else if let Some(p) = paragraphs.first() {
                    inner.push_str(&w.inline(&p.runs));
                }
                r.push_str(&format!("<{tag}{attrs}>{inner}</{tag}>"));
            }
            r.push_str("</tr>\n");
            r
        };
        if header > 0 {
            s.push_str("<thead>\n");
            for (i, row) in rows[..header].iter().enumerate() {
                let r = row_xml(self, row, true, i);
                s.push_str(&r);
            }
            s.push_str("</thead>\n");
        }
        s.push_str("<tbody>\n");
        let body = if header < rows.len() { &rows[header..] } else { &rows[rows.len() - 1..] };
        let body_start = if header < rows.len() { header } else { rows.len() - 1 };
        for (i, row) in body.iter().enumerate() {
            let r = row_xml(self, row, false, body_start + i);
            s.push_str(&r);
        }
        s.push_str("</tbody>\n</table>\n");
        self.out.push_str(&s);
    }

    /// `t` marked with what DTBook has no element for. A player passes over a `span`'s classes.
    fn mark(&mut self, r: &Run, t: String) -> String {
        let mut classes: Vec<String> = Vec::new();
        if r.underline && r.math.is_none() {
            classes.push("underline".into());
        }
        if r.strikethrough && r.math.is_none() {
            classes.push("strike".into());
        }
        if r.math.is_none() {
            classes.extend(format_classes(&html::run_css(r)));
        }
        if let Some(name) = r.char_style.as_deref().filter(|v| !v.is_empty()) {
            classes.push(format!("char-{}", stylesheet::encode(name)));
        }
        let comment = if self.nimas { &None } else { &r.comment_id };
        for (prefix, value) in [("sm-bm-", &r.bookmark), ("sm-cm-", comment)] {
            if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
                classes.push(format!("{prefix}{}", class_value(v)));
            }
        }
        if classes.is_empty() {
            return t;
        }
        // A bookmark's first text has an id, so that it can be linked to.
        let id = r.bookmark.as_deref().filter(|n| !n.is_empty()).map(html::bookmark_html_id).filter(|id| self.bookmarked.insert(id.clone()));
        let id = id.map(|id| format!(" id=\"{}\"", html::esc_attr(&id))).unwrap_or_default();
        format!("<span{id} class=\"{}\">{t}</span>", html::esc_attr(&classes.join(" ")))
    }

    /// The runs as DTBook inline markup.
    fn inline(&mut self, runs: &[Run]) -> String {
        let mut out = String::new();
        for r in runs {
            if let Some(mathml) = &r.math {
                // DTBook asks every equation for a text description (`alttext`): the readable form.
                let mut m = prefix_mathml(mathml);
                if !m.contains("alttext=") && !r.text.trim().is_empty() {
                    m = m.replacen("<m:math", &format!("<m:math alttext=\"{}\"", html::esc_attr(r.text.trim())), 1);
                }
                if self.nimas {
                    if !m.contains("alttext=") {
                        m = m.replacen("<m:math", "<m:math alttext=\"\"", 1);
                    }
                    if let Ok(picture) = crate::math_svg::svg(mathml) {
                        self.equations += 1;
                        let name = format!("eq-{:03}.svg", self.equations);
                        m = m.replacen("<m:math", &format!("<m:math altimg=\"images/{name}\""), 1);
                        self.images_out.push((name, picture.into_bytes()));
                    }
                }
                let m = self.mark(r, m);
                out.push_str(&m);
                continue;
            }
            if let Some(id) = &r.note_ref {
                if self.noted.contains(id) {
                    let rid = self.id("nr");
                    let t = format!("<noteref id=\"{rid}\" idref=\"#{}\">{}</noteref>", html::esc_attr(id), html::esc(&r.text));
                    let t = self.mark(r, t);
                    out.push_str(&t);
                    continue;
                }
            }
            if r.text.is_empty() {
                continue;
            }
            let mut t = String::new();
            for (i, line) in r.text.split('\n').enumerate() {
                if i > 0 {
                    t.push_str("<br />");
                }
                t.push_str(&html::esc(line));
            }
            if r.bold {
                t = format!("<strong>{t}</strong>");
            }
            if r.italic {
                t = format!("<em>{t}</em>");
            }
            if r.superscript {
                t = format!("<sup>{t}</sup>");
            }
            if r.subscript {
                t = format!("<sub>{t}</sub>");
            }
            if let Some(lang) = r.lang.as_deref().filter(|l| !l.is_empty()) {
                t = format!("<span xml:lang=\"{}\">{t}</span>", html::esc_attr(lang));
            }
            t = self.mark(r, t);
            if let Some(href) = r.link.as_deref().and_then(crate::safe_markup::safe_href) {
                t = format!("<a href=\"{}\">{t}</a>", html::esc_attr(&href));
            }
            out.push_str(&t);
        }
        out
    }

    /// The runs as text only (a page number holds nothing else).
    fn plain(&self, runs: &[Run]) -> String {
        html::esc(&runs.iter().map(|r| r.text.as_str()).collect::<String>())
    }
}

/// The internal subset a NIMAS DTBook with equations declares (NIMAC, MathML 3.0).
const MATHML_SUBSET: &str = " [\n\
<!ENTITY % MATHML.prefixed \"INCLUDE\" >\n\
<!ENTITY % MATHML.prefix \"m\">\n\
<!ENTITY % mathML3 PUBLIC \"-//W3C//DTD MathML 3.0//EN\" \"http://www.w3.org/Math/DTD/mathml3/mathml3.dtd\">\n\
%mathML3;\n\
<!ENTITY % externalFlow \"| m:math\">\n\
<!ENTITY % externalNamespaces \"xmlns:m CDATA #FIXED 'http://www.w3.org/1998/Math/MathML'\">\n]";

const NIMAS_MARK: &str = "<?scanmaster book?>\n";

/// Whether any text, note, header or footer holds an equation.
fn has_math(doc: &Document) -> bool {
    fn runs_have(runs: &[Run]) -> bool {
        runs.iter().any(|r| r.math.is_some())
    }
    fn block_has(b: &Block) -> bool {
        runs_have(&b.runs) || b.table_rows.as_ref().is_some_and(|rows| rows.iter().flatten().flatten().any(block_has))
    }
    doc.pages.iter().flat_map(|p| &p.blocks).any(block_has) || doc.notes.iter().any(|n| runs_have(&n.runs))
}

/// Whether the document has printed page numbers of its own (as an opened DAISY book does).
fn has_page_numbers(doc: &Document) -> bool {
    doc.pages.iter().flat_map(|p| &p.blocks).any(|b| b.style == PAGE_NUMBER || b.runs.iter().any(|r| r.char_style.as_deref() == Some(PAGE_NUMBER)))
}

/// ` class="..."` for a paragraph's style, look and direction ("" when there is nothing to say).
/// `implied` are the styles the element it is written as already says.
fn block_class(b: &Block, implied: &[&str]) -> String {
    let mut classes: Vec<String> = Vec::new();
    let s = b.style.as_str();
    if !(s.is_empty() || s == "Normal" || s.starts_with("Heading ") || implied.contains(&s)) {
        classes.push(format!("style-{}", stylesheet::encode(s)));
    }
    classes.extend(format_classes(&html::block_css(b)));
    let class = if classes.is_empty() { String::new() } else { format!(" class=\"{}\"", html::esc_attr(&classes.join(" "))) };
    match b.direction.as_deref() {
        Some(dir @ ("rtl" | "ltr")) => format!("{class} dir=\"{dir}\""),
        _ => class,
    }
}

fn lang_attr(lang: Option<&str>) -> String {
    match lang.filter(|l| !l.is_empty()) {
        Some(l) => format!(" xml:lang=\"{}\"", html::esc_attr(l)),
        None => String::new(),
    }
}

/// MathML with the `m:` prefix DTBook uses for it (the namespace is declared on `<dtbook>`).
fn prefix_mathml(mathml: &str) -> String {
    let no_ns = regex::Regex::new(r#"\s+xmlns(?::\w+)?="[^"]*""#).expect("valid regex");
    let cleaned = no_ns.replace_all(mathml, "");
    let tag = regex::Regex::new(r"<(/?)([A-Za-z][\w.-]*)").expect("valid regex");
    tag.replace_all(&cleaned, |c: &regex::Captures| {
        let name = &c[2];
        if name.contains(':') { format!("<{}{}", &c[1], name) } else { format!("<{}m:{}", &c[1], name) }
    })
    .into_owned()
}

/// A name that is not taken by a file in `existing` (case-insensitive).
#[allow(dead_code)]
fn unique_name(existing: &[String], name: &str) -> String {
    if !existing.iter().any(|e| e.eq_ignore_ascii_case(name)) {
        return name.to_string();
    }
    let (stem, ext) = name.rsplit_once('.').map_or((name, ""), |(s, e)| (s, e));
    let mut n = 2;
    loop {
        let candidate = if ext.is_empty() { format!("{stem}_{n}") } else { format!("{stem}_{n}.{ext}") };
        if !existing.iter().any(|e| e.eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{BlockType, Document};

    /// Files held in memory.
    struct Mem(HashMap<String, Vec<u8>>);
    impl BookFiles for Mem {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            self.0.get(&normalize(path)).cloned()
        }
    }
    fn mem(files: Vec<(&str, &[u8])>) -> Mem {
        Mem(files.into_iter().map(|(k, v)| (k.to_string(), v.to_vec())).collect())
    }
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 30])))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    const DTBOOK: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE dtbook PUBLIC "-//NISO//DTD dtbook 2005-3//EN" "http://www.daisy.org/z3986/2005/dtbook-2005-3.dtd">
<dtbook xmlns="http://www.daisy.org/z3986/2005/dtbook/" xmlns:m="http://www.w3.org/1998/Math/MathML" version="2005-3" xml:lang="en">
<head><meta name="dtb:uid" content="uid-1"/><meta name="dc:Title" content="Head Title"/></head>
<book>
<frontmatter><doctitle>The Test Book</doctitle><docauthor>Ann Author</docauthor></frontmatter>
<bodymatter>
<level1><h1>Chapter One</h1>
<pagenum id="p1" page="normal">1</pagenum>
<p>Plain, <em>italic</em>, <strong>bold</strong>, H<sub>2</sub>O, x<sup>2</sup>, a <a href="http://example.org/x">link</a> and a note<noteref id="r1" idref="#n1">1</noteref>.</p>
<p xml:lang="fr">Bonjour le monde.</p>
<list type="ul"><li>Apples<list type="ol" enum="a"><li>Gala</li><li>Fuji</li></list></li><li>Pears</li></list>
<imggroup><img id="i1" src="images/cat.png" alt="A red box"/><caption imgref="i1">Figure 1. A box.</caption><prodnote render="optional" imgref="i1">A long description of the red box.</prodnote></imggroup>
<level2><h2>Section</h2>
<table><caption>Numbers</caption><thead><tr><th>Name</th><th>Value</th></tr></thead><tbody><tr><td>One</td><td>1</td></tr><tr><td>Two</td><td>2</td></tr></tbody></table>
<blockquote><p>To be or not to be.</p></blockquote>
<sidebar><hd>Did you know</hd><p>Boxes are red.</p></sidebar>
<poem><title>Ode</title><author>Poet</author><linegroup><line>Line one</line><line>Line two</line></linegroup></poem>
<dl><dt>Term</dt><dd>Meaning of the term.</dd></dl>
<p>Equation: <m:math><m:mi>x</m:mi><m:mo>=</m:mo><m:mn>2</m:mn></m:math> done.</p>
</level2>
</level1>
<level1><h1>Chapter Two</h1><p>Second chapter.</p></level1>
</bodymatter>
<rearmatter><level1><note id="n1"><p>The note text.</p></note></level1></rearmatter>
</book></dtbook>"##;

    const OPF: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://openebook.org/namespaces/oeb-package/1.0/" unique-identifier="uid"><metadata>
<dc-metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:Title>Package Title</dc:Title><dc:Creator>Ann Author</dc:Creator><dc:Language>en-GB</dc:Language><dc:Identifier id="uid">urn:isbn:9781234567897</dc:Identifier><dc:Publisher>Pub Co</dc:Publisher></dc-metadata>
</metadata><manifest><item id="opf" href="book.opf" media-type="text/xml"/><item id="dtbook" href="book.xml" media-type="application/x-dtbook+xml"/><item id="img1" href="images/cat.png" media-type="image/png"/></manifest>
<spine><itemref idref="dtbook"/></spine></package>"#;

    fn book() -> Mem {
        mem(vec![("book.opf", OPF.as_bytes()), ("book.xml", DTBOOK.as_bytes()), ("images/cat.png", &png())])
    }

    fn all_blocks(doc: &Document) -> Vec<&Block> {
        doc.pages.iter().flat_map(|p| p.blocks.iter()).collect()
    }
    fn text(b: &Block) -> String {
        b.runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn a_nimas_or_daisy3_package_opens_with_its_structure() {
        let doc = import_package(&book(), "book.opf", "fallback").unwrap();
        assert_eq!(doc.metadata.title, "Package Title");
        assert_eq!(doc.metadata.author, "Ann Author");
        assert_eq!(doc.metadata.lang, "en-GB");
        assert_eq!(doc.metadata.isbn, "9781234567897");
        let blocks = all_blocks(&doc);
        let find = |style: &str| blocks.iter().find(|b| b.style == style).unwrap_or_else(|| panic!("no {style}"));
        assert_eq!(text(find(TITLE)), "The Test Book");
        assert_eq!(text(find(AUTHOR)), "Ann Author");
        let headings: Vec<(i32, String)> = blocks.iter().filter(|b| b.block_kind == BlockType::Heading).map(|b| (b.level, text(b))).collect();
        assert_eq!(headings, vec![(1, "Chapter One".into()), (2, "Section".into()), (1, "Chapter Two".into())]);
        assert_eq!(text(find(PAGE_NUMBER)), "1");
        // A page for each top-level section.
        assert!(doc.pages.len() >= 3, "{}", doc.pages.len());
        // Inline formatting.
        let para = blocks.iter().find(|b| text(b).starts_with("Plain, ")).unwrap();
        assert!(para.runs.iter().any(|r| r.italic && r.text == "italic"));
        assert!(para.runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(para.runs.iter().any(|r| r.subscript && r.text == "2"));
        assert!(para.runs.iter().any(|r| r.superscript && r.text == "2"));
        assert!(para.runs.iter().any(|r| r.link.as_deref() == Some("http://example.org/x")));
        // The note is a note: the marker points at it, and its text is the note's.
        let marker = para.runs.iter().find_map(|r| r.note_ref.clone()).expect("a note marker");
        assert_eq!(doc.notes.iter().find(|n| n.id == marker).map(|n| n.text()), Some("The note text.".to_string()));
        // Another language.
        assert_eq!(blocks.iter().find(|b| text(b) == "Bonjour le monde.").unwrap().lang.as_deref(), Some("fr"));
        // Nested lists.
        let items: Vec<(i32, bool, String)> = blocks.iter().filter(|b| b.block_kind == BlockType::List).map(|b| (b.level, b.is_ordered, text(b))).collect();
        assert_eq!(items, vec![(1, false, "Apples".into()), (2, true, "Gala".into()), (2, true, "Fuji".into()), (1, false, "Pears".into())]);
        assert_eq!(blocks.iter().find(|b| text(b) == "Gala").unwrap().list_style, "lcletter");
        // The picture, with its alt text, caption and producer note, and its bytes.
        let img = blocks.iter().find(|b| b.block_kind == BlockType::Image).unwrap();
        assert_eq!(img.image_alt.as_deref(), Some("A red box"));
        assert!(doc.image_data.contains_key(img.image_path.as_ref().unwrap()));
        assert!(blocks.iter().any(|b| b.style == CAPTION && text(b) == "Figure 1. A box."));
        assert_eq!(text(find(PRODUCER_NOTE)), "A long description of the red box.");
        // The table, with its header row.
        let table = blocks.iter().find(|b| b.block_kind == BlockType::Table).unwrap();
        assert_eq!(table.table_header_rows, 1);
        assert_eq!(table.table_rows.as_ref().unwrap().len(), 3);
        // Quote, sidebar, poem, definition list, equation.
        assert!(blocks.iter().any(|b| b.block_kind == BlockType::Quote && text(b) == "To be or not to be."));
        assert_eq!(text(find(SIDEBAR_HEADING)), "Did you know");
        assert_eq!(text(find(SIDEBAR)), "Boxes are red.");
        assert_eq!(text(find(POEM_TITLE)), "Ode");
        assert_eq!(blocks.iter().filter(|b| b.style == POEM_LINE).count(), 2);
        assert_eq!(text(find(DEFINITION_TERM)), "Term");
        assert_eq!(text(find(DEFINITION)), "Meaning of the term.");
        let eq = blocks.iter().flat_map(|b| b.runs.iter()).find(|r| r.math.is_some()).expect("an equation");
        assert!(eq.math.as_ref().unwrap().contains("mn"));
        // The styles are there to choose.
        for s in [TITLE, PAGE_NUMBER, SIDEBAR, PRODUCER_NOTE, POEM_LINE, DEFINITION_TERM] {
            assert!(doc.styles.contains_key(s), "{s}");
        }
    }

    /// Writes the sample book as saved to the folder in SM_OUT_DIR, for checking it with the official
    /// validators (`scripts\validate-talking-books\daisy3_dtd.py <folder>`).
    #[test]
    #[ignore]
    fn write_a_saved_book_for_the_validators() {
        let Ok(dir) = std::env::var("SM_OUT_DIR") else { return };
        let mut doc = import_package(&book(), "book.opf", "x").unwrap();
        let page = doc.pages.iter_mut().find(|p| p.blocks.iter().any(|b| b.block_kind == BlockType::Image)).unwrap();
        let i = page.blocks.iter().position(|b| b.block_kind == BlockType::Image).unwrap();
        page.blocks.insert(i + 1, Block { runs: vec![Run { text: "Described in the editor.".into(), char_style: Some(crate::builtin_styles::IMAGE_DESCRIPTION.into()), ..Default::default() }], ..Default::default() });
        for (name, bytes) in export_fileset(&doc, "book", "urn:uuid:00000000-0000-4000-8000-000000000000").unwrap() {
            let path = std::path::Path::new(&dir).join(&name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }

    /// Writes the DAISY 3 text book (SM_OUT_DIR/d3) and the DAISY 2.02 text book (SM_OUT_DIR/d202) for the validators.
    #[test]
    #[ignore]
    fn write_the_text_books_for_the_validators() {
        let Ok(dir) = std::env::var("SM_OUT_DIR") else { return };
        let doc = import_package(&book(), "book.opf", "x").unwrap();
        let id = "urn:uuid:00000000-0000-4000-8000-000000000000";
        let mut sets: Vec<(&str, Vec<(String, Vec<u8>)>)> = vec![("d3", export_daisy3_fileset(&doc, "book", id).unwrap())];
        sets.push(("d202", export_daisy202_text(&doc, id)));
        for (sub, files) in sets {
            for (name, bytes) in files {
                let path = std::path::Path::new(&dir).join(sub).join(&name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
            }
        }
    }

    /// Writes a DAISY 2.02 book made by Save as Audio's code to SM_OUT_DIR, to open in the program.
    #[test]
    #[ignore]
    fn write_a_daisy_202_book() {
        use crate::talking_book::*;
        let Ok(dir) = std::env::var("SM_OUT_DIR") else { return };
        for (name, bytes) in book_files(BookKind::Daisy202, &talking_info(), &talking_sections()) {
            let path = std::path::Path::new(&dir).join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }

    #[test]
    fn a_dtbook_alone_opens() {
        let m = mem(vec![("only.xml", DTBOOK.as_bytes())]);
        let doc = import_dtbook(&m, "only.xml", "fallback").unwrap();
        assert!(all_blocks(&doc).iter().any(|b| text(b) == "Chapter One"));
        assert!(!doc.metadata.title.is_empty());
    }

    /// What a block says, apart from its place: kind, style, level, text and picture alt.
    fn shape(doc: &Document) -> Vec<String> {
        all_blocks(doc)
            .iter()
            .filter(|b| b.block_kind != BlockType::Break)
            .map(|b| {
                let rows = b
                    .table_rows
                    .as_ref()
                    .map(|r| r.iter().map(|row| row.iter().map(|c| c.iter().map(|x| text(x)).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";"))
                    .unwrap_or_default();
                format!("{:?}/{}/{}/{}/{}/{}", b.block_kind, b.style, b.level, text(b), b.image_alt.clone().unwrap_or_default(), rows)
            })
            .collect()
    }

    #[test]
    fn saving_and_opening_again_gives_the_same_book() {
        let first = import_package(&book(), "book.opf", "x").unwrap();
        let files = export_fileset(&first, "Round Trip", "urn:uuid:1234").unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"Round Trip.opf") && names.contains(&"Round Trip.xml"), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("images/")));
        let saved = Mem(files.into_iter().collect());
        let second = import_package(&saved, "Round Trip.opf", "x").unwrap();
        assert_eq!(second.metadata.title, "Package Title");
        assert_eq!(second.metadata.author, "Ann Author");
        let (a, b) = (shape(&first), shape(&second));
        assert_eq!(a, b, "\nfirst:  {a:#?}\nsecond: {b:#?}");
        // Inline marks, notes and the equation survive too.
        let flat = |d: &Document| {
            all_blocks(d)
                .iter()
                .flat_map(|b| b.runs.iter().map(|r| (r.text.clone(), r.bold, r.italic, r.superscript, r.subscript, r.link.clone(), r.math.is_some())))
                .collect::<Vec<_>>()
        };
        assert_eq!(flat(&first), flat(&second));
        assert_eq!(first.notes.len(), second.notes.len());
        assert_eq!(first.notes[0].text(), second.notes[0].text());
        assert_eq!(first.image_data.len(), second.image_data.len());
        // Lists keep their nesting and kinds.
        let lists = |d: &Document| all_blocks(d).iter().filter(|b| b.block_kind == BlockType::List).map(|b| (b.level, b.is_ordered, b.list_style.clone())).collect::<Vec<_>>();
        assert_eq!(lists(&first), lists(&second));
    }

    #[test]
    fn a_daisy_3_text_book_has_navigation_and_opens_again() {
        let first = import_package(&book(), "book.opf", "x").unwrap();
        let files = export_daisy3_fileset(&first, "z3986", "urn:uuid:77").unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"z3986.ncx") && names.contains(&"z3986.opf") && names.contains(&"z3986.xml"), "{names:?}");
        let get = |n: &str| String::from_utf8(files.iter().find(|(f, _)| f == n).unwrap().1.clone()).unwrap();
        let opf = get("z3986.opf");
        assert!(opf.contains("application/x-dtbncx+xml") && opf.contains("textNCX"), "{opf}");
        let ncx = get("z3986.ncx");
        assert!(ncx.contains("<navPoint") && ncx.contains("Chapter One") && ncx.contains("z3986.xml#h1"), "{ncx}");
        // Every navigation point leads to an id that is in the text.
        let xml = get("z3986.xml");
        for target in attr_values(&ncx, &regex::Regex::new(r#"<content src="[^#"]*#([^"]+)""#).unwrap()) {
            assert!(xml.contains(&format!("id=\"{target}\"")), "{target} is not in the text");
        }
        let second = import_package(&Mem(files.into_iter().collect()), "z3986.opf", "x").unwrap();
        assert_eq!(shape(&first), shape(&second));
    }

    #[test]
    fn a_daisy_202_text_book_keeps_the_text_the_pictures_and_the_styles() {
        let first = import_package(&book(), "book.opf", "x").unwrap();
        let files = export_daisy202_text(&first, "urn:uuid:202");
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"ncc.html") && names.contains(&"content.html") && names.iter().any(|n| n.starts_with("images/")), "{names:?}");
        let get = |n: &str| String::from_utf8(files.iter().find(|(f, _)| f == n).unwrap().1.clone()).unwrap();
        let ncc = get("ncc.html");
        assert!(ncc.contains("textNcc") && ncc.contains("class=\"title\"") && ncc.contains("Chapter One"), "{ncc}");
        // Every link of the navigation leads to a SMIL file whose part points at an id in the content.
        let content = get("content.html");
        let links = attr_values(&ncc, &regex::Regex::new(r#"href="(s\d+\.smil)#[^"]+""#).unwrap());
        assert!(links.len() >= 4, "{links:?}");
        for smil_file in links {
            for target in attr_values(&get(&smil_file), &regex::Regex::new(r#"src="content.html#([^"]+)""#).unwrap()) {
                assert!(content.contains(&format!("id=\"{target}\"")), "{target} is not in the content");
            }
        }
        let second = import_daisy202(&Mem(files.into_iter().collect()), "ncc.html", "x").unwrap();
        assert_eq!(second.metadata.title, "Package Title");
        let kinds = |d: &Document| all_blocks(d).iter().filter(|b| matches!(b.block_kind, BlockType::Heading | BlockType::Image | BlockType::Table | BlockType::List)).map(|b| (b.block_kind, b.level, text(b))).collect::<Vec<_>>();
        let (a, b) = (kinds(&first), kinds(&second));
        assert_eq!(a, b, "\nfirst:  {a:#?}\nsecond: {b:#?}");
        let alts = |d: &Document| all_blocks(d).iter().filter(|b| b.block_kind == BlockType::Image).map(|b| b.image_alt.clone()).collect::<Vec<_>>();
        assert_eq!(alts(&first), alts(&second));
        assert_eq!(first.image_data.len(), second.image_data.len());
        assert!(all_blocks(&second).iter().any(|b| b.style == SIDEBAR || b.style == PRODUCER_NOTE) == all_blocks(&first).iter().any(|b| b.style == SIDEBAR || b.style == PRODUCER_NOTE));
    }

    #[test]
    fn a_picture_description_added_in_the_editor_is_saved_as_a_description() {
        let mut doc = import_package(&book(), "book.opf", "x").unwrap();
        // Describe Image gives the picture a new alt text and a long description after it, in the Image Description style.
        let page = doc.pages.iter_mut().find(|p| p.blocks.iter().any(|b| b.block_kind == BlockType::Image)).unwrap();
        let i = page.blocks.iter().position(|b| b.block_kind == BlockType::Image).unwrap();
        page.blocks[i].image_alt = Some("A red rectangle on white".into());
        page.blocks.insert(
            i + 1,
            Block { runs: vec![Run { text: "The rectangle is bright red.".into(), char_style: Some(crate::builtin_styles::IMAGE_DESCRIPTION.into()), ..Default::default() }], ..Default::default() },
        );
        let files = export_fileset(&doc, "d", "uid").unwrap();
        let xml = String::from_utf8(files.iter().find(|(n, _)| n == "d.xml").unwrap().1.clone()).unwrap();
        assert!(xml.contains("alt=\"A red rectangle on white\""), "{xml}");
        assert!(xml.contains("The rectangle is bright red."));
        // (inside a span that only carries the character style's name)
        assert!(xml.contains("<span class=\"char-Image_20_Description\">The rectangle is bright red.</span></prodnote>") && xml.contains("<prodnote render=\"optional\" imgref=\"img"), "{xml}");
        let back = import_package(&Mem(files.into_iter().collect()), "d.opf", "x").unwrap();
        let img = all_blocks(&back).into_iter().find(|b| b.block_kind == BlockType::Image).unwrap();
        assert_eq!(img.image_alt.as_deref(), Some("A red rectangle on white"));
        assert!(all_blocks(&back).iter().any(|b| b.style == PRODUCER_NOTE && text(b) == "The rectangle is bright red."));
    }

    #[test]
    fn an_undescribed_picture_stays_undescribed() {
        let mut doc = import_package(&book(), "book.opf", "x").unwrap();
        for p in &mut doc.pages {
            for b in &mut p.blocks {
                if b.block_kind == BlockType::Image {
                    b.image_alt = None;
                }
            }
        }
        let files = export_fileset(&doc, "u", "uid").unwrap();
        let back = import_package(&Mem(files.into_iter().collect()), "u.opf", "x").unwrap();
        assert!(all_blocks(&back).into_iter().find(|b| b.block_kind == BlockType::Image).unwrap().image_alt.is_none());
    }

    fn talking_info() -> crate::talking_book::BookInfo {
        crate::talking_book::BookInfo {
            title: "Talking".into(),
            author: "Narr".into(),
            lang: "en".into(),
            identifier: "uid-9".into(),
            date: "2026-01-01".into(),
            modified: "2026-01-01T00:00:00Z".into(),
            narrator: "V".into(),
            generator: "t".into(),
        }
    }

    fn talking_sections() -> Vec<crate::talking_book::Section> {
        use crate::talking_book::*;
        let item = |kind, text: &str, b: f64| Item { kind, text: text.to_string(), begin: b, end: b + 1.0 };
        vec![
            Section { title: "One".into(), level: 1, audio: "a1.mp3".into(), duration: 2.0, items: vec![item(ItemKind::Heading(1), "One", 0.0), item(ItemKind::Paragraph, "First paragraph.", 1.0)] },
            Section { title: "Sub".into(), level: 2, audio: "a2.mp3".into(), duration: 2.0, items: vec![item(ItemKind::Heading(2), "Sub", 0.0), item(ItemKind::Paragraph, "Second paragraph.", 1.0)] },
        ]
    }

    #[test]
    fn a_daisy_3_audio_book_made_here_opens_for_its_text() {
        use crate::talking_book::*;
        let files = Mem(book_files(BookKind::Daisy3, &talking_info(), &talking_sections()).into_iter().collect());
        let doc = import_package(&files, "book.opf", "x").unwrap();
        let texts: Vec<String> = all_blocks(&doc).iter().map(|b| text(b)).collect();
        assert!(texts.contains(&"First paragraph.".to_string()) && texts.contains(&"Second paragraph.".to_string()), "{texts:?}");
        assert_eq!(doc.metadata.title, "Talking");
    }

    #[test]
    fn a_daisy_202_book_made_here_opens_for_its_text() {
        use crate::talking_book::*;
        let files = Mem(book_files(BookKind::Daisy202, &talking_info(), &talking_sections()).into_iter().collect());
        let doc = import_daisy202(&files, "ncc.html", "x").unwrap();
        let texts: Vec<String> = all_blocks(&doc).iter().map(|b| text(b)).collect();
        assert!(texts.contains(&"First paragraph.".to_string()) && texts.contains(&"Second paragraph.".to_string()), "{texts:?}");
        let headings: Vec<i32> = all_blocks(&doc).iter().filter(|b| b.block_kind == BlockType::Heading).map(|b| b.level).collect();
        assert_eq!(headings, vec![1, 2]);
        assert_eq!(doc.metadata.title, "Talking");
        assert_eq!(doc.metadata.author, "Narr");
    }

    #[test]
    fn a_text_only_daisy_202_book_with_pictures_and_page_numbers_opens() {
        let ncc = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title><meta name="dc:title" content="Text Book"/><meta name="dc:language" content="de"/></head><body>
<h1 class="title" id="a"><a href="ch1.html#c1">Kapitel 1</a></h1></body></html>"#;
        let ch1 = br#"<html><body><h1 id="c1">Kapitel 1</h1><p>Erster Absatz.</p><span class="page-normal" id="p2">2</span><p>Zweiter <b>Absatz</b>.</p><img src="pics/a.png" alt="Ein Bild"/><ul><li>Eins</li><li>Zwei</li></ul></body></html>"#;
        let m = mem(vec![("ncc.html", ncc), ("ch1.html", ch1), ("pics/a.png", &png())]);
        let doc = import_daisy202(&m, "ncc.html", "x").unwrap();
        assert_eq!(doc.metadata.title, "Text Book");
        assert_eq!(doc.metadata.lang, "de");
        let blocks = all_blocks(&doc);
        assert!(blocks.iter().any(|b| b.block_kind == BlockType::Heading && text(b) == "Kapitel 1"));
        let img = blocks.iter().find(|b| b.block_kind == BlockType::Image).unwrap();
        assert_eq!(img.image_alt.as_deref(), Some("Ein Bild"));
        assert!(doc.image_data.contains_key(img.image_path.as_ref().unwrap()));
        assert!(blocks.iter().flat_map(|b| b.runs.iter()).any(|r| r.char_style.as_deref() == Some("Page Number") && r.text == "2"));
        assert_eq!(blocks.iter().filter(|b| b.block_kind == BlockType::List).count(), 2);
    }

    #[test]
    fn a_zip_book_is_found_and_opened() {
        let mut bytes = Vec::new();
        {
            use std::io::Write;
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let opts = zip::write::SimpleFileOptions::default();
            for (name, data) in [("Book/book.opf", OPF.as_bytes().to_vec()), ("Book/book.xml", DTBOOK.as_bytes().to_vec()), ("Book/images/cat.png", png())] {
                z.start_file(name, opts).unwrap();
                z.write_all(&data).unwrap();
            }
            z.finish().unwrap();
        }
        let files = ZipFiles::new(bytes).unwrap();
        let entry = find_entry(&files).expect("a book entry");
        assert_eq!(entry, "Book/book.opf");
        let doc = import_package(&files, &entry, "x").unwrap();
        assert!(doc.image_data.len() == 1 && all_blocks(&doc).iter().any(|b| text(b) == "Chapter Two"));
    }

    #[test]
    fn paths_are_resolved_and_files_outside_the_book_are_refused() {
        assert_eq!(normalize("a/./b/../c.png#frag"), "a/c.png");
        assert_eq!(normalize("My%20Images\\p.png"), "My Images/p.png");
        assert_eq!(resolve("Book/text", "../images/x.png"), "Book/images/x.png");
        assert!(is_ncc("Some/NCC.HTML") && !is_ncc("index.html"));
        assert!(is_package("x/Book.OPF"));
        let dir = std::env::temp_dir().join(format!("sm_daisy_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let f = FolderFiles { root: dir.clone() };
        assert!(f.read("a.txt").is_some() && f.read("../a.txt").is_none() && f.read("missing").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_package_without_a_dtbook_says_so() {
        let opf = br#"<package><metadata><dc-metadata><dc:Title>Audio only</dc:Title></dc-metadata></metadata><manifest><item id="s" href="a.smil" media-type="application/smil"/></manifest><spine><itemref idref="s"/></spine></package>"#;
        let err = import_package(&mem(vec![("a.opf", opf)]), "a.opf", "x").unwrap_err();
        assert!(err.contains("DTBook"), "{err}");
    }
}
