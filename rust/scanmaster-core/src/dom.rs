//! ScanMaster document object model - Rust port of
//! `ScanMaster.Core/Dom/DomModel.cs`.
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

    /// Table: rows\[row\]\[col\] = list of blocks (nested content). Matches
    /// C#'s `List<List<List<Block>>>` exactly - already correctly nested,
    /// no flattening (see `docs/plan-rust-rewrite-feasibility.md`'s note
    /// that table nesting, unlike multi-level *list* nesting, already works).
    pub table_rows: Option<Vec<Vec<Vec<Block>>>>,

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
            table_rows: None,
            break_type: "page".to_string(),
            runs: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Note - a footnote or endnote
// ---------------------------------------------------------------------------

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

    pub header: Vec<Block>,
    pub footer: Vec<Block>,
    pub blocks: Vec<Block>,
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
            table_of_contents: None,
        }
    }
}

impl Document {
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
