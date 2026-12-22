//! What a table keeps through every format that is written and read again: one table that
//! uses every table detail (title, description, header rows, first column as headers, column
//! widths, alignment, no borders, merged cells, vertical alignment, shading, two paragraphs in a
//! cell), each detail checked on its own. A detail a format cannot hold is listed in `LOST`, with
//! the reason, so a loss cannot creep in and a fix has to be recorded (also in
//! docs/format-roundtrip-matrix-2026-12.md).

use scanmaster_core::daisy::BookFiles as _;
use scanmaster_core::dom::CellProps;
use scanmaster_core::*;

fn run(t: &str) -> Run {
    Run { text: t.to_string(), ..Default::default() }
}
fn para(t: &str) -> Block {
    Block { block_kind: BlockType::Paragraph, runs: vec![run(t)], ..Default::default() }
}
fn text_of(b: &Block) -> String {
    b.runs.iter().map(|r| r.text.as_str()).collect()
}

struct Files(Vec<(String, Vec<u8>)>);

impl daisy::BookFiles for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let want = daisy::normalize(path);
        self.0.iter().find(|(n, _)| n.eq_ignore_ascii_case(&want)).map(|(_, b)| b.clone())
    }
}

/// Four columns, four rows. The first cell of row 1 covers two columns; the first cell of row 2 two rows.
fn table() -> Block {
    let cell = |t: &str| vec![para(t)];
    let rows = vec![
        vec![cell("Item"), cell("Jan"), cell("Feb"), cell("Mar")],
        vec![cell("Wide"), cell("Feb"), cell("Mar")],
        vec![cell("Tall"), cell("b"), cell("c"), cell("d")],
        vec![vec![para("one"), para("two")], cell("f"), cell("g")],
    ];
    let plain = || CellProps::default();
    let cells = vec![
        vec![plain(), CellProps { shade: "00FF00".into(), ..plain() }, plain(), plain()],
        vec![CellProps { col_span: 2, ..plain() }, plain(), plain()],
        vec![CellProps { row_span: 2, valign: "middle".into(), ..plain() }, plain(), CellProps { shade: "FFFF00".into(), ..plain() }, plain()],
        vec![plain(), plain(), plain()],
    ];
    Block {
        block_kind: BlockType::Table,
        table_rows: Some(rows),
        table_header_rows: 2,
        table_cells: Some(cells),
        table_title: Some("Sales & costs".into()),
        table_description: Some("Monthly \"sales\" by item".into()),
        table_first_column_header: true,
        table_col_widths: Some(vec![2880, 1440, 1440, 0]),
        table_align: Some("center".into()),
        table_no_borders: true,
        ..Default::default()
    }
}

fn doc() -> Document {
    Document {
        metadata: DocumentMetadata { title: "T".into(), ..Default::default() },
        pages: vec![Page { number: 1, blocks: vec![para("before"), table(), para("after")], ..Default::default() }],
        ..Default::default()
    }
}

fn find(d: &Document) -> Option<&Block> {
    d.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Table && b.table_rows.is_some())
}

/// Each detail, as text.
fn details(d: &Document) -> Vec<(&'static str, String)> {
    let Some(b) = find(d) else { return vec![("table", "none".into())] };
    let rows = b.table_rows.as_ref().unwrap();
    let props = |r: usize, c: usize| b.cell_props(r, c);
    vec![
        ("title", format!("{:?}", b.table_title)),
        ("description", format!("{:?}", b.table_description)),
        ("header rows", b.table_header_rows.to_string()),
        ("first column as headers", b.table_first_column_header.to_string()),
        ("column widths", format!("{:?}", b.table_col_widths)),
        ("alignment", format!("{:?}", b.table_align)),
        ("no borders", b.table_no_borders.to_string()),
        ("merged cells", format!("{}x{} {}x{} rows {:?}", props(1, 0).col_span, props(1, 0).row_span, props(2, 0).col_span, props(2, 0).row_span, rows.iter().map(Vec::len).collect::<Vec<_>>())),
        ("vertical alignment", props(2, 0).valign),
        ("shading", format!("{}/{}", props(0, 1).shade, props(2, 2).shade)),
        ("paragraphs in a cell", rows.get(3).and_then(|r| r.first()).map_or(0, Vec::len).to_string()),
        ("text", rows.iter().map(|r| r.iter().map(|c| c.iter().map(text_of).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")),
    ]
}

type Roundtrip = fn(&Document) -> Result<Document, String>;

fn formats() -> Vec<(&'static str, Roundtrip)> {
    vec![
        ("smdx", |d| smdx::read_smdx(&smdx::write_smdx(d).map_err(|e| e.to_string())?).map_err(|e| e.to_string())),
        ("docx", |d| docx::read_docx(&docx::write_docx(d).map_err(|e| e.to_string())?, "T").map_err(|e| e.to_string())),
        ("html", |d| Ok(html::import_html(&html::export_html(d), "T"))),
        ("epub", |d| epub::read_epub(&epub::write_epub(d).map_err(|e| e.to_string())?, "T").map_err(|e| e.to_string())),
        ("markdown", |d| {
            let (md, _) = markdown::export_markdown_with_pictures(d, "T_images", &|_| None);
            Ok(markdown::import_markdown(&md, "T"))
        }),
        ("rtf", |d| Ok(rtf_read::import_rtf(rtf::export_rtf(d).as_bytes(), "T"))),
        ("odt", |d| odt::read_odt(&odt::write_odt(d)?, "T")),
        ("daisy3", |d| {
            let files = Files(daisy::export_daisy3_fileset(d, "book", "id1")?);
            let opf = files.0.iter().find(|(n, _)| n.ends_with(".opf")).ok_or("no package")?.0.clone();
            daisy::import_package(&files, &opf, "T")
        }),
        ("daisy202", |d| daisy::import_daisy202(&Files(daisy::export_daisy202_text(d, "id1")), "ncc.html", "T")),
    ]
}

/// (format, detail) pairs a format cannot hold, and why. Anything not listed must survive.
const LOST: &[(&str, &str, &str)] = &[
    // A Markdown table cell is one line: two paragraphs in it are joined into one.
    ("markdown", "paragraphs in a cell", "a table cell is one line of text"),
    ("markdown", "text", "the same: the two paragraphs of the cell come back as one"),
];

#[test]
fn every_table_detail_in_every_format() {
    let original = doc();
    let before = details(&original);
    let mut problems = Vec::new();
    for (name, rt) in formats() {
        let back = match rt(&original) {
            Ok(b) => b,
            Err(e) => {
                problems.push(format!("{name}: error {e}"));
                continue;
            }
        };
        let after = details(&back);
        for ((detail, was), (_, now)) in before.iter().zip(after.iter()) {
            let kept = was == now;
            let expected_lost = LOST.iter().any(|(f, d, _)| *f == name && d == detail);
            if kept == expected_lost {
                problems.push(format!("{name} / {detail}: {} (expected {})\n    was {was}\n    now {now}", if kept { "kept" } else { "lost" }, if expected_lost { "lost" } else { "kept" }));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The look written in Markdown is a comment: the file reads as a plain table to other programs.
#[test]
fn markdown_keeps_the_look_in_a_comment_that_is_not_shown() {
    let (md, _) = markdown::export_markdown_with_pictures(&doc(), "T_images", &|_| None);
    assert!(md.contains("<!-- scanmaster:table {"), "{md}");
    let html = markdown::markdown_to_html(&md);
    assert!(html.contains("<table>"), "{html}");
    // A table with nothing special writes no comment.
    let plain = Document {
        pages: vec![Page {
            number: 1,
            blocks: vec![Block { block_kind: BlockType::Table, table_rows: Some(vec![vec![vec![para("a")], vec![para("b")]], vec![vec![para("c")], vec![para("d")]]]), table_header_rows: 1, ..Default::default() }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let (md, _) = markdown::export_markdown_with_pictures(&plain, "T_images", &|_| None);
    assert!(!md.contains("scanmaster:table"), "{md}");
}

/// A second table with its own look, after one without: each gets its own.
#[test]
fn each_markdown_table_gets_its_own_look() {
    let mut d = doc();
    let plain = Block { block_kind: BlockType::Table, table_rows: Some(vec![vec![vec![para("p")], vec![para("q")]], vec![vec![para("r")], vec![para("s")]]]), table_header_rows: 1, ..Default::default() };
    d.pages[0].blocks.insert(1, plain);
    let (md, _) = markdown::export_markdown_with_pictures(&d, "T_images", &|_| None);
    let back = markdown::import_markdown(&md, "T");
    let tables: Vec<&Block> = back.pages.iter().flat_map(|p| &p.blocks).filter(|b| b.table_rows.is_some()).collect();
    assert_eq!(tables.len(), 2);
    assert_eq!(tables[0].table_title, None);
    assert_eq!(tables[1].table_title.as_deref(), Some("Sales & costs"));
}

/// A title with `-->` or `--` in it cannot end the comment early.
#[test]
fn a_hostile_table_title_stays_inside_its_comment() {
    let mut d = doc();
    if let Some(b) = d.pages[0].blocks.iter_mut().find(|b| b.table_rows.is_some()) {
        b.table_title = Some("a --> <script>alert(1)</script> --".into());
    }
    let (md, _) = markdown::export_markdown_with_pictures(&d, "T_images", &|_| None);
    let back = markdown::import_markdown(&md, "T");
    assert_eq!(find(&back).and_then(|b| b.table_title.clone()).as_deref(), Some("a --> <script>alert(1)</script> --"));
    assert!(!markdown::markdown_to_html(&md).contains("<script>"));
}

/// A DAISY 3 book with a rich table is still valid against the DTBook DTD where the sample can be checked.
#[test]
fn daisy3_writes_only_what_dtbook_allows() {
    let files = Files(daisy::export_daisy3_fileset(&doc(), "book", "id1").unwrap());
    let xml = String::from_utf8(files.read("book.xml").unwrap()).unwrap();
    assert!(xml.contains("border=\"0\""), "{xml}");
    assert!(xml.contains("<colgroup>"), "{xml}");
    assert!(xml.contains("valign=\"middle\""), "{xml}");
    assert!(xml.contains("class=\"table-center\""), "{xml}");
    assert!(!xml.contains("<td style") && !xml.contains("<th style"), "no style attribute on cells: {xml}");
    if let Ok(dir) = std::env::var("SCANMASTER_BOOK_SAMPLES") {
        let dir = std::path::Path::new(&dir).join("table-look-daisy3");
        let _ = std::fs::create_dir_all(&dir);
        for (name, bytes) in &files.0 {
            let _ = std::fs::write(dir.join(name), bytes);
        }
    }
}
