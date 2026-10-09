//! Talking books: the text files of a DAISY 2.02, DAISY 3 (ANSI/NISO
//! Z39.86-2005) or EPUB 3 (with media overlays) book whose audio is read
//! aloud in sync with its text. The caller renders the audio - one file per
//! section, each paragraph's place in it known - and adds the audio files;
//! this module writes everything else: the navigation (NCC, NCX or EPUB
//! navigation document), the full text (XHTML or DTBook) with an id on every
//! paragraph, and the SMIL files that tie each paragraph to its clip.
//!
//! A section starts at each heading (any level), and has one audio file.

use crate::html::{esc, esc_attr};

/// What a piece of text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// A heading, level 1-6.
    Heading(u8),
    Paragraph,
    ListItem,
    Quote,
    /// A picture: its text is its description.
    Image,
}

/// A paragraph (heading, list item...) and where it is in its section's
/// audio, in seconds.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    pub text: String,
    pub begin: f64,
    pub end: f64,
}

/// A part of the book from one heading to the next, with one audio file.
#[derive(Clone, Debug)]
pub struct Section {
    /// The heading's text (or the book's title for text before any heading).
    pub title: String,
    /// The heading's level, 1-6 (1 for text before any heading).
    pub level: u8,
    /// The audio file's name, as `audio_file_name` gave it.
    pub audio: String,
    pub duration: f64,
    pub items: Vec<Item>,
}

/// Facts about the book.
#[derive(Clone, Debug, Default)]
pub struct BookInfo {
    pub title: String,
    pub author: String,
    /// BCP-47, e.g. "en".
    pub lang: String,
    /// A unique identifier (a UUID, say).
    pub identifier: String,
    /// "YYYY-MM-DD".
    pub date: String,
    /// "YYYY-MM-DDThh:mm:ssZ".
    pub modified: String,
    /// The voice that reads it.
    pub narrator: String,
    pub generator: String,
}

/// Which kind of talking book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookKind {
    Daisy202,
    Daisy3,
    Epub3,
}

impl BookKind {
    pub fn name(self) -> &'static str {
        match self {
            BookKind::Daisy202 => "DAISY 2.02",
            BookKind::Daisy3 => "DAISY 3 (ANSI/NISO Z39.86-2005)",
            BookKind::Epub3 => "EPUB 3 with media overlays",
        }
    }
}

/// The name (path inside the book) of section `index`'s audio file, with
/// `ext` ("mp3", "m4a", "wav").
pub fn audio_file_name(kind: BookKind, index: usize, ext: &str) -> String {
    match kind {
        BookKind::Epub3 => format!("OEBPS/audio/section_{:04}.{ext}", index + 1),
        _ => format!("s{:04}.{ext}", index + 1),
    }
}

/// The media type of an audio file, by its extension.
pub fn audio_media_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" | "aac" => "audio/mp4",
        "ogg" => "audio/ogg",
        _ => "audio/x-wav",
    }
}

/// `seconds` as h:mm:ss.fff.
pub fn clock(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// `seconds` as hh:mm:ss (whole seconds, rounded).
fn clock_whole(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn total_duration(sections: &[Section]) -> f64 {
    sections.iter().map(|s| s.duration).sum()
}

/// Heading levels that never skip one going down (an outline can't go from
/// 1 to 3), which DAISY navigation needs.
fn tidy_levels(sections: &[Section]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sections.len());
    let mut prev = 0u8;
    for s in sections {
        let level = s.level.clamp(1, 6).min(prev + 1);
        out.push(level);
        prev = level;
    }
    out
}

fn text_id(s: usize, i: usize) -> String {
    format!("t{}_{}", s + 1, i + 1)
}

fn par_id(s: usize, i: usize) -> String {
    format!("p{}_{}", s + 1, i + 1)
}

/// The text files of a `kind` book: (path inside the book, contents). The
/// audio files named in each section's `audio` are the caller's to add.
pub fn book_files(kind: BookKind, info: &BookInfo, sections: &[Section]) -> Vec<(String, Vec<u8>)> {
    match kind {
        BookKind::Daisy202 => daisy202(info, sections),
        BookKind::Daisy3 => daisy3(info, sections),
        BookKind::Epub3 => epub3(info, sections),
    }
}

// ---------------------------------------------------------------------------
// DAISY 2.02
// ---------------------------------------------------------------------------

fn daisy202(info: &BookInfo, sections: &[Section]) -> Vec<(String, Vec<u8>)> {
    let levels = tidy_levels(sections);
    let total = total_duration(sections);
    let lang = esc_attr(&info.lang);
    let smil_name = |s: usize| format!("s{:04}.smil", s + 1);
    let mut files = Vec::new();

    // The navigation control centre: one heading per section.
    let mut ncc = String::new();
    ncc.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n");
    ncc.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head>\n<meta http-equiv=\"Content-type\" content=\"text/html; charset=utf-8\" />\n<title>{}</title>\n", esc(&info.title)));
    let audio_files: std::collections::BTreeSet<&str> = sections.iter().map(|s| s.audio.as_str()).collect();
    let file_count = 2 + 1 + sections.len() + audio_files.len(); // ncc, content, master + smil + audio
    let meta = [
        ("dc:title", info.title.clone()),
        ("dc:creator", info.author.clone()),
        ("dc:date", info.date.clone()),
        ("dc:format", "Daisy 2.02".into()),
        ("dc:identifier", info.identifier.clone()),
        ("dc:language", info.lang.clone()),
        ("dc:publisher", info.author.clone()),
        ("ncc:charset", "utf-8".into()),
        ("ncc:depth", levels.iter().copied().max().unwrap_or(1).to_string()),
        ("ncc:files", file_count.to_string()),
        ("ncc:footnotes", "0".into()),
        ("ncc:generator", info.generator.clone()),
        ("ncc:kByteSize", "0".into()),
        ("ncc:maxPageNormal", "0".into()),
        ("ncc:multimediaType", "audioFullText".into()),
        ("ncc:narrator", info.narrator.clone()),
        ("ncc:pageFront", "0".into()),
        ("ncc:pageNormal", "0".into()),
        ("ncc:pageSpecial", "0".into()),
        ("ncc:prodNotes", "0".into()),
        ("ncc:setInfo", "1 of 1".into()),
        ("ncc:sidebars", "0".into()),
        ("ncc:tocItems", sections.len().to_string()),
        ("ncc:totalTime", clock_whole(total)),
    ];
    for (name, content) in meta {
        ncc.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_attr(&content)));
    }
    ncc.push_str("</head>\n<body>\n");
    for (s, section) in sections.iter().enumerate() {
        let level = if s == 0 { 1 } else { levels[s] };
        let class = if s == 0 { " class=\"title\"" } else { "" };
        let title = if s == 0 && section.items.first().is_none_or(|i| !matches!(i.kind, ItemKind::Heading(_))) {
            &info.title
        } else {
            &section.title
        };
        ncc.push_str(&format!(
            "<h{level}{class} id=\"n{}\"><a href=\"{}#{}\">{}</a></h{level}>\n",
            s + 1,
            smil_name(s),
            par_id(s, 0),
            esc(title)
        ));
    }
    ncc.push_str("</body>\n</html>\n");
    files.push(("ncc.html".to_string(), ncc.into_bytes()));

    // The full text, each paragraph pointing at its place in the SMIL.
    let mut content = String::new();
    content.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">\n");
    content.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head>\n<meta http-equiv=\"Content-type\" content=\"text/html; charset=utf-8\" />\n<title>{}</title>\n</head>\n<body>\n", esc(&info.title)));
    for (s, section) in sections.iter().enumerate() {
        for (i, item) in section.items.iter().enumerate() {
            let tag = html_tag(item.kind, Some(levels[s]));
            content.push_str(&format!(
                "<{tag} id=\"{}\"><a href=\"{}#{}\">{}</a></{tag}>\n",
                text_id(s, i),
                smil_name(s),
                par_id(s, i),
                esc(&item.text)
            ));
        }
    }
    content.push_str("</body>\n</html>\n");
    files.push(("content.html".to_string(), content.into_bytes()));

    // One SMIL per section.
    let mut elapsed = 0.0;
    for (s, section) in sections.iter().enumerate() {
        let mut smil = String::new();
        smil.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE smil PUBLIC \"-//W3C//DTD SMIL 1.0//EN\" \"http://www.w3.org/TR/REC-smil/SMIL10.dtd\">\n<smil>\n<head>\n");
        for (name, value) in [
            ("dc:format", "Daisy 2.02".to_string()),
            ("dc:title", section.title.clone()),
            ("dc:identifier", info.identifier.clone()),
            ("ncc:generator", info.generator.clone()),
            ("ncc:totalElapsedTime", clock_whole(elapsed)),
            ("ncc:timeInThisSmil", clock_whole(section.duration)),
        ] {
            smil.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_attr(&value)));
        }
        smil.push_str("<layout>\n<region id=\"txtView\" />\n</layout>\n</head>\n<body>\n");
        smil.push_str(&format!("<seq dur=\"{:.3}s\">\n", section.duration));
        for (i, item) in section.items.iter().enumerate() {
            smil.push_str(&format!(
                "<par endsync=\"last\" id=\"{}\">\n<text src=\"content.html#{}\" id=\"x{}_{}\" />\n<audio src=\"{}\" clip-begin=\"npt={:.3}s\" clip-end=\"npt={:.3}s\" id=\"a{}_{}\" />\n</par>\n",
                par_id(s, i),
                text_id(s, i),
                s + 1,
                i + 1,
                esc_attr(&section.audio),
                item.begin,
                item.end,
                s + 1,
                i + 1
            ));
        }
        smil.push_str("</seq>\n</body>\n</smil>\n");
        files.push((smil_name(s), smil.into_bytes()));
        elapsed += section.duration;
    }

    // The master SMIL, listing them in order.
    let mut master = String::new();
    master.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE smil PUBLIC \"-//W3C//DTD SMIL 1.0//EN\" \"http://www.w3.org/TR/REC-smil/SMIL10.dtd\">\n<smil>\n<head>\n");
    for (name, value) in [
        ("dc:format", "Daisy 2.02".to_string()),
        ("dc:title", info.title.clone()),
        ("dc:identifier", info.identifier.clone()),
        ("ncc:generator", info.generator.clone()),
        ("ncc:timeInThisSmil", clock_whole(total)),
    ] {
        master.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_attr(&value)));
    }
    master.push_str("<layout>\n<region id=\"txtView\" />\n</layout>\n</head>\n<body>\n");
    for (s, section) in sections.iter().enumerate() {
        master.push_str(&format!("<ref src=\"{}\" title=\"{}\" id=\"ms{}\" />\n", smil_name(s), esc_attr(&section.title), s + 1));
    }
    master.push_str("</body>\n</smil>\n");
    files.push(("master.smil".to_string(), master.into_bytes()));
    files
}

fn html_tag(kind: ItemKind, level: Option<u8>) -> String {
    match kind {
        ItemKind::Heading(l) => format!("h{}", level.unwrap_or(l).clamp(1, 6)),
        _ => "p".to_string(),
    }
}

// ---------------------------------------------------------------------------
// DAISY 3 (ANSI/NISO Z39.86-2005)
// ---------------------------------------------------------------------------

fn daisy3(info: &BookInfo, sections: &[Section]) -> Vec<(String, Vec<u8>)> {
    let levels = tidy_levels(sections);
    let total = total_duration(sections);
    let lang = esc_attr(&info.lang);
    let uid = esc_attr(&info.identifier);
    let smil_name = |s: usize| format!("s{:04}.smil", s + 1);
    let mut files = Vec::new();

    // The package file.
    let mut opf = String::new();
    opf.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE package PUBLIC \"+//ISBN 0-9673008-1-9//DTD OEB 1.2 Package//EN\" \"http://openebook.org/dtds/oeb-1.2/oebpkg12.dtd\">\n");
    opf.push_str("<package xmlns=\"http://openebook.org/namespaces/oeb-package/1.0/\" unique-identifier=\"uid\">\n<metadata>\n");
    opf.push_str("<dc-metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:oebpackage=\"http://openebook.org/namespaces/oeb-package/1.0/\">\n");
    opf.push_str(&format!("<dc:Title>{}</dc:Title>\n", esc(&info.title)));
    if !info.author.trim().is_empty() {
        opf.push_str(&format!("<dc:Creator>{}</dc:Creator>\n", esc(&info.author)));
    }
    opf.push_str(&format!("<dc:Publisher>{}</dc:Publisher>\n", esc(if info.author.trim().is_empty() { &info.generator } else { &info.author })));
    opf.push_str(&format!("<dc:Date>{}</dc:Date>\n<dc:Format>ANSI/NISO Z39.86-2005</dc:Format>\n", esc(&info.date)));
    opf.push_str(&format!("<dc:Identifier id=\"uid\">{}</dc:Identifier>\n<dc:Language>{}</dc:Language>\n</dc-metadata>\n", esc(&info.identifier), esc(&info.lang)));
    opf.push_str("<x-metadata>\n<meta name=\"dtb:multimediaType\" content=\"audioFullText\" />\n<meta name=\"dtb:multimediaContent\" content=\"audio,text\" />\n");
    opf.push_str(&format!("<meta name=\"dtb:totalTime\" content=\"{}\" />\n", clock(total)));
    opf.push_str(&format!("<meta name=\"dtb:narrator\" content=\"{}\" />\n<meta name=\"dtb:producer\" content=\"{}\" />\n</x-metadata>\n</metadata>\n<manifest>\n", esc_attr(&info.narrator), esc_attr(&info.generator)));
    opf.push_str("<item id=\"opf\" href=\"book.opf\" media-type=\"text/xml\" />\n<item id=\"ncx\" href=\"navigation.ncx\" media-type=\"application/x-dtbncx+xml\" />\n");
    opf.push_str("<item id=\"dtbook\" href=\"book.xml\" media-type=\"application/x-dtbook+xml\" />\n<item id=\"resource\" href=\"resources.res\" media-type=\"application/x-dtbresource+xml\" />\n");
    let mut audio_seen = std::collections::BTreeSet::new();
    for (s, section) in sections.iter().enumerate() {
        opf.push_str(&format!("<item id=\"smil{}\" href=\"{}\" media-type=\"application/smil\" />\n", s + 1, smil_name(s)));
        if audio_seen.insert(section.audio.clone()) {
            opf.push_str(&format!("<item id=\"audio{}\" href=\"{}\" media-type=\"{}\" />\n", s + 1, esc_attr(&section.audio), audio_media_type(&section.audio)));
        }
    }
    opf.push_str("</manifest>\n<spine>\n");
    for s in 0..sections.len() {
        opf.push_str(&format!("<itemref idref=\"smil{}\" />\n", s + 1));
    }
    opf.push_str("</spine>\n</package>\n");
    files.push(("book.opf".to_string(), opf.into_bytes()));

    // The navigation (NCX): headings nested by level.
    let mut ncx = String::new();
    ncx.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE ncx PUBLIC \"-//NISO//DTD ncx 2005-1//EN\" \"http://www.daisy.org/z3986/2005/ncx-2005-1.dtd\">\n");
    ncx.push_str(&format!("<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\" xml:lang=\"{lang}\">\n<head>\n"));
    ncx.push_str("<smilCustomTest id=\"pagenum\" defaultState=\"false\" override=\"visible\" bookStruct=\"PAGE_NUMBER\" />\n");
    for (name, value) in [
        ("dtb:uid", info.identifier.clone()),
        ("dtb:depth", levels.iter().copied().max().unwrap_or(1).to_string()),
        ("dtb:generator", info.generator.clone()),
        ("dtb:totalPageCount", "0".into()),
        ("dtb:maxPageNumber", "0".into()),
    ] {
        ncx.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_attr(&value)));
    }
    ncx.push_str(&format!("</head>\n<docTitle><text>{}</text></docTitle>\n", esc(&info.title)));
    if !info.author.trim().is_empty() {
        ncx.push_str(&format!("<docAuthor><text>{}</text></docAuthor>\n", esc(&info.author)));
    }
    ncx.push_str("<navMap>\n");
    let mut open: Vec<u8> = Vec::new();
    for (s, section) in sections.iter().enumerate() {
        let level = levels[s];
        while open.last().is_some_and(|&l| l >= level) {
            ncx.push_str("</navPoint>\n");
            open.pop();
        }
        let first = section.items.first();
        ncx.push_str(&format!(
            "<navPoint id=\"nav{}\" class=\"h{level}\" playOrder=\"{}\">\n<navLabel><text>{}</text><audio src=\"{}\" clipBegin=\"{}\" clipEnd=\"{}\" /></navLabel>\n<content src=\"{}#{}\" />\n",
            s + 1,
            s + 1,
            esc(&section.title),
            esc_attr(&section.audio),
            clock(first.map_or(0.0, |i| i.begin)),
            clock(first.map_or(0.0, |i| i.end)),
            smil_name(s),
            par_id(s, 0)
        ));
        open.push(level);
    }
    for _ in open {
        ncx.push_str("</navPoint>\n");
    }
    ncx.push_str("</navMap>\n</ncx>\n");
    files.push(("navigation.ncx".to_string(), ncx.into_bytes()));

    // The text (DTBook), in levels.
    let mut dtb = String::new();
    dtb.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE dtbook PUBLIC \"-//NISO//DTD dtbook 2005-3//EN\" \"http://www.daisy.org/z3986/2005/dtbook-2005-3.dtd\">\n");
    dtb.push_str(&format!("<dtbook xmlns=\"http://www.daisy.org/z3986/2005/dtbook/\" version=\"2005-3\" xml:lang=\"{lang}\">\n<head>\n"));
    dtb.push_str(&format!("<meta name=\"dtb:uid\" content=\"{uid}\" />\n<meta name=\"dc:Title\" content=\"{}\" />\n", esc_attr(&info.title)));
    if !info.author.trim().is_empty() {
        dtb.push_str(&format!("<meta name=\"dc:Creator\" content=\"{}\" />\n", esc_attr(&info.author)));
    }
    dtb.push_str(&format!("<meta name=\"dc:Date\" content=\"{}\" />\n<meta name=\"dc:Identifier\" content=\"{uid}\" />\n<meta name=\"dc:Language\" content=\"{lang}\" />\n</head>\n<book>\n", esc_attr(&info.date)));
    dtb.push_str(&format!("<frontmatter>\n<doctitle>{}</doctitle>\n", esc(&info.title)));
    if !info.author.trim().is_empty() {
        dtb.push_str(&format!("<docauthor>{}</docauthor>\n", esc(&info.author)));
    }
    dtb.push_str("</frontmatter>\n<bodymatter>\n");
    let mut depth = 0u8;
    for (s, section) in sections.iter().enumerate() {
        let level = levels[s];
        while depth >= level {
            dtb.push_str(&format!("</level{depth}>\n"));
            depth -= 1;
        }
        while depth < level {
            depth += 1;
            dtb.push_str(&format!("<level{depth}>\n"));
        }
        for (i, item) in section.items.iter().enumerate() {
            let tag = match item.kind {
                ItemKind::Heading(_) => format!("h{level}"),
                _ => "p".to_string(),
            };
            dtb.push_str(&format!(
                "<{tag} id=\"{}\" smilref=\"{}#{}\">{}</{tag}>\n",
                text_id(s, i),
                smil_name(s),
                par_id(s, i),
                esc(&item.text)
            ));
        }
    }
    while depth > 0 {
        dtb.push_str(&format!("</level{depth}>\n"));
        depth -= 1;
    }
    dtb.push_str("</bodymatter>\n</book>\n</dtbook>\n");
    files.push(("book.xml".to_string(), dtb.into_bytes()));

    // SMIL files.
    let mut elapsed = 0.0;
    for (s, section) in sections.iter().enumerate() {
        let mut smil = String::new();
        smil.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE smil PUBLIC \"-//NISO//DTD dtbsmil 2005-2//EN\" \"http://www.daisy.org/z3986/2005/dtbsmil-2005-2.dtd\">\n");
        smil.push_str("<smil xmlns=\"http://www.w3.org/2001/SMIL20/\">\n<head>\n");
        smil.push_str(&format!("<meta name=\"dtb:uid\" content=\"{uid}\" />\n<meta name=\"dtb:totalElapsedTime\" content=\"{}\" />\n<meta name=\"dtb:generator\" content=\"{}\" />\n", clock(elapsed), esc_attr(&info.generator)));
        smil.push_str("<customAttributes>\n<customTest id=\"pagenum\" defaultState=\"false\" override=\"visible\" />\n</customAttributes>\n</head>\n<body>\n<seq id=\"mseq\" fill=\"remove\">\n");
        for (i, item) in section.items.iter().enumerate() {
            smil.push_str(&format!(
                "<par id=\"{}\">\n<text src=\"book.xml#{}\" />\n<audio src=\"{}\" clipBegin=\"{}\" clipEnd=\"{}\" />\n</par>\n",
                par_id(s, i),
                text_id(s, i),
                esc_attr(&section.audio),
                clock(item.begin),
                clock(item.end)
            ));
        }
        smil.push_str("</seq>\n</body>\n</smil>\n");
        files.push((smil_name(s), smil.into_bytes()));
        elapsed += section.duration;
    }

    let res = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE resources PUBLIC \"-//NISO//DTD resource 2005-1//EN\" \"http://www.daisy.org/z3986/2005/resource-2005-1.dtd\">\n<resources xmlns=\"http://www.daisy.org/z3986/2005/resource/\" version=\"2005-1\">\n<scope nsuri=\"http://www.daisy.org/z3986/2005/ncx/\">\n<nodeSet id=\"ns001\" select=\"//smilCustomTest[@bookStruct='PAGE_NUMBER']\">\n<resource xml:lang=\"{lang}\"><text>page</text></resource>\n</nodeSet>\n</scope>\n</resources>\n"
    );
    files.push(("resources.res".to_string(), res.into_bytes()));
    files
}

// ---------------------------------------------------------------------------
// EPUB 3 with media overlays
// ---------------------------------------------------------------------------

fn epub3(info: &BookInfo, sections: &[Section]) -> Vec<(String, Vec<u8>)> {
    let levels = tidy_levels(sections);
    let total = total_duration(sections);
    let lang = esc_attr(&info.lang);
    let chapter = |s: usize| format!("section_{:04}.xhtml", s + 1);
    let overlay = |s: usize| format!("section_{:04}.smil", s + 1);
    // Audio paths relative to OEBPS/.
    let audio_rel = |a: &str| a.strip_prefix("OEBPS/").unwrap_or(a).to_string();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    files.push(("mimetype".to_string(), b"application/epub+zip".to_vec()));
    files.push((
        "META-INF/container.xml".to_string(),
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n<rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles>\n</container>\n".to_vec(),
    ));

    // Package.
    let mut opf = String::new();
    opf.push_str(&format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{lang}\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n"));
    opf.push_str(&format!("<dc:identifier id=\"uid\">{}</dc:identifier>\n<dc:title>{}</dc:title>\n<dc:language>{}</dc:language>\n", esc(&info.identifier), esc(&info.title), esc(&info.lang)));
    if !info.author.trim().is_empty() {
        opf.push_str(&format!("<dc:creator>{}</dc:creator>\n", esc(&info.author)));
    }
    opf.push_str(&format!("<meta property=\"dcterms:modified\">{}</meta>\n<meta property=\"media:duration\">{}</meta>\n", esc(&info.modified), clock(total)));
    for (s, section) in sections.iter().enumerate() {
        opf.push_str(&format!("<meta property=\"media:duration\" refines=\"#mo{}\">{}</meta>\n", s + 1, clock(section.duration)));
    }
    opf.push_str(&format!("<meta property=\"media:narrator\">{}</meta>\n<meta property=\"media:active-class\">-epub-media-overlay-active</meta>\n</metadata>\n<manifest>\n", esc(&info.narrator)));
    opf.push_str("<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n");
    let mut audio_seen = std::collections::BTreeSet::new();
    for (s, section) in sections.iter().enumerate() {
        opf.push_str(&format!("<item id=\"c{}\" href=\"{}\" media-type=\"application/xhtml+xml\" media-overlay=\"mo{}\"/>\n", s + 1, chapter(s), s + 1));
        opf.push_str(&format!("<item id=\"mo{}\" href=\"{}\" media-type=\"application/smil+xml\"/>\n", s + 1, overlay(s)));
        if audio_seen.insert(section.audio.clone()) {
            opf.push_str(&format!("<item id=\"a{}\" href=\"{}\" media-type=\"{}\"/>\n", s + 1, esc_attr(&audio_rel(&section.audio)), audio_media_type(&section.audio)));
        }
    }
    opf.push_str("</manifest>\n<spine>\n");
    for s in 0..sections.len() {
        opf.push_str(&format!("<itemref idref=\"c{}\"/>\n", s + 1));
    }
    opf.push_str("</spine>\n</package>\n");
    files.push(("OEBPS/content.opf".to_string(), opf.into_bytes()));

    // Navigation document: nested by level.
    let mut nav = String::new();
    nav.push_str(&format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head><title>{}</title></head>\n<body>\n<nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1>\n", esc(&info.title)));
    let mut depth = 0u8;
    for (s, section) in sections.iter().enumerate() {
        let level = levels[s];
        if level > depth {
            while depth < level {
                nav.push_str("<ol>\n<li>");
                depth += 1;
                if depth < level {
                    nav.push_str("<span>-</span>");
                }
            }
        } else {
            nav.push_str("</li>\n");
            while depth > level {
                nav.push_str("</ol>\n</li>\n");
                depth -= 1;
            }
            nav.push_str("<li>");
        }
        nav.push_str(&format!("<a href=\"{}#{}\">{}</a>", chapter(s), text_id(s, 0), esc(&section.title)));
    }
    while depth > 0 {
        nav.push_str("</li>\n</ol>\n");
        depth -= 1;
    }
    nav.push_str("</nav>\n</body>\n</html>\n");
    files.push(("OEBPS/nav.xhtml".to_string(), nav.into_bytes()));
    files.push((
        "OEBPS/style.css".to_string(),
        b"body { font-family: serif; line-height: 1.5; }\n.-epub-media-overlay-active { background-color: #FFF59D; color: #000; }\n".to_vec(),
    ));

    // Content documents and their overlays.
    for (s, section) in sections.iter().enumerate() {
        let mut x = String::new();
        x.push_str(&format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\">\n<head><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n<body>\n", esc(&section.title)));
        // Text before the first heading starts under the book's title as a
        // level 1 heading, so the book's outline starts at level 1 (it
        // started at the first heading's level 2 otherwise).
        if s == 0 && !section.items.first().is_some_and(|i| matches!(i.kind, ItemKind::Heading(_))) {
            x.push_str(&format!("<h1>{}</h1>\n", esc(&info.title)));
        }
        for (i, item) in section.items.iter().enumerate() {
            let tag = html_tag(item.kind, Some(levels[s]));
            x.push_str(&format!("<{tag} id=\"{}\">{}</{tag}>\n", text_id(s, i), esc(&item.text)));
        }
        x.push_str("</body>\n</html>\n");
        files.push((format!("OEBPS/{}", chapter(s)), x.into_bytes()));

        let mut smil = String::new();
        smil.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<smil xmlns=\"http://www.w3.org/ns/SMIL\" xmlns:epub=\"http://www.idpf.org/2007/ops\" version=\"3.0\">\n<body>\n");
        smil.push_str(&format!("<seq id=\"seq{}\" epub:textref=\"{}\">\n", s + 1, chapter(s)));
        for (i, item) in section.items.iter().enumerate() {
            smil.push_str(&format!(
                "<par id=\"{}\"><text src=\"{}#{}\"/><audio src=\"{}\" clipBegin=\"{}\" clipEnd=\"{}\"/></par>\n",
                par_id(s, i),
                chapter(s),
                text_id(s, i),
                esc_attr(&audio_rel(&section.audio)),
                clock(item.begin),
                clock(item.end)
            ));
        }
        smil.push_str("</seq>\n</body>\n</smil>\n");
        files.push((format!("OEBPS/{}", overlay(s)), smil.into_bytes()));
    }
    files
}


// ---------------------------------------------------------------------------
// Checking a made book
// ---------------------------------------------------------------------------

/// Checks a made book - its text files (`files`, as `book_files` gave them)
/// and its audio files (path inside the book, length in seconds) - and
/// returns what is wrong with it, if anything:
/// - every text file is well-formed XML, its ids unique;
/// - every link (navigation to SMIL, SMIL to text, the package to its
///   files) points at a file in the book, and at an id in it;
/// - every audio clip is in an audio file of the book, starts before it
///   ends, follows the clip before it, and ends within the file;
/// - the headings never skip a level going down (an outline from 1 to 3),
///   and the first is level 1, as navigation by heading needs.
pub fn check(kind: BookKind, files: &[(String, Vec<u8>)], audio: &[(String, f64)]) -> Vec<String> {
    use std::collections::{HashMap, HashSet};
    let mut problems = Vec::new();
    let mut trees: HashMap<&str, crate::xmltree::XmlNode> = HashMap::new();
    for (name, bytes) in files {
        if name == "mimetype" || name.ends_with(".css") {
            continue;
        }
        match crate::xmltree::parse(bytes) {
            Ok(tree) => {
                trees.insert(name.as_str(), tree);
            }
            Err(e) => problems.push(format!("{name} is not well-formed XML: {e}")),
        }
    }
    // Ids in each file.
    let mut ids: HashMap<&str, HashSet<String>> = HashMap::new();
    for (name, tree) in &trees {
        let mut seen = HashSet::new();
        let mut dupes = Vec::new();
        walk(tree, &mut |n| {
            if let Some(id) = n.attr("id") {
                if !seen.insert(id.to_string()) {
                    dupes.push(id.to_string());
                }
            }
        });
        for d in dupes.iter().take(5) {
            problems.push(format!("{name}: the id \"{d}\" is used more than once"));
        }
        ids.insert(name, seen);
    }
    let file_names: HashSet<&str> = files.iter().map(|(n, _)| n.as_str()).chain(audio.iter().map(|(n, _)| n.as_str())).collect();
    let durations: HashMap<&str, f64> = audio.iter().map(|(n, d)| (n.as_str(), *d)).collect();

    for (name, tree) in &trees {
        let dir = name.rsplit_once('/').map_or("", |(d, _)| d);
        let resolve = |href: &str| -> String {
            let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
            for seg in href.split('/') {
                match seg {
                    ".." => {
                        parts.pop();
                    }
                    "." | "" => {}
                    s => parts.push(s),
                }
            }
            parts.join("/")
        };
        let mut last_clip: HashMap<String, f64> = HashMap::new();
        let mut link_problems = Vec::new();
        walk(tree, &mut |n| {
            // Links to other files of the book (and ids in them).
            for key in ["href", "src"] {
                let Some(target) = n.attr(key) else { continue };
                if target.contains("://") || target.starts_with("mailto:") || n.name == "rootfile" {
                    continue;
                }
                let (file, fragment) = target.split_once('#').unwrap_or((target, ""));
                let file = if file.is_empty() { name.to_string() } else { resolve(file) };
                if !file_names.contains(file.as_str()) {
                    link_problems.push(format!("{name}: \"{target}\" points at a file that isn't in the book"));
                    continue;
                }
                if !fragment.is_empty() && ids.get(file.as_str()).is_some_and(|set| !set.contains(fragment)) {
                    link_problems.push(format!("{name}: \"{target}\" points at an id that isn't in {file}"));
                }
            }
            // Audio clips.
            if n.name == "audio" {
                let Some(src) = n.attr("src") else { return };
                let file = resolve(src);
                let begin = n.attr("clipBegin").or_else(|| n.attr("clip-begin")).and_then(parse_time);
                let end = n.attr("clipEnd").or_else(|| n.attr("clip-end")).and_then(parse_time);
                let (Some(begin), Some(end)) = (begin, end) else {
                    link_problems.push(format!("{name}: a clip of {src} has no readable start or end"));
                    return;
                };
                if end <= begin {
                    link_problems.push(format!("{name}: a clip of {src} ends ({end:.3} s) before it starts ({begin:.3} s)"));
                }
                if let Some(&duration) = durations.get(file.as_str()) {
                    if end > duration + 0.05 {
                        link_problems.push(format!("{name}: a clip ends at {end:.3} s, after the end of {src} ({duration:.3} s)"));
                    }
                }
                // Within one SMIL file, a file's clips follow each other
                // (the navigation repeats a clip, so it isn't checked).
                let in_smil = name.ends_with(".smil");
                if in_smil {
                    if let Some(&prev_end) = last_clip.get(&file) {
                        if begin + 0.001 < prev_end {
                            link_problems.push(format!("{name}: a clip of {src} starts ({begin:.3} s) before the one before it ends ({prev_end:.3} s)"));
                        }
                    }
                    last_clip.insert(file, end);
                }
            }
        });
        problems.extend(link_problems.into_iter().take(20));
    }

    // Headings: the navigation's outline.
    let levels: Vec<u8> = match kind {
        BookKind::Daisy202 => trees.get("ncc.html").map(|t| heading_levels(t)).unwrap_or_default(),
        BookKind::Daisy3 => trees.get("navigation.ncx").map(ncx_levels).unwrap_or_default(),
        BookKind::Epub3 => {
            let mut names: Vec<&&str> = trees.keys().filter(|n| n.ends_with(".xhtml") && !n.ends_with("nav.xhtml")).collect();
            names.sort();
            names.iter().flat_map(|n| heading_levels(&trees[**n])).collect()
        }
    };
    if levels.is_empty() {
        problems.push("The book has no headings to move by.".to_string());
    } else {
        if levels[0] != 1 {
            problems.push(format!("The first heading is level {}, not level 1.", levels[0]));
        }
        for pair in levels.windows(2) {
            if pair[1] > pair[0] + 1 {
                problems.push(format!("A level {} heading follows a level {} heading (a level is skipped).", pair[1], pair[0]));
                break;
            }
        }
    }
    if kind == BookKind::Epub3 {
        match files.first() {
            Some((name, bytes)) if name == "mimetype" && bytes == b"application/epub+zip" => {}
            _ => problems.push("The EPUB's first file isn't its mimetype.".to_string()),
        }
    }
    problems
}

fn walk(n: &crate::xmltree::XmlNode, f: &mut dyn FnMut(&crate::xmltree::XmlNode)) {
    f(n);
    for c in &n.children {
        walk(c, f);
    }
}

/// The levels of the h1-h6 elements in `tree`, in order.
fn heading_levels(tree: &crate::xmltree::XmlNode) -> Vec<u8> {
    let mut out = Vec::new();
    walk(tree, &mut |n| {
        if let Some(level) = n.name.strip_prefix('h').and_then(|l| l.parse::<u8>().ok()).filter(|l| (1..=6).contains(l)) {
            out.push(level);
        }
    });
    out
}

/// The depth of each navPoint in an NCX, in order.
fn ncx_levels(tree: &crate::xmltree::XmlNode) -> Vec<u8> {
    fn go(n: &crate::xmltree::XmlNode, depth: u8, out: &mut Vec<u8>) {
        for c in &n.children {
            if c.name == "navPoint" {
                out.push(depth);
                go(c, depth + 1, out);
            } else {
                go(c, depth, out);
            }
        }
    }
    let mut out = Vec::new();
    go(tree, 1, &mut out);
    out
}

/// A clock value: "npt=1.5s", "1.5s", "0:00:01.500", "00:01.5".
fn parse_time(text: &str) -> Option<f64> {
    let t = text.trim().trim_start_matches("npt=");
    if let Some(s) = t.strip_suffix("ms") {
        return s.parse::<f64>().ok().map(|v| v / 1000.0);
    }
    if let Some(s) = t.strip_suffix('s') {
        return s.parse().ok();
    }
    let parts: Vec<&str> = t.split(':').collect();
    let mut seconds = 0.0;
    for p in &parts {
        seconds = seconds * 60.0 + p.parse::<f64>().ok()?;
    }
    Some(seconds)
}

/// What is wrong with `doc`'s headings for a book read by heading: none at
/// all, a first heading below level 1, a level skipped going down (1 to 3),
/// an empty heading, or a heading so long it is likely a paragraph marked
/// as one. Each problem names the heading.
pub fn heading_issues(doc: &crate::Document) -> Vec<String> {
    use crate::BlockType;
    let mut issues = Vec::new();
    let mut last: Option<i32> = None;
    let mut count = 0;
    for b in doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| b.block_kind == BlockType::Heading) {
        count += 1;
        let text = crate::audio_export::block_text(b).split_whitespace().collect::<Vec<_>>().join(" ");
        let quoted = if text.chars().count() > 50 { format!("\"{}…\"", text.chars().take(50).collect::<String>()) } else { format!("\"{text}\"") };
        let level = b.level.clamp(1, 6);
        match last {
            None if level > 1 => issues.push(format!("The first heading, {quoted}, is level {level}; a book should start at level 1.")),
            Some(prev) if level > prev + 1 => issues.push(format!("Heading {quoted} is level {level} straight after a level {prev} heading: level {} is skipped.", prev + 1)),
            _ => {}
        }
        if text.is_empty() {
            issues.push(format!("A level {level} heading is empty."));
        } else if text.chars().count() > 150 {
            issues.push(format!("Heading {quoted} is {} characters long - is it a paragraph marked as a heading?", text.chars().count()));
        }
        last = Some(level);
    }
    if count == 0 {
        issues.push("The document has no headings, so the book can't be moved through by heading. Mark the chapter titles as headings first.".to_string());
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: BookKind) -> (BookInfo, Vec<Section>) {
        let info = BookInfo {
            title: "A & B".into(),
            author: "Ann".into(),
            lang: "en".into(),
            identifier: "urn:uuid:1".into(),
            date: "2026-10-09".into(),
            modified: "2026-10-09T10:00:00Z".into(),
            narrator: "Zira".into(),
            generator: "ScanMaster".into(),
        };
        let item = |kind, text: &str, b: f64, e: f64| Item { kind, text: text.into(), begin: b, end: e };
        let sections = vec![
            Section { title: "A & B".into(), level: 1, audio: audio_file_name(kind, 0, "mp3"), duration: 3.0, items: vec![item(ItemKind::Paragraph, "Intro", 0.0, 3.0)] },
            Section {
                title: "One".into(),
                level: 1,
                audio: audio_file_name(kind, 1, "mp3"),
                duration: 5.5,
                items: vec![item(ItemKind::Heading(1), "One", 0.0, 1.0), item(ItemKind::Paragraph, "x < y", 1.0, 5.5)],
            },
            // Skips a level: tidied to 2.
            Section { title: "Deep".into(), level: 3, audio: audio_file_name(kind, 2, "mp3"), duration: 1.0, items: vec![item(ItemKind::Heading(3), "Deep", 0.0, 1.0)] },
        ];
        (info, sections)
    }

    fn all_well_formed(files: &[(String, Vec<u8>)]) {
        for (name, bytes) in files {
            if name.ends_with(".css") || name == "mimetype" {
                continue;
            }
            // DOCTYPEs aside, every file must parse.
            let text = String::from_utf8(bytes.clone()).unwrap();
            let without_doctype: String = text.lines().filter(|l| !l.starts_with("<!DOCTYPE")).collect::<Vec<_>>().join("\n");
            crate::xmltree::parse(without_doctype.as_bytes()).unwrap_or_else(|e| panic!("{name}: {e}\n{text}"));
        }
    }

    fn file<'a>(files: &'a [(String, Vec<u8>)], name: &str) -> &'a str {
        std::str::from_utf8(&files.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name}")).1).unwrap()
    }

    #[test]
    fn daisy202_book() {
        let (info, sections) = sample(BookKind::Daisy202);
        let files = book_files(BookKind::Daisy202, &info, &sections);
        all_well_formed(&files);
        let ncc = file(&files, "ncc.html");
        assert!(ncc.contains("<h1 class=\"title\" id=\"n1\"><a href=\"s0001.smil#p1_1\">A &amp; B</a></h1>"), "{ncc}");
        assert!(ncc.contains("<h2 id=\"n3\">"), "levels never skip: {ncc}");
        assert!(ncc.contains("name=\"ncc:totalTime\" content=\"00:00:10\""), "{ncc}");
        let smil = file(&files, "s0002.smil");
        assert!(smil.contains("clip-begin=\"npt=1.000s\" clip-end=\"npt=5.500s\""), "{smil}");
        assert!(smil.contains("ncc:totalElapsedTime\" content=\"00:00:03\""), "{smil}");
        assert!(file(&files, "content.html").contains("<p id=\"t2_2\"><a href=\"s0002.smil#p2_2\">x &lt; y</a></p>"));
    }

    #[test]
    fn daisy3_book() {
        let (info, sections) = sample(BookKind::Daisy3);
        let files = book_files(BookKind::Daisy3, &info, &sections);
        all_well_formed(&files);
        let dtb = file(&files, "book.xml");
        assert!(dtb.contains("<level1>\n<p id=\"t1_1\""), "{dtb}");
        assert!(dtb.contains("<level2>\n<h2 id=\"t3_1\" smilref=\"s0003.smil#p3_1\">Deep</h2>"), "{dtb}");
        let ncx = file(&files, "navigation.ncx");
        assert_eq!(ncx.matches("<navPoint ").count(), 3);
        assert!(file(&files, "s0002.smil").contains("clipBegin=\"0:00:01.000\" clipEnd=\"0:00:05.500\""));
        assert!(file(&files, "book.opf").contains("dtb:totalTime\" content=\"0:00:09.500\""));
    }

    #[test]
    fn made_books_pass_the_check() {
        for kind in [BookKind::Daisy202, BookKind::Daisy3, BookKind::Epub3] {
            let (info, sections) = sample(kind);
            let files = book_files(kind, &info, &sections);
            let audio: Vec<(String, f64)> = sections.iter().map(|s| (s.audio.clone(), s.duration)).collect();
            assert_eq!(check(kind, &files, &audio), Vec::<String>::new(), "{kind:?}");
        }
    }

    #[test]
    fn text_before_a_level_two_heading_still_starts_the_outline_at_one() {
        for kind in [BookKind::Daisy202, BookKind::Daisy3, BookKind::Epub3] {
            let (info, mut sections) = sample(kind);
            sections.truncate(2);
            sections[1].level = 2;
            sections[1].items[0].kind = ItemKind::Heading(2);
            let files = book_files(kind, &info, &sections);
            let audio: Vec<(String, f64)> = sections.iter().map(|s| (s.audio.clone(), s.duration)).collect();
            assert_eq!(check(kind, &files, &audio), Vec::<String>::new(), "{kind:?}");
        }
    }

    #[test]
    fn the_check_finds_broken_books() {
        let kind = BookKind::Daisy202;
        let (info, sections) = sample(kind);
        let mut files = book_files(kind, &info, &sections);
        // A clip running past its audio, a missing audio file, an id gone.
        let audio = vec![(sections[0].audio.clone(), 1.0), (sections[1].audio.clone(), 5.5)];
        for (name, bytes) in files.iter_mut() {
            if name == "content.html" {
                *bytes = String::from_utf8(bytes.clone()).unwrap().replace("id=\"t2_2\"", "id=\"gone\"").into_bytes();
            }
        }
        let problems = check(kind, &files, &audio);
        assert!(problems.iter().any(|p| p.contains("after the end of s0001.mp3")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("s0003.mp3") && p.contains("isn't in the book")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("t2_2") && p.contains("id that isn't")), "{problems:?}");
        // Not XML at all.
        files.push(("bad.smil".into(), b"<smil><body></smil>".to_vec()));
        assert!(check(kind, &files, &audio).iter().any(|p| p.starts_with("bad.smil is not well-formed")));
    }

    #[test]
    fn heading_structure_issues_are_named() {
        use crate::{Block, BlockType, Document, Page, Run};
        let h = |level: i32, text: &str| Block { block_kind: BlockType::Heading, level, runs: vec![Run { text: text.into(), ..Default::default() }], ..Default::default() };
        let doc = Document { pages: vec![Page { blocks: vec![h(2, "Intro"), h(4, "Deep"), h(3, " "), h(3, &"x".repeat(200))], ..Default::default() }], ..Default::default() };
        let issues = heading_issues(&doc);
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues[0].contains("\"Intro\"") && issues[0].contains("level 2"));
        assert!(issues[1].contains("level 3 is skipped"));
        assert!(issues[2].contains("empty"));
        assert!(issues[3].contains("200 characters"));
        let good = Document { pages: vec![Page { blocks: vec![h(1, "Book"), h(2, "One"), h(3, "One a"), h(2, "Two"), h(1, "Next")], ..Default::default() }], ..Default::default() };
        assert!(heading_issues(&good).is_empty());
        assert_eq!(heading_issues(&Document::default()).len(), 1, "no headings at all");
    }

    #[test]
    fn epub3_book() {
        let (info, sections) = sample(BookKind::Epub3);
        let files = book_files(BookKind::Epub3, &info, &sections);
        assert_eq!(files[0].0, "mimetype");
        all_well_formed(&files);
        let opf = file(&files, "OEBPS/content.opf");
        assert!(opf.contains("media-overlay=\"mo2\""), "{opf}");
        assert!(opf.contains("href=\"audio/section_0002.mp3\" media-type=\"audio/mpeg\""), "{opf}");
        assert!(opf.contains("<meta property=\"media:duration\" refines=\"#mo2\">0:00:05.500</meta>"), "{opf}");
        let smil = file(&files, "OEBPS/section_0002.smil");
        assert!(smil.contains("<text src=\"section_0002.xhtml#t2_2\"/><audio src=\"audio/section_0002.mp3\" clipBegin=\"0:00:01.000\" clipEnd=\"0:00:05.500\"/>"), "{smil}");
        let nav = file(&files, "OEBPS/nav.xhtml");
        assert_eq!(nav.matches("<a href=").count(), 3);
    }
}
