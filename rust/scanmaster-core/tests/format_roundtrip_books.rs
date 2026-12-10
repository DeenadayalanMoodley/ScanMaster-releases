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
    std::fs::write(dir.join("sample.epub"), epub::write_epub(&doc).unwrap()).unwrap();
    for (sub, files) in [("daisy3", daisy::export_daisy3_fileset(&doc, "book", "id1").unwrap()), ("daisy202", daisy::export_daisy202_text(&doc, "id1"))] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.join(sub).join(name), bytes).unwrap();
        }
    }
}
