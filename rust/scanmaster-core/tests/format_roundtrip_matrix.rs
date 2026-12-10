//! Every formatting feature through every format that can be written and read again: build a
//! small document with the feature, write it, read it back, and compare what the feature says
//! before and after. The result is a matrix (printed with `--nocapture`, and written to
//! `target/format-roundtrip-matrix.md`); the test fails when a cell is not what `EXPECT_LOST`
//! says, so a loss cannot creep in and a fix has to be recorded.
//!
//! Formats: smdx, docx, html, epub, markdown, rtf, odt, DAISY 3, DAISY 2.02.

use std::collections::BTreeMap;

use scanmaster_core::*;

fn run(t: &str) -> Run {
    Run { text: t.to_string(), ..Default::default() }
}
fn para(runs: Vec<Run>) -> Block {
    Block { block_kind: BlockType::Paragraph, runs, ..Default::default() }
}
fn ptext(t: &str) -> Block {
    para(vec![run(t)])
}
fn doc_of(blocks: Vec<Block>) -> Document {
    Document {
        metadata: DocumentMetadata { title: "T".into(), ..Default::default() },
        pages: vec![Page { number: 1, blocks, ..Default::default() }],
        ..Default::default()
    }
}

/// 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06,
    0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00,
    0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

struct Feature {
    name: &'static str,
    build: fn() -> Document,
    /// What the feature says in a document, as text; equal before and after means kept.
    sig: fn(&Document) -> String,
}

fn blocks(d: &Document) -> Vec<&Block> {
    d.pages.iter().flat_map(|p| &p.blocks).collect()
}
fn runs(d: &Document) -> Vec<&Run> {
    blocks(d).into_iter().flat_map(|b| b.runs.iter()).collect()
}
/// Runs merged where their formatting is the same, with `f` saying the formatting.
fn merged(d: &Document, f: impl Fn(&Run) -> String) -> String {
    let mut out: Vec<(String, String)> = Vec::new();
    for r in runs(d) {
        if r.text.is_empty() {
            continue;
        }
        let k = f(r);
        match out.last_mut() {
            Some((kk, t)) if *kk == k => t.push_str(&r.text),
            _ => out.push((k, r.text.clone())),
        }
    }
    out.iter().map(|(k, t)| format!("[{k}]{t}")).collect::<Vec<_>>().join("")
}
fn text_of(b: &Block) -> String {
    b.runs.iter().map(|r| r.text.as_str()).collect()
}

fn features() -> Vec<Feature> {
    vec![
        Feature {
            name: "headings 1-6",
            build: || doc_of((1..=6).map(|n| Block { block_kind: BlockType::Heading, level: n, runs: vec![run(&format!("Head {n}"))], ..Default::default() }).collect()),
            sig: |d| blocks(d).iter().map(|b| format!("{:?}{}:{}", b.block_kind, b.level, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "bold italic underline strike",
            build: || {
                doc_of(vec![para(vec![
                    Run { bold: true, ..run("b") },
                    run(" "),
                    Run { italic: true, ..run("i") },
                    run(" "),
                    Run { underline: true, ..run("u") },
                    run(" "),
                    Run { strikethrough: true, ..run("s") },
                    run(" "),
                    Run { bold: true, italic: true, ..run("bi") },
                ])])
            },
            sig: |d| merged(d, |r| format!("{}{}{}{}", r.bold as u8, r.italic as u8, r.underline as u8, r.strikethrough as u8)),
        },
        Feature {
            name: "superscript subscript",
            build: || doc_of(vec![para(vec![run("H"), Run { subscript: true, ..run("2") }, run("O x"), Run { superscript: true, ..run("2") }])]),
            sig: |d| merged(d, |r| format!("{}{}", r.superscript as u8, r.subscript as u8)),
        },
        Feature {
            name: "font, size, colour, highlight",
            build: || {
                doc_of(vec![para(vec![
                    run("plain "),
                    Run { font_face: Some("Arial".into()), font_size: Some(28), colour: Some("#FF0000".into()), ..run("styled") },
                    run(" "),
                    Run { highlight: Some("#FFFF00".into()), ..run("marked") },
                ])])
            },
            sig: |d| merged(d, |r| format!("{:?}/{:?}/{:?}/{:?}", r.font_face, r.font_size, r.colour, r.highlight)),
        },
        Feature {
            name: "links",
            build: || doc_of(vec![para(vec![run("see "), Run { link: Some("https://example.com/a?b=1".into()), ..run("the site") }, run(" now")])]),
            sig: |d| merged(d, |r| format!("{:?}", r.link)),
        },
        Feature {
            name: "bookmarks",
            build: || doc_of(vec![para(vec![run("go "), Run { bookmark: Some("chap1".into()), ..run("here") }])]),
            sig: |d| merged(d, |r| format!("{:?}", r.bookmark)),
        },
        Feature {
            name: "block quote",
            build: || doc_of(vec![ptext("before"), Block { block_kind: BlockType::Quote, runs: vec![run("quoted words")], ..Default::default() }, ptext("after")]),
            sig: |d| blocks(d).iter().map(|b| format!("{:?}:{}", b.block_kind, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "code block",
            build: || doc_of(vec![ptext("before"), Block { block_kind: BlockType::Code, runs: vec![run("let x = 1;")], ..Default::default() }, ptext("after")]),
            sig: |d| blocks(d).iter().map(|b| format!("{:?}:{}", b.block_kind, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "inline monospace",
            build: || doc_of(vec![para(vec![run("call "), Run { font_face: Some("Courier New".into()), ..run("foo()") }, run(" now")])]),
            sig: |d| merged(d, |r| format!("{:?}", r.font_face)),
        },
        Feature {
            name: "table with header row",
            build: || {
                let cell = |t: &str| vec![ptext(t)];
                doc_of(vec![
                    ptext("before"),
                    Block {
                        block_kind: BlockType::Table,
                        table_rows: Some(vec![vec![cell("Name"), cell("Age")], vec![cell("Ann"), cell("31")]]),
                        table_header_rows: 1,
                        ..Default::default()
                    },
                    ptext("after"),
                ])
            },
            sig: |d| {
                blocks(d)
                    .iter()
                    .map(|b| match &b.table_rows {
                        Some(rows) => format!("T{}:{}", b.table_header_rows, rows.iter().map(|r| r.iter().map(|c| c.iter().map(text_of).collect::<String>()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join(";")),
                        None => text_of(b),
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            },
        },
        Feature {
            name: "image with alt text",
            build: || {
                let mut d = doc_of(vec![ptext("before"), Block { block_kind: BlockType::Image, image_path: Some("images/pic.png".into()), image_alt: Some("A red dot".into()), ..Default::default() }, ptext("after")]);
                d.image_data.insert("images/pic.png".into(), PNG.to_vec());
                d
            },
            sig: |d| {
                blocks(d)
                    .iter()
                    .map(|b| match b.block_kind {
                        BlockType::Image => format!("IMG alt={:?} bytes={}", b.image_alt, b.image_path.as_ref().and_then(|p| d.image_data.get(p)).map_or(0, |v| v.len())),
                        _ => text_of(b),
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            },
        },
        Feature {
            name: "footnotes",
            build: || {
                let mut d = doc_of(vec![para(vec![run("Body"), Run { note_ref: Some("n1".into()), superscript: true, ..run("1") }, run(" end")])]);
                d.notes.push(Note { id: "n1".into(), kind: "footnote".into(), runs: vec![run("The note text.")] });
                d
            },
            sig: |d| {
                let refs = runs(d).iter().filter(|r| r.note_ref.is_some()).count();
                format!("refs={refs} notes={:?}", d.notes.iter().map(|n| (n.kind.clone(), n.text())).collect::<Vec<_>>())
            },
        },
        Feature {
            name: "page breaks",
            build: || {
                let mut d = doc_of(vec![ptext("page one")]);
                d.pages.push(Page { number: 2, blocks: vec![ptext("page two")], ..Default::default() });
                d.pages.push(Page { number: 3, blocks: vec![ptext("page three")], ..Default::default() });
                d
            },
            // (A Break block at the end of a page is the same break again.)
            sig: |d| d.pages.iter().map(|p| p.blocks.iter().filter(|b| b.block_kind != BlockType::Break).map(text_of).collect::<Vec<_>>().join("/")).collect::<Vec<_>>().join("||"),
        },
        Feature {
            name: "headers and footers",
            build: || {
                let mut d = doc_of(vec![ptext("body")]);
                d.header_footer.header = vec![ptext("Running head")];
                d.header_footer.footer = vec![ptext("Page foot")];
                d
            },
            sig: |d| format!("{:?}/{:?}", d.header_footer.header.iter().map(text_of).collect::<Vec<_>>(), d.header_footer.footer.iter().map(text_of).collect::<Vec<_>>()),
        },
        Feature {
            name: "named paragraph style",
            build: || doc_of(vec![Block { style: "Caption".into(), runs: vec![run("Figure 1")], ..Default::default() }, ptext("plain")]),
            sig: |d| blocks(d).iter().map(|b| format!("{}:{}", b.style, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "character style",
            build: || doc_of(vec![para(vec![run("a "), Run { char_style: Some("Speaker 1".into()), ..run("said") }, run(" b")])]),
            sig: |d| merged(d, |r| format!("{:?}", r.char_style)),
        },
        Feature {
            name: "alignment",
            build: || {
                doc_of(
                    ["left", "center", "right", "justify"]
                        .iter()
                        .map(|a| Block { alignment: a.to_string(), runs: vec![run(&format!("al {a}"))], ..Default::default() })
                        .collect(),
                )
            },
            sig: |d| blocks(d).iter().map(|b| format!("{}:{}", if b.alignment.is_empty() { "left" } else { &b.alignment }, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "indentation",
            build: || doc_of(vec![Block { indent_left: 720, indent_right: 360, indent_first: 360, runs: vec![run("indented")], ..Default::default() }, ptext("flush")]),
            sig: |d| blocks(d).iter().map(|b| format!("{}/{}/{}:{}", b.indent_left, b.indent_right, b.indent_first, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "line and paragraph spacing",
            build: || doc_of(vec![Block { line_spacing: 360, space_before: 240, space_after: 120, runs: vec![run("spaced")], ..Default::default() }, ptext("normal")]),
            sig: |d| blocks(d).iter().map(|b| format!("{}/{}/{}:{}", b.line_spacing, b.space_before, b.space_after, text_of(b))).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "language marks",
            build: || {
                let mut d = doc_of(vec![Block { lang: Some("fr-FR".into()), runs: vec![run("Bonjour le monde")], ..Default::default() }, para(vec![run("said "), Run { lang: Some("de".into()), ..run("Guten Tag") }])]);
                d.metadata.lang = "en".into();
                d
            },
            sig: |d| format!("{:?} / {}", blocks(d).iter().map(|b| b.lang.clone().unwrap_or_default()).collect::<Vec<_>>(), merged(d, |r| format!("{:?}", r.lang))),
        },
        Feature {
            name: "comments",
            build: || {
                let mut d = doc_of(vec![para(vec![run("see "), Run { comment_id: Some("c1".into()), ..run("this part") }, run(" ok")])]);
                d.comments.push(DocComment { id: "c1".into(), author: "Ann".into(), date: "2026-01-02T03:04:05".into(), text: "Check it".into(), resolved: false });
                d
            },
            sig: |d| format!("{} / {:?}", merged(d, |r| format!("{}", r.comment_id.is_some() as u8)), d.comments.iter().map(|c| (c.author.clone(), c.text.clone())).collect::<Vec<_>>()),
        },
        Feature {
            name: "equations",
            build: || {
                doc_of(vec![para(vec![
                    run("so "),
                    Run { math: Some("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mfrac><mn>1</mn><mn>2</mn></mfrac></math>".into()), ..run("1/2") },
                ])])
            },
            sig: |d| runs(d).iter().map(|r| format!("{}={}", r.text, r.math.is_some() as u8)).collect::<Vec<_>>().join("|"),
        },
        Feature {
            name: "title and author",
            build: || {
                let mut d = doc_of(vec![ptext("x")]);
                d.metadata.title = "My Title".into();
                d.metadata.author = "An Author".into();
                d
            },
            sig: |d| format!("{}/{}", d.metadata.title, d.metadata.author),
        },
    ]
}

/// A book's files held in memory.
struct Files(Vec<(String, Vec<u8>)>);

impl daisy::BookFiles for Files {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let want = daisy::normalize(path);
        self.0.iter().find(|(n, _)| n.eq_ignore_ascii_case(&want)).map(|(_, b)| b.clone())
    }
}

type Roundtrip = fn(&Document) -> Result<Document, String>;

fn formats() -> Vec<(&'static str, Roundtrip)> {
    vec![
        ("smdx", |d| smdx::read_smdx(&smdx::write_smdx(d).map_err(|e| e.to_string())?).map_err(|e| e.to_string())),
        ("docx", |d| docx::read_docx(&docx::write_docx(d).map_err(|e| e.to_string())?, "T").map_err(|e| e.to_string())),
        ("html", |d| {
            let mut back = html::import_html(&html::export_html(d), "T");
            html::resolve_html_images(&mut back, &|_| None);
            Ok(back)
        }),
        ("epub", |d| epub::read_epub(&epub::write_epub(d).map_err(|e| e.to_string())?, "T").map_err(|e| e.to_string())),
        ("markdown", |d| Ok(markdown::import_markdown(&markdown::export_markdown(d), "T"))),
        ("rtf", |d| Ok(rtf_read::import_rtf(rtf::export_rtf(d).as_bytes(), "T"))),
        ("odt", |d| odt::read_odt(&odt::write_odt(d)?, "T")),
        ("daisy3", |d| {
            let files = Files(daisy::export_daisy3_fileset(d, "book", "id1")?);
            let opf = files.0.iter().find(|(n, _)| n.ends_with(".opf")).ok_or("no package")?.0.clone();
            let mut back = daisy::import_package(&files, &opf, "T")?;
            // A DTBook always opens with its title (<doctitle>), which a reader hears first.
            if let Some(page) = back.pages.first_mut() {
                if page.blocks.first().is_some_and(|b| text_of(b) == back.metadata.title) {
                    page.blocks.remove(0);
                }
            }
            Ok(back)
        }),
        ("daisy202", |d| {
            let files = Files(daisy::export_daisy202_text(d, "id1"));
            daisy::import_daisy202(&files, "ncc.html", "T")
        }),
    ]
}

/// (format, feature) cells that are lost today. Anything not listed must survive.
/// Fixing a loss means deleting its line here.
const EXPECT_LOST: &[(&str, &str)] = &[
    // Inherent: these formats have no place for the thing, and the help says so.
    ("markdown", "image with alt text"), // the picture itself stays outside the .md file
    ("markdown", "comments"),
    ("markdown", "headers and footers"),
    ("html", "headers and footers"),
    ("epub", "headers and footers"),
    // DAISY books carry structure, not looks: DTBook has no underline, strike-through, fonts,
    // colours or alignment, and a book's pages are its print page numbers, not breaks.
    ("daisy3", "bold italic underline strike"),
    ("daisy3", "font, size, colour, highlight"),
    ("daisy3", "bookmarks"),
    ("daisy3", "inline monospace"),
    ("daisy3", "page breaks"),
    ("daisy3", "headers and footers"),
    ("daisy3", "named paragraph style"),
    ("daisy3", "character style"),
    ("daisy3", "alignment"),
    ("daisy3", "indentation"),
    ("daisy3", "line and paragraph spacing"),
    ("daisy3", "comments"),
    // DAISY 2.02: notes are read back as ordinary text; no pages, headers or comments.
    ("daisy202", "footnotes"),
    ("daisy202", "page breaks"),
    ("daisy202", "headers and footers"),
    ("daisy202", "comments"),
];

#[test]
fn format_roundtrip_matrix() {
    let feats = features();
    let fmts = formats();
    let mut rows: BTreeMap<&str, Vec<(&str, String)>> = BTreeMap::new();
    let mut problems = Vec::new();
    for f in &feats {
        let original = (f.build)();
        let before = (f.sig)(&original);
        for (fname, rt) in &fmts {
            let cell = match std::panic::catch_unwind(|| rt(&original)) {
                Ok(Ok(back)) => {
                    let after = (f.sig)(&back);
                    if after == before { "kept".to_string() } else { format!("LOST (was {before:?}, now {after:?})") }
                }
                Ok(Err(e)) => format!("ERROR {e}"),
                Err(_) => "PANIC".to_string(),
            };
            let lost = !cell.starts_with("kept");
            let expected_lost = EXPECT_LOST.contains(&(*fname, f.name));
            if lost != expected_lost {
                problems.push(format!("{fname} / {}: {} (expected {})\n    {cell}", f.name, if lost { "lost" } else { "kept" }, if expected_lost { "lost" } else { "kept" }));
            }
            rows.entry(f.name).or_default().push((*fname, cell));
        }
    }
    let mut md = String::from("| feature |");
    for (n, _) in &fmts {
        md.push_str(&format!(" {n} |"));
    }
    md.push_str("\n|---|");
    for _ in &fmts {
        md.push_str("---|");
    }
    md.push('\n');
    for f in &feats {
        md.push_str(&format!("| {} |", f.name));
        for (_, cell) in &rows[f.name] {
            md.push_str(if cell.starts_with("kept") { " kept |" } else { " **lost** |" });
        }
        md.push('\n');
    }
    println!("{md}");
    for f in &feats {
        for (n, cell) in &rows[f.name] {
            if !cell.starts_with("kept") {
                println!("  {n} / {}: {cell}", f.name);
            }
        }
    }
    let _ = std::fs::write(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/format-roundtrip-matrix.md"), &md);
    assert!(problems.is_empty(), "matrix differs from EXPECT_LOST:\n{}", problems.join("\n"));
}
