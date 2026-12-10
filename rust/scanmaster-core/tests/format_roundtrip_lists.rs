//! Lists through every writer and back: bullets stay bullets, numbering keeps
//! its style, start and nesting. (Regression: Markdown bullets became a
//! numbered list in Word - the .docx had no numbering definitions at all.)

use scanmaster_core::*;

fn item(text: &str, level: i32, ordered: bool, style: &str, start: i32) -> Block {
    Block {
        block_kind: BlockType::List,
        level,
        is_ordered: ordered,
        list_style: style.to_string(),
        list_start: start,
        runs: vec![Run { text: text.to_string(), ..Default::default() }],
        ..Default::default()
    }
}
fn bullet(t: &str, level: i32) -> Block { item(t, level, false, "bullet", 1) }
fn number(t: &str, level: i32, style: &str, start: i32) -> Block { item(t, level, true, style, start) }
fn para(t: &str) -> Block {
    Block { block_kind: BlockType::Paragraph, runs: vec![Run { text: t.to_string(), ..Default::default() }], ..Default::default() }
}

fn lists_doc() -> Document {
    Document {
        metadata: DocumentMetadata { title: "Lists".into(), ..Default::default() },
        pages: vec![Page {
            number: 1,
            blocks: vec![
                bullet("b1", 1),
                bullet("b2", 1),
                number("n-under-b2", 2, "arabic", 1),
                number("n-under-b2 again", 2, "arabic", 1),
                bullet("b3", 1),
                para("break"),
                number("seven", 1, "arabic", 7),
                number("eight", 1, "arabic", 1),
                bullet("bullet after numbers", 1),
                para("break two"),
                number("a", 1, "lcletter", 1),
                number("b", 1, "lcletter", 1),
                number("roman", 1, "ucroman", 1),
                para("end"),
            ],
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// (level, ordered, style, start, text) of every list item.
fn sig(doc: &Document) -> Vec<(i32, bool, String, i32, String)> {
    doc.pages
        .iter()
        .flat_map(|p| &p.blocks)
        .filter(|b| b.block_kind == BlockType::List)
        .map(|b| (b.level, b.is_ordered, b.effective_list_style().to_string(), b.list_start, b.runs.iter().map(|r| r.text.as_str()).collect()))
        .collect()
}

fn expected() -> Vec<(i32, bool, String, i32, String)> { sig(&lists_doc()) }

#[test]
fn smdx_keeps_lists() {
    let back = smdx::read_smdx(&smdx::write_smdx(&lists_doc()).unwrap()).unwrap();
    assert_eq!(sig(&back), expected());
}

#[test]
fn docx_keeps_lists() {
    let bytes = docx::write_docx(&lists_doc()).unwrap();
    let back = docx::read_docx(&bytes, "x").unwrap();
    assert_eq!(sig(&back), expected());
}

#[test]
fn docx_numbering_part_says_bullet_for_bullets() {
    use std::io::Read;
    let bytes = docx::write_docx(&lists_doc()).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut numbering = String::new();
    zip.by_name("word/numbering.xml").expect("numbering part").read_to_string(&mut numbering).unwrap();
    let mut doc = String::new();
    zip.by_name("word/document.xml").unwrap().read_to_string(&mut doc).unwrap();
    // The first list (b1..b3) is a bullet list at level 0 and numbered inside it at level 1.
    let first = numbering.split("</w:abstractNum>").next().unwrap();
    assert!(first.contains(r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/>"#), "{first}");
    assert!(first.contains(r#"<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/>"#), "{first}");
    // The list that starts at seven says so.
    assert!(numbering.contains(r#"<w:start w:val="7"/><w:numFmt w:val="decimal"/>"#), "{numbering}");
    assert!(numbering.contains(r#"w:val="lowerLetter""#) && numbering.contains(r#"w:val="upperRoman""#));
    // Content types and relationships point at it.
    let mut ct = String::new();
    zip.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
    assert!(ct.contains("/word/numbering.xml"));
    let mut rels = String::new();
    zip.by_name("word/_rels/document.xml.rels").unwrap().read_to_string(&mut rels).unwrap();
    assert!(rels.contains("relationships/numbering"));
    assert!(doc.contains(r#"<w:numId w:val="1"/>"#));
}

#[test]
fn docx_from_markdown_writes_bullets_not_numbers() {
    let md = "- one\n- two\n  - nested\n\n* star\n+ plus\n\n1. first\n2. second\n\n- after\n\n- [ ] todo\n";
    let imported = markdown::import_markdown(md, "m");
    assert!(sig(&imported).iter().filter(|s| !s.1).count() >= 7, "bullets stay bullets on import");
    let back = docx::read_docx(&docx::write_docx(&imported).unwrap(), "m").unwrap();
    assert_eq!(sig(&back), sig(&imported));
    let ordered: Vec<_> = sig(&back).into_iter().filter(|s| s.1).map(|s| s.4).collect();
    assert_eq!(ordered, ["first", "second"]);
}

#[test]
fn docx_lists_inside_table_cells() {
    let table = Block {
        block_kind: BlockType::Table,
        table_rows: Some(vec![vec![vec![bullet("in cell", 1), number("second", 1, "arabic", 1)]]]),
        ..Default::default()
    };
    let doc = Document { pages: vec![Page { number: 1, blocks: vec![table], ..Default::default() }], ..Default::default() };
    let back = docx::read_docx(&docx::write_docx(&doc).unwrap(), "x").unwrap();
    let cell = &back.pages[0].blocks[0].table_rows.as_ref().unwrap()[0][0];
    assert_eq!(cell.len(), 2);
    assert!(cell[0].block_kind == BlockType::List && !cell[0].is_ordered);
    assert!(cell[1].block_kind == BlockType::List && cell[1].is_ordered);
}

#[test]
fn rtf_keeps_lists() {
    let back = rtf_read::import_rtf(rtf::export_rtf(&lists_doc()).as_bytes(), "x");
    assert_eq!(sig(&back), expected());
    let table = Block {
        block_kind: BlockType::Table,
        table_rows: Some(vec![vec![vec![bullet("in cell", 1), number("second", 1, "arabic", 1)]]]),
        ..Default::default()
    };
    let doc = Document { pages: vec![Page { number: 1, blocks: vec![table], ..Default::default() }], ..Default::default() };
    let back = rtf_read::import_rtf(rtf::export_rtf(&doc).as_bytes(), "x");
    let cell = &back.pages[0].blocks[0].table_rows.as_ref().unwrap()[0][0];
    assert_eq!(cell.len(), 2);
    assert!(cell[0].block_kind == BlockType::List && !cell[0].is_ordered);
    assert!(cell[1].block_kind == BlockType::List && cell[1].is_ordered);
}

#[test]
fn html_keeps_lists() {
    let back = html::import_html(&html::export_html(&lists_doc()), "x");
    assert_eq!(sig(&back), expected());
}

#[test]
fn epub_keeps_lists() {
    let back = epub::read_epub(&epub::write_epub(&lists_doc()).unwrap(), "x").unwrap();
    assert_eq!(sig(&back), expected());
}

#[test]
fn markdown_keeps_lists() {
    let md = markdown::export_markdown(&lists_doc());
    let back = markdown::import_markdown(&md, "x");
    // Markdown has no lower-case-letter or roman numbering: those come back as plain numbers.
    let got: Vec<_> = sig(&back).into_iter().map(|(l, o, _, s, t)| (l, o, s, t)).collect();
    let want: Vec<_> = expected().into_iter().map(|(l, o, _, s, t)| (l, o, s, t)).collect();
    assert_eq!(got, want, "\n{md}");
}

#[test]
fn nested_html_as_the_editor_saves_it_imports_cleanly() {
    let saved = "<html><body>\n<ul>\n<li>a\n<ol>\n<li>a1</li>\n<li>a2</li>\n</ol>\n</li>\n<li>b</li>\n</ul>\n<ol type=\"a\" start=\"7\">\n<li>seven</li>\n<li>eight</li>\n</ol>\n<p>p </p>\n</body></html>";
    let got = sig(&html::import_html(saved, "x"));
    let want = vec![
        (1, false, "bullet".to_string(), 1, "a".to_string()),
        (2, true, "arabic".to_string(), 1, "a1".to_string()),
        (2, true, "arabic".to_string(), 1, "a2".to_string()),
        (1, false, "bullet".to_string(), 1, "b".to_string()),
        (1, true, "lcletter".to_string(), 7, "seven".to_string()),
        (1, true, "lcletter".to_string(), 1, "eight".to_string()),
    ];
    assert_eq!(got, want);
}

#[test]
fn plain_text_and_rtf_show_markers_and_numbers() {
    let text = text::export_text(&lists_doc());
    assert!(text.contains("\u{2022} b1\n"), "{text}");
    assert!(text.contains("  1. n-under-b2\n  2. n-under-b2 again\n"), "{text}");
    assert!(text.contains("7. seven\n8. eight\n"), "{text}");
    assert!(text.contains("a. a\nb. b\nI. roman\n"), "{text}");
    let rtf = rtf::export_rtf(&lists_doc());
    assert!(rtf.contains(r"\u8226?\tab {b1}"), "{rtf}");
    assert!(rtf.contains(r"7.\tab {seven}"), "{rtf}");
    assert!(rtf.contains(r"b.\tab {b}"), "{rtf}");
}

#[test]
fn odt_keeps_lists() {
    let back = odt::read_odt(&odt::write_odt(&lists_doc()).expect("write"), "x").expect("read");
    assert_eq!(sig(&back), expected());
}

/// Merged cells, shading, widths, a title and the table's alignment through ODT.
#[test]
fn odt_keeps_table_properties() {
    let cell = |t: &str| vec![para(t)];
    let table = Block {
        block_kind: BlockType::Table,
        table_rows: Some(vec![vec![cell("A"), cell("B"), cell("C")], vec![cell("tall"), cell("wide")], vec![cell("x"), cell("y")]]),
        table_cells: Some(vec![
            vec![CellProps::default(), CellProps { shade: "FF0000".into(), ..Default::default() }, CellProps { valign: "bottom".into(), ..Default::default() }],
            vec![CellProps { row_span: 2, ..Default::default() }, CellProps { col_span: 2, ..Default::default() }],
            vec![CellProps::default(), CellProps::default()],
        ]),
        table_header_rows: 1,
        table_title: Some("Title".into()),
        table_description: Some("Description".into()),
        table_first_column_header: true,
        table_col_widths: Some(vec![1440, 2880, 0]),
        table_align: Some("center".into()),
        table_no_borders: true,
        ..Default::default()
    };
    let doc = Document { pages: vec![Page { number: 1, blocks: vec![table.clone()], ..Default::default() }], ..Default::default() };
    let back = odt::read_odt(&odt::write_odt(&doc).expect("write"), "x").expect("read");
    let got = &back.pages[0].blocks[0];
    let words = |b: &Block| b.table_rows.as_ref().unwrap().iter().map(|r| r.iter().map(|c| c.iter().flat_map(|b| &b.runs).map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>()).collect::<Vec<_>>();
    assert_eq!(words(got), words(&table));
    assert_eq!(got.table_cells, table.table_cells);
    assert_eq!((got.table_header_rows, &got.table_title, &got.table_description), (1, &table.table_title, &table.table_description));
    assert_eq!((got.table_first_column_header, &got.table_col_widths, &got.table_align, got.table_no_borders), (true, &table.table_col_widths, &table.table_align, true));
}
