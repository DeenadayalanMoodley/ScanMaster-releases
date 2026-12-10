//! Harder cases of what DAISY books, web pages, EPUB and Markdown keep beside their own elements:
//! printed page numbers, pages that begin at headings or in lists, empty pages, headers with
//! pictures, comments in tables, and Markdown's pictures folder.

use scanmaster_core::daisy::BookFiles as _;
use scanmaster_core::*;

fn run(t: &str) -> Run {
    Run { text: t.to_string(), ..Default::default() }
}
fn para(t: &str) -> Block {
    Block { runs: vec![run(t)], ..Default::default() }
}

struct Files(Vec<(String, Vec<u8>)>);
impl daisy::BookFiles for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let want = daisy::normalize(path);
        self.0.iter().find(|(n, _)| n.eq_ignore_ascii_case(&want)).map(|(_, b)| b.clone())
    }
}

fn daisy3(d: &Document) -> (String, Document) {
    let files = Files(daisy::export_daisy3_fileset(d, "book", "id1").unwrap());
    let xml = String::from_utf8(files.read("book.xml").unwrap()).unwrap();
    // Well-formed, and the navigation file too.
    for name in ["book.xml", "book.ncx", "book.opf"] {
        let text = String::from_utf8(files.read(name).unwrap()).unwrap();
        let mut reader = quick_xml::Reader::from_str(&text);
        reader.config_mut().check_end_names = true;
        while !matches!(reader.read_event().unwrap_or_else(|e| panic!("{name}: {e}\n{text}")), quick_xml::events::Event::Eof) {}
    }
    (xml, daisy::import_package(&files, "book.opf", "T").unwrap())
}

fn daisy202(d: &Document) -> Document {
    daisy::import_daisy202(&Files(daisy::export_daisy202_text(d, "id1")), "ncc.html", "T").unwrap()
}

fn shape(d: &Document) -> Vec<Vec<String>> {
    d.pages.iter().map(|p| p.blocks.iter().map(|b| format!("{:?}{}:{}", b.block_kind, b.level, b.runs.iter().map(|r| r.text.as_str()).collect::<String>())).collect()).collect()
}

fn pages() -> Document {
    let heading = |t: &str| Block { block_kind: BlockType::Heading, level: 1, runs: vec![run(t)], ..Default::default() };
    let item = |t: &str| Block { block_kind: BlockType::List, level: 1, list_style: "bullet".into(), list_start: 1, runs: vec![run(t)], ..Default::default() };
    Document {
        metadata: DocumentMetadata { title: "T".into(), ..Default::default() },
        pages: vec![
            Page { number: 1, blocks: vec![heading("One"), item("a")], ..Default::default() },
            Page { number: 2, blocks: vec![item("b")], ..Default::default() },
            Page { number: 3, blocks: vec![], ..Default::default() },
            Page { number: 4, blocks: vec![heading("Two"), para("end")], ..Default::default() },
        ],
        ..Default::default()
    }
}

#[test]
fn pages_that_split_lists_start_at_headings_or_are_empty_come_back() {
    let doc = pages();
    let (xml, back) = daisy3(&doc);
    assert_eq!(shape(&back), shape(&doc), "{xml}");
    assert_eq!(xml.matches("<pagenum").count(), 4, "{xml}");
    assert_eq!(shape(&daisy202(&doc)), shape(&doc));
}

#[test]
fn a_book_with_printed_page_numbers_is_not_given_more() {
    let mut doc = pages();
    doc.pages[1].blocks.insert(0, Block { style: "Page Number".into(), runs: vec![run("xii")], ..Default::default() });
    let (xml, back) = daisy3(&doc);
    assert_eq!(xml.matches("<pagenum").count(), 1, "{xml}");
    assert_eq!(shape(&back), shape(&doc), "{xml}");
    assert_eq!(shape(&daisy202(&doc)), shape(&doc));
}

#[test]
fn headers_with_pictures_and_comments_in_tables_come_back() {
    let png = [0x89u8, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];
    let mut doc = Document { metadata: DocumentMetadata { title: "T".into(), ..Default::default() }, ..Default::default() };
    let commented = Block { runs: vec![Run { comment_id: Some("c1".into()), underline: true, ..run("cell") }], ..Default::default() };
    doc.pages = vec![Page { number: 1, blocks: vec![Block { block_kind: BlockType::Table, table_rows: Some(vec![vec![vec![commented]]]), ..Default::default() }], ..Default::default() }];
    doc.comments.push(DocComment { id: "c1".into(), author: "A \"B\" <c>".into(), text: "x --> y\nz".into(), ..Default::default() });
    doc.image_data.insert("images/logo.png".into(), png.to_vec());
    doc.header_footer.header = vec![Block { block_kind: BlockType::Image, image_path: Some("images/logo.png".into()), ..Default::default() }];
    let markdown = markdown::import_markdown(&markdown::export_markdown(&doc), "T");
    let epub = epub::read_epub(&epub::write_epub(&doc).unwrap(), "T").unwrap();
    for (name, back) in [("daisy3", daisy3(&doc).1), ("daisy202", daisy202(&doc)), ("html", html::import_html(&html::export_html(&doc), "T")), ("epub", epub), ("markdown", markdown)] {
        let key = back.header_footer.header.first().and_then(|b| b.image_path.clone()).unwrap_or_default();
        assert_eq!(back.image_data.get(&key).map(Vec::as_slice), Some(&png[..]), "{name}");
        assert_eq!((back.comments.len(), back.comments[0].text.as_str(), back.comments[0].author.as_str()), (1, "x --> y\nz", "A \"B\" <c>"), "{name}");
    }
}

#[test]
fn markdown_pictures_never_replace_a_file_that_is_there() {
    let png = |n: u8| vec![0x89u8, b'P', b'N', b'G', n];
    let mut doc = Document { metadata: DocumentMetadata { title: "T".into(), ..Default::default() }, ..Default::default() };
    let picture = |key: &str| Block { block_kind: BlockType::Image, image_path: Some(key.into()), image_alt: Some("alt".into()), ..Default::default() };
    doc.pages = vec![Page { number: 1, blocks: vec![picture("images/a.png"), picture("other/a.png"), picture("images/b.png"), picture("images/a.png")], ..Default::default() }];
    for (key, n) in [("images/a.png", 1), ("other/a.png", 2), ("images/b.png", 3)] {
        doc.image_data.insert(key.into(), png(n));
    }
    // "a.png" holds something else already; "b.png" holds this very picture.
    let there = |path: &str| match path {
        "My book#1_images/a.png" => Some(png(9)),
        "My book#1_images/b.png" => Some(png(3)),
        _ => None,
    };
    let (md, files) = markdown::export_markdown_with_pictures(&doc, "My book#1_images", &there);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["My book#1_images/a_2.png", "My book#1_images/a_3.png"], "{md}");
    assert!(md.contains("![alt](My%20book%231_images/a_2.png)") && md.contains("![alt](My%20book%231_images/b.png)"), "{md}");
}

/// A document with direct formatting, a named style of each kind and underline with strike-through.
fn formatted() -> Document {
    let mut doc = pages();
    doc.pages[0].blocks.push(Block {
        alignment: "center".into(),
        indent_left: 360,
        style: "Caption".into(),
        runs: vec![
            Run { underline: true, strikethrough: true, font_face: Some("Times New Roman".into()), font_size: Some(23), colour: Some("#FF0000".into()), ..run("marked") },
            Run { char_style: Some("Speaker 1".into()), ..run(" said") },
        ],
        ..Default::default()
    });
    doc
}

fn text_of(files: &[(String, Vec<u8>)], name: &str) -> String {
    String::from_utf8(files.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("no {name}")).1.clone()).unwrap()
}

#[test]
fn books_and_pages_carry_a_real_style_sheet() {
    let doc = formatted();
    let rules = [".align-center { text-align:center; }", ".indent-left-18pt { margin-left:18pt; }", ".color-FF0000 { color:#FF0000; }", ".font-Times_20_New_20_Roman {", ".size-11_2e_5pt { font-size:11.5pt; }", ".style-Caption {"];

    let d3 = daisy::export_daisy3_fileset(&doc, "my book", "id1").unwrap();
    let xml = text_of(&d3, "my book.xml");
    assert!(xml.contains("<?xml-stylesheet href=\"my%20book.css\" type=\"text/css\" media=\"all\"?>\n<!DOCTYPE"), "{xml}");
    assert!(xml.contains("class=\"style-Caption align-center indent-left-18pt\""), "{xml}");
    assert!(xml.contains("underline strike") && !xml.contains("sm-css-") && !xml.contains("style=\""), "{xml}");
    assert!(text_of(&d3, "my book.opf").contains("<item id=\"css\" href=\"my book.css\" media-type=\"text/css\" />"));
    let css = text_of(&d3, "my book.css");
    assert!(rules.iter().all(|r| css.contains(r)) && css.contains(".underline.strike") && !css.contains("!important"), "{css}");

    let d2 = daisy::export_daisy202_text(&doc, "id1");
    let link = "<link rel=\"stylesheet\" type=\"text/css\" href=\"daisy-book.css\" media=\"all\" />";
    let content = text_of(&d2, "content.html");
    assert!(content.contains(link) && text_of(&d2, "ncc.html").contains(link) && !content.contains("<style"), "{content}");
    assert!(content.contains("class=\"align-center indent-left-18pt style-Caption\""), "{content}");
    assert!(rules.iter().all(|r| text_of(&d2, "daisy-book.css").contains(r)));
    assert!(text_of(&d2, "ncc.html").contains(&format!("name=\"ncc:files\" content=\"{}\"", d2.len())));

    let web = html::export_html(&doc);
    assert!(rules.iter().all(|r| web.contains(r)) && !web.contains("style=\"text-align"), "{web}");

    let book = epub::write_epub(&doc).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut css = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("OEBPS/style.css").unwrap(), &mut css).unwrap();
    assert!(rules.iter().all(|r| css.contains(r)) && !css.contains("direction:"), "{css}");
}

/// What NIMAS 1.1 asks of the files: the format named, the source, and a PDF of the title page.
#[test]
fn a_nimas_book_has_its_package_entries_and_title_page() {
    let mut doc = formatted();
    doc.metadata.isbn = "9780000000002".into();
    let files = daisy::export_fileset(&doc, "book", "id1").unwrap();
    let opf = text_of(&files, "book.opf");
    assert!(opf.contains("<dc:Format>NIMAS 1.1</dc:Format>") && opf.contains("<dc:Source>9780000000002</dc:Source>"), "{opf}");
    assert!(opf.contains("href=\"book_title_page.pdf\" media-type=\"application/pdf\""), "{opf}");
    assert!(files.iter().any(|f| f.0 == "book_title_page.pdf" && f.1.starts_with(b"%PDF")));
    let back = daisy::import_package(&Files(files), "book.opf", "T").unwrap();
    assert!(!back.pages.is_empty());
}

/// Books written before the class names were readable still open with their looks.
#[test]
fn older_class_names_are_still_read() {
    let mut files = daisy::export_daisy3_fileset(&pages(), "book", "id1").unwrap();
    let xml = files.iter_mut().find(|f| f.0 == "book.xml").unwrap();
    let changed = String::from_utf8(xml.1.clone()).unwrap().replace("<p>end</p>", "<p class=\"sm-ps-Caption sm-css-text-align:center;\"><span class=\"sm-u sm-cs-Speaker%201 sm-css-color:#FF0000;\">end</span></p>");
    xml.1 = changed.into_bytes();
    let back = daisy::import_package(&Files(files), "book.opf", "T").unwrap();
    let block = back.pages.iter().flat_map(|p| &p.blocks).find(|b| b.runs.iter().any(|r| r.text == "end")).unwrap();
    assert_eq!((block.style.as_str(), block.alignment.as_str()), ("Caption", "center"));
    let r = &block.runs[0];
    assert_eq!((r.underline, r.char_style.as_deref(), r.colour.as_deref()), (true, Some("Speaker 1"), Some("#FF0000")));
}

/// Writes books using all of it to SCANMASTER_BOOK_SAMPLES (a folder), for the validators.
#[test]
#[ignore]
fn write_book_samples() {
    let Ok(dir) = std::env::var("SCANMASTER_BOOK_SAMPLES") else { return };
    let dir = std::path::Path::new(&dir);
    let mut doc = pages();
    doc.metadata.author = "An Author".into();
    doc.metadata.lang = "en".into();
    doc.pages[2].blocks.push(Block {
        alignment: "center".into(),
        indent_left: 360,
        style: "Caption".into(),
        runs: vec![
            Run { underline: true, strikethrough: true, font_face: Some("Arial".into()), colour: Some("#FF0000".into()), comment_id: Some("c1".into()), bookmark: Some("a place".into()), ..run("marked") },
            Run { char_style: Some("Speaker 1".into()), ..run(" said") },
        ],
        ..Default::default()
    });
    doc.comments.push(DocComment { id: "c1".into(), author: "Ann".into(), text: "Check -- <this>".into(), ..Default::default() });
    doc.header_footer.header = vec![para("Running head")];
    doc.notes.push(Note { id: "fn1".into(), kind: "footnote".into(), runs: vec![run("A note.")] });
    doc.pages[2].blocks.push(Block { runs: vec![run("noted"), Run { note_ref: Some("fn1".into()), ..run("1") }, Run { link: Some("https://example.org/".into()), bold: true, italic: true, ..run(" link") }], ..Default::default() });
    doc.image_data.insert("images/dot.png".into(), vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 12, b'I', b'D', b'A', b'T', 0x08, 0xd7, 0x63, 0xf8, 0xcf, 0xc0, 0, 0, 3, 1, 1, 0, 0x18, 0xdd, 0x8d, 0xb0, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]);
    doc.pages[3].blocks.push(Block { block_kind: BlockType::Image, image_path: Some("images/dot.png".into()), image_alt: Some("A dot".into()), ..Default::default() });
    doc.pages[3].blocks.push(Block { block_kind: BlockType::Table, table_header_rows: 1, table_rows: Some(vec![vec![vec![para("A")], vec![para("B")]], vec![vec![para("1")], vec![para("2")]]]), ..Default::default() });
    doc.pages[3].blocks.push(Block { block_kind: BlockType::Quote, runs: vec![run("quoted")], ..Default::default() });
    doc.pages[3].blocks.push(Block { block_kind: BlockType::Code, runs: vec![run("let x;")], ..Default::default() });
    std::fs::write(dir.join("sample.epub"), epub::write_epub(&doc).unwrap()).unwrap();
    std::fs::write(dir.join("sample.html"), html::export_html(&doc)).unwrap();
    for (sub, files) in [("nimas", daisy::export_fileset(&doc, "book", "id1").unwrap()), ("daisy3", daisy::export_daisy3_fileset(&doc, "book", "id1").unwrap()), ("daisy202", daisy::export_daisy202_text(&doc, "id1"))] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        for (name, bytes) in files {
            let target = dir.join(sub).join(name);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::write(target, bytes).unwrap();
        }
    }
}
