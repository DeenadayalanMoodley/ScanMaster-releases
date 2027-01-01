//! Phase D scaffolding: trait boundary that lets callers work with an
//! editor implementation without knowing whether it is backed by the
//! native RichEdit control (`richedit_bridge::RichEditBridge`) or by
//! the Qt6 shim (`scanmaster_qt_host::Editor` behind a patched
//! `qwindows.dll`).
//!
//! The trait is deliberately a SUBSET of `RichEditBridge`'s ~60-method
//! surface - the core operations every editor call site touches. The
//! long tail of specialised RichEdit-TOM methods (table insertion,
//! IME language codes, TOM-level list constants, etc.) stays on the
//! concrete `RichEditBridge` for now and gets migrated per-call-site.
//!
//! No production code paths reach this yet; toggling the `qt-editor`
//! Cargo feature is what would wire it up. The build is expected to
//! stay identical without the feature.

use std::ffi::c_void;

// ---------- shared find/replace helpers --------------------------------
// Used by the trait defaults for find_next / replace_all / replace_
// selection_if_matches. Byte- vs UTF-16-code-unit conversion matters
// because regex operates on byte offsets in the UTF-8 &str while the
// trait's char-offset contract is UTF-16 code units.

pub(crate) fn utf16_to_byte_index(s: &str, utf16_pos: usize) -> usize {
    let mut utf16_count = 0;
    for (byte_idx, ch) in s.char_indices() {
        if utf16_count >= utf16_pos {
            return byte_idx;
        }
        utf16_count += ch.len_utf16();
    }
    s.len()
}

pub(crate) fn byte_to_utf16_index(s: &str, byte_pos: usize) -> usize {
    s[..byte_pos].encode_utf16().count()
}

pub(crate) fn build_find_regex(
    pattern: &str,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
) -> Option<regex::Regex> {
    let pattern_str = if use_regex { pattern.to_string() } else { regex::escape(pattern) };
    let final_pattern = if whole_word {
        format!(r"\b(?:{pattern_str})\b")
    } else {
        pattern_str
    };
    let mut b = regex::RegexBuilder::new(&final_pattern);
    b.case_insensitive(!match_case);
    b.build().ok()
}

// ---------- backend selection (Phase F) --------------------------------
// Which editor backend the app should run against. Chosen at startup
// via `active_backend_kind()` below. Today only `RichEdit` is actually
// wired into the top-level tab/editor factory - `Qt` is documented
// and buildable behind `--features qt-editor` but selecting it via
// SCANMASTER_EDITOR=qt currently just logs a note; the top-level tab
// factory still constructs a RichEditBridge either way. The wiring
// change lands in a follow-up commit once tab storage learns to
// hold `Arc<dyn EditorBackend>` instead of `Arc<RichEditBridge>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    RichEdit,
    Qt,
}

/// The concrete editor instance a `DocumentTab` owns. Variants are
/// feature-gated so a default (RichEdit-only) build never pays for the
/// Qt Arc type parameter.
///
/// Callers reach into it via two accessors:
/// - `as_backend()` for anything the EditorBackend trait covers;
///   works uniformly for both variants.
/// - `as_richedit()` when a caller genuinely needs the raw
///   `Arc<RichEditBridge>` (subclass installation, RICHEDIT_BY_HWND
///   map, TSF pause during tab switch); returns None on Qt.
#[derive(Clone)]
pub enum EditorHandle {
    RichEdit(std::sync::Arc<crate::richedit_bridge::RichEditBridge>),
    #[cfg(feature = "qt-editor")]
    Qt(std::sync::Arc<QtEditor>),
}

impl EditorHandle {
    /// Return a trait-object view. The returned box is short-lived -
    /// hand it straight to whatever wants `&dyn EditorBackend`.
    pub fn as_backend(&self) -> Box<dyn EditorBackend + '_> {
        match self {
            EditorHandle::RichEdit(bridge) => Box::new(
                richedit_adapter::RichEditAdapter(bridge.clone()),
            ),
            #[cfg(feature = "qt-editor")]
            EditorHandle::Qt(editor) => Box::new(QtEditorRef(editor.clone())),
        }
    }

    /// Return the raw RichEdit Arc if this handle IS RichEdit; None
    /// on Qt. Used by RichEdit-specific escape hatches only.
    pub fn as_richedit(&self) -> Option<&std::sync::Arc<crate::richedit_bridge::RichEditBridge>> {
        match self {
            EditorHandle::RichEdit(b) => Some(b),
            #[cfg(feature = "qt-editor")]
            EditorHandle::Qt(_) => None,
        }
    }
}

use scanmaster_core::picture_purpose::{Purpose, DECORATIVE_LABEL};

/// What a picture looks like, small: its size and a 32 by 32 copy. The editor hands a picture
/// back re-encoded once it has drawn it, so its bytes are not the same picture to compare.
#[derive(Clone, Debug)]
struct Look {
    size: (u32, u32),
    small: Vec<u8>,
}

impl Look {
    fn of(bytes: &[u8]) -> Look {
        match image::load_from_memory(bytes) {
            Ok(img) => Look {
                size: (img.width(), img.height()),
                small: img.resize_exact(32, 32, image::imageops::FilterType::Triangle).to_rgb8().into_raw(),
            },
            // A kind that can't be decoded is only ever handed back as it was.
            Err(_) => Look { size: (0, 0), small: byte_hash(bytes).to_le_bytes().to_vec() },
        }
    }

    /// The same picture, allowing for two decoders rounding a JPEG differently.
    fn same(&self, other: &Look) -> bool {
        if self.size != other.size || self.small.len() != other.small.len() {
            return false;
        }
        if self.size == (0, 0) {
            return self.small == other.small;
        }
        let diffs = self.small.iter().zip(&other.small).map(|(a, b)| u32::from(a.abs_diff(*b)));
        let (total, worst) = diffs.fold((0, 0), |(t, w), d| (t + d, w.max(d)));
        total <= self.small.len() as u32 && worst <= 12
    }
}

fn byte_hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// Purposes of the pictures in one editor. Informative pictures are not listed.
#[derive(Clone, Default, Debug)]
pub(crate) struct PurposeMap {
    entries: Vec<(Look, Purpose)>,
    /// `Look`s already worked out, by the hash of the bytes.
    seen: std::collections::HashMap<u64, Look>,
}

impl PurposeMap {
    fn look(&mut self, bytes: &[u8]) -> Look {
        self.seen.entry(byte_hash(bytes)).or_insert_with(|| Look::of(bytes)).clone()
    }
    pub(crate) fn get(&mut self, bytes: &[u8]) -> Option<Purpose> {
        if self.entries.is_empty() {
            return None;
        }
        let look = self.look(bytes);
        self.entries.iter().find(|(l, _)| l.same(&look)).map(|(_, p)| *p)
    }
    pub(crate) fn set(&mut self, bytes: &[u8], purpose: Purpose) {
        let look = self.look(bytes);
        self.entries.retain(|(l, _)| !l.same(&look));
        if purpose != Purpose::Informative {
            self.entries.push((look, purpose));
        }
    }
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.seen.clear();
    }
}

/// The alternative text the editor holds for a picture: a decorative one has a label, so a
/// screen reader says what it is.
fn editor_alt(block: &scanmaster_core::Block) -> Option<&str> {
    if scanmaster_core::picture_purpose::of(block) == Purpose::Decorative {
        Some(DECORATIVE_LABEL)
    } else {
        block.image_alt.as_deref()
    }
}

/// Trait forwarder for `Arc<QtEditor>` - lets `EditorHandle::Qt`
/// return a Box<dyn EditorBackend> without an extra wrapper struct
/// at every call site. Only compiled with the qt-editor feature.
#[cfg(feature = "qt-editor")]
pub struct QtEditorRef(pub std::sync::Arc<QtEditor>);

#[cfg(feature = "qt-editor")]
impl EditorBackend for QtEditorRef {
    fn hwnd(&self) -> *mut c_void { self.0.hwnd() }
    fn set_plain_text(&self, text: &str) { self.0.set_plain_text(text) }
    fn insert_html(&self, html: &str) { self.0.insert_html(html) }
    fn load_html_document(&self, html: &str, images: &[LoadImage<'_>]) -> bool { self.0.load_html_document(html, images) }
    fn begin_html_load(&self, chunks: &[String], images: &[LoadImage<'_>]) -> bool { self.0.begin_html_load(chunks, images) }
    fn poll_html_load(&self) -> (i32, i32) { self.0.poll_html_load() }
    fn finish_html_load(&self) -> bool { self.0.finish_html_load() }
    fn cancel_html_load(&self) { self.0.cancel_html_load() }
    fn plain_text(&self) -> String { self.0.plain_text() }
    fn set_geometry(&self, x: i32, y: i32, w: i32, h: i32) { self.0.set_geometry(x, y, w, h) }
    fn selection(&self) -> SelectionRange { self.0.selection() }
    fn set_selection(&self, range: SelectionRange) { self.0.set_selection(range) }
    fn document_length(&self) -> i32 { self.0.document_length() }
    fn text_range(&self, range: SelectionRange) -> String { self.0.text_range(range) }
    fn insert_at_caret(&self, text: &str) { self.0.insert_at_caret(text) }
    fn replace_range(&self, range: SelectionRange, text: &str) { self.0.replace_range(range, text) }
    fn set_bold(&self, on: bool) { self.0.set_bold(on) }
    fn set_italic(&self, on: bool) { self.0.set_italic(on) }
    fn set_underline(&self, on: bool) { self.0.set_underline(on) }
    fn set_superscript(&self, on: bool) { self.0.set_superscript(on) }
    fn set_subscript(&self, on: bool) { self.0.set_subscript(on) }
    fn set_strikethrough(&self, on: bool) { self.0.set_strikethrough(on) }
    fn bilu_formatting(&self) -> BiluFormatting { self.0.bilu_formatting() }
    fn super_sub_strike(&self) -> SuperSubStrike { self.0.super_sub_strike() }
    fn set_font_family(&self, family: &str) { self.0.set_font_family(family) }
    fn set_font_size(&self, points: f64) { self.0.set_font_size(points) }
    fn font_family(&self) -> String { self.0.font_family() }
    fn font_size(&self) -> f64 { self.0.font_size() }
    fn set_alignment(&self, alignment: &str) { self.0.set_alignment(alignment) }
    fn alignment(&self) -> String { self.0.alignment() }
    fn set_foreground_color(&self, rgb: i32) { self.0.set_foreground_color(rgb) }
    fn set_highlight_color(&self, rgb: Option<i32>) { self.0.set_highlight_color(rgb) }
    fn foreground_color(&self) -> i32 { self.0.foreground_color() }
    fn highlight_color(&self) -> Option<i32> { self.0.highlight_color() }
    fn set_heading_level(&self, level: i32) { self.0.set_heading_level(level) }
    fn focus(&self) { self.0.focus() }
    fn is_dirty(&self) -> bool { self.0.is_dirty() }
    fn mark_dirty(&self) { self.0.mark_dirty() }
    fn purpose_map(&self) -> Option<&std::sync::Mutex<PurposeMap>> { self.0.purpose_map() }
    fn mark_clean(&self) { self.0.mark_clean() }
    fn set_read_only(&self, on: bool) { self.0.set_read_only(on) }
    fn is_read_only(&self) -> bool { self.0.is_read_only() }
    fn selected_text(&self) -> String { self.0.selected_text() }
    fn set_zoom_percent(&self, percent: i32) { self.0.set_zoom_percent(percent) }
    fn set_background_color(&self, rgb: Option<i32>) { self.0.set_background_color(rgb) }
    fn set_whole_document_font_and_color(&self, family: &str, points: Option<f64>, fore_rgb: Option<i32>) {
        self.0.set_whole_document_font_and_color(family, points, fore_rgb)
    }
    fn paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> { self.0.paragraph_style_ranges() }
    fn paragraph_languages(&self) -> Vec<(i32, i32, String)> { self.0.paragraph_languages() }
    fn insert_image_at_caret(&self, bytes: &[u8], alt_text: Option<&str>, width: Option<i32>, height: Option<i32>) {
        self.0.insert_image_at_caret(bytes, alt_text, width, height)
    }
    fn image_at(&self, position: i32) -> Option<ImageAt> { self.0.image_at(position) }
    fn structured_html(&self) -> Option<String> { self.0.structured_html() }
    fn announce(&self, text: &str) -> bool { self.0.announce(text) }
    fn elements(&self) -> Option<Vec<(i32, i32, i32)>> { self.0.elements() }
    fn context_menu_point(&self) -> Option<(i32, i32)> { self.0.context_menu_point() }
    fn set_spell_marks(&self, ranges: &[(i32, i32)]) -> bool { self.0.set_spell_marks(ranges) }
    fn set_reading_highlights(&self, ranges: &[(i32, i32, i32)]) { self.0.set_reading_highlights(ranges) }
    fn set_selection_direction(&self, rtl: bool) { self.0.set_selection_direction(rtl) }
    fn set_image_alt_text_at(&self, position: i32, alt_text: &str) -> bool { self.0.set_image_alt_text_at(position, alt_text) }
    // Was missing, so Format > Language did nothing on the Qt editor.
    fn set_selection_language(&self, lcid: i32) { self.0.set_selection_language(lcid) }
    fn insert_html_after_paragraph(&self, html: &str) -> bool { self.0.insert_html_after_paragraph(html) }
    fn insert_document_at_caret(&self, pages: &[scanmaster_core::Page], image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) -> bool {
        self.0.insert_document_at_caret(pages, image_data)
    }
    fn set_paragraph_style_name(&self, name: &str) { self.0.set_paragraph_style_name(name) }
    fn set_list_type(&self, list_type: i32) { self.0.set_list_type(list_type) }
    fn set_left_indent_twips(&self, twips: i32) { self.0.set_left_indent_twips(twips) }
    fn set_space_before_twips(&self, twips: i32) { self.0.set_space_before_twips(twips) }
    fn set_space_after_twips(&self, twips: i32) { self.0.set_space_after_twips(twips) }
    fn undo(&self) { self.0.undo() }
    fn redo(&self) { self.0.redo() }
    fn cut(&self) { self.0.cut() }
    fn delete_action(&self, action: DeleteAction) { self.0.delete_action(action) }
    fn capabilities(&self) -> Capabilities { Capabilities::all() }
    fn set_char_style(&self, name: Option<&str>) { self.0.set_char_style(name) }
    fn apply_char_styles(&self, spans: &[(i32, i32, Option<String>)]) -> usize { self.0.apply_char_styles(spans) }
    fn char_style_ranges(&self) -> Vec<(i32, i32, String)> { self.0.char_style_ranges() }
    fn char_style_at(&self, position: i32) -> Option<String> { self.0.char_style_at(position) }
    fn math_ranges(&self) -> Vec<(i32, i32)> { self.0.math_ranges() }
    fn set_comment(&self, id: Option<&str>) { self.0.set_comment(id) }
    fn comment_ranges(&self) -> Vec<(i32, i32, String)> { self.0.comment_ranges() }
    fn comment_at(&self, position: i32) -> Option<String> { self.0.comment_at(position) }
    fn set_bookmark(&self, name: Option<&str>) { self.0.set_bookmark(name) }
    fn bookmark_ranges(&self) -> Vec<(i32, i32, String)> { self.0.bookmark_ranges() }
    fn format_at(&self, position: i32) -> String { self.0.format_at(position) }
    fn table_cell_at(&self, position: i32) -> Option<TableCell> { self.0.table_cell_at(position) }
    fn move_to_cell(&self, forward: bool) -> bool { self.0.move_to_cell(forward) }
    fn move_cell(&self, direction: i32) -> bool { self.0.move_cell(direction) }
    fn table_command(&self, place: TableCommand) -> i32 { self.0.table_command(place) }
    fn table_action(&self, place: TableCommand, a: i32, b: i32) -> i32 { self.0.table_action(place, a, b) }
    fn set_table_properties(&self, title: &str, description: &str, first_column: bool, header_rows: i32, alignment: i32, borders: i32) -> i32 { self.0.set_table_properties(title, description, first_column, header_rows, alignment, borders) }
    fn math_at(&self, position: i32) -> Option<String> { self.0.math_at(position) }
    fn insert_math(&self, mathml: &str, text: &str) { self.0.insert_math(mathml, text) }
    fn set_equation_picture(&self, mathml: &str, svg: &str) { self.0.set_equation_picture(mathml, svg) }
    fn set_equation_wire(&self, path: &str) { self.0.set_equation_wire(path) }
    fn set_link(&self, url: Option<&str>) { self.0.set_link(url) }
    fn print_begin(&self, dpi_x: i32, dpi_y: i32, width_px: i32, height_px: i32) -> i32 { self.0.print_begin(dpi_x, dpi_y, width_px, height_px) }
    fn print_page_dom(&self, page: i32) -> i32 { self.0.print_page_dom(page) }
    fn print_render(&self, page: i32, src_y: i32, src_h: i32, out_w: i32, out_h: i32, bgra: &mut [u8]) -> bool { self.0.print_render(page, src_y, src_h, out_w, out_h, bgra) }
    fn print_end(&self) { self.0.print_end() }
    fn insert_link(&self, url: &str, text: &str) { self.0.insert_link(url, text) }
    fn link_ranges(&self) -> Vec<(i32, i32, String)> { self.0.link_ranges() }
    fn link_at(&self, position: i32) -> Option<String> { self.0.link_at(position) }
    fn copy(&self) { self.0.copy() }
    fn paste(&self) { self.0.paste() }
    fn select_all(&self) { self.0.select_all() }
    fn can_undo(&self) -> bool { self.0.can_undo() }
    fn can_redo(&self) -> bool { self.0.can_redo() }
}

/// Reads the `SCANMASTER_EDITOR` env var once and caches the result.
/// As of v2.22 the default is Qt. `SCANMASTER_EDITOR=richedit` is kept
/// as a one-release escape hatch for RichEdit-only debug builds; it
/// will be removed in the next release once the Qt path has soaked.
/// What an editor can do beyond plain text and basic formatting. The trait's methods for these
/// have defaults that do nothing, which looks like success; a command asks here first and says so
/// when the editor in use cannot do what it is asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub character_styles: bool,
    pub comments: bool,
    pub bookmarks: bool,
    pub hyperlinks: bool,
    pub math: bool,
    pub tables: bool,
    pub notes: bool,
}

impl Capabilities {
    pub const fn all() -> Self {
        Self { character_styles: true, comments: true, bookmarks: true, hyperlinks: true, math: true, tables: true, notes: true }
    }
}

pub fn active_backend_kind() -> BackendKind {
    use std::sync::OnceLock;
    static CACHED: OnceLock<BackendKind> = OnceLock::new();
    *CACHED.get_or_init(|| {
        match std::env::var("SCANMASTER_EDITOR").ok().as_deref() {
            Some("richedit") | Some("RichEdit") => BackendKind::RichEdit,
            Some("qt") | Some("Qt") | Some("QT") | None | Some("") => {
                #[cfg(feature = "qt-editor")]
                { BackendKind::Qt }
                #[cfg(not(feature = "qt-editor"))]
                {
                    eprintln!(
                        "[scanmaster-app] Qt editor requested but binary built without --features qt-editor; falling back to RichEdit"
                    );
                    BackendKind::RichEdit
                }
            }
            Some(other) => {
                eprintln!(
                    "[scanmaster-app] SCANMASTER_EDITOR={other:?} not recognised (expected \"qt\" or \"richedit\"); falling back to Qt"
                );
                #[cfg(feature = "qt-editor")]
                { BackendKind::Qt }
                #[cfg(not(feature = "qt-editor"))]
                { BackendKind::RichEdit }
            }
        }
    })
}

/// An image to place into a document loaded with `load_html_document`.
pub struct LoadImage<'a> {
    pub bytes: &'a [u8],
    pub alt: Option<&'a str>,
    pub width: i32,
    pub height: i32,
}

/// What Edit > Delete and its relatives remove (the selection, if there is
/// one, for all of them), as the editing keys do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteAction {
    /// Delete: the character after the caret.
    Delete = 0,
    /// Backspace: the character before the caret.
    Backspace = 1,
    /// Ctrl+Delete: to the start of the next word.
    WordRight = 2,
    /// Ctrl+Backspace: to the start of the word.
    WordLeft = 3,
}

/// A minimal cross-backend selection state.
/// A table cell where the cursor is: its row and column (from 0), the
/// table's size and header rows, the column's header text (empty in a
/// header row) and the cell's own text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TableCell {
    pub row: i32,
    pub column: i32,
    pub rows: i32,
    pub columns: i32,
    pub header_rows: i32,
    pub header: String,
    pub text: String,
    /// How many columns and rows the cell covers (more than 1 when merged).
    pub column_span: i32,
    pub row_span: i32,
    /// Horizontal alignment (0 left, 1 center, 2 right, 3 justified) and
    /// vertical (0 top, 1 middle, 2 bottom) of the cell.
    pub h_align: i32,
    pub v_align: i32,
    /// The text of the first cell of the cell's row (empty in the first column).
    pub row_header: String,
    /// The table's title and description (alternative text), and whether its
    /// first column holds the rows' headers.
    pub title: String,
    pub description: String,
    pub first_column_header: bool,
    /// The width of the cell's column in twips (0 when the contents decide),
    /// the table's alignment (0 left, 1 centre, 2 right), whether it has
    /// borders, and the cell's background colour as `RRGGBB` (empty for none).
    pub column_width: i32,
    pub align: i32,
    pub borders: bool,
    pub shade: String,
}

impl TableCell {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let mut p = s.splitn(19, '\t');
        let mut num = || p.next()?.trim().parse::<i32>().ok();
        let (row, column, rows, columns, header_rows) = (num()?, num()?, num()?, num()?, num()?);
        let header = p.next().unwrap_or("").to_string();
        let text = p.next().unwrap_or("").to_string();
        let column_span = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(1);
        let row_span = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(1);
        let h_align = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let v_align = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let row_header = p.next().unwrap_or("").to_string();
        let title = p.next().unwrap_or("").to_string();
        let description = p.next().unwrap_or("").to_string();
        let first_column_header = p.next().is_some_and(|v| v.trim() == "1");
        let column_width = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let align = p.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        let borders = p.next().is_none_or(|v| v.trim() != "0");
        let shade = p.next().unwrap_or("").trim().to_string();
        Some(TableCell { row, column, rows, columns, header_rows, header, text, column_span, row_span, h_align, v_align, row_header, title, description, first_column_header, column_width, align, borders, shade })
    }

    /// What is said on reaching the table: "Table Sales. Monthly figures." (its
    /// title and description), or nothing when it has neither.
    pub(crate) fn intro(&self) -> Option<String> {
        let (title, description) = (self.title.trim(), self.description.trim());
        match (title.is_empty(), description.is_empty()) {
            (true, true) => None,
            (false, true) => Some(format!("Table {title}.")),
            (true, false) => Some(format!("Table. {description}.")),
            (false, false) => Some(format!("Table {title}. {description}.")),
        }
    }

    /// What is said on request (Table > Read Position in Table):
    /// "Row 3 of 8, column 2 of 4, Age: 31, merged across 2 columns". The row
    /// header (the first cell of the row) is only named when `row_headers`.
    pub(crate) fn position_report(&self, row_headers: bool) -> String {
        let text = if self.text.trim().is_empty() { "blank" } else { self.text.trim() };
        let mut out = self.intro().map(|i| format!("{i} ")).unwrap_or_default();
        out.push_str(&format!("Row {} of {}, column {} of {}", self.row + 1, self.rows, self.column + 1, self.columns));
        let in_header = self.row < self.header_rows;
        let mut names = Vec::new();
        if in_header {
            names.push("header row".to_string());
        } else if !self.header.trim().is_empty() {
            names.push(self.header.trim().to_string());
        }
        if row_headers && self.column > 0 && !self.row_header.trim().is_empty() {
            names.push(format!("row header {}", self.row_header.trim()));
        }
        out.push_str(", ");
        if names.is_empty() {
            out.push_str(text);
        } else {
            out.push_str(&format!("{}: {text}", names.join(", ")));
        }
        match (self.column_span > 1, self.row_span > 1) {
            (true, true) => out.push_str(&format!(", merged across {} columns and down {} rows", self.column_span, self.row_span)),
            (true, false) => out.push_str(&format!(", merged across {} columns", self.column_span)),
            (false, true) => out.push_str(&format!(", merged down {} rows", self.row_span)),
            _ => {}
        }
        if self.h_align != 0 || self.v_align != 0 {
            let vertical = ["top", "middle", "bottom"][self.v_align.clamp(0, 2) as usize];
            let horizontal = ["left", "center", "right", "justified"][self.h_align.clamp(0, 3) as usize];
            out.push_str(&format!(", aligned {vertical} {horizontal}"));
        }
        out.push('.');
        out
    }

    /// What is said on moving to it: "Age: 31, row 2, column 2".
    pub(crate) fn describe(&self) -> String {
        let text = if self.text.trim().is_empty() { "blank" } else { self.text.trim() };
        let header = self.header.trim();
        let what = if header.is_empty() { text.to_string() } else { format!("{header}: {text}") };
        format!("{what}, row {}, column {}", self.row + 1, self.column + 1)
    }
}

/// Where Insert > Table Rows and Columns puts them (the shim's numbers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TableCommand {
    RowsAbove = 1,
    RowsBelow = 2,
    ColumnsLeft = 3,
    ColumnsRight = 4,
    CellsRight = 5,
    CellsDown = 6,
    SelectCell = 7,
    SelectRow = 8,
    SelectColumn = 9,
    SelectTable = 10,
    DeleteCellsLeft = 11,
    DeleteCellsUp = 12,
    DeleteRows = 13,
    DeleteColumns = 14,
    DeleteTable = 15,
    Merge = 16,
    Split = 17,
    AlignTopLeft = 18,
    AlignTopCenter = 19,
    AlignTopRight = 20,
    AlignMiddleLeft = 21,
    AlignMiddleCenter = 22,
    AlignMiddleRight = 23,
    AlignBottomLeft = 24,
    AlignBottomCenter = 25,
    AlignBottomRight = 26,
    HeaderRow = 27,
    ToText = 28,
    FromText = 29,
    Sort = 30,
    MoveRowUp = 31,
    MoveRowDown = 32,
    SumAbove = 33,
    SumLeft = 34,
    PasteRowsAbove = 35,
    PasteRowsBelow = 36,
    PasteColumnsLeft = 37,
    PasteColumnsRight = 38,
    PasteCells = 39,
    CutRows = 40,
    CutColumns = 41,
    /// Not a command: asks what the clipboard holds (0 no table cells, 1 whole
    /// rows, 2 other cells), for Ctrl+V in a table.
    ClipKind = 42,
    GoToCell = 43,
    FirstInRow = 44,
    LastInRow = 45,
    FirstInColumn = 46,
    LastInColumn = 47,
    SplitTable = 48,
    AverageAbove = 50,
    AverageLeft = 51,
    CountAbove = 52,
    CountLeft = 53,
    MinimumAbove = 54,
    MinimumLeft = 55,
    MaximumAbove = 56,
    MaximumLeft = 57,
    FillDown = 58,
    FillRight = 59,
    /// The width of the selected columns (`a` in twips, 0 as the contents need).
    ColumnWidth = 61,
    DistributeColumns = 62,
    AutoFit = 63,
    /// `a`: 0 left, 1 centre, 2 right.
    TableAlign = 64,
    /// `a`: 1 borders, 0 none.
    TableBorders = 65,
    /// `a`: 0xRRGGBB, or -1 for none.
    Shading = 66,
}

/// Twips as points for speech: "144 points", "1 point", "36.5 points".
pub(crate) fn points_text(twips: i32) -> String {
    let pt = f64::from(twips) / 20.0;
    if (pt - 1.0).abs() < 0.005 {
        "1 point".to_string()
    } else if (pt - pt.round()).abs() < 0.005 {
        format!("{} points", pt.round() as i64)
    } else {
        format!("{pt:.1} points")
    }
}

/// The colours Table > Shading offers: (name, 0xRRGGBB); the first is none.
pub(crate) const SHADES: [(&str, i32); 7] = [
    ("None", -1),
    ("Light yellow", 0xFFFFCC),
    ("Light blue", 0xCCE5FF),
    ("Light green", 0xD5F5D5),
    ("Light red", 0xFFD6D6),
    ("Light grey", 0xE6E6E6),
    ("Dark grey", 0x808080),
];

impl TableCommand {
    /// The command with the shim's number `n`.
    pub(crate) fn from_number(n: i32) -> Option<Self> {
        use TableCommand::*;
        const ALL: [TableCommand; 64] = [
            RowsAbove, RowsBelow, ColumnsLeft, ColumnsRight, CellsRight, CellsDown, SelectCell, SelectRow, SelectColumn, SelectTable,
            DeleteCellsLeft, DeleteCellsUp, DeleteRows, DeleteColumns, DeleteTable, Merge, Split, AlignTopLeft, AlignTopCenter,
            AlignTopRight, AlignMiddleLeft, AlignMiddleCenter, AlignMiddleRight, AlignBottomLeft, AlignBottomCenter, AlignBottomRight,
            HeaderRow, ToText, FromText, Sort, MoveRowUp, MoveRowDown, SumAbove, SumLeft, PasteRowsAbove, PasteRowsBelow,
            PasteColumnsLeft, PasteColumnsRight, PasteCells, CutRows, CutColumns, ClipKind, GoToCell, FirstInRow, LastInRow,
            FirstInColumn, LastInColumn, SplitTable, AverageAbove, AverageLeft, CountAbove, CountLeft, MinimumAbove,
            MinimumLeft, MaximumAbove, MaximumLeft, FillDown, FillRight, ColumnWidth, DistributeColumns, AutoFit, TableAlign,
            TableBorders, Shading,
        ];
        ALL.iter().copied().find(|c| *c as i32 == n && *c != ClipKind)
    }

    /// Whether it changes the document (selecting doesn't).
    pub(crate) fn changes_the_table(self) -> bool {
        !matches!(self, TableCommand::SelectCell | TableCommand::SelectRow | TableCommand::SelectColumn | TableCommand::SelectTable | TableCommand::ClipKind | TableCommand::GoToCell | TableCommand::FirstInRow | TableCommand::LastInRow | TableCommand::FirstInColumn | TableCommand::LastInColumn)
    }

    /// The formula commands past Sum: (what it is called, "above" or "to the left").
    fn formula_parts(self) -> Option<(&'static str, &'static str)> {
        use TableCommand::*;
        Some(match self {
            AverageAbove => ("Average", "above"),
            AverageLeft => ("Average", "to the left"),
            CountAbove => ("Count", "above"),
            CountLeft => ("Count", "to the left"),
            MinimumAbove => ("Minimum", "above"),
            MinimumLeft => ("Minimum", "to the left"),
            MaximumAbove => ("Maximum", "above"),
            MaximumLeft => ("Maximum", "to the left"),
            _ => return None,
        })
    }

    /// The alignment commands: ("top", "left") and so on.
    fn alignment(self) -> Option<(&'static str, &'static str)> {
        let n = self as i32;
        if !(18..=26).contains(&n) {
            return None;
        }
        let vertical = ["top", "middle", "bottom"][((n - 18) / 3) as usize];
        let horizontal = ["left", "center", "right"][((n - 18) % 3) as usize];
        Some((vertical, horizontal))
    }

    /// What is said once it is done. `result` is what the editor returned,
    /// `before` the cell the cursor was in, `now` the one it is in (the first
    /// selected one; None once the table is gone):
    /// "Row inserted below. Age: blank, row 3, column 2. The table has 4 rows."
    pub(crate) fn announcement(self, result: i32, before: &TableCell, now: Option<&TableCell>) -> String {
        self.announcement_with(result, before, now, 0, 0)
    }

    /// The same for the commands that were given numbers (`a`, `b` as sent to
    /// the editor).
    pub(crate) fn announcement_with(self, result: i32, before: &TableCell, now: Option<&TableCell>, a: i32, b: i32) -> String {
        use TableCommand::*;
        if result == -5 || self == DeleteTable {
            return "Table deleted.".to_string();
        }
        if self == ToText {
            let how = ["separated by tabs", "one to a paragraph", "separated by commas", "separated by semicolons"][a.clamp(0, 3) as usize];
            return format!("Table converted to text. The {result} cells are {how}.");
        }
        if self == SplitTable {
            let rows = if result == 1 { "1 row".to_string() } else { format!("{result} rows") };
            return format!("Table split. The new table below has {rows}. The cursor is in the paragraph between the tables.");
        }
        let Some(cell) = now else { return "Done.".to_string() };
        let many_n = |n: i32, what: &str| if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") };
        match self {
            Merge => return format!("{} merged into one. {}.", many_n(result, "cell"), cell.describe()),
            Split => {
                return format!(
                    "Cell split into {}. {}. The table has {}, {}.",
                    many_n(result, "cell"),
                    cell.describe(),
                    many_n(cell.rows, "row"),
                    many_n(cell.columns, "column")
                )
            }
            HeaderRow => {
                return if result > 0 {
                    format!("Header row on: the first {} {} the column headers.", many_n(result, "row"), if result == 1 { "is" } else { "are" })
                } else {
                    "Header row off.".to_string()
                }
            }
            FromText => return format!("Text converted to a table: {}, {}.", many_n(cell.rows, "row"), many_n(cell.columns, "column")),
            Sort => {
                // Up to three keys: the columns packed in `a`, two flag bits each in `b`.
                let mut keys = vec![(if a < 0 { before.column } else { a & 0xFF }, b & 3)];
                for k in 1..3 {
                    let stored = if a > 0 { (a >> (8 * k)) & 0xFF } else { 0 };
                    if stored > 0 {
                        keys.push((stored - 1, (b >> (2 * k)) & 3));
                    }
                }
                let said: Vec<String> = keys
                    .iter()
                    .map(|(column, flags)| {
                        format!("column {}, {}, {}", column + 1, if flags & 1 != 0 { "descending" } else { "ascending" }, if flags & 2 != 0 { "as numbers" } else { "as text" })
                    })
                    .collect();
                let only = if b & 64 != 0 && result < cell.rows { ", selected rows only" } else { "" };
                return format!("{} sorted by {}{only}. {}.", many_n(result, "row"), said.join("; then "), cell.describe());
            }
            MoveRowUp | MoveRowDown => {
                let way = if self == MoveRowUp { "up" } else { "down" };
                return format!("{} moved {way}. {}. Row {} of {}.", many_n(result, "row"), cell.describe(), cell.row + 1, cell.rows);
            }
            SumAbove | SumLeft => {
                let way = if self == SumAbove { "above" } else { "to the left" };
                return format!("Sum {} inserted, adding {} {way}.", cell.text.trim(), many_n(result, "number"));
            }
            GoToCell | FirstInRow | LastInRow | FirstInColumn | LastInColumn => return format!("{}.", cell.describe()),
            AverageAbove | AverageLeft | CountAbove | CountLeft | MinimumAbove | MinimumLeft | MaximumAbove | MaximumLeft => {
                let (name, way) = self.formula_parts().unwrap_or(("Result", "above"));
                return format!("{name} {} inserted, from {} {way}.", cell.text.trim(), many_n(result, "number"));
            }
            ColumnWidth => {
                let columns = many_n(result, "column");
                return if a <= 0 { format!("{columns} as wide as the contents need.") } else { format!("{columns} {} wide.", points_text(a)) };
            }
            DistributeColumns => return format!("{} spread to the same width.", many_n(result, "column")),
            AutoFit => return "The table is as wide as its contents need.".to_string(),
            TableAlign => return format!("Table aligned {}.", ["left", "center", "right"][a.clamp(0, 2) as usize]),
            TableBorders => return if a != 0 { "Table borders on.".to_string() } else { "Table borders off.".to_string() },
            Shading => {
                let name = SHADES.iter().find(|s| s.1 == a).map_or("that colour", |s| s.0).to_lowercase();
                return if a < 0 { format!("Shading taken off {}.", many_n(result, "cell")) } else { format!("{} shaded {name}.", many_n(result, "cell")) };
            }
            FillDown | FillRight => {
                let way = if self == FillDown { "down" } else { "right" };
                return format!("{} filled {way}. {}.", many_n(result, "cell"), cell.describe());
            }
            PasteRowsAbove | PasteRowsBelow => {
                let place = if self == PasteRowsAbove { "above" } else { "below" };
                return format!("{} pasted {place}. {}. The table has {}.", many_n(result, "row"), cell.describe(), many_n(cell.rows, "row"));
            }
            PasteColumnsLeft | PasteColumnsRight => {
                let place = if self == PasteColumnsLeft { "to the left" } else { "to the right" };
                return format!("{} pasted {place}. {}. The table has {}.", many_n(result, "column"), cell.describe(), many_n(cell.columns, "column"));
            }
            PasteCells => {
                let grown = if cell.rows > before.rows { format!(" {} added at the end.", many_n(cell.rows - before.rows, "row")) } else { String::new() };
                return format!("{} pasted over the cells from here.{grown} {}.", many_n(result, "cell"), cell.describe());
            }
            CutRows => return format!("{} cut to the clipboard. {}. The table has {}.", many_n(result, "row"), cell.describe(), many_n(cell.rows, "row")),
            CutColumns => return format!("{} cut to the clipboard. {}. The table has {}.", many_n(result, "column"), cell.describe(), many_n(cell.columns, "column")),
            _ => {}
        }
        if let Some((vertical, horizontal)) = self.alignment() {
            return format!("{} aligned {vertical} {horizontal}.", many_n(result, "cell"));
        }
        let number = |one: &str, many: &str| if result == 1 { one.to_string() } else { format!("{result} {many}") };
        let text = |c: &TableCell| if c.text.trim().is_empty() { "blank".to_string() } else { c.text.trim().to_string() };
        let many = |n: i32, what: &str| if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") };
        let size = format!("{}, {}", many(cell.rows, "row"), many(cell.columns, "column"));
        match self {
            SelectCell => format!("Cell selected: {}.", cell.describe()),
            SelectRow => {
                let rows = result / cell.columns.max(1);
                if rows > 1 {
                    format!("{rows} rows selected, rows {} to {}.", cell.row + 1, cell.row + rows)
                } else {
                    format!("Row {} selected.", cell.row + 1)
                }
            }
            SelectColumn => {
                let columns = result / cell.rows.max(1);
                if columns > 1 {
                    format!("{columns} columns selected, columns {} to {}.", cell.column + 1, cell.column + columns)
                } else if cell.header_rows > 0 {
                    // The first selected cell is the top one: in a header row
                    // its text is the column's name.
                    format!("Column {}, {}, selected.", cell.column + 1, text(cell))
                } else {
                    format!("Column {} selected.", cell.column + 1)
                }
            }
            SelectTable => format!("Table selected: {size}."),
            DeleteCellsLeft | DeleteCellsUp => {
                let way = if self == DeleteCellsLeft { "left" } else { "up" };
                format!("{} deleted, cells moved {way}. {}.", number("Cell", "cells"), cell.describe())
            }
            DeleteRows => {
                let header = if cell.header_rows < before.header_rows { " A header row was deleted." } else { "" };
                format!("{} deleted.{header} {}. The table has {}.", number("Row", "rows"), cell.describe(), many(cell.rows, "row"))
            }
            DeleteColumns => format!("{} deleted. {}. The table has {}.", number("Column", "columns"), cell.describe(), many(cell.columns, "column")),
            CellsRight | CellsDown => {
                let way = if self == CellsRight { "right" } else { "down" };
                let grown = if cell.columns > before.columns {
                    format!(" A column was added at the end; the table has {} columns.", cell.columns)
                } else if cell.rows > before.rows {
                    format!(" A row was added at the end; the table has {} rows.", cell.rows)
                } else {
                    String::new()
                };
                format!("{} inserted, cells moved {way}. {}.{grown}", number("Cell", "cells"), cell.describe())
            }
            RowsAbove | RowsBelow | ColumnsLeft | ColumnsRight => {
                let (one, plural, place, line, total) = match self {
                    RowsAbove => ("Row", "rows", "above", "row", cell.rows),
                    RowsBelow => ("Row", "rows", "below", "row", cell.rows),
                    ColumnsLeft => ("Column", "columns", "to the left", "column", cell.columns),
                    _ => ("Column", "columns", "to the right", "column", cell.columns),
                };
                let header = if matches!(self, RowsAbove | RowsBelow) && cell.row < cell.header_rows {
                    if result == 1 { " Header row." } else { " Header rows." }
                } else {
                    ""
                };
                format!("{} inserted {place}.{header} {}. The table has {}.", number(one, plural), cell.describe(), many(total, line))
            }
            _ => unreachable!(),
        }
    }

    /// Why nothing was done (`result` from the editor is not above 0).
    pub(crate) fn refusal(self, result: i32) -> &'static str {
        use TableCommand::*;
        match (self, result) {
            (_, -1) => "The document is read-only.",
            (Merge, -8) => "Select two or more cells to merge first: Shift with the arrow keys, or Select Row or Select Column on the Table menu.",
            (Merge, -3) => "Cells in the header rows and in the body can't be merged together.",
            (Split, -11) => "The cell isn't merged. Choose how many columns or rows to split it into.",
            (FromText, -9) => "Select the text to convert to a table first.",
            (FromText, -10) => "That text is already in a table.",
            (Sort, -12) => "There are no rows to sort. Only the rows below the header row are sorted.",
            (Sort, -2) => "Merged cells are in the way. A table with merged cells can't be sorted.",
            (MoveRowUp | MoveRowDown, -2) => "Merged cells are in the way. Those rows can't be moved.",
            (MoveRowUp, -14) => "The row is already the first.",
            (MoveRowDown, -14) => "The row is already the last.",
            (MoveRowUp | MoveRowDown, -3) => "A row can't move into or out of the header rows. Turn the header row off first.",
            (PasteRowsAbove | PasteRowsBelow | PasteColumnsLeft | PasteColumnsRight | PasteCells, -15) => {
                "Nothing to paste. Select cells, a row or a column in a table and copy or cut them first."
            }
            (PasteRowsAbove | PasteRowsBelow, -3) => "Rows can't be pasted among the header rows. Paste below the header row instead.",
            (PasteRowsAbove | PasteRowsBelow | PasteColumnsLeft | PasteColumnsRight, -2) => {
                "A merged cell is in the way. Paste next to it instead."
            }
            (PasteCells, -2) => "Merged cells are in the way. The cells can't be pasted over them.",
            (GoToCell, -17) => "That cell isn't in the table.",
            (SplitTable, -3) => "A table can't be split in its first row or among its header rows. Put the cursor in a body row.",
            (SplitTable, -2) => "A merged cell reaches over that row. Split the table somewhere else.",
            (FillDown | FillRight, -16) => "Nothing to fill. Select cells, or put the cursor in a cell with one above (or to its left) to copy.",
            (FillDown | FillRight, -2) => "Merged cells are in the way, so the cells can't be filled.",
            (AverageAbove | CountAbove | MinimumAbove | MaximumAbove, -7) => "There are no numbers above.",
            (AverageLeft | CountLeft | MinimumLeft | MaximumLeft, -7) => "There are no numbers to the left.",
            (SumAbove, -7) => "There are no numbers above to add.",
            (SumLeft, -7) => "There are no numbers to the left to add.",
            (_, -2) if self.is_cell_delete() => "Merged cells are in the way. A cell can't be deleted here.",
            (_, -2) => "Merged cells are in the way. A cell can't be inserted here.",
            (DeleteCellsUp, -3) => "A header cell can't be deleted by moving cells up. Use Delete Rows.",
            (_, -3) => "A header cell can't be moved down. Use Insert Rows Above or Below.",
            (_, -4) => "The cell is blank, so there is nothing to select.",
            _ => "Not in a table. Move the cursor into a table cell first.",
        }
    }

    /// Whether the editor's answer means the command was carried out. Turning the header row off answers -6,
    /// which used to be taken for a refusal and said "Not in a table".
    pub(crate) fn succeeded(self, result: i32) -> bool {
        result > 0 || (self == TableCommand::HeaderRow && result == -6)
    }

    fn is_cell_delete(self) -> bool {
        matches!(self, TableCommand::DeleteCellsLeft | TableCommand::DeleteCellsUp)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionRange {
    pub start: i32,
    pub end: i32,
}

/// Tri-state Bold / Italic / Underline read back from the selection.
/// `None` means the selection contains a mix of that attribute's
/// values (matches RichEditBridge's `SelectionFormatting` semantics).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BiluFormatting {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
}

/// A search match returned by `find_next`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindMatch {
    pub start: i32,
    pub end: i32,
}

/// An embedded image discovered at a caret position. `bytes` is the
/// raw image file content (PNG/JPEG/etc.) suitable for feeding to a
/// vision model or writing to disk.
#[derive(Debug, Clone)]
pub struct ImageAt {
    pub alt_text: Option<String>,
    pub bytes: Vec<u8>,
}

/// Companion tri-state view for the other three per-selection char
/// attributes callers usually flip together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperSubStrike {
    pub superscript: Option<bool>,
    pub subscript: Option<bool>,
    pub strikethrough: Option<bool>,
}

/// Windows LCID -> BCP-47 tag ("fr-FR"); empty for 0 / unknown.
pub(crate) fn lcid_to_tag(lcid: i32) -> String {
    if lcid <= 0 {
        return String::new();
    }
    let mut buf = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
    let n = unsafe { windows::Win32::Globalization::LCIDToLocaleName(lcid as u32, Some(&mut buf), 0) };
    if n <= 1 { String::new() } else { String::from_utf16_lossy(&buf[..(n - 1) as usize]) }
}

/// Page-break marker in the Qt shim's structured HTML export.
const STRUCTURED_PAGE_BREAK: &str = "<!--smqh-page-->";

/// Turns the editor's structured HTML export back into a `Document`: one page
/// per `<!--smqh-page-->`, parsed by the shared HTML importer. Images arrive as
/// `<img src="smqh-pos:N">`; their bytes come from `image_at(N)` and are
/// stored as `images/imageK.<ext>`, the same keys the old save path used.
pub(crate) fn document_from_structured_html(
    html: &str,
    image_at: impl Fn(i32) -> Option<ImageAt>,
) -> (scanmaster_core::Document, std::collections::HashMap<String, Vec<u8>>) {
    use scanmaster_core::{Block, BlockType, Document, Page};

    // Every space the editor saved is one the user has (indented code, two spaces), but the
    // web page reader collapses them: they cross it as private-use characters.
    const SPACE: char = '\u{E000}';
    const TAB: char = '\u{E001}';
    fn protect_spaces(html: &str) -> String {
        let mut out = String::with_capacity(html.len());
        let (mut tag, mut quote) = (false, None::<char>);
        for c in html.chars() {
            match (tag, quote) {
                (true, Some(q)) => {
                    if c == q { quote = None; }
                }
                (true, None) => match c {
                    '"' | '\'' => quote = Some(c),
                    '>' => tag = false,
                    _ => {}
                },
                (false, _) => {
                    // A comment may hold quotes and brackets; it is not a tag to track.
                    if c == '<' { tag = true; }
                }
            }
            out.push(match c {
                ' ' if !tag => SPACE,
                '\t' if !tag => TAB,
                c => c,
            });
        }
        out
    }
    fn restore_spaces(blocks: &mut [Block]) {
        for block in blocks {
            for run in &mut block.runs {
                if run.text.contains([SPACE, TAB]) {
                    run.text = run.text.replace(SPACE, " ").replace(TAB, "\t");
                }
            }
            for row in block.table_rows.iter_mut().flatten() {
                for cell in row {
                    restore_spaces(cell);
                }
            }
        }
    }

    fn resolve_images(
        blocks: Vec<Block>,
        image_at: &dyn Fn(i32) -> Option<ImageAt>,
        image_data: &mut std::collections::HashMap<String, Vec<u8>>,
    ) -> Vec<Block> {
        let mut out = Vec::with_capacity(blocks.len());
        for mut block in blocks {
            if let Some(rows) = block.table_rows.take() {
                block.table_rows = Some(
                    rows.into_iter()
                        .map(|row| row.into_iter().map(|cell| resolve_images(cell, image_at, image_data)).collect())
                        .collect(),
                );
            }
            if block.block_kind == BlockType::Image {
                let pos = block
                    .image_path
                    .as_deref()
                    .and_then(|p| p.strip_prefix("smqh-pos:"))
                    .and_then(|n| n.parse::<i32>().ok());
                // An image whose bytes can't be fetched is dropped, as before.
                let Some(img) = pos.and_then(|p| image_at(p)) else { continue };
                let ext = if scanmaster_core::ai::sniff_image_mime(&img.bytes) == "image/jpeg" { "jpg" } else { "png" };
                let key = format!("images/image{}.{ext}", image_data.len() + 1);
                image_data.insert(key.clone(), img.bytes);
                block.image_path = Some(key);
                block.image_alt = img.alt_text.or(block.image_alt.filter(|a| !a.is_empty()));
            }
            out.push(block);
        }
        out
    }

    let body = html.trim();
    let body = body.strip_prefix("<html><body>").unwrap_or(body);
    let body = body.strip_suffix("</body></html>").unwrap_or(body);
    let mut image_data = std::collections::HashMap::new();
    let pages: Vec<Page> = body
        .split(STRUCTURED_PAGE_BREAK)
        .map(|part| {
            let mut blocks: Vec<Block> = scanmaster_core::html::import_html(&protect_spaces(part), "")
                .pages
                .into_iter()
                .flat_map(|p| p.blocks)
                .collect();
            restore_spaces(&mut blocks);
            Page { blocks: resolve_images(blocks, &image_at, &mut image_data), ..Default::default() }
        })
        .collect();
    (Document { pages, ..Default::default() }, image_data)
}

/// Build the HTML for `pages` as one or more complete HTML documents (each
/// holding at most `max_blocks` blocks), plus the images whose placeholder
/// characters they contain, in document order. Chunks are meant to be appended
/// in order; a large document is split so it can be built in the background with
/// progress. Carried over: headings, bullet lists, quotes, tables, alignment, images,
/// page breaks, and bold/italic/underline/strike/super/subscript.
pub(crate) fn build_html_chunks<'a>(
    pages: &'a [scanmaster_core::Page],
    image_data: Option<&'a std::collections::HashMap<String, Vec<u8>>>,
    max_blocks: usize,
) -> (Vec<String>, Vec<(&'a scanmaster_core::Block, &'a [u8])>) {
    use scanmaster_core::{Block, BlockType, Run};

        fn esc(s: &str, out: &mut String) {
            for ch in s.chars() {
                match ch {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    // A line break inside a paragraph (a code block's lines, a soft
                    // break): Qt keeps it as a line separator and saves it back.
                    '\n' => out.push_str("<br />"),
                    '\r' => {}
                    c => out.push(c),
                }
            }
        }
        /// Text `strip_control_chars` would spoil: the line breaks stay.
        fn clean_text(text: &str) -> String {
            text.replace("\r\n", "\n").split(['\n', '\r']).map(scanmaster_core::dom::strip_control_chars).collect::<Vec<_>>().join("\n")
        }
        /// Whether the text has spacing HTML would collapse (a code block's indentation).
        fn keeps_spaces(runs: &[Run]) -> bool {
            let text: String = runs.iter().map(|r| r.text.as_str()).collect();
            text.starts_with([' ', '\t']) || text.contains("  ") || text.contains("\n ") || text.contains('\t')
        }
        fn run_css(run: &Run) -> String {
            use scanmaster_core::safe_markup::{css_colour, css_font_name};
            let mut css = String::new();
            if let Some(face) = run.font_face.as_deref().map(css_font_name).filter(|f| !f.is_empty()) {
                css.push_str(&format!("font-family:'{face}';"));
            }
            if let Some(size) = run.font_size.filter(|s| *s > 0) {
                css.push_str(&format!("font-size:{}pt;", size as f64 / 2.0));
            }
            // Black is the editor's own text colour (and would vanish on a dark theme).
            if let Some(colour) = run.colour.as_deref().and_then(css_colour).filter(|c| !c.eq_ignore_ascii_case("#000000")) {
                css.push_str(&format!("color:{colour};"));
            }
            if let Some(colour) = run.highlight.as_deref().and_then(css_colour) {
                css.push_str(&format!("background-color:{colour};"));
            }
            css
        }
        fn runs_html(runs: &[Run], out: &mut String) -> bool {
            let mut any = false;
            for run in runs {
                let cleaned = clean_text(&run.text);
                if cleaned.is_empty() {
                    continue;
                }
                any = true;
                let sup = run.superscript || run.note_ref.is_some();
                let tags: [(bool, &str); 6] = [
                    (run.bold, "b"),
                    (run.italic, "i"),
                    (run.underline, "u"),
                    (run.strikethrough, "s"),
                    (sup, "sup"),
                    (run.subscript && !sup, "sub"),
                ];
                // A character style, or an equation's MathML, travels as an
                // anchor name, which Qt's HTML reader keeps; the editor turns
                // it into the style or the equation.
                let math = run.math.as_deref().filter(|m| !m.is_empty());
                let char_style = run.char_style.as_deref().filter(|s| !s.is_empty());
                let mut anchors: Vec<(&str, &str)> = Vec::new();
                // A comment on the text, as an anchor of its own around the
                // others (Qt keeps every name of nested anchors).
                if let Some(name) = run.bookmark.as_deref().filter(|s| !s.is_empty()) {
                    anchors.push(("smqhbm:", name));
                }
                if let Some(id) = run.comment_id.as_deref().filter(|s| !s.is_empty()) {
                    anchors.push(("smqhcmt:", id));
                }
                if let Some(url) = run.link.as_deref().filter(|s| !s.is_empty()) {
                    anchors.push(("smqhlnk:", url));
                }
                if let Some(id) = run.note_ref.as_deref().filter(|s| !s.is_empty()) {
                    anchors.push(("smqhnote:", id));
                }
                match (math, char_style) {
                    (Some(m), _) => anchors.push(("smqhmath:", m)),
                    (None, Some(cs)) => anchors.push(("smqhcs:", cs)),
                    _ => {}
                }
                // Its length too: Qt gives the anchor's names to its first
                // character only, so the editor needs to know how far it goes.
                for (prefix, value) in &anchors {
                    out.push_str("<a name=\"");
                    out.push_str(prefix);
                    out.push_str(&format!("{}:", cleaned.encode_utf16().count()));
                    for b in value.bytes() {
                        if b.is_ascii_alphanumeric() { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
                    }
                    out.push_str("\">");
                }
                // The text's own font, size and colours; the editor remembers them for saving.
                let css = run_css(run);
                if !css.is_empty() {
                    out.push_str(&format!("<span style=\"{css}\">"));
                }
                for (on, t) in tags.iter() {
                    if *on { out.push('<'); out.push_str(t); out.push('>'); }
                }
                esc(&cleaned, out);
                for (on, t) in tags.iter().rev() {
                    if *on { out.push_str("</"); out.push_str(t); out.push('>'); }
                }
                if !css.is_empty() {
                    out.push_str("</span>");
                }
                for _ in &anchors {
                    out.push_str("</a>");
                }
            }
            any
        }
        // A table keeps its text in `table_rows`, not `runs`, so it needs its
        // own path: `block_html` would see no runs and drop the whole table
        // (which silently lost every table from Markdown/HTML/EPUB/cloud OCR
        // imports on the way into the editor).
        fn table_html(block: &Block, rows: &[Vec<Vec<Block>>], header_rows: i32, out: &mut String) {
            out.push_str("<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\">");
            // Header rows go in <thead>, which Qt keeps as the table's
            // header row count (screen readers' column headers).
            let headers = (header_rows.max(0) as usize).min(rows.len());
            for (i, row) in rows.iter().enumerate() {
                if i == 0 && headers > 0 { out.push_str("<thead>"); }
                if i == headers && headers > 0 { out.push_str("</thead><tbody>"); }
                out.push_str("<tr>");
                for (j, cell) in row.iter().enumerate() {
                    out.push_str("<td");
                    let p = block.cell_props(i, j);
                    if p.col_span > 1 { out.push_str(&format!(" colspan=\"{}\"", p.col_span)); }
                    if p.row_span > 1 { out.push_str(&format!(" rowspan=\"{}\"", p.row_span)); }
                    if matches!(p.valign.as_str(), "middle" | "bottom") { out.push_str(&format!(" valign=\"{}\"", p.valign)); }
                    if !p.shade.is_empty() { out.push_str(&format!(" bgcolor=\"#{}\"", p.shade)); }
                    out.push('>');
                    // Each paragraph stays a paragraph (a <div>, which Qt gives no
                    // margins) so its alignment survives; one plain paragraph is
                    // just its text.
                    let mut paragraphs: Vec<(String, &str)> = Vec::new();
                    for b in cell {
                        let mut inner = String::new();
                        if runs_html(&b.runs, &mut inner) {
                            paragraphs.push((inner, b.alignment.as_str()));
                        }
                    }
                    let plain = paragraphs.len() == 1 && !matches!(paragraphs[0].1, "center" | "right" | "justify");
                    for (inner, alignment) in &paragraphs {
                        if plain {
                            out.push_str(inner);
                        } else if matches!(*alignment, "center" | "right" | "justify") {
                            out.push_str(&format!("<div style=\"text-align:{alignment}\">{inner}</div>"));
                        } else {
                            out.push_str(&format!("<div>{inner}</div>"));
                        }
                    }
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
            }
            if headers > 0 { out.push_str(if headers == rows.len() { "</thead>" } else { "</tbody>" }); }
            out.push_str("</table>");
        }
        // Named paragraph styles ("Caption", "Quote", a user's own style) can't
        // travel as HTML attributes: Qt's HTML reader drops what it doesn't know.
        // So each styled block carries Qt's own `-qt-user-state:N`, and the
        // names table (STYLE_TABLE_PREFIX comment at the start of the first
        // chunk) lets the shim turn N back into the block's style name.
        // Entry = style name, plus U+001F and the language tag when the block
        // has one (the shim splits them again).
        fn style_index(block: &Block, names: &mut Vec<String>) -> Option<usize> {
            let style = match block.block_kind {
                BlockType::Heading => "", // the heading level is the style
                BlockType::Quote if block.style.is_empty() || block.style == "Normal" => "Quote",
                BlockType::Code if block.style.is_empty() || block.style == "Normal" => "Code",
                _ => block.style.as_str(),
            };
            let style = if style == "Normal" || style.starts_with("Heading ") { "" } else { style };
            let lang = block.lang.as_deref().unwrap_or("");
            // Indents and spacing (a list's indent is the list's own).
            let list = block.block_kind == BlockType::List;
            let layout = [
                if list { 0 } else { block.indent_left },
                block.indent_right,
                if list { 0 } else { block.indent_first },
                block.space_before,
                block.space_after,
                block.line_spacing,
            ];
            let layout = if layout.iter().all(|v| *v == 0) { String::new() } else { layout.map(|v| v.to_string()).join(",") };
            if style.is_empty() && lang.is_empty() && layout.is_empty() {
                return None;
            }
            let entry = if !layout.is_empty() {
                format!("{style}\u{1F}{lang}\u{1F}{layout}")
            } else if !lang.is_empty() {
                format!("{style}\u{1F}{lang}")
            } else {
                style.to_string()
            };
            Some(names.iter().position(|n| *n == entry).unwrap_or_else(|| {
                names.push(entry);
                names.len() - 1
            }))
        }
        fn block_html(block: &Block, page_dir: Option<&str>, out: &mut String, names: &mut Vec<String>, tables: &mut Vec<String>) {
            if let (BlockType::Table, Some(rows)) = (&block.block_kind, &block.table_rows) {
                if !rows.is_empty() {
                    table_html(block, rows, block.table_header_rows, out);
                    // Title, description and first-column flag go in a comment
                    // (Qt's HTML reader drops what it doesn't know); one entry per table.
                    let field = |s: Option<&str>| escape_table_field(s.unwrap_or(""));
                    let widths = block.table_col_widths.as_ref().filter(|w| w.iter().any(|x| *x > 0)).map(|w| w.iter().map(|x| x.max(&0).to_string()).collect::<Vec<_>>().join(";")).unwrap_or_default();
                    let align = match block.table_align.as_deref() { Some("center") => 1, Some("right") => 2, _ => 0 };
                    tables.push(format!(
                        "{}|{}|{}|{}|{}|{}",
                        field(block.table_title.as_deref()),
                        field(block.table_description.as_deref()),
                        u8::from(block.table_first_column_header),
                        widths,
                        align,
                        u8::from(block.table_no_borders)
                    ));
                }
                return;
            }
            let mut inner = String::new();
            if !runs_html(&block.runs, &mut inner) {
                // Empty block: no paragraph, same as the RichEdit loader -
                // except an empty right-to-left one (a new RTL document),
                // whose direction the next typed text should get.
                if block.direction.as_deref().or(page_dir) == Some("rtl") && block.block_kind == BlockType::Paragraph {
                    out.push_str("<p dir=\"rtl\"></p>");
                }
                return;
            }
            let mut decls: Vec<String> = Vec::new();
            if let a @ ("center" | "right" | "justify") = block.alignment.as_str() {
                decls.push(format!("text-align:{a}"));
            }
            if keeps_spaces(&block.runs) {
                decls.push("white-space:pre-wrap".to_string());
            }
            if let Some(k) = style_index(block, names) {
                decls.push(format!("-qt-user-state:{k}"));
            }
            let mut align = if decls.is_empty() { String::new() } else { format!(" style=\"{}\"", decls.join(";")) };
            // Right-to-left paragraphs (the block's own direction, else its
            // page's): Qt reads `dir` into the block's layout direction.
            if block.direction.as_deref().or(page_dir) == Some("rtl") {
                align.push_str(" dir=\"rtl\"");
            }
            match block.block_kind {
                BlockType::Heading => {
                    let n = block.level.clamp(1, 6);
                    out.push_str(&format!("<h{n}{align}>{inner}</h{n}>"));
                }
                BlockType::Quote => out.push_str(&format!("<blockquote{align}>{inner}</blockquote>")),
                // The surrounding <ul>/<ol> is opened and closed by the chunk loop, so
                // consecutive items share ONE list (separate <ol>s would each
                // restart their numbering at 1).
                BlockType::List => out.push_str(&format!("<li{align}>{inner}</li>")),
                _ => out.push_str(&format!("<p{align}>{inner}</p>")),
            }
        }

        const OPEN: &str = "<html><body style=\"white-space: pre-wrap\">";
        const CLOSE: &str = "</body></html>";
        let mut chunks: Vec<String> = Vec::new();
        let mut html = String::from(OPEN);
        let mut in_chunk = 0usize;
        let mut images: Vec<(&Block, &[u8])> = Vec::new();
        let mut open_list: Vec<(&'static str, String)> = Vec::new();
        let mut style_names: Vec<String> = Vec::new();
        let mut chunk_tables: Vec<String> = Vec::new();
        // Ends a chunk: the tables' comment (if any table has properties), then the closing tags.
        fn close_chunk(html: &mut String, tables: &mut Vec<String>, close: &str) {
            if tables.iter().any(|t| t != "||0|||0|0") {
                html.push_str(&format!("<!--smqh-tables:{}-->", tables.join(",")));
            }
            tables.clear();
            html.push_str(close);
        }
        /// Opens and closes `<ul>`/`<ol>` so that `block` (a list item, or `None` for anything else)
        /// is inside lists nested as deep as its level; the numbering style and start go on a list's
        /// opening tag. A list nested in another opens inside the item before it.
        fn set_list(html: &mut String, open: &mut Vec<(&'static str, String)>, block: Option<&Block>) {
            fn close_to(html: &mut String, open: &mut Vec<(&'static str, String)>, depth: usize) {
                while open.len() > depth {
                    if let Some((t, _)) = open.pop() { html.push_str(&format!("</{t}>")); }
                    if !open.is_empty() { html.push_str("</li>"); }
                }
            }
            let Some(b) = block else { close_to(html, open, 0); return; };
            let tag: &'static str = if b.is_ordered { "ol" } else { "ul" };
            let style = b.effective_list_style().to_string();
            let level = (b.level.max(1) as usize).min(open.len() + 1);
            close_to(html, open, level);
            if open.len() == level && open.last().map(|(t, s)| (*t, s.as_str())) != Some((tag, style.as_str())) {
                close_to(html, open, level - 1);
            }
            while open.len() < level {
                let mut attrs = String::new();
                if b.is_ordered {
                    match style.as_str() {
                        "lcletter" => attrs.push_str(" type=\"a\""),
                        "ucletter" => attrs.push_str(" type=\"A\""),
                        "lcroman" => attrs.push_str(" type=\"i\""),
                        "ucroman" => attrs.push_str(" type=\"I\""),
                        _ => {}
                    }
                    if b.list_start != 1 { attrs.push_str(&format!(" start=\"{}\"", b.list_start)); }
                }
                if !open.is_empty() {
                    // Inside the item before: take back its closing tag.
                    if html.ends_with("</li>") { html.truncate(html.len() - 5); } else { html.push_str("<li>"); }
                }
                html.push_str(&format!("<{tag}{attrs}>"));
                open.push((tag, style.clone()));
            }
        }
        for (page_idx, page) in pages.iter().enumerate() {
            for block in &page.blocks {
                if in_chunk >= max_blocks {
                    set_list(&mut html, &mut open_list, None);
                    close_chunk(&mut html, &mut chunk_tables, CLOSE);
                    chunks.push(std::mem::replace(&mut html, String::from(OPEN)));
                    in_chunk = 0;
                }
                in_chunk += 1;
                set_list(&mut html, &mut open_list, (block.block_kind == BlockType::List).then_some(block));
                match block.block_kind {
                    BlockType::Break => html.push_str("<p>&#12;</p>"),
                    BlockType::Image => {
                        let bytes = block
                            .image_path
                            .as_deref()
                            .and_then(|p| image_data.and_then(|m| m.get(p)));
                        match bytes {
                            Some(b) => {
                                images.push((block, b.as_slice()));
                                html.push_str("<p>&#65532;</p>");
                            }
                            None => {
                                let label = match block.image_alt.as_deref() {
                                    Some(alt) => format!("[Image: {alt}]"),
                                    None => "[Image]".to_string(),
                                };
                                html.push_str("<p>");
                                esc(&label, &mut html);
                                html.push_str("</p>");
                            }
                        }
                    }
                    _ => block_html(block, page.direction.as_deref(), &mut html, &mut style_names, &mut chunk_tables),
                }
            }
            set_list(&mut html, &mut open_list, None);
            if page_idx + 1 < pages.len() {
                html.push_str("<p>&#12;</p>");
            }
        }
        close_chunk(&mut html, &mut chunk_tables, CLOSE);
        chunks.push(html);
        if !style_names.is_empty() {
            let table = style_names.iter().map(|n| escape_style_name(n)).collect::<Vec<_>>().join("|");
            chunks[0].insert_str(OPEN.len(), &format!("<!--{STYLE_TABLE_PREFIX}{table}-->"));
        }
        (chunks, images)
}

/// Starts the style-name table comment in loader HTML; the shim's
/// `readStyleTable` (qt_host.cpp) parses it. Names are `|`-separated.
const STYLE_TABLE_PREFIX: &str = "smqh-styles:";

/// Percent-escapes the characters that would break the table comment
/// (`%`, `-` so no `-->`, `>`, and the `|` separator).
/// A table title or description in the `smqh-tables` comment: nothing that could
/// end the comment or split the entry survives unescaped.
fn escape_table_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b' ' || b == b'.' || b == b'_' { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

fn escape_style_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '%' => out.push_str("%25"),
            '-' => out.push_str("%2D"),
            '>' => out.push_str("%3E"),
            '|' => out.push_str("%7C"),
            '\u{1F}' => out.push_str("%1F"),
            c => out.push(c),
        }
    }
    out
}

/// The trait every editor backend implements. Additive - grow it
/// as concrete migration passes need more methods, don't try to
/// mirror the entire RichEdit surface up front.
pub trait EditorBackend {
    /// Native HWND of the editor's text-input widget. Used for
    /// focus routing, WM_GETOBJECT interception, and geometry.
    fn hwnd(&self) -> *mut c_void;

    /// Set the editor's contents from plain text.
    fn set_plain_text(&self, text: &str);

    /// Read the editor's plain text.
    fn plain_text(&self) -> String;

    /// Move/resize the widget within its parent HWND.
    fn set_geometry(&self, x: i32, y: i32, w: i32, h: i32);

    // ---- selection & editing ----
    fn selection(&self) -> SelectionRange;
    fn set_selection(&self, range: SelectionRange);
    fn document_length(&self) -> i32;
    fn text_range(&self, range: SelectionRange) -> String;
    fn insert_at_caret(&self, text: &str);
    fn replace_range(&self, range: SelectionRange, text: &str);

    // ---- per-selection character formatting ----
    fn set_bold(&self, on: bool);
    fn set_italic(&self, on: bool);
    fn set_underline(&self, on: bool);
    fn set_superscript(&self, on: bool);
    fn set_subscript(&self, on: bool);
    fn set_strikethrough(&self, on: bool);
    fn bilu_formatting(&self) -> BiluFormatting;
    fn super_sub_strike(&self) -> SuperSubStrike;

    // ---- font + alignment ----
    fn set_font_family(&self, family: &str);
    fn set_font_size(&self, points: f64);
    fn font_family(&self) -> String;
    fn font_size(&self) -> f64;
    fn set_alignment(&self, alignment: &str);
    fn alignment(&self) -> String;

    // ---- color (0x00RRGGBB) ----
    fn set_foreground_color(&self, rgb: i32);
    fn set_highlight_color(&self, rgb: Option<i32>);
    fn foreground_color(&self) -> i32;
    fn highlight_color(&self) -> Option<i32>;

    // ---- paragraph-level structure ----
    fn set_heading_level(&self, level: i32);

    // ---- focus ----
    fn focus(&self);

    // ---- document-modified flag ----
    fn is_dirty(&self) -> bool;
    fn mark_dirty(&self);
    fn mark_clean(&self);

    // ---- what each picture is for (`scanmaster_core::picture_purpose`) ----
    /// Purposes by picture fingerprint, kept beside the editor's own text (Qt only). The same
    /// picture used twice has one purpose.
    fn purpose_map(&self) -> Option<&std::sync::Mutex<PurposeMap>> { None }
    fn picture_purpose_at(&self, position: i32) -> Purpose {
        let Some(image) = self.image_at(position) else { return Purpose::Informative };
        let kept = self.purpose_map().and_then(|m| m.lock().unwrap().get(&image.bytes));
        match kept {
            Some(p) => p,
            None if image.alt_text.as_deref() == Some(DECORATIVE_LABEL) => Purpose::Decorative,
            None => Purpose::Informative,
        }
    }
    /// Sets the purpose and description of the picture at `position`; `false` if there is none
    /// there or this editor can't keep purposes.
    fn set_picture_purpose_at(&self, position: i32, purpose: Purpose, alt: &str) -> bool {
        let Some(map) = self.purpose_map() else { return false };
        let Some(image) = self.image_at(position) else { return false };
        let alt = match purpose {
            Purpose::Decorative => DECORATIVE_LABEL,
            _ if alt.trim() == DECORATIVE_LABEL => "",
            _ => alt.trim(),
        };
        if !self.set_image_alt_text_at(position, alt) {
            return false;
        }
        map.lock().unwrap().set(&image.bytes, purpose);
        self.mark_dirty();
        true
    }
    /// Takes the purposes of the pictures in `pages`, forgetting earlier ones when `replace`.
    fn remember_purposes(&self, pages: &[scanmaster_core::Page], image_data: Option<&std::collections::HashMap<String, Vec<u8>>>, replace: bool) {
        let Some(map) = self.purpose_map() else { return };
        let mut map = map.lock().unwrap();
        if replace {
            map.clear();
        }
        let Some(image_data) = image_data else { return };
        let mut blocks: Vec<scanmaster_core::Block> = pages.iter().flat_map(|p| p.blocks.iter().cloned()).collect();
        scanmaster_core::picture_purpose::for_each_picture(&mut blocks, &mut |b| {
            let purpose = scanmaster_core::picture_purpose::of(b);
            if purpose != Purpose::Informative {
                if let Some(bytes) = b.image_path.as_ref().and_then(|k| image_data.get(k)) {
                    map.set(bytes, purpose);
                }
            }
        });
    }
    /// Puts the purposes back on the picture blocks of a document read from the editor.
    fn apply_purposes(&self, doc: &mut scanmaster_core::Document, images: &std::collections::HashMap<String, Vec<u8>>) {
        let mut kept = self.purpose_map().map(|m| m.lock().unwrap().clone()).unwrap_or_default();
        for page in &mut doc.pages {
            scanmaster_core::picture_purpose::for_each_picture(&mut page.blocks, &mut |b| {
                let known = b.image_path.as_ref().and_then(|k| images.get(k)).and_then(|bytes| kept.get(bytes));
                // A decorative picture pasted from another document brings only its label.
                let known = known.or_else(|| (b.image_alt.as_deref() == Some(DECORATIVE_LABEL)).then_some(Purpose::Decorative));
                if let Some(purpose) = known {
                    scanmaster_core::picture_purpose::set(b, purpose);
                }
            });
        }
    }

    // ---- read-only + selected text ----
    fn set_read_only(&self, on: bool);
    fn is_read_only(&self) -> bool;
    fn selected_text(&self) -> String;

    // ---- view: zoom + background ----
    fn set_zoom_percent(&self, percent: i32);
    fn set_background_color(&self, rgb: Option<i32>);

    // ---- whole-document formatting sweep ----
    // Empty `family` leaves the font family alone; None `points` /
    // None `fore_rgb` leave size / color alone. Used by
    // accessibility themes.
    fn set_whole_document_font_and_color(
        &self,
        family: &str,
        points: Option<f64>,
        fore_rgb: Option<i32>,
    );

    // ---- document walkers ----
    fn paragraph_style_ranges(&self) -> Vec<(i32, i32, String)>;

    /// The paragraphs that carry a language tag (Format > Language), as `(start, end, tag)`; none is listed when no
    /// paragraph has one, or when the editor cannot say (an older shim DLL).
    fn paragraph_languages(&self) -> Vec<(i32, i32, String)> {
        Vec::new()
    }

    /// Paragraph-style scan that additionally considers the caller's
    /// custom-style catalog. Default impl calls
    /// `paragraph_style_ranges()` (fine on Qt, where custom styles
    /// are stored as explicit paragraph style names); the RichEdit
    /// adapter overrides to run TOM's direct-formatting fingerprint
    /// match against `custom_styles` for paragraphs that come back
    /// as "Normal", preserving the pre-Phase-D behaviour where a
    /// direct-formatted paragraph gets recognised as its custom
    /// style name for per-element speech overrides.
    fn paragraph_style_ranges_with_custom_styles(
        &self,
        _custom_styles: &[scanmaster_core::dom::Style],
    ) -> Vec<(i32, i32, String)> {
        self.paragraph_style_ranges()
    }

    /// Return the caret's (line, column) as 1-based indices, computed
    /// by scanning the text from the document start up to the caret.
    /// Column is UTF-16 units into the current line. Cheap enough for
    /// the status-bar cadence; if it ever becomes a hot path on very
    /// large documents, add a backend-native shim call for QTextCursor
    /// blockNumber() / columnNumber().
    fn caret_line_col(&self) -> (i32, i32) {
        let caret = self.selection().start.max(0);
        if caret == 0 { return (1, 1); }
        let text = self.text_range(SelectionRange { start: 0, end: caret });
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let mut line: i32 = 1;
        let mut col: i32 = 1;
        let mut i = 0;
        while i < utf16.len() {
            let u = utf16[i];
            // Treat CR, LF, and Unicode Paragraph/Line Separator as
            // newlines; skip an LF that follows a CR (CRLF) so it
            // doesn't count as a second break.
            if u == 0x0D {
                line += 1;
                col = 1;
                if i + 1 < utf16.len() && utf16[i + 1] == 0x0A { i += 1; }
            } else if u == 0x0A || u == 0x2028 || u == 0x2029 {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            i += 1;
        }
        (line, col)
    }

    /// Return the word at `position` as `(start, end, text)`. Default
    /// impl scans plain_text for the enclosing whitespace-delimited
    /// span; backends with real word-boundary logic (RichEdit's TOM,
    /// Qt's cursor word movement) may override for correctness on
    /// punctuation and Unicode word breaks.
    fn word_at(&self, position: i32) -> Option<(i32, i32, String)> {
        let len = self.document_length();
        if len <= 0 { return None; }
        let text = self.text_range(SelectionRange { start: 0, end: len });
        // Iterate UTF-16 units to stay consistent with the trait's
        // char-offset contract; std char iterator uses code points
        // but positions are UTF-16 code-unit indices.
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let pos = position.max(0).min(utf16.len() as i32) as usize;
        let is_word = |c: u16| {
            char::from_u32(c as u32)
                .map(|ch| ch.is_alphanumeric() || ch == '_')
                .unwrap_or(false)
        };
        let mut start = pos;
        while start > 0 && is_word(utf16[start - 1]) { start -= 1; }
        let mut end = pos;
        while end < utf16.len() && is_word(utf16[end]) { end += 1; }
        if start == end { return None; }
        let word = String::from_utf16_lossy(&utf16[start..end]);
        Some((start as i32, end as i32, word))
    }

    // Full DOM export: walks the editor's document and produces a
    // scanmaster_core `Document` plus a keyed image blob map suitable
    // for save/export/audio/TOC etc.
    //
    // The default implementation synthesises the export from trait
    // primitives (paragraph_style_ranges + text_range + image_at) so
    // any backend that answers those three correctly gets a working
    // extract_document for free - the Qt backend is the intended
    // consumer. RichEditBridge overrides this with its own TOM-native
    // fast path via its adapter to preserve historic behaviour and
    // performance on the RichEdit code path.
    //
    // (load_pages below is the inverse: Document -> live editor.)
    fn extract_document(
        &self,
    ) -> (
        scanmaster_core::Document,
        std::collections::HashMap<String, Vec<u8>>,
    ) {
        // Preferred: the backend's own structural export, which keeps
        // bold/italic/lists/tables/alignment/named styles. The text-and-
        // headings walk below is the fallback, and on its own it silently
        // dropped all of that on every save.
        if let Some(html) = self.structured_html() {
            let (mut doc, images) = document_from_structured_html(&html, |pos| self.image_at(pos));
            self.apply_purposes(&mut doc, &images);
            return (doc, images);
        }
        use scanmaster_core::{Block, BlockType, Document, Page, Run};
        const EMBEDDED_OBJECT: char = '\u{FFFC}';
        const PAGE_BREAK: char = '\u{000C}';

        let style_ranges = self.paragraph_style_ranges();
        let mut pages: Vec<Page> = Vec::new();
        let mut current_page: Vec<Block> = Vec::new();
        let mut image_data: std::collections::HashMap<String, Vec<u8>> =
            std::collections::HashMap::new();

        let heading_level = |style_name: &str| -> i32 {
            style_name.strip_prefix("Heading ")
                .and_then(|n| n.parse::<i32>().ok())
                .filter(|&n| (1..=9).contains(&n))
                .unwrap_or(0)
        };

        for (para_start, para_end, style_name) in &style_ranges {
            let raw = self.text_range(SelectionRange { start: *para_start, end: *para_end });
            let text = raw.trim_end_matches(['\r', '\n']);

            // Pure page-break paragraph -> flush the current page.
            if text.chars().all(|c| c == PAGE_BREAK) && !text.is_empty() {
                pages.push(Page { blocks: std::mem::take(&mut current_page), ..Default::default() });
                continue;
            }

            let lvl = heading_level(style_name);
            if text.contains(EMBEDDED_OBJECT) {
                let mut accum = String::new();
                let mut utf16_offset: i32 = 0;
                for ch in text.chars() {
                    if ch == EMBEDDED_OBJECT {
                        let trimmed = accum.trim();
                        if !trimmed.is_empty() {
                            current_page.push(Block {
                                block_kind: BlockType::Paragraph,
                                runs: vec![Run { text: trimmed.to_string(), ..Default::default() }],
                                ..Default::default()
                            });
                        }
                        accum.clear();
                        if let Some(img) = self.image_at(*para_start + utf16_offset) {
                            let ext = if scanmaster_core::ai::sniff_image_mime(&img.bytes) == "image/jpeg" { "jpg" } else { "png" };
                            let key = format!("images/image{}.{ext}", image_data.len() + 1);
                            image_data.insert(key.clone(), img.bytes);
                            current_page.push(Block {
                                block_kind: BlockType::Image,
                                image_path: Some(key),
                                image_alt: img.alt_text,
                                ..Default::default()
                            });
                        }
                    } else {
                        accum.push(ch);
                    }
                    utf16_offset += ch.len_utf16() as i32;
                }
                let trimmed = accum.trim();
                if !trimmed.is_empty() {
                    current_page.push(Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: trimmed.to_string(), ..Default::default() }],
                        ..Default::default()
                    });
                }
            } else if !text.is_empty() {
                let block_kind = if lvl > 0 { BlockType::Heading } else { BlockType::Paragraph };
                current_page.push(Block {
                    block_kind,
                    level: lvl,
                    runs: vec![Run { text: text.to_string(), ..Default::default() }],
                    ..Default::default()
                });
            }
        }
        pages.push(Page { blocks: current_page, ..Default::default() });

        (Document { pages, ..Default::default() }, image_data)
    }

    // ---- images ----
    // Bytes are raw image file content (PNG/JPEG/etc.). None width/
    // height uses the natural dimensions.
    fn insert_image_at_caret(&self, bytes: &[u8], alt_text: Option<&str>,
                             width: Option<i32>, height: Option<i32>);
    // Look up the image at a character position. Returns None if the
    // position is not on an embedded image.
    fn image_at(&self, position: i32) -> Option<ImageAt>;

    // The whole document as structural HTML for saving (the Qt shim's
    // smqh_editor_get_structured_html format), or None when the backend
    // has no such export and `extract_document` must rebuild it from text.
    fn structured_html(&self) -> Option<String> { None }

    // Screen-reader announcement from the editor itself. Returns false when
    // the backend can't (the RichEdit path has its own UIA provider for this).
    fn announce(&self, _text: &str) -> bool { false }

    // Lists, tables and images as (start, kind, group) - see
    // `ElementKind` - for browse-mode navigation by element, or None when
    // the backend can't report them (navigation then falls back to pages).
    fn elements(&self) -> Option<Vec<(i32, i32, i32)>> { None }

    // Where the editor last asked for its context menu (physical screen
    // pixels), or None when it shows its own.
    fn context_menu_point(&self) -> Option<(i32, i32)> { None }

    // Draws spelling marks over these ranges, or returns false when the
    // backend checks spelling itself (RichEdit's TSF squiggles).
    fn set_spell_marks(&self, _ranges: &[(i32, i32)]) -> bool { false }

    // Reading highlights `(start, end, 0xRRGGBB)`, drawn only; empty clears.
    fn set_reading_highlights(&self, _ranges: &[(i32, i32, i32)]) {}

    // Right-to-left (or left-to-right) for the paragraphs the selection
    // touches. Qt only; RichEdit ignores it.
    fn set_selection_direction(&self, _rtl: bool) {}
    // Set the alt text on the image at `position` (no-op if there is
    // no image there). Returns true if an image was found and updated.
    fn set_image_alt_text_at(&self, position: i32, alt_text: &str) -> bool;

    /// Inserts formatted HTML (headings, lists, tables) as new paragraphs
    /// after the paragraph holding the caret - e.g. an image's long
    /// description. Returns false if the editor can't (RichEdit).
    /// Inserts another document's pages at the caret (Insert > File), with
    /// their formatting and images; false when the editor can't.
    fn insert_document_at_caret(&self, _pages: &[scanmaster_core::Page], _image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) -> bool {
        false
    }

    fn insert_html_after_paragraph(&self, _html: &str) -> bool {
        false
    }

    // ---- paragraph named style (empty string = clear) ----
    fn set_paragraph_style_name(&self, name: &str);

    // ---- find / replace (default impls; RichEditAdapter overrides
    // to hit the TOM-tuned bridge implementations that already exist).
    fn find_next(
        &self,
        pattern: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
        from_position: i32,
        wrap_around: bool,
    ) -> Option<FindMatch> {
        let len = self.document_length();
        let full = self.text_range(SelectionRange { start: 0, end: len });
        let regex = build_find_regex(pattern, match_case, whole_word, use_regex)?;
        let byte_from = utf16_to_byte_index(&full, from_position.max(0) as usize);
        if let Some(m) = regex.find_at(&full, byte_from) {
            return Some(FindMatch {
                start: byte_to_utf16_index(&full, m.start()) as i32,
                end: byte_to_utf16_index(&full, m.end()) as i32,
            });
        }
        if wrap_around {
            if let Some(m) = regex.find(&full) {
                let s = byte_to_utf16_index(&full, m.start()) as i32;
                if s < from_position {
                    return Some(FindMatch {
                        start: s,
                        end: byte_to_utf16_index(&full, m.end()) as i32,
                    });
                }
            }
        }
        None
    }

    /// The match before `before_position` (backwards), wrapping round to the last match in the document when there
    /// is none before it and `wrap_around` is set.
    fn find_previous(
        &self,
        pattern: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
        before_position: i32,
        wrap_around: bool,
    ) -> Option<FindMatch> {
        let len = self.document_length();
        let full = self.text_range(SelectionRange { start: 0, end: len });
        let regex = build_find_regex(pattern, match_case, whole_word, use_regex)?;
        let as_match = |m: regex::Match| FindMatch {
            start: byte_to_utf16_index(&full, m.start()) as i32,
            end: byte_to_utf16_index(&full, m.end()) as i32,
        };
        let mut last_before = None;
        let mut last = None;
        for m in regex.find_iter(&full) {
            let found = as_match(m);
            if found.start < before_position {
                last_before = Some(found);
            }
            last = Some(found);
        }
        last_before.or(if wrap_around { last.filter(|m| m.start >= before_position) } else { None })
    }

    fn replace_all(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> i32 {
        let len = self.document_length();
        let full = self.text_range(SelectionRange { start: 0, end: len });
        let Some(regex) = build_find_regex(pattern, match_case, whole_word, use_regex)
        else { return 0; };
        // Collect first (regex positions are byte offsets); apply
        // back-to-front so earlier positions stay valid.
        let mut matches: Vec<(i32, i32)> = regex.find_iter(&full)
            .map(|m| (
                byte_to_utf16_index(&full, m.start()) as i32,
                byte_to_utf16_index(&full, m.end()) as i32,
            ))
            .collect();
        let n = matches.len() as i32;
        matches.reverse();
        for (start, end) in matches {
            self.replace_range(SelectionRange { start, end }, replacement);
        }
        n
    }

    fn replace_selection_if_matches(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> bool {
        let selected = self.selected_text();
        let Some(regex) = build_find_regex(pattern, match_case, whole_word, use_regex)
        else { return false; };
        if regex.is_match(&selected) {
            self.insert_at_caret(replacement);
            return true;
        }
        false
    }

    /// Set the language (LCID) on the current selection. Windows-only
    /// concept; Qt has no direct equivalent, so its default no-ops.
    /// RichEditAdapter overrides to hit TOM.
    fn set_selection_language(&self, _lcid: i32) {}

    /// Push the user's autocorrect rule table into the live editor.
    /// RichEdit stores these itself and applies them on the fly;
    /// Qt has no built-in equivalent so the trait default no-ops.
    fn set_autocorrect_rules(&self, _rules: &[(String, String)]) {}

    /// Enable/disable the OS-level "spell as you type" squiggle
    /// underline. RichEdit exposes this through the SES_USECTF /
    /// IMF_SPELLCHECKING flag pair; Qt has no equivalent (its
    /// spellcheck is app-level), so the trait default no-ops.
    fn set_live_spell_check(&self, _enabled: bool) {}

    /// Reapply saved AI/scan/reactivation-focus behaviour after the
    /// editor's parent window regains foreground. RichEdit-specific
    /// WinEvent workaround; Qt does not need it.
    fn notify_reactivation_focus(&self) {}

    /// Apply every populated attribute of `style` to the current
    /// selection. Default implementation composes trait primitives
    /// (set_font_family / set_font_size / set_bold / set_italic /
    /// set_underline / set_foreground_color / set_alignment /
    /// set_space_before_twips / set_space_after_twips /
    /// set_paragraph_style_name), so both backends inherit it for
    /// free with no per-backend code.
    fn apply_style_formatting(&self, style: &scanmaster_core::dom::Style) {
        if let Some(face) = &style.font_face {
            self.set_font_family(face);
        }
        if let Some(half_points) = style.font_size {
            self.set_font_size(half_points as f64 / 2.0);
        }
        if let Some(b) = style.bold { self.set_bold(b); }
        if let Some(i) = style.italic { self.set_italic(i); }
        if let Some(u) = style.underline { self.set_underline(u); }
        if let Some(colour) = &style.colour {
            let s = colour.strip_prefix('#').unwrap_or(colour);
            if s.len() == 6 {
                if let Ok(rgb) = i32::from_str_radix(s, 16) {
                    self.set_foreground_color(rgb);
                }
            }
        }
        if let Some(alignment) = &style.alignment {
            self.set_alignment(alignment);
        }
        if let Some(twips) = style.space_before {
            self.set_space_before_twips(twips);
        }
        if let Some(twips) = style.space_after {
            self.set_space_after_twips(twips);
        }
        self.set_paragraph_style_name(&style.name);
    }

    // ---- list type ----
    // 0 = none (remove), 1 = bullet, 2 = numbered, 3 = lower-letter,
    // 4 = upper-letter. Any other value is treated as 0.
    fn set_list_type(&self, list_type: i32);

    // ---- paragraph indent + spacing (twips) ----
    fn set_left_indent_twips(&self, twips: i32);
    fn set_space_before_twips(&self, twips: i32);
    fn set_space_after_twips(&self, twips: i32);

    // ---- page structure ----
    // These are default implementations built from primitives above,
    // matching the RichEdit-continuous-editor model where pages are
    // delimited by form-feed (U+000C) characters embedded in the plain
    // text. Any backend that answers plain_text and insert_at_caret
    // correctly gets both for free.

    /// Insert a page break (form-feed) at the caret.
    fn insert_page_break_at_caret(&self) {
        self.insert_at_caret("\u{000C}");
    }

    /// Return the character offsets of every page boundary in the
    /// document, including 0 at the start and the document length at
    /// the end. Guaranteed non-empty and monotonically non-decreasing.
    /// Result has `pages + 1` entries.
    fn page_boundary_offsets(&self) -> Vec<i32> {
        let len = self.document_length();
        let text = self.text_range(SelectionRange { start: 0, end: len });
        let mut offsets = vec![0i32];
        // Iterate by UTF-16 code units so offsets stay consistent with
        // the rest of the trait's char-offset contract (RichEdit and
        // Qt both use UTF-16 positions).
        let mut utf16_pos: i32 = 0;
        for ch in text.chars() {
            if ch == '\u{000C}' {
                // The offset AFTER the page-break marks the start of
                // the next page; matches RichEditBridge::get_page_
                // boundary_offsets exactly.
                offsets.push(utf16_pos + 1);
            }
            utf16_pos += ch.len_utf16() as i32;
        }
        offsets.push(len);
        offsets
    }

    /// Insert an HTML fragment at the caret. Qt-only; the RichEdit backend
    /// loads documents through its own `load_pages` and never calls this.
    fn insert_html(&self, _html: &str) {}

    /// Replace the whole document with `html`, built offline and swapped in with
    /// one call (Qt only). `U+FFFC` placeholders in the HTML become `images`, in
    /// order. Returns `false` if the backend can't, so the caller can fall back to
    /// editing step by step.
    fn load_html_document(&self, _html: &str, _images: &[LoadImage<'_>]) -> bool { false }

    /// Start building the document on a background thread from HTML `chunks`
    /// (Qt only). Returns `false` if the backend can't; the caller then loads
    /// synchronously with `load_pages`.
    fn begin_html_load(&self, _chunks: &[String], _images: &[LoadImage<'_>]) -> bool { false }
    /// `(state, percent)`: 0 none, 1 running, 2 done, 3 failed/cancelled.
    fn poll_html_load(&self) -> (i32, i32) { (0, 0) }
    /// Swap the finished background-built document in (UI thread).
    fn finish_html_load(&self) -> bool { false }
    fn cancel_html_load(&self) {}

    /// Start loading `pages` in the background; see `begin_html_load`.
    fn begin_async_load(
        &self,
        pages: &[scanmaster_core::Page],
        image_data: Option<&std::collections::HashMap<String, Vec<u8>>>,
    ) -> bool {
        const BLOCKS_PER_CHUNK: usize = 1500;
        self.remember_purposes(pages, image_data, true);
        let (chunks, images) = build_html_chunks(pages, image_data, BLOCKS_PER_CHUNK);
        let load_images: Vec<LoadImage<'_>> = images
            .iter()
            .map(|(block, bytes)| LoadImage {
                bytes: *bytes,
                alt: editor_alt(block),
                width: block.image_width.unwrap_or(0),
                height: block.image_height.unwrap_or(0),
            })
            .collect();
        self.begin_html_load(&chunks, &load_images)
    }

    /// Replace the whole document with `pages`. Default implementation, used
    /// by the Qt backend: build one HTML string and insert it in a single call
    /// (per-block formatting calls make Qt re-lay-out the document each time and
    /// took ~36 s for a 6,000-block file). RichEdit overrides this with its own
    /// bulk loader.
    ///
    /// Carried over: headings, bullet lists, quotes, alignment, images, page
    /// breaks, and bold/italic/underline/strike/super/subscript. Fonts, colours,
    /// highlights and language tags are not applied yet.
    fn load_pages(
        &self,
        pages: &[scanmaster_core::Page],
        image_data: Option<&std::collections::HashMap<String, Vec<u8>>>,
    ) {
        const IMAGE_PLACEHOLDER: char = '\u{FFFC}';
        self.remember_purposes(pages, image_data, true);
        let (chunks, images) = build_html_chunks(pages, image_data, usize::MAX);
        let html = chunks.concat();

        let load_images: Vec<LoadImage<'_>> = images
            .iter()
            .map(|(block, bytes)| LoadImage {
                bytes: *bytes,
                alt: editor_alt(block),
                width: block.image_width.unwrap_or(0),
                height: block.image_height.unwrap_or(0),
            })
            .collect();
        if self.load_html_document(&html, &load_images) {
            return;
        }

        // Fallback: edit the live document step by step.
        self.set_plain_text("");
        self.insert_html(&html);

        if !images.is_empty() {
            let len = self.document_length();
            let full = self.text_range(SelectionRange { start: 0, end: len });
            let mut at: i32 = 0;
            let mut next = images.iter();
            for ch in full.chars() {
                if ch == IMAGE_PLACEHOLDER {
                    if let Some((block, bytes)) = next.next() {
                        self.replace_range(SelectionRange { start: at, end: at + 1 }, "");
                        self.set_selection(SelectionRange { start: at, end: at });
                        self.insert_image_at_caret(
                            bytes, editor_alt(block), block.image_width, block.image_height,
                        );
                    }
                }
                at += ch.len_utf16() as i32;
            }
        }

        self.set_selection(SelectionRange { start: 0, end: 0 });
    }

    // ---- composed inserts ----
    // These are default implementations built from primitives above,
    // so both backends inherit them without needing per-backend code.

    /// Insert a footnote/endnote reference marker at the caret:
    /// writes `display_number` as superscript and leaves the caret
    /// after it. `note_id` is currently unused but kept in the signature
    /// so future backends can wire a proper note-anchor when they gain
    /// one (RichEdit's existing implementation ignores it too).
    fn insert_note_ref_at_caret(&self, _note_id: &str, display_number: &str) {
        let start = self.selection().start;
        self.insert_at_caret(display_number);
        let end = start + display_number.len() as i32;
        self.set_selection(SelectionRange { start, end });
        self.set_superscript(true);
        self.set_selection(SelectionRange { start: end, end });
    }

    /// Insert a table placeholder at the caret. This is a text-only
    /// placeholder until a real table primitive lands; matches the
    /// current RichEdit behavior. `cell_text`, if provided, is ignored
    /// by the placeholder path.
    fn insert_table_at_caret(&self, rows: i32, cols: i32, _cell_text: Option<&[Vec<String>]>) {
        let placeholder = format!("[Table: {rows} rows x {cols} cols]");
        self.insert_at_caret(&placeholder);
    }

    // ---- clipboard + undo/redo ----
    fn undo(&self);
    fn redo(&self);
    fn cut(&self);
    /// Deletes as the editing key does. This default works from the
    /// selection and the text around the caret; the Qt editor is handed the
    /// key itself.
    fn delete_action(&self, action: DeleteAction) {
        let sel = self.selection();
        let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
        if end > start {
            self.replace_range(SelectionRange { start, end }, "");
            return;
        }
        let len = self.document_length();
        let pos = start.clamp(0, len);
        let range = match action {
            DeleteAction::Delete | DeleteAction::WordRight => {
                let ahead: Vec<u16> = self.text_range(SelectionRange { start: pos, end: (pos + 400).min(len) }).encode_utf16().collect();
                let n = if action == DeleteAction::Delete { char_len_forward(&ahead) } else { word_len_forward(&ahead) };
                SelectionRange { start: pos, end: pos + n as i32 }
            }
            DeleteAction::Backspace | DeleteAction::WordLeft => {
                let from = (pos - 400).max(0);
                let behind: Vec<u16> = self.text_range(SelectionRange { start: from, end: pos }).encode_utf16().collect();
                let n = if action == DeleteAction::Backspace { char_len_backward(&behind) } else { word_len_backward(&behind) };
                SelectionRange { start: pos - n as i32, end: pos }
            }
        };
        if range.end > range.start {
            self.replace_range(range, "");
        }
    }
    /// Character (inline) styles - a speaker in a dialogue, say. Puts the
    /// style on the selection (`None` removes it). Only the Qt editor has
    /// them.
    /// What this editor supports; nothing beyond the basics unless it says so.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    fn set_char_style(&self, _name: Option<&str>) {}
    /// Puts character styles on many stretches at once as ONE undo step, leaving the caret and
    /// selection alone. `(start, end, style)` in UTF-16 positions; `None` removes the style.
    /// Returns how many stretches changed (0 where the editor can't).
    fn apply_char_styles(&self, _spans: &[(i32, i32, Option<String>)]) -> usize { 0 }
    /// Every stretch in a character style: (start, end, name).
    fn char_style_ranges(&self) -> Vec<(i32, i32, String)> { Vec::new() }
    /// The character style at `position`.
    fn char_style_at(&self, _position: i32) -> Option<String> { None }
    /// Comments: comment `id` put on the selection (`None` takes comments
    /// off it), every stretch of commented text (start, end, id), and the
    /// comment at `position`. Only the Qt editor keeps them on the text.
    fn set_comment(&self, _id: Option<&str>) {}
    fn comment_ranges(&self) -> Vec<(i32, i32, String)> { Vec::new() }
    fn comment_at(&self, _position: i32) -> Option<String> { None }
    /// Bookmarks on the text: bookmark `name` put on the selection (`None`
    /// takes bookmarks off it) and every bookmarked stretch (start, end,
    /// name). Only the Qt editor keeps them on the text.
    fn set_bookmark(&self, _name: Option<&str>) {}
    fn bookmark_ranges(&self) -> Vec<(i32, i32, String)> { Vec::new() }
    /// The formatting at `position` and of its paragraph, as "key=value"
    /// lines (empty when the editor can't say); see `earcons::Format`.
    fn format_at(&self, _position: i32) -> String { String::new() }
    /// The table cell at `position` (None outside a table, or when the
    /// editor can't say).
    fn table_cell_at(&self, _position: i32) -> Option<TableCell> { None }
    /// Tab / Shift+Tab in a table: to the next / previous cell (a new row
    /// after the last). False if it didn't move.
    fn move_to_cell(&self, _forward: bool) -> bool { false }
    /// Ctrl+Alt+arrow in a table: to the cell left (1), right (2), above
    /// (3) or below (4). False at the edge.
    fn move_cell(&self, _direction: i32) -> bool { false }
    /// Inserts rows or columns into the table at the cursor, as one undo
    /// step. How many went in; 0 outside a table, -1 if read-only.
    fn table_command(&self, _place: TableCommand) -> i32 { 0 }
    fn table_action(&self, _place: TableCommand, _a: i32, _b: i32) -> i32 { 0 }
    /// Table Properties of the table at the cursor (see the shim; alignment and
    /// borders -1 leave them): 1 done, 0 not in a table, negative refusals.
    fn set_table_properties(&self, _title: &str, _description: &str, _first_column: bool, _header_rows: i32, _alignment: i32, _borders: i32) -> i32 { 0 }
    /// Every equation (text carrying MathML): (start, end). Only the Qt
    /// editor keeps equations.
    fn math_ranges(&self) -> Vec<(i32, i32)> { Vec::new() }
    /// The MathML of the equation at `position`.
    fn math_at(&self, _position: i32) -> Option<String> { None }
    /// A picture (SVG) of an equation to draw over its readable text (the trial of typeset equations).
    fn set_equation_picture(&self, _mathml: &str, _svg: &str) {}
    /// Where the editor writes what the caret does in an equation (for the NVDA add-on).
    fn set_equation_wire(&self, _path: &str) {}
    /// Replaces the selection with an equation: `text` (its readable form)
    /// carrying `mathml`. Without equation support, just the text.
    fn insert_math(&self, _mathml: &str, text: &str) {
        self.insert_at_caret(text);
    }
    /// Printing straight from the editor's own document (Qt): lays it out for
    /// pages of `width_px` x `height_px` device pixels and returns the page
    /// count; 0 if this editor cannot (then pages are formatted elsewhere).
    fn print_begin(&self, _dpi_x: i32, _dpi_y: i32, _width_px: i32, _height_px: i32) -> i32 { 0 }
    /// The document page printed page `page` is in.
    fn print_page_dom(&self, _page: i32) -> i32 { 0 }
    /// Draws rows `[src_y, src_y + src_h)` of printed page `page`, scaled to
    /// `out_w` x `out_h`, as opaque BGRA.
    fn print_render(&self, _page: i32, _src_y: i32, _src_h: i32, _out_w: i32, _out_h: i32, _bgra: &mut [u8]) -> bool { false }
    fn print_end(&self) {}
    /// Puts a hyperlink to `url` on the selection; `None` takes it off.
    fn set_link(&self, _url: Option<&str>) {}
    /// Replaces the selection with `text` as a hyperlink to `url`. Without
    /// hyperlink support, plain text.
    fn insert_link(&self, _url: &str, text: &str) {
        self.insert_at_caret(text);
    }
    /// Every hyperlink: (start, end, address).
    fn link_ranges(&self) -> Vec<(i32, i32, String)> { Vec::new() }
    /// The address of the hyperlink on the character at `position`.
    fn link_at(&self, _position: i32) -> Option<String> { None }
    fn copy(&self);
    fn paste(&self);
    fn select_all(&self);
    fn can_undo(&self) -> bool;
    fn can_redo(&self) -> bool;

    // fn set_paragraph_style_name(&self, name: &str);   // future
}

/// Qt6-backed editor implementation. Wraps `scanmaster_qt_host::Editor`.
///
/// Alive only when the `qt-editor` Cargo feature is enabled - the
/// module itself compiles unconditionally so the trait is always
/// available, but the concrete Qt binding drops out when the feature
/// is off (RichEdit stays the only backend in that build).
#[cfg(feature = "qt-editor")]
pub struct QtEditor {
    inner: scanmaster_qt_host::Editor,
    purposes: std::sync::Mutex<PurposeMap>,
}

#[cfg(feature = "qt-editor")]
impl QtEditor {
    pub fn new(inner: scanmaster_qt_host::Editor) -> Self {
        Self { inner, purposes: Default::default() }
    }
    pub fn inner(&self) -> &scanmaster_qt_host::Editor { &self.inner }
}

/// Process-wide QtHost handle - the shim DLL is loaded exactly once
/// and shared across every QtEditor. Returns None when the shim can
/// not be loaded (missing DLL, bad build); the tab factory falls back
/// to RichEdit in that case rather than crash-early. Only compiled
/// with the qt-editor feature.
#[cfg(feature = "qt-editor")]
pub fn qt_host() -> Option<&'static scanmaster_qt_host::QtHost> {
    use std::sync::OnceLock;
    static HOST: OnceLock<Option<scanmaster_qt_host::QtHost>> = OnceLock::new();
    HOST.get_or_init(|| match scanmaster_qt_host::QtHost::load_default() {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("[scanmaster-app] qt_host: shim load failed ({e}); Qt backend disabled");
            None
        }
    }).as_ref()
}

/// Create a Qt6-backed editor as a child of `parent_hwnd`. Mirrors
/// `RichEditBridge::create` in shape and role. Returns None when the
/// shim isn't loadable OR when the underlying `create_editor` call
/// fails; the tab factory falls back to RichEdit in either case.
///
/// # Safety
/// `parent_hwnd` must be a valid HWND owned by the calling thread.
#[cfg(feature = "qt-editor")]
pub unsafe fn create_qt_editor(
    parent_hwnd: *mut c_void,
    x: i32, y: i32, w: i32, h: i32,
) -> Option<QtEditor> {
    let host = qt_host()?;
    match host.create_editor(parent_hwnd, x, y, w, h) {
        Ok(inner) => Some(QtEditor::new(inner)),
        Err(e) => {
            eprintln!("[scanmaster-app] create_qt_editor: {e}");
            None
        }
    }
}

#[cfg(feature = "qt-editor")]
impl EditorBackend for QtEditor {
    fn hwnd(&self) -> *mut c_void {
        self.inner.hwnd()
    }

    fn set_plain_text(&self, text: &str) {
        // RichEditBridge silently ignores COM failures too; keep the
        // signature infallible for now.
        let _ = self.inner.set_plain_text(text);
    }

    fn insert_html(&self, html: &str) {
        let _ = self.inner.set_html(html);
    }

    fn load_html_document(&self, html: &str, images: &[LoadImage<'_>]) -> bool {
        let imgs: Vec<scanmaster_qt_host::LoadImage<'_>> = images
            .iter()
            .map(|i| scanmaster_qt_host::LoadImage { bytes: i.bytes, alt: i.alt, width: i.width, height: i.height })
            .collect();
        self.inner.load_html_document(html, &imgs).is_ok()
    }

    fn begin_html_load(&self, chunks: &[String], images: &[LoadImage<'_>]) -> bool {
        let imgs: Vec<scanmaster_qt_host::LoadImage<'_>> = images
            .iter()
            .map(|i| scanmaster_qt_host::LoadImage { bytes: i.bytes, alt: i.alt, width: i.width, height: i.height })
            .collect();
        self.inner.load_html_begin(chunks, &imgs).is_ok()
    }
    fn poll_html_load(&self) -> (i32, i32) { self.inner.load_html_poll() }
    fn finish_html_load(&self) -> bool { self.inner.load_html_finish() }
    fn cancel_html_load(&self) { self.inner.load_html_cancel() }

    fn plain_text(&self) -> String {
        self.inner.plain_text()
    }

    fn set_geometry(&self, x: i32, y: i32, w: i32, h: i32) {
        let _ = self.inner.set_geometry(x, y, w, h);
    }

    fn selection(&self) -> SelectionRange {
        let (start, end) = self.inner.selection();
        SelectionRange { start, end }
    }
    fn set_selection(&self, range: SelectionRange) {
        self.inner.set_selection(range.start, range.end);
    }
    fn document_length(&self) -> i32 { self.inner.document_length() }
    fn text_range(&self, range: SelectionRange) -> String {
        // The shim returns "\r\n" per paragraph break, but a break is ONE
        // Qt position - so every caller that maps this text back to
        // positions (pages, find, go to line, autocorrect, spelling, word
        // at caret...) drifted by one per paragraph. One "\r" per break,
        // as RichEdit gives, keeps text units == positions.
        self.inner.text_range(range.start, range.end).replace("\r\n", "\r")
    }
    fn insert_at_caret(&self, text: &str) { self.inner.insert_at_caret(text); }
    fn replace_range(&self, range: SelectionRange, text: &str) {
        self.inner.replace_range(range.start, range.end, text);
    }
    fn set_bold(&self, on: bool)      { self.inner.set_bold(on); }
    fn set_italic(&self, on: bool)    { self.inner.set_italic(on); }
    fn set_underline(&self, on: bool) { self.inner.set_underline(on); }
    fn set_superscript(&self, on: bool)   { self.inner.set_superscript(on); }
    fn set_subscript(&self, on: bool)     { self.inner.set_subscript(on); }
    fn set_strikethrough(&self, on: bool) { self.inner.set_strikethrough(on); }
    fn bilu_formatting(&self) -> BiluFormatting {
        let (b, i, u) = self.inner.bilu_formatting();
        BiluFormatting { bold: b, italic: i, underline: u }
    }
    fn super_sub_strike(&self) -> SuperSubStrike {
        let (s, b, k) = self.inner.super_sub_strike();
        SuperSubStrike { superscript: s, subscript: b, strikethrough: k }
    }
    fn set_font_family(&self, family: &str) { self.inner.set_font_family(family); }
    fn set_font_size(&self, points: f64)    { self.inner.set_font_size(points); }
    fn font_family(&self) -> String         { self.inner.font_family() }
    fn font_size(&self) -> f64              { self.inner.font_size() }
    fn set_alignment(&self, alignment: &str) { self.inner.set_alignment(alignment); }
    fn alignment(&self) -> String           { self.inner.alignment() }
    fn set_foreground_color(&self, rgb: i32) { self.inner.set_foreground_color(rgb); }
    fn set_highlight_color(&self, rgb: Option<i32>) { self.inner.set_highlight_color(rgb); }
    fn foreground_color(&self) -> i32       { self.inner.foreground_color() }
    fn highlight_color(&self) -> Option<i32> { self.inner.highlight_color() }
    fn set_heading_level(&self, level: i32) { self.inner.set_heading_level(level); }

    fn focus(&self) { self.inner.focus(); }
    fn is_dirty(&self) -> bool { self.inner.is_dirty() }
    fn mark_dirty(&self)       { self.inner.mark_dirty(); }
    fn mark_clean(&self)       { self.inner.mark_clean(); }
    fn set_read_only(&self, on: bool) { self.inner.set_read_only(on); }
    fn is_read_only(&self) -> bool    { self.inner.is_read_only() }
    fn selected_text(&self) -> String { self.inner.selected_text() }
    fn set_zoom_percent(&self, percent: i32) { self.inner.set_zoom_percent(percent); }
    fn set_background_color(&self, rgb: Option<i32>) { self.inner.set_background_color(rgb); }
    fn set_whole_document_font_and_color(
        &self, family: &str, points: Option<f64>, fore_rgb: Option<i32>,
    ) {
        self.inner.set_whole_document_font_and_color(family, points, fore_rgb);
    }
    fn paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> {
        self.inner.paragraph_style_ranges()
    }
    fn paragraph_languages(&self) -> Vec<(i32, i32, String)> {
        self.inner.paragraph_languages()
    }
    // extract_document uses the default trait impl (synthesis from
    // paragraph_style_ranges + text_range + image_at, all of which
    // are real on Qt).
    fn insert_image_at_caret(&self, bytes: &[u8], alt_text: Option<&str>,
                             width: Option<i32>, height: Option<i32>) {
        self.inner.insert_image_at_caret(bytes, alt_text, width, height);
    }
    fn image_at(&self, position: i32) -> Option<ImageAt> {
        self.inner.image_at(position).map(|(bytes, alt)| ImageAt {
            alt_text: alt,
            bytes,
        })
    }
    fn structured_html(&self) -> Option<String> {
        Some(self.inner.structured_html())
    }
    fn announce(&self, text: &str) -> bool {
        self.inner.announce(text, false);
        true
    }
    fn elements(&self) -> Option<Vec<(i32, i32, i32)>> {
        Some(self.inner.elements())
    }
    fn context_menu_point(&self) -> Option<(i32, i32)> {
        Some(self.inner.context_menu_point())
    }
    fn set_spell_marks(&self, ranges: &[(i32, i32)]) -> bool {
        self.inner.set_marks(ranges);
        true
    }
    fn set_selection_language(&self, lcid: i32) {
        self.inner.set_block_language(&lcid_to_tag(lcid));
    }
    fn set_reading_highlights(&self, ranges: &[(i32, i32, i32)]) {
        self.inner.set_highlights(ranges);
    }
    fn set_selection_direction(&self, rtl: bool) {
        self.inner.set_block_direction(rtl);
    }
    fn set_image_alt_text_at(&self, position: i32, alt_text: &str) -> bool {
        self.inner.set_image_alt_text_at(position, alt_text)
    }
    fn purpose_map(&self) -> Option<&std::sync::Mutex<PurposeMap>> { Some(&self.purposes) }
    fn insert_document_at_caret(&self, pages: &[scanmaster_core::Page], image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) -> bool {
        self.remember_purposes(pages, image_data, false);
        let (chunks, images) = build_html_chunks(pages, image_data, usize::MAX);
        let imgs: Vec<scanmaster_qt_host::LoadImage<'_>> = images
            .iter()
            .map(|(block, bytes)| scanmaster_qt_host::LoadImage {
                bytes,
                alt: editor_alt(block),
                width: block.image_width.unwrap_or(0),
                height: block.image_height.unwrap_or(0),
            })
            .collect();
        self.inner.insert_html_document_at_caret(&chunks.concat(), &imgs);
        true
    }
    fn insert_html_after_paragraph(&self, html: &str) -> bool {
        self.inner.insert_html_after_block(html);
        true
    }
    fn set_paragraph_style_name(&self, name: &str) { self.inner.set_paragraph_style_name(name); }
    fn set_list_type(&self, list_type: i32)      { self.inner.set_list_type(list_type); }
    fn set_left_indent_twips(&self, twips: i32)  { self.inner.set_left_indent_twips(twips); }
    fn set_space_before_twips(&self, twips: i32) { self.inner.set_space_before_twips(twips); }
    fn set_space_after_twips(&self, twips: i32)  { self.inner.set_space_after_twips(twips); }
    fn undo(&self) { self.inner.undo(); }
    fn redo(&self) { self.inner.redo(); }
    fn cut(&self) { self.inner.cut(); }
    fn delete_action(&self, action: DeleteAction) { self.inner.delete_action(action as i32); }
    fn capabilities(&self) -> Capabilities { Capabilities::all() }
    fn set_char_style(&self, name: Option<&str>) { self.inner.set_char_style(name); }
    fn apply_char_styles(&self, spans: &[(i32, i32, Option<String>)]) -> usize { self.inner.apply_char_styles(spans).max(0) as usize }
    fn char_style_ranges(&self) -> Vec<(i32, i32, String)> { self.inner.char_style_ranges() }
    fn char_style_at(&self, position: i32) -> Option<String> { Some(self.inner.char_style_at(position)).filter(|s| !s.is_empty()) }
    fn math_ranges(&self) -> Vec<(i32, i32)> { self.inner.math_ranges() }
    fn set_comment(&self, id: Option<&str>) { self.inner.set_comment(id); }
    fn comment_ranges(&self) -> Vec<(i32, i32, String)> { self.inner.comment_ranges() }
    fn comment_at(&self, position: i32) -> Option<String> { Some(self.inner.comment_at(position)).filter(|s| !s.is_empty()) }
    fn set_bookmark(&self, name: Option<&str>) { self.inner.set_bookmark(name); }
    fn bookmark_ranges(&self) -> Vec<(i32, i32, String)> { self.inner.bookmark_ranges() }
    fn format_at(&self, position: i32) -> String { self.inner.format_at(position) }
    fn table_cell_at(&self, position: i32) -> Option<TableCell> { TableCell::parse(&self.inner.table_cell_at(position)) }
    fn move_to_cell(&self, forward: bool) -> bool { self.inner.move_to_cell(forward) }
    fn move_cell(&self, direction: i32) -> bool { self.inner.move_cell(direction) }
    fn table_command(&self, place: TableCommand) -> i32 { self.inner.table_command(place as i32) }
    fn table_action(&self, place: TableCommand, a: i32, b: i32) -> i32 { self.inner.table_action(place as i32, a, b) }
    fn set_table_properties(&self, title: &str, description: &str, first_column: bool, header_rows: i32, alignment: i32, borders: i32) -> i32 { self.inner.set_table_properties(title, description, first_column, header_rows, alignment, borders) }
    fn math_at(&self, position: i32) -> Option<String> { Some(self.inner.math_at(position)).filter(|s| !s.is_empty()) }
    fn insert_math(&self, mathml: &str, text: &str) { self.inner.insert_math(mathml, text); }
    fn set_equation_picture(&self, mathml: &str, svg: &str) { self.inner.set_equation_picture(mathml, svg); }
    fn set_equation_wire(&self, path: &str) { self.inner.set_equation_wire(path); }
    fn set_link(&self, url: Option<&str>) { self.inner.set_link(url); }
    fn print_begin(&self, dpi_x: i32, dpi_y: i32, width_px: i32, height_px: i32) -> i32 { self.inner.print_begin(dpi_x, dpi_y, width_px, height_px) }
    fn print_page_dom(&self, page: i32) -> i32 { self.inner.print_page_dom(page) }
    fn print_render(&self, page: i32, src_y: i32, src_h: i32, out_w: i32, out_h: i32, bgra: &mut [u8]) -> bool { self.inner.print_render(page, src_y, src_h, out_w, out_h, bgra) }
    fn print_end(&self) { self.inner.print_end() }
    fn insert_link(&self, url: &str, text: &str) { self.inner.insert_link(url, text); }
    fn link_ranges(&self) -> Vec<(i32, i32, String)> { self.inner.link_ranges() }
    fn link_at(&self, position: i32) -> Option<String> { Some(self.inner.link_at(position)).filter(|s| !s.is_empty()) }
    fn copy(&self) { self.inner.copy(); }
    fn paste(&self) { self.inner.paste(); }
    fn select_all(&self) { self.inner.select_all(); }
    fn can_undo(&self) -> bool { self.inner.can_undo() }
    fn can_redo(&self) -> bool { self.inner.can_redo() }
}

// -------- RichEdit adapter ----------------------------------------
// Wraps the existing bridge so the same trait can be used against it.
// Kept in a submodule to avoid pulling RichEdit's ~3.2K-line module
// into every downstream that only uses the trait.
pub mod richedit_adapter {
    use super::{BiluFormatting, EditorBackend, SelectionRange, SuperSubStrike};
    use crate::richedit_bridge::RichEditBridge;
    use std::ffi::c_void;
    use std::sync::Arc;

    pub struct RichEditAdapter(pub Arc<RichEditBridge>);

    impl EditorBackend for RichEditAdapter {
        fn hwnd(&self) -> *mut c_void { self.0.hwnd().0 as *mut c_void }

        fn set_plain_text(&self, text: &str) {
            let len = self.0.get_document_length();
            self.0.replace_range(0, len, text);
        }

        fn plain_text(&self) -> String {
            let len = self.0.get_document_length();
            self.0.get_text_range(0, len)
        }

        fn set_geometry(&self, _x: i32, _y: i32, _w: i32, _h: i32) {
            // RichEdit geometry is driven by the parent host today.
        }

        fn selection(&self) -> SelectionRange {
            let (start, end) = self.0.get_selection();
            SelectionRange { start, end }
        }
        fn set_selection(&self, range: SelectionRange) { self.0.select(range.start, range.end); }
        fn document_length(&self) -> i32 { self.0.get_document_length() }
        fn text_range(&self, range: SelectionRange) -> String {
            self.0.get_text_range(range.start, range.end)
        }
        fn insert_at_caret(&self, text: &str) { self.0.insert_text_at_caret(text); }
        fn replace_range(&self, range: SelectionRange, text: &str) {
            self.0.replace_range(range.start, range.end, text);
        }
        fn set_bold(&self, on: bool)      { self.0.set_selection_bold(on); }
        fn set_italic(&self, on: bool)    { self.0.set_selection_italic(on); }
        fn set_underline(&self, on: bool) { self.0.set_selection_underline(on); }
        fn set_superscript(&self, on: bool)   { self.0.set_selection_superscript(on); }
        fn set_subscript(&self, on: bool)     { self.0.set_selection_subscript(on); }
        fn set_strikethrough(&self, on: bool) { self.0.set_selection_strikethrough(on); }
        fn bilu_formatting(&self) -> BiluFormatting {
            let f = self.0.get_selection_formatting();
            BiluFormatting {
                bold: f.bold,
                italic: f.italic,
                underline: f.underline,
            }
        }
        fn super_sub_strike(&self) -> SuperSubStrike {
            let f = self.0.get_selection_formatting();
            SuperSubStrike {
                superscript: f.superscript,
                subscript: f.subscript,
                strikethrough: f.strikethrough,
            }
        }
        fn set_font_family(&self, family: &str) { self.0.set_selection_font_family(family); }
        fn set_font_size(&self, points: f64)    { self.0.set_selection_font_size(points as f32); }
        fn font_family(&self) -> String {
            let (name, _size) = self.0.get_selection_font_name_and_size();
            name
        }
        fn font_size(&self) -> f64 {
            let (_name, size) = self.0.get_selection_font_name_and_size();
            size as f64
        }
        fn set_alignment(&self, alignment: &str) { self.0.set_selection_alignment(alignment); }
        fn alignment(&self) -> String {
            self.0.get_selection_formatting().alignment.unwrap_or_else(|| "left".to_string())
        }
        fn set_foreground_color(&self, rgb: i32) { self.0.set_selection_foreground_color(rgb); }
        fn set_highlight_color(&self, rgb: Option<i32>) { self.0.set_selection_highlight_color(rgb); }
        fn foreground_color(&self) -> i32 {
            // RichEditBridge doesn't expose a getter; return 0
            // (black) as the safe default. Callers that need it
            // can widen the bridge API later.
            0
        }
        fn highlight_color(&self) -> Option<i32> { None }
        fn set_heading_level(&self, level: i32) { self.0.set_selection_heading_level(level); }

        fn focus(&self) { self.0.focus(); }
        fn is_dirty(&self) -> bool { self.0.is_dirty() }
        fn mark_dirty(&self)       { self.0.mark_dirty(); }
        fn mark_clean(&self)       { self.0.clear_dirty(); }
        fn set_read_only(&self, on: bool) { self.0.set_read_only(on); }
        fn is_read_only(&self) -> bool {
            // RichEditBridge doesn't expose is_read_only; safe default.
            false
        }
        fn selected_text(&self) -> String { self.0.get_selected_text() }
        fn set_zoom_percent(&self, percent: i32) {
            // Bridge takes numerator/denominator; percent maps to N/100.
            self.0.set_zoom(percent, 100);
        }
        fn set_background_color(&self, rgb: Option<i32>) {
            self.0.set_background_color(rgb);
        }
        fn set_whole_document_font_and_color(
            &self, family: &str, points: Option<f64>, fore_rgb: Option<i32>,
        ) {
            let face_opt = if family.is_empty() { None } else { Some(family) };
            self.0.set_whole_document_font_and_color(
                face_opt,
                points.map(|p| p as f32),
                fore_rgb,
            );
        }
        fn paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> {
            self.0.get_paragraph_style_ranges()
        }
        fn paragraph_style_ranges_with_custom_styles(
            &self,
            custom_styles: &[scanmaster_core::dom::Style],
        ) -> Vec<(i32, i32, String)> {
            self.0.get_paragraph_style_ranges_with_custom_styles(custom_styles)
        }
        fn word_at(&self, position: i32) -> Option<(i32, i32, String)> {
            self.0.get_word_at(position)
        }
        fn extract_document(
            &self,
        ) -> (
            scanmaster_core::Document,
            std::collections::HashMap<String, Vec<u8>>,
        ) {
            self.0.extract_pages()
        }
        fn load_pages(
            &self,
            pages: &[scanmaster_core::Page],
            image_data: Option<&std::collections::HashMap<String, Vec<u8>>>,
        ) {
            self.0.load_pages(pages, image_data);
        }
        fn insert_image_at_caret(&self, bytes: &[u8], alt_text: Option<&str>,
                                 width: Option<i32>, height: Option<i32>) {
            self.0.insert_image_at_caret(bytes, alt_text, width, height);
        }
        fn image_at(&self, position: i32) -> Option<super::ImageAt> {
            self.0.get_image_at(position).map(|img| super::ImageAt {
                alt_text: img.alt_text,
                bytes: img.bytes,
            })
        }
        fn set_image_alt_text_at(&self, position: i32, alt_text: &str) -> bool {
            // The bridge's set_image_alt_text_at takes an insertion
            // index, not a character position - callers historically
            // passed position and got wrong-image writes on lucky
            // coincidence only. Route through get_image_at first so we
            // find the right entry by position, then use the returned
            // index for the write.
            if let Some(img) = self.0.get_image_at(position) {
                self.0.set_image_alt_text_at(img.index, alt_text);
                true
            } else {
                false
            }
        }
        fn set_paragraph_style_name(&self, name: &str) {
            self.0.set_selection_paragraph_style_name(name);
        }
        fn set_selection_language(&self, lcid: i32) {
            self.0.set_selection_language(lcid);
        }
        fn set_autocorrect_rules(&self, rules: &[(String, String)]) {
            self.0.set_autocorrect_rules(rules);
        }
        fn set_live_spell_check(&self, enabled: bool) {
            self.0.set_live_spell_check(enabled);
        }
        fn notify_reactivation_focus(&self) {
            self.0.notify_reactivation_focus();
        }
        fn apply_style_formatting(&self, style: &scanmaster_core::dom::Style) {
            self.0.apply_style_formatting(style);
        }
        fn find_next(
            &self, pattern: &str, match_case: bool, whole_word: bool,
            use_regex: bool, from_position: i32, wrap_around: bool,
        ) -> Option<super::FindMatch> {
            self.0.find_next(pattern, match_case, whole_word, use_regex,
                             from_position, wrap_around)
                .map(|m| super::FindMatch { start: m.start, end: m.end })
        }
        fn replace_all(
            &self, pattern: &str, replacement: &str, match_case: bool,
            whole_word: bool, use_regex: bool,
        ) -> i32 {
            self.0.replace_all(pattern, replacement, match_case, whole_word, use_regex)
        }
        fn replace_selection_if_matches(
            &self, pattern: &str, replacement: &str, match_case: bool,
            whole_word: bool, use_regex: bool,
        ) -> bool {
            self.0.replace_selection_if_matches(pattern, replacement, match_case, whole_word, use_regex)
        }
        fn set_list_type(&self, list_type: i32) {
            use crate::richedit_bridge::{
                TOM_LIST_NONE, TOM_LIST_BULLET, TOM_LIST_NUMBER,
                TOM_LIST_NUMBER_AS_LC_LETTER, TOM_LIST_NUMBER_AS_UC_LETTER,
            };
            let tom = match list_type {
                1 => Some(TOM_LIST_BULLET),
                2 => Some(TOM_LIST_NUMBER),
                3 => Some(TOM_LIST_NUMBER_AS_LC_LETTER),
                4 => Some(TOM_LIST_NUMBER_AS_UC_LETTER),
                0 => None,
                _ => Some(TOM_LIST_NONE),
            };
            self.0.set_selection_list_type(tom);
        }
        fn set_left_indent_twips(&self, twips: i32)  { self.0.set_selection_left_indent(twips); }
        fn set_space_before_twips(&self, twips: i32) { self.0.set_selection_space_before(twips); }
        fn set_space_after_twips(&self, twips: i32)  { self.0.set_selection_space_after(twips); }
        fn undo(&self) { self.0.undo(); }
        fn redo(&self) { self.0.redo(); }
        fn cut(&self) { self.0.cut(); }
        fn copy(&self) { self.0.copy(); }
        fn paste(&self) { self.0.paste(); }
        fn select_all(&self) { self.0.select_all(); }
        fn can_undo(&self) -> bool { self.0.can_undo() }
        fn can_redo(&self) -> bool {
            // RichEditBridge doesn't expose can_redo; RichEdit's own
            // menu handlers never gated on it either, so return false
            // as the conservative default and revisit if a caller
            // needs a real answer.
            false
        }
    }
}

#[cfg(test)]
mod html_chunk_tests {
    use super::build_html_chunks;
    use scanmaster_core::{Block, BlockType, Page, Run};

    fn para(text: &str, bold: bool) -> Block {
        Block { runs: vec![Run { text: text.into(), bold, ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn a_picture_keeps_its_purpose_when_the_editor_reencodes_it() {
        use super::{Purpose, PurposeMap};
        let encode = |img: &image::DynamicImage, format| {
            let mut out = std::io::Cursor::new(Vec::new());
            img.write_to(&mut out, format).unwrap();
            out.into_inner()
        };
        let picture = |shift: u32| image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(300, 200, |x, y| image::Rgb([((x + shift) % 256) as u8, y as u8, 90])));
        let jpeg = encode(&picture(0), image::ImageFormat::Jpeg);
        let png = encode(&image::load_from_memory(&jpeg).unwrap(), image::ImageFormat::Png);
        let mut map = PurposeMap::default();
        map.set(&jpeg, Purpose::Decorative);
        assert_eq!(map.get(&png), Some(Purpose::Decorative));
        assert_eq!(map.get(&encode(&picture(100), image::ImageFormat::Png)), None);
        map.set(&png, Purpose::Informative);
        assert_eq!(map.get(&jpeg), None);
    }

    #[test]
    fn structured_save_html_keeps_structure_pages_and_images() {
        use super::{document_from_structured_html, ImageAt};
        let jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        let html = "<html><body>\n<h1>Title</h1>\n<p>plain <b>bold</b></p>\n\
                    <ul>\n<li>one</li>\n<li>two</li>\n</ul>\n<!--smqh-page-->\n\
                    <table>\n<tr><td><p>a</p>\n</td><td><p><i>b</i></p>\n</td></tr>\n</table>\n\
                    <p><img src=\"smqh-pos:42\" alt=\"\"></p>\n<p><img src=\"smqh-pos:7\" alt=\"x\"></p>\n</body></html>\n";
        let (doc, images) = document_from_structured_html(html, |pos| {
            (pos == 42).then(|| ImageAt { alt_text: Some("Cat".into()), bytes: jpeg.clone() })
        });
        assert_eq!(doc.pages.len(), 2);
        let p1 = &doc.pages[0].blocks;
        assert_eq!((p1[0].block_kind.clone(), p1[0].level), (BlockType::Heading, 1));
        assert!(p1[1].runs.iter().any(|r| r.bold && r.text == "bold"));
        assert_eq!(p1.iter().filter(|b| b.block_kind == BlockType::List).count(), 2);
        let p2 = &doc.pages[1].blocks;
        let rows = p2[0].table_rows.as_ref().expect("table survives the save");
        assert!(rows[0][1][0].runs[0].italic);
        // pos 7 has no bytes, so only one image block survives.
        let imgs: Vec<&Block> = p2.iter().filter(|b| b.block_kind == BlockType::Image).collect();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].image_path.as_deref(), Some("images/image1.jpg"));
        assert_eq!(imgs[0].image_alt.as_deref(), Some("Cat"));
        assert_eq!(images.get("images/image1.jpg"), Some(&jpeg));
    }

    #[test]
    fn named_styles_travel_as_user_state_with_a_names_table() {
        let styled = |t: &str, style: &str| Block { style: style.into(), ..para(t, false) };
        let quote = Block { block_kind: BlockType::Quote, ..para("q", false) };
        let pages = vec![Page {
            blocks: vec![styled("a", "Caption"), styled("b", "Normal"), styled("c", "My-Style|x"), styled("d", "Caption"), quote],
            ..Default::default()
        }];
        let (chunks, _) = build_html_chunks(&pages, None, usize::MAX);
        let html = chunks.concat();
        assert!(html.starts_with("<html><body style=\"white-space: pre-wrap\"><!--smqh-styles:Caption|My%2DStyle%7Cx|Quote-->"), "{html}");
        assert!(html.contains("<p style=\"-qt-user-state:0\">a</p><p>b</p><p style=\"-qt-user-state:1\">c</p><p style=\"-qt-user-state:0\">d</p>"), "{html}");
        assert!(html.contains("<blockquote style=\"-qt-user-state:2\">q</blockquote>"), "{html}");
    }

    #[test]
    fn paragraph_language_travels_in_the_style_table() {
        let fr = Block { lang: Some("fr-FR".into()), ..para("Bonjour", false) };
        let cap_de = Block { style: "Caption".into(), lang: Some("de".into()), ..para("Bild", false) };
        let h = Block { block_kind: BlockType::Heading, level: 2, lang: Some("es".into()), ..para("Hola", false) };
        let pages = vec![Page { blocks: vec![fr, cap_de, h], ..Default::default() }];
        let (chunks, _) = build_html_chunks(&pages, None, usize::MAX);
        let html = chunks.concat();
        assert!(html.contains("<!--smqh-styles:%1Ffr%2DFR|Caption%1Fde|%1Fes-->"), "{html}");
        assert!(html.contains("<h2 style=\"-qt-user-state:2\">Hola</h2>"), "{html}");
    }

    #[test]
    fn consecutive_list_items_share_one_list() {
        let item = |t: &str, ordered: bool| Block {
            block_kind: BlockType::List,
            is_ordered: ordered,
            runs: vec![Run { text: t.into(), ..Default::default() }],
            ..Default::default()
        };
        let pages = vec![Page {
            blocks: vec![item("a", true), item("b", true), item("c", false), para("p", false), item("d", false)],
            ..Default::default()
        }];
        let (chunks, _) = build_html_chunks(&pages, None, usize::MAX);
        let html = chunks.concat();
        assert!(html.contains("<ol><li>a</li><li>b</li></ol><ul><li>c</li></ul><p>p</p><ul><li>d</li></ul></body>"), "{html}");
    }

    #[test]
    fn nested_lists_keep_their_level_style_and_start_in_the_editor() {
        let item = |t: &str, level: i32, ordered: bool, style: &str, start: i32| Block {
            block_kind: BlockType::List,
            level,
            is_ordered: ordered,
            list_style: style.into(),
            list_start: start,
            runs: vec![Run { text: t.into(), ..Default::default() }],
            ..Default::default()
        };
        let pages = vec![Page {
            blocks: vec![
                item("a", 1, false, "bullet", 1),
                item("a1", 2, true, "arabic", 1),
                item("a2", 2, true, "arabic", 1),
                item("b", 1, false, "bullet", 1),
                item("seven", 1, true, "lcletter", 7),
            ],
            ..Default::default()
        }];
        let (chunks, _) = build_html_chunks(&pages, None, usize::MAX);
        let html = chunks.concat();
        assert!(html.contains("<ul><li>a<ol><li>a1</li><li>a2</li></ol></li><li>b</li></ul><ol type=\"a\" start=\"7\"><li>seven</li></ol></body>"), "{html}");
    }

    #[test]
    fn tables_reach_the_editor_instead_of_vanishing() {
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![
                vec![vec![para("vi", true)], vec![para("Emacs", true)]],
                vec![vec![para("k", false)], vec![para("CTRL-p", false), para("<prev>", false)]],
            ]),
            ..Default::default()
        };
        let pages = vec![Page { blocks: vec![para("Before", false), table, para("After", false)], ..Default::default() }];
        let (chunks, _) = build_html_chunks(&pages, None, usize::MAX);
        let html = chunks.concat();
        assert!(html.contains("<p>Before</p><table"), "{html}");
        assert!(html.contains("<tr><td><b>vi</b></td><td><b>Emacs</b></td></tr>"), "{html}");
        assert!(html.contains("<td><div>CTRL-p</div><div>&lt;prev&gt;</div></td>"), "{html}");
        assert!(html.contains("</table><p>After</p>"), "{html}");
    }
}

fn is_word_unit(u: u16) -> bool {
    char::from_u32(u as u32).is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '\'') || (0xD800..=0xDFFF).contains(&u)
}

fn is_space_unit(u: u16) -> bool {
    matches!(u, 0x20 | 0x09 | 0xA0)
}

/// UTF-16 units of the character at the start of `ahead` (a surrogate pair,
/// or CR LF, counts as one).
fn char_len_forward(ahead: &[u16]) -> usize {
    match ahead {
        [] => 0,
        [0x0D, 0x0A, ..] => 2,
        [h, l, ..] if (0xD800..0xDC00).contains(h) && (0xDC00..0xE000).contains(l) => 2,
        _ => 1,
    }
}

fn char_len_backward(behind: &[u16]) -> usize {
    match behind {
        [] => 0,
        [.., 0x0D, 0x0A] => 2,
        [.., h, l] if (0xD800..0xDC00).contains(h) && (0xDC00..0xE000).contains(l) => 2,
        _ => 1,
    }
}

/// Units from the caret to the start of the next word (Ctrl+Delete): the
/// rest of the word and the spaces after it, or one other character.
fn word_len_forward(ahead: &[u16]) -> usize {
    let mut i = 0;
    if ahead.first().is_some_and(|&u| is_word_unit(u)) {
        while i < ahead.len() && is_word_unit(ahead[i]) {
            i += 1;
        }
    } else if ahead.first().is_some_and(|&u| !is_space_unit(u)) {
        i = char_len_forward(ahead);
    }
    while i < ahead.len() && is_space_unit(ahead[i]) {
        i += 1;
    }
    i
}

/// Units from the start of the word to the caret (Ctrl+Backspace): the
/// spaces before the caret and the word before them, or one other character.
fn word_len_backward(behind: &[u16]) -> usize {
    let mut i = behind.len();
    while i > 0 && is_space_unit(behind[i - 1]) {
        i -= 1;
    }
    if i > 0 && is_word_unit(behind[i - 1]) {
        while i > 0 && is_word_unit(behind[i - 1]) {
            i -= 1;
        }
    } else if i > 0 {
        i -= char_len_backward(&behind[..i]);
    }
    behind.len() - i
}

#[cfg(test)]
mod delete_tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn word_and_character_spans() {
        assert_eq!(word_len_forward(&u("hello world")), 6);
        assert_eq!(word_len_forward(&u("   world")), 3);
        assert_eq!(word_len_forward(&u(", next")), 2);
        assert_eq!(word_len_backward(&u("say hello")), 5);
        assert_eq!(word_len_backward(&u("say hello   ")), 8);
        assert_eq!(word_len_backward(&u("end.")), 1);
        assert_eq!(char_len_forward(&u("\r\nx")), 2);
        assert_eq!(char_len_backward(&u("a😀")), 2);
        assert_eq!(word_len_backward(&u("don't")), 5);
    }
}

#[cfg(test)]
mod table_command_tests {
    use super::{TableCell, TableCommand};

    fn cell(row: i32, column: i32, header_rows: i32, header: &str) -> TableCell {
        TableCell { row, column, rows: 4, columns: 3, header_rows, header: header.to_string(), text: String::new(), column_span: 1, row_span: 1, h_align: 0, v_align: 0, row_header: String::new(), title: String::new(), description: String::new(), first_column_header: false, column_width: 0, align: 0, borders: true, shade: String::new() }
    }

    fn said(command: TableCommand, result: i32, now: TableCell) -> String {
        let before = TableCell { rows: 4, columns: 3, header_rows: 1, ..now.clone() };
        command.announcement(result, &before, Some(&now))
    }


    #[test]
    fn the_position_report_names_the_cell_its_headers_and_its_merge() {
        let mut c = TableCell { text: "31".to_string(), row: 2, column: 1, rows: 8, columns: 4, ..cell(2, 1, 1, "Age") };
        assert_eq!(c.position_report(false), "Row 3 of 8, column 2 of 4, Age: 31.");
        c.column_span = 2;
        assert_eq!(c.position_report(false), "Row 3 of 8, column 2 of 4, Age: 31, merged across 2 columns.");
        c.row_span = 3;
        assert!(c.position_report(false).ends_with("merged across 2 columns and down 3 rows."));
        c.column_span = 1;
        c.row_span = 1;
        c.row_header = "Ann".to_string();
        assert_eq!(c.position_report(false), "Row 3 of 8, column 2 of 4, Age: 31.");
        assert_eq!(c.position_report(true), "Row 3 of 8, column 2 of 4, Age, row header Ann: 31.");
        c.h_align = 1;
        c.v_align = 1;
        assert!(c.position_report(false).ends_with("aligned middle center."));
        let header = TableCell { text: "Age".to_string(), ..cell(0, 1, 1, "") };
        assert_eq!(header.position_report(false), "Row 1 of 4, column 2 of 3, header row: Age.");
        let blank = cell(1, 0, 0, "");
        assert_eq!(blank.position_report(true), "Row 2 of 4, column 1 of 3, blank.");
    }

    #[test]
    fn a_cell_line_from_the_editor_has_all_its_fields() {
        let c = TableCell::parse("1	2	8	4	1	Age	31	2	1	1	2	Ann").unwrap();
        assert_eq!((c.column_span, c.row_span, c.h_align, c.v_align, c.row_header.as_str()), (2, 1, 1, 2, "Ann"));
        // An older editor sends fewer; they default.
        let old = TableCell::parse("1	2	8	4	1	Age	31").unwrap();
        assert_eq!((old.column_span, old.h_align, old.row_header.as_str()), (1, 0, ""));
    }

    #[test]
    fn the_look_commands_say_what_they_did() {
        let info = "1\t1\t4\t3\t1\tAge\t31\t1\t1\t0\t0\tAnn\t\t\t0\t2880\t1\t0\tFFFFCC";
        let cell = TableCell::parse(info).expect("parses");
        assert_eq!((cell.column_width, cell.align, cell.borders, cell.shade.as_str()), (2880, 1, false, "FFFFCC"));
        // An older shim's fifteen fields: borders on, nothing else.
        let old = TableCell::parse("1\t1\t4\t3\t1\tAge\t31\t1\t1\t0\t0\tAnn\t\t\t0").expect("parses");
        assert_eq!((old.column_width, old.align, old.borders, old.shade.as_str()), (0, 0, true, ""));
        let say = |c: TableCommand, result: i32, a: i32| c.announcement_with(result, &cell, Some(&cell), a, 0);
        assert_eq!(say(TableCommand::ColumnWidth, 1, 2880), "1 column 144 points wide.");
        assert_eq!(say(TableCommand::ColumnWidth, 2, 30), "2 columns 1.5 points wide.");
        assert_eq!(say(TableCommand::ColumnWidth, 1, 0), "1 column as wide as the contents need.");
        assert_eq!(say(TableCommand::DistributeColumns, 3, 0), "3 columns spread to the same width.");
        assert_eq!(say(TableCommand::TableAlign, 1, 1), "Table aligned center.");
        assert_eq!(say(TableCommand::TableBorders, 1, 0), "Table borders off.");
        assert_eq!(say(TableCommand::Shading, 4, 0xFFFFCC), "4 cells shaded light yellow.");
        assert_eq!(say(TableCommand::Shading, 1, -1), "Shading taken off 1 cell.");
        assert_eq!(TableCommand::from_number(66), Some(TableCommand::Shading));
        assert_eq!(TableCommand::from_number(60), None);
        assert_eq!(super::points_text(20), "1 point");
        assert_eq!(super::points_text(1440), "72 points");
    }

    #[test]
    fn the_title_and_description_are_said_on_reaching_a_table_and_when_reading_the_position() {
        let info = "1\t0\t4\t3\t1\tAge\t31\t1\t1\t0\t0\tAnn\tSales\tBy month\t1";
        let cell = TableCell::parse(info).expect("parses");
        assert_eq!((cell.title.as_str(), cell.description.as_str(), cell.first_column_header), ("Sales", "By month", true));
        assert_eq!(cell.intro().as_deref(), Some("Table Sales. By month."));
        assert!(cell.position_report(true).starts_with("Table Sales. By month. Row 2 of 4, column 1 of 3"), "{}", cell.position_report(true));
        let only_title = TableCell { description: String::new(), ..cell.clone() };
        assert_eq!(only_title.intro().as_deref(), Some("Table Sales."));
        let plain = TableCell::parse("0\t0\t2\t2\t0\t\tx\t1\t1\t0\t0\t\t\t\t0").expect("parses");
        assert_eq!(plain.intro(), None);
        assert!(plain.position_report(false).starts_with("Row 1 of 2"), "{}", plain.position_report(false));
        // An older shim's twelve fields still read.
        assert!(TableCell::parse("0\t0\t2\t2\t0\t\tx\t1\t1\t0\t0\t").is_some());
    }

    #[test]
    fn navigation_split_formulas_and_fill_say_what_happened() {
        use TableCommand::*;
        let now = TableCell { text: "20".to_string(), ..cell(4, 0, 1, "N") };
        let before = TableCell { rows: 5, ..now.clone() };
        assert_eq!(GoToCell.announcement(1, &before, Some(&now)), "N: 20, row 5, column 1.");
        assert!(SplitTable.announcement(2, &before, Some(&now)).starts_with("Table split. The new table below has 2 rows."));
        assert_eq!(AverageAbove.announcement(3, &before, Some(&now)), "Average 20 inserted, from 3 numbers above.");
        assert_eq!(MaximumLeft.announcement(1, &before, Some(&now)), "Maximum 20 inserted, from 1 number to the left.");
        assert!(FillDown.announcement(2, &before, Some(&now)).starts_with("2 cells filled down."));
        assert!(SplitTable.refusal(-3).contains("first row"));
        assert_eq!(GoToCell.refusal(-17), "That cell isn't in the table.");
        assert!(FillRight.refusal(-16).starts_with("Nothing to fill."));
        assert!(CountLeft.refusal(-7).contains("to the left"));
        // Three sort keys: columns packed in a, two flag bits each in b, and "selected rows only".
        let said = Sort.announcement_with(3, &before, Some(&now), 0 | (2 << 8), 8 | 64);
        assert!(said.starts_with("3 rows sorted by column 1, ascending, as text; then column 2, ascending, as numbers, selected rows only."), "{said}");
        for n in [43, 44, 45, 46, 47, 48, 50, 57, 58, 59] {
            assert_eq!(TableCommand::from_number(n).map(|c| c as i32), Some(n));
        }
        assert_eq!(TableCommand::from_number(49), None);
        assert_eq!(TableCommand::from_number(60), None);
    }

    #[test]
    fn pasting_and_cutting_cells_say_what_happened_or_why_not() {
        use TableCommand::*;
        let now = TableCell { text: "Ann".to_string(), ..cell(2, 0, 1, "Name") };
        let before = TableCell { rows: 3, ..now.clone() };
        assert_eq!(PasteRowsAbove.announcement(1, &before, Some(&now)), "1 row pasted above. Name: Ann, row 3, column 1. The table has 4 rows.");
        assert!(PasteColumnsRight.announcement(2, &before, Some(&now)).starts_with("2 columns pasted to the right."));
        assert!(PasteCells.announcement(4, &before, Some(&now)).starts_with("4 cells pasted over the cells from here."));
        assert!(CutRows.announcement(1, &before, Some(&now)).starts_with("1 row cut to the clipboard."));
        assert!(PasteRowsAbove.refusal(-15).starts_with("Nothing to paste."));
        assert!(PasteRowsAbove.refusal(-3).contains("header"));
        assert!(PasteCells.refusal(-2).contains("Merged"));
        assert_eq!(TableCommand::from_number(41), Some(CutColumns));
        assert_eq!(TableCommand::from_number(42), None);
    }
    #[test]
    fn an_inserted_row_is_said_with_its_place_and_the_new_size() {
        assert_eq!(
            said(TableCommand::RowsAbove, 1, cell(1, 1, 1, "Age")),
            "Row inserted above. Age: blank, row 2, column 2. The table has 4 rows."
        );
        assert_eq!(
            said(TableCommand::RowsBelow, 2, cell(2, 0, 1, "Name")),
            "2 rows inserted below. Name: blank, row 3, column 1. The table has 4 rows."
        );
    }

    #[test]
    fn a_new_header_row_says_so_and_columns_count_columns() {
        assert_eq!(
            said(TableCommand::RowsAbove, 1, cell(0, 0, 2, "")),
            "Row inserted above. Header row. blank, row 1, column 1. The table has 4 rows."
        );
        assert_eq!(
            said(TableCommand::ColumnsLeft, 1, cell(0, 1, 1, "")),
            "Column inserted to the left. blank, row 1, column 2. The table has 3 columns."
        );
    }

    #[test]
    fn inserted_cells_say_which_way_the_rest_went_and_what_grew() {
        let now = cell(1, 0, 1, "Name");
        let before = TableCell { columns: 2, ..now.clone() };
        assert_eq!(
            TableCommand::CellsRight.announcement(1, &before, Some(&now)),
            "Cell inserted, cells moved right. Name: blank, row 2, column 1. A column was added at the end; the table has 3 columns."
        );
        assert_eq!(said(TableCommand::CellsDown, 2, now), "2 cells inserted, cells moved down. Name: blank, row 2, column 1.");
    }

    #[test]
    fn selections_say_what_is_selected() {
        let top = TableCell { text: "Age".to_string(), ..cell(0, 1, 1, "") };
        assert_eq!(said(TableCommand::SelectColumn, 4, top), "Column 2, Age, selected.");
        assert_eq!(said(TableCommand::SelectRow, 3, cell(2, 0, 1, "Name")), "Row 3 selected.");
        assert_eq!(said(TableCommand::SelectRow, 6, cell(1, 0, 1, "Name")), "2 rows selected, rows 2 to 3.");
        assert_eq!(said(TableCommand::SelectTable, 12, cell(0, 0, 1, "")), "Table selected: 4 rows, 3 columns.");
        assert!(!TableCommand::SelectTable.changes_the_table() && TableCommand::DeleteTable.changes_the_table());
    }

    #[test]
    fn deletions_say_what_went_and_where_the_cursor_is() {
        assert_eq!(
            said(TableCommand::DeleteRows, 1, cell(0, 0, 0, "")),
            "Row deleted. A header row was deleted. blank, row 1, column 1. The table has 4 rows."
        );
        assert_eq!(
            said(TableCommand::DeleteColumns, 2, cell(1, 0, 1, "Name")),
            "2 columns deleted. Name: blank, row 2, column 1. The table has 3 columns."
        );
        assert_eq!(said(TableCommand::DeleteCellsUp, 1, cell(1, 0, 1, "Name")), "Cell deleted, cells moved up. Name: blank, row 2, column 1.");
        let one = TableCell { columns: 1, ..cell(1, 0, 1, "Name") };
        assert!(said(TableCommand::DeleteColumns, 1, one).ends_with("The table has 1 column."));
        assert_eq!(TableCommand::DeleteRows.announcement(-5, &cell(1, 0, 1, ""), None), "Table deleted.");
        assert!(TableCommand::DeleteRows.refusal(0).starts_with("Not in a table."));
        assert!(TableCommand::DeleteCellsLeft.refusal(-2).ends_with("can't be deleted here."));
        assert!(TableCommand::DeleteCellsUp.refusal(-3).ends_with("Use Delete Rows."));
    }

    #[test]
    fn merging_splitting_and_aligning_are_said() {
        assert_eq!(said(TableCommand::Merge, 2, cell(1, 0, 1, "Name")), "2 cells merged into one. Name: blank, row 2, column 1.");
        assert_eq!(
            said(TableCommand::Split, 2, cell(1, 0, 1, "Name")),
            "Cell split into 2 cells. Name: blank, row 2, column 1. The table has 4 rows, 3 columns."
        );
        assert_eq!(said(TableCommand::AlignMiddleCenter, 1, cell(1, 0, 1, "")), "1 cell aligned middle center.");
        assert_eq!(said(TableCommand::AlignBottomRight, 4, cell(1, 0, 1, "")), "4 cells aligned bottom right.");
        assert_eq!(said(TableCommand::HeaderRow, 1, cell(1, 0, 1, "")), "Header row on: the first 1 row is the column headers.");
        assert_eq!(said(TableCommand::HeaderRow, -6, cell(1, 0, 0, "")), "Header row off.");
        // Off is answered with -6: that is a success, not a refusal to say "Not in a table" about.
        assert!(TableCommand::HeaderRow.succeeded(-6) && TableCommand::HeaderRow.succeeded(1));
        assert!(!TableCommand::HeaderRow.succeeded(0) && !TableCommand::Sort.succeeded(-6));
    }

    #[test]
    fn conversions_sorting_moving_and_sums_are_said() {
        let before = cell(1, 0, 1, "Name");
        let now = TableCell { text: "42".to_string(), ..cell(2, 1, 1, "Age") };
        assert_eq!(TableCommand::ToText.announcement_with(6, &before, None, 2, 0), "Table converted to text. The 6 cells are separated by commas.");
        assert_eq!(TableCommand::FromText.announcement_with(6, &before, Some(&now), 0, 2), "Text converted to a table: 4 rows, 3 columns.");
        assert_eq!(
            TableCommand::Sort.announcement_with(3, &before, Some(&now), -1, 3),
            "3 rows sorted by column 1, descending, as numbers. Age: 42, row 3, column 2."
        );
        assert_eq!(
            TableCommand::MoveRowDown.announcement_with(1, &before, Some(&now), 0, 0),
            "1 row moved down. Age: 42, row 3, column 2. Row 3 of 4."
        );
        assert_eq!(TableCommand::SumAbove.announcement_with(2, &before, Some(&now), 0, 0), "Sum 42 inserted, adding 2 numbers above.");
        assert_eq!(TableCommand::SumLeft.announcement_with(1, &before, Some(&now), 0, 0), "Sum 42 inserted, adding 1 number to the left.");
    }

    #[test]
    fn the_newer_refusals_say_what_to_do() {
        assert!(TableCommand::Merge.refusal(-8).starts_with("Select two or more cells"));
        assert!(TableCommand::Split.refusal(-11).contains("isn't merged"));
        assert!(TableCommand::FromText.refusal(-9).starts_with("Select the text"));
        assert!(TableCommand::Sort.refusal(-2).contains("merged cells"));
        assert!(TableCommand::MoveRowUp.refusal(-14).contains("first"));
        assert!(TableCommand::MoveRowDown.refusal(-14).contains("last"));
        assert!(TableCommand::MoveRowDown.refusal(-3).contains("header"));
        assert!(TableCommand::SumAbove.refusal(-7).contains("above"));
        assert!(TableCommand::Sort.refusal(0).starts_with("Not in a table."));
    }

    #[test]
    fn commands_are_found_by_their_number() {
        for n in 1..=41 {
            assert_eq!(TableCommand::from_number(n).map(|c| c as i32), Some(n));
        }
        assert_eq!(TableCommand::from_number(0), None);
        assert_eq!(TableCommand::from_number(42), None);
    }

    #[test]
    fn a_cell_tells_how_far_it_spans() {
        let c = TableCell::parse("1	0	3	2	1	Name	Ann	2	3").unwrap();
        assert_eq!((c.column_span, c.row_span), (2, 3));
        let old = TableCell::parse("1	0	3	2	1	Name	Ann").unwrap();
        assert_eq!((old.column_span, old.row_span), (1, 1));
    }
}

/// Open-then-save through the real Qt editor. Needs the shim and Qt beside the test
/// program: `scripts/editor-roundtrip-test.ps1` arranges that and runs it.
#[cfg(all(test, feature = "qt-editor"))]
mod live_editor_roundtrip {
    use super::{build_html_chunks, document_from_structured_html};
    use scanmaster_core::{Block, BlockType, Document, Note, Page, Run};
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, TranslateMessage, MSG, PM_REMOVE, WINDOW_EX_STYLE, WNDCLASSW,
        WS_OVERLAPPEDWINDOW,
    };

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    fn pump(host: &scanmaster_qt_host::QtHost) {
        unsafe {
            let mut msg = MSG::default();
            for _ in 0..5 {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).into() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                host.pump_events();
            }
        }
    }

    fn run(t: &str) -> Run {
        Run { text: t.into(), ..Default::default() }
    }

    fn sample() -> Document {
        let para = |runs: Vec<Run>| Block { block_kind: BlockType::Paragraph, runs, ..Default::default() };
        let item = |t: &str| Block { block_kind: BlockType::List, level: 1, runs: vec![run(t)], space_after: 120, ..Default::default() };
        let cell = |r: Run| vec![para(vec![r])];
        let blocks = vec![
            Block { block_kind: BlockType::Heading, level: 1, runs: vec![run("A heading")], ..Default::default() },
            para(vec![run("Plain words only.")]),
            para(vec![
                run("plain "),
                Run { font_face: Some("Arial".into()), font_size: Some(28), colour: Some("#FF0000".into()), ..run("styled") },
                run(" "),
                Run { highlight: Some("#FFFF00".into()), ..run("marked") },
                run(" "),
                Run { font_face: Some("Courier New".into()), ..run("mono()") },
                run(" "),
                Run { link: Some("https://example.com/a".into()), ..run("a link") },
                run(" note"),
                Run { note_ref: Some("n1".into()), superscript: true, ..run("1") },
                run(" end"),
            ]),
            Block { alignment: "center".into(), indent_left: 720, indent_right: 360, indent_first: 360, space_before: 240, space_after: 120, line_spacing: 360, ..para(vec![run("indented and spaced")]) },
            Block { indent_left: 720, indent_first: -360, ..para(vec![run("hanging")]) },
            para(vec![run("flush again")]),
            Block { block_kind: BlockType::Quote, runs: vec![run("quoted words")], ..Default::default() },
            Block { block_kind: BlockType::Code, runs: vec![run("let x = 1;")], ..Default::default() },
            Block { block_kind: BlockType::Code, runs: vec![run("def f():\n    if x:\n        return  1\n\n# end")], ..Default::default() },
            para(vec![run("Version: 1.0\nLevel: beginner")]),
            para(vec![run("two  spaces")]),
            item("one"),
            item("two"),
            Block { block_kind: BlockType::Table, table_rows: Some(vec![vec![cell(run("Name")), cell(Run { colour: Some("#0000FF".into()), ..run("blue cell") })]]), ..Default::default() },
            para(vec![run("last")]),
        ];
        let mut doc = Document { pages: vec![Page { number: 1, blocks, ..Default::default() }], ..Default::default() };
        doc.notes.push(Note { id: "n1".into(), kind: "footnote".into(), runs: vec![run("The note.")] });
        doc
    }

    /// What each block says about its formatting.
    fn signature(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| {
                let mut runs: Vec<(String, String)> = Vec::new();
                for r in &b.runs {
                    let look = format!("{:?}/{:?}/{:?}/{:?}/{:?}/{:?}", r.font_face, r.font_size, r.colour, r.highlight, r.link, r.note_ref);
                    match runs.last_mut() {
                        Some((l, t)) if *l == look => t.push_str(&r.text),
                        _ => runs.push((look, r.text.clone())),
                    }
                }
                let cells: Vec<Vec<String>> = b.table_rows.iter().flatten().flatten().map(|c| signature(c)).collect();
                let align = if b.alignment.is_empty() { "left" } else { &b.alignment };
                format!(
                    "{:?} {align} ind={}/{}/{} space={}/{}/{} {runs:?} {cells:?}",
                    b.block_kind, b.indent_left, b.indent_right, b.indent_first, b.space_before, b.space_after, b.line_spacing
                )
            })
            .collect()
    }

    #[test]
    #[ignore = "needs the Qt shim; run scripts/editor-roundtrip-test.ps1"]
    fn open_then_save_keeps_formatting() {
        let host = scanmaster_qt_host::QtHost::load_default().expect("the editor shim");
        let editor = unsafe {
            let class = w!("SmqhRoundtripHost");
            let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), lpszClassName: class, ..Default::default() };
            RegisterClassW(&wc);
            // Never shown.
            let parent = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("round trip"), WS_OVERLAPPEDWINDOW, 0, 0, 800, 600, None, None, None, None).expect("window");
            host.create_editor(parent.0 as *mut _, 0, 0, 800, 600).expect("editor")
        };
        pump(&host);
        let doc = sample();
        let expected = signature(&doc.pages[0].blocks);
        // All at once, and one block to a chunk (how a large file is loaded).
        for max_blocks in [1000, 1] {
            let (chunks, _) = build_html_chunks(&doc.pages, None, max_blocks);
            if max_blocks > 1 {
                editor.load_html_document(&chunks[0], &[]).expect("load");
            } else {
                editor.load_html_begin(&chunks, &[]).expect("load in chunks");
                while editor.load_html_poll().0 == 1 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert!(editor.load_html_finish());
            }
            pump(&host);
            let (saved, _) = document_from_structured_html(&editor.structured_html(), |_| None);
            let got = signature(&saved.pages[0].blocks);
            assert_eq!(got.join("\n"), expected.join("\n"), "chunks of {max_blocks}\n{}", editor.structured_html());
        }

        // What is said as the cursor arrives on each line of a list.
        let lists = scanmaster_core::markdown::import_markdown("Start\n\n- apple\n- pear\n    1. nested\n\nBetween\n\n3. three\n4. four\n", "lists");
        editor.load_html_document(&build_html_chunks(&lists.pages, None, 1000).0[0], &[]).expect("load");
        pump(&host);
        let text = editor.plain_text().replace("\r\n", "\n");
        let said: Vec<String> = ["Start", "apple", "pear", "nested", "Between", "three", "four"]
            .iter()
            .map(|word| {
                let at = text[..text.find(word).expect("the line")].encode_utf16().count() as i32;
                crate::list_speech::entered_item(0, &editor.format_at(at)).unwrap_or_default()
            })
            .collect();
        assert_eq!(said, ["", "Bullet", "Bullet", "1. level 2", "", "3.", "4."]);

        // Links in a Markdown file and an EPUB book: opened, then saved in each format.
        let markdown ="# Links\n\nSee [the site](https://example.com/page) and write to [us](mailto:a@example.com).\n\n- [x] done\n- [ ] to do\n";
        let links = |d: &Document| -> Vec<(String, String)> {
            d.pages.iter().flat_map(|p| &p.blocks).flat_map(|b| &b.runs).filter_map(|r| r.link.clone().map(|l| (r.text.clone(), l))).collect()
        };
        let wanted = vec![("the site".to_string(), "https://example.com/page".to_string()), ("us".to_string(), "mailto:a@example.com".to_string())];
        let from_markdown = scanmaster_core::markdown::import_markdown(markdown, "links");
        let from_epub = scanmaster_core::epub::read_epub(&scanmaster_core::epub::write_epub(&from_markdown).expect("epub"), "links").expect("read epub");
        for opened in [from_markdown, from_epub] {
            assert_eq!(links(&opened), wanted);
            editor.load_html_document(&build_html_chunks(&opened.pages, None, 1000).0[0], &[]).expect("load");
            pump(&host);
            let (saved, _) = document_from_structured_html(&editor.structured_html(), |_| None);
            assert_eq!(links(&saved), wanted, "{}", editor.structured_html());
            let md = scanmaster_core::markdown::export_markdown(&saved);
            assert!(md.contains("[the site](https://example.com/page)") && md.contains("- [x] done") && md.contains("- [ ] to do"), "{md}");
            let epub = scanmaster_core::epub::read_epub(&scanmaster_core::epub::write_epub(&saved).expect("epub"), "links").expect("read epub");
            assert_eq!(links(&epub), wanted);
            let docx = scanmaster_core::docx::read_docx(&scanmaster_core::docx::write_docx(&saved).expect("docx"), "links").expect("read docx");
            assert_eq!(links(&docx), wanted);
            assert_eq!(links(&scanmaster_core::rtf_read::import_rtf(scanmaster_core::rtf::export_rtf(&saved).as_bytes(), "links")), wanted);
        }

        // Formatting given in the editor is saved; a view over the whole document is not.
        let save = || document_from_structured_html(&editor.structured_html(), |_| None).0.pages[0].blocks[0].clone();
        let load = |text: &str| {
            let doc = Document { pages: vec![Page { number: 1, blocks: vec![Block { runs: vec![run(text)], ..Default::default() }], ..Default::default() }], ..Default::default() };
            editor.load_html_document(&build_html_chunks(&doc.pages, None, 10).0[0], &[]).expect("load");
            pump(&host);
        };
        load("format me");
        editor.set_selection(0, 6);
        editor.set_font_family("Arial");
        editor.set_font_size(14.0);
        editor.set_foreground_color(0x008000);
        editor.set_highlight_color(Some(0xFFFF00));
        editor.set_left_indent_twips(720);
        editor.set_whole_document_font_and_color("Verdana", Some(20.0), Some(0xFFFFFF));
        let b = save();
        let r = &b.runs[0];
        assert_eq!((r.text.as_str(), r.font_face.as_deref(), r.font_size), ("format", Some("Arial"), Some(28)));
        assert_eq!((r.colour.as_deref(), r.highlight.as_deref()), (Some("#008000"), Some("#FFFF00")));
        assert_eq!(b.indent_left, 720);
        assert!(b.runs[1].font_face.is_none() && b.runs[1].colour.is_none() && b.runs[1].font_size.is_none(), "{:?}", b.runs[1]);

        // Making a paragraph a heading drops the size it had: the heading's size is its look.
        load("title");
        editor.set_selection(0, 5);
        editor.set_font_size(14.0);
        editor.set_selection(0, 0);
        editor.set_heading_level(2);
        let b = save();
        assert_eq!((b.block_kind, b.runs[0].font_size), (BlockType::Heading, None));

        // Copied and pasted text keeps its formatting.
        load("copy");
        editor.set_selection(0, 4);
        editor.set_foreground_color(0xFF0000);
        editor.copy();
        editor.set_selection(4, 4);
        editor.paste();
        pump(&host);
        let b = save();
        let red: String = b.runs.iter().filter(|r| r.colour.as_deref() == Some("#FF0000")).map(|r| r.text.as_str()).collect();
        assert_eq!(red, "copycopy", "{:?}", b.runs);
    }
}
