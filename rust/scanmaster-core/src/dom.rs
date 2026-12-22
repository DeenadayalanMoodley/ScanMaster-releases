//! ScanMaster document object model - Rust port of
//! `legacy/ScanMaster.Core/Dom/DomModel.cs`.
//!
//! Mirrors the C# hierarchy field-for-field: `Document > Page > Block > Run`.
//! The C# side uses immutable `record`s with `init`-only properties and
//! with-expressions for updates; Rust structs here are plain data (no
//! immutability enforcement at the type level - callers that want the same
//! "never mutate in place" discipline should use `..Default::default()` /
//! struct-update syntax, which is the closest idiomatic equivalent).
//!
//! Deliberately NOT ported 1:1 in two places, both flagged rather than
//! silently different:
//!   - `Document.styles`: C# uses a `Dictionary<string, Style>` with
//!     `StringComparer.OrdinalIgnoreCase` (case-insensitive style-name
//!     lookup). Rust's `HashMap` has no built-in case-insensitive variant;
//!     this port uses exact-string keys and defers case-insensitive lookup
//!     to a helper (see `Document::style`) rather than baking a lossy
//!     lowercase-everything convention into the data itself.
//!   - `Document.image_data`: C#'s `Dictionary<string, byte[]>` holds raw
//!     image bytes referenced by `Block.ImagePath`. `SmdxWriter.cs` confirms
//!     these are written as separate `images/` entries in the .smdx ZIP, not
//!     inlined into `document.xml` - so this field is `#[serde(skip)]` here:
//!     a generic `serde_json` dump of `Document` should not accidentally
//!     inline potentially large binary blobs as JSON number arrays. The
//!     eventual `smdx` module (Phase 2 step 2) reads/writes it directly via
//!     the `zip` crate, matching `SmdxReader`/`SmdxWriter`'s own split.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// XML namespaces used by the .smdx format and SSML annotations.
/// Mirrors `Ns` in DomModel.cs.
pub mod ns {
    pub const DOC: &str = "https://scanmaster.app/ns/doc/2";
    pub const SSML: &str = "http://www.w3.org/2001/10/synthesis";
}

/// Real, shared defensive fix (user-reported: "our document problem is
/// wide spread" - first found and fixed for PDF text extraction
/// specifically, in `scanmaster_core::pdf`, then confirmed to reproduce
/// identically with a real CHM import via `scanmaster_core::html::
/// import_html`): raw ASCII/C1 control characters from third-party parser
/// output (a broken PDF `ToUnicode` CMap, malformed HTML entities, or any
/// other importer's own quirks) can crash the native `msftedit.dll`
/// RichEdit control - not necessarily on insert, but on whatever
/// operation later forces it to lay out that line (arrow-key caret
/// movement, a UIA text query, a focus change). Rather than patching
/// every individual importer (PDF, HTML, CHM, EPUB, DOCX, Markdown, plain
/// text, RTF, ODT - an easy list to add to and just as easy to miss one
/// of), this is called from `RichEditBridge::emit_block_at` - the single
/// choke point ALL of them funnel through on the way into the live
/// document - so no current or future importer needs to remember to call
/// it. `\t` is kept (a real, RichEdit-safe character); `\n`/`\r` never
/// reach this function in practice (importers already split on those to
/// produce separate blocks), but are filtered too since `is_control()`
/// already covers them and a stray one embedded mid-run should not slip
/// through.
pub fn strip_control_chars(text: &str) -> String {
    text.chars().filter(|&c| c == '\t' || !c.is_control()).collect()
}

// ---------------------------------------------------------------------------
// Run - inline text span with character formatting + optional SSML annotation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Run {
    pub text: String,

    /// Name of an applied character/linked style (see `Document::styles`).
    /// Direct character formatting below overrides the style's properties.
    pub char_style: Option<String>,

    /// An equation, as MathML (`<math>...</math>`). `text` is then its
    /// readable one-line form (`math::mathml_to_linear`), which the editor
    /// shows; speech (MathCAT) and export use the MathML.
    pub math: Option<String>,

    /// The comment (`Document::comments`, by id) on this text.
    pub comment_id: Option<String>,

    /// The name of the bookmark on this text (Insert > Bookmark).
    pub bookmark: Option<String>,

    /// The address this text links to (Insert > Hyperlink).
    pub link: Option<String>,

    // Character formatting.
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub font_face: Option<String>,
    /// Half-points, matching the C# field's own documented unit.
    pub font_size: Option<i32>,
    /// `"#RRGGBB"`.
    pub colour: Option<String>,
    /// `"#RRGGBB"`.
    pub highlight: Option<String>,

    /// Footnote/endnote reference. When set, this run is the in-text marker
    /// (rendered superscript) pointing at the `Note` with this `id` in
    /// `Document::notes`. The run's `text` is the visible marker (e.g. "1").
    pub note_ref: Option<String>,

    // Locale / bidi.
    /// BCP-47.
    pub lang: Option<String>,
    /// `"ltr" | "rtl" | "auto"`.
    pub direction: Option<String>,

    // SAPI 5 / SSML annotation - applied during speech synthesis only,
    // invisible in the editor. See DomModel.cs's own doc comment on this
    // field for the full supported-tag table (voice/rate/volume/pitch/emph/
    // spell/silence/pron/bookmark/lang/partofsp/context); not repeated here
    // to avoid the two comments silently drifting out of sync.
    pub ssml_tag: Option<String>,
    pub ssml_attrs: Option<HashMap<String, String>>,
}

// ---------------------------------------------------------------------------
// BlockType
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockType {
    #[default]
    Paragraph,
    Heading,
    List,
    Code,
    Quote,
    Image,
    Table,
    Break,
}

// ---------------------------------------------------------------------------
// Block - paragraph-level element
// ---------------------------------------------------------------------------

/// What sets one table cell apart: how many columns and rows it covers
/// (merged cells) and where its text sits up and down (`"top"`, `"middle"`,
/// `"bottom"`; empty is the default, top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CellProps {
    pub col_span: i32,
    pub row_span: i32,
    pub valign: String,
    /// The cell's background colour as `RRGGBB` (empty for none).
    pub shade: String,
}

impl Default for CellProps {
    fn default() -> Self {
        Self { col_span: 1, row_span: 1, valign: String::new(), shade: String::new() }
    }
}

impl CellProps {
    pub fn is_plain(&self) -> bool {
        self.col_span <= 1 && self.row_span <= 1 && self.valign.is_empty() && self.shade.is_empty()
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// The visible marker of each list item of `blocks` ("•", "1.", "b.", "iv."; `None` for a block that is not
/// a list item), counted the way a reader sees it: numbers run on through a list and its nested lists, and a
/// new list - after a paragraph, of another kind, or a deeper list's end - starts again at its own start number.
pub fn list_markers(blocks: &[Block]) -> Vec<Option<String>> {
    fn roman(mut n: i32, upper: bool) -> String {
        const T: [(i32, &str); 13] = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
        let mut s = String::new();
        for (v, r) in T {
            while n >= v {
                s.push_str(r);
                n -= v;
            }
        }
        if upper { s.to_uppercase() } else { s }
    }
    fn letters(n: i32, upper: bool) -> String {
        let mut n = n.max(1) - 1;
        let mut s = Vec::new();
        loop {
            s.push((b'a' + (n % 26) as u8) as char);
            n = n / 26 - 1;
            if n < 0 {
                break;
            }
        }
        let t: String = s.into_iter().rev().collect();
        if upper { t.to_uppercase() } else { t }
    }
    // Per open nesting level: (style, next number).
    let mut open: Vec<(String, i32)> = Vec::new();
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        if b.block_kind != BlockType::List {
            open.clear();
            out.push(None);
            continue;
        }
        let depth = (b.level.max(1) as usize).min(open.len() + 1);
        open.truncate(depth);
        let style = b.effective_list_style().to_string();
        let number = match open.get(depth - 1) {
            Some((s, next)) if *s == style => *next,
            _ => b.list_start.max(0),
        };
        if open.len() == depth {
            open[depth - 1] = (style.clone(), number + 1);
        } else {
            open.push((style.clone(), number + 1));
        }
        out.push(Some(match style.as_str() {
            "bullet" => if depth % 2 == 1 { "\u{2022}".to_string() } else { "\u{25E6}".to_string() },
            "lcletter" => format!("{}.", letters(number, false)),
            "ucletter" => format!("{}.", letters(number, true)),
            "lcroman" => format!("{}.", roman(number, false)),
            "ucroman" => format!("{}.", roman(number, true)),
            _ => format!("{number}."),
        }));
    }
    out
}

impl Block {
    /// The list style this item is really in: "bullet" for an unordered item, and for an ordered
    /// one its numbering style ("arabic" when `list_style` was never set to a numbering style).
    pub fn effective_list_style(&self) -> &str {
        if !self.is_ordered {
            "bullet"
        } else if self.list_style == "bullet" || self.list_style.is_empty() {
            "arabic"
        } else {
            &self.list_style
        }
    }

    /// The extras of the cell at `row`, `cell` (plain if there are none).
    pub fn cell_props(&self, row: usize, cell: usize) -> CellProps {
        self.table_cells.as_ref().and_then(|r| r.get(row)).and_then(|r| r.get(cell)).cloned().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Block {
    pub block_kind: BlockType,
    pub style: String,
    /// Heading 1-6; list nesting 1-9.
    pub level: i32,
    /// `"left" | "center" | "right" | "justify"`.
    pub alignment: String,

    // Indentation / spacing, twips.
    pub indent_left: i32,
    pub indent_right: i32,
    pub indent_first: i32,
    pub space_before: i32,
    pub space_after: i32,
    /// 0 = auto.
    pub line_spacing: i32,

    // List metadata.
    pub is_ordered: bool,
    /// `"bullet" | "arabic" | "lcletter" | "ucletter" | "lcroman" | "ucroman"`.
    pub list_style: String,
    pub list_start: i32,

    // Locale / bidi.
    pub lang: Option<String>,
    pub direction: Option<String>,

    // Image fields (block_kind == Image).
    pub image_path: Option<String>,
    pub image_alt: Option<String>,
    pub image_width: Option<i32>,
    pub image_height: Option<i32>,
    /// What the picture is for (`picture_purpose::Purpose::key`); `None` is informative.
    #[serde(default)]
    pub image_purpose: Option<String>,

    /// Table: rows\[row\]\[col\] = list of blocks (nested content). Matches
    /// C#'s `List<List<List<Block>>>` exactly - already correctly nested,
    /// no flattening (see `docs/plan-rust-rewrite-feasibility.md`'s note
    /// that table nesting, unlike multi-level *list* nesting, already works).
    pub table_rows: Option<Vec<Vec<Vec<Block>>>>,

    /// How many of the table's first rows are header rows (repeated on
    /// each page, and the column headers screen readers say).
    #[serde(default)]
    pub table_header_rows: i32,

    /// Merged cells and vertical alignment: `table_cells[row][cell]` goes with
    /// `table_rows[row][cell]`. A merged cell is listed once, in the row and
    /// column it starts in; the cells it covers are not in `table_rows` at all.
    /// `None` (the usual case) means every cell is plain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_cells: Option<Vec<Vec<CellProps>>>,

    /// A table's title and description (Word's alt text): what a screen reader
    /// says on reaching the table. `None` when there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_description: Option<String>,
    /// The first column holds the rows' headers (`<th scope="row">`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub table_first_column_header: bool,
    /// Column widths in twips (0 = as wide as the contents need); `None` when
    /// no column has a set width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_col_widths: Option<Vec<i32>>,
    /// `"center"` or `"right"`; `None` for the left margin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_align: Option<String>,
    /// The table has no borders.
    #[serde(default, skip_serializing_if = "is_false")]
    pub table_no_borders: bool,

    /// `"page" | "section" | "column"` (block_kind == Break).
    pub break_type: String,

    pub runs: Vec<Run>,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            block_kind: BlockType::default(),
            style: "Normal".to_string(),
            level: 1,
            alignment: "left".to_string(),
            indent_left: 0,
            indent_right: 0,
            indent_first: 0,
            space_before: 0,
            space_after: 0,
            line_spacing: 0,
            is_ordered: false,
            list_style: "bullet".to_string(),
            list_start: 1,
            lang: None,
            direction: None,
            image_path: None,
            image_alt: None,
            image_width: None,
            image_height: None,
            image_purpose: None,
            table_rows: None,
            table_header_rows: 0,
            table_cells: None,
            table_title: None,
            table_description: None,
            table_first_column_header: false,
            table_col_widths: None,
            table_align: None,
            table_no_borders: false,
            break_type: "page".to_string(),
            runs: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Note - a footnote or endnote
// ---------------------------------------------------------------------------

/// A comment on the document (Review > Insert Comment): on the runs whose
/// `comment_id` is its `id`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocComment {
    pub id: String,
    pub author: String,
    /// When it was made, "YYYY-MM-DDThh:mm:ss".
    pub date: String,
    pub text: String,
    pub resolved: bool,
}

/// The in-text marker is a `Run` whose `note_ref` equals this `Note`'s `id`;
/// the note body is held here as inline runs so it is a real, navigable,
/// exportable object (not literal "[Footnote: ...]" text).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Note {
    pub id: String,
    /// `"footnote" | "endnote"`.
    pub kind: String,
    pub runs: Vec<Run>,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: "footnote".to_string(),
            runs: Vec::new(),
        }
    }
}

impl Note {
    /// Concatenated plain text of the note's runs. Mirrors the C# `Text`
    /// computed property.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

// ---------------------------------------------------------------------------
// PageLayout
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageLayout {
    /// `"A4" | "Letter" | "Legal" | "Custom"`.
    pub paper_size: String,
    /// Twips.
    pub width: i32,
    pub height: i32,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub landscape: bool,
    pub columns: i32,
    pub column_gap: i32,
    /// Extra inside-margin space reserved for the binding edge, twips.
    pub gutter: i32,
    /// When true, treat left/right margins as inside/outside for alternating
    /// pages (mirror margins for two-page facing layouts).
    pub facing_pages: bool,
}

impl Default for PageLayout {
    fn default() -> Self {
        Self {
            paper_size: "A4".to_string(),
            width: 11906,
            height: 16838,
            margin_top: 1440,
            margin_bottom: 1440,
            margin_left: 1800,
            margin_right: 1800,
            landscape: false,
            columns: 1,
            column_gap: 720,
            gutter: 0,
            facing_pages: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    pub number: i32,
    /// `"arabic" | "roman" | ...` matching the C# field's own convention.
    pub number_format: String,
    pub number_start: Option<i32>,
    pub layout: Option<PageLayout>,
    pub image_path: Option<String>,
    /// Page-level alt-text (AI-generated).
    pub image_alt: Option<String>,
    pub lang: Option<String>,
    pub direction: Option<String>,

    /// This page's own header and footer, used instead of the document's
    /// (`Document::header_footer`) when `own_header_footer` is set - or,
    /// for documents from before that flag, when either is non-empty.
    pub header: Vec<Block>,
    pub footer: Vec<Block>,
    /// The page uses its own header and footer, even if both are empty
    /// (a page with none, such as a title page).
    pub own_header_footer: bool,
    pub blocks: Vec<Block>,
}

impl Page {
    /// Whether this page's own header and footer replace the document's.
    pub fn has_own_header_footer(&self) -> bool {
        self.own_header_footer || !self.header.is_empty() || !self.footer.is_empty()
    }
}

// ---------------------------------------------------------------------------
// HeaderFooter - the document's headers and footers
// ---------------------------------------------------------------------------

/// The headers and footers printed on every page: one pair for all pages,
/// or, when `different_even` is set, that pair for odd pages and
/// `even_*` for even ones; `first_*` for the first page when
/// `different_first` is set. A page with its own (`Page::header`/`footer`)
/// uses those instead. Text may hold the fields {PAGE}, {PAGES}, {DATE}
/// and {TITLE}. Even and odd count printed pages, starting at 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HeaderFooter {
    pub header: Vec<Block>,
    pub footer: Vec<Block>,
    pub even_header: Vec<Block>,
    pub even_footer: Vec<Block>,
    pub first_header: Vec<Block>,
    pub first_footer: Vec<Block>,
    pub different_even: bool,
    pub different_first: bool,
    /// From the top edge of the paper to the header, twips.
    pub header_distance: i32,
    /// From the bottom edge of the paper to the footer, twips.
    pub footer_distance: i32,
}

impl Default for HeaderFooter {
    fn default() -> Self {
        Self {
            header: Vec::new(),
            footer: Vec::new(),
            even_header: Vec::new(),
            even_footer: Vec::new(),
            first_header: Vec::new(),
            first_footer: Vec::new(),
            different_even: false,
            different_first: false,
            header_distance: 720,
            footer_distance: 720,
        }
    }
}

impl HeaderFooter {
    pub fn is_empty(&self) -> bool {
        [&self.header, &self.footer, &self.even_header, &self.even_footer, &self.first_header, &self.first_footer]
            .iter()
            .all(|b| b.is_empty())
            && !self.different_even
            && !self.different_first
            && self.header_distance == 720
            && self.footer_distance == 720
    }
}

impl Default for Page {
    fn default() -> Self {
        Self {
            number: 1,
            number_format: "arabic".to_string(),
            number_start: None,
            layout: None,
            image_path: None,
            image_alt: None,
            lang: None,
            direction: None,
            header: Vec::new(),
            footer: Vec::new(),
            own_header_footer: false,
            blocks: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Style - named paragraph / character style
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Style {
    pub name: String,
    pub based_on: Option<String>,

    /// Style classification (Word parity):
    ///   "paragraph" - applies to whole paragraphs (`Block::style`)
    ///   "character" - applies to a run/selection (`Run::char_style`)
    ///   "linked"    - behaves as paragraph when whole paragraph selected,
    ///                 else character
    pub style_type: String,
    /// For linked styles: the name of the paired character/paragraph style.
    pub linked_style: Option<String>,
    /// Hidden styles are excluded from pickers.
    pub hidden: bool,
    /// Show in gallery/recommended.
    pub quick_style: bool,

    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub font_face: Option<String>,
    /// Half-points.
    pub font_size: Option<i32>,
    pub colour: Option<String>,
    pub alignment: Option<String>,
    pub space_before: Option<i32>,
    pub space_after: Option<i32>,
    pub line_spacing: Option<i32>,
    pub indent_left: Option<i32>,
    pub indent_right: Option<i32>,
    pub indent_first: Option<i32>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            name: "Normal".to_string(),
            based_on: None,
            style_type: "paragraph".to_string(),
            linked_style: None,
            hidden: false,
            quick_style: true,
            bold: None,
            italic: None,
            underline: None,
            font_face: None,
            font_size: None,
            colour: None,
            alignment: None,
            space_before: None,
            space_after: None,
            line_spacing: None,
            indent_left: None,
            indent_right: None,
            indent_first: None,
        }
    }
}

// ---------------------------------------------------------------------------
// DocumentMetadata
// ---------------------------------------------------------------------------

/// `created_at`/`modified_at` are RFC 3339 strings rather than a dedicated
/// date/time type - this crate deliberately avoids taking a `chrono`/`time`
/// dependency for two fields; callers that need real date arithmetic can
/// parse them with whichever crate the app ends up choosing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocumentMetadata {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub description: String,
    pub lang: String,
    pub created_at: String,
    pub modified_at: String,
    pub publisher: String,
    pub isbn: String,
    /// As written (e.g. "15/03/2021"); not parsed.
    pub publication_date: String,
    /// What a NIMAS book needs besides the above (File > NIMAS Book Details).
    pub nimas: NimasDetails,
}

/// The details of a NIMAS file set that only the person making it knows. Lists are written in one string,
/// separated by semicolons.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NimasDetails {
    pub editors: String,
    pub illustrators: String,
    pub other_isbns: String,
    pub subjects: String,
    pub publication_year: String,
    pub copyright_year: String,
    /// "2nd ed.", or empty when the book states no numbered edition.
    pub edition: String,
    pub grades: String,
    /// "National" (or empty), or the postal code of a state.
    pub state_edition: String,
    pub content_type: String,
    /// Only the pages handed to students.
    pub incomplete: bool,
    pub publisher_note: String,
    pub series: String,
    /// The printed book's pagination, such as "xvi, 1024 p.".
    pub pagination: String,
    /// Added after NIMAC's required rights statement.
    pub rights_supplement: String,
    /// The document pages holding the title, ISBN and copyright, such as "1-2".
    pub title_pages: String,
    /// How many pages at the start are front matter (numbered i, ii, ...).
    pub front_pages: u32,
    /// The document page the back matter starts on (0: none).
    pub back_matter_page: u32,
    /// The number printed on the first page after the front matter (0: 1).
    pub first_page_number: u32,
}

impl Default for DocumentMetadata {
    fn default() -> Self {
        Self {
            title: String::new(),
            author: String::new(),
            subject: String::new(),
            keywords: String::new(),
            description: String::new(),
            lang: "en".to_string(),
            created_at: String::new(),
            modified_at: String::new(),
            publisher: String::new(),
            isbn: String::new(),
            publication_date: String::new(),
            nimas: NimasDetails::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// TocEntry - one node in an explicit table of contents
// ---------------------------------------------------------------------------

/// Populated by importers that have native TOC data (EPUB nav, CHM .hhc).
/// Documents without an explicit TOC leave `Document::table_of_contents`
/// `None`; the Navigation panel falls back to scanning heading blocks
/// instead (unchanged from the C# design).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TocEntry {
    pub title: String,
    pub level: i32,
    pub page_index: i32,
    /// Anchor text / heading text used for intra-page scroll after page
    /// navigation. For EPUB this is the `#fragment` from the nav href; for
    /// CHM the .hhc anchor.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub heading_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub children: Option<Vec<TocEntry>>,
}

// ---------------------------------------------------------------------------
// Document - root of the in-memory model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Document {
    pub metadata: DocumentMetadata,
    pub page_layout: PageLayout,
    pub styles: HashMap<String, Style>,
    pub pages: Vec<Page>,

    /// Raw image bytes referenced by `Block::image_path`. Deliberately
    /// excluded from `Document`'s own JSON (de)serialization - see the
    /// module-level doc comment. The `smdx` module (Phase 2 step 2) is
    /// expected to populate/consume this directly against the ZIP's
    /// `images/` entries, the same split `SmdxReader`/`SmdxWriter` use.
    #[serde(skip)]
    pub image_data: HashMap<String, Vec<u8>>,

    /// Footnotes and endnotes, referenced from runs via `Run::note_ref`.
    pub notes: Vec<Note>,

    /// Comments, on the runs with their id in `Run::comment_id`.
    #[serde(default)]
    pub comments: Vec<DocComment>,

    /// Headers and footers for all, even and first pages.
    pub header_footer: HeaderFooter,

    /// Explicit table of contents supplied by the importer (EPUB, CHM).
    /// `None` for formats that don't have a native TOC.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub table_of_contents: Option<Vec<TocEntry>>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            metadata: DocumentMetadata::default(),
            page_layout: PageLayout::default(),
            styles: crate::builtin_styles::create_default(),
            pages: Vec::new(),
            image_data: HashMap::new(),
            notes: Vec::new(),
            comments: Vec::new(),
            header_footer: HeaderFooter::default(),
            table_of_contents: None,
        }
    }
}

/// Fills in the header and footer fields {PAGE}, {PAGES}, {DATE} and
/// {TITLE} (any letter case).
pub fn fill_header_fields(blocks: &[Block], page: usize, pages: usize, date: &str, title: &str) -> Vec<Block> {
    fn replace_ci(text: &str, field: &str, value: &str) -> String {
        let lower = text.to_lowercase();
        if lower.len() != text.len() {
            return text.replace(field, value).replace(&field.to_uppercase(), value);
        }
        let mut out = String::new();
        let mut rest = 0;
        while let Some(found) = lower[rest..].find(field) {
            out.push_str(&text[rest..rest + found]);
            out.push_str(value);
            rest += found + field.len();
        }
        out.push_str(&text[rest..]);
        out
    }
    let mut blocks = blocks.to_vec();
    for block in &mut blocks {
        for run in &mut block.runs {
            let mut t = replace_ci(&run.text, "{pages}", &pages.to_string());
            t = replace_ci(&t, "{page}", &page.to_string());
            t = replace_ci(&t, "{date}", date);
            t = replace_ci(&t, "{title}", title);
            run.text = t;
        }
    }
    blocks
}

/// Gives back what a block list's vectors reserved and do not use. Each paragraph's run list starts with room for
/// four runs (about 1.5 KB) and most hold one, which for half a million paragraphs is over half a gigabyte.
fn compact_blocks(blocks: &mut Vec<Block>) {
    blocks.shrink_to_fit();
    for block in blocks.iter_mut() {
        block.runs.shrink_to_fit();
        if let Some(rows) = block.table_rows.as_mut() {
            rows.shrink_to_fit();
            for row in rows.iter_mut() {
                row.shrink_to_fit();
                for cell in row.iter_mut() {
                    compact_blocks(cell);
                }
            }
        }
    }
}

impl Document {
    /// Drops the unused room in the page, block and run lists (see `compact_blocks`). Call once after an import.
    pub fn compact(&mut self) {
        self.pages.shrink_to_fit();
        for page in &mut self.pages {
            compact_blocks(&mut page.blocks);
        }
    }

    /// Puts each page's description (`Page::image_alt`: PDF import's "Describe
    /// images" describes the pictures on a scanned page there) into the page
    /// as a paragraph, "Image description: ...", unless its text is already
    /// on the page. Kept only on the page, it was never shown, read aloud or
    /// put in audio.
    pub fn show_page_descriptions(&mut self) {
        fn squash(s: &str) -> String {
            s.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        for page in &mut self.pages {
            let Some(description) = page.image_alt.as_deref().map(squash).filter(|d| !d.is_empty()) else { continue };
            let page_text = squash(&page.blocks.iter().flat_map(|b| b.runs.iter().map(|r| r.text.as_str())).collect::<Vec<_>>().join(" "));
            if page_text.contains(&description) {
                continue;
            }
            page.blocks.push(Block {
                block_kind: BlockType::Paragraph,
                style: "Normal".to_string(),
                // In the Image Description style, read in its own voice.
                runs: vec![
                    Run {
                        text: "Image description: ".to_string(),
                        bold: true,
                        char_style: Some(crate::builtin_styles::IMAGE_DESCRIPTION.to_string()),
                        ..Default::default()
                    },
                    Run { text: description, char_style: Some(crate::builtin_styles::IMAGE_DESCRIPTION.to_string()), ..Default::default() },
                ],
                ..Default::default()
            });
        }
    }

    /// Whether any page gets a header or footer.
    pub fn has_headers_footers(&self) -> bool {
        let hf = &self.header_footer;
        !hf.header.is_empty()
            || !hf.footer.is_empty()
            || (hf.different_even && (!hf.even_header.is_empty() || !hf.even_footer.is_empty()))
            || (hf.different_first && (!hf.first_header.is_empty() || !hf.first_footer.is_empty()))
            || self.pages.iter().any(|p| !p.header.is_empty() || !p.footer.is_empty())
    }

    /// The header and footer for printed page `printed` (1-based) showing
    /// document page `page_index`: the page's own if it has them, else the
    /// first-page, even-page or all-pages pair.
    pub fn header_footer_for(&self, page_index: usize, printed: usize) -> (&[Block], &[Block]) {
        if let Some(page) = self.pages.get(page_index).filter(|p| p.has_own_header_footer()) {
            return (&page.header, &page.footer);
        }
        let hf = &self.header_footer;
        if hf.different_first && printed == 1 {
            (&hf.first_header, &hf.first_footer)
        } else if hf.different_even && printed % 2 == 0 {
            (&hf.even_header, &hf.even_footer)
        } else {
            (&hf.header, &hf.footer)
        }
    }

    /// Case-insensitive style lookup, matching the C# `Dictionary` built
    /// with `StringComparer.OrdinalIgnoreCase` - see this module's top-level
    /// doc comment for why the underlying map itself stays exact-keyed.
    pub fn style(&self, name: &str) -> Option<&Style> {
        self.styles
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_descriptions_become_text_once() {
        let mut doc = Document {
            pages: vec![
                Page { image_alt: Some("A bar chart of\nsales by year".into()), blocks: vec![Block { runs: vec![Run { text: "Sales".into(), ..Default::default() }], ..Default::default() }], ..Default::default() },
                Page { image_alt: Some("  ".into()), ..Default::default() },
            ],
            ..Default::default()
        };
        doc.show_page_descriptions();
        assert_eq!(doc.pages[0].blocks.len(), 2);
        assert_eq!(doc.pages[0].blocks[1].runs[1].text, "A bar chart of sales by year");
        assert_eq!(doc.pages[0].blocks[1].runs[1].char_style.as_deref(), Some("Image Description"));
        assert!(doc.pages[1].blocks.is_empty(), "a blank description adds nothing");
        // Opened again (it's now in the text): not added twice.
        doc.show_page_descriptions();
        assert_eq!(doc.pages[0].blocks.len(), 2);
    }

    #[test]
    fn header_fields_are_filled_in_any_case() {
        let blocks = vec![Block { runs: vec![Run { text: "Page {PAGE} of {Pages} - {title}, {date} {page}".into(), ..Default::default() }], ..Default::default() }];
        let out = fill_header_fields(&blocks, 3, 10, "5 October 2026", "Book");
        assert_eq!(out[0].runs[0].text, "Page 3 of 10 - Book, 5 October 2026 3");
    }

    #[test]
    fn header_footer_for_picks_own_first_even_or_all() {
        let para = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        let mut doc = Document { pages: vec![Page::default(), Page::default(), Page::default()], ..Default::default() };
        doc.header_footer.header = para("odd");
        doc.header_footer.even_header = para("even");
        doc.header_footer.first_header = para("first");
        let text = |b: &[Block]| b.first().map(|b| b.runs[0].text.clone()).unwrap_or_default();
        assert_eq!(text(doc.header_footer_for(0, 1).0), "odd", "no differences: all pages");
        assert_eq!(text(doc.header_footer_for(1, 2).0), "odd");
        doc.header_footer.different_even = true;
        assert_eq!(text(doc.header_footer_for(1, 2).0), "even");
        assert_eq!(text(doc.header_footer_for(2, 3).0), "odd");
        doc.header_footer.different_first = true;
        assert_eq!(text(doc.header_footer_for(0, 1).0), "first");
        doc.pages[2].header = para("own");
        assert_eq!(text(doc.header_footer_for(2, 3).0), "own");
        doc.pages[1].own_header_footer = true;
        assert!(doc.header_footer_for(1, 2).0.is_empty(), "own and empty: no header");
    }

    #[test]
    fn strip_control_chars_drops_control_characters_but_keeps_tabs_and_real_text() {
        // Real regression test for the shared fix (user-reported: "our
        // document problem is wide spread" - live-reproduced with both a
        // real PDF and a real CHM import crashing the native RichEdit
        // control on raw control characters from third-party parser
        // output). Every importer funnels through `RichEditBridge::
        // emit_block_at`, which calls this function - a single fix here
        // protects all of them, not just whichever importer was fixed
        // most recently.
        assert_eq!(strip_control_chars("off\u{0001}ce\tsupplies\u{007f}!"), "offce\tsupplies!");
        assert_eq!(strip_control_chars("plain text"), "plain text");
        assert_eq!(strip_control_chars(""), "");
    }
}

#[cfg(test)]
mod compact_tests {
    use super::*;

    #[test]
    fn compacting_gives_back_room_and_changes_nothing_else() {
        let mut blocks = Vec::new();
        for i in 0..50 {
            let mut b = Block::default();
            b.runs.push(Run { text: format!("x {i}"), ..Default::default() });
            blocks.push(b);
        }
        let mut doc = Document { pages: vec![Page { blocks, ..Default::default() }], ..Default::default() };
        let before = doc.clone();
        doc.compact();
        assert_eq!(doc, before);
        assert!(doc.pages[0].blocks.iter().all(|b| b.runs.capacity() == b.runs.len()));
    }
}
