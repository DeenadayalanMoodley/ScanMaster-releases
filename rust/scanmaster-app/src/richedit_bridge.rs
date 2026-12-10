//! Native RichEdit (RICHEDIT50W) editor bridge with TOM interop.
//!
//! This is the Rust replacement for the WebView2 + ProseMirror editor path,
//! porting the C# `ScanMasterRichEditBox.cs` to Rust. The editor is a native
//! Win32 `RICHEDIT50W` control (loaded from `msftedit.dll`) with:
//!
//! - TOM (Text Object Model) access via `ITextDocument`/`ITextRange`/
//!   `ITextFont`/`ITextPara` (early-bound COM via `windows-rs`, NOT
//!   `IDispatch` late-binding - the RichEditSpike README explicitly warned
//!   against carrying `dynamic`/IDispatch into production).
//! - A custom server-side UIA provider (see `uia_provider.rs`) that exposes
//!   heading level and named style attributes NVDA reads, registered via
//!   `WM_GETOBJECT` + `UiaReturnRawElementProvider`.
//! - Cross-thread COM safety: NVDA queries the UIA provider from its own
//!   background UIA thread; all TOM access marshals onto the UI thread via
//!   `PostMessageW` with a custom message.
//!
//! Unlike the old WebView2 bridge (`editor_bridge.rs`), the TOM API is
//! synchronous (direct COM, no async JS bridge), so this module has no
//! `async` methods and no tokio dependency.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{BSTR, Interface};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Ole::{OleGetClipboard, OleSetClipboard};
use windows::Win32::UI::Controls::{
    EM_CANUNDO, EM_EMPTYUNDOBUFFER, EM_GETLINECOUNT, EM_LINEFROMCHAR, EM_LINEINDEX,
    EM_LINELENGTH, EM_POSFROMCHAR, EM_SETREADONLY, EM_UNDO,
};
use windows::Win32::UI::Controls::RichEdit::{
    EM_GETOLEINTERFACE, EM_REDO, EM_SETBKGNDCOLOR, EM_SETEDITSTYLE,
    EM_SETLANGOPTIONS, EM_SETTEXTMODE, EM_SETZOOM, SES_CTFALLOWEMBED, SES_CTFALLOWPROOFING,
    SES_CTFNOLOCK,
    SES_CTFALLOWSMARTTAG, SES_USECTF, TM_MULTICODEPAGE, TM_MULTILEVELUNDO, TM_RICHTEXT,
};
use windows::Win32::UI::Controls::RichEdit::ITextDocument;
use windows::Win32::UI::Controls::RichEdit::{EM_GETEVENTMASK, EM_SETEVENTMASK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SendMessageW, WM_COPY, WM_CUT,
    WM_PASTE, WM_SETREDRAW, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_VISIBLE,
    WS_VSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, ES_WANTRETURN,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows::core::PCWSTR;

use scanmaster_core::dom::{Block, BlockType, Document, Page, Run};

/// Custom message sent to the RichEdit's parent window to marshal a TOM
/// access closure onto the UI thread. NVDA queries the UIA provider from its
/// own background thread; the TOM COM pointer from `EM_GETOLEINTERFACE` is
/// apartment-bound to the UI thread. The C# fix uses `Dispatcher.Invoke`;
/// the Rust equivalent is `PostMessageW` with this custom message ID.
///
/// `wParam` is a boxed `Box<dyn FnOnce() + Send>` pointer cast to `usize`.
/// The parent's `wndproc` receives this, calls the closure, and frees the
/// box.
pub const WM_TOM_MARSHAL: u32 = 0x0400 + 0x0001; // WM_USER + 1

/// TOM unit constants (matching the C# `TomUnit` values).
pub const TOM_CHARACTER: i32 = 1;
pub const TOM_WORD: i32 = 2;
pub const TOM_PARAGRAPH: i32 = 4;
pub const TOM_STORY: i32 = 6;

/// TOM tri-state values for boolean formatting attributes.
pub const TOM_TRUE: i32 = -1;
pub const TOM_FALSE: i32 = 0;
pub const TOM_UNDEFINED: i32 = -9999999;
pub const TOM_AUTO_COLOR: i32 = -9999997;
pub const TOM_TOGGLE: i32 = -9999998;

/// TOM paragraph alignment values.
pub const TOM_ALIGN_LEFT: i32 = 0;
pub const TOM_ALIGN_CENTER: i32 = 1;
pub const TOM_ALIGN_RIGHT: i32 = 2;
pub const TOM_ALIGN_JUSTIFY: i32 = 3;

/// TOM paragraph style constants for headings (negative values).
/// `tomParaStyleHeading1 = -(1+1) = -2`, etc.
pub fn tom_para_style_heading(level: i32) -> i32 {
    -(level + 1)
}
pub const TOM_PARA_STYLE_NORMAL: i32 = -1;

/// Converts a TOM paragraph style constant to a style name.
fn tom_style_to_name(style: i32) -> String {
    match style {
        TOM_PARA_STYLE_NORMAL => "Normal".to_string(),
        -2 => "Heading 1".to_string(),
        -3 => "Heading 2".to_string(),
        -4 => "Heading 3".to_string(),
        -5 => "Heading 4".to_string(),
        -6 => "Heading 5".to_string(),
        -7 => "Heading 6".to_string(),
        -8 => "Heading 7".to_string(),
        -9 => "Heading 8".to_string(),
        -10 => "Heading 9".to_string(),
        _ => "Normal".to_string(),
    }
}

/// Inverse of `tom_style_to_name`'s `"Heading N"` naming - returns `N`
/// (1-9) for a heading style name, `0` for anything else (`"Normal"`,
/// `"Quote"`, or any other named style). Used by `extract_pages` to
/// recover a real `BlockType::Heading`/`level` from `get_paragraph_style_ranges`'s
/// style-name strings.
fn heading_level_for_style_name(style_name: &str) -> i32 {
    style_name
        .strip_prefix("Heading ")
        .and_then(|n| n.parse::<i32>().ok())
        .filter(|&n| (1..=9).contains(&n))
        .unwrap_or(0)
}

/// TOM list type constants - real values from the Text Object Model 2
/// spec (`tomListNone`/`tomListBullet`/`tomListNumberAsArabic`/etc.), NOT
/// arbitrary Rust-side numbers. `TOM_LIST_NUMBER_AS_LC_LETTER`/
/// `_UC_LETTER` added alongside `set_selection_list_type` to give
/// `dialogs::bullets_numbering` a real way to distinguish its "number
/// style" radio group (Arabic/lowercase/uppercase) - previously ALL of
/// None/Bullet/Numbered collapsed to the same "Quote" named-style stand-in
/// with no real TOM list formatting applied at all.
pub const TOM_LIST_NONE: i32 = 0;
pub const TOM_LIST_BULLET: i32 = 1;
pub const TOM_LIST_NUMBER: i32 = 2;
pub const TOM_LIST_NUMBER_AS_LC_LETTER: i32 = 3;
pub const TOM_LIST_NUMBER_AS_UC_LETTER: i32 = 4;

/// UIA attribute IDs (matching the C# constants).
pub const UIA_STYLE_NAME_ATTRIBUTE_ID: i32 = 40033;
pub const UIA_STYLE_ID_ATTRIBUTE_ID: i32 = 40034;
pub const UIA_ANNOTATION_TYPES_ATTRIBUTE_ID: i32 = 40031;
pub const UIA_HEADING_LEVEL_PROPERTY_ID: i32 = 30173;

/// UIA StyleId heading values.
pub const STYLE_ID_HEADING_BASE: i32 = 70001;
pub const STYLE_ID_NORMAL: i32 = 70012;

/// UIA HeadingLevel values.
pub const UIA_HEADING_LEVEL_NONE: i32 = 80050;

/// UIA mixed attribute value sentinel.
pub const UIA_MIXED_ATTRIBUTE_VALUE: i32 = -1;

/// AnnotationType_Footnote.
pub const ANNOTATION_TYPE_FOOTNOTE: i32 = 60010;

/// The U+FFFC embedded object character (used by RichEdit for inline images
/// and OLE objects).
pub const EMBEDDED_OBJECT_CHAR: char = '\u{FFFC}';

/// The U+FFF9/FFFB separator characters used by RichEdit for table cell
/// delimiters.
pub const TABLE_START_CHAR: char = '\u{FFF9}';
pub const TABLE_END_CHAR: char = '\u{FFFB}';
pub const TABLE_CELL_CHAR: char = '\u{0007}';

/// The form-feed character used as a page-break marker.
pub const PAGE_BREAK_CHAR: char = '\u{000C}';

/// The LCID for "no proofing" (spell check disabled).
pub const NO_PROOFING_LCID: i32 = 0x0400;

/// RichEdit event mask for selection change notifications.
pub const ENM_SELCHANGE: u32 = 0x0008_0000;
pub const EN_SELCHANGE: u32 = 0x0702;
pub const EM_SET_EVENT_MASK: u32 = 0x0445;

/// IMF_SPELLCHECKING flag for EM_SETLANGOPTIONS.
pub const IMF_SPELLCHECKING: u32 = 0x0800;

/// The main RichEdit editor bridge. Owns the native `RICHEDIT50W` window
/// handle and provides the synchronous TOM-based API surface (a port of
/// `ScanMasterRichEditBox.cs`'s ~69 public methods).
///
/// Unlike the old `EditorBridge` (WebView2), this is NOT `Clone` and NOT
/// async - TOM is synchronous COM, and the bridge is only ever accessed
/// from the UI thread (or marshaled onto it via `PostMessageW`).
pub struct RichEditBridge {
    /// The native RICHEDIT50W window handle.
    hwnd: HWND,
    /// The ITextDocument COM interface, obtained via EM_GETOLEINTERFACE.
    /// Cached for the lifetime of the bridge.
    doc: Option<ITextDocument>,
    /// Whether the document has been modified (heuristic dirty flag).
    dirty: AtomicBool,
    /// Whether live spell checking is enabled.
    live_spell_check: AtomicBool,
    /// Inserted image alt-text list (parallel to U+FFFC chars in the text).
    /// Tracks images in insertion order for extraction.
    inserted_images: RefCell<Vec<InsertedImage>>,
    /// The default font face captured at creation time (for "reset to
    /// default" when a Dom.Run field is null).
    default_font_face: String,
    /// The default font size in points.
    default_font_size: f32,
    /// The default foreground color (COLORREF, BGR).
    default_fore_color: i32,
    /// The default background color (COLORREF, BGR).
    default_back_color: i32,
    /// The default LCID.
    default_lcid: i32,
    /// Real autocorrect rules (trigger word, case-insensitive -> replacement),
    /// set via `set_autocorrect_rules` and consulted by
    /// `apply_autocorrect_at_caret`, called from `main.rs`'s RichEdit child
    /// subclass right after a trigger character (space/tab/newline) is
    /// forwarded to the real control.
    autocorrect_rules: RefCell<Vec<(String, String)>>,
}

/// Tracks an inserted image for later extraction.
#[derive(Clone)]
struct InsertedImage {
    /// Character offset of the U+FFFC placeholder.
    char_index: i32,
    /// Alt text (if any).
    alt_text: Option<String>,
    /// Raw image bytes (if captured).
    bytes: Vec<u8>,
}

/// Selection formatting info (tri-state, matching C# `SelectionFormatting`).
#[derive(Debug, Clone, Default)]
pub struct SelectionFormatting {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub superscript: Option<bool>,
    pub subscript: Option<bool>,
    pub strikethrough: Option<bool>,
    pub alignment: Option<String>,
}

/// A find/replace match result.
#[derive(Debug, Clone)]
pub struct FindMatch {
    pub start: i32,
    pub end: i32,
}

/// An image found during extraction.
#[derive(Debug, Clone)]
pub struct ExtractedImage {
    pub index: i32,
    pub alt_text: Option<String>,
    pub bytes: Vec<u8>,
}

/// Paragraph info for UIA queries.
#[derive(Debug, Clone)]
pub struct ParagraphInfo {
    pub start: i32,
    pub end: i32,
    pub heading_level: i32,
    pub style_name: String,
}

impl RichEditBridge {
    /// Creates a new RICHEDIT50W child window inside the given parent, sets
    /// up TOM, and returns the bridge. The parent must be a real visible
    /// window.
    ///
    /// # Safety
    /// The parent HWND must be valid and owned by the calling thread.
    pub unsafe fn create(parent: HWND) -> windows::core::Result<Self> {
        // Load msftedit.dll (must be loaded before creating RICHEDIT50W
        // windows).
        let lib_name = to_wide("msftedit.dll");
        let _lib = LoadLibraryExW(PCWSTR(lib_name.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map_err(|e| {
                eprintln!("[richedit] Failed to load msftedit.dll: {e:?}");
                e
            })?;

        // Create the RICHEDIT50W child window.
        let class_name = to_wide("RICHEDIT50W");
        let style = WINDOW_STYLE(
            (WS_CHILD.0 | WS_VISIBLE.0 | WS_VSCROLL.0
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_WANTRETURN as u32
                | ES_NOHIDESEL as u32) as u32,
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            style,
            0,
            0,
            800,
            600,
            Some(parent),
            None,
            None,
            None,
        )?;

        // Set text mode: rich text, multi-level undo, multi-codepage.
        let text_mode = TM_RICHTEXT.0 | TM_MULTILEVELUNDO.0 | TM_MULTICODEPAGE.0;
        SendMessageW(
            hwnd,
            EM_SETTEXTMODE,
            Some(WPARAM(text_mode as usize)),
            Some(LPARAM(0)),
        );

        // Enable selection change notifications.
        SendMessageW(
            hwnd,
            EM_SET_EVENT_MASK,
            Some(WPARAM(0)),
            Some(LPARAM(ENM_SELCHANGE as isize)),
        );

        // Get the ITextDocument COM interface via EM_GETOLEINTERFACE.
        let doc = get_text_document(hwnd)?;

        // Capture default font properties from a fresh range at position 0.
        let (default_font_face, default_font_size, default_fore_color, default_back_color, default_lcid) =
            capture_defaults(&doc);

        Ok(Self {
            hwnd,
            doc: Some(doc),
            dirty: AtomicBool::new(false),
            live_spell_check: AtomicBool::new(false),
            inserted_images: RefCell::new(Vec::new()),
            default_font_face,
            default_font_size,
            default_fore_color,
            default_back_color,
            default_lcid,
            autocorrect_rules: RefCell::new(Vec::new()),
        })
    }

    /// Returns the native RichEdit window handle.
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Returns the ITextDocument COM interface (for UIA provider use).
    /// Must only be called on the UI thread.
    pub fn text_document(&self) -> Option<&ITextDocument> {
        self.doc.as_ref()
    }

    // ─── Selection ───────────────────────────────────────────────────

    /// Gets the current selection as (start, end) character offsets.
    pub fn get_selection(&self) -> (i32, i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(start) = sel.GetStart() {
                        if let Ok(end) = sel.GetEnd() {
                            return (start, end);
                        }
                    }
                }
            }
            (0, 0)
        }
    }

    /// Sets the selection to (start, end). End of -1 means to end of document.
    pub fn select(&self, start: i32, end: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, if end < 0 { i32::MAX } else { end }) {
                    let _ = range.Select();
                }
            }
        }
    }

    /// Selects all text in the document.
    pub fn select_all(&self) {
        self.select(0, -1);
    }

    /// Gets the currently selected text.
    pub fn get_selected_text(&self) -> String {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(text) = sel.GetText() {
                        return text.to_string();
                    }
                }
            }
            String::new()
        }
    }

    /// Gets the text in the range [start, end).
    pub fn get_text_range(&self, start: i32, end: i32) -> String {
        unsafe {
            if let Some(doc) = &self.doc {
                let end_val = if end < 0 { i32::MAX } else { end };
                if let Ok(range) = doc.Range(start, end_val) {
                    if let Ok(text) = range.GetText() {
                        return text.to_string();
                    }
                }
            }
            String::new()
        }
    }

    /// The content as paragraphs with their alignment and every run's own
    /// formatting (font, size, colour, bold, italic, underline, strikethrough,
    /// superscript, subscript) - `extract_pages` keeps only the text. Reads
    /// character by character, so it's meant for short content such as a
    /// header or footer.
    pub fn formatted_blocks(&self) -> Vec<Block> {
        #[derive(PartialEq, Clone)]
        struct Fmt {
            bold: bool,
            italic: bool,
            underline: bool,
            strike: bool,
            sup: bool,
            sub: bool,
            face: String,
            half_points: i32,
            colour: Option<String>,
        }
        let mut blocks = Vec::new();
        let Some(doc) = &self.doc else { return blocks };
        let len = self.get_document_length();
        let text: Vec<u16> = self.get_text_range(0, len).encode_utf16().collect();
        let on = |v: windows::core::Result<i32>| v.unwrap_or(TOM_FALSE) == TOM_TRUE;
        unsafe {
            let mut para_start = 0usize;
            while para_start <= text.len() {
                let para_end = text[para_start..].iter().position(|&c| c == 13 || c == 11).map_or(text.len(), |p| para_start + p);
                let mut block = Block { runs: Vec::new(), ..Default::default() };
                if let Ok(range) = doc.Range(para_start as i32, para_start as i32) {
                    if let Ok(para) = range.GetPara() {
                        block.alignment = match para.GetAlignment().unwrap_or(TOM_ALIGN_LEFT) {
                            TOM_ALIGN_CENTER => "center",
                            TOM_ALIGN_RIGHT => "right",
                            TOM_ALIGN_JUSTIFY => "justify",
                            _ => "left",
                        }
                        .to_string();
                    }
                }
                let mut current: Option<(Fmt, Vec<u16>)> = None;
                for i in para_start..para_end {
                    let Ok(range) = doc.Range(i as i32, i as i32 + 1) else { continue };
                    let Ok(font) = range.GetFont() else { continue };
                    let fore = font.GetForeColor().unwrap_or(TOM_AUTO_COLOR);
                    let fmt = Fmt {
                        bold: on(font.GetBold()),
                        italic: on(font.GetItalic()),
                        underline: font.GetUnderline().unwrap_or(0) != 0,
                        strike: on(font.GetStrikeThrough()),
                        sup: on(font.GetSuperscript()),
                        sub: on(font.GetSubscript()),
                        face: font.GetName().map(|b| b.to_string()).unwrap_or_default(),
                        half_points: (font.GetSize().unwrap_or(self.default_font_size) * 2.0).round() as i32,
                        colour: (fore != TOM_AUTO_COLOR && fore >= 0).then(|| format!("#{:06X}", colorref_to_rgb(fore))),
                    };
                    match &mut current {
                        Some((f, chars)) if *f == fmt => chars.push(text[i]),
                        _ => {
                            if let Some((f, chars)) = current.take() {
                                block.runs.push(run_from(f.clone(), &chars));
                            }
                            current = Some((fmt, vec![text[i]]));
                        }
                    }
                }
                if let Some((f, chars)) = current.take() {
                    block.runs.push(run_from(f, &chars));
                }
                blocks.push(block);
                para_start = para_end + 1;
            }
        }
        fn run_from(f: Fmt, chars: &[u16]) -> Run {
            Run {
                text: String::from_utf16_lossy(chars),
                bold: f.bold,
                italic: f.italic,
                underline: f.underline,
                strikethrough: f.strike,
                superscript: f.sup,
                subscript: f.sub,
                font_face: (!f.face.is_empty()).then_some(f.face),
                font_size: (f.half_points > 0).then_some(f.half_points),
                colour: f.colour,
                ..Default::default()
            }
        }
        // A trailing empty paragraph is the control's own final mark.
        while blocks.last().is_some_and(|b: &Block| b.runs.iter().all(|r| r.text.is_empty())) {
            blocks.pop();
        }
        blocks
    }

    /// Gets the total document length (excluding trailing implicit '\r').
    pub fn get_document_length(&self) -> i32 {
        unsafe {
            if let Some(doc) = &self.doc {
                // Create a range from 0 to a very large value; the range
                // will clamp to the actual end.
                if let Ok(range) = doc.Range(0, i32::MAX) {
                    if let Ok(end) = range.GetEnd() {
                        // RichEdit always has a trailing '\r' that is not
                        // part of the user's content. Subtract 1 if the
                        // last char is '\r'.
                        let text = range.GetText().unwrap_or_default();
                        let text = text.to_string();
                        if text.ends_with('\r') {
                            return end - 1;
                        }
                        return end;
                    }
                }
            }
            0
        }
    }

    // ─── Text editing ─────────────────────────────────────────────────

    /// Inserts text at the current caret position.
    pub fn insert_text_at_caret(&self, text: &str) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    let _ = sel.SetText(&BSTR::from(text));
                    // Real bug found and fixed here (confirmed via a real
                    // running control, not guessed - `EM_GETTEXTLENGTH`/
                    // `WM_GETTEXT` queried directly against the live
                    // RichEdit window before and after each insertion):
                    // `ITextRange::SetText` leaves the range spanning the
                    // text it just inserted (start unchanged, end at the
                    // NEW text's end) rather than collapsing the caret
                    // past it, the way real keystrokes typed directly into
                    // the control always do. Every caller of this
                    // function (page breaks, OCR text insertion, AI
                    // Assistant insertion, anything using this as its
                    // insertion path rather than going through native
                    // WM_CHAR handling) left the caret sitting at the
                    // START of whatever it just inserted, not after it -
                    // so any further typing landed BEFORE the inserted
                    // text instead of after, silently pushing a page break
                    // (or any other insertion) toward wherever the LAST
                    // insertion point happened to be, one keystroke at a
                    // time, rather than leaving it in a stable position.
                    // `Collapse(0)` (tomEnd) fixes it to match ordinary
                    // typing's own caret behavior.
                    let _ = sel.Collapse(0);
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Replaces the text in [start, end) with the given text.
    pub fn replace_range(&self, start: i32, end: i32, text: &str) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, end) {
                    let _ = range.SetText(&BSTR::from(text));
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    // ─── Character formatting ────────────────────────────────────────

    /// Gets the formatting of the current selection (tri-state).
    pub fn get_selection_formatting(&self) -> SelectionFormatting {
        unsafe {
            let mut fmt = SelectionFormatting::default();
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        fmt.bold = tom_tri_to_bool(font.GetBold().unwrap_or(TOM_UNDEFINED));
                        fmt.italic = tom_tri_to_bool(font.GetItalic().unwrap_or(TOM_UNDEFINED));
                        fmt.underline =
                            tom_tri_to_bool(font.GetUnderline().unwrap_or(TOM_UNDEFINED));
                        fmt.superscript =
                            tom_tri_to_bool(font.GetSuperscript().unwrap_or(TOM_UNDEFINED));
                        fmt.subscript =
                            tom_tri_to_bool(font.GetSubscript().unwrap_or(TOM_UNDEFINED));
                        fmt.strikethrough =
                            tom_tri_to_bool(font.GetStrikeThrough().unwrap_or(TOM_UNDEFINED));
                    }
                    if let Ok(para) = sel.GetPara() {
                        let align = para.GetAlignment().unwrap_or(TOM_ALIGN_LEFT);
                        fmt.alignment = match align {
                            TOM_ALIGN_LEFT => Some("left".to_string()),
                            TOM_ALIGN_CENTER => Some("center".to_string()),
                            TOM_ALIGN_RIGHT => Some("right".to_string()),
                            TOM_ALIGN_JUSTIFY => Some("justify".to_string()),
                            _ => None,
                        };
                    }
                }
            }
            fmt
        }
    }

    /// Sets bold on the current selection.
    pub fn set_selection_bold(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetBold(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets italic on the current selection.
    pub fn set_selection_italic(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetItalic(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets underline on the current selection.
    pub fn set_selection_underline(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetUnderline(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets superscript on the current selection.
    pub fn set_selection_superscript(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetSuperscript(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets subscript on the current selection.
    pub fn set_selection_subscript(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetSubscript(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Gets strikethrough state of the current selection (tri-state).
    pub fn get_selection_strikethrough(&self) -> Option<bool> {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        return tom_tri_to_bool(font.GetStrikeThrough().unwrap_or(TOM_UNDEFINED));
                    }
                }
            }
            None
        }
    }

    /// Sets strikethrough on the current selection.
    pub fn set_selection_strikethrough(&self, on: bool) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetStrikeThrough(if on { TOM_TRUE } else { TOM_FALSE });
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the foreground color (RGB 0xRRGGBB) on the current selection.
    pub fn set_selection_foreground_color(&self, rgb: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetForeColor(rgb_to_colorref(rgb));
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the highlight color (RGB 0xRRGGBB, or None to clear) on the
    /// current selection.
    pub fn set_selection_highlight_color(&self, rgb: Option<i32>) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let color = match rgb {
                            Some(c) => rgb_to_colorref(c),
                            None => TOM_AUTO_COLOR,
                        };
                        let _ = font.SetBackColor(color);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the font family name on the current selection.
    pub fn set_selection_font_family(&self, name: &str) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetName(&BSTR::from(name));
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the font size in points on the current selection.
    pub fn set_selection_font_size(&self, points: f32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetSize(points);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Gets the font face name and size (points) of the current selection.
    /// Used to pre-populate the Font dialog - real gap fixed there, this
    /// was previously skipped entirely with a "not in SelectionFormatting"
    /// comment even though `ITextFont::GetName`/`GetSize` were already used
    /// elsewhere in this file (`capture_defaults`).
    pub fn get_selection_font_name_and_size(&self) -> (String, f32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let name = font.GetName().map(|b| b.to_string()).unwrap_or_default();
                        let size = font.GetSize().unwrap_or(self.default_font_size);
                        if !name.is_empty() {
                            return (name, size);
                        }
                    }
                }
            }
            (self.default_font_face.clone(), self.default_font_size)
        }
    }

    /// Sets the language LCID on the current selection.
    pub fn set_selection_language(&self, lcid: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        let _ = font.SetLanguageID(lcid);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Gets the language LCID of the current selection.
    pub fn get_selection_language(&self) -> i32 {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(font) = sel.GetFont() {
                        return font.GetLanguageID().unwrap_or(self.default_lcid);
                    }
                }
            }
            self.default_lcid
        }
    }

    // ─── Paragraph formatting ────────────────────────────────────────

    /// Sets the alignment on the current selection.
    pub fn set_selection_alignment(&self, alignment: &str) {
        let tom_align = match alignment {
            "left" => TOM_ALIGN_LEFT,
            "center" => TOM_ALIGN_CENTER,
            "right" => TOM_ALIGN_RIGHT,
            "justify" => TOM_ALIGN_JUSTIFY,
            _ => return,
        };
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        let _ = para.SetAlignment(tom_align);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the left indent in twips on the current selection.
    pub fn set_selection_left_indent(&self, twips: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        // SetIndents(first, left, right) - set first-line indent
                        // to 0, left indent to twips, right indent to 0.
                        let _ = para.SetIndents(0.0, twips as f32, 0.0);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets space before in twips on the current selection.
    pub fn set_selection_space_before(&self, twips: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        let _ = para.SetSpaceBefore(twips as f32);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets space after in twips on the current selection.
    pub fn set_selection_space_after(&self, twips: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        let _ = para.SetSpaceAfter(twips as f32);
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Applies a `Style`'s formatting directly to the current selection -
    /// real gap closed here (user-reported: "let's do the custom styles
    /// now"): the ONLY way to apply a "style" here is via the small
    /// closed set `set_selection_paragraph_style_name` understands
    /// (Normal + Heading 1-9), since RichEdit's real TOM style API has no
    /// concept of an arbitrary named style at all (see that function's
    /// own doc comment). Every OTHER style (built-in or custom) is
    /// applied as direct formatting instead - the actual visible result
    /// is the same, and unlike a real named-style tag, direct formatting
    /// genuinely survives save/reload through any of this app's export
    /// formats, since it's real character/paragraph formatting they
    /// already all preserve. `set_selection_paragraph_style_name` is
    /// still called too, so a style based on "Heading 2" etc. keeps
    /// getting the real semantic heading tag alongside its look.
    pub fn apply_style_formatting(&self, style: &scanmaster_core::dom::Style) {
        if let Some(face) = &style.font_face {
            self.set_selection_font_family(face);
        }
        if let Some(half_points) = style.font_size {
            self.set_selection_font_size(half_points as f32 / 2.0);
        }
        if let Some(b) = style.bold {
            self.set_selection_bold(b);
        }
        if let Some(i) = style.italic {
            self.set_selection_italic(i);
        }
        if let Some(u) = style.underline {
            self.set_selection_underline(u);
        }
        if let Some(colour) = &style.colour {
            if let Some(rgb) = parse_colour(colour) {
                self.set_selection_foreground_color(rgb);
            }
        }
        if let Some(alignment) = &style.alignment {
            self.set_selection_alignment(alignment);
        }
        if let Some(twips) = style.space_before {
            self.set_selection_space_before(twips);
        }
        if let Some(twips) = style.space_after {
            self.set_selection_space_after(twips);
        }
        self.set_selection_paragraph_style_name(&style.name);
    }

    /// Sets the heading level (0=Normal, 1-9) on the current selection.
    pub fn set_selection_heading_level(&self, level: i32) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        if level == 0 {
                            let _ = para.SetStyle(TOM_PARA_STYLE_NORMAL);
                        } else {
                            let _ = para.SetStyle(tom_para_style_heading(level));
                        }
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Sets the paragraph style name on the current selection.
    pub fn set_selection_paragraph_style_name(&self, name: &str) {
        // Map known style names to TOM paragraph style constants.
        let style = match name {
            "Normal" => Some(TOM_PARA_STYLE_NORMAL),
            "Heading 1" | "Heading1" => Some(tom_para_style_heading(1)),
            "Heading 2" | "Heading2" => Some(tom_para_style_heading(2)),
            "Heading 3" | "Heading3" => Some(tom_para_style_heading(3)),
            "Heading 4" | "Heading4" => Some(tom_para_style_heading(4)),
            "Heading 5" | "Heading5" => Some(tom_para_style_heading(5)),
            "Heading 6" | "Heading6" => Some(tom_para_style_heading(6)),
            "Heading 7" | "Heading7" => Some(tom_para_style_heading(7)),
            "Heading 8" | "Heading8" => Some(tom_para_style_heading(8)),
            "Heading 9" | "Heading9" => Some(tom_para_style_heading(9)),
            _ => None,
        };
        if let Some(style) = style {
            unsafe {
                if let Some(doc) = &self.doc {
                    if let Ok(sel) = doc.GetSelection() {
                        if let Ok(para) = sel.GetPara() {
                            let _ = para.SetStyle(style);
                        }
                    }
                }
                self.dirty.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Applies a real TOM list type (`TOM_LIST_*`) to the current
    /// selection's paragraph(s) - `None` clears list formatting
    /// (`TOM_LIST_NONE`). Real fix for `dialogs::bullets_numbering`,
    /// which previously applied a "Quote" named-style stand-in for BOTH
    /// bullet and numbered lists (no real TOM list formatting at all,
    /// and no way to tell the two apart). `list_level` mirrors
    /// `emit_block_at`'s own `SetListLevelIndex` call during document
    /// load - kept at the same default (0) here since the dialog doesn't
    /// expose nested-list-level selection.
    pub fn set_selection_list_type(&self, list_type: Option<i32>) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        let _ = para.SetListType(list_type.unwrap_or(TOM_LIST_NONE));
                        if list_type.is_some() {
                            let _ = para.SetListLevelIndex(0);
                        }
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Gets the style name at the caret position.
    pub fn get_style_name_at_caret(&self) -> String {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(sel) = doc.GetSelection() {
                    if let Ok(para) = sel.GetPara() {
                        let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                        return tom_style_to_name(style);
                    }
                }
            }
            "Normal".to_string()
        }
    }

    // ─── Document-level operations ───────────────────────────────────

    /// Sets the zoom (numerator/denominator, 0/0 = 100%).
    pub fn set_zoom(&self, numerator: i32, denominator: i32) {
        unsafe {
            SendMessageW(
                self.hwnd,
                EM_SETZOOM,
                Some(WPARAM(numerator as usize)),
                Some(LPARAM(denominator as isize)),
            );
        }
    }

    /// Sets the background color (RGB 0xRRGGBB, or None for default).
    pub fn set_background_color(&self, rgb: Option<i32>) {
        unsafe {
            let color = match rgb {
                Some(c) => rgb_to_colorref(c),
                None => TOM_AUTO_COLOR,
            };
            SendMessageW(
                self.hwnd,
                EM_SETBKGNDCOLOR,
                Some(WPARAM(0)),
                Some(LPARAM(color as isize)),
            );
        }
    }

    /// Sets the font and color for the entire document.
    pub fn set_whole_document_font_and_color(
        &self,
        font_face: Option<&str>,
        points: Option<f32>,
        fore_rgb: Option<i32>,
    ) {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(0, i32::MAX) {
                    if let Ok(font) = range.GetFont() {
                        if let Some(face) = font_face {
                            let _ = font.SetName(&BSTR::from(face));
                        }
                        if let Some(size) = points {
                            let _ = font.SetSize(size);
                        }
                        if let Some(rgb) = fore_rgb {
                            let _ = font.SetForeColor(rgb_to_colorref(rgb));
                        }
                    }
                }
            }
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    // ─── Edit commands ───────────────────────────────────────────────

    /// Undo the last operation.
    pub fn undo(&self) {
        unsafe {
            SendMessageW(self.hwnd, EM_UNDO, None, None);
        }
    }

    /// Redo the last undone operation.
    pub fn redo(&self) {
        unsafe {
            SendMessageW(self.hwnd, EM_REDO, None, None);
        }
    }

    /// Cut the selection to the clipboard.
    pub fn cut(&self) {
        unsafe {
            SendMessageW(self.hwnd, WM_CUT, None, None);
        }
    }

    /// Copy the selection to the clipboard.
    pub fn copy(&self) {
        unsafe {
            SendMessageW(self.hwnd, WM_COPY, None, None);
        }
    }

    /// Paste from the clipboard.
    pub fn paste(&self) {
        unsafe {
            SendMessageW(self.hwnd, WM_PASTE, None, None);
        }
    }

    /// Whether undo is available.
    pub fn can_undo(&self) -> bool {
        unsafe {
            SendMessageW(self.hwnd, EM_CANUNDO, None, None).0 != 0
        }
    }

    /// Clears the undo buffer.
    pub fn clear_undo_buffer(&self) {
        unsafe {
            SendMessageW(self.hwnd, EM_EMPTYUNDOBUFFER, None, None);
        }
    }

    /// Sets the read-only state.
    pub fn set_read_only(&self, on: bool) {
        unsafe {
            SendMessageW(
                self.hwnd,
                EM_SETREADONLY,
                Some(WPARAM(if on { 1 } else { 0 })),
                None,
            );
        }
    }

    // ─── Find/Replace ────────────────────────────────────────────────

    /// Finds the next occurrence of a pattern. Uses regex matching on the
    /// full plain text (matching the C# implementation).
    ///
    /// Real bug found and fixed here, same root cause and same
    /// investigation as `emit_block_at`'s own fix (see that function's doc
    /// comment for the full story): `regex`'s match positions
    /// (`m.start()`/`m.end()`) are UTF-8 BYTE offsets into the Rust
    /// `full_text` string, but `FindMatch`'s `start`/`end` (and the
    /// `from_position` this function receives) are TOM/RichEdit UTF-16
    /// code-unit positions - two different callers, `dialogs::find_replace`
    /// and NVDA/UIA-adjacent navigation, both feed/consume these as if they
    /// were the same unit. Any search text before or within the match
    /// containing non-ASCII multi-byte UTF-8 (which - per the EPUB
    /// investigation - is common, not a corner case) would search from/
    /// report the wrong position. Fixed with `utf16_to_byte_index`/
    /// `byte_to_utf16_index` converting at both boundaries.
    pub fn find_next(
        &self,
        pattern: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
        from_position: i32,
        wrap_around: bool,
    ) -> Option<FindMatch> {
        let full_text = self.get_text_range(0, -1);
        let regex = build_find_regex(pattern, match_case, whole_word, use_regex)?;
        let byte_from = utf16_to_byte_index(&full_text, from_position.max(0) as usize);

        // Search from from_position to end.
        if let Some(m) = regex.find_at(&full_text, byte_from) {
            return Some(FindMatch {
                start: byte_to_utf16_index(&full_text, m.start()) as i32,
                end: byte_to_utf16_index(&full_text, m.end()) as i32,
            });
        }

        // Wrap around if requested.
        if wrap_around && from_position > 0 {
            if let Some(m) = regex.find(&full_text) {
                let start = byte_to_utf16_index(&full_text, m.start()) as i32;
                if start < from_position {
                    let end = byte_to_utf16_index(&full_text, m.end()) as i32;
                    return Some(FindMatch { start, end });
                }
            }
        }

        None
    }

    /// Replaces all occurrences of a pattern. Returns the count of
    /// replacements. Writes in reverse document order to keep earlier
    /// offsets valid.
    ///
    /// Same real bug/fix as `find_next` - `regex`'s match positions are
    /// UTF-8 byte offsets, `replace_range` expects TOM/UTF-16 code-unit
    /// positions. Converted via `byte_to_utf16_index`.
    pub fn replace_all(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> i32 {
        let full_text = self.get_text_range(0, -1);
        let regex = match build_find_regex(pattern, match_case, whole_word, use_regex) {
            Some(r) => r,
            None => return 0,
        };

        let matches: Vec<_> = regex.find_iter(&full_text)
            .map(|m| (byte_to_utf16_index(&full_text, m.start()) as i32, byte_to_utf16_index(&full_text, m.end()) as i32))
            .collect();
        let count = matches.len() as i32;

        // Apply in reverse order.
        for (start, end) in matches.into_iter().rev() {
            self.replace_range(start, end, replacement);
        }

        count
    }

    /// Replaces the current selection if it matches the pattern.
    pub fn replace_selection_if_matches(
        &self,
        pattern: &str,
        replacement: &str,
        match_case: bool,
        whole_word: bool,
        use_regex: bool,
    ) -> bool {
        let selected = self.get_selected_text();
        let regex = match build_find_regex(pattern, match_case, whole_word, use_regex) {
            Some(r) => r,
            None => return false,
        };
        if regex.is_match(&selected) {
            self.insert_text_at_caret(replacement);
            return true;
        }
        false
    }

    /// Gets the word at the given position.
    pub fn get_word_at(&self, position: i32) -> Option<(i32, i32, String)> {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(position, position) {
                    // Expand to word boundaries.
                    let _ = range.Expand(TOM_WORD);
                    if let (Ok(start), Ok(end), Ok(text)) =
                        (range.GetStart(), range.GetEnd(), range.GetText())
                    {
                        return Some((start, end, text.to_string()));
                    }
                }
            }
            None
        }
    }

    // ─── Images ─────────────────────────────────────────────────────

    /// Inserts an image at the caret position. Uses the clipboard-paste
    /// technique (KB Q220844): put the bitmap on the clipboard, then
    /// WM_PASTE - RichEdit wraps it into an embedded static-picture object.
    /// Returns the number of characters inserted at the caret (1 for a real
    /// embedded picture, or the placeholder text's length on any fallback
    /// path) so bulk-loading callers that track absolute positions
    /// themselves (`emit_block_at`) don't have to re-derive it.
    ///
    /// Real bug found and fixed here (root cause of a document-loading bug:
    /// a freshly loaded document's image landed in the RichEdit control at
    /// the right spot - confirmed live via `get_document_length_for_uia`
    /// growing by exactly 1 right after `WM_PASTE` - but the OLD code below
    /// recorded the WRONG `char_index` for it in `inserted_images`, off by
    /// one from where the character actually is): this used to read
    /// `get_selection()` AFTER `WM_PASTE` and assume the caret had advanced
    /// past the newly-embedded character (`start - 1`), the same assumption
    /// already documented and fixed for plain-text `SetText` insertion
    /// elsewhere in this file. Live diagnostic logging proved that
    /// assumption doesn't hold for this OLE-paste path when the control
    /// isn't the one the user is actively typing into (e.g. a background
    /// bulk-load flow lands right at this line's WM_PASTE, and the TOM
    /// selection it returns immediately afterward is 1 short of the real
    /// insertion point). Fixed by capturing the caret position BEFORE the
    /// paste instead - a paste always lands at (replaces) the pre-paste
    /// caret/selection, so that position is trustworthy regardless of
    /// whether anything after the paste updates it correctly. This also
    /// means `get_image_at`/the UIA provider's `GetChildren` (which locate
    /// an image by scanning for its `EMBEDDED_OBJECT_CHAR` and matching
    /// `char_index`) can actually find images that went through this bulk-
    /// load path, not just ones inserted interactively while focused.
    pub fn insert_image_at_caret(
        &self,
        image_bytes: &[u8],
        alt_text: Option<&str>,
        width: Option<i32>,
        height: Option<i32>,
    ) -> i32 {
        let (caret_before, _) = self.get_selection();

        // Load the image bytes into a HBITMAP.
        let hbitmap = match create_bitmap_from_bytes(image_bytes, width, height) {
            Some(hb) => hb,
            None => {
                // Fallback: insert a text placeholder.
                let placeholder = match alt_text {
                    Some(alt) => format!("[Image: {alt}]"),
                    None => "[Image]".to_string(),
                };
                self.insert_text_at_caret(&placeholder);
                return placeholder.encode_utf16().count() as i32;
            }
        };

        // Save and restore the clipboard.
        let saved_clip = unsafe { OleGetClipboard().ok() };

        let inserted_len = unsafe {
            // Open clipboard (retry up to 5 times with backoff).
            let mut opened = false;
            for attempt in 0..5 {
                if OpenClipboard(Some(self.hwnd)).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
            }

            let inserted_len = if opened {
                let _ = EmptyClipboard();
                let _ = SetClipboardData(2, Some(windows::Win32::Foundation::HANDLE(hbitmap as *mut _))); // CF_BITMAP = 2
                let _ = CloseClipboard();

                // Paste into RichEdit.
                SendMessageW(self.hwnd, WM_PASTE, None, None);

                // Track the inserted image, keyed by its real position - see
                // this function's own doc comment for why `caret_before`
                // (not a post-paste selection read) is the trustworthy value.
                self.inserted_images.borrow_mut().push(InsertedImage {
                    char_index: caret_before,
                    alt_text: alt_text.map(|s| s.to_string()),
                    bytes: image_bytes.to_vec(),
                });
                1
            } else {
                // Fallback: text placeholder.
                let placeholder = match alt_text {
                    Some(alt) => format!("[Image: {alt}]"),
                    None => "[Image]".to_string(),
                };
                self.insert_text_at_caret(&placeholder);
                placeholder.encode_utf16().count() as i32
            };

            // Restore the clipboard.
            if let Some(saved) = saved_clip {
                let _ = OleSetClipboard(&saved);
            }

            // Don't delete the HBITMAP if the clipboard now owns it.
            // If SetClipboardData succeeded, ownership transferred.
            // If it failed, delete it.
            // (We can't easily check, so we leave it - the clipboard or
            // the RichEdit OLE object now owns it.)
            inserted_len
        };

        self.dirty.store(true, Ordering::Relaxed);
        inserted_len
    }

    /// Gets the image at the caret position (if any).
    pub fn get_image_at_caret(&self) -> Option<ExtractedImage> {
        let (start, _) = self.get_selection();
        self.get_image_at(start)
    }

    /// Gets the image at the given character position (if any).
    pub fn get_image_at(&self, position: i32) -> Option<ExtractedImage> {
        let text = self.get_text_range(position, position + 1);
        if text.starts_with(EMBEDDED_OBJECT_CHAR) {
            // Find the image in our tracking list closest to this position.
            let images = self.inserted_images.borrow();
            let idx = images.iter().position(|img| img.char_index == position)?;
            let img = &images[idx];
            return Some(ExtractedImage {
                index: idx as i32,
                alt_text: img.alt_text.clone(),
                bytes: img.bytes.clone(),
            });
        }
        None
    }

    /// Sets the alt text for the image at the given index.
    pub fn set_image_alt_text_at(&self, index: i32, alt_text: &str) {
        let mut images = self.inserted_images.borrow_mut();
        if let Some(img) = images.get_mut(index as usize) {
            img.alt_text = Some(alt_text.to_string());
        }
    }

    /// Gets the Y pixel position of the given character offset.
    pub fn get_char_y_position(&self, position: i32) -> i32 {
        unsafe {
            let mut point = POINT { x: 0, y: 0 };
            SendMessageW(
                self.hwnd,
                EM_POSFROMCHAR,
                Some(WPARAM(position as usize)),
                Some(LPARAM(&mut point as *mut _ as isize)),
            );
            point.y
        }
    }

    /// Gets the client height in pixels.
    pub fn get_client_height(&self) -> i32 {
        unsafe {
            let mut rect = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd, &mut rect);
            rect.bottom - rect.top
        }
    }

    /// Gets the client width in pixels.
    pub fn get_client_width(&self) -> i32 {
        unsafe {
            let mut rect = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(self.hwnd, &mut rect);
            rect.right - rect.left
        }
    }

    // ─── Notes/Tables/Breaks ────────────────────────────────────────

    /// Inserts a note reference at the caret (superscripted).
    pub fn insert_note_ref_at_caret(&self, _note_id: &str, display_number: &str) {
        // Insert the display number as superscript.
        let (start, _) = self.get_selection();
        self.insert_text_at_caret(display_number);
        // Select the inserted text and make it superscript.
        let end = start + display_number.len() as i32;
        self.select(start, end);
        self.set_selection_superscript(true);
        // Collapse to end.
        self.select(end, end);
    }

    /// Inserts a table at the caret position.
    pub fn insert_table_at_caret(
        &self,
        rows: i32,
        cols: i32,
        _cell_text: Option<&[Vec<String>]>,
    ) {
        // Use ITextRange2::InsertTable if available, otherwise degrade to
        // a text placeholder. For now, insert a simple text representation.
        let placeholder = format!("[Table: {rows} rows x {cols} cols]");
        self.insert_text_at_caret(&placeholder);
        // TODO: Port the full ITextRange2::InsertTable logic from C#.
    }

    /// Inserts a page break at the caret.
    pub fn insert_page_break_at_caret(&self) {
        // Insert a form-feed character (U+000C) as a page-break marker.
        // Real bug fixed here (and at every other page-break write site):
        // this used to also push the caret position into a separately
        // tracked `page_break_offsets: RefCell<Vec<i32>>` list, which every
        // page-boundary reader consumed. That cache went stale the moment
        // any earlier page's content changed length (a page move, copy, or
        // delete) - confirmed live via the Reorder Pages dialog, where
        // moving a page corrupted the document because the swap wrote
        // correct content but the STALE cached boundary no longer matched
        // where the real `\f` characters actually were. Page boundaries are
        // now always derived fresh from `scan_page_break_offsets`, which
        // scans the real document text - there's nothing left to cache or
        // keep in sync.
        self.insert_text_at_caret(&PAGE_BREAK_CHAR.to_string());
        self.dirty.store(true, Ordering::Relaxed);
    }

    // ─── Spell check ────────────────────────────────────────────────

    /// Sets live spell checking on or off.
    pub fn set_live_spell_check(&self, enabled: bool) {
        unsafe {
            let ses_flags = SES_USECTF | SES_CTFALLOWEMBED | SES_CTFALLOWSMARTTAG | SES_CTFALLOWPROOFING;
            SendMessageW(
                self.hwnd,
                EM_SETEDITSTYLE,
                Some(WPARAM(ses_flags as usize)),
                Some(LPARAM(ses_flags as isize)),
            );
            let lang_opts = if enabled { IMF_SPELLCHECKING as isize } else { 0 };
            SendMessageW(
                self.hwnd,
                EM_SETLANGOPTIONS,
                Some(WPARAM(0)),
                Some(LPARAM(lang_opts)),
            );
            if enabled {
                self.force_spell_recheck();
            }
        }
        self.live_spell_check.store(enabled, Ordering::Relaxed);
    }

    /// Pauses (or resumes) this control's TSF (Text Services Framework)
    /// input lock via `SES_CTFNOLOCK`.
    ///
    /// Real crash found and fixed here, via a genuine Windows Event Viewer
    /// "Application Error" record captured by the user (not reproducible
    /// locally, so not guessed): pressing Ctrl+Tab to switch between
    /// multiple open tabs crashed the whole process with exception code
    /// `0xC000041D` (`STATUS_FATAL_USER_CALLBACK_EXCEPTION`) faulting
    /// *inside* `msftedit.dll` itself, not this app's own code - a real bug
    /// in RichEdit's own internal TSF integration, triggered by rapid
    /// cross-control focus transfer between multiple simultaneously-alive
    /// `SES_USECTF`-enabled RichEdit instances (one per tab, per this
    /// app's multi-tab architecture) - a documented category of crash
    /// (Microsoft's own docs describe `SES_CTFNOLOCK` as pausing TSF input
    /// for exactly this kind of scenario). Called from `switch_to_tab`:
    /// pause TSF on the tab being hidden BEFORE hiding it, resume TSF on
    /// the tab being shown AFTER it gets focus - so only the one control
    /// that's actually about to receive keyboard input ever has a live TSF
    /// lock, and the old control's lock is released before its window is
    /// touched further.
    pub fn set_ctf_paused(&self, paused: bool) {
        unsafe {
            SendMessageW(
                self.hwnd,
                EM_SETEDITSTYLE,
                Some(WPARAM(if paused { SES_CTFNOLOCK as usize } else { 0 })),
                Some(LPARAM(SES_CTFNOLOCK as isize)),
            );
        }
    }

    /// Whether live spell checking is enabled.
    pub fn is_live_spell_check_enabled(&self) -> bool {
        self.live_spell_check.load(Ordering::Relaxed)
    }

    /// Forces a spell-check recheck by cut+paste of the whole document.
    fn force_spell_recheck(&self) {
        unsafe {
            // Save current selection.
            let (orig_start, orig_end) = self.get_selection();
            // Select all and cut.
            self.select_all();
            SendMessageW(self.hwnd, WM_CUT, None, None);
            // Paste back.
            SendMessageW(self.hwnd, WM_PASTE, None, None);
            // Restore selection.
            self.select(orig_start, orig_end);
            // Clear undo buffer (the cut+paste is not a user action).
            SendMessageW(self.hwnd, EM_EMPTYUNDOBUFFER, None, None);
        }
    }

    // ─── Autocorrect ────────────────────────────────────────────────

    /// Sets autocorrect rules (placeholder - RichEdit has its own
    /// autocorrect via the text services framework).
    pub fn set_autocorrect_rules(&self, rules: &[(String, String)]) {
        *self.autocorrect_rules.borrow_mut() = rules.to_vec();
    }

    /// Checks the word immediately before the caret against the configured
    /// autocorrect rules and replaces it in place if it matches - called
    /// from `main.rs`'s RichEdit child subclass right AFTER a trigger
    /// character (space/tab/newline) has already been forwarded to the
    /// real control, matching this project's "replace-after" autocorrect
    /// design (a documented, deliberate difference from the old WPF
    /// editor's replace-*before*-forward approach, which has no equivalent
    /// seam on a native RichEdit child we don't own the WndProc of before
    /// this subclass exists). Reads plain text rather than relying on TOM's
    /// own `TOM_WORD` unit boundaries, which this codebase has already
    /// found to be noisier than expected for formatting-boundary detection
    /// elsewhere - manual whitespace-splitting is simpler to reason about
    /// and test. Returns `true` if a correction was applied.
    pub fn apply_autocorrect_at_caret(&self) -> bool {
        let rules = self.autocorrect_rules.borrow();
        if rules.is_empty() {
            return false;
        }
        let (start, end) = self.get_selection();
        // Only fire for a real collapsed caret right after a just-typed
        // trigger character - a non-collapsed selection means the user is
        // doing something else (e.g. IME composition or a drag-select),
        // not "just finished typing a word".
        if start != end || start < 2 {
            return false;
        }
        let trigger_pos = start - 1; // the just-typed trigger char sits here
        let read_start = (trigger_pos - 50).max(0);
        let context = self.get_text_range(read_start, trigger_pos);
        let word = last_word_in(&context);
        if word.is_empty() {
            return false;
        }
        for (trigger, replacement) in rules.iter() {
            if word.eq_ignore_ascii_case(trigger) {
                let word_char_len = word.chars().count() as i32;
                let word_start = trigger_pos - word_char_len;
                self.replace_range(word_start, trigger_pos, replacement);
                let new_caret = word_start + replacement.chars().count() as i32 + 1; // +1 = the trigger char itself
                self.select(new_caret, new_caret);
                return true;
            }
        }
        false
    }

    /// Capitalizes the just-typed word if it's the first word of a new
    /// sentence - the "Capitalize sentences" Preferences checkbox
    /// (`prefs.autocorrect_sentence_case`). Real gap fixed: the checkbox
    /// existed in both the C# original and this port, saved to the DB,
    /// but nothing anywhere ever implemented the behavior it describes -
    /// confirmed by grep finding zero references to sentence-case logic
    /// in either codebase. Same "replace-after" trigger-character design
    /// as `apply_autocorrect_at_caret` right above (called independently
    /// of it from the same WM_CHAR site), and deliberately only touches
    /// the single first letter of the word rather than re-writing the
    /// whole word, so it can't interact badly with an autocorrect rule
    /// that already fired on the same trigger. Returns `true` if a
    /// capitalization was applied.
    pub fn apply_sentence_case_at_caret(&self) -> bool {
        let (start, end) = self.get_selection();
        if start != end || start < 1 {
            return false;
        }
        let trigger_pos = start - 1; // the just-typed trigger char sits here
        let read_start = (trigger_pos - 50).max(0);
        let context = self.get_text_range(read_start, trigger_pos);
        let word = last_word_in(&context);
        if word.is_empty() {
            return false;
        }
        let Some(first) = word.chars().next() else { return false };
        if !first.is_lowercase() {
            return false;
        }
        let word_byte_start = context.len() - word.len();
        let before = context[..word_byte_start].trim_end();
        // Sentence start = nothing before the word (only trustworthy when
        // we actually read from the document's own start - otherwise an
        // empty `before` just means the read window was too short) or the
        // preceding text ends with sentence-terminating punctuation.
        let is_sentence_start = (before.is_empty() && read_start == 0) || before.ends_with(['.', '!', '?']);
        if !is_sentence_start {
            return false;
        }
        let word_char_len = word.chars().count() as i32;
        let word_start = trigger_pos - word_char_len;
        let upper: String = first.to_uppercase().collect();
        self.replace_range(word_start, word_start + 1, &upper);
        true
    }

    // ─── Dirty flag ─────────────────────────────────────────────────

    /// Whether the document has been modified.
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Relaxed)
    }

    /// Clears the dirty flag.
    pub fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::Relaxed);
    }

    /// Sets the dirty flag directly - for edits that don't touch the live
    /// RichEdit body text at all (so the normal `EN_CHANGE`-driven path
    /// never fires) but still change document content that needs saving,
    /// e.g. header/footer text living only in the tab's side-channel
    /// `Document`, matching C#'s explicit `ActiveModel.MarkDirty()` call
    /// in `ShowHeaderFooter`.
    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Relaxed);
    }

    // ─── Focus ──────────────────────────────────────────────────────

    /// Sets focus to the RichEdit control.
    pub fn focus(&self) {
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(self.hwnd));
        }
    }

    /// Whether the RichEdit has native Win32 focus.
    pub fn has_native_focus(&self) -> bool {
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == self.hwnd }
    }

    /// Real fix (2026-08-30, user-reported): NVDA stayed silent on arrow
    /// keys after opening a document - even a blank one - until the user
    /// switched to another app and back, at which point it started
    /// working. Root cause, confirmed against a reference open-source app
    /// (Paperback) hitting the identical symptom on the same RICHEDIT50W
    /// control: Windows raises `EVENT_SYSTEM_FOREGROUND` for the top-level
    /// window on reactivation, but does not raise a client-object focus
    /// event for a child control that already held logical focus before
    /// deactivation - and NVDA's reactivation-announcement path depends on
    /// that per-control event, not just the window-level one. This is a
    /// legacy MSAA WinEvent, a different mechanism from the UIA events
    /// raised elsewhere in this file (`WM_APP_RAISE_UIA_EVENT` and
    /// friends) for a different trigger (control-to-control focus change,
    /// tab switching) - fire-and-forget, does not touch TOM/COM state, so
    /// it's safe to call synchronously from `WM_ACTIVATE`.
    pub fn notify_reactivation_focus(&self) {
        unsafe {
            windows::Win32::UI::Accessibility::NotifyWinEvent(
                windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_FOCUS,
                self.hwnd,
                windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0,
                windows::Win32::UI::WindowsAndMessaging::CHILDID_SELF as i32,
            );
        }
    }

    // ─── DOM load/extract ───────────────────────────────────────────

    /// Suspends redraw and RichEdit's own change/selection notifications
    /// (`EM_SETEVENTMASK` 0) for the duration of a bulk load - real fix for
    /// a real crash (2026-08-16, user-reported): opening a 584-page OCR'd
    /// PDF crashed with a genuine access violation (`0xC0000005`) inside
    /// `msftedit.dll` itself, confirmed via Windows Event Viewer, right as
    /// the import finished and the document was handed to the editor.
    /// `load_pages`'s loop emits thousands of individual `ITextRange`
    /// `SetText`/`SetStyle` TOM calls in a tight loop with notifications
    /// left fully enabled the whole time - each one can synchronously fire
    /// `EN_SELCHANGE`, which this app's own frame `WM_COMMAND` handler (and
    /// the `WM_SETFOCUS` UIA-event-posting subclass) reacts to, creating
    /// exactly the kind of rapid reentrant-into-RichEdit-while-mid-edit
    /// pattern this codebase has already hit real msftedit.dll crashes from
    /// once before this session (the TSF/`SES_CTFNOLOCK` tab-switch crash,
    /// fixed via `set_ctf_paused`) - same root class of bug, different
    /// trigger. `WM_SETREDRAW` off additionally avoids RichEdit
    /// recalculating layout on every one of those thousands of edits.
    ///
    /// Second real crash fixed here (2026-08-23, user-reported: "opening
    /// this file freezes NVDA for a while before opening" - a modest
    /// 571 KB / 2-image EPUB, not an extreme case): confirmed via a real
    /// Windows crash dump (`!analyze -v` under `cdb.exe`) that the app can
    /// die with a genuine access violation - null-pointer read - INSIDE
    /// `msftedit!CGenUndoBuilder::CGenUndoBuilder`, called from `CTxtEdit::
    /// TxSendMessage` while this bulk load is running. That's RichEdit's
    /// own UNDO subsystem, entirely separate from the event-mask/redraw
    /// suspension above - undo recording was never disabled, so every one
    /// of the thousands of `SetText`/`SetStyle` calls this load makes was
    /// still building real undo records the whole time, and RichEdit's own
    /// undo-builder crashed under that load. Standard, documented Win32
    /// fix for exactly this bulk-edit scenario: `EM_SETUNDOLIMIT(0)`
    /// disables undo recording entirely for the duration, restored to
    /// RichEdit's own real default (100) afterward - `clear_undo_buffer`'s
    /// `EM_EMPTYUNDOBUFFER` at the end of `load_pages` only clears
    /// whatever had already accumulated, it never stopped new accumulation
    /// during the load itself. Live-verified via a real Windows crash dump
    /// analysis, not assumed from the symptom description alone.
    /// Returns the saved event mask for `end_bulk_load` to restore.
    fn begin_bulk_load(&self) -> LPARAM {
        unsafe {
            let saved_mask = SendMessageW(self.hwnd, EM_GETEVENTMASK, None, None);
            SendMessageW(self.hwnd, EM_SETEVENTMASK, None, Some(LPARAM(0)));
            SendMessageW(self.hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
            SendMessageW(self.hwnd, windows::Win32::UI::Controls::RichEdit::EM_SETUNDOLIMIT, Some(WPARAM(0)), None);
            LPARAM(saved_mask.0)
        }
    }

    fn end_bulk_load(&self, saved_mask: LPARAM) {
        unsafe {
            SendMessageW(self.hwnd, EM_SETEVENTMASK, None, Some(saved_mask));
            SendMessageW(self.hwnd, WM_SETREDRAW, Some(WPARAM(1)), None);
            // 100 is RichEdit's own real default undo limit (confirmed
            // against the Win32 documentation for `EM_SETUNDOLIMIT`, not
            // guessed) - restoring it, not an arbitrary number.
            SendMessageW(self.hwnd, windows::Win32::UI::Controls::RichEdit::EM_SETUNDOLIMIT, Some(WPARAM(100)), None);
            let _ = InvalidateRect(Some(self.hwnd), None, true);
            let _ = UpdateWindow(self.hwnd);
        }
    }

    /// Loads a single page's blocks into the editor.
    /// Clears existing content first, then emits all blocks.
    pub fn load_page(&self, page: &Page, image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) {
        let saved_mask = self.begin_bulk_load();

        // Clear existing content first (matching C# `textDoc.Range(0, int.MaxValue).Text = ""`)
        self.clear_content();

        // Track position as we emit blocks (equivalent to C# `paraStart`)
        let mut para_start = 0;

        for block in &page.blocks {
            para_start = self.emit_block_at(block, para_start, image_data);
        }

        self.clear_undo_buffer();
        self.dirty.store(false, Ordering::Relaxed);
        self.end_bulk_load(saved_mask);
    }

    /// Loads multiple pages into the editor.
    ///
    /// Real regression tried and reverted here: a periodic
    /// `PeekMessageW(..., PM_NOREMOVE)` pump was added to this loop to
    /// stop NVDA (and other UIA-based screen readers) from appearing
    /// frozen for the whole duration of a large load - the theory being
    /// that `PM_NOREMOVE` never dequeues or dispatches anything itself,
    /// so it should have been reentrancy-safe. Live-verified that theory
    /// was WRONG: `PM_NOREMOVE` only skips messages sitting in the
    /// regular POSTED-message queue - Windows still delivers any PENDING
    /// SENT message (which is exactly the mechanism a UIA client's cross-
    /// thread query uses) to this thread's window procedures REENTRANTLY
    /// the moment ANY message-pump API is called, `PM_NOREMOVE` or not.
    /// With that pump in place, opening the same real repro file crashed
    /// on 4 of 5 consecutive attempts (up from 0 of 5 without it, and 1
    /// of 4 before the separate `EM_SETUNDOLIMIT` fix above) - a real,
    /// live-measured regression, not a theoretical risk. A crash-dump
    /// analysis of one such failure showed the reentrant call landing
    /// back inside `msftedit!CTxtRange::SetText`/`ReplaceRange` - i.e.
    /// something serviced during the reentrant pump ended up touching
    /// the SAME RichEdit control this loop was still mid-edit on.
    /// Reverted; the freeze itself (confirmed via a real concurrent UI-
    /// Automation query during a load: one query blocked for over 4
    /// real seconds) remains a known, currently-unfixed limitation - see
    /// `docs/things-to-do.md`'s own write-up for what a real fix would
    /// need (RichEdit's TOM COM objects are apartment-bound to this
    /// thread, so genuinely moving this loop off the UI thread isn't a
    /// simple change).
    pub fn load_pages(&self, pages: &[Page], image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) {
        let saved_mask = self.begin_bulk_load();

        // Clear existing content first
        self.clear_content();

        let mut para_start = 0;
        for (page_idx, page) in pages.iter().enumerate() {
            for block in &page.blocks {
                para_start = self.emit_block_at(block, para_start, image_data);
            }
            // Insert page break between pages (except after the last page)
            if page_idx < pages.len() - 1 {
                para_start = self.insert_page_break_at_pos(para_start);
            }
        }

        self.clear_undo_buffer();
        self.dirty.store(false, Ordering::Relaxed);
        self.end_bulk_load(saved_mask);
    }

    /// Clears all content from the RichEdit document.
    fn clear_content(&self) {
        unsafe {
            if let Some(doc) = &self.doc {
                // Range(0, int.MaxValue).Text = "" - clear everything
                if let Ok(range) = doc.Range(0, i32::MAX) {
                    let _ = range.SetText(&BSTR::from(""));
                }
            }
        }
        self.inserted_images.borrow_mut().clear();
    }

    /// Emits a single block at the given character position.
    /// Returns the position after the emitted content.
    ///
    /// Real bug found and fixed here (user-reported: opening a document with
    /// inline images left NVDA reporting nothing for them - root-caused to
    /// there genuinely being no image there to report, not a screen-reader
    /// gap): this function had no `BlockType::Image` case at all. An image
    /// block carries its content in `image_path`/`image_alt`, not `runs`, so
    /// every image block fell straight into the `runs.is_empty()` early
    /// return below and was silently dropped - no picture, no placeholder,
    /// not even a blank paragraph. `load_page`/`load_pages` were already
    /// being handed the document's real `image_data` map (a prior fix made
    /// sure of that - see the call site's own history) but never passed it
    /// into this function, so it had no way to reach the actual bytes even
    /// if it had wanted to. Fixed by threading `image_data` through and
    /// inserting the real image the same way `Insert > Image`/Scan/Camera
    /// Capture already do (`insert_image_at_caret`, which also registers it
    /// in `inserted_images` - the same tracking `get_image_at` and the UIA
    /// provider's `GetChildren` need to expose it to a screen reader), with
    /// the caret first moved to this block's own position since bulk loading
    /// isn't otherwise caret-driven. A missing/orphaned `image_path` (data
    /// that failed to round-trip some other way) falls back to a text
    /// placeholder rather than silently vanishing, matching
    /// `insert_image_at_caret`'s own fallback for undecodable bytes.
    fn emit_block_at(&self, block: &Block, mut para_start: i32, image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) -> i32 {
        // Handle page breaks - they don't consume characters
        if block.block_kind == BlockType::Break {
            return self.insert_page_break_at_pos(para_start);
        }

        if block.block_kind == BlockType::Image {
            self.select(para_start, para_start);
            let bytes = block.image_path.as_deref().and_then(|p| image_data.and_then(|m| m.get(p)));
            let inserted_len = match bytes {
                Some(bytes) => self.insert_image_at_caret(bytes, block.image_alt.as_deref(), block.image_width, block.image_height),
                None => {
                    let placeholder = match block.image_alt.as_deref() {
                        Some(alt) => format!("[Image: {alt}]"),
                        None => "[Image]".to_string(),
                    };
                    self.insert_text_at_caret(&placeholder);
                    placeholder.encode_utf16().count() as i32
                }
            };
            para_start += inserted_len;
            self.replace_range(para_start, para_start, "\r");
            return para_start + 1;
        }

        // For simple block types, build text and formatting in batch
        let runs = &block.runs;
        if runs.is_empty() {
            // Empty block - still emits an empty paragraph
            return para_start;
        }

        // Build the full text for this block (all runs concatenated).
        //
        // Real bug found and fixed here (diagnosed - not guessed - via a
        // targeted investigation into "opening an EPUB leaves NVDA reading
        // nothing"): `run_positions`/the paragraph-advance math below used
        // to be tracked in UTF-8 BYTE length (`full_text.len()`), but
        // RichEdit's TOM `ITextRange`/`ITextDocument::Range` positions are
        // UTF-16 CODE-UNIT offsets. Any run containing non-ASCII multi-byte
        // UTF-8 (curly quotes, em/en dashes, ellipses - exactly what
        // `html::import_html`'s entity decoding produces constantly, and
        // EPUB prose is full of) inflated the byte count past the true
        // UTF-16 length, so every subsequent `para_start` silently drifted
        // out of sync with the live document's real character positions.
        // Small hand-typed ASCII test documents (used in every previous
        // NVDA-verification round for this app) never triggered this - the
        // byte and UTF-16 lengths of pure ASCII text are identical - which
        // is why this shipped undetected through multiple confirmed-working
        // NVDA sessions. The drift doesn't corrupt the VISIBLE text (RichEdit
        // clamps out-of-range `Range` calls to the document's real current
        // length, so content still renders in order) but desyncs every
        // paragraph-mark/`para.SetStyle` call from the actual paragraph
        // boundaries it's meant to land on - exactly the state the whole
        // UIA provider (`get_paragraph_style_ranges`,
        // `get_enclosing_paragraph_info_for_uia`) depends on being correct,
        // so a screen reader reading a real EPUB effectively gets random,
        // wrong "paragraph" boundaries for headings/styles and reads nothing
        // useful. Fixed by tracking UTF-16 code-unit length throughout
        // instead of `.len()` (byte length) - `str::encode_utf16().count()`.
        let mut full_text = String::new();
        let mut run_positions: Vec<(usize, usize, &Run)> = Vec::new(); // (start, end, run) in UTF-16 code units
        let mut utf16_len: usize = 0;
        // Real bug fixed here (user-reported: "our document problem is
        // wide spread" - live-reproduced with both a real PDF and a real
        // CHM import): every importer funnels its text through this one
        // function on the way into the live document, so sanitizing HERE
        // (via `scanmaster_core::dom::strip_control_chars` - see its own
        // doc comment for the real msftedit.dll crash this guards
        // against) protects all of them at once, not just whichever
        // importer was fixed most recently. Sanitized BEFORE measuring
        // `utf16_len`/`run_positions`, not after - those positions drive
        // every subsequent formatting/paragraph-style call for this run,
        // so they must be computed against the text that's actually
        // inserted, not the original.
        for run in runs {
            if run.text.is_empty() {
                continue;
            }
            let sanitized = scanmaster_core::dom::strip_control_chars(&run.text);
            if sanitized.is_empty() {
                continue;
            }
            let start = utf16_len;
            full_text.push_str(&sanitized);
            utf16_len += sanitized.encode_utf16().count();
            let end = utf16_len;
            run_positions.push((start, end, run));
        }

        if full_text.is_empty() {
            return para_start;
        }

        // Insert the text at para_start using replace_range
        self.replace_range(para_start, para_start, &full_text);

        // Now apply formatting to each run's position
        unsafe {
            if let Some(doc) = &self.doc {
                for (start, end, run) in &run_positions {
                    let start_pos = para_start + *start as i32;
                    let end_pos = para_start + *end as i32;

                    if let Ok(range) = doc.Range(start_pos, end_pos) {
                        if let Ok(font) = range.GetFont() {
                            // Every attribute is set, on or off: inserted
                            // text takes the formatting where it goes in, so
                            // setting only the "on" ones let the previous
                            // text's bold, italic, font or colour run on
                            // (seen when a header box was reloaded).
                            let tom = |on: bool| if on { TOM_TRUE } else { TOM_FALSE };
                            let _ = font.SetBold(tom(run.bold));
                            let _ = font.SetItalic(tom(run.italic));
                            let _ = font.SetUnderline(tom(run.underline));
                            let _ = font.SetStrikeThrough(tom(run.strikethrough));
                            // Superscript/Subscript are mutually exclusive
                            let has_superscript = run.superscript || run.note_ref.is_some();
                            let _ = font.SetSuperscript(tom(has_superscript));
                            if !has_superscript {
                                let _ = font.SetSubscript(tom(run.subscript));
                            }
                            let face = run.font_face.as_deref().unwrap_or(&self.default_font_face);
                            if !face.is_empty() {
                                let _ = font.SetName(&BSTR::from(face));
                            }
                            // Font size in half-points -> points
                            let _ = font.SetSize(run.font_size.map_or(self.default_font_size, |size| size as f32 / 2.0));
                            match run.colour.as_deref().and_then(parse_colour) {
                                Some(rgb) => {
                                    let _ = font.SetForeColor(rgb_to_colorref(rgb));
                                }
                                None => {
                                    let _ = font.SetForeColor(TOM_AUTO_COLOR);
                                }
                            }
                            if let Some(ref highlight) = run.highlight {
                                if let Some(rgb) = parse_colour(highlight) {
                                    let _ = font.SetBackColor(rgb_to_colorref(rgb));
                                }
                            }
                            if let Some(ref lang) = run.lang {
                                if let Some(lcid) = lang_to_lcid(lang) {
                                    let _ = font.SetLanguageID(lcid as i32);
                                }
                            }
                        }
                    }
                }

                // Apply paragraph formatting to the whole block range
                let block_start = para_start;
                let block_end = para_start + utf16_len as i32;
                if let Ok(range) = doc.Range(block_start, block_end) {
                    if let Ok(para) = range.GetPara() {
                        // Set paragraph style
                        match block.block_kind {
                            BlockType::Heading => {
                                let level = block.level.clamp(1, 9);
                                let _ = para.SetStyle(tom_para_style_heading(level));
                            }
                            BlockType::Quote => {
                                let _ = para.SetStyle(TOM_PARA_STYLE_NORMAL);
                                let _ = para.SetIndents(360.0, 360.0, 0.0);
                            }
                            BlockType::List => {
                                let _ = para.SetListType(TOM_LIST_BULLET);
                                let _ = para.SetListLevelIndex(block.level.clamp(0, 8));
                            }
                            _ => {
                                let _ = para.SetStyle(TOM_PARA_STYLE_NORMAL);
                            }
                        }

                        // Alignment
                        if !block.alignment.is_empty() {
                            let align = match block.alignment.as_str() {
                                "center" => TOM_ALIGN_CENTER,
                                "right" => TOM_ALIGN_RIGHT,
                                "justify" => TOM_ALIGN_JUSTIFY,
                                _ => TOM_ALIGN_LEFT,
                            };
                            let _ = para.SetAlignment(align);
                        }

                        // Spacing
                        if block.space_before != 0 {
                            let _ = para.SetSpaceBefore(block.space_before as f32);
                        }
                        if block.space_after != 0 {
                            let _ = para.SetSpaceAfter(block.space_after as f32);
                        }
                        // Indentation
                        if block.indent_left != 0 {
                            let _ = para.SetIndents(0.0, block.indent_left as f32, 0.0);
                        }
                    }
                }
            }
        }

        // Advance past the text
        para_start += utf16_len as i32;

        // Add paragraph separator (carriage return)
        self.replace_range(para_start, para_start, "\r");
        para_start += 1;

        para_start
    }

    /// Inserts a page break at the given position.
    /// Returns the position after the break.
    fn insert_page_break_at_pos(&self, pos: i32) -> i32 {
        // Insert form-feed character at position - no separate offset
        // bookkeeping needed, see `insert_page_break_at_caret`'s doc comment.
        self.replace_range(pos, pos, "\u{000C}");
        pos + 1
    }

    /// Extracts the document as a list of pages.
    ///
    /// **Real bug found and fixed here**: every paragraph used to come
    /// back as `BlockType::Paragraph` unconditionally -
    /// `get_paragraph_style_at_text` (removed below) was a literal stub
    /// always returning `(0, "Normal")`, meaning every caller of this
    /// function - `File > Save`/`Save As`, `dialogs::split_convert`'s
    /// Heading Level/Volume split modes, `refresh_outline`'s heading tree,
    /// `dialogs::heading_lint` - silently saw a document with NO headings
    /// at all, regardless of what the user actually applied via
    /// Format > Style. A real, live scan through the Rust `oarocr`... no -
    /// through the app itself (open a document with real `Heading 1`/`2`
    /// paragraphs via `dialogs::split_convert`'s Preview) confirmed every
    /// single paragraph coming back with `level=0`. `get_heading_level_for_uia`
    /// (used by the UIA provider NVDA actually talks to) already does the
    /// real thing - a genuine `range.GetPara().GetStyle()` TOM query - so
    /// this bug never affected screen-reader heading announcement, only
    /// the separate DOM-extraction path used for saving/exporting/
    /// splitting. Fixed by computing `get_paragraph_style_ranges()` (the
    /// same real per-paragraph TOM walk `refresh_outline`/the UIA provider
    /// already trust) once for the whole document and consulting it by
    /// paragraph *position* while building blocks - the same positional-
    /// zip approach `refresh_outline`'s own doc comment already documents
    /// as this codebase's accepted tradeoff (correct for a flat document,
    /// an approximation for tables, which aren't reachable at all from
    /// this native RichEdit editor yet).
    pub fn extract_pages(&self) -> (Document, std::collections::HashMap<String, Vec<u8>>) {
        let full_text = self.get_text_range(0, -1);
        let style_ranges = self.get_paragraph_style_ranges();
        let mut pages = Vec::new();
        let mut image_data = std::collections::HashMap::new();
        let mut para_index = 0usize;

        // Split on page breaks (form-feed chars). Byte offsets into
        // `full_text` (a Rust `String`), NOT the UTF-16 code-unit offsets
        // `scan_page_break_offsets`/`get_page_boundary_offsets` use for
        // TOM's `Range` calls - conflating the two here would misslice on
        // any non-BMP character elsewhere in the document, so this scans
        // `full_text` itself directly rather than reusing that helper.
        let page_breaks: Vec<usize> = full_text
            .char_indices()
            .filter(|&(_, ch)| ch == PAGE_BREAK_CHAR)
            .map(|(byte_pos, _)| byte_pos)
            .collect();

        let mut last_pos = 0usize;
        for &pb_pos in &page_breaks {
            let page_text = &full_text[last_pos..pb_pos];
            let page = self.text_to_page(page_text, &style_ranges, &mut para_index, &mut image_data);
            pages.push(page);
            last_pos = pb_pos + 1; // Skip the form-feed char
        }
        // Last page.
        let page_text = &full_text[last_pos..];
        let page = self.text_to_page(page_text, &style_ranges, &mut para_index, &mut image_data);
        pages.push(page);

        let doc = Document {
            metadata: scanmaster_core::DocumentMetadata::default(),
            pages,
            ..Default::default()
        };

        (doc, image_data)
    }

    /// Converts a text segment to a Page with blocks. `style_ranges` is
    /// the whole document's real per-paragraph TOM styles (see
    /// `extract_pages`'s own doc comment); `para_index` is a running
    /// cursor shared across every page in the document, advanced once per
    /// `\r`-delimited paragraph - including empty ones, so it stays
    /// aligned with TOM's own paragraph count even across blank lines.
    ///
    /// Real bug found and fixed here (the save-side counterpart of the
    /// load-side image bug already fixed in `emit_block_at` - see that
    /// function's own doc comment): a paragraph containing an embedded
    /// object (U+FFFC) used to be re-emitted as a plain `BlockType::Paragraph`
    /// with the U+FFFC character(s) simply stripped out - the image itself
    /// (already correctly tracked in `inserted_images`, bytes and alt text
    /// included) was silently discarded on every `File > Save`/export, even
    /// one this same session's `emit_block_at` fix had just correctly
    /// loaded. Fixed by locating each embedded character's real document
    /// position (`style_ranges[*para_index]`'s own start, the same
    /// TOM-absolute value `get_paragraph_style_ranges` already computes for
    /// this exact paragraph - not re-derived some other way), looking it up
    /// via `get_image_at`, and emitting a real `BlockType::Image` block with
    /// its bytes added to `image_data` under a generated `images/…` key
    /// (the same relative-path convention `smdx::write_smdx`/`read_smdx`
    /// and every importer in `scanmaster-core` already use) - splitting
    /// surrounding text into separate paragraph blocks before/after it
    /// rather than assuming a paragraph is purely text or purely one image.
    fn text_to_page(
        &self,
        text: &str,
        style_ranges: &[(i32, i32, String)],
        para_index: &mut usize,
        image_data: &mut std::collections::HashMap<String, Vec<u8>>,
    ) -> Page {
        let mut blocks = Vec::new();
        for para_text in text.split('\r') {
            if para_text.is_empty() {
                continue;
            }
            let (para_start, _para_end, style_name) = style_ranges
                .get(*para_index)
                .cloned()
                .unwrap_or((0, 0, String::new()));
            let heading_level = heading_level_for_style_name(&style_name);
            *para_index += 1;

            // Check for embedded objects (U+FFFC).
            if para_text.contains(EMBEDDED_OBJECT_CHAR) {
                let mut run_text = String::new();
                let mut utf16_offset: i32 = 0;
                for ch in para_text.chars() {
                    if ch == EMBEDDED_OBJECT_CHAR {
                        let trimmed = run_text.trim();
                        if !trimmed.is_empty() {
                            blocks.push(Block {
                                block_kind: BlockType::Paragraph,
                                runs: vec![Run { text: trimmed.to_string(), ..Default::default() }],
                                ..Default::default()
                            });
                        }
                        run_text.clear();

                        if let Some(img) = self.get_image_at(para_start + utf16_offset) {
                            let ext = if scanmaster_core::ai::sniff_image_mime(&img.bytes) == "image/jpeg" { "jpg" } else { "png" };
                            let key = format!("images/image{}.{ext}", image_data.len() + 1);
                            image_data.insert(key.clone(), img.bytes);
                            blocks.push(Block {
                                block_kind: BlockType::Image,
                                image_path: Some(key),
                                image_alt: img.alt_text,
                                ..Default::default()
                            });
                        }
                    } else {
                        run_text.push(ch);
                    }
                    utf16_offset += ch.len_utf16() as i32;
                }
                let trimmed = run_text.trim();
                if !trimmed.is_empty() {
                    blocks.push(Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: trimmed.to_string(), ..Default::default() }],
                        ..Default::default()
                    });
                }
            } else {
                let block_kind = if heading_level > 0 {
                    BlockType::Heading
                } else {
                    BlockType::Paragraph
                };

                blocks.push(Block {
                    block_kind,
                    level: heading_level,
                    runs: vec![Run {
                        text: para_text.to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                });
            }
        }
        Page { blocks, ..Default::default() }
    }

    /// Gets the paragraph style ranges for the outline panel.
    pub fn get_paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> {
        let mut result = Vec::new();
        unsafe {
            if let Some(doc) = &self.doc {
                // Iterate through paragraphs by moving a range.
                if let Ok(range) = doc.Range(0, 0) {
                    // Real infinite-loop bug found and fixed here (confirmed
                    // via real diagnostic instrumentation under real NVDA,
                    // not guessed - see `things-to-do.md` for the full
                    // writeup): for certain short documents with no
                    // paragraph mark yet (e.g. "th" typed into a blank
                    // document with no Enter ever pressed - exactly what
                    // triggered the real app-hang report this was chasing),
                    // TOM's `ITextRange::MoveStart(tomParagraph, 1)` can
                    // report a nonzero "characters moved" WITHOUT the
                    // range's actual start position ever advancing -
                    // `Expand(tomParagraph)` keeps re-collapsing back to the
                    // same `[1, 2)` span every iteration. Trusting
                    // `MoveStart`'s return value alone as the loop's only
                    // termination signal (the previous logic) span this
                    // forever, hanging the whole UI thread since this is
                    // called synchronously from the UIA provider's
                    // `Navigate`/`Move` methods, which NVDA calls whenever
                    // it inspects the document element tree - completely
                    // independent of any accessibility EVENT this app
                    // raises (none are raised at all - NVDA does this on
                    // its own). Fixed with a real forward-progress check:
                    // track the previous iteration's start position and
                    // stop as soon as it fails to advance, regardless of
                    // what `MoveStart` claims. The iteration cap below is
                    // pure defense-in-depth on top of that real fix, not a
                    // substitute for it - normal documents will never come
                    // close to it.
                    let mut iterations: u32 = 0;
                    let mut prev_start: Option<i32> = None;
                    loop {
                        iterations += 1;
                        if iterations > 100_000 {
                            break;
                        }
                        let _ = range.Expand(TOM_PARAGRAPH);
                        let start = range.GetStart().unwrap_or(0);
                        let end = range.GetEnd().unwrap_or(0);
                        if start == end {
                            break;
                        }
                        if prev_start == Some(start) {
                            break;
                        }
                        prev_start = Some(start);
                        let style_name = if let Ok(para) = range.GetPara() {
                            let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                            tom_style_to_name(style)
                        } else {
                            "Normal".to_string()
                        };
                        result.push((start, end, style_name));
                        // Move to the next paragraph.
                        let moved = range.MoveStart(TOM_PARAGRAPH, 1).unwrap_or(0);
                        if moved == 0 {
                            break;
                        }
                    }
                }
            }
        }
        result
    }

    /// Same as `get_paragraph_style_ranges`, but for any paragraph whose
    /// real TOM style is "Normal" (RichEdit has no way to natively store
    /// anything else - see `preferences_db::get_custom_styles`'s own doc
    /// comment for the full story), additionally checks whether the
    /// paragraph's actual direct formatting matches one of
    /// `custom_styles` closely enough to identify it. Used only by
    /// speech-related consumers (Document Elements combo, per-element
    /// speech overrides) where a best-effort match is useful; NOT used by
    /// `extract_pages` (the save path), which stays on the plain,
    /// non-guessing `get_paragraph_style_ranges` deliberately - a
    /// false-positive match there would silently mislabel an ordinary
    /// paragraph in the saved file.
    pub fn get_paragraph_style_ranges_with_custom_styles(
        &self,
        custom_styles: &[scanmaster_core::dom::Style],
    ) -> Vec<(i32, i32, String)> {
        let mut ranges = self.get_paragraph_style_ranges();
        if custom_styles.is_empty() {
            return ranges;
        }
        unsafe {
            if let Some(doc) = &self.doc {
                for (start, end, name) in ranges.iter_mut() {
                    if name != "Normal" {
                        continue;
                    }
                    let Ok(range) = doc.Range(*start, *end) else { continue };
                    let fp = read_range_fingerprint(&range);
                    if let Some(matched) = match_custom_style(&fp, custom_styles) {
                        *name = matched;
                    }
                }
            }
        }
        ranges
    }

    /// Scans the live document text for page-break markers (`\f`,
    /// `PAGE_BREAK_CHAR`) and returns their absolute positions, in the same
    /// UTF-16-code-unit coordinate space TOM's `Range`/`GetSelection` use
    /// (`encode_utf16`, not `chars()` - a naive scalar-value scan would
    /// desync from TOM's real offsets on any astral-plane character
    /// elsewhere in the document, e.g. an emoji).
    ///
    /// Computed fresh on every call rather than cached: an earlier cached-
    /// offsets design (`page_break_offsets: RefCell<Vec<i32>>`, pushed to on
    /// insert) went stale the instant any earlier page's content length
    /// changed - confirmed live via a real page-move corrupting page
    /// boundaries. Scanning is the only way to stay correct through moves,
    /// copies, and deletes without hand-updating every offset on every
    /// mutation.
    fn scan_page_break_offsets(&self) -> Vec<i32> {
        let text = self.get_text_range(0, -1);
        text.encode_utf16()
            .enumerate()
            .filter(|&(_, unit)| unit == PAGE_BREAK_CHAR as u16)
            .map(|(i, _)| i as i32)
            .collect()
    }

    /// Gets the page boundary offsets.
    pub fn get_page_boundary_offsets(&self) -> Vec<i32> {
        let mut offsets = vec![0];
        offsets.extend(self.scan_page_break_offsets());
        offsets.push(self.get_document_length());
        offsets
    }

    // ─── UIA provider support (internal) ────────────────────────────

    /// Gets the style name for a UIA range query.
    pub fn get_style_name_for_uia_range(&self, start: i32, end: i32) -> Option<String> {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, end) {
                    if let Ok(para) = range.GetPara() {
                        let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                        return Some(tom_style_to_name(style));
                    }
                }
            }
            None
        }
    }

    /// Gets the heading level for a UIA range query (None = mixed).
    pub fn get_heading_level_for_uia(&self, start: i32, end: i32) -> Option<i32> {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, end) {
                    if let Ok(para) = range.GetPara() {
                        let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                        if style <= -2 && style >= -10 {
                            return Some(-style - 1); // -(level+1) -> level
                        }
                        return Some(0); // Normal
                    }
                }
            }
            None
        }
    }

    /// If `position` is exactly a tracked page-break character's own
    /// offset, returns its `(start, end)` = `(offset, offset+1)` range.
    ///
    /// Ground truth used instead of trusting TOM `Expand(TOM_PARAGRAPH)` or
    /// `EM_LINEINDEX`/`EM_LINELENGTH` to correctly isolate the lone U+000C
    /// (form feed) character `insert_page_break_at_pos` inserts - a first
    /// fix attempt made `GetText` special-case an all-U+000C range into the
    /// string "Page break", but real NVDA/JAWS retesting showed it's STILL
    /// announced as blank, meaning the line/paragraph range being queried
    /// at that position isn't actually capturing the FF character at all
    /// (almost certainly empty, or landing on an adjacent line/paragraph
    /// instead) - some RichEdit-internal quirk in how it lays out a lone
    /// form-feed character for line/paragraph purposes, not confirmed
    /// further (an attempt to get real EM_LINEINDEX/EM_LINELENGTH ground
    /// truth via a unit test creating a real off-screen RichEdit window
    /// didn't produce reliable output and was not pursued further - see
    /// `things-to-do.md` for the honest state of this one). Bypassing
    /// RichEdit's own line/paragraph layout entirely and using the exact
    /// offset this file itself inserted the character at removes the
    /// guesswork.
    fn page_break_range_at(&self, position: i32) -> Option<(i32, i32)> {
        self.scan_page_break_offsets()
            .into_iter()
            .find(|&offset| offset == position)
            .map(|offset| (offset, offset + 1))
    }

    /// Same idea as `page_break_range_at`, but for overriding a range that's
    /// already been computed by index-based stepping (`Move`'s line/
    /// paragraph loops in `uia_provider.rs`, which work over a `Vec`/line
    /// index rather than a query position) - if a tracked page-break offset
    /// falls anywhere within `[start, end)` (or the range is empty and sits
    /// exactly at one), snap to the break's own single-character range
    /// instead of whatever RichEdit's own line/paragraph layout produced.
    pub fn snap_range_to_page_break(&self, start: i32, end: i32) -> (i32, i32) {
        for offset in self.scan_page_break_offsets() {
            if (start <= offset && offset < end) || (start == end && start == offset) {
                return (offset, offset + 1);
            }
        }
        (start, end)
    }

    /// Gets the enclosing paragraph info for a UIA query.
    pub fn get_enclosing_paragraph_info_for_uia(&self, position: i32) -> ParagraphInfo {
        if let Some((start, end)) = self.page_break_range_at(position) {
            return ParagraphInfo { start, end, heading_level: 0, style_name: "Normal".to_string() };
        }
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(position, position) {
                    let _ = range.Expand(TOM_PARAGRAPH);
                    let start = range.GetStart().unwrap_or(0);
                    let end = range.GetEnd().unwrap_or(0);
                    let (heading_level, style_name) = if let Ok(para) = range.GetPara() {
                        let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                        let level = if style <= -2 && style >= -10 {
                            -style - 1
                        } else {
                            0
                        };
                        (level, tom_style_to_name(style))
                    } else {
                        (0, "Normal".to_string())
                    };
                    return ParagraphInfo {
                        start,
                        end,
                        heading_level,
                        style_name,
                    };
                }
            }
        }
        ParagraphInfo {
            start: 0,
            end: 0,
            heading_level: 0,
            style_name: "Normal".to_string(),
        }
    }

    /// Gets the enclosing VISUAL (soft-wrapped) line's `(start, end)` for a
    /// UIA `TextUnit_Line` query, distinct from a paragraph.
    ///
    /// Real bug found and fixed here: `uia_provider.rs`'s `ExpandToEnclosingUnit`/
    /// `Move` used to treat `TextUnit_Line` identically to `TextUnit_Paragraph`
    /// (both resolved through `get_enclosing_paragraph_info_for_uia`/
    /// `get_paragraph_style_ranges`, which are TOM-paragraph-boundary based).
    /// A multi-line paragraph has exactly ONE TOM paragraph but several
    /// on-screen wrapped lines - so every arrow-key line-move NVDA made
    /// inside a long paragraph collapsed back to the SAME paragraph range,
    /// and NVDA re-read the whole paragraph from its start on every press
    /// instead of advancing to the next visual line. Found via real NVDA
    /// testing (reported as "repeats the entire paragraph for every arrow
    /// press"), once the NVDA add-on made NVDA actually route through this
    /// provider instead of its own built-in RichEdit reader.
    ///
    /// Uses RichEdit's own line-index messages (`EM_LINEFROMCHAR`/
    /// `EM_LINEINDEX`/`EM_LINELENGTH`), which - like every other position in
    /// this file - are UTF-16 code-unit indexed, so no conversion is needed
    /// against the rest of this UIA-facing API.
    pub fn get_enclosing_line_info_for_uia(&self, position: i32) -> (i32, i32) {
        if let Some(range) = self.page_break_range_at(position) {
            return range;
        }
        self.get_line_range(self.get_line_index_from_char(position))
    }

    /// The zero-based visual line index containing `position` (`EM_LINEFROMCHAR`).
    pub fn get_line_index_from_char(&self, position: i32) -> i32 {
        unsafe {
            SendMessageW(self.hwnd, EM_LINEFROMCHAR, Some(WPARAM(position.max(0) as usize)), None).0 as i32
        }
    }

    /// Total number of visual (soft-wrapped) lines currently in the control.
    pub fn get_line_count(&self) -> i32 {
        unsafe { SendMessageW(self.hwnd, EM_GETLINECOUNT, None, None).0 as i32 }
    }

    /// The `(start, end)` character range of visual line `line_index`.
    pub fn get_line_range(&self, line_index: i32) -> (i32, i32) {
        if line_index < 0 {
            return (0, 0);
        }
        unsafe {
            let start = SendMessageW(self.hwnd, EM_LINEINDEX, Some(WPARAM(line_index as usize)), None).0 as i32;
            if start < 0 {
                return (0, 0);
            }
            let len = SendMessageW(self.hwnd, EM_LINELENGTH, Some(WPARAM(start as usize)), None).0 as i32;
            (start, start + len.max(0))
        }
    }

    /// Whether a range is superscript (for UIA annotation type query).
    pub fn is_range_superscript_for_uia(&self, start: i32, end: i32) -> bool {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, end) {
                    if let Ok(font) = range.GetFont() {
                        return font.GetSuperscript().unwrap_or(TOM_FALSE) == TOM_TRUE;
                    }
                }
            }
            false
        }
    }

    /// Gets the LCID for a UIA range query (None = mixed).
    pub fn get_lcid_for_uia(&self, start: i32, end: i32) -> Option<i32> {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(start, end) {
                    if let Ok(font) = range.GetFont() {
                        let lcid = font.GetLanguageID().unwrap_or(TOM_UNDEFINED);
                        if lcid == TOM_UNDEFINED {
                            return None;
                        }
                        return Some(lcid);
                    }
                }
            }
            None
        }
    }

    /// Gets the document length for UIA queries.
    pub fn get_document_length_for_uia(&self) -> i32 {
        self.get_document_length()
    }

    /// Gets the style name at a specific position for UIA.
    pub fn get_style_name_for_uia(&self, position: i32) -> String {
        unsafe {
            if let Some(doc) = &self.doc {
                if let Ok(range) = doc.Range(position, position) {
                    if let Ok(para) = range.GetPara() {
                        let style = para.GetStyle().unwrap_or(TOM_PARA_STYLE_NORMAL);
                        return tom_style_to_name(style);
                    }
                }
            }
            "Normal".to_string()
        }
    }

    /// Debug: gets the current selection.
    pub fn debug_get_selection(&self) -> (i32, i32) {
        self.get_selection()
    }

    /// Debug: gets the heading level for a range.
    pub fn debug_get_heading_level_for_range(&self, start: i32, end: i32) -> Option<i32> {
        self.get_heading_level_for_uia(start, end)
    }

    /// Debug: gets the style name for a range.
    pub fn debug_get_style_name_for_range(&self, start: i32, end: i32) -> Option<String> {
        self.get_style_name_for_uia_range(start, end)
    }
}

impl Drop for RichEditBridge {
    fn drop(&mut self) {
        // The COM interface is released automatically when `doc` is dropped.
        // The window is destroyed when the parent is destroyed, but we
        // can explicitly destroy it too.
        unsafe {
            if !self.hwnd.is_invalid() {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd);
            }
        }
    }
}

// ─── Helper functions ─────────────────────────────────────────────

/// Converts a Rust string to a wide (UTF-16) string for Win32 APIs.
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Gets the ITextDocument COM interface from a RichEdit window via
/// EM_GETOLEINTERFACE.
unsafe fn get_text_document(hwnd: HWND) -> windows::core::Result<ITextDocument> {
    
    

    // EM_GETOLEINTERFACE returns an IRichEditOle pointer in lParam.
    // We then QueryInterface for IID_ITextDocument.
    let mut ole_ptr: isize = 0;
    let result = SendMessageW(
        hwnd,
        EM_GETOLEINTERFACE,
        Some(WPARAM(0)),
        Some(LPARAM(&mut ole_ptr as *mut _ as isize)),
    );
    if result.0 == 0 || ole_ptr == 0 {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ));
    }

    // The ole_ptr is an IUnknown* - query for ITextDocument.
    let unknown: windows::core::IUnknown = windows::core::IUnknown::from_raw(ole_ptr as *mut _);
    let doc: ITextDocument = unknown.cast()?;
    Ok(doc)
}

/// Captures default font properties from a fresh range at position 0.
unsafe fn capture_defaults(doc: &ITextDocument) -> (String, f32, i32, i32, i32) {
    if let Ok(range) = doc.Range(0, 0) {
        if let Ok(font) = range.GetFont() {
            let face = font.GetName().map(|b| b.to_string()).unwrap_or_default();
            let size = font.GetSize().unwrap_or(11.0);
            let fore = font.GetForeColor().unwrap_or(0);
            let back = font.GetBackColor().unwrap_or(TOM_AUTO_COLOR);
            let lcid = font.GetLanguageID().unwrap_or(0x0409); // en-US
            return (face, size, fore, back, lcid);
        }
    }
    ("Calibri".to_string(), 11.0, 0, TOM_AUTO_COLOR, 0x0409)
}

/// Converts a TOM tri-state value (tomTrue=-1, tomFalse=0, tomUndefined=-9999999)
/// to an Option<bool>.
fn tom_tri_to_bool(value: i32) -> Option<bool> {
    match value {
        TOM_TRUE => Some(true),
        TOM_FALSE => Some(false),
        _ => None,
    }
}

/// Converts a "#RRGGBB" colour string to an RGB i32 value.
fn parse_colour(s: &str) -> Option<i32> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 {
        return None;
    }
    i32::from_str_radix(s, 16).ok()
}

/// Converts an RGB value (0xRRGGBB) to a COLORREF (0xBBGGRR) for TOM.
fn rgb_to_colorref(rgb: i32) -> i32 {
    // 0xRRGGBB -> 0x00BBGGRR. (This used to hand the value back unchanged,
    // so red and blue were swapped wherever RichEdit drew a colour.)
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    (b << 16) | (g << 8) | r
}

/// Inverse of `rgb_to_colorref` - COLORREF (0xBBGGRR) back to RGB (0xRRGGBB).
fn colorref_to_rgb(colorref: i32) -> i32 {
    let r = colorref & 0xFF;
    let g = (colorref >> 8) & 0xFF;
    let b = (colorref >> 16) & 0xFF;
    (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod colour_tests {
    #[test]
    fn rgb_and_colorref_swap_red_and_blue() {
        assert_eq!(super::rgb_to_colorref(0x0000C0), 0xC00000, "blue");
        assert_eq!(super::rgb_to_colorref(0xC00000), 0x0000C0, "red");
        assert_eq!(super::colorref_to_rgb(super::rgb_to_colorref(0x123456)), 0x123456);
    }
}

/// A paragraph's real direct formatting, read for comparison against
/// saved custom styles - see `RichEditBridge::
/// get_paragraph_style_ranges_with_custom_styles`'s own doc comment for
/// why this exists.
struct ParagraphFingerprint {
    font_face: Option<String>,
    font_size_pts: Option<f32>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    colour_rgb: Option<i32>,
    alignment: Option<String>,
}

unsafe fn read_range_fingerprint(range: &windows::Win32::UI::Controls::RichEdit::ITextRange) -> ParagraphFingerprint {
    let mut fp = ParagraphFingerprint {
        font_face: None, font_size_pts: None, bold: None, italic: None,
        underline: None, colour_rgb: None, alignment: None,
    };
    unsafe {
        if let Ok(font) = range.GetFont() {
            let name = font.GetName().map(|b| b.to_string()).unwrap_or_default();
            if !name.is_empty() {
                fp.font_face = Some(name);
            }
            if let Ok(size) = font.GetSize() {
                fp.font_size_pts = Some(size);
            }
            fp.bold = tom_tri_to_bool(font.GetBold().unwrap_or(TOM_UNDEFINED));
            fp.italic = tom_tri_to_bool(font.GetItalic().unwrap_or(TOM_UNDEFINED));
            fp.underline = tom_tri_to_bool(font.GetUnderline().unwrap_or(TOM_UNDEFINED));
            if let Ok(color) = font.GetForeColor() {
                fp.colour_rgb = Some(colorref_to_rgb(color));
            }
        }
        if let Ok(para) = range.GetPara() {
            let align = para.GetAlignment().unwrap_or(TOM_ALIGN_LEFT);
            fp.alignment = match align {
                TOM_ALIGN_LEFT => Some("left".to_string()),
                TOM_ALIGN_CENTER => Some("center".to_string()),
                TOM_ALIGN_RIGHT => Some("right".to_string()),
                TOM_ALIGN_JUSTIFY => Some("justify".to_string()),
                _ => None,
            };
        }
    }
    fp
}

/// Finds a custom style every one of whose DEFINED properties matches
/// `fp` (undefined style properties are "don't care"); requires at least
/// one property to be defined at all, so an empty style (nothing set)
/// can never "match" everything. Not a proof of identity - two different
/// custom styles with identical formatting, or hand-formatted text that
/// happens to match one, are both real, accepted limitations of
/// recognizing a style by its look rather than a real stored tag.
fn match_custom_style(fp: &ParagraphFingerprint, custom_styles: &[scanmaster_core::dom::Style]) -> Option<String> {
    custom_styles.iter().find(|style| {
        let mut any_defined = false;
        let mut all_match = true;

        if let Some(want) = &style.font_face {
            any_defined = true;
            if !matches!(&fp.font_face, Some(have) if have.eq_ignore_ascii_case(want)) {
                all_match = false;
            }
        }
        if let Some(want_half_pts) = style.font_size {
            any_defined = true;
            let want_pts = want_half_pts as f32 / 2.0;
            if !matches!(fp.font_size_pts, Some(have) if (have - want_pts).abs() < 0.5) {
                all_match = false;
            }
        }
        if let Some(want) = style.bold {
            any_defined = true;
            if fp.bold != Some(want) { all_match = false; }
        }
        if let Some(want) = style.italic {
            any_defined = true;
            if fp.italic != Some(want) { all_match = false; }
        }
        if let Some(want) = style.underline {
            any_defined = true;
            if fp.underline != Some(want) { all_match = false; }
        }
        if let Some(want) = &style.colour {
            any_defined = true;
            if !matches!((parse_colour(want), fp.colour_rgb), (Some(w), Some(h)) if w == h) {
                all_match = false;
            }
        }
        if let Some(want) = &style.alignment {
            any_defined = true;
            if fp.alignment.as_deref() != Some(want.as_str()) { all_match = false; }
        }

        any_defined && all_match
    }).map(|s| s.name.clone())
}

/// Converts a BCP-47 language tag to a Windows LCID.
/// Returns None for unsupported or unknown languages.
fn lang_to_lcid(lang: &str) -> Option<u16> {
    match lang.to_lowercase().as_str() {
        "en" | "en-us" => Some(0x0409), // US English
        "en-gb" => Some(0x0809),                   // UK English
        "es" | "es-es" => Some(0x040A),            // Spanish
        "fr" | "fr-fr" => Some(0x040C),             // French
        "de" | "de-de" => Some(0x0407),            // German
        "it" | "it-it" => Some(0x0410),             // Italian
        "pt" | "pt-br" => Some(0x0416),             // Portuguese (Brazil)
        "pt-pt" => Some(0x0816),                   // Portuguese (Portugal)
        "ru" | "ru-ru" => Some(0x0419),            // Russian
        "zh" | "zh-cn" => Some(0x0804),             // Chinese (Simplified)
        "zh-tw" | "zh-hant" => Some(0x0404),       // Chinese (Traditional)
        "ja" | "ja-jp" => Some(0x0411),             // Japanese
        "ko" | "ko-kr" => Some(0x0412),             // Korean
        "pl" | "pl-pl" => Some(0x0415),             // Polish
        "tr" | "tr-tr" => Some(0x041F),            // Turkish
        "ar" => Some(0x0401),                      // Arabic
        "he" => Some(0x040D),                       // Hebrew
        "hi" | "hi-in" => Some(0x0439),             // Hindi
        "th" | "th-th" => Some(0x041E),             // Thai
        "vi" | "vi-vn" => Some(0x042A),             // Vietnamese
        "nl" | "nl-nl" => Some(0x0413),             // Dutch
        "sv" | "sv-se" => Some(0x041D),             // Swedish
        "da" | "da-dk" => Some(0x0406),             // Danish
        "fi" | "fi-fi" => Some(0x040B),              // Finnish
        "no" | "nb" | "nn" => Some(0x0414),         // Norwegian
        "cs" | "cs-cz" => Some(0x0405),             // Czech
        "hu" | "hu-hu" => Some(0x040E),             // Hungarian
        "ro" | "ro-ro" => Some(0x0418),              // Romanian
        "sk" | "sk-sk" => Some(0x041B),             // Slovak
        _ => None,
    }
}

/// Converts a UTF-16 code-unit position (TOM/RichEdit's native unit) to a
/// UTF-8 byte index into `s` (Rust `str`/regex's native unit) - real,
/// non-cosmetic conversion needed by `find_next`, see that function's doc
/// comment for the bug this fixes. Clamps to `s.len()` if `utf16_pos` is
/// past the end (matches `str::encode_utf16().count()`'s own implicit
/// clamping behavior elsewhere in this file).
fn utf16_to_byte_index(s: &str, utf16_pos: usize) -> usize {
    let mut utf16_count = 0;
    for (byte_idx, ch) in s.char_indices() {
        if utf16_count >= utf16_pos {
            return byte_idx;
        }
        utf16_count += ch.len_utf16();
    }
    s.len()
}

/// Converts a UTF-8 byte index into `s` back to a UTF-16 code-unit
/// position - the inverse of `utf16_to_byte_index`, used to convert
/// `regex`'s match positions (byte offsets) back to TOM/RichEdit positions.
fn byte_to_utf16_index(s: &str, byte_pos: usize) -> usize {
    s[..byte_pos].encode_utf16().count()
}

/// Builds a regex for find/replace matching the C# `BuildFindRegex` logic.
fn build_find_regex(
    pattern: &str,
    match_case: bool,
    whole_word: bool,
    use_regex: bool,
) -> Option<regex::Regex> {
    let pattern_str = if use_regex {
        pattern.to_string()
    } else {
        regex::escape(pattern)
    };

    let final_pattern = if whole_word {
        format!(r"\b(?:{pattern_str})\b")
    } else {
        pattern_str
    };

    let mut builder = regex::RegexBuilder::new(&final_pattern);
    builder.case_insensitive(!match_case);
    builder.build().ok()
}

#[cfg(test)]
mod custom_style_matching_tests {
    use super::{match_custom_style, ParagraphFingerprint};
    use scanmaster_core::dom::Style;

    fn style(name: &str) -> Style {
        Style { name: name.to_string(), ..Default::default() }
    }

    fn empty_fingerprint() -> ParagraphFingerprint {
        ParagraphFingerprint {
            font_face: None, font_size_pts: None, bold: None, italic: None,
            underline: None, colour_rgb: None, alignment: None,
        }
    }

    #[test]
    fn matches_when_every_defined_property_agrees() {
        let quote = Style { bold: Some(false), italic: Some(true), ..style("Quote") };
        let fp = ParagraphFingerprint { italic: Some(true), bold: Some(false), ..empty_fingerprint() };
        assert_eq!(match_custom_style(&fp, &[quote]), Some("Quote".to_string()));
    }

    #[test]
    fn does_not_match_when_one_defined_property_disagrees() {
        let quote = Style { bold: Some(true), italic: Some(true), ..style("Quote") };
        let fp = ParagraphFingerprint { italic: Some(true), bold: Some(false), ..empty_fingerprint() };
        assert_eq!(match_custom_style(&fp, &[quote]), None);
    }

    #[test]
    fn an_empty_style_never_matches_anything() {
        let blank = style("Blank");
        let fp = ParagraphFingerprint { bold: Some(true), italic: Some(false), ..empty_fingerprint() };
        assert_eq!(match_custom_style(&fp, &[blank]), None);
    }

    #[test]
    fn font_face_comparison_is_case_insensitive() {
        let s = Style { font_face: Some("Calibri".to_string()), ..style("Body") };
        let fp = ParagraphFingerprint { font_face: Some("CALIBRI".to_string()), ..empty_fingerprint() };
        assert_eq!(match_custom_style(&fp, &[s]), Some("Body".to_string()));
    }

    #[test]
    fn font_size_allows_small_rounding_tolerance() {
        // 24 half-points = 12.0pt; a fingerprint reporting 12.05pt should
        // still match (real TOM float readback isn't always exact).
        let s = Style { font_size: Some(24), ..style("Body") };
        let fp = ParagraphFingerprint { font_size_pts: Some(12.05), ..empty_fingerprint() };
        assert_eq!(match_custom_style(&fp, &[s]), Some("Body".to_string()));
    }
}

#[cfg(test)]
mod utf16_byte_conversion_tests {
    use super::{byte_to_utf16_index, utf16_to_byte_index};

    #[test]
    fn pure_ascii_byte_and_utf16_indices_are_identical() {
        let s = "hello world";
        for i in 0..=s.len() {
            if s.is_char_boundary(i) {
                assert_eq!(utf16_to_byte_index(s, i), i);
                assert_eq!(byte_to_utf16_index(s, i), i);
            }
        }
    }

    #[test]
    fn curly_quotes_diverge_byte_and_utf16_indices() {
        // "\u{2018}" (LEFT SINGLE QUOTATION MARK) is 3 bytes in UTF-8 but
        // exactly 1 UTF-16 code unit - the exact class of character that
        // caused the real EPUB/NVDA-silence bug this module fixes.
        let s = "a\u{2018}bc"; // a, ', b, c
        // UTF-16 positions: a=0, '=1, b=2, c=3, end=4
        // Byte positions:   a=0, '=1..4, b=4, c=5, end=6
        assert_eq!(utf16_to_byte_index(s, 0), 0);
        assert_eq!(utf16_to_byte_index(s, 1), 1);
        assert_eq!(utf16_to_byte_index(s, 2), 4);
        assert_eq!(utf16_to_byte_index(s, 3), 5);
        assert_eq!(utf16_to_byte_index(s, 4), 6);

        assert_eq!(byte_to_utf16_index(s, 0), 0);
        assert_eq!(byte_to_utf16_index(s, 1), 1);
        assert_eq!(byte_to_utf16_index(s, 4), 2);
        assert_eq!(byte_to_utf16_index(s, 5), 3);
        assert_eq!(byte_to_utf16_index(s, 6), 4);
    }

    #[test]
    fn round_trips_through_both_conversions() {
        let s = "The \u{2018}quick\u{2019} fox \u{2014} an em-dash \u{2026}";
        for utf16_pos in 0..=(s.encode_utf16().count()) {
            let byte_pos = utf16_to_byte_index(s, utf16_pos);
            assert!(s.is_char_boundary(byte_pos), "byte_pos {byte_pos} not a char boundary for utf16_pos {utf16_pos}");
            assert_eq!(byte_to_utf16_index(s, byte_pos), utf16_pos);
        }
    }

    #[test]
    fn out_of_range_utf16_position_clamps_to_end() {
        let s = "\u{2018}hi\u{2019}";
        assert_eq!(utf16_to_byte_index(s, 1000), s.len());
    }
}

/// Creates an HBITMAP from raw image bytes, optionally scaled to fit.
/// `pub(crate)` so `dialogs::scan` can reuse it for the scan preview pane
/// rather than duplicating DIB-section-creation logic.
pub(crate) fn create_bitmap_from_bytes(bytes: &[u8], width: Option<i32>, height: Option<i32>) -> Option<isize> {
    // Load the image from the byte slice.
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();

    // Scale if requested.
    let (final_w, final_h) = match (width, height) {
        (Some(w), Some(h)) => (w as u32, h as u32),
        _ => (w, h),
    };

    // Create a DIB section and return the HBITMAP.
    use windows::Win32::Graphics::Gdi::CreateDIBSection;

    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: final_w as i32,
                biHeight: -(final_h as i32), // Top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbitmap = match CreateDIBSection(
            None,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        ) {
            Ok(hb) => hb,
            Err(_) => return None,
        };

        if bits_ptr.is_null() {
            return None;
        }

        // Copy the RGBA data into the DIB section (BGRA format for Win32).
        let pixel_count = (final_w * final_h) as usize;
        let bits = std::slice::from_raw_parts_mut(bits_ptr as *mut u32, pixel_count);
        let rgba_pixels = rgba.as_raw();

        // Scale if needed.
        if (w, h) != (final_w, final_h) {
            let resized = image::imageops::resize(
                &image::RgbaImage::from_raw(w, h, rgba_pixels.to_vec())?,
                final_w,
                final_h,
                image::imageops::FilterType::Lanczos3,
            );
            for (i, pixel) in resized.chunks_exact(4).enumerate() {
                let b = pixel[2] as u32;
                let g = pixel[1] as u32;
                let r = pixel[0] as u32;
                let a = pixel[3] as u32;
                bits[i] = (a << 24) | (r << 16) | (g << 8) | b;
            }
        } else {
            for (i, pixel) in rgba_pixels.chunks_exact(4).enumerate() {
                let b = pixel[2] as u32;
                let g = pixel[1] as u32;
                let r = pixel[0] as u32;
                let a = pixel[3] as u32;
                bits[i] = (a << 24) | (r << 16) | (g << 8) | b;
            }
        }

        Some(hbitmap.0 as isize)
    }
}
/// Finds the last whitespace-delimited word in `text` - the pure logic
/// behind `RichEditBridge::apply_autocorrect_at_caret`'s word lookup,
/// extracted so it's testable without a real RichEdit window/COM
/// interface. Returns an empty string if `text` is empty or ends in
/// whitespace (no word immediately precedes the cursor position `text`
/// was read up to).
fn last_word_in(text: &str) -> &str {
    let word_byte_start = text
        .rfind(|c: char| c.is_whitespace())
        .map(|i| i + text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1))
        .unwrap_or(0);
    &text[word_byte_start..]
}

#[cfg(test)]
mod autocorrect_word_lookup_tests {
    use super::last_word_in;

    #[test]
    fn finds_the_only_word_when_there_is_no_preceding_whitespace() {
        assert_eq!(last_word_in("teh"), "teh");
    }

    #[test]
    fn finds_the_word_after_the_last_space() {
        assert_eq!(last_word_in("Fix teh"), "teh");
    }

    #[test]
    fn finds_the_word_after_a_newline() {
        assert_eq!(last_word_in("First line\nteh"), "teh");
    }

    #[test]
    fn finds_the_word_after_a_tab() {
        assert_eq!(last_word_in("Fix\tteh"), "teh");
    }

    #[test]
    fn returns_empty_when_text_ends_in_whitespace() {
        // The trigger character itself is excluded from `text` by the
        // caller (it reads up to, not including, the trigger position),
        // so this represents "two trigger characters in a row" - no word
        // to correct.
        assert_eq!(last_word_in("Fix teh "), "");
    }

    #[test]
    fn returns_empty_for_empty_input() {
        assert_eq!(last_word_in(""), "");
    }

    #[test]
    fn handles_multibyte_utf8_words_correctly() {
        // A real regression risk this test guards against: naive byte-index
        // slicing after `rfind` on multi-byte UTF-8 whitespace-adjacent
        // characters could panic (non-char-boundary slice) or truncate
        // incorrectly - café is 5 bytes but 4 chars (é is 2 bytes).
        assert_eq!(last_word_in("Visit the caf\u{e9}"), "caf\u{e9}");
    }

    #[test]
    fn ignores_case_when_the_caller_compares_against_a_trigger() {
        // last_word_in itself is case-preserving; case-insensitivity is
        // the caller's job (apply_autocorrect_at_caret uses
        // eq_ignore_ascii_case) - this test documents that boundary.
        assert_eq!(last_word_in("Fix TEH"), "TEH");
    }
}

/// Real regression test for a genuine, user-reported, Event-Viewer-confirmed
/// crash (2026-08-16): a 584-page OCR'd PDF crashed with an access
/// violation (`0xC0000005`) inside `msftedit.dll` right as `load_pages`
/// handed the imported document to the editor. `begin_bulk_load`/
/// `end_bulk_load` (suspending `EM_SETEVENTMASK`/`WM_SETREDRAW` for the
/// duration of the load) is the fix - real, not mocked: this creates an
/// actual `RICHEDIT50W` control via `RichEditBridge::create` and drives it
/// through a genuine 600-page/3000-paragraph load. Honesty note: this
/// confirms the loader itself handles that volume cleanly with the fix in
/// place, but doesn't reproduce the ORIGINAL crash's exact mechanism (the
/// suspected reentrant `EN_SELCHANGE` path runs through this app's own
/// frame `WM_COMMAND` handler, which a standalone test harness like this
/// one doesn't have) - the causal chain is a well-reasoned inference from
/// this codebase's own prior TSF/`set_ctf_paused` crash, not a proven
/// repro-then-fix cycle.
#[cfg(test)]
mod huge_document_load_tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW as CreateWindowExW2, WS_OVERLAPPEDWINDOW,
    };

    #[test]
    fn load_pages_with_600_ocr_style_pages_does_not_crash() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let class_name = to_wide("STATIC");
            let parent = CreateWindowExW2(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_OVERLAPPEDWINDOW,
                0, 0, 800, 600,
                None, None, None, None,
            ).expect("create parent window");

            let bridge = RichEditBridge::create(parent).expect("create RichEditBridge");

            let mut pages = Vec::with_capacity(600);
            for i in 0..600 {
                let blocks = (0..5)
                    .map(|j| Block {
                        block_kind: BlockType::Paragraph,
                        style: "Normal".to_string(),
                        runs: vec![Run {
                            text: format!("Page {i} line {j} - synthetic OCR-style recognized text for stress testing the bulk loader."),
                            ..Default::default()
                        }],
                        ..Default::default()
                    })
                    .collect();
                pages.push(Page { number: i + 1, blocks, ..Default::default() });
            }

            bridge.load_pages(&pages, None);
            let len = bridge.get_document_length();
            let text = bridge.get_text_range(0, len);
            assert!(text.contains("Page 599 line 4"), "expected the last page's content to be present");
        }
    }

    /// Real check of the exact mechanism `main.rs`'s new
    /// `update_window_title()` reads to decide the title bar's `*` prefix -
    /// user-reported feature (2026-08-16, title should reflect the current
    /// document and dirty state). Couldn't be verified end-to-end via
    /// scripted keystroke injection into the real running app in this
    /// environment (`keybd_event` silently didn't land input into the
    /// RichEdit control across three different real automation attempts -
    /// an OS/session-level input-injection restriction, not a code issue),
    /// so this test instead drives the exact same real, non-mocked
    /// `RichEditBridge` API `main.rs` itself calls, without needing OS-level
    /// keyboard injection.
    #[test]
    fn is_dirty_reflects_real_edits_after_a_load() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let class_name = to_wide("STATIC");
            let parent = CreateWindowExW2(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                WS_OVERLAPPEDWINDOW,
                0, 0, 400, 300,
                None, None, None, None,
            ).expect("create parent window");

            let bridge = RichEditBridge::create(parent).expect("create RichEditBridge");
            bridge.load_pages(&[Page::default()], None);
            assert!(!bridge.is_dirty(), "a freshly loaded document should start clean");

            bridge.insert_text_at_caret("hello");
            assert!(bridge.is_dirty(), "a real edit should mark the document dirty");
        }
    }
}
