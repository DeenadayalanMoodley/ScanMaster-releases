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
use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, CreateDIBSection, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Ole::{OleGetClipboard, OleSetClipboard};
use windows::Win32::UI::Controls::{
    EM_CANUNDO, EM_EMPTYUNDOBUFFER, EM_POSFROMCHAR, EM_SETREADONLY, EM_UNDO,
};
use windows::Win32::UI::Controls::RichEdit::{
    EM_GETOLEINTERFACE, EM_GETLANGOPTIONS, EM_REDO, EM_SETBKGNDCOLOR, EM_SETEDITSTYLE,
    EM_SETLANGOPTIONS, EM_SETTEXTMODE, EM_SETZOOM, SES_CTFALLOWEMBED, SES_CTFALLOWPROOFING,
    SES_CTFALLOWSMARTTAG, SES_USECTF, TM_MULTICODEPAGE, TM_MULTILEVELUNDO, TM_RICHTEXT,
};
use windows::Win32::UI::Controls::RichEdit::{
    CHARRANGE, ITextDocument, ITextFont, ITextPara, ITextRange,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WM_COPY, WM_CUT, WM_PASTE, WM_GETTEXT,
    WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD, WS_VISIBLE, WS_VSCROLL,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, ES_WANTRETURN,
};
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
pub const TOM_AUTO_COLOR: i32 = -9999998;
pub const TOM_TOGGLE: i32 = -9999997;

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

/// TOM list type constants.
pub const TOM_LIST_NONE: i32 = 0;
pub const TOM_LIST_BULLET: i32 = 1;
pub const TOM_LIST_NUMBER: i32 = 2;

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
    /// Character offsets of page breaks (form-feed chars), for extraction.
    page_break_offsets: RefCell<Vec<i32>>,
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
        let _lib = LoadLibraryW(PCWSTR(lib_name.as_ptr()))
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
            page_break_offsets: RefCell::new(Vec::new()),
            default_font_face,
            default_font_size,
            default_fore_color,
            default_back_color,
            default_lcid,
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
        let text_len = full_text.len() as i32;

        // Search from from_position to end.
        if let Some(m) = regex.find_at(&full_text, from_position.max(0) as usize) {
            return Some(FindMatch {
                start: m.start() as i32,
                end: m.end() as i32,
            });
        }

        // Wrap around if requested.
        if wrap_around && from_position > 0 {
            if let Some(m) = regex.find(&full_text) {
                if (m.start() as i32) < from_position {
                    return Some(FindMatch {
                        start: m.start() as i32,
                        end: m.end() as i32,
                    });
                }
            }
        }

        let _ = text_len;
        None
    }

    /// Replaces all occurrences of a pattern. Returns the count of
    /// replacements. Writes in reverse document order to keep earlier
    /// offsets valid.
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

        let matches: Vec<_> = regex.find_iter(&full_text).collect();
        let count = matches.len() as i32;

        // Apply in reverse order.
        for m in matches.into_iter().rev() {
            self.replace_range(m.start() as i32, m.end() as i32, replacement);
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
    pub fn insert_image_at_caret(
        &self,
        image_bytes: &[u8],
        alt_text: Option<&str>,
        width: Option<i32>,
        height: Option<i32>,
    ) {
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
                return;
            }
        };

        // Save and restore the clipboard.
        let saved_clip = unsafe { OleGetClipboard().ok() };

        unsafe {
            // Open clipboard (retry up to 5 times with backoff).
            let mut opened = false;
            for attempt in 0..5 {
                if OpenClipboard(Some(self.hwnd)).is_ok() {
                    opened = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10 * (attempt + 1)));
            }

            if opened {
                let _ = EmptyClipboard();
                let _ = SetClipboardData(2, Some(windows::Win32::Foundation::HANDLE(hbitmap as *mut _))); // CF_BITMAP = 2
                let _ = CloseClipboard();

                // Paste into RichEdit.
                SendMessageW(self.hwnd, WM_PASTE, None, None);

                // Track the inserted image.
                let (start, _) = self.get_selection();
                let char_index = start - 1; // The U+FFFC is just before the caret.
                self.inserted_images.borrow_mut().push(InsertedImage {
                    char_index,
                    alt_text: alt_text.map(|s| s.to_string()),
                    bytes: image_bytes.to_vec(),
                });
            } else {
                // Fallback: text placeholder.
                let placeholder = match alt_text {
                    Some(alt) => format!("[Image: {alt}]"),
                    None => "[Image]".to_string(),
                };
                self.insert_text_at_caret(&placeholder);
            }

            // Restore the clipboard.
            if let Some(saved) = saved_clip {
                let _ = OleSetClipboard(&saved);
            }

            // Don't delete the HBITMAP if the clipboard now owns it.
            // If SetClipboardData succeeded, ownership transferred.
            // If it failed, delete it.
            // (We can't easily check, so we leave it - the clipboard or
            // the RichEdit OLE object now owns it.)
        }

        self.dirty.store(true, Ordering::Relaxed);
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
        cell_text: Option<&[Vec<String>]>,
    ) {
        // Use ITextRange2::InsertTable if available, otherwise degrade to
        // a text placeholder. For now, insert a simple text representation.
        let placeholder = format!("[Table: {rows} rows x {cols} cols]");
        self.insert_text_at_caret(&placeholder);
        // TODO: Port the full ITextRange2::InsertTable logic from C#.
    }

    /// Inserts a page break at the caret.
    pub fn insert_page_break_at_caret(&self) {
        let (start, _) = self.get_selection();
        // Insert a form-feed character (U+000C) as a page-break marker.
        self.insert_text_at_caret(&PAGE_BREAK_CHAR.to_string());
        self.page_break_offsets.borrow_mut().push(start);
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
    pub fn set_autocorrect_rules(&self, _rules: &[(String, String)]) {
        // RichEdit's autocorrect is controlled via the text services
        // framework (CTF). The C# implementation stores rules but the
        // actual correction is done by RichEdit itself. For now, this is
        // a no-op.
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

    // ─── DOM load/extract ───────────────────────────────────────────

    /// Loads a single page's blocks into the editor.
    /// Clears existing content first, then emits all blocks.
    pub fn load_page(&self, page: &Page, _image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) {
        // Clear existing content first (matching C# `textDoc.Range(0, int.MaxValue).Text = ""`)
        self.clear_content();

        // Track position as we emit blocks (equivalent to C# `paraStart`)
        let mut para_start = 0;

        for block in &page.blocks {
            para_start = self.emit_block_at(block, para_start);
        }

        self.clear_undo_buffer();
        self.dirty.store(false, Ordering::Relaxed);
    }

    /// Loads multiple pages into the editor.
    pub fn load_pages(&self, pages: &[Page], image_data: Option<&std::collections::HashMap<String, Vec<u8>>>) {
        // Clear existing content first
        self.clear_content();

        let mut para_start = 0;
        for (page_idx, page) in pages.iter().enumerate() {
            for block in &page.blocks {
                para_start = self.emit_block_at(block, para_start);
            }
            // Insert page break between pages (except after the last page)
            if page_idx < pages.len() - 1 {
                para_start = self.insert_page_break_at_pos(para_start);
            }
        }

        self.clear_undo_buffer();
        self.dirty.store(false, Ordering::Relaxed);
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
        self.page_break_offsets.borrow_mut().clear();
    }

    /// Emits a single block at the given character position.
    /// Returns the position after the emitted content.
    fn emit_block_at(&self, block: &Block, mut para_start: i32) -> i32 {
        // Handle page breaks - they don't consume characters
        if block.block_kind == BlockType::Break {
            return self.insert_page_break_at_pos(para_start);
        }

        // For simple block types, build text and formatting in batch
        let runs = &block.runs;
        if runs.is_empty() {
            // Empty block - still emits an empty paragraph
            return para_start;
        }

        // Build the full text for this block (all runs concatenated)
        let mut full_text = String::new();
        let mut run_positions: Vec<(usize, usize, &Run)> = Vec::new(); // (start, end, run)
        for run in runs {
            if run.text.is_empty() {
                continue;
            }
            let start = full_text.len();
            full_text.push_str(&run.text);
            let end = full_text.len();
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
                            if run.bold {
                                let _ = font.SetBold(TOM_TRUE);
                            }
                            if run.italic {
                                let _ = font.SetItalic(TOM_TRUE);
                            }
                            if run.underline {
                                let _ = font.SetUnderline(TOM_TRUE);
                            }
                            if run.strikethrough {
                                let _ = font.SetStrikeThrough(TOM_TRUE);
                            }
                            // Superscript/Subscript are mutually exclusive
                            let has_superscript = run.superscript || run.note_ref.is_some();
                            if has_superscript {
                                let _ = font.SetSuperscript(TOM_TRUE);
                            } else if run.subscript {
                                let _ = font.SetSubscript(TOM_TRUE);
                            }
                            if let Some(ref face) = run.font_face {
                                let _ = font.SetName(&BSTR::from(face));
                            }
                            if let Some(size) = run.font_size {
                                // Font size in half-points -> points
                                let _ = font.SetSize(size as f32 / 2.0);
                            }
                            if let Some(ref colour) = run.colour {
                                if let Some(rgb) = parse_colour(colour) {
                                    let _ = font.SetForeColor(rgb_to_colorref(rgb));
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
                let block_end = para_start + full_text.len() as i32;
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
        para_start += full_text.len() as i32;

        // Add paragraph separator (carriage return)
        self.replace_range(para_start, para_start, "\r");
        para_start += 1;

        para_start
    }

    /// Inserts a page break at the given position.
    /// Returns the position after the break.
    fn insert_page_break_at_pos(&self, pos: i32) -> i32 {
        // Insert form-feed character at position
        self.replace_range(pos, pos, "\u{000C}");
        self.page_break_offsets.borrow_mut().push(pos);
        pos + 1
    }

    /// Extracts the document as a list of pages.
    pub fn extract_pages(&self) -> (Document, std::collections::HashMap<String, Vec<u8>>) {
        let full_text = self.get_text_range(0, -1);
        let mut pages = Vec::new();
        let mut image_data = std::collections::HashMap::new();

        // Split on page breaks (form-feed chars).
        let page_breaks: Vec<usize> = self
            .page_break_offsets
            .borrow()
            .iter()
            .map(|&offset| offset as usize)
            .collect();

        let mut last_pos = 0usize;
        for &pb_pos in &page_breaks {
            let page_text = &full_text[last_pos..pb_pos];
            let page = self.text_to_page(page_text, &mut image_data);
            pages.push(page);
            last_pos = pb_pos + 1; // Skip the form-feed char
        }
        // Last page.
        let page_text = &full_text[last_pos..];
        let page = self.text_to_page(page_text, &mut image_data);
        pages.push(page);

        let doc = Document {
            metadata: scanmaster_core::DocumentMetadata::default(),
            pages,
            ..Default::default()
        };

        (doc, image_data)
    }

    /// Converts a text segment to a Page with blocks.
    fn text_to_page(
        &self,
        text: &str,
        _image_data: &mut std::collections::HashMap<String, Vec<u8>>,
    ) -> Page {
        let mut blocks = Vec::new();
        for para_text in text.split('\r') {
            if para_text.is_empty() {
                continue;
            }
            // Check for embedded objects (U+FFFC).
            if para_text.contains(EMBEDDED_OBJECT_CHAR) {
                // For now, treat as a paragraph with the text around the
                // embedded object. Full image extraction would scan the
                // U+FFFC positions and match against inserted_images.
                let clean_text: String = para_text
                    .replace(EMBEDDED_OBJECT_CHAR, "")
                    .trim()
                    .to_string();
                if !clean_text.is_empty() {
                    blocks.push(Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run {
                            text: clean_text,
                            ..Default::default()
                        }],
                        ..Default::default()
                    });
                }
            } else {
                // Get the paragraph style from the TOM interface.
                let (heading_level, style_name) = self.get_paragraph_style_at_text(para_text);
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
                let _ = style_name;
            }
        }
        Page { blocks, ..Default::default() }
    }

    /// Gets the heading level and style name for a paragraph's text.
    fn get_paragraph_style_at_text(&self, _text: &str) -> (i32, String) {
        // This is a simplified version. The full implementation would
        // query the TOM interface at the paragraph's character offset.
        (0, "Normal".to_string())
    }

    /// Gets the paragraph style ranges for the outline panel.
    pub fn get_paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> {
        let mut result = Vec::new();
        unsafe {
            if let Some(doc) = &self.doc {
                // Iterate through paragraphs by moving a range.
                if let Ok(range) = doc.Range(0, 0) {
                    loop {
                        let _ = range.Expand(TOM_PARAGRAPH);
                        let start = range.GetStart().unwrap_or(0);
                        let end = range.GetEnd().unwrap_or(0);
                        if start == end {
                            break;
                        }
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

    /// Gets the page boundary offsets.
    pub fn get_page_boundary_offsets(&self) -> Vec<i32> {
        let mut offsets = vec![0];
        offsets.extend(self.page_break_offsets.borrow().iter().copied());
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

    /// Gets the enclosing paragraph info for a UIA query.
    pub fn get_enclosing_paragraph_info_for_uia(&self, position: i32) -> ParagraphInfo {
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
    use windows::Win32::System::Com::CoCreateInstance;
    use windows::core::GUID;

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
    let r = rgb & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = (rgb >> 16) & 0xFF;
    (b << 16) | (g << 8) | r
}

/// Converts a BCP-47 language tag to a Windows LCID.
/// Returns None for unsupported or unknown languages.
fn lang_to_lcid(lang: &str) -> Option<u16> {
    match lang.to_lowercase().as_str() {
        "en" | "en-us" | "en-us" => Some(0x0409), // US English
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

/// Creates an HBITMAP from raw image bytes, optionally scaled to fit.
fn create_bitmap_from_bytes(bytes: &[u8], width: Option<i32>, height: Option<i32>) -> Option<isize> {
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
        let mut bmi = BITMAPINFO {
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