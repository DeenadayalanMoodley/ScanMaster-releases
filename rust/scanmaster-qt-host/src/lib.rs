//! Rust bindings for the ScanMaster.Editor.QtHost C ABI.
//!
//! The shim is loaded at runtime via `libloading` so the workspace
//! compiles even when the DLL isn't built yet (CI, cargo check on
//! non-Windows dev boxes). Call [`QtHost::load`] once at process
//! start; the returned handle owns the DLL.

use std::ffi::c_void;
use std::os::raw::{c_int, c_uint};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use libloading::{Library, Symbol};

pub mod qt_uia;

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Status {
    Ok = 0,
    InvalidArg = 1,
    NoQApp = 2,
    Alloc = 3,
    Internal = 4,
}

#[repr(C)]
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum EventKind {
    TextChanged = 1,
    SelectionChanged = 2,
    FocusIn = 3,
    FocusOut = 4,
    /// Right-click, the Applications key or Shift+F10: show the host's
    /// context menu at `QtEditor::context_menu_point`.
    ContextMenu = 5,
}

/// Opaque handle from the C ABI - callers keep it as *mut.
#[repr(C)]
pub struct SmqhEditor {
    _private: [u8; 0],
}

pub type EventCallback = extern "system" fn(*mut SmqhEditor, EventKind, *mut c_void);
/// Key filter: `(editor, virtual key, modifiers [1 Shift, 2 Ctrl, 4 Alt, 8 Win], user)`;
/// return non-zero to swallow the key. Runs inside Qt's event handling.
pub type KeyFilter = extern "system" fn(*mut SmqhEditor, i32, i32, *mut c_void) -> i32;

type FnInit = unsafe extern "system" fn() -> c_int;
type FnContextPoint = unsafe extern "system" fn(*mut SmqhEditor, *mut i32, *mut i32);
type FnPump = unsafe extern "system" fn();
type FnSetWheelLines = unsafe extern "system" fn(i32);
type FnSetColorScheme = unsafe extern "system" fn(i32);
type FnCreate = unsafe extern "system" fn(*mut c_void, i32, i32, i32, i32) -> *mut SmqhEditor;
type FnHwnd = unsafe extern "system" fn(*mut SmqhEditor) -> *mut c_void;
type FnSetPlain = unsafe extern "system" fn(*mut SmqhEditor, *const u16) -> c_int;
type FnSetHtml  = unsafe extern "system" fn(*mut SmqhEditor, *const u16) -> c_int;

/// C layout of `smqh_image_t`.
#[repr(C)]
struct RawImage {
    bytes: *const u8,
    byte_count: i32,
    alt: *const u16,
    width: i32,
    height: i32,
}
type FnLoadHtmlDoc = unsafe extern "system" fn(*mut SmqhEditor, *const u16, *const RawImage, i32) -> c_int;
type FnInsertHtmlDoc = unsafe extern "system" fn(*mut SmqhEditor, *const u16, *const RawImage, i32);
type FnLoadBegin = unsafe extern "system" fn(*mut SmqhEditor, *const *const u16, i32, *const RawImage, i32) -> c_int;
type FnLoadPoll = unsafe extern "system" fn(*mut SmqhEditor, *mut i32) -> i32;
type FnLoadFinish = unsafe extern "system" fn(*mut SmqhEditor) -> c_int;
type FnLoadCancel = unsafe extern "system" fn(*mut SmqhEditor);

/// An image for [`Editor::load_html_document`].
pub struct LoadImage<'a> {
    pub bytes: &'a [u8],
    pub alt: Option<&'a str>,
    pub width: i32,
    pub height: i32,
}
type FnGetPlain = unsafe extern "system" fn(*mut SmqhEditor, *mut u16, i32) -> i32;
type FnGetAtStr = unsafe extern "system" fn(*mut SmqhEditor, i32, *mut u16, i32) -> i32;
type FnMoveToCell = unsafe extern "system" fn(*mut SmqhEditor, i32) -> i32;
type FnTableAction = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, i32) -> i32;
type FnSetTableProperties = unsafe extern "system" fn(*mut SmqhEditor, *const u16, *const u16, i32, i32, i32, i32) -> i32;
type FnSet2Str = unsafe extern "system" fn(*mut SmqhEditor, *const u16, *const u16) -> c_int;
type FnPrintBegin = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, i32, i32) -> i32;
type FnPrintPageDom = unsafe extern "system" fn(*mut SmqhEditor, i32) -> i32;
type FnPrintRender = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, i32, i32, i32, *mut u8) -> i32;
type FnPrintEnd = unsafe extern "system" fn(*mut SmqhEditor);
type FnAnnounce = unsafe extern "system" fn(*mut SmqhEditor, *const u16, i32);
type FnSetKeyFilter = unsafe extern "system" fn(*mut SmqhEditor, KeyFilter, *mut c_void);
type FnSetMarks = unsafe extern "system" fn(*mut SmqhEditor, *const i32, *const i32, i32);
type FnSetBlockLanguage = unsafe extern "system" fn(*mut SmqhEditor, *const u16);
type FnSetBlockDirection = unsafe extern "system" fn(*mut SmqhEditor, i32);
type FnSetHighlights = unsafe extern "system" fn(*mut SmqhEditor, *const i32, *const i32, *const i32, i32);
type FnGetElements = unsafe extern "system" fn(*mut SmqhEditor, *mut i32, *mut i32, *mut i32, i32) -> i32;
type FnSetGeom = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, i32, i32) -> c_int;
type FnSetCb = unsafe extern "system" fn(*mut SmqhEditor, EventCallback, *mut c_void) -> c_int;

/// Callback signature for `smqh_editor_install_uia_filter`.
///
/// * Return `1` to consume the message and put the LRESULT into
///   `*out_lresult`.
/// * Return `0` to let Qt handle the message normally.
pub type UiaFilterCallback = extern "system" fn(
    hwnd: *mut c_void,
    wparam: usize,
    lparam: isize,
    out_lresult: *mut isize,
    user: *mut c_void,
) -> i32;

type FnInstallUiaFilter = unsafe extern "system" fn(
    *mut SmqhEditor, Option<UiaFilterCallback>, *mut c_void,
) -> c_int;

type FnGetTextRange = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, *mut u16, i32) -> i32;
type FnGetSel = unsafe extern "system" fn(*mut SmqhEditor, *mut i32, *mut i32) -> c_int;
type FnSetSel = unsafe extern "system" fn(*mut SmqhEditor, i32, i32) -> c_int;
type FnDocLen = unsafe extern "system" fn(*mut SmqhEditor) -> i32;
type FnInsertCaret  = unsafe extern "system" fn(*mut SmqhEditor, *const u16) -> c_int;
type FnReplaceRange = unsafe extern "system" fn(*mut SmqhEditor, i32, i32, *const u16) -> c_int;
type FnBoolFmt      = unsafe extern "system" fn(*mut SmqhEditor, i32) -> c_int;
type FnHeadingLevel = unsafe extern "system" fn(*mut SmqhEditor, i32) -> c_int;
type FnGetBilu      = unsafe extern "system" fn(*mut SmqhEditor, *mut i32, *mut i32, *mut i32) -> c_int;
type FnGetSsStrike  = unsafe extern "system" fn(*mut SmqhEditor, *mut i32, *mut i32, *mut i32) -> c_int;
type FnSetStr       = unsafe extern "system" fn(*mut SmqhEditor, *const u16) -> c_int;
type FnGetStr       = unsafe extern "system" fn(*mut SmqhEditor, *mut u16, i32) -> i32;
type FnSetF64       = unsafe extern "system" fn(*mut SmqhEditor, f64) -> c_int;
type FnGetF64       = unsafe extern "system" fn(*mut SmqhEditor) -> f64;
type FnSetI32       = unsafe extern "system" fn(*mut SmqhEditor, i32) -> c_int;
type FnGetI32       = unsafe extern "system" fn(*mut SmqhEditor) -> i32;
type FnInsertImage  = unsafe extern "system" fn(*mut SmqhEditor, *const u8, i32, *const u16, i32, i32) -> c_int;
type FnGetImageAt = unsafe extern "system" fn(
    *mut SmqhEditor, i32,
    *mut u8, i32, *mut i32,       // bytes, cap, needed
    *mut u16, i32, *mut i32,      // alt, cap, needed
) -> i32;
type FnSetImageAlt = unsafe extern "system" fn(*mut SmqhEditor, i32, *const u16) -> i32;
type FnGetParaRanges = unsafe extern "system" fn(
    *mut SmqhEditor,
    *mut i32, *mut i32, i32,      // starts, ends, capacity
    *mut u16, i32,                // names_utf16, names_capacity
    *mut i32,                     // out_names_bytes_needed
) -> i32;
// Newer than the first shims: the paragraphs that carry a language tag (starts, ends, capacity, tags, tags
// capacity, tags wchars needed). A shim without it is still usable; reading just does not switch voices by language.
type FnGetParaLangs = unsafe extern "system" fn(
    *mut SmqhEditor,
    *mut i32, *mut i32, i32,
    *mut u16, i32,
    *mut i32,
) -> i32;
type FnVoidOp       = unsafe extern "system" fn(*mut SmqhEditor);
type FnBoolQuery    = unsafe extern "system" fn(*mut SmqhEditor) -> i32;

type FnDestroy = unsafe extern "system" fn(*mut SmqhEditor);

struct RawFns {
    _lib: Library,
    // Kept in the struct so its symbol resolution is checked at load
    // time, even though we only invoke it once inside load_from.
    _init: FnInit,
    pump: FnPump,
    shutdown: FnPump,
    set_wheel_lines: FnSetWheelLines,
    set_color_scheme: FnSetColorScheme,
    create: FnCreate,
    hwnd: FnHwnd,
    set_plain: FnSetPlain,
    set_html: FnSetHtml,
    load_html_doc: FnLoadHtmlDoc,
    load_begin: FnLoadBegin,
    load_poll: FnLoadPoll,
    load_finish: FnLoadFinish,
    load_cancel: FnLoadCancel,
    get_plain: FnGetPlain,
    get_structured_html: FnGetPlain,
    announce: FnAnnounce,
    set_key_filter: FnSetKeyFilter,
    set_marks: FnSetMarks,
    set_block_language: FnSetBlockLanguage,
    set_block_direction: FnSetBlockDirection,
    set_highlights: FnSetHighlights,
    get_elements: FnGetElements,
    set_geom: FnSetGeom,
    set_cb: FnSetCb,
    install_uia_filter: FnInstallUiaFilter,
    get_text_range: FnGetTextRange,
    get_sel: FnGetSel,
    set_sel: FnSetSel,
    doc_len: FnDocLen,
    insert_caret: FnInsertCaret,
    insert_html_after_block: FnInsertCaret,
    context_menu_point: FnContextPoint,
    insert_html_doc: FnInsertHtmlDoc,
    replace_range: FnReplaceRange,
    set_bold: FnBoolFmt,
    set_italic: FnBoolFmt,
    set_underline: FnBoolFmt,
    set_heading: FnHeadingLevel,
    get_bilu: FnGetBilu,
    set_super: FnBoolFmt,
    set_sub: FnBoolFmt,
    set_strike: FnBoolFmt,
    get_ss_strike: FnGetSsStrike,
    set_font_family: FnSetStr,
    set_font_size: FnSetF64,
    get_font_family: FnGetStr,
    get_font_size: FnGetF64,
    set_alignment: FnSetStr,
    get_alignment: FnGetStr,
    set_fg: FnSetI32,
    set_hl: FnSetI32,
    get_fg: FnGetI32,
    get_hl: FnGetI32,
    focus: FnVoidOp,
    is_dirty: FnBoolQuery,
    mark_dirty: FnVoidOp,
    mark_clean: FnVoidOp,
    set_whole_doc_font_and_color: unsafe extern "system" fn(*mut SmqhEditor, *const u16, f64, i32) -> c_int,
    set_zoom_percent: FnHeadingLevel,
    set_background_color: FnHeadingLevel,
    insert_image_at_caret: FnInsertImage,
    get_image_at: FnGetImageAt,
    set_image_alt_text_at: FnSetImageAlt,
    get_paragraph_style_ranges: FnGetParaRanges,
    get_paragraph_languages: Option<FnGetParaLangs>,
    set_paragraph_style_name: FnSetStr,
    set_list_type: FnHeadingLevel,
    set_left_indent: FnHeadingLevel,
    set_space_before: FnHeadingLevel,
    set_space_after: FnHeadingLevel,
    set_read_only: FnBoolFmt,
    is_read_only: FnBoolQuery,
    get_selected_text: FnGetPlain,
    undo: FnVoidOp,
    redo: FnVoidOp,
    cut: FnVoidOp,
    delete_action: FnHeadingLevel,
    set_char_style: FnSetStr,
    apply_char_styles: FnSetStr,
    get_char_style_ranges: FnGetPlain,
    get_char_style_at: FnGetAtStr,
    get_math_ranges: FnGetPlain,
    set_comment: FnSetStr,
    get_comment_ranges: FnGetPlain,
    get_comment_at: FnGetAtStr,
    set_bookmark: FnSetStr,
    get_bookmark_ranges: FnGetPlain,
    get_format_at: FnGetAtStr,
    get_table_cell_at: FnGetAtStr,
    move_to_cell: FnMoveToCell,
    move_cell: FnMoveToCell,
    table_command: FnMoveToCell,
    table_action: FnTableAction,
    set_table_properties: FnSetTableProperties,
    get_math_at: FnGetAtStr,
    insert_math: FnSet2Str,
    set_equation_picture: FnSet2Str,
    set_equation_wire: FnSetStr,
    set_link: FnSetStr,
    print_begin: FnPrintBegin,
    print_page_dom: FnPrintPageDom,
    print_render: FnPrintRender,
    print_end: FnPrintEnd,
    get_link_ranges: FnGetPlain,
    get_link_at: FnGetAtStr,
    insert_link: FnSet2Str,
    copy: FnVoidOp,
    paste: FnVoidOp,
    select_all: FnVoidOp,
    can_undo: FnBoolQuery,
    can_redo: FnBoolQuery,
    destroy: FnDestroy,
}

/// A loaded copy of the shim. Cheap to clone (shared via Arc).
#[derive(Clone)]
pub struct QtHost {
    fns: Arc<RawFns>,
}

#[derive(Debug, thiserror::Error)]
pub enum QtHostError {
    #[error("failed to load shim DLL from {path:?}: {source}")]
    LoadFailed {
        path: PathBuf,
        #[source]
        source: libloading::Error,
    },
    #[error("missing symbol {symbol:?}: {source}")]
    MissingSymbol {
        symbol: &'static str,
        #[source]
        source: libloading::Error,
    },
    #[error("smqh_init returned {0}")]
    InitFailed(c_int),
    #[error("smqh_editor_create returned null")]
    EditorCreateFailed,
    #[error("shim returned status {0}")]
    StatusError(c_int),
}

// libloading::Error doesn't impl std::error::Error on stable
// consistently; wire manually.
// (Actually it does - std::error::Error is impl'd - so thiserror
// derives above work fine.)

impl QtHost {
    /// Load the shim DLL from an explicit path.
    pub fn load_from(dll_path: impl AsRef<Path>) -> Result<Self, QtHostError> {
        let path = dll_path.as_ref().to_path_buf();
        let lib = unsafe {
            Library::new(&path).map_err(|source| QtHostError::LoadFailed {
                path: path.clone(),
                source,
            })?
        };

        macro_rules! sym {
            ($t:ty, $name:literal) => {{
                let s: Symbol<$t> = unsafe { lib.get($name.as_bytes()) }
                    .map_err(|source| QtHostError::MissingSymbol {
                        symbol: $name,
                        source,
                    })?;
                *s
            }};
        }

        let init = sym!(FnInit, "smqh_init");
        let pump = sym!(FnPump, "smqh_pump_events");
        let shutdown = sym!(FnPump, "smqh_shutdown");
        let set_wheel_lines = sym!(FnSetWheelLines, "smqh_set_wheel_scroll_lines");
        let set_color_scheme = sym!(FnSetColorScheme, "smqh_set_color_scheme");
        let create = sym!(FnCreate, "smqh_editor_create");
        let hwnd = sym!(FnHwnd, "smqh_editor_hwnd");
        let set_plain = sym!(FnSetPlain, "smqh_editor_set_plain_text");
        let set_html = sym!(FnSetHtml, "smqh_editor_insert_html");
        let load_html_doc = sym!(FnLoadHtmlDoc, "smqh_editor_load_html_document");
        let load_begin = sym!(FnLoadBegin, "smqh_editor_load_html_begin");
        let load_poll = sym!(FnLoadPoll, "smqh_editor_load_html_poll");
        let load_finish = sym!(FnLoadFinish, "smqh_editor_load_html_finish");
        let load_cancel = sym!(FnLoadCancel, "smqh_editor_load_html_cancel");
        let get_plain = sym!(FnGetPlain, "smqh_editor_get_plain_text");
        let get_structured_html = sym!(FnGetPlain, "smqh_editor_get_structured_html");
        let announce = sym!(FnAnnounce, "smqh_editor_announce");
        let set_key_filter = sym!(FnSetKeyFilter, "smqh_editor_set_key_filter");
        let set_marks = sym!(FnSetMarks, "smqh_editor_set_marks");
        let set_block_language = sym!(FnSetBlockLanguage, "smqh_editor_set_block_language");
        let set_block_direction = sym!(FnSetBlockDirection, "smqh_editor_set_block_direction");
        let set_highlights = sym!(FnSetHighlights, "smqh_editor_set_highlights");
        let get_elements = sym!(FnGetElements, "smqh_editor_get_elements");
        let set_geom = sym!(FnSetGeom, "smqh_editor_set_geometry");
        let set_cb = sym!(FnSetCb, "smqh_editor_set_event_callback");
        let install_uia_filter = sym!(FnInstallUiaFilter, "smqh_editor_install_uia_filter");
        let get_text_range = sym!(FnGetTextRange, "smqh_editor_get_text_range");
        let get_sel = sym!(FnGetSel, "smqh_editor_get_selection");
        let set_sel = sym!(FnSetSel, "smqh_editor_set_selection");
        let doc_len = sym!(FnDocLen, "smqh_editor_document_length");
        let insert_caret = sym!(FnInsertCaret, "smqh_editor_insert_at_caret");
        let insert_html_after_block = sym!(FnInsertCaret, "smqh_editor_insert_html_after_block");
        let context_menu_point = sym!(FnContextPoint, "smqh_editor_get_context_menu_point");
        let insert_html_doc = sym!(FnInsertHtmlDoc, "smqh_editor_insert_html_document_at_caret");
        let replace_range = sym!(FnReplaceRange, "smqh_editor_replace_range");
        let set_bold = sym!(FnBoolFmt, "smqh_editor_set_bold");
        let set_italic = sym!(FnBoolFmt, "smqh_editor_set_italic");
        let set_underline = sym!(FnBoolFmt, "smqh_editor_set_underline");
        let set_heading = sym!(FnHeadingLevel, "smqh_editor_set_heading_level");
        let get_bilu = sym!(FnGetBilu, "smqh_editor_get_bilu_formatting");
        let set_super = sym!(FnBoolFmt, "smqh_editor_set_superscript");
        let set_sub = sym!(FnBoolFmt, "smqh_editor_set_subscript");
        let set_strike = sym!(FnBoolFmt, "smqh_editor_set_strikethrough");
        let get_ss_strike = sym!(FnGetSsStrike, "smqh_editor_get_super_sub_strike");
        let set_font_family = sym!(FnSetStr, "smqh_editor_set_font_family");
        let set_font_size = sym!(FnSetF64, "smqh_editor_set_font_size");
        let get_font_family = sym!(FnGetStr, "smqh_editor_get_font_family");
        let get_font_size = sym!(FnGetF64, "smqh_editor_get_font_size");
        let set_alignment = sym!(FnSetStr, "smqh_editor_set_alignment");
        let get_alignment = sym!(FnGetStr, "smqh_editor_get_alignment");
        let set_fg = sym!(FnSetI32, "smqh_editor_set_foreground_color");
        let set_hl = sym!(FnSetI32, "smqh_editor_set_highlight_color");
        let get_fg = sym!(FnGetI32, "smqh_editor_get_foreground_color");
        let get_hl = sym!(FnGetI32, "smqh_editor_get_highlight_color");
        let focus = sym!(FnVoidOp, "smqh_editor_focus");
        let is_dirty = sym!(FnBoolQuery, "smqh_editor_is_dirty");
        let mark_dirty = sym!(FnVoidOp, "smqh_editor_mark_dirty");
        let mark_clean = sym!(FnVoidOp, "smqh_editor_mark_clean");
        let set_whole_doc_font_and_color = sym!(
            unsafe extern "system" fn(*mut SmqhEditor, *const u16, f64, i32) -> c_int,
            "smqh_editor_set_whole_document_font_and_color");
        let set_zoom_percent = sym!(FnHeadingLevel, "smqh_editor_set_zoom_percent");
        let set_background_color = sym!(FnHeadingLevel, "smqh_editor_set_background_color");
        let insert_image_at_caret = sym!(FnInsertImage, "smqh_editor_insert_image_at_caret");
        let get_image_at = sym!(FnGetImageAt, "smqh_editor_get_image_at");
        let set_image_alt_text_at = sym!(FnSetImageAlt, "smqh_editor_set_image_alt_text_at");
        let get_paragraph_style_ranges = sym!(FnGetParaRanges, "smqh_editor_get_paragraph_style_ranges");
        // Optional: an older shim DLL does not have it.
        let get_paragraph_languages: Option<FnGetParaLangs> =
            unsafe { lib.get::<FnGetParaLangs>(b"smqh_editor_get_paragraph_languages") }.ok().map(|s| *s);
        let set_paragraph_style_name = sym!(FnSetStr, "smqh_editor_set_paragraph_style_name");
        let set_list_type   = sym!(FnHeadingLevel, "smqh_editor_set_list_type");
        let set_left_indent  = sym!(FnHeadingLevel, "smqh_editor_set_left_indent_twips");
        let set_space_before = sym!(FnHeadingLevel, "smqh_editor_set_space_before_twips");
        let set_space_after  = sym!(FnHeadingLevel, "smqh_editor_set_space_after_twips");
        let set_read_only = sym!(FnBoolFmt, "smqh_editor_set_read_only");
        let is_read_only = sym!(FnBoolQuery, "smqh_editor_is_read_only");
        let get_selected_text = sym!(FnGetPlain, "smqh_editor_get_selected_text");
        let undo = sym!(FnVoidOp, "smqh_editor_undo");
        let redo = sym!(FnVoidOp, "smqh_editor_redo");
        let cut = sym!(FnVoidOp, "smqh_editor_cut");
        let delete_action = sym!(FnHeadingLevel, "smqh_editor_delete_action");
        let set_char_style = sym!(FnSetStr, "smqh_editor_set_char_style");
        let apply_char_styles = sym!(FnSetStr, "smqh_editor_apply_char_styles");
        let get_char_style_ranges = sym!(FnGetPlain, "smqh_editor_get_char_style_ranges");
        let get_char_style_at = sym!(FnGetAtStr, "smqh_editor_get_char_style_at");
        let get_math_ranges = sym!(FnGetPlain, "smqh_editor_get_math_ranges");
        let set_comment = sym!(FnSetStr, "smqh_editor_set_comment");
        let get_comment_ranges = sym!(FnGetPlain, "smqh_editor_get_comment_ranges");
        let get_comment_at = sym!(FnGetAtStr, "smqh_editor_get_comment_at");
        let set_bookmark = sym!(FnSetStr, "smqh_editor_set_bookmark");
        let get_bookmark_ranges = sym!(FnGetPlain, "smqh_editor_get_bookmark_ranges");
        let get_format_at = sym!(FnGetAtStr, "smqh_editor_get_format_at");
        let get_table_cell_at = sym!(FnGetAtStr, "smqh_editor_get_table_cell_at");
        let move_to_cell = sym!(FnMoveToCell, "smqh_editor_move_to_cell");
        let move_cell = sym!(FnMoveToCell, "smqh_editor_move_cell");
        let table_command = sym!(FnMoveToCell, "smqh_editor_table_command");
        let table_action = sym!(FnTableAction, "smqh_editor_table_action");
        let set_table_properties = sym!(FnSetTableProperties, "smqh_editor_set_table_properties");
        let get_math_at = sym!(FnGetAtStr, "smqh_editor_get_math_at");
        let insert_math = sym!(FnSet2Str, "smqh_editor_insert_math");
        let set_equation_picture = sym!(FnSet2Str, "smqh_editor_set_equation_picture");
        let set_equation_wire = sym!(FnSetStr, "smqh_editor_set_equation_wire");
        let set_link = sym!(FnSetStr, "smqh_editor_set_link");
        let print_begin = sym!(FnPrintBegin, "smqh_editor_print_begin");
        let print_page_dom = sym!(FnPrintPageDom, "smqh_editor_print_page_dom");
        let print_render = sym!(FnPrintRender, "smqh_editor_print_render");
        let print_end = sym!(FnPrintEnd, "smqh_editor_print_end");
        let get_link_ranges = sym!(FnGetPlain, "smqh_editor_get_link_ranges");
        let get_link_at = sym!(FnGetAtStr, "smqh_editor_get_link_at");
        let insert_link = sym!(FnSet2Str, "smqh_editor_insert_link");
        let copy = sym!(FnVoidOp, "smqh_editor_copy");
        let paste = sym!(FnVoidOp, "smqh_editor_paste");
        let select_all = sym!(FnVoidOp, "smqh_editor_select_all");
        let can_undo = sym!(FnBoolQuery, "smqh_editor_can_undo");
        let can_redo = sym!(FnBoolQuery, "smqh_editor_can_redo");
        let destroy = sym!(FnDestroy, "smqh_editor_destroy");

        let rc = unsafe { init() };
        if rc != 0 {
            return Err(QtHostError::InitFailed(rc));
        }

        Ok(QtHost {
            fns: Arc::new(RawFns {
                _lib: lib,
                _init: init,
                pump,
                shutdown,
                set_wheel_lines,
                set_color_scheme,
                create,
                hwnd,
                set_plain,
                set_html,
                load_html_doc,
                load_begin,
                load_poll,
                load_finish,
                load_cancel,
                get_plain,
                get_structured_html,
                announce,
                set_key_filter,
                set_marks,
                set_block_language,
                set_block_direction,
                set_highlights,
                get_elements,
                set_geom,
                set_cb,
                install_uia_filter,
                get_text_range,
                get_sel, set_sel, doc_len,
                insert_caret, insert_html_after_block, context_menu_point, insert_html_doc, replace_range,
                set_bold, set_italic, set_underline, set_heading,
                get_bilu,
                set_super, set_sub, set_strike, get_ss_strike,
                set_font_family, set_font_size, get_font_family, get_font_size,
                set_alignment, get_alignment,
                set_fg, set_hl, get_fg, get_hl,
                focus,
                is_dirty, mark_dirty, mark_clean,
                set_whole_doc_font_and_color,
                set_zoom_percent, set_background_color,
                insert_image_at_caret,
                get_image_at, set_image_alt_text_at,
                get_paragraph_style_ranges,
                get_paragraph_languages,
                set_paragraph_style_name,
                set_list_type,
                set_left_indent, set_space_before, set_space_after,
                set_read_only, is_read_only, get_selected_text,
                undo, redo, cut, delete_action, set_char_style, apply_char_styles, get_char_style_ranges, get_char_style_at, get_math_ranges, get_math_at, insert_math, set_equation_picture, set_equation_wire, set_comment, get_comment_ranges, get_comment_at, set_link, print_begin, print_page_dom, print_render, print_end, get_link_ranges, get_link_at, insert_link, set_bookmark, get_bookmark_ranges, get_format_at, get_table_cell_at, move_to_cell, move_cell, table_command, table_action, set_table_properties, copy, paste, select_all,
                can_undo, can_redo,
                destroy,
            }),
        })
    }

    /// Load the shim. Tries the current executable's own directory
    /// first (the shipped layout), then falls back to the build
    /// output baked in at compile time (`SMQH_DEFAULT_LIB_DIR`).
    pub fn load_default() -> Result<Self, QtHostError> {
        const NAME: &str = "ScanMaster.Editor.QtHost.dll";

        if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                let candidate = exe_dir.join(NAME);
                if candidate.exists() {
                    return Self::load_from(candidate);
                }
            }
        }

        let dir = env!("SMQH_DEFAULT_LIB_DIR");
        Self::load_from(Path::new(dir).join(NAME))
    }

    /// Non-blocking. Drives the Qt event queue - call from a WM_TIMER
    /// or an idle hook on the UI thread.
    /// Lines the mouse wheel scrolls per notch in every editor (<= 0 keeps
    /// the Windows setting).
    pub fn set_wheel_scroll_lines(&self, lines: i32) {
        unsafe { (self.fns.set_wheel_lines)(lines) }
    }

    /// Colour scheme for every editor: 0 follow Windows, 1 light, 2 dark.
    pub fn set_color_scheme(&self, scheme: i32) {
        unsafe { (self.fns.set_color_scheme)(scheme) }
    }

    pub fn pump_events(&self) {
        unsafe { (self.fns.pump)() }
    }

    /// Call once at process exit, after every editor is dropped: stops Qt
    /// accessibility and runs pending deferred deletes while Qt is still alive.
    pub fn shutdown(&self) {
        unsafe { (self.fns.shutdown)() }
    }

    /// Create a new QTextEdit child of `parent_hwnd`.
    ///
    /// # Safety
    /// `parent_hwnd` must be a valid HWND owned by the calling thread.
    pub unsafe fn create_editor(
        &self,
        parent_hwnd: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Result<Editor, QtHostError> {
        let raw = (self.fns.create)(parent_hwnd, x, y, w, h);
        if raw.is_null() {
            return Err(QtHostError::EditorCreateFailed);
        }
        Ok(Editor { raw, host: self.clone() })
    }
}

/// Owned handle to a live QTextEdit. Drops the shim's underlying
/// widget on Drop.
pub struct Editor {
    raw: *mut SmqhEditor,
    host: QtHost,
}

impl Editor {
    /// HWND of the QTextEdit widget - suitable for SetWindowSubclass /
    /// WM_GETOBJECT interception (Week-1 spike gate 2).
    pub fn hwnd(&self) -> *mut c_void {
        unsafe { (self.host.fns.hwnd)(self.raw) }
    }

    pub fn set_plain_text(&self, text: &str) -> Result<(), QtHostError> {
        let mut utf16: Vec<u16> = text.encode_utf16().collect();
        utf16.push(0);
        let rc = unsafe { (self.host.fns.set_plain)(self.raw, utf16.as_ptr()) };
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    /// Seed the editor with rich HTML content (Qt parses subset).
    /// Used by the spike to create real heading blocks so NVDA has
    /// something to announce a heading level for.
    /// Replace the whole document, built offline and swapped in with one call.
    /// `U+FFFC` characters in `html` are replaced by `images`, in order.
    /// Inserts a whole document (HTML and images as for `load_html_document`)
    /// at the caret, as its own paragraphs; one undo step.
    pub fn insert_html_document_at_caret(&self, html: &str, images: &[LoadImage<'_>]) {
        let mut utf16: Vec<u16> = html.encode_utf16().collect();
        utf16.push(0);
        let alts: Vec<Option<Vec<u16>>> = images.iter().map(|i| i.alt.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect())).collect();
        let raw: Vec<RawImage> = images
            .iter()
            .zip(alts.iter())
            .map(|(i, a)| RawImage {
                bytes: i.bytes.as_ptr(),
                byte_count: i.bytes.len() as i32,
                alt: a.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                width: i.width,
                height: i.height,
            })
            .collect();
        unsafe { (self.host.fns.insert_html_doc)(self.raw, utf16.as_ptr(), raw.as_ptr(), raw.len() as i32) };
    }

    pub fn load_html_document(&self, html: &str, images: &[LoadImage<'_>]) -> Result<(), QtHostError> {
        let mut utf16: Vec<u16> = html.encode_utf16().collect();
        utf16.push(0);
        let alts: Vec<Option<Vec<u16>>> = images
            .iter()
            .map(|i| i.alt.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect()))
            .collect();
        let raw: Vec<RawImage> = images
            .iter()
            .zip(alts.iter())
            .map(|(i, a)| RawImage {
                bytes: i.bytes.as_ptr(),
                byte_count: i.bytes.len() as i32,
                alt: a.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                width: i.width,
                height: i.height,
            })
            .collect();
        let rc = unsafe {
            (self.host.fns.load_html_doc)(self.raw, utf16.as_ptr(), raw.as_ptr(), raw.len() as i32)
        };
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    /// Start building the document on a worker thread. `chunks` are complete HTML
    /// documents appended in order; images replace `U+FFFC` placeholders. Data is
    /// copied, so the arguments need not outlive the call.
    pub fn load_html_begin(&self, chunks: &[String], images: &[LoadImage<'_>]) -> Result<(), QtHostError> {
        let wide: Vec<Vec<u16>> = chunks
            .iter()
            .map(|c| c.encode_utf16().chain(std::iter::once(0)).collect())
            .collect();
        let ptrs: Vec<*const u16> = wide.iter().map(|v| v.as_ptr()).collect();
        let alts: Vec<Option<Vec<u16>>> = images
            .iter()
            .map(|i| i.alt.map(|a| a.encode_utf16().chain(std::iter::once(0)).collect()))
            .collect();
        let raw: Vec<RawImage> = images
            .iter()
            .zip(alts.iter())
            .map(|(i, a)| RawImage {
                bytes: i.bytes.as_ptr(),
                byte_count: i.bytes.len() as i32,
                alt: a.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                width: i.width,
                height: i.height,
            })
            .collect();
        let rc = unsafe {
            (self.host.fns.load_begin)(self.raw, ptrs.as_ptr(), ptrs.len() as i32, raw.as_ptr(), raw.len() as i32)
        };
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    /// `(state, percent)`: state 0 none, 1 running, 2 done, 3 failed/cancelled.
    pub fn load_html_poll(&self) -> (i32, i32) {
        let mut pct: i32 = 0;
        let state = unsafe { (self.host.fns.load_poll)(self.raw, &mut pct) };
        (state, pct)
    }

    /// Swap the finished document in. Call on the UI thread once poll reports 2.
    pub fn load_html_finish(&self) -> bool {
        unsafe { (self.host.fns.load_finish)(self.raw) == 0 }
    }

    pub fn load_html_cancel(&self) {
        unsafe { (self.host.fns.load_cancel)(self.raw) }
    }

    pub fn set_html(&self, html: &str) -> Result<(), QtHostError> {
        let mut utf16: Vec<u16> = html.encode_utf16().collect();
        utf16.push(0);
        let rc = unsafe { (self.host.fns.set_html)(self.raw, utf16.as_ptr()) };
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    pub fn plain_text(&self) -> String {
        let needed = unsafe { (self.host.fns.get_plain)(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let written =
            unsafe { (self.host.fns.get_plain)(self.raw, buf.as_mut_ptr(), cap as i32) };
        let written = written.max(0) as usize;
        String::from_utf16_lossy(&buf[..written])
    }

    /// The whole document as simple structural HTML for saving: headings,
    /// `data-style` named styles, alignment, lists, tables, inline
    /// formatting, images as `<img src="smqh-pos:N">` (fetch the bytes with
    /// [`Self::image_at`]`(N)`), page breaks as `<!--smqh-page-->`.
    pub fn structured_html(&self) -> String {
        let f = self.host.fns.get_structured_html;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), cap as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written])
    }

    /// Registers a key filter (see [`KeyFilter`]).
    ///
    /// # Safety
    /// `user_data` must stay valid for the editor's lifetime.
    pub unsafe fn set_key_filter(&self, cb: KeyFilter, user_data: *mut c_void) {
        (self.host.fns.set_key_filter)(self.raw, cb, user_data);
    }

    /// Language tag (e.g. "fr-FR") of the paragraphs the selection touches;
    /// empty clears it.
    /// Right-to-left (or left-to-right) for the paragraphs the selection touches.
    pub fn set_block_direction(&self, rtl: bool) {
        unsafe { (self.host.fns.set_block_direction)(self.raw, rtl as i32) };
    }

    pub fn set_block_language(&self, tag: &str) {
        let wide: Vec<u16> = tag.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { (self.host.fns.set_block_language)(self.raw, wide.as_ptr()) };
    }

    /// Reading highlights: background colour `0xRRGGBB` over each
    /// `(start, end, colour)` (drawn only). Empty clears them.
    pub fn set_highlights(&self, ranges: &[(i32, i32, i32)]) {
        let starts: Vec<i32> = ranges.iter().map(|r| r.0).collect();
        let ends: Vec<i32> = ranges.iter().map(|r| r.1).collect();
        let colors: Vec<i32> = ranges.iter().map(|r| r.2).collect();
        unsafe { (self.host.fns.set_highlights)(self.raw, starts.as_ptr(), ends.as_ptr(), colors.as_ptr(), ranges.len() as i32) };
    }

    /// Spelling marks: red wavy underlines over each `(start, end)` range
    /// (drawn only; the document is not changed). Empty clears them.
    pub fn set_marks(&self, ranges: &[(i32, i32)]) {
        let starts: Vec<i32> = ranges.iter().map(|r| r.0).collect();
        let ends: Vec<i32> = ranges.iter().map(|r| r.1).collect();
        unsafe { (self.host.fns.set_marks)(self.raw, starts.as_ptr(), ends.as_ptr(), ranges.len() as i32) };
    }

    /// Screen-reader announcement (a UIA notification). `assertive`
    /// interrupts current speech.
    pub fn announce(&self, text: &str, assertive: bool) {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { (self.host.fns.announce)(self.raw, wide.as_ptr(), assertive as i32) };
    }

    /// Lists, tables and images as `(start, kind, group)`: kind 1 = list
    /// item, 2 = table cell, 3 = image; `group` = which list/table.
    pub fn elements(&self) -> Vec<(i32, i32, i32)> {
        let f = self.host.fns.get_elements;
        let n = unsafe { f(self.raw, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0) };
        if n <= 0 {
            return Vec::new();
        }
        let cap = n as usize;
        let (mut s, mut k, mut g) = (vec![0i32; cap], vec![0i32; cap], vec![0i32; cap]);
        let got = unsafe { f(self.raw, s.as_mut_ptr(), k.as_mut_ptr(), g.as_mut_ptr(), cap as i32) }.clamp(0, cap as i32) as usize;
        (0..got).map(|i| (s[i], k[i], g[i])).collect()
    }

    pub fn set_geometry(&self, x: i32, y: i32, w: i32, h: i32) -> Result<(), QtHostError> {
        let rc = unsafe { (self.host.fns.set_geom)(self.raw, x, y, w, h) };
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    /// Register a Qt-thread callback. Caller owns `user_data` and must
    /// keep it alive for the editor's lifetime.
    ///
    /// # Safety
    /// The callback runs on the Qt thread (usually the UI thread).
    /// `user_data` must remain valid until the editor is dropped or
    /// the callback is cleared.
    pub unsafe fn set_event_callback(
        &self,
        cb: EventCallback,
        user_data: *mut c_void,
    ) -> Result<(), QtHostError> {
        let rc = (self.host.fns.set_cb)(self.raw, cb, user_data);
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }

    /// Read a substring of the document by character offsets.
    pub fn text_range(&self, start: i32, end: i32) -> String {
        let needed = unsafe { (self.host.fns.get_text_range)(self.raw, start, end, std::ptr::null_mut(), 0) };
        if needed <= 0 { return String::new(); }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let n = unsafe { (self.host.fns.get_text_range)(self.raw, start, end, buf.as_mut_ptr(), cap as i32) };
        let n = n.max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    /// Current selection as `(start, end)` character offsets.
    pub fn selection(&self) -> (i32, i32) {
        let mut s = 0i32;
        let mut e = 0i32;
        unsafe { (self.host.fns.get_sel)(self.raw, &mut s, &mut e); }
        (s, e)
    }

    pub fn set_selection(&self, start: i32, end: i32) {
        unsafe { (self.host.fns.set_sel)(self.raw, start, end); }
    }

    pub fn document_length(&self) -> i32 {
        unsafe { (self.host.fns.doc_len)(self.raw) }
    }

    pub fn insert_at_caret(&self, text: &str) {
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.insert_caret)(self.raw, u.as_ptr()); }
    }

    /// Inserts HTML (headings, lists, tables) as new paragraphs after the
    /// paragraph holding the cursor.
    pub fn insert_html_after_block(&self, html: &str) {
        let mut u: Vec<u16> = html.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.insert_html_after_block)(self.raw, u.as_ptr()); }
    }

    /// Where the last context menu was asked for (physical screen pixels).
    pub fn context_menu_point(&self) -> (i32, i32) {
        let (mut x, mut y) = (0, 0);
        unsafe { (self.host.fns.context_menu_point)(self.raw, &mut x, &mut y); }
        (x, y)
    }

    pub fn replace_range(&self, start: i32, end: i32, text: &str) {
        let mut u: Vec<u16> = text.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.replace_range)(self.raw, start, end, u.as_ptr()); }
    }

    pub fn set_bold(&self, on: bool)      { unsafe { (self.host.fns.set_bold)(self.raw, on as i32); } }
    pub fn set_italic(&self, on: bool)    { unsafe { (self.host.fns.set_italic)(self.raw, on as i32); } }
    pub fn set_underline(&self, on: bool) { unsafe { (self.host.fns.set_underline)(self.raw, on as i32); } }

    /// Set the current paragraph's heading level (1..=6, or 0 to
    /// clear). Also applies a matching bold/size character format
    /// so NVDA-visible attributes agree with the announced style.
    pub fn set_heading_level(&self, level: i32) {
        unsafe { (self.host.fns.set_heading)(self.raw, level); }
    }

    /// Query the selection's bold/italic/underline state. Each field
    /// is `Some(true|false)` or `None` when the selection mixes
    /// values for that attribute.
    pub fn bilu_formatting(&self) -> (Option<bool>, Option<bool>, Option<bool>) {
        let (mut b, mut i, mut u) = (-1i32, -1i32, -1i32);
        unsafe { (self.host.fns.get_bilu)(self.raw, &mut b, &mut i, &mut u); }
        let tri = |v: i32| match v { 0 => Some(false), 1 => Some(true), _ => None };
        (tri(b), tri(i), tri(u))
    }

    /// Move focus into the widget.
    pub fn focus(&self) { unsafe { (self.host.fns.focus)(self.raw); } }

    pub fn is_dirty(&self) -> bool { unsafe { (self.host.fns.is_dirty)(self.raw) != 0 } }
    pub fn mark_dirty(&self)       { unsafe { (self.host.fns.mark_dirty)(self.raw); } }
    pub fn mark_clean(&self)       { unsafe { (self.host.fns.mark_clean)(self.raw); } }

    /// Apply font family / size / color across the entire document.
    /// Pass empty string for `family` to leave family unchanged;
    /// pass `None` for size / color to leave those unchanged.
    pub fn set_whole_document_font_and_color(
        &self,
        family: &str,
        points: Option<f64>,
        fore_rgb: Option<i32>,
    ) {
        let mut u: Vec<u16> = family.encode_utf16().collect();
        u.push(0);
        let ptr = if family.is_empty() { std::ptr::null() } else { u.as_ptr() };
        unsafe {
            (self.host.fns.set_whole_doc_font_and_color)(
                self.raw,
                ptr,
                points.unwrap_or(0.0),
                fore_rgb.unwrap_or(-1),
            );
        }
    }

    /// Zoom as percent (25..400; other values are clamped).
    pub fn set_zoom_percent(&self, percent: i32) {
        unsafe { (self.host.fns.set_zoom_percent)(self.raw, percent); }
    }

    /// Widget background color (0x00RRGGBB, or `None` for system default).
    pub fn set_background_color(&self, rgb: Option<i32>) {
        unsafe { (self.host.fns.set_background_color)(self.raw, rgb.unwrap_or(-1)); }
    }

    /// Insert an image at the current caret. `alt_text` is applied
    /// via QTextFormat::ImageAltText so NVDA's image announcement
    /// speaks it. `width`/`height` of `None` use the image's natural
    /// dimensions. Silently no-ops if the bytes aren't a decodable
    /// image format.
    pub fn insert_image_at_caret(
        &self,
        bytes: &[u8],
        alt_text: Option<&str>,
        width: Option<i32>,
        height: Option<i32>,
    ) {
        let alt_utf16: Option<Vec<u16>> = alt_text.map(|s| {
            let mut u: Vec<u16> = s.encode_utf16().collect();
            u.push(0);
            u
        });
        let alt_ptr = alt_utf16.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());
        unsafe {
            (self.host.fns.insert_image_at_caret)(
                self.raw,
                bytes.as_ptr(),
                bytes.len() as i32,
                alt_ptr,
                width.unwrap_or(0),
                height.unwrap_or(0),
            );
        }
    }

    /// Look up the image fragment at a character position. Returns
    /// (bytes, alt_text) or None if there is no image there. Uses the
    /// same two-pass sizing pattern as `paragraph_style_ranges`.
    pub fn image_at(&self, position: i32) -> Option<(Vec<u8>, Option<String>)> {
        let mut bytes_needed: i32 = 0;
        let mut alt_needed: i32 = 0;
        let hit = unsafe {
            (self.host.fns.get_image_at)(
                self.raw, position,
                std::ptr::null_mut(), 0, &mut bytes_needed,
                std::ptr::null_mut(), 0, &mut alt_needed,
            )
        };
        if hit == 0 {
            return None;
        }
        let mut bytes: Vec<u8> = vec![0u8; bytes_needed.max(0) as usize];
        // +1 for the terminator we ask the shim to write.
        let mut alt_buf: Vec<u16> = vec![0u16; (alt_needed.max(0) + 1) as usize];
        let mut _b2 = 0i32;
        let mut _a2 = 0i32;
        unsafe {
            (self.host.fns.get_image_at)(
                self.raw, position,
                bytes.as_mut_ptr(), bytes.len() as i32, &mut _b2,
                alt_buf.as_mut_ptr(), alt_buf.len() as i32, &mut _a2,
            );
        }
        // Strip the trailing NUL from the alt buffer before decoding.
        let alt_len = alt_buf.iter().position(|&c| c == 0).unwrap_or(alt_buf.len());
        let alt = if alt_len == 0 {
            None
        } else {
            Some(String::from_utf16_lossy(&alt_buf[..alt_len]))
        };
        Some((bytes, alt))
    }

    /// Set alt text on the image at `position`. Pass an empty string
    /// to clear the alt. Returns true if an image was found and updated.
    pub fn set_image_alt_text_at(&self, position: i32, alt_text: &str) -> bool {
        let mut u: Vec<u16> = alt_text.encode_utf16().collect();
        u.push(0);
        let rc = unsafe {
            (self.host.fns.set_image_alt_text_at)(self.raw, position, u.as_ptr())
        };
        rc != 0
    }

    /// Walk every paragraph in the document. Returns
    /// `(start, end, style_name)` triples; style is "Heading N" for
    /// heading blocks, the block's named style if one is set, or
    /// "Normal" otherwise.
    pub fn paragraph_style_ranges(&self) -> Vec<(i32, i32, String)> {
        // First: sizing query.
        let mut names_needed = 0i32;
        let count = unsafe {
            (self.host.fns.get_paragraph_style_ranges)(
                self.raw,
                std::ptr::null_mut(), std::ptr::null_mut(), 0,
                std::ptr::null_mut(), 0,
                &mut names_needed,
            )
        };
        if count <= 0 { return Vec::new(); }
        let mut starts = vec![0i32; count as usize];
        let mut ends   = vec![0i32; count as usize];
        let names_cap = names_needed.max(1) as usize;
        let mut names_buf: Vec<u16> = vec![0; names_cap];
        let mut names_needed_2 = 0i32;
        let written = unsafe {
            (self.host.fns.get_paragraph_style_ranges)(
                self.raw,
                starts.as_mut_ptr(), ends.as_mut_ptr(), count,
                names_buf.as_mut_ptr(), names_cap as i32,
                &mut names_needed_2,
            )
        };
        if written != count { return Vec::new(); }
        let mut out = Vec::with_capacity(count as usize);
        let mut off = 0usize;
        for i in 0..count as usize {
            let end_nul = names_buf[off..].iter().position(|&c| c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&names_buf[off..off + end_nul]);
            out.push((starts[i], ends[i], name));
            off += end_nul + 1;
        }
        out
    }

    /// The paragraphs that carry a language tag, as `(start, end, tag)` (e.g. `"fr-FR"`). Empty when none do, and
    /// when the shim is an older one without the function (`has_paragraph_languages` says which).
    pub fn paragraph_languages(&self) -> Vec<(i32, i32, String)> {
        let Some(get) = self.host.fns.get_paragraph_languages else { return Vec::new() };
        let mut needed = 0i32;
        let count = unsafe { get(self.raw, std::ptr::null_mut(), std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut needed) };
        if count <= 0 {
            return Vec::new();
        }
        let mut starts = vec![0i32; count as usize];
        let mut ends = vec![0i32; count as usize];
        let cap = needed.max(1) as usize;
        let mut tags: Vec<u16> = vec![0; cap];
        let mut needed_2 = 0i32;
        let written = unsafe { get(self.raw, starts.as_mut_ptr(), ends.as_mut_ptr(), count, tags.as_mut_ptr(), cap as i32, &mut needed_2) };
        if written != count {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count as usize);
        let mut at = 0usize;
        for i in 0..count as usize {
            let len = tags[at..].iter().position(|&c| c == 0).unwrap_or(0);
            out.push((starts[i], ends[i], String::from_utf16_lossy(&tags[at..at + len])));
            at += len + 1;
        }
        out
    }

    /// Whether the loaded shim can report paragraph languages.
    pub fn has_paragraph_languages(&self) -> bool {
        self.host.fns.get_paragraph_languages.is_some()
    }

    /// Named style ("Body Text", "Quote", etc.). Empty string clears.
    /// NVDA+F reads this back via UIA_StyleNameAttributeId.
    pub fn set_paragraph_style_name(&self, name: &str) {
        let mut u: Vec<u16> = name.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_paragraph_style_name)(self.raw, u.as_ptr()); }
    }

    /// 0 = none (remove any list), 1 = bullet, 2 = numbered decimal,
    /// 3 = lowercase letter, 4 = uppercase letter.
    pub fn set_list_type(&self, list_type: i32) { unsafe { (self.host.fns.set_list_type)(self.raw, list_type); } }

    pub fn set_left_indent_twips(&self, twips: i32)  { unsafe { (self.host.fns.set_left_indent)(self.raw, twips); } }
    pub fn set_space_before_twips(&self, twips: i32) { unsafe { (self.host.fns.set_space_before)(self.raw, twips); } }
    pub fn set_space_after_twips(&self, twips: i32)  { unsafe { (self.host.fns.set_space_after)(self.raw, twips); } }

    pub fn set_read_only(&self, on: bool) { unsafe { (self.host.fns.set_read_only)(self.raw, on as i32); } }
    pub fn is_read_only(&self) -> bool   { unsafe { (self.host.fns.is_read_only)(self.raw) != 0 } }

    pub fn selected_text(&self) -> String {
        let needed = unsafe { (self.host.fns.get_selected_text)(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 { return String::new(); }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let n = unsafe { (self.host.fns.get_selected_text)(self.raw, buf.as_mut_ptr(), cap as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    pub fn undo(&self)       { unsafe { (self.host.fns.undo)(self.raw); } }
    pub fn redo(&self)       { unsafe { (self.host.fns.redo)(self.raw); } }
    pub fn cut(&self)        { unsafe { (self.host.fns.cut)(self.raw); } }
    /// Deletes as the editing key does: 0 Delete, 1 Backspace, 2 Ctrl+Delete, 3 Ctrl+Backspace.
    pub fn delete_action(&self, action: i32) { unsafe { (self.host.fns.delete_action)(self.raw, action); } }

    /// Puts a character (inline) style on the selection; `None` removes it.
    /// With no selection, text typed next takes it.
    pub fn set_char_style(&self, name: Option<&str>) {
        let mut u: Vec<u16> = name.unwrap_or("").encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_char_style)(self.raw, u.as_ptr()); }
    }

    /// Puts character styles on many stretches at once - one undo step, caret and selection
    /// untouched. `spans` are (start, end, style) in UTF-16 positions; `None` takes the style off.
    /// Returns how many stretches were changed.
    pub fn apply_char_styles(&self, spans: &[(i32, i32, Option<String>)]) -> i32 {
        let mut spec = String::new();
        for (start, end, name) in spans {
            // A name with a tab or line break would break the format; none is a real style name.
            let name = name.as_deref().unwrap_or("").replace(['\t', '\n', '\r'], " ");
            spec.push_str(&format!("{start}\t{end}\t{name}\n"));
        }
        let mut u: Vec<u16> = spec.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.apply_char_styles)(self.raw, u.as_ptr()) }
    }

    /// Every stretch of text in a character style: (start, end, name), in
    /// UTF-16 positions.
    pub fn char_style_ranges(&self) -> Vec<(i32, i32, String)> {
        let f = self.host.fns.get_char_style_ranges;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let start = parts.next()?.parse().ok()?;
                let end = parts.next()?.parse().ok()?;
                Some((start, end, parts.next()?.to_string()))
            })
            .collect()
    }

    /// The character style of the character at `position` (empty if none).
    pub fn char_style_at(&self, position: i32) -> String {
        let f = self.host.fns.get_char_style_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }
    /// Puts comment `id` on the selection; `None` takes comments off it.
    /// Puts bookmark `name` on the selection; `None` takes bookmarks off it.
    pub fn set_bookmark(&self, name: Option<&str>) {
        let mut u: Vec<u16> = name.unwrap_or("").encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_bookmark)(self.raw, u.as_ptr()); }
    }

    /// Every bookmarked stretch of text: (start, end, name).
    pub fn bookmark_ranges(&self) -> Vec<(i32, i32, String)> {
        let f = self.host.fns.get_bookmark_ranges;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let start = parts.next()?.parse().ok()?;
                let end = parts.next()?.parse().ok()?;
                Some((start, end, parts.next()?.to_string()))
            })
            .collect()
    }

    /// The table cell at `position`: "row\tcolumn\trows\tcolumns\t
    /// headerRows\theaderText\tcellText", empty outside a table.
    pub fn table_cell_at(&self, position: i32) -> String {
        let f = self.host.fns.get_table_cell_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }

    /// Tab / Shift+Tab in a table: the cursor to the next / previous cell
    /// (a new row after the last). False if it didn't move.
    pub fn move_to_cell(&self, forward: bool) -> bool {
        unsafe { (self.host.fns.move_to_cell)(self.raw, i32::from(forward)) != 0 }
    }

    /// Ctrl+Alt+arrow in a table: to the cell left (1), right (2), above
    /// (3) or below (4). False at the table's edge.
    pub fn move_cell(&self, direction: i32) -> bool {
        unsafe { (self.host.fns.move_cell)(self.raw, direction) != 0 }
    }

    /// Rows above (1) / below (2) or columns left (3) / right (4) of the
    /// cursor in a table, in one undo step. How many went in; 0 outside a
    /// table, -1 if read-only.
    pub fn table_command(&self, place: i32) -> i32 {
        unsafe { (self.host.fns.table_command)(self.raw, place) }
    }

    /// Table Properties of the table the cursor is in (see
    /// `smqh_editor_set_table_properties`); `header_rows` -1 leaves them.
    pub fn set_table_properties(&self, title: &str, description: &str, first_column: bool, header_rows: i32, alignment: i32, borders: i32) -> i32 {
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
        let (t, d) = (wide(title), wide(description));
        unsafe { (self.host.fns.set_table_properties)(self.raw, t.as_ptr(), d.as_ptr(), i32::from(first_column), header_rows, alignment, borders) }
    }

    /// A table command that takes two numbers (see `smqh_editor_table_action`).
    pub fn table_action(&self, place: i32, a: i32, b: i32) -> i32 {
        unsafe { (self.host.fns.table_action)(self.raw, place, a, b) }
    }

    /// The formatting at `position` and of its paragraph, as "key=value"
    /// lines (see `smqh_editor_get_format_at`).
    pub fn format_at(&self, position: i32) -> String {
        let f = self.host.fns.get_format_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }

    pub fn set_comment(&self, id: Option<&str>) {
        let mut u: Vec<u16> = id.unwrap_or("").encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_comment)(self.raw, u.as_ptr()); }
    }

    /// Every stretch of commented text: (start, end, comment id).
    pub fn comment_ranges(&self) -> Vec<(i32, i32, String)> {
        let f = self.host.fns.get_comment_ranges;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let start = parts.next()?.parse().ok()?;
                let end = parts.next()?.parse().ok()?;
                Some((start, end, parts.next()?.to_string()))
            })
            .collect()
    }

    /// The id of the comment on the character at `position` (empty if none).
    pub fn comment_at(&self, position: i32) -> String {
        let f = self.host.fns.get_comment_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }

    /// Lays the document out for pages of `width_px` x `height_px` device
    /// pixels at `dpi_x` x `dpi_y` and returns the page count (0 if it can't).
    pub fn print_begin(&self, dpi_x: i32, dpi_y: i32, width_px: i32, height_px: i32) -> i32 {
        unsafe { (self.host.fns.print_begin)(self.raw, dpi_x, dpi_y, width_px, height_px) }
    }

    /// The document page (between page breaks) printed page `page` is in.
    pub fn print_page_dom(&self, page: i32) -> i32 {
        unsafe { (self.host.fns.print_page_dom)(self.raw, page) }
    }

    /// Draws rows `[src_y, src_y + src_h)` of printed page `page`, scaled to
    /// `out_w` x `out_h`, into `bgra` (`out_w * out_h * 4` bytes).
    pub fn print_render(&self, page: i32, src_y: i32, src_h: i32, out_w: i32, out_h: i32, bgra: &mut [u8]) -> bool {
        if out_w <= 0 || out_h <= 0 || bgra.len() < out_w as usize * out_h as usize * 4 {
            return false;
        }
        unsafe { (self.host.fns.print_render)(self.raw, page, src_y, src_h, out_w, out_h, bgra.as_mut_ptr()) != 0 }
    }

    /// Releases the print layout.
    pub fn print_end(&self) {
        unsafe { (self.host.fns.print_end)(self.raw) }
    }

    /// Puts a hyperlink to `url` on the selection; `None` takes it off.
    pub fn set_link(&self, url: Option<&str>) {
        let mut u: Vec<u16> = url.unwrap_or("").encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_link)(self.raw, u.as_ptr()); }
    }

    /// Replaces the selection with `text` as a hyperlink to `url`.
    pub fn insert_link(&self, url: &str, text: &str) {
        let mut u: Vec<u16> = url.encode_utf16().collect();
        u.push(0);
        let mut t: Vec<u16> = text.encode_utf16().collect();
        t.push(0);
        unsafe { (self.host.fns.insert_link)(self.raw, u.as_ptr(), t.as_ptr()); }
    }

    /// Every hyperlink: (start, end, address).
    pub fn link_ranges(&self) -> Vec<(i32, i32, String)> {
        let f = self.host.fns.get_link_ranges;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '\t');
                let start = parts.next()?.parse().ok()?;
                let end = parts.next()?.parse().ok()?;
                Some((start, end, parts.next()?.to_string()))
            })
            .collect()
    }

    /// The address of the hyperlink on the character at `position` (empty if none).
    pub fn link_at(&self, position: i32) -> String {
        let f = self.host.fns.get_link_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }

    /// Every equation (text carrying MathML): (start, end) in UTF-16 positions.
    pub fn math_ranges(&self) -> Vec<(i32, i32)> {
        let f = self.host.fns.get_math_ranges;
        let needed = unsafe { f(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return Vec::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
            .lines()
            .filter_map(|line| {
                let (s, e) = line.split_once('\t')?;
                Some((s.parse().ok()?, e.parse().ok()?))
            })
            .collect()
    }

    /// The MathML of the equation the character at `position` is in (empty
    /// if none).
    pub fn math_at(&self, position: i32) -> String {
        let f = self.host.fns.get_math_at;
        let needed = unsafe { f(self.raw, position, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return String::new();
        }
        let mut buf: Vec<u16> = vec![0; needed as usize + 1];
        let written = unsafe { f(self.raw, position, buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..written.min(buf.len())])
    }

    /// Replaces the selection with an equation: `text`, its readable form,
    /// carrying `mathml`.
    pub fn insert_math(&self, mathml: &str, text: &str) {
        let mut m: Vec<u16> = mathml.encode_utf16().collect();
        m.push(0);
        let mut t: Vec<u16> = text.encode_utf16().collect();
        t.push(0);
        unsafe { (self.host.fns.insert_math)(self.raw, m.as_ptr(), t.as_ptr()); }
    }

    /// A picture (SVG) of an equation, to draw it typeset over its readable text (trial).
    pub fn set_equation_picture(&self, mathml: &str, svg: &str) {
        let mut m: Vec<u16> = mathml.encode_utf16().collect();
        m.push(0);
        let mut s: Vec<u16> = svg.encode_utf16().collect();
        s.push(0);
        unsafe { (self.host.fns.set_equation_picture)(self.raw, m.as_ptr(), s.as_ptr()); }
    }

    /// The file the editor writes when the caret is in, or has just left, an equation (for a screen reader add-on).
    pub fn set_equation_wire(&self, path: &str) {
        let mut p: Vec<u16> = path.encode_utf16().collect();
        p.push(0);
        unsafe { (self.host.fns.set_equation_wire)(self.raw, p.as_ptr()); }
    }

    pub fn copy(&self)       { unsafe { (self.host.fns.copy)(self.raw); } }
    pub fn paste(&self)      { unsafe { (self.host.fns.paste)(self.raw); } }
    pub fn select_all(&self) { unsafe { (self.host.fns.select_all)(self.raw); } }
    pub fn can_undo(&self) -> bool { unsafe { (self.host.fns.can_undo)(self.raw) != 0 } }
    pub fn can_redo(&self) -> bool { unsafe { (self.host.fns.can_redo)(self.raw) != 0 } }

    pub fn set_superscript(&self, on: bool)   { unsafe { (self.host.fns.set_super)(self.raw, on as i32); } }
    pub fn set_subscript(&self, on: bool)     { unsafe { (self.host.fns.set_sub)(self.raw, on as i32); } }
    pub fn set_strikethrough(&self, on: bool) { unsafe { (self.host.fns.set_strike)(self.raw, on as i32); } }

    pub fn set_font_family(&self, family: &str) {
        let mut u: Vec<u16> = family.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_font_family)(self.raw, u.as_ptr()); }
    }
    pub fn set_font_size(&self, points: f64) {
        unsafe { (self.host.fns.set_font_size)(self.raw, points); }
    }
    pub fn font_family(&self) -> String {
        let needed = unsafe { (self.host.fns.get_font_family)(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 { return String::new(); }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let n = unsafe { (self.host.fns.get_font_family)(self.raw, buf.as_mut_ptr(), cap as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
    pub fn font_size(&self) -> f64 {
        unsafe { (self.host.fns.get_font_size)(self.raw) }
    }
    pub fn set_alignment(&self, alignment: &str) {
        let mut u: Vec<u16> = alignment.encode_utf16().collect();
        u.push(0);
        unsafe { (self.host.fns.set_alignment)(self.raw, u.as_ptr()); }
    }
    pub fn alignment(&self) -> String {
        let needed = unsafe { (self.host.fns.get_alignment)(self.raw, std::ptr::null_mut(), 0) };
        if needed <= 0 { return "left".to_string(); }
        let cap = (needed + 1) as usize;
        let mut buf: Vec<u16> = vec![0; cap];
        let n = unsafe { (self.host.fns.get_alignment)(self.raw, buf.as_mut_ptr(), cap as i32) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// Foreground color as 0x00RRGGBB.
    pub fn set_foreground_color(&self, rgb: i32) { unsafe { (self.host.fns.set_fg)(self.raw, rgb); } }
    /// Highlight color as 0x00RRGGBB, or `None` to clear.
    pub fn set_highlight_color(&self, rgb: Option<i32>) {
        unsafe { (self.host.fns.set_hl)(self.raw, rgb.unwrap_or(-1)); }
    }
    pub fn foreground_color(&self) -> i32 { unsafe { (self.host.fns.get_fg)(self.raw) } }
    pub fn highlight_color(&self) -> Option<i32> {
        let v = unsafe { (self.host.fns.get_hl)(self.raw) };
        if v < 0 { None } else { Some(v) }
    }

    /// (super, sub, strike) tri-state view of the selection.
    pub fn super_sub_strike(&self) -> (Option<bool>, Option<bool>, Option<bool>) {
        let (mut s, mut b, mut k) = (-1i32, -1i32, -1i32);
        unsafe { (self.host.fns.get_ss_strike)(self.raw, &mut s, &mut b, &mut k); }
        let tri = |v: i32| match v { 0 => Some(false), 1 => Some(true), _ => None };
        (tri(s), tri(b), tri(k))
    }

    /// Install a WM_GETOBJECT filter that runs inside Qt's native
    /// event dispatcher for THIS editor's HWNDs (widget + descendants).
    /// The callback runs on the UI thread and can supply a UIA
    /// provider LRESULT.
    ///
    /// # Safety
    /// `user_data` must remain valid until the editor is dropped or
    /// the filter is cleared with `None`.
    pub unsafe fn install_uia_filter(
        &self,
        cb: Option<UiaFilterCallback>,
        user_data: *mut c_void,
    ) -> Result<(), QtHostError> {
        let rc = (self.host.fns.install_uia_filter)(self.raw, cb, user_data);
        match rc {
            0 => Ok(()),
            other => Err(QtHostError::StatusError(other)),
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { (self.host.fns.destroy)(self.raw) };
            self.raw = std::ptr::null_mut();
        }
    }
}

// SmqhEditor is opaque; the shim's own thread-affinity rules apply.
// Marking !Send/!Sync (default for raw ptr) is correct.

// silence unused warnings from generics we haven't wired yet
#[allow(dead_code)]
fn _touch_ints(_a: c_uint) {}
