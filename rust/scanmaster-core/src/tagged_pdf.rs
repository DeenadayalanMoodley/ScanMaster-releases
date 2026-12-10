//! Tagged PDF export (PDF/UA-1), with krilla.
//!
//! A tagged PDF carries the document's structure next to its drawing: which
//! text is a heading of which level, a paragraph, a list item, a table cell
//! (and which cells are headers), a figure with its alt text, in reading
//! order, each with its language. Screen readers read it as a document, not
//! as loose text; PDF/UA-1 is the standard for that. krilla writes the
//! structure tree and checks the PDF/UA-1 rules it can check (title, alt
//! text, table header scope, list numbering, Unicode for every glyph); the
//! export fails rather than writing a non-conforming file.
//!
//! Layout is our own and simple: text shaped with rustybuzz (krilla's shaper
//! is private) so lines can be measured and broken, Windows fonts (Arial,
//! Courier New, and fallbacks for other scripts), one column, the document's
//! page size and margins. Headings become bookmarks; page numbers are marked
//! as artifacts, so they are not read as content.

use std::collections::HashMap;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::Arc;

use krilla::color::rgb;
use krilla::configure::{Accessibility, ConfigurationBuilder};
use krilla::action::LinkAction;
use krilla::annotation::{Annotation, LinkAnnotation, Target};
use krilla::destination::XyzDestination;
use krilla::geom::{PathBuilder, Point, Rect, Size, Transform};
use krilla::image::Image;
use krilla::metadata::Metadata;
use krilla::outline::{Outline, OutlineNode};
use krilla::page::PageSettings;
use krilla::paint::{Fill, Stroke};
use krilla::surface::Surface;
use krilla::tagging::{Artifact, ArtifactType, ContentTag, ListNumbering, SpanTag, Tag, TableHeaderScope, TagGroup, TagKind, TagTree};
use krilla::text::{Font, GlyphId, KrillaGlyph};
use krilla::{Document as PdfDocument, SerializeSettings};

use crate::dom::{Block, BlockType, Document, Run};

/// What the export had to work around, for a message to the user.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TaggedPdfReport {
    /// Images with no alt text (given a placeholder, which PDF/UA needs).
    pub images_without_alt: usize,
    /// Pictures marked decorative (`alt=""`), written as artifacts.
    pub images_decorative: usize,
    /// Images that couldn't be decoded and were left out.
    pub images_skipped: usize,
    pub pages: usize,
}

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

struct FontFile {
    data: Arc<Vec<u8>>,
    index: u32,
    font: Font,
}

/// The fonts a PDF is drawn with: the five styles, then fallbacks tried in
/// order for characters the style's font lacks (Greek and Cyrillic are in
/// Arial; Indic, CJK, Thai, Ethiopic... come from the fallbacks).
pub struct PdfFonts {
    files: Vec<FontFile>,
}

const REGULAR: usize = 0;
const BOLD: usize = 1;
const ITALIC: usize = 2;
const BOLD_ITALIC: usize = 3;
const MONO: usize = 4;
const FIRST_FALLBACK: usize = 5;

impl PdfFonts {
    /// The Windows fonts (`%WINDIR%\Fonts`).
    pub fn system() -> Result<Self, String> {
        let dir = std::path::PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string())).join("Fonts");
        Self::from_dir(&dir)
    }

    pub fn from_dir(dir: &std::path::Path) -> Result<Self, String> {
        let load = |name: &str| -> Option<FontFile> {
            let data = Arc::new(std::fs::read(dir.join(name)).ok()?);
            let font = Font::new(data.clone().into(), 0)?;
            Some(FontFile { data, index: 0, font })
        };
        let first = |names: &[&str]| names.iter().find_map(|n| load(n));
        let regular = first(&["arial.ttf", "segoeui.ttf", "calibri.ttf"]).ok_or_else(|| format!("no usable font (Arial, Segoe UI or Calibri) in {}", dir.display()))?;
        let reload = |f: &FontFile| FontFile { data: f.data.clone(), index: f.index, font: f.font.clone() };
        let bold = first(&["arialbd.ttf", "segoeuib.ttf"]).unwrap_or_else(|| reload(&regular));
        let italic = first(&["ariali.ttf", "segoeuii.ttf"]).unwrap_or_else(|| reload(&regular));
        let bold_italic = first(&["arialbi.ttf", "segoeuiz.ttf"]).unwrap_or_else(|| reload(&bold));
        let mono = first(&["cour.ttf", "consola.ttf"]).unwrap_or_else(|| reload(&regular));
        let mut files = vec![regular, bold, italic, bold_italic, mono];
        // Fallbacks: other scripts and symbols. Missing ones are skipped.
        for name in [
            "segoeui.ttf", "seguisym.ttf", "Nirmala.ttc", "Nirmala.ttf", "LeelawUI.ttf", "ebrima.ttf", "msyh.ttc", "YuGothR.ttc", "malgun.ttf",
            "gadugi.ttf", "mmrtext.ttf", "himalaya.ttf", "javatext.ttf", "simsun.ttc", "cambria.ttc", "seguihis.ttf", "times.ttf",
        ] {
            if let Some(f) = load(name) {
                files.push(f);
            }
        }
        Ok(Self { files })
    }
}

// ---------------------------------------------------------------------------
// Shaping
// ---------------------------------------------------------------------------

struct Shaper<'a> {
    faces: Vec<rustybuzz::Face<'a>>,
}

impl<'a> Shaper<'a> {
    fn new(fonts: &'a PdfFonts) -> Result<Self, String> {
        let faces = fonts
            .files
            .iter()
            .map(|f| rustybuzz::Face::from_slice(&f.data, f.index).ok_or_else(|| "a font file could not be read".to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { faces })
    }

    fn has(&self, face: usize, c: char) -> bool {
        self.faces[face].glyph_index(c).is_some()
    }

    /// The font for `c` in a run whose style font is `primary`.
    fn font_for(&self, primary: usize, c: char) -> usize {
        if c.is_whitespace() || c.is_control() || self.has(primary, c) {
            return primary;
        }
        (FIRST_FALLBACK..self.faces.len()).find(|&f| self.has(f, c)).unwrap_or(primary)
    }

    /// Shapes `text` with one font; glyph advances are normalised (krilla's
    /// convention), widths are in points at `size`.
    fn shape(&self, face: usize, text: &str, size: f32) -> (Vec<KrillaGlyph>, f32) {
        let f = &self.faces[face];
        let upem = f.units_per_em() as f32;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let ltr = matches!(buffer.direction(), rustybuzz::Direction::LeftToRight | rustybuzz::Direction::TopToBottom);
        let output = rustybuzz::shape(f, &[], buffer);
        let positions = output.glyph_positions();
        let infos = output.glyph_infos();
        let mut glyphs = Vec::with_capacity(output.len());
        let mut width = 0.0;
        for i in 0..output.len() {
            let pos = positions[i];
            let start = infos[i].cluster as usize;
            // The cluster's end: the next different cluster in logical order.
            let end = if ltr {
                infos[i + 1..].iter().map(|g| g.cluster as usize).find(|&c| c != start).unwrap_or(text.len())
            } else {
                infos[..i].iter().rev().map(|g| g.cluster as usize).find(|&c| c != start).unwrap_or(text.len())
            };
            let advance = pos.x_advance as f32 / upem;
            width += advance * size;
            glyphs.push(KrillaGlyph::new(
                GlyphId::new(infos[i].glyph_id),
                advance,
                pos.x_offset as f32 / upem,
                pos.y_offset as f32 / upem,
                pos.y_advance as f32 / upem,
                start..end.max(start),
                None,
            ));
        }
        (glyphs, width)
    }
}

// ---------------------------------------------------------------------------
// Layout model
// ---------------------------------------------------------------------------

/// How a piece of text is drawn.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    underline: bool,
    colour: Option<[u8; 3]>,
    highlight: Option<[u8; 3]>,
}

/// A piece of one line drawn with one font.
#[derive(Clone)]
struct Seg {
    font: usize,
    size: f32,
    rise: f32,
    look: Look,
    text: String,
    glyphs: Vec<KrillaGlyph>,
    width: f32,
}

/// A word with the spaces after it: lines break only between atoms.
#[derive(Clone, Default)]
struct Atom {
    segs: Vec<Seg>,
    width: f32,
    trailing: f32,
    lang: Option<String>,
    line_break: bool,
    /// Part of this equation (its key in `Layout::formulas`).
    formula: Option<usize>,
    /// Part of this link (its key in `Layout::links`).
    link: Option<usize>,
}

struct TextStyle {
    size: f32,
    bold: bool,
    italic: bool,
    mono: bool,
}

/// One drawing operation on a page.
enum Op {
    Glyphs { x: f32, y: f32, seg: Seg },
    Rect { rect: Rect, filled: bool },
    Image { image: Image, rect: Rect },
    Highlight { rect: Rect, colour: [u8; 3] },
}

/// Content marked with one tag: a line of text (Span), an image (Other) or
/// decoration (Artifact). `id` ties it to its place in the tag tree.
struct Marked {
    kind: MarkKind,
    ops: Vec<Op>,
    id: Option<usize>,
}

enum MarkKind {
    Span(Option<String>),
    Other,
    Artifact(ArtifactType),
}

/// The tag tree as built during layout: content is referred to by id until
/// rendering gives each piece its krilla identifier.
enum Node {
    Group(TagKind, Vec<Node>),
    Content(usize),
    /// The clickable area over the content with this id.
    Annotation(usize),
}

/// One line's piece of a link: where it leads, its words, and its area.
struct LinkPiece {
    key: usize,
    url: String,
    label: String,
    page: usize,
    rect: Rect,
}

struct Layout<'a> {
    shaper: Shaper<'a>,
    page_w: f32,
    page_h: f32,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    pages: Vec<Vec<Marked>>,
    y: f32,
    next_id: usize,
    outline: Vec<(i32, String, usize, f32)>,
    /// Where each bookmark is: (name, page, y), for the outline.
    bookmarks: Vec<(String, usize, f32)>,
    report: TaggedPdfReport,
    /// The document page being laid out, and the one each PDF page shows.
    doc_page: usize,
    page_doc: Vec<usize>,
    /// Laying out a header or footer: marked as this artifact, into this
    /// page, with no page breaks.
    artifact: Option<(ArtifactType, usize)>,
    /// Content that is (part of) an equation: content id -> (equation key,
    /// its words). Such content is tagged as a Formula with those words as
    /// its alternative text, as PDF/UA requires.
    formulas: HashMap<usize, (usize, String)>,
    next_formula: usize,
    /// Content that is (part of) a link, by content id.
    links: HashMap<usize, LinkPiece>,
    next_link: usize,
}

const BODY_SIZE: f32 = 11.0;

fn heading_size(level: i32) -> f32 {
    match level {
        1 => 22.0,
        2 => 18.0,
        3 => 15.0,
        4 => 13.0,
        _ => 12.0,
    }
}

fn plain_text(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lang_of(b: &Block) -> Option<String> {
    b.lang.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string)
}

/// A tag with the block's language, when it has one of its own.
fn with_lang(kind: impl Into<TagKind>, lang: Option<String>) -> TagKind {
    let kind: TagKind = kind.into();
    if lang.is_some() { kind.with_lang(lang) } else { kind }
}

/// Where each cell of a table goes in its grid: the number of columns, and per
/// row (cell number, first column, columns covered). A cell merged down leaves
/// its columns out of the rows below; ragged rows are filled with empty cells.
fn table_grid(b: &Block, rows: &[Vec<Vec<Block>>]) -> (usize, Vec<Vec<(usize, usize, usize)>>) {
    let mut columns = 1usize;
    for pass in 0..2 {
        let mut covered: Vec<usize> = vec![0; columns];
        let mut all = Vec::with_capacity(rows.len());
        let mut widest = 1usize;
        for (r, row) in rows.iter().enumerate() {
            let (mut col, mut j) = (0usize, 0usize);
            let mut placed = Vec::new();
            loop {
                if col < covered.len() && covered[col] > 0 {
                    covered[col] -= 1;
                    col += 1;
                } else if j < row.len() {
                    let props = b.cell_props(r, j);
                    let span = (props.col_span.max(1) as usize).min(if pass == 1 { columns - col.min(columns - 1) } else { usize::MAX });
                    if covered.len() < col + span {
                        covered.resize(col + span, 0);
                    }
                    if props.row_span > 1 {
                        for slot in &mut covered[col..col + span] {
                            *slot = props.row_span as usize - 1;
                        }
                    }
                    placed.push((j, col, span));
                    col += span;
                    j += 1;
                } else if pass == 1 && col < columns {
                    placed.push((usize::MAX, col, 1)); // a missing cell: empty
                    col += 1;
                } else {
                    break;
                }
            }
            for slot in covered.iter_mut().skip(col) {
                *slot = slot.saturating_sub(1);
            }
            widest = widest.max(col);
            all.push(placed);
        }
        if pass == 0 {
            columns = widest.max(covered.len()).max(1);
        } else {
            return (columns, all);
        }
    }
    unreachable!()
}

/// Right-to-left when the block says so or its first strong letter is
/// Hebrew, Arabic, Syriac, Thaana or N'Ko.
fn is_rtl(b: &Block, text: &str) -> bool {
    match b.direction.as_deref() {
        Some("rtl") => true,
        Some("ltr") => false,
        _ => text.chars().find(|c| c.is_alphabetic()).is_some_and(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)),
    }
}

impl<'a> Layout<'a> {
    fn content_width(&self) -> f32 {
        self.page_w - self.left - self.right
    }

    fn new_page(&mut self) {
        self.pages.push(Vec::new());
        self.page_doc.push(self.doc_page);
        self.y = self.top;
    }

    /// Starts a new page unless `height` still fits (or the page is empty).
    fn ensure(&mut self, height: f32) {
        if self.artifact.is_some() {
            return;
        }
        if self.y + height > self.page_h - self.bottom && self.y > self.top + 0.5 {
            self.new_page();
        }
    }

    fn page_index(&self) -> usize {
        self.pages.len() - 1
    }

    fn mark(&mut self, kind: MarkKind, ops: Vec<Op>, tagged: bool) -> Option<usize> {
        if let Some((artifact, page)) = self.artifact {
            let kind = match kind {
                MarkKind::Span(_) => MarkKind::Artifact(artifact),
                other => other,
            };
            self.pages[page].push(Marked { kind, ops, id: None });
            return None;
        }
        let id = tagged.then(|| {
            self.next_id += 1;
            self.next_id
        });
        self.pages.last_mut().unwrap().push(Marked { kind, ops, id });
        id
    }

    /// Splits runs into atoms (a word and its following spaces), each
    /// shaped in the run's style, with font fallback per character.
    fn atoms(&self, runs: &[Run], style: &TextStyle, formula_of_run: &[Option<usize>], link_of_run: &[Option<usize>]) -> Vec<Atom> {
        let mut atoms: Vec<Atom> = Vec::new();
        let mut open = false; // the last atom has no trailing space yet: a new run continues its word
        let mut last_formula = None;
        let mut last_link = None;
        for (ri, run) in runs.iter().enumerate() {
            if run.text.is_empty() {
                continue;
            }
            // An equation starts and ends atoms of its own.
            let formula = formula_of_run.get(ri).copied().flatten();
            if formula != last_formula {
                open = false;
            }
            last_formula = formula;
            // So does a link.
            let link = link_of_run.get(ri).copied().flatten();
            if link != last_link {
                open = false;
            }
            last_link = link;
            let colour = run.colour.as_deref().and_then(rgb_of).or(link.map(|_| LINK_BLUE));
            let look = Look { underline: run.underline || link.is_some(), colour, highlight: run.highlight.as_deref().and_then(rgb_of) };
            let bold = style.bold || run.bold;
            let italic = style.italic || run.italic;
            let primary = if style.mono {
                MONO
            } else {
                match (bold, italic) {
                    (true, true) => BOLD_ITALIC,
                    (true, false) => BOLD,
                    (false, true) => ITALIC,
                    _ => REGULAR,
                }
            };
            let base = if style.size != BODY_SIZE { style.size } else { run.font_size.map_or(BODY_SIZE, |hp| (hp as f32 / 2.0).clamp(6.0, 48.0)) };
            let (size, rise) = if run.superscript || run.note_ref.is_some() {
                (base * 0.65, base * 0.35)
            } else if run.subscript {
                (base * 0.65, -base * 0.15)
            } else {
                (base, 0.0)
            };
            let lang = run.lang.as_deref().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
            // Tokens: word + following whitespace; '\n' forces a line break.
            let mut tokens: Vec<(String, bool)> = Vec::new();
            let mut cur = String::new();
            let mut in_space = false;
            for c in run.text.chars() {
                if c == '\n' {
                    tokens.push((std::mem::take(&mut cur), true));
                    in_space = false;
                    continue;
                }
                let space = c.is_whitespace();
                if !space && in_space {
                    tokens.push((std::mem::take(&mut cur), false));
                }
                in_space = space;
                cur.push(if c == '\t' { ' ' } else { c });
            }
            if !cur.is_empty() {
                tokens.push((cur, false));
            }
            for (token, line_break) in tokens {
                let mut segs: Vec<Seg> = Vec::new();
                let mut piece = String::new();
                let mut piece_font = usize::MAX;
                for c in token.chars() {
                    let f = self.shaper.font_for(primary, c);
                    if f != piece_font && !piece.is_empty() {
                        segs.push(self.seg(piece_font, size, rise, look, std::mem::take(&mut piece)));
                    }
                    piece_font = f;
                    piece.push(c);
                }
                if !piece.is_empty() {
                    segs.push(self.seg(piece_font, size, rise, look, piece));
                }
                let trailing: f32 = segs.last().map_or(0.0, |s| trailing_width(s));
                let width: f32 = segs.iter().map(|s| s.width).sum();
                let ends_in_space = token.ends_with(char::is_whitespace);
                if open && !atoms.is_empty() && !segs.is_empty() {
                    let last = atoms.last_mut().unwrap();
                    last.width += width;
                    last.trailing = trailing;
                    last.segs.extend(segs);
                    last.line_break |= line_break;
                } else if !segs.is_empty() || line_break {
                    atoms.push(Atom { segs, width, trailing, lang: lang.clone(), line_break, formula, link });
                }
                open = !ends_in_space && !line_break && !token.is_empty();
            }
        }
        atoms
    }

    fn seg(&self, font: usize, size: f32, rise: f32, look: Look, text: String) -> Seg {
        let (glyphs, width) = self.shaper.shape(font, &text, size);
        Seg { font, size, rise, look, text, glyphs, width }
    }

    /// Splits an atom wider than `width` (a long URL) into pieces that fit.
    fn split_atom(&self, atom: Atom, width: f32) -> Vec<Atom> {
        let mut out = Vec::new();
        let mut cur = Atom { lang: atom.lang.clone(), formula: atom.formula, link: atom.link, ..Default::default() };
        for seg in atom.segs {
            let mut piece = String::new();
            for c in seg.text.chars() {
                let mut trial = piece.clone();
                trial.push(c);
                let (_, w) = self.shaper.shape(seg.font, &trial, seg.size);
                if cur.width + w > width && !(piece.is_empty() && cur.segs.is_empty()) {
                    if !piece.is_empty() {
                        let s = self.seg(seg.font, seg.size, seg.rise, seg.look, std::mem::take(&mut piece));
                        cur.width += s.width;
                        cur.segs.push(s);
                    }
                    out.push(std::mem::replace(&mut cur, Atom { lang: atom.lang.clone(), formula: atom.formula, link: atom.link, ..Default::default() }));
                }
                piece.push(c);
            }
            if !piece.is_empty() {
                let s = self.seg(seg.font, seg.size, seg.rise, seg.look, piece);
                cur.width += s.width;
                cur.segs.push(s);
            }
        }
        cur.trailing = cur.segs.last().map_or(0.0, trailing_width);
        cur.line_break = atom.line_break;
        out.push(cur);
        out
    }

    /// Lays out text as lines between `indent_left` and `indent_right`;
    /// returns the content ids (one per line) and the first line's
    /// (page, baseline).
    fn text(&mut self, runs: &[Run], style: TextStyle, indent_left: f32, indent_right: f32, align: &str, rtl: bool, block_lang: Option<&str>) -> (Vec<usize>, Option<(usize, f32)>) {
        let width = (self.content_width() - indent_left - indent_right).max(40.0);
        // Each equation gets a key and its words (MathCAT's, else its text).
        let mut formula_words: HashMap<usize, String> = HashMap::new();
        let formula_of_run: Vec<Option<usize>> = runs
            .iter()
            .map(|r| {
                let mathml = r.math.as_deref()?;
                self.next_formula += 1;
                let words = crate::math::spoken(mathml).unwrap_or_else(|| r.text.trim().to_string());
                formula_words.insert(self.next_formula, words);
                Some(self.next_formula)
            })
            .collect();
        // Consecutive runs with one address are one link. Web, mail and phone addresses and
        // places in this document can be followed; others stay plain text.
        let mut link_info: HashMap<usize, (String, String)> = HashMap::new();
        let mut link_of_run: Vec<Option<usize>> = Vec::with_capacity(runs.len());
        for (i, r) in runs.iter().enumerate() {
            let url = r.link.as_deref().and_then(crate::safe_markup::safe_href).filter(|u| {
                let lower = u.to_ascii_lowercase();
                ["http:", "https:", "mailto:", "tel:", "#"].iter().any(|p| lower.starts_with(p))
            });
            let key = url.map(|url| {
                let same = i > 0 && runs[i - 1].link == r.link;
                let key = match link_of_run.last().copied().flatten().filter(|_| same) {
                    Some(key) => key,
                    None => {
                        self.next_link += 1;
                        self.next_link
                    }
                };
                link_info.entry(key).or_insert_with(|| (url, String::new())).1.push_str(&r.text);
                key
            });
            link_of_run.push(key);
        }
        let mut lines: Vec<Vec<Atom>> = vec![Vec::new()];
        let mut line_w = 0.0;
        for atom in self.atoms(runs, &style, &formula_of_run, &link_of_run) {
            let pieces = if atom.width - atom.trailing > width { self.split_atom(atom, width) } else { vec![atom] };
            for atom in pieces {
                let line = lines.last_mut().unwrap();
                if !line.is_empty() && line_w + atom.width - atom.trailing > width {
                    lines.push(Vec::new());
                    line_w = 0.0;
                }
                line_w += atom.width;
                let forced = atom.line_break;
                lines.last_mut().unwrap().push(atom);
                if forced {
                    lines.push(Vec::new());
                    line_w = 0.0;
                }
            }
        }
        let mut ids = Vec::new();
        let mut first = None;
        for line in lines {
            if line.iter().all(|a| a.segs.is_empty()) {
                continue;
            }
            let max_size = line.iter().flat_map(|a| &a.segs).map(|s| s.size + s.rise.max(0.0)).fold(style.size * 0.65, f32::max);
            let height = max_size * 1.3;
            self.ensure(height);
            let baseline = self.y + max_size * 1.0;
            let used: f32 = line.iter().map(|a| a.width).sum::<f32>() - line.last().map_or(0.0, |a| a.trailing);
            let mut x = self.left
                + indent_left
                + match (align, rtl) {
                    ("center", _) => (width - used) / 2.0,
                    ("right", _) | (_, true) => width - used,
                    _ => 0.0,
                };
            let mut ops = Vec::new();
            let mut underlines = Vec::new();
            // A line wholly in a language other than its paragraph's says so.
            let line_lang = line.first().and_then(|a| a.lang.clone()).filter(|l| line.iter().all(|a| a.lang.as_deref() == Some(l.as_str())) && Some(l.as_str()) != block_lang);
            if first.is_none() {
                first = Some((self.page_index(), baseline));
            }
            // The line is marked in pieces: an equation or a link is a piece of its own.
            let mut piece_formula: Option<usize> = None;
            let mut piece_link: Option<usize> = None;
            let mut piece_left = x;
            let order: Vec<&Atom> = if rtl { line.iter().rev().collect() } else { line.iter().collect() };
            for atom in order {
                if (atom.formula != piece_formula || atom.link != piece_link) && !ops.is_empty() {
                    if let Some(id) = self.mark(MarkKind::Span(line_lang.clone()), std::mem::take(&mut ops), true) {
                        ids.push(id);
                        if let Some(k) = piece_formula {
                            self.formulas.insert(id, (k, formula_words.get(&k).cloned().unwrap_or_default()));
                        }
                        self.link_area(id, piece_link, &link_info, piece_left, x, baseline, max_size);
                    }
                    piece_left = x;
                }
                if ops.is_empty() {
                    piece_left = x;
                }
                piece_formula = atom.formula;
                piece_link = atom.link;
                for seg in &atom.segs {
                    if seg.look.underline {
                        let w = seg.width - trailing_width(seg);
                        if let Some(r) = Rect::from_xywh(x, baseline + seg.size * 0.12, w.max(0.1), (seg.size * 0.05).max(0.5)) {
                            underlines.push(Op::Rect { rect: r, filled: true });
                        }
                    }
                    // Pieces in the same font one after another become one
                    // run of glyphs (text extraction reads it as one string).
                    let merged = match ops.last_mut() {
                        Some(Op::Glyphs { seg: prev, .. }) if prev.font == seg.font && prev.size == seg.size && prev.rise == seg.rise && prev.look == seg.look && seg.look.highlight.is_none() && !rtl => {
                            let shift = prev.text.len();
                            prev.text.push_str(&seg.text);
                            prev.glyphs.extend(seg.glyphs.iter().map(|g| {
                                let mut g = g.clone();
                                g.text_range = g.text_range.start + shift..g.text_range.end + shift;
                                g
                            }));
                            prev.width += seg.width;
                            true
                        }
                        _ => false,
                    };
                    if !merged {
                        if let Some(colour) = seg.look.highlight {
                            if let Some(rect) = Rect::from_xywh(x, baseline - seg.rise - seg.size * 0.85, seg.width.max(0.1), seg.size * 1.1) {
                                ops.push(Op::Highlight { rect, colour });
                            }
                        }
                        ops.push(Op::Glyphs { x, y: baseline - seg.rise, seg: seg.clone() });
                    }
                    x += seg.width;
                }
            }
            if let Some(id) = self.mark(MarkKind::Span(line_lang), ops, true) {
                ids.push(id);
                if let Some(k) = piece_formula {
                    self.formulas.insert(id, (k, formula_words.get(&k).cloned().unwrap_or_default()));
                }
                self.link_area(id, piece_link, &link_info, piece_left, x, baseline, max_size);
            }
            if !underlines.is_empty() {
                self.mark(MarkKind::Artifact(ArtifactType::Layout), underlines, false);
            }
            self.y += height;
        }
        // Bookmarks in this text: where its first line is.
        if let (None, Some((page, baseline))) = (self.artifact, first) {
            for name in runs.iter().filter_map(|r| r.bookmark.as_deref()).filter(|n| !n.is_empty()) {
                if !self.bookmarks.iter().any(|(b, _, _)| b == name) {
                    self.bookmarks.push((name.to_string(), page, (baseline - style.size).max(0.0)));
                }
            }
        }
        (ids, first)
    }
}

impl Layout<'_> {
    /// Remembers the clickable area of one line's piece of a link.
    #[allow(clippy::too_many_arguments)]
    fn link_area(&mut self, id: usize, link: Option<usize>, info: &HashMap<usize, (String, String)>, left: f32, right: f32, baseline: f32, size: f32) {
        let Some((key, (url, label))) = link.and_then(|k| info.get(&k).map(|i| (k, i))) else { return };
        let Some(rect) = Rect::from_xywh(left, baseline - size, (right - left).max(1.0), size * 1.25) else { return };
        let label = label.trim();
        let label = if label.is_empty() { url.clone() } else { label.to_string() };
        self.links.insert(id, LinkPiece { key, url: url.clone(), label, page: self.page_index(), rect });
    }

    /// Lays a header (`from_bottom` false: `distance` from the top edge) or
    /// footer (`distance` from the bottom edge, ending there) out on page
    /// `page`, as `artifact`.
    fn artifact_blocks(&mut self, blocks: &[Block], artifact: ArtifactType, page: usize, distance: f32, from_bottom: bool) {
        let saved_y = self.y;
        let run_all = |layout: &mut Self, start: f32| {
            layout.y = start;
            for b in blocks {
                let style = TextStyle { size: BODY_SIZE, bold: false, italic: false, mono: false };
                let align = if b.alignment.is_empty() { "left" } else { b.alignment.as_str() };
                layout.text(&b.runs, style, 0.0, 0.0, align, false, None);
            }
            layout.y - start
        };
        let start = if from_bottom {
            // Measure on a scratch page, then place it to end at the edge.
            self.pages.push(Vec::new());
            let scratch = self.pages.len() - 1;
            self.artifact = Some((artifact, scratch));
            let height = run_all(self, 0.0);
            self.pages.pop();
            self.page_h - distance - height
        } else {
            distance
        };
        self.artifact = Some((artifact, page));
        run_all(self, start);
        self.artifact = None;
        self.y = saved_y;
    }
}

/// The width of the whitespace at the end of a segment.
fn trailing_width(seg: &Seg) -> f32 {
    let mut w = 0.0;
    for g in seg.glyphs.iter().rev() {
        let t = seg.text.get(g.text_range.clone()).unwrap_or("");
        if !t.is_empty() && t.chars().all(char::is_whitespace) {
            w += g.x_advance * seg.size;
        } else {
            break;
        }
    }
    w
}

impl Layout<'_> {
    /// Content ids as tag-tree leaves; the pieces of one equation (it may
    /// run over lines) grouped in a Formula with its words as alt text.
    fn leaves(&self, ids: Vec<usize>) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        let mut last_formula = None;
        let mut last_link = None;
        for id in ids {
            if let Some(link) = self.links.get(&id) {
                // A Link element holds the words and the clickable area over them.
                let kids = [Node::Content(id), Node::Annotation(id)];
                match out.last_mut() {
                    Some(Node::Group(_, group)) if last_link == Some(link.key) => group.extend(kids),
                    _ => out.push(Node::Group(Tag::Link.into(), kids.into())),
                }
                last_link = Some(link.key);
                last_formula = None;
                continue;
            }
            last_link = None;
            match self.formulas.get(&id) {
                Some((key, words)) => {
                    if last_formula == Some(*key) {
                        if let Some(Node::Group(_, kids)) = out.last_mut() {
                            kids.push(Node::Content(id));
                            continue;
                        }
                    }
                    out.push(Node::Group(Tag::Formula(Some(words.clone())).into(), vec![Node::Content(id)]));
                    last_formula = Some(*key);
                }
                None => {
                    out.push(Node::Content(id));
                    last_formula = None;
                }
            }
        }
        out
    }
}

/// A picture krilla can embed: PNG, JPEG, GIF and WebP as they are, anything
/// `image` reads (BMP, TIFF...) converted to PNG.
fn decode_image(bytes: &[u8]) -> Option<Image> {
    let data = |b: Vec<u8>| -> krilla::Data { Arc::new(b).into() };
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Image::from_png(data(bytes.to_vec()), true).ok();
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return Image::from_jpeg(data(bytes.to_vec()), true).ok();
    }
    if bytes.starts_with(b"GIF8") {
        return Image::from_gif(data(bytes.to_vec()), true).ok();
    }
    if bytes.len() > 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Image::from_webp(data(bytes.to_vec()), true).ok();
    }
    let img = image::load_from_memory(bytes).ok()?;
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Image::from_png(data(png), true).ok()
}

// ---------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------

impl Layout<'_> {
    fn block(&mut self, doc: &Document, b: &Block, out: &mut Vec<Node>) {
        let lang = lang_of(b);
        let text = plain_text(&b.runs);
        let rtl = is_rtl(b, &text);
        match b.block_kind {
            BlockType::Heading => {
                let level = b.level.clamp(1, 6);
                let size = heading_size(level);
                self.y += size * 0.6;
                self.ensure(size * 3.0); // keep a heading with what follows
                let (ids, first) = self.text(&b.runs, TextStyle { size, bold: true, italic: level == 6, mono: false }, 0.0, 0.0, &b.alignment, rtl, lang.as_deref());
                if !ids.is_empty() {
                    if let Some((page, baseline)) = first {
                        self.outline.push((level, text.clone(), page, (baseline - size).max(0.0)));
                    }
                    let tag = Tag::Hn(NonZeroU16::new(level as u16).unwrap(), Some(text));
                    out.push(Node::Group(with_lang(tag, lang), self.leaves(ids)));
                }
                self.y += size * 0.3;
            }
            BlockType::Quote => {
                let (ids, _) = self.text(&b.runs, TextStyle { size: BODY_SIZE, bold: false, italic: true, mono: false }, 24.0, 24.0, &b.alignment, rtl, lang.as_deref());
                if !ids.is_empty() {
                    let p = Node::Group(Tag::P.into(), self.leaves(ids));
                    out.push(Node::Group(with_lang(Tag::BlockQuote, lang), vec![p]));
                }
                self.y += 6.0;
            }
            BlockType::Code => {
                let (ids, _) = self.text(&b.runs, TextStyle { size: 9.5, bold: false, italic: false, mono: true }, 12.0, 0.0, "left", false, lang.as_deref());
                if !ids.is_empty() {
                    let code = Node::Group(Tag::Code.into(), self.leaves(ids));
                    out.push(Node::Group(with_lang(Tag::P, lang), vec![code]));
                }
                self.y += 6.0;
            }
            BlockType::Image => self.image(doc, b.image_path.as_deref(), b.image_alt.as_deref(), b.image_width, b.image_height, lang, out),
            BlockType::Table => self.table(doc, b, out),
            BlockType::Break => self.new_page(),
            // List items are grouped by the caller.
            BlockType::List | BlockType::Paragraph => {
                if text.is_empty() {
                    self.y += BODY_SIZE * 0.6;
                    return;
                }
                let indent = (b.indent_left.max(0) as f32 / 20.0).min(self.content_width() / 2.0);
                let (ids, _) = self.text(&b.runs, TextStyle { size: BODY_SIZE, bold: false, italic: false, mono: false }, indent, 0.0, &b.alignment, rtl, lang.as_deref());
                if !ids.is_empty() {
                    out.push(Node::Group(with_lang(Tag::P, lang), self.leaves(ids)));
                }
                self.y += 6.0;
            }
        }
    }

    /// One list (consecutive list items): L > LI > (Lbl, LBody).
    fn list(&mut self, items: &[&Block], out: &mut Vec<Node>) {
        let ordered = items[0].is_ordered;
        let mut number = items[0].list_start.max(1);
        let mut lis = Vec::new();
        for b in items {
            let lang = lang_of(b);
            let text = plain_text(&b.runs);
            let rtl = is_rtl(b, &text);
            let (ids, first) = self.text(&b.runs, TextStyle { size: BODY_SIZE, bold: false, italic: false, mono: false }, 22.0, 0.0, &b.alignment, rtl, lang.as_deref());
            if ids.is_empty() {
                continue;
            }
            let label = if ordered { format!("{number}.") } else { "\u{2022}".to_string() };
            number += 1;
            let mut li = Vec::new();
            if let Some((page, baseline)) = first {
                // The label on the first line's baseline, in the margin.
                let atoms = self.atoms(&[Run { text: label, ..Default::default() }], &TextStyle { size: BODY_SIZE, bold: false, italic: false, mono: false }, &[], &[]);
                let ops: Vec<Op> = atoms
                    .into_iter()
                    .flat_map(|a| a.segs)
                    .scan(self.left + 6.0, |x, seg| {
                        let op = Op::Glyphs { x: *x, y: baseline, seg: seg.clone() };
                        *x += seg.width;
                        Some(op)
                    })
                    .collect();
                self.next_id += 1;
                let id = self.next_id;
                self.pages[page].push(Marked { kind: MarkKind::Span(None), ops, id: Some(id) });
                li.push(Node::Group(Tag::Lbl.into(), vec![Node::Content(id)]));
            }
            li.push(Node::Group(Tag::LBody.into(), self.leaves(ids)));
            lis.push(Node::Group(with_lang(Tag::LI, lang), li));
            self.y += 3.0;
        }
        if !lis.is_empty() {
            let numbering = if ordered { ListNumbering::Decimal } else { ListNumbering::Disc };
            out.push(Node::Group(Tag::L(numbering).into(), lis));
        }
        self.y += 4.0;
    }

    #[allow(clippy::too_many_arguments)]
    fn image(&mut self, doc: &Document, path: Option<&str>, alt: Option<&str>, w: Option<i32>, h: Option<i32>, lang: Option<String>, out: &mut Vec<Node>) {
        let Some(image) = path.and_then(|p| doc.image_data.get(p)).and_then(|bytes| decode_image(bytes)) else {
            self.report.images_skipped += 1;
            return;
        };
        let (px_w, px_h) = image.size();
        // Size: the document's (pixels at 96 dpi), else the picture's, fitted
        // to the text width and the page height.
        let mut width = w.filter(|v| *v > 0).map_or(px_w as f32 * 0.75, |v| v as f32 * 0.75);
        let mut height = h.filter(|v| *v > 0).map_or(width * px_h as f32 / px_w.max(1) as f32, |v| v as f32 * 0.75);
        let max_w = self.content_width();
        let max_h = self.page_h - self.top - self.bottom;
        let scale = (max_w / width).min(max_h / height).min(1.0);
        width *= scale;
        height *= scale;
        self.ensure(height);
        let Some(rect) = Rect::from_xywh(self.left, self.y, width.max(1.0), height.max(1.0)) else { return };
        // `alt=""` is how a picture is marked decorative: it goes in as an artifact, which a
        // screen reader skips, instead of as a figure that says "Image without a description".
        if alt.is_some_and(|a| a.trim().is_empty()) {
            self.pages.last_mut().unwrap().push(Marked { kind: MarkKind::Artifact(ArtifactType::Other), ops: vec![Op::Image { image, rect }], id: None });
            self.y += height + 8.0;
            self.report.images_decorative += 1;
            return;
        }
        let alt = alt.map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).unwrap_or_else(|| {
            self.report.images_without_alt += 1;
            "Image without a description".to_string()
        });
        if let Some(id) = self.mark(MarkKind::Other, vec![Op::Image { image, rect }], true) {
            out.push(Node::Group(with_lang(Tag::Figure(Some(alt)), lang), vec![Node::Content(id)]));
        }
        self.y += height + 8.0;
    }

    /// Table > TR > TH/TD. The first row is the header row (its cells are
    /// column headers) when the table has more than one row.
    fn table(&mut self, doc: &Document, b: &Block, out: &mut Vec<Node>) {
        let Some(rows) = b.table_rows.as_ref().filter(|r| !r.is_empty()) else { return };
        let (columns, placements) = table_grid(b, rows);
        let col_w = self.content_width() / columns as f32;
        let pad = 4.0;
        let mut trs = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let header = if b.table_header_rows > 0 { (r as i32) < b.table_header_rows } else { r == 0 && rows.len() > 1 };
            // Measure: lay the row out where it is; if it ran past the page
            // end, move it to a new page and lay it out again.
            let start_page = self.page_index();
            let start_y = self.y;
            let saved_pages = self.pages[start_page].len();
            let saved_id = self.next_id;
            let mut attempt = 0;
            let (cells, row_bottom) = loop {
                let mut cells = Vec::new();
                let mut row_bottom = self.y;
                let top = self.y;
                for &(j, c, span) in &placements[r] {
                    let cell_blocks: &[Block] = row.get(j).map(Vec::as_slice).unwrap_or(&[]);
                    self.y = top + pad;
                    let mut nodes = Vec::new();
                    let saved_left = self.left;
                    let saved_right = self.right;
                    self.left = saved_left + c as f32 * col_w + pad;
                    self.right = self.page_w - (saved_left + (c + span) as f32 * col_w) + pad;
                    for cb in cell_blocks {
                        let lang = lang_of(cb);
                        let text = plain_text(&cb.runs);
                        if cb.block_kind == BlockType::Image {
                            self.image(doc, cb.image_path.as_deref(), cb.image_alt.as_deref(), cb.image_width, cb.image_height, lang, &mut nodes);
                            continue;
                        }
                        if text.is_empty() {
                            continue;
                        }
                        let rtl = is_rtl(cb, &text);
                        let (ids, _) = self.text(&cb.runs, TextStyle { size: 10.0, bold: header, italic: false, mono: false }, 0.0, 0.0, &cb.alignment, rtl, lang.as_deref());
                        if !ids.is_empty() {
                            nodes.push(Node::Group(with_lang(Tag::P, lang), self.leaves(ids)));
                        }
                    }
                    self.left = saved_left;
                    self.right = saved_right;
                    row_bottom = row_bottom.max(self.y + pad);
                    cells.push(nodes);
                }
                let moved_page = self.page_index() != start_page;
                if (moved_page || row_bottom > self.page_h - self.bottom) && attempt == 0 && start_y > self.top + 0.5 {
                    // Undo and retry on a fresh page.
                    self.pages.truncate(start_page + 1);
                    self.pages[start_page].truncate(saved_pages);
                    self.next_id = saved_id;
                    self.new_page();
                    attempt += 1;
                    continue;
                }
                break (cells, row_bottom);
            };
            let top = if attempt > 0 { self.top } else { start_y };
            let height = row_bottom - top;
            // Cell borders: decoration.
            let borders: Vec<Op> = placements[r]
                .iter()
                .filter_map(|&(_, c, span)| Rect::from_xywh(self.left + c as f32 * col_w, top, col_w * span as f32, height.max(1.0)))
                .map(|rect| Op::Rect { rect, filled: false })
                .collect();
            self.mark(MarkKind::Artifact(ArtifactType::Layout), borders, false);
            self.y = row_bottom;
            let tds: Vec<Node> = cells
                .into_iter()
                .zip(&placements[r])
                .map(|(nodes, &(j, c, span))| {
                    // Merged cells say how far they reach; with the first column
                    // as the rows' headers, its body cells are row headers.
                    let props = b.cell_props(r, j);
                    let col_span = NonZeroU32::new((props.col_span.max(1) as u32).min(span as u32));
                    let row_span = NonZeroU32::new(props.row_span.max(1) as u32);
                    let kind: TagKind = if header {
                        Tag::TH(TableHeaderScope::Column).with_col_span(col_span).with_row_span(row_span).into()
                    } else if c == 0 && b.table_first_column_header {
                        Tag::TH(TableHeaderScope::Row).with_col_span(col_span).with_row_span(row_span).into()
                    } else {
                        Tag::TD.with_col_span(col_span).with_row_span(row_span).into()
                    };
                    Node::Group(kind, nodes)
                })
                .collect();
            trs.push(Node::Group(Tag::TR.into(), tds));
        }
        // The title and description are the table's summary (its alternative text).
        let summary = match (b.table_title.as_deref().map(str::trim).filter(|t| !t.is_empty()), b.table_description.as_deref().map(str::trim).filter(|t| !t.is_empty())) {
            (Some(t), Some(d)) => Some(format!("{t}. {d}")),
            (Some(t), None) => Some(t.to_string()),
            (None, Some(d)) => Some(d.to_string()),
            (None, None) => None,
        };
        let table_tag = if summary.is_some() { Tag::Table.with_summary(summary) } else { Tag::Table };
        out.push(Node::Group(with_lang(table_tag, lang_of(b)), trs));
        self.y += 8.0;
    }
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/// Exports `doc` as a tagged PDF/UA-1 file with the Windows fonts.
pub fn export_tagged_pdf(doc: &Document) -> Result<(Vec<u8>, TaggedPdfReport), String> {
    let fonts = PdfFonts::system()?;
    export_tagged_pdf_with(doc, &fonts)
}

pub fn export_tagged_pdf_with(doc: &Document, fonts: &PdfFonts) -> Result<(Vec<u8>, TaggedPdfReport), String> {
    export_tagged_pdf_inner(doc, fonts, "")
}

/// [`export_tagged_pdf`], with the date that headers' and footers' {DATE}
/// field shows.
pub fn export_tagged_pdf_dated(doc: &Document, date: &str) -> Result<(Vec<u8>, TaggedPdfReport), String> {
    let fonts = PdfFonts::system()?;
    export_tagged_pdf_inner(doc, &fonts, date)
}

/// The document with each comment's number ("[1]", superscript) after its
/// commented text, matching the Comments section at the end.
fn with_comment_markers(doc: &Document) -> Document {
    let numbers: HashMap<String, usize> =
        crate::html::numbered_comments(doc, &doc.pages).into_iter().map(|(n, c)| (c.id.clone(), n)).collect();
    let mut out = doc.clone();
    let mut placed: std::collections::HashSet<String> = std::collections::HashSet::new();
    // From the end, so the first run met of each comment is its last.
    fn mark(blocks: &mut [Block], numbers: &HashMap<String, usize>, placed: &mut std::collections::HashSet<String>) {
        for b in blocks.iter_mut().rev() {
            if let Some(rows) = b.table_rows.as_mut() {
                for row in rows.iter_mut().rev() {
                    for cell in row.iter_mut().rev() {
                        mark(cell, numbers, placed);
                    }
                }
            }
            let mut i = b.runs.len();
            while i > 0 {
                i -= 1;
                let Some(id) = b.runs[i].comment_id.clone() else { continue };
                let Some(n) = numbers.get(&id) else { continue };
                if placed.insert(id) {
                    b.runs.insert(i + 1, Run { text: format!("[{n}]"), superscript: true, ..Default::default() });
                }
            }
        }
    }
    for page in out.pages.iter_mut().rev() {
        mark(&mut page.blocks, &numbers, &mut placed);
    }
    out
}

fn export_tagged_pdf_inner(doc: &Document, fonts: &PdfFonts, date: &str) -> Result<(Vec<u8>, TaggedPdfReport), String> {
    let marked;
    let doc = if doc.comments.is_empty() {
        doc
    } else {
        marked = with_comment_markers(doc);
        &marked
    };
    let pl = &doc.page_layout;
    let twips = |v: i32, default: f32| if v > 0 { v as f32 / 20.0 } else { default };
    let (mut page_w, mut page_h) = (twips(pl.width, 595.28), twips(pl.height, 841.89));
    if pl.landscape && page_w < page_h {
        std::mem::swap(&mut page_w, &mut page_h);
    }
    let mut layout = Layout {
        shaper: Shaper::new(fonts)?,
        page_w,
        page_h,
        left: twips(pl.margin_left, 72.0),
        right: twips(pl.margin_right, 72.0),
        top: twips(pl.margin_top, 72.0),
        bottom: twips(pl.margin_bottom, 72.0),
        pages: Vec::new(),
        y: 0.0,
        next_id: 0,
        outline: Vec::new(),
        bookmarks: Vec::new(),
        report: TaggedPdfReport::default(),
        doc_page: 0,
        page_doc: Vec::new(),
        artifact: None,
        formulas: HashMap::new(),
        next_formula: 0,
        links: HashMap::new(),
        next_link: 0,
    };
    if layout.content_width() < 72.0 || layout.page_h - layout.top - layout.bottom < 72.0 {
        layout.left = 72.0;
        layout.right = 72.0;
        layout.top = 72.0;
        layout.bottom = 72.0;
    }
    layout.new_page();

    let mut nodes: Vec<Node> = Vec::new();
    for (pi, page) in doc.pages.iter().enumerate() {
        // Each page of the document starts a new PDF page.
        layout.doc_page = pi;
        if pi > 0 && layout.pages.last().is_some_and(|p| !p.is_empty()) {
            layout.new_page();
        } else if let Some(last) = layout.page_doc.last_mut() {
            *last = pi;
        }
        let blocks = &page.blocks;
        let mut i = 0;
        while i < blocks.len() {
            if blocks[i].block_kind == BlockType::List {
                let ordered = blocks[i].is_ordered;
                let mut j = i;
                while j < blocks.len() && blocks[j].block_kind == BlockType::List && blocks[j].is_ordered == ordered {
                    j += 1;
                }
                let items: Vec<&Block> = blocks[i..j].iter().collect();
                layout.list(&items, &mut nodes);
                i = j;
            } else {
                layout.block(doc, &blocks[i], &mut nodes);
                i += 1;
            }
        }
    }
    // Footnotes and endnotes at the end, numbered as in the text.
    if !doc.notes.is_empty() {
        layout.y += 12.0;
        layout.ensure(60.0);
        let heading = Block { block_kind: BlockType::Heading, level: 2, runs: vec![Run { text: "Notes".to_string(), ..Default::default() }], alignment: "left".to_string(), ..Default::default() };
        layout.block(doc, &heading, &mut nodes);
        for (n, note) in doc.notes.iter().enumerate() {
            let mut runs = vec![Run { text: format!("{}. ", n + 1), bold: true, ..Default::default() }];
            runs.extend(note.runs.iter().cloned());
            let (ids, _) = layout.text(&runs, TextStyle { size: 10.0, bold: false, italic: false, mono: false }, 0.0, 0.0, "left", false, None);
            if !ids.is_empty() {
                nodes.push(Node::Group(Tag::Note.into(), vec![Node::Group(Tag::P.into(), layout.leaves(ids))]));
            }
            layout.y += 4.0;
        }
    }
    // Comments at the end, numbered as in the text.
    let comments = crate::html::numbered_comments(doc, &doc.pages);
    if !comments.is_empty() {
        layout.y += 12.0;
        layout.ensure(60.0);
        let heading = Block { block_kind: BlockType::Heading, level: 2, runs: vec![Run { text: "Comments".to_string(), ..Default::default() }], alignment: "left".to_string(), ..Default::default() };
        layout.block(doc, &heading, &mut nodes);
        for (n, c) in comments {
            let who = if c.author.is_empty() { "Comment".to_string() } else { format!("Comment by {}", c.author) };
            let state = if c.resolved { " (resolved)" } else { "" };
            let runs = vec![
                Run { text: format!("{n}. "), bold: true, ..Default::default() },
                Run { text: format!("{who}{state}: "), bold: true, ..Default::default() },
                Run { text: c.text.replace('\n', " "), ..Default::default() },
            ];
            let (ids, _) = layout.text(&runs, TextStyle { size: 10.0, bold: false, italic: false, mono: false }, 0.0, 0.0, "left", false, None);
            if !ids.is_empty() {
                nodes.push(Node::Group(Tag::Note.into(), vec![Node::Group(Tag::P.into(), layout.leaves(ids))]));
            }
            layout.y += 4.0;
        }
    }
    if layout.pages.len() > 1 && layout.pages.last().is_some_and(Vec::is_empty) {
        layout.pages.pop();
    }

    // Headers and footers (or, without any, a page number), as artifacts.
    let total = layout.pages.len();
    if doc.has_headers_footers() {
        let title = doc.metadata.title.clone();
        for p in 0..total {
            let doc_page = layout.page_doc.get(p).copied().unwrap_or(0);
            let (header, footer) = doc.header_footer_for(doc_page, p + 1);
            let header = crate::dom::fill_header_fields(header, p + 1, total, date, &title);
            let footer = crate::dom::fill_header_fields(footer, p + 1, total, date, &title);
            let hf = &doc.header_footer;
            if !header.is_empty() {
                layout.artifact_blocks(&header, ArtifactType::Header, p, (hf.header_distance as f32 / 20.0).max(0.0), false);
            }
            if !footer.is_empty() {
                layout.artifact_blocks(&footer, ArtifactType::Footer, p, (hf.footer_distance as f32 / 20.0).max(0.0), true);
            }
        }
    }
    for p in (0..total).filter(|_| !doc.has_headers_footers()) {
        let atoms = layout.atoms(&[Run { text: format!("{}", p + 1), ..Default::default() }], &TextStyle { size: 9.0, bold: false, italic: false, mono: false }, &[], &[]);
        let width: f32 = atoms.iter().map(|a| a.width).sum();
        let y = page_h - layout.bottom / 2.0;
        let mut x = (page_w - width) / 2.0;
        let ops = atoms
            .into_iter()
            .flat_map(|a| a.segs)
            .map(|seg| {
                let op = Op::Glyphs { x, y, seg: seg.clone() };
                x += seg.width;
                op
            })
            .collect();
        layout.pages[p].push(Marked { kind: MarkKind::Artifact(ArtifactType::PageNumber), ops, id: None });
    }
    layout.report.pages = total;

    // Render.
    let configuration = ConfigurationBuilder::new()
        .with_accessibility_validator(Accessibility::UA1)
        .finish()
        .map_err(|e| format!("PDF/UA configuration: {e:?}"))?;
    let settings = SerializeSettings { configuration, enable_tagging: true, ..Default::default() };
    let mut pdf = PdfDocument::new_with(settings);
    let mut identifiers: HashMap<usize, krilla::tagging::Identifier> = HashMap::new();
    let mut annotations: HashMap<usize, krilla::tagging::Identifier> = HashMap::new();
    for (page_number, page_marks) in layout.pages.iter().enumerate() {
        let mut page = pdf.start_page_with(PageSettings::from_wh(page_w, page_h).ok_or("bad page size")?);
        let mut surface = page.surface();
        surface.set_fill(Some(Fill { paint: rgb::Color::new(0, 0, 0).into(), ..Default::default() }));
        for marked in page_marks {
            let span;
            let tag = match &marked.kind {
                MarkKind::Span(lang) => {
                    span = SpanTag { lang: lang.as_deref(), ..SpanTag::empty() };
                    ContentTag::Span(span)
                }
                MarkKind::Other => ContentTag::Other,
                MarkKind::Artifact(kind) => ContentTag::Artifact(Artifact::new(*kind, None)),
            };
            let identifier = surface.start_tagged(tag);
            draw(&mut surface, fonts, &marked.ops);
            surface.end_tagged();
            if let Some(id) = marked.id {
                identifiers.insert(id, identifier);
            }
        }
        surface.finish();
        for marked in page_marks {
            let Some((id, link)) = marked.id.and_then(|id| layout.links.get(&id).map(|l| (id, l))) else { continue };
            debug_assert_eq!(link.page, page_number);
            let target = match link.url.strip_prefix('#') {
                Some(name) => match layout.bookmarks.iter().find(|(b, _, _)| b == name) {
                    Some((_, p, y)) => Target::Destination(XyzDestination::new(*p, Point::from_xy(0.0, *y)).into()),
                    None => continue,
                },
                None => Target::Action(LinkAction::new(link.url.clone()).into()),
            };
            let annotation = Annotation::new_link(LinkAnnotation::new(link.rect, target), Some(link.label.clone()));
            annotations.insert(id, page.add_tagged_annotation(annotation));
        }
        page.finish();
    }

    let mut tree = TagTree::new();
    for node in nodes {
        if let Some(n) = build_node(node, &mut identifiers, &mut annotations) {
            tree.push(n);
        }
    }
    pdf.set_tag_tree(tree);
    pdf.set_outline(build_outline(&layout.outline, &layout.bookmarks));

    let m = &doc.metadata;
    let title = if m.title.trim().is_empty() { "Untitled".to_string() } else { m.title.trim().to_string() };
    let mut metadata = Metadata::new().title(title).creator("ScanMaster".to_string());
    let lang = m.lang.trim();
    metadata = metadata.language(if lang.is_empty() { "en".to_string() } else { lang.to_string() });
    if !m.author.trim().is_empty() {
        metadata = metadata.authors(m.author.split([';', ',']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect());
    }
    if !m.subject.trim().is_empty() {
        metadata = metadata.description(m.subject.trim().to_string());
    }
    let keywords: Vec<String> = m.keywords.split([';', ',']).map(str::trim).filter(|k| !k.is_empty()).map(str::to_string).collect();
    if !keywords.is_empty() {
        metadata = metadata.keywords(keywords);
    }
    pdf.set_metadata(metadata);

    let bytes = pdf.finish().map_err(|e| format!("the tagged PDF could not be written: {e:?}"))?;
    Ok((bytes, layout.report))
}

const LINK_BLUE: [u8; 3] = [0x05, 0x63, 0xC1];

fn rgb_of(colour: &str) -> Option<[u8; 3]> {
    let h = colour.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn fill(colour: [u8; 3]) -> Fill {
    Fill { paint: rgb::Color::new(colour[0], colour[1], colour[2]).into(), ..Default::default() }
}

fn draw(surface: &mut Surface, fonts: &PdfFonts, ops: &[Op]) {
    for op in ops {
        match op {
            Op::Highlight { rect, colour } => {
                let mut pb = PathBuilder::new();
                pb.push_rect(*rect);
                let Some(path) = pb.finish() else { continue };
                surface.set_fill(Some(fill(*colour)));
                surface.draw_path(&path);
                surface.set_fill(Some(fill([0, 0, 0])));
            }
            Op::Glyphs { x, y, seg } => {
                surface.set_fill(Some(fill(seg.look.colour.unwrap_or([0, 0, 0]))));
                surface.draw_glyphs(Point::from_xy(*x, *y), &seg.glyphs, fonts.files[seg.font].font.clone(), &seg.text, seg.size, false);
                surface.set_fill(Some(fill([0, 0, 0])));
            }
            Op::Rect { rect, filled } => {
                let mut pb = PathBuilder::new();
                pb.push_rect(*rect);
                let Some(path) = pb.finish() else { continue };
                if *filled {
                    surface.draw_path(&path);
                } else {
                    surface.set_fill(None);
                    surface.set_stroke(Some(Stroke { paint: rgb::Color::new(120, 120, 120).into(), width: 0.5, ..Default::default() }));
                    surface.draw_path(&path);
                    surface.set_stroke(None);
                    surface.set_fill(Some(Fill { paint: rgb::Color::new(0, 0, 0).into(), ..Default::default() }));
                }
            }
            Op::Image { image, rect } => {
                surface.push_transform(&Transform::from_translate(rect.left(), rect.top()));
                if let Some(size) = Size::from_wh(rect.width(), rect.height()) {
                    surface.draw_image(image.clone(), size);
                }
                surface.pop();
            }
        }
    }
}

/// Turns the layout's tag tree into krilla's; groups left empty are dropped.
fn build_node(node: Node, ids: &mut HashMap<usize, krilla::tagging::Identifier>, annotations: &mut HashMap<usize, krilla::tagging::Identifier>) -> Option<krilla::tagging::Node> {
    match node {
        Node::Content(id) => ids.remove(&id).map(krilla::tagging::Node::from),
        Node::Annotation(id) => annotations.remove(&id).map(krilla::tagging::Node::from),
        Node::Group(kind, children) => {
            let children: Vec<krilla::tagging::Node> = children.into_iter().filter_map(|c| build_node(c, ids, annotations)).collect();
            (!children.is_empty()).then(|| TagGroup::with_children(kind, children).into())
        }
    }
}

/// Bookmarks from the headings, nested by level.
fn build_outline(headings: &[(i32, String, usize, f32)], bookmarks: &[(String, usize, f32)]) -> Outline {
    fn take(headings: &[(i32, String, usize, f32)], i: &mut usize, level: i32) -> Vec<OutlineNode> {
        let mut nodes = Vec::new();
        while *i < headings.len() && headings[*i].0 >= level {
            let (l, title, page, y) = &headings[*i];
            *i += 1;
            let mut node = OutlineNode::new(title.clone(), XyzDestination::new(*page, Point::from_xy(0.0, *y)));
            for child in take(headings, i, l + 1) {
                node.push_child(child);
            }
            nodes.push(node);
        }
        nodes
    }
    let mut outline = Outline::new();
    let mut i = 0;
    let top = headings.iter().map(|h| h.0).min().unwrap_or(1);
    while i < headings.len() {
        let before = i;
        for node in take(headings, &mut i, top) {
            outline.push_child(node);
        }
        if i == before {
            i += 1;
        }
    }
    // The document's bookmarks, in a group of their own.
    if let Some((_, page, y)) = bookmarks.first() {
        let mut group = OutlineNode::new("Bookmarks".to_string(), XyzDestination::new(*page, Point::from_xy(0.0, *y)));
        for (name, page, y) in bookmarks {
            group.push_child(OutlineNode::new(name.clone(), XyzDestination::new(*page, Point::from_xy(0.0, *y))));
        }
        outline.push_child(group);
    }
    outline
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{DocumentMetadata, Page};

    fn para(text: &str) -> Block {
        Block { block_kind: BlockType::Paragraph, alignment: "left".into(), runs: vec![Run { text: text.into(), ..Default::default() }], ..Default::default() }
    }

    fn sample() -> Document {
        let mut heading = para("Fruit report");
        heading.block_kind = BlockType::Heading;
        heading.level = 1;
        let mut fr = para("Bonjour tout le monde.");
        fr.lang = Some("fr".into());
        let mut item1 = para("Apples");
        item1.block_kind = BlockType::List;
        let mut item2 = para("Pears");
        item2.block_kind = BlockType::List;
        let cell = |t: &str| vec![para(t)];
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Fruit"), cell("Boxes")], vec![cell("Apples"), cell("30")]]),
            ..Default::default()
        };
        let long = para(&"A long paragraph that has to wrap over several lines of the page. ".repeat(30));
        Document {
            metadata: DocumentMetadata { title: "Fruit".into(), lang: "en".into(), ..Default::default() },
            pages: vec![Page { number: 1, blocks: vec![heading, para("Sales rose in March."), fr, item1, item2, table, long], ..Default::default() }],
            ..Default::default()
        }
    }

    fn fonts() -> Option<PdfFonts> {
        PdfFonts::system().ok()
    }

    #[test]
    fn headers_and_footers_follow_odd_even_first_and_own_pages() {
        let Some(fonts) = fonts() else { return };
        let runs = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], alignment: "center".into(), ..Default::default() }];
        let mut doc = Document { pages: (1..=4).map(|n| Page { blocks: vec![para(&format!("Body of page {n}"))], ..Default::default() }).collect(), ..Default::default() };
        doc.metadata.title = "Fruit".into();
        let hf = &mut doc.header_footer;
        hf.header = runs("Odd header {TITLE}");
        hf.even_header = runs("Even header");
        hf.first_header = runs("Title page header");
        hf.footer = runs("Page {PAGE} of {PAGES}");
        hf.even_footer = runs("Even {PAGE}");
        hf.different_even = true;
        hf.different_first = true;
        doc.pages[3].own_header_footer = true;
        doc.pages[3].header = runs("Own header");
        let (bytes, report) = export_tagged_pdf_inner(&doc, &fonts, "5 October 2026").expect("export");
        assert_eq!(report.pages, 4);
        let pdf = lopdf::Document::load_mem(&bytes).expect("reads back");
        let text = |n: u32| pdf.extract_text(&[n]).unwrap();
        assert!(text(1).contains("Title page header") && !text(1).contains("Page 1"), "first page: its own pair, no footer: {}", text(1));
        assert!(text(2).contains("Even header") && text(2).contains("Even 2"), "{}", text(2));
        assert!(text(3).contains("Odd header Fruit") && text(3).contains("Page 3 of 4"), "{}", text(3));
        assert!(text(4).contains("Own header") && !text(4).contains("Even"), "own header, no footer: {}", text(4));
        assert!(text(3).contains("Body of page 3"));
    }

    #[test]
    fn links_can_be_followed_and_are_tagged() {
        let Some(fonts) = fonts() else { return };
        let run = |t: &str, link: Option<&str>| Run { text: t.into(), link: link.map(str::to_string), ..Default::default() };
        let mut start = para("");
        start.runs = vec![run("See ", None), run("the ", Some("https://example.com/a")), Run { bold: true, ..run("site", Some("https://example.com/a")) }, run(", ", None), run("back", Some("#top")), run(" or ", None), run("run", Some("file:///c:/x.exe")), run(".", None)];
        let mut long = para("");
        long.runs = vec![run(&"a long link that wraps over lines ".repeat(8), Some("mailto:a@example.com"))];
        let mut top = para("");
        top.runs = vec![Run { text: "Top".into(), bookmark: Some("top".into()), ..Default::default() }];
        let doc = Document { metadata: DocumentMetadata { title: "Links".into(), lang: "en".into(), ..Default::default() }, pages: vec![Page { number: 1, blocks: vec![top, start, long], ..Default::default() }], ..Default::default() };
        let (bytes, _) = export_tagged_pdf_with(&doc, &fonts).expect("export (PDF/UA is validated)");
        if let Ok(path) = std::env::var("SCANMASTER_TAGGED_LINKS_OUT") {
            std::fs::write(path, &bytes).unwrap();
        }
        let pdf = lopdf::Document::load_mem(&bytes).expect("reads back");
        let dicts: Vec<&lopdf::Dictionary> = pdf.objects.values().filter_map(|o| o.as_dict().ok()).collect();
        let named = |d: &lopdf::Dictionary, key: &[u8], value: &[u8]| d.get(key).and_then(|v| v.as_name()).is_ok_and(|n| n == value);
        let annotations = dicts.iter().filter(|d| named(d, b"Subtype", b"Link")).count();
        assert!(annotations >= 4, "the site, back, and each line of the long link: {annotations}");
        let elements = dicts.iter().filter(|d| named(d, b"S", b"Link")).count();
        assert_eq!(elements, 3, "one Link element for each link; the file: address is plain text");
        let all = format!("{:?}", pdf.objects);
        assert!(all.contains("https://example.com/a") && all.contains("mailto:a@example.com") && !all.contains("x.exe"));
    }

    #[test]
    fn exports_a_tagged_pdf_ua_document() {
        let Some(fonts) = fonts() else { return };
        let (bytes, report) = export_tagged_pdf_with(&sample(), &fonts).expect("export");
        if let Ok(path) = std::env::var("SCANMASTER_TAGGED_PDF_OUT") {
            std::fs::write(path, &bytes).unwrap();
        }
        assert!(bytes.starts_with(b"%PDF-1.7"));
        assert_eq!(report.pages, 1);
        let doc = lopdf::Document::load_mem(&bytes).expect("reads back");
        let catalog = doc.catalog().unwrap();
        assert!(catalog.get(b"StructTreeRoot").is_ok(), "structure tree");
        assert!(catalog.get(b"MarkInfo").is_ok(), "marked");
        assert_eq!(catalog.get(b"Lang").and_then(|l| l.as_str()).ok(), Some(&b"en"[..]));
        let all = String::from_utf8_lossy(&bytes);
        assert!(all.contains("pdfuaid"), "PDF/UA identification in the XMP metadata");
        // The text is really there.
        let text = doc.extract_text(&[1]).unwrap();
        assert!(text.contains("Fruit report") && text.contains("Bonjour") && text.contains("Apples"), "{text}");
    }

    #[test]
    fn merged_cells_row_headers_and_the_summary_are_tagged() {
        let Some(fonts) = fonts() else { return };
        let cell = |t: &str| vec![para(t)];
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Wide")], vec![cell("Tall"), cell("B"), cell("C")], vec![cell("D"), cell("E")]]),
            table_cells: Some(vec![
                vec![crate::dom::CellProps { col_span: 3, ..Default::default() }],
                vec![crate::dom::CellProps { row_span: 2, ..Default::default() }, Default::default(), Default::default()],
                vec![Default::default(), Default::default()],
            ]),
            table_header_rows: 1,
            table_first_column_header: true,
            table_title: Some("Boxes".into()),
            table_description: Some("Boxes by colour".into()),
            ..Default::default()
        };
        let doc = Document { pages: vec![Page { number: 1, blocks: vec![table], ..Default::default() }], ..Default::default() };
        let (bytes, _) = export_tagged_pdf_with(&doc, &fonts).expect("export");
        let pdf = lopdf::Document::load_mem(&bytes).expect("reads back");
        let mut cells: Vec<(String, i64, i64, String)> = Vec::new();
        let mut summary = String::new();
        for d in pdf.objects.values().filter_map(|o| o.as_dict().ok()) {
            let name = d.get(b"S").and_then(|s| s.as_name()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
            let attrs = d.get(b"A").ok().and_then(|a| match a {
                lopdf::Object::Reference(r) => pdf.get_object(*r).ok().and_then(|o| o.as_dict().ok()),
                lopdf::Object::Dictionary(dd) => Some(dd),
                lopdf::Object::Array(items) => items.first().and_then(|o| o.as_dict().ok()),
                _ => None,
            });
            if name == "Table" {
                summary = attrs.and_then(|a| a.get(b"Summary").ok()).and_then(|s| s.as_str().ok()).map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default();
            }
            if name == "TD" || name == "TH" {
                let get = |key: &[u8]| attrs.and_then(|a| a.get(key).ok()).and_then(|v| v.as_i64().ok()).unwrap_or(1);
                let scope = attrs.and_then(|a| a.get(b"Scope").ok()).and_then(|v| v.as_name().ok()).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
                cells.push((name, get(b"ColSpan"), get(b"RowSpan"), scope));
            }
        }
        assert!(summary.contains("Boxes") && summary.contains("Boxes by colour"), "summary {summary:?}");
        assert!(cells.iter().any(|c| c.0 == "TH" && c.1 == 3 && c.3 == "Column"), "{cells:?}");
        assert!(cells.iter().any(|c| c.2 == 2 && c.3 == "Row"), "the tall cell is a row header too: {cells:?}");
    }

    #[test]
    fn equations_are_tagged_as_formulas_with_alt_text() {
        let Some(fonts) = fonts() else { return };
        let mathml = crate::math::latex_to_mathml(r"\frac{a}{b}", false).unwrap();
        let mut doc = sample();
        doc.pages[0].blocks.push(Block {
            block_kind: BlockType::Paragraph,
            runs: vec![
                Run { text: "Half of it: ".into(), ..Default::default() },
                Run { text: "a/b".into(), math: Some(mathml), ..Default::default() },
                Run { text: " and more.".into(), ..Default::default() },
            ],
            ..Default::default()
        });
        let (bytes, _) = export_tagged_pdf_with(&doc, &fonts).expect("export");
        let pdf = lopdf::Document::load_mem(&bytes).expect("reads back");
        let formulas: Vec<String> = pdf
            .objects
            .values()
            .filter_map(|o| o.as_dict().ok())
            .filter(|d| d.get(b"S").and_then(|s| s.as_name()).ok() == Some(&b"Formula"[..]))
            .map(|d| d.get(b"Alt").and_then(|a| a.as_str()).map(|a| String::from_utf8_lossy(a).into_owned()).unwrap_or_default())
            .collect();
        // No speech provider in core tests: the alt text is the equation's text.
        assert_eq!(formulas, vec!["a/b".to_string()]);
        let text = pdf.extract_text(&[1]).unwrap();
        assert!(text.contains("Half of it") && text.contains("a/b") && text.contains("and more"), "{text}");
    }

    #[test]
    fn images_without_alt_text_are_reported_and_long_text_breaks_pages() {
        let Some(fonts) = fonts() else { return };
        let mut doc = sample();
        let png = {
            let img = image::RgbImage::from_pixel(40, 30, image::Rgb([200, 40, 40]));
            let mut out = Vec::new();
            image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        doc.image_data.insert("images/a.png".into(), png);
        doc.pages[0].blocks.push(Block { block_kind: BlockType::Image, image_path: Some("images/a.png".into()), ..Default::default() });
        let big = para(&"More words to fill pages. ".repeat(600));
        doc.pages[0].blocks.push(big);
        let (_, report) = export_tagged_pdf_with(&doc, &fonts).expect("export");
        assert_eq!(report.images_without_alt, 1);
        assert_eq!(report.images_skipped, 0);
        assert!(report.pages > 2, "pages: {}", report.pages);
    }

    /// A picture marked decorative (`alt=""`) is an artifact the screen reader skips; one with no
    /// description at all is still reported, and one with a description is neither.
    #[test]
    fn decorative_pictures_are_artifacts_and_undescribed_ones_are_still_reported() {
        let Some(fonts) = fonts() else { return };
        let mut doc = sample();
        let png = {
            let img = image::RgbImage::from_pixel(40, 30, image::Rgb([20, 140, 40]));
            let mut out = Vec::new();
            image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        doc.image_data.insert("images/a.png".into(), png);
        for alt in [Some(String::new()), None, Some("A green square".to_string())] {
            doc.pages[0].blocks.push(Block { block_kind: BlockType::Image, image_path: Some("images/a.png".into()), image_alt: alt, ..Default::default() });
        }
        let (_, report) = export_tagged_pdf_with(&doc, &fonts).expect("export");
        assert_eq!(report.images_decorative, 1);
        assert_eq!(report.images_without_alt, 1);
        assert_eq!(report.images_skipped, 0);
    }
}
