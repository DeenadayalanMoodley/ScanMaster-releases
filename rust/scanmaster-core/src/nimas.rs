//! NIMAS 1.1: the details a book needs for the NIMAC, what is still missing, the package file and the
//! submission zip. The rules followed are the NIMAC Metadata Guidelines (May 2024, the same text as the
//! July 2025 web page), the AEM Center's NIMAS 1.1 Technical Specification and its "Creating NIMAS Files"
//! (2021), and NIMAC's "MathML: Preparing NIMAS File Sets".

use crate::dom::{Block, BlockType, Document, NimasDetails};
use crate::html;

/// The rights statement NIMAC requires in every file set, word for word (Metadata Guidelines, "Rights").
pub const RIGHTS: &str = "The only legal and authorized use of these files is for the production of alternate media materials for blind, visually impaired, or print disabled students as specified in the NIMAC limitation of use agreement. The copyright for these files is the sole property of the original owner.";

/// The note NIMAC gives for a file set with only the pages handed to students ("Publisher Notes").
pub const INCOMPLETE_NOTE: &str = "This file is INCOMPLETE. It contains only the pages distributed directly to students.";

/// The "Content Type" pick list.
pub const CONTENT_TYPES: [&str; 5] = ["Textbook", "Consumable", "Supplementary reading material", "Digital instructional material", "Other"];

/// The "Grade Level" pick list.
pub const GRADES: [&str; 14] = [
    "Pre-Kindergarten", "Kindergarten", "Grade 1", "Grade 2", "Grade 3", "Grade 4", "Grade 5", "Grade 6", "Grade 7", "Grade 8", "Grade 9", "Grade 10",
    "Grade 11", "Grade 12",
];

/// The NIMAC subject list (Metadata Guidelines, appendix).
pub const SUBJECTS: &[&str] = &[
    "Accounting", "Agriculture", "Algebra", "Anatomy", "Anthropology", "Art", "Astronomy", "Athletics", "Biographies", "Biology", "Business",
    "Calculus", "Career Guidance", "Careers", "Chemistry", "Child Rearing", "Chinese", "Civics", "Communications", "Computer Science Education",
    "Consumer Science", "Cooking Instruction", "Daily Living Skills", "Data Processing", "Dictionaries", "Ecology", "Economics", "Education",
    "Family Life", "French", "Geography", "Geometry", "German", "Guidance", "Health", "History", "Italian", "Japanese", "Keyboarding",
    "Language Arts", "Latin", "Laws", "Literature", "Mathematics", "Medicine", "Music", "Nutrition", "Philosophy", "Physical Fitness", "Physics",
    "Poetry", "Political Science", "Programming", "Psychology", "Reading", "Recreation", "Religion", "Religious Education", "Russian", "Sciences",
    "Self-Help Programs", "Social Studies", "Social Work", "Sociology", "Spanish", "Special Education", "Speech", "Spirituality", "Statistics",
    "Study Skills", "Technology", "Trigonometry", "Vocational Education", "World & Classical Language - Other",
];

/// A list written in one box: separated by semicolons, or by commas when there is no semicolon.
pub fn list(v: &str) -> Vec<String> {
    let separator = if v.contains(';') { ';' } else { ',' };
    v.split(separator).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// `v` as a 13-digit ISBN with a right check digit (hyphens and spaces allowed).
pub fn isbn13(v: &str) -> Option<String> {
    let v = v.trim().trim_start_matches("urn:isbn:");
    if !v.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | ' ')) {
        return None;
    }
    let digits: Vec<u32> = v.chars().filter_map(|c| c.to_digit(10)).collect();
    let sum: u32 = digits.iter().enumerate().map(|(i, d)| if i % 2 == 0 { *d } else { 3 * d }).sum();
    (digits.len() == 13 && sum % 10 == 0).then(|| digits.iter().map(u32::to_string).collect())
}

/// The first 13-digit ISBN of the book (Metadata Guidelines, "Identifier").
fn first_isbn(doc: &Document) -> Option<String> {
    isbn13(&doc.metadata.isbn).or_else(|| list(&doc.metadata.isbn).iter().find_map(|v| isbn13(v)))
}

/// The NIMAS identifier (`9780000000002NIMAS`), which also names the zip.
pub fn identifier(doc: &Document) -> Option<String> {
    first_isbn(doc).map(|isbn| format!("{isbn}NIMAS"))
}

fn is_year(v: &str) -> bool {
    v.len() == 4 && v.chars().all(|c| c.is_ascii_digit()) && (v.starts_with("19") || v.starts_with("20"))
}

/// The year in a date written any way ("15/03/2021").
pub fn year_in(v: &str) -> Option<String> {
    v.split(|c: char| !c.is_ascii_digit()).find(|p| is_year(p)).map(str::to_string)
}

fn publication_year(doc: &Document) -> Option<String> {
    let given = doc.metadata.nimas.publication_year.trim();
    if given.is_empty() {
        year_in(&doc.metadata.publication_date)
    } else {
        is_year(given).then(|| given.to_string())
    }
}

/// The details filled in from what the document already says, for the details window.
pub fn prefill(doc: &Document) -> NimasDetails {
    let mut d = doc.metadata.nimas.clone();
    if d.publication_year.is_empty() {
        d.publication_year = year_in(&doc.metadata.publication_date).unwrap_or_default();
    }
    if d.state_edition.is_empty() {
        d.state_edition = "National".into();
    }
    if d.title_pages.is_empty() {
        d.title_pages = "1".into();
    }
    if d.first_page_number == 0 {
        d.first_page_number = 1;
    }
    d
}

/// The document pages (from 1) named by "1-2, 4".
pub fn page_selection(v: &str, pages: usize) -> Option<Vec<usize>> {
    let v = if v.trim().is_empty() { "1" } else { v };
    let mut out = Vec::new();
    for part in v.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let (from, to) = (from.trim().parse::<usize>().ok()?, to.trim().parse::<usize>().ok()?);
        if from == 0 || to < from || to > pages.max(1) {
            return None;
        }
        out.extend(from..=to);
    }
    out.sort_unstable();
    out.dedup();
    (!out.is_empty()).then_some(out)
}

/// What the file set cannot be submitted without: one plain sentence for each.
pub fn missing(doc: &Document) -> Vec<String> {
    let m = &doc.metadata;
    let d = &m.nimas;
    let mut out = Vec::new();
    let mut need = |wrong: bool, what: &str| {
        if wrong {
            out.push(what.to_string());
        }
    };
    need(m.title.trim().is_empty(), "Title, as on the title page.");
    need(m.publisher.trim().is_empty(), "Publisher (the imprint on the title page).");
    need(first_isbn(doc).is_none(), "ISBN: the 13-digit number on the printed book (the check digit must be right).");
    let lang = m.lang.split(['-', '_']).next().unwrap_or("");
    need(lang.len() != 2, "Language, as a two-letter code such as en.");
    let subjects = list(&d.subjects);
    need(subjects.is_empty() || subjects.len() > 3 || subjects.iter().any(|s| !SUBJECTS.contains(&s.as_str())), "Subject: one to three from the NIMAC list.");
    need(publication_year(doc).is_none(), "Publication year of this edition (four digits).");
    need(!d.copyright_year.trim().is_empty() && !is_year(d.copyright_year.trim()), "Copyright year must be four digits.");
    let edition = regex::Regex::new(r"^\d+(st|nd|rd|th) ed\.$").expect("valid regex");
    need(!d.edition.trim().is_empty() && !edition.is_match(d.edition.trim()), "Numbered edition must be written like 2nd ed. (leave it empty if the book states none).");
    let grades = list(&d.grades);
    need(grades.is_empty() || grades.len() > 7 || grades.iter().any(|g| !GRADES.contains(&g.as_str())), "Grade level: one to seven.");
    need(!CONTENT_TYPES.contains(&d.content_type.as_str()) && !d.incomplete, "Content type, such as Textbook.");
    let state = d.state_edition.trim();
    need(!(state.is_empty() || state == "National" || state.len() == 2 && state.chars().all(|c| c.is_ascii_uppercase())), "State edition: National, or the two capital letters of the state.");
    need(list(&d.series).len() > 2, "At most two series titles.");
    let pages = doc.pages.len();
    need(page_selection(&d.title_pages, pages).is_none(), "Title and copyright pages: page numbers of this document, such as 1-2.");
    need(d.front_pages as usize > pages, "Front matter cannot be longer than the document.");
    need(d.back_matter_page != 0 && (d.back_matter_page <= d.front_pages || d.back_matter_page as usize > pages), "Back matter must start on a page after the front matter.");
    out
}

/// What to look at before submitting: pictures and descriptions that may not meet the rules.
pub fn warnings(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let mut pictures: Vec<(usize, &Block)> = Vec::new();
    fn walk<'a>(blocks: &'a [Block], page: usize, out: &mut Vec<(usize, &'a Block)>) {
        for b in blocks {
            if b.block_kind == BlockType::Image {
                out.push((page, b));
            }
            for cell in b.table_rows.iter().flatten().flatten() {
                walk(cell, page, out);
            }
        }
    }
    for (n, p) in doc.pages.iter().enumerate() {
        walk(&p.blocks, n + 1, &mut pictures);
    }
    for (page, b) in pictures {
        let Some(bytes) = b.image_path.as_ref().and_then(|k| doc.image_data.get(k)) else {
            out.push(format!("A picture on page {page} has no picture file, so it cannot be put in the file set."));
            continue;
        };
        match picture_dpi(bytes, b.image_width) {
            Some(dpi) if dpi < 299.0 => out.push(format!("A picture on page {page} is {dpi:.0} dots per inch; NIMAS asks for 300 at its printed size.")),
            None if !is_svg(bytes) => out.push(format!("The resolution of a picture on page {page} is not recorded; NIMAS asks for 300 dots per inch.")),
            _ => {}
        }
        if html::image_alt_for_export(b).trim().is_empty() && crate::picture_purpose::of(b) != crate::picture_purpose::Purpose::Decorative {
            out.push(format!("A picture on page {page} has no alternative text."));
        }
    }
    for (n, page) in doc.pages.iter().enumerate() {
        let cells = page.blocks.iter().flat_map(|b| b.table_rows.iter().flatten().flatten().flatten());
        for run in page.blocks.iter().chain(cells).flat_map(|b| &b.runs) {
            if let Some(Err(e)) = run.math.as_deref().map(crate::math_svg::svg) {
                out.push(format!("No picture can be made of an equation on page {}: {e}.", n + 1));
            }
        }
    }
    out
}

pub(crate) fn is_svg(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).contains("<svg")
}

/// A picture's dots per inch at the size it has in the book: from the width it is shown at (96 to the
/// inch), else from what the file records.
fn picture_dpi(bytes: &[u8], shown_width: Option<i32>) -> Option<f64> {
    if is_svg(bytes) {
        return None;
    }
    if let Some(width) = shown_width.filter(|w| *w > 0) {
        let pixels = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?.0;
        return Some(f64::from(pixels) * 96.0 / f64::from(width));
    }
    recorded_dpi(bytes)
}

fn recorded_dpi(bytes: &[u8]) -> Option<f64> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let at = bytes.windows(4).position(|w| w == b"pHYs")?;
        let data = bytes.get(at + 4..at + 13)?;
        let per_metre = u32::from_be_bytes(data[0..4].try_into().ok()?);
        return (data[8] == 1 && per_metre > 0).then(|| f64::from(per_metre) * 0.0254);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let at = bytes.windows(5).position(|w| w == b"JFIF\0")?;
        let data = bytes.get(at + 7..at + 10)?;
        let density = f64::from(u16::from_be_bytes([data[1], data[2]]));
        return match data[0] {
            1 if density > 1.0 => Some(density),
            2 if density > 1.0 => Some(density * 2.54),
            _ => None,
        };
    }
    None
}

/// The kind of a printed page number, for `<pagenum page="...">`.
pub(crate) fn page_kind(number: &str) -> &'static str {
    let n = number.trim();
    if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
        "normal"
    } else if !n.is_empty() && n.chars().all(|c| "ivxlcdm".contains(c.to_ascii_lowercase())) {
        "front"
    } else {
        "special"
    }
}

fn roman(mut n: usize) -> String {
    let mut out = String::new();
    for (value, letters) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= value {
            out.push_str(letters);
            n -= value;
        }
    }
    out
}

/// The number printed on document page `page` (from 1): roman in the front matter, then counted from the
/// first number given.
pub(crate) fn page_label(d: &NimasDetails, page: usize) -> String {
    let front = d.front_pages as usize;
    if page <= front {
        roman(page)
    } else {
        (d.first_page_number.max(1) as usize + page - front - 1).to_string()
    }
}

/// The package file (OEBPS 1.2). `files` are the others of the file set as (path, media type): the
/// manifest lists all of them and not the package itself.
pub(crate) fn package(doc: &Document, files: &[(String, String)], other_identifier: &str, today: &str) -> String {
    let m = &doc.metadata;
    let d = &m.nimas;
    let esc = html::esc;
    let element = |name: &str, attrs: &str, value: &str| format!("<{name}{attrs}>{}</{name}>\n", esc(value.trim()));
    let meta = |name: &str, value: &str| format!("<meta name=\"{name}\" content=\"{}\" />\n", html::esc_attr(value.trim()));
    let isbn = first_isbn(doc);
    // The unique identifier is "NIMAS" then the ISBN ("Creating NIMAS Files", section 4).
    let uid = isbn.as_ref().map_or_else(|| "uid".to_string(), |i| format!("NIMAS{i}"));
    let mut o = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE package PUBLIC \"+//ISBN 0-9673008-1-9//DTD OEB 1.2 Package//EN\" \"http://openebook.org/dtds/oeb-1.2/oebpkg12.dtd\">\n");
    o.push_str(&format!("<package xmlns=\"http://openebook.org/namespaces/oeb-package/1.0/\" unique-identifier=\"{uid}\">\n<metadata>\n"));
    o.push_str("<dc-metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:oebpackage=\"http://openebook.org/namespaces/oeb-package/1.0/\">\n");
    o.push_str(&element("dc:Title", "", &m.title));
    for (role, names) in [("author", &m.author), ("editor", &d.editors), ("illustrator", &d.illustrators)] {
        for name in list(names) {
            o.push_str(&element("dc:Creator", &format!(" role=\"{role}\""), &name));
        }
    }
    if !m.publisher.trim().is_empty() {
        o.push_str(&element("dc:Publisher", "", &m.publisher));
    }
    o.push_str("<dc:Format>NIMAS 1.1</dc:Format>\n");
    let rights = if d.rights_supplement.trim().is_empty() { RIGHTS.to_string() } else { format!("{RIGHTS} {}", d.rights_supplement.trim()) };
    o.push_str(&element("dc:Rights", "", &rights));
    o.push_str(&element("dc:Date", " event=\"DCTERMS.created\"", today));
    match &isbn {
        Some(i) => o.push_str(&element("dc:Identifier", &format!(" id=\"{uid}\" scheme=\"NIMAS\""), &format!("{i}NIMAS"))),
        None => o.push_str(&element("dc:Identifier", " id=\"uid\"", other_identifier)),
    }
    for lang in list(&m.lang).iter().take(2) {
        o.push_str(&element("dc:Language", "", lang.split(['-', '_']).next().unwrap_or(lang)));
    }
    let mut sources: Vec<String> = isbn.iter().cloned().collect();
    for other in list(&d.other_isbns) {
        let other: String = other.chars().filter(|c| c.is_ascii_digit() || matches!(c, 'X' | 'x')).collect();
        if !other.is_empty() && !sources.contains(&other) {
            sources.push(other);
        }
    }
    for source in sources {
        o.push_str(&element("dc:Source", "", &source));
    }
    for subject in list(&d.subjects).iter().take(3) {
        o.push_str(&element("dc:Subject", "", subject));
    }
    o.push_str("</dc-metadata>\n<x-metadata>\n");
    let year = publication_year(doc).unwrap_or_default();
    // The publication year goes in both (Metadata Guidelines, "Text Publication Year").
    o.push_str(&meta("nimas-SourceDate", &year));
    o.push_str(&meta("nimas-SourceEdition", &d.edition));
    o.push_str(&meta("DCTERMS.date.issued", &year));
    o.push_str(&meta("DCTERMS.date.dateCopyrighted", if d.copyright_year.trim().is_empty() { &year } else { &d.copyright_year }));
    if !d.pagination.trim().is_empty() {
        o.push_str(&meta("DCTERMS.format.extent", &d.pagination));
    }
    for grade in list(&d.grades).iter().take(7) {
        o.push_str(&meta("DCTERMS.audience.educationLevel", grade));
    }
    let state = d.state_edition.trim();
    o.push_str(&meta("DCTERMS.description.version", &if state.is_empty() || state == "National" { "National ed.".to_string() } else { format!("{state} ed.") }));
    // A file set of only the students' pages is always "Other", with the note that says so.
    let content_type = if d.incomplete { "Other" } else { d.content_type.as_str() };
    if !content_type.is_empty() {
        o.push_str(&meta("DCTERMS.description.note", content_type));
    }
    if d.incomplete {
        o.push_str(&meta("DCTERMS.description.note", INCOMPLETE_NOTE));
    }
    if !d.publisher_note.trim().is_empty() {
        o.push_str(&meta("DCTERMS.description.note", &d.publisher_note));
    }
    for series in list(&d.series).iter().take(2) {
        o.push_str(&meta("DCTERMS.relation.isPartOf", series));
    }
    o.push_str("</x-metadata>\n</metadata>\n<manifest>\n");
    for (i, (path, mime)) in files.iter().enumerate() {
        let id = if mime == "application/x-dtbook+xml" { "dtbook".to_string() } else { format!("item{}", i + 1) };
        o.push_str(&format!("<item id=\"{id}\" href=\"{}\" media-type=\"{mime}\" />\n", html::esc_attr(path)));
    }
    o.push_str("</manifest>\n<spine>\n<itemref idref=\"dtbook\" />\n</spine>\n</package>\n");
    o
}

/// The details a NIMAS package gives, into `doc` (opened from that package).
pub(crate) fn read_package(opf: &str, doc: &mut Document) {
    if !opf.contains("<dc:Format>NIMAS") {
        return;
    }
    let unescape = |v: &str| v.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").trim().to_string();
    let element = |name: &str, attr: &str| -> Vec<String> {
        let re = regex::Regex::new(&format!(r"(?s)<dc:{name}\b([^>]*)>(.*?)</dc:{name}>")).expect("valid regex");
        re.captures_iter(opf).filter(|c| attr.is_empty() || c[1].contains(attr)).map(|c| unescape(&c[2])).filter(|v| !v.is_empty()).collect()
    };
    let meta = |name: &str| -> Vec<String> {
        let re = regex::Regex::new(&format!(r#"<meta name="{}" content="([^"]*)""#, regex::escape(name))).expect("valid regex");
        re.captures_iter(opf).map(|c| unescape(&c[1])).filter(|v| !v.is_empty()).collect()
    };
    let first = |v: Vec<String>| v.into_iter().next().unwrap_or_default();
    let m = &mut doc.metadata;
    m.author = element("Creator", "\"author\"").join("; ");
    m.publisher = first(element("Publisher", ""));
    m.lang = element("Language", "").join("; ");
    let sources = element("Source", "");
    m.isbn = first(element("Identifier", "\"NIMAS\"")).trim_end_matches("NIMAS").to_string();
    let supplement = first(element("Rights", "")).strip_prefix(RIGHTS).unwrap_or("").trim().to_string();
    let notes = meta("DCTERMS.description.note");
    let incomplete = notes.iter().any(|n| n == INCOMPLETE_NOTE);
    let state = first(meta("DCTERMS.description.version")).trim_end_matches(" ed.").to_string();
    let isbn = m.isbn.clone();
    m.nimas = NimasDetails {
        editors: element("Creator", "\"editor\"").join("; "),
        illustrators: element("Creator", "\"illustrator\"").join("; "),
        other_isbns: sources.into_iter().filter(|s| *s != isbn).collect::<Vec<_>>().join("; "),
        subjects: element("Subject", "").join("; "),
        publication_year: first(meta("nimas-SourceDate")),
        copyright_year: first(meta("DCTERMS.date.dateCopyrighted")),
        edition: first(meta("nimas-SourceEdition")),
        grades: meta("DCTERMS.audience.educationLevel").join("; "),
        state_edition: state,
        content_type: notes.iter().find(|n| CONTENT_TYPES.contains(&n.as_str())).cloned().unwrap_or_default(),
        incomplete,
        publisher_note: notes.into_iter().filter(|n| !CONTENT_TYPES.contains(&n.as_str()) && n != INCOMPLETE_NOTE).collect::<Vec<_>>().join(" "),
        series: meta("DCTERMS.relation.isPartOf").join("; "),
        pagination: first(meta("DCTERMS.format.extent")),
        rights_supplement: supplement,
        ..std::mem::take(&mut m.nimas)
    };
}

/// The page numbering of a NIMAS content file ScanMaster wrote: how long the front matter is, the first
/// number after it, and where the back matter starts.
pub(crate) fn read_pages(content: &str, details: &mut NimasDetails) {
    let number = regex::Regex::new(r#"<pagenum id="[^"]*" page="(front|normal|special)" class="sm-break">([^<]*)</pagenum>"#).expect("valid regex");
    let front = number.captures_iter(content).filter(|c| &c[1] == "front").count() as u32;
    let first = number.captures_iter(content).find(|c| &c[1] == "normal").and_then(|c| c[2].parse::<u32>().ok()).unwrap_or(1);
    let title_pages = regex::Regex::new(r"<\?scanmaster title-pages ([0-9,; -]+)\?>").expect("valid regex");
    if let Some(c) = title_pages.captures(content) {
        details.title_pages = c[1].to_string();
    }
    details.front_pages = front;
    details.first_page_number = first;
    details.back_matter_page = content
        .split_once("<rearmatter>")
        .and_then(|(_, rear)| number.captures(rear))
        .and_then(|c| c[2].parse::<u32>().ok())
        .filter(|n| *n >= first)
        .map_or(0, |n| front + n - first + 1);
}

/// The submission zip of a file set (all its files, the package included).
pub fn zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options: zip::write::SimpleFileOptions = zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in files {
            writer.start_file(name.as_str(), options).map_err(|e| e.to_string())?;
            writer.write_all(bytes).map_err(|e| e.to_string())?;
        }
        writer.finish().map_err(|e| e.to_string())?;
    }
    Ok(buffer.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_isbn_must_be_thirteen_digits_with_a_right_check_digit() {
        assert_eq!(isbn13("978-3-16-148410-0").as_deref(), Some("9783161484100"));
        assert_eq!(isbn13("9783161484101"), None);
        assert_eq!(isbn13("0618224563"), None);
    }

    #[test]
    fn page_labels_and_selections() {
        let d = NimasDetails { front_pages: 4, first_page_number: 1, ..Default::default() };
        assert_eq!((page_label(&d, 4), page_label(&d, 5), page_kind("iv"), page_kind("12"), page_kind("A-1")), ("iv".to_string(), "1".to_string(), "front", "normal", "special"));
        assert_eq!(page_selection("1-2, 4", 5), Some(vec![1, 2, 4]));
        assert_eq!(page_selection("6", 5), None);
    }

    #[test]
    fn the_subject_list_is_the_guide_s() {
        assert!(SUBJECTS.contains(&"Algebra") && SUBJECTS.contains(&"World & Classical Language - Other"));
        assert!(SUBJECTS.windows(2).all(|w| w[0] < w[1]), "sorted, without repeats");
    }
}
