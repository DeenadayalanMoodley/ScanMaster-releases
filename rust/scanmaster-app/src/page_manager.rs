//! Page manager — coordinates page navigation, heading navigation, and
//! page management for the continuous editor model.
//!
//! The Rust app uses a **continuous editor model**: the entire document
//! lives in one editor widget (RichEdit today, Qt QTextEdit in the
//! Phase D/E port), with page breaks tracked as character offsets via
//! `EditorBackend::page_boundary_offsets` - which itself derives them
//! from a plain-text scan for form-feed (U+000C) characters. "Pages"
//! are the segments between consecutive page-break offsets. Page
//! navigation means moving the caret to the appropriate page-break
//! offset.
//!
//! Every function here takes `&dyn EditorBackend` so both backends
//! answer the same way; callers wrap their RichEdit bridge in
//! `RichEditAdapter` before calling.
//!
//! This is a direct port of the C# `MainWindow.xaml.cs` page-related
//! methods (`GoToPage`, `NavigateByHeadingLevel`, `PageInsertAfter`,
//! `PageDelete`, `PageMove`, etc.), adapted for the continuous model.

use crate::editor_backend::{EditorBackend, SelectionRange};
use crate::richedit_bridge::PAGE_BREAK_CHAR;

// -----------------------------------------------------------------------
// Page state
// -----------------------------------------------------------------------

/// Get the number of pages in the current document. Pages are delimited
/// by page-break offsets tracked by the editor.
pub(crate) fn page_count(editor: &dyn EditorBackend) -> i32 {
    let offsets = editor.page_boundary_offsets();
    // offsets = [0, break1, break2, ..., doc_length]
    // number of pages = offsets.len() - 1
    (offsets.len() as i32).max(1) - 1
}

/// Get the current page index (0-based) based on the caret position.
pub(crate) fn current_page_index(editor: &dyn EditorBackend) -> i32 {
    let caret = editor.selection().start;
    let offsets = editor.page_boundary_offsets();
    let mut page = 0i32;
    for (i, &offset) in offsets.iter().enumerate() {
        if caret >= offset {
            page = i as i32;
        } else {
            break;
        }
    }
    page.min(offsets.len() as i32 - 2).max(0)
}

/// Navigate to a specific page (0-based). Moves the caret to the start
/// of the page. Direct port of C# `GoToPage`.
pub(crate) fn go_to_page(editor: &dyn EditorBackend, index: i32) {
    let count = page_count(editor);
    let clamped = index.clamp(0, count - 1);
    let offsets = editor.page_boundary_offsets();
    if let Some(&offset) = offsets.get(clamped as usize) {
        editor.set_selection(SelectionRange { start: offset, end: offset });
        editor.focus();
    }
}

/// Navigate to the next/previous/first/last page.
pub(crate) fn go_to_page_relative(editor: &dyn EditorBackend, direction: PageDirection) {
    let cur = current_page_index(editor);
    let count = page_count(editor);
    let target = match direction {
        PageDirection::Next => (cur + 1).min(count - 1),
        PageDirection::Prev => (cur - 1).max(0),
        PageDirection::First => 0,
        PageDirection::Last => count - 1,
    };
    go_to_page(editor, target);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PageDirection {
    Next,
    Prev,
    First,
    Last,
}

// -----------------------------------------------------------------------
// Heading navigation — direct port of C# `NavigateByHeadingLevel`
// -----------------------------------------------------------------------

/// Navigate to the next/previous heading of the given level (1-6).
/// Scans the document's paragraph style ranges for headings.
pub(crate) fn navigate_by_heading(editor: &dyn EditorBackend, level: i32, forward: bool) {
    let ranges = editor.paragraph_style_ranges();
    let caret = editor.selection().start;

    let target_style = format!("Heading {level}");

    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && *style == target_style)
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && *style == target_style)
    };

    if let Some((start, end, _)) = target {
        editor.set_selection(SelectionRange { start: *start, end: *end });
        editor.focus();
    }
}

/// Browse Mode (View > Browse Mode) - navigate to the next/previous page
/// containing a block of the given kind (table/list/quote/image). Direct
/// port of C#'s `NavigateByBlockKind`, page-granularity only, matching
/// C#'s own actual behavior for these 4 keys (not a limitation introduced
/// by this port - C#'s `NavigateByHeadingLevel` is page-granularity too,
/// only working around WPF's separate-rendered-page-panel model; this
/// port's headings use `navigate_by_heading` above instead, which is
/// genuinely more precise since there's one continuous control to place a
/// caret in directly).
///
/// Deliberately re-extracts the document fresh on every call via
/// `extract_document()` rather than trusting the active tab's cached
/// `DocumentTab.document` snapshot (which is only refreshed at Save/
/// Header-Footer-edit/scan-attach elsewhere in this codebase) - C#'s own
/// `model.Dom.Pages` is a live-synced DOM by construction (ProseMirror),
/// this port's continuous-editor model has no equivalent, so a stale
/// cached snapshot here would be a real, silent staleness bug (Browse Mode
/// navigating to a page that no longer has the table/list/quote/image the
/// user just typed).
///
/// Returns the target page index (0-based) on a match, `None` if there's
/// no more matching page in that direction.
pub(crate) fn navigate_by_block_kind(
    editor: &dyn EditorBackend,
    kind: scanmaster_core::dom::BlockType,
    forward: bool,
) -> Option<i32> {
    let (document, _) = editor.extract_document();
    let pages = &document.pages;
    if pages.is_empty() {
        return None;
    }
    let cur = current_page_index(editor);
    let has_kind = |page: &scanmaster_core::dom::Page| {
        page.blocks.iter().any(|b| b.block_kind == kind)
    };

    let target = if forward {
        ((cur + 1)..pages.len() as i32).find(|&pi| has_kind(&pages[pi as usize]))
    } else {
        (0..cur).rev().find(|&pi| has_kind(&pages[pi as usize]))
    };

    if let Some(target) = target {
        go_to_page(editor, target);
    }
    target
}

/// Navigate to the next/previous heading of any level (1-6).
pub(crate) fn navigate_by_any_heading(editor: &dyn EditorBackend, forward: bool) {
    let ranges = editor.paragraph_style_ranges();
    let caret = editor.selection().start;

    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && style.starts_with("Heading"))
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && style.starts_with("Heading"))
    };

    if let Some((start, end, _)) = target {
        editor.set_selection(SelectionRange { start: *start, end: *end });
        editor.focus();
    }
}

// -----------------------------------------------------------------------
// Page management — direct port of C# PageInsertAfter/PageDelete/etc.
// In the continuous model, page management means inserting/removing
// page breaks at the caret position.
// -----------------------------------------------------------------------

/// Insert a page break after the current page (at the end of the current
/// page's content). Direct port of C# `PageInsertAfter`.
pub(crate) fn insert_page_after(editor: &dyn EditorBackend) {
    let offsets = editor.page_boundary_offsets();
    let cur = current_page_index(editor);
    let insert_pos = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    editor.set_selection(SelectionRange { start: insert_pos, end: insert_pos });
    editor.insert_page_break_at_caret();
}

/// Insert a page break before the current page (at the start of the
/// current page). Direct port of C# `PageInsertBefore`.
pub(crate) fn insert_page_before(editor: &dyn EditorBackend) {
    let offsets = editor.page_boundary_offsets();
    let cur = current_page_index(editor);
    let insert_pos = offsets.get(cur as usize).copied().unwrap_or(0);
    editor.set_selection(SelectionRange { start: insert_pos, end: insert_pos });
    editor.insert_page_break_at_caret();
}

/// Copy the current page's content and insert it as a new page after.
/// Direct port of C# `PageCopy`.
pub(crate) fn copy_page(editor: &dyn EditorBackend) {
    let offsets = editor.page_boundary_offsets();
    let cur = current_page_index(editor);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    let content = editor.text_range(SelectionRange { start, end });
    let insert_pos = end;
    editor.set_selection(SelectionRange { start: insert_pos, end: insert_pos });
    editor.insert_page_break_at_caret();
    editor.insert_at_caret(&content);
}

/// Delete the current page. Direct port of C# `PageDelete`.
pub(crate) fn delete_page(editor: &dyn EditorBackend) {
    let count = page_count(editor);
    if count <= 1 {
        let len = editor.document_length();
        editor.replace_range(SelectionRange { start: 0, end: len }, "");
        return;
    }
    let offsets = editor.page_boundary_offsets();
    let cur = current_page_index(editor);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    let delete_end = if cur < count - 1 { end + 1 } else { end };
    editor.replace_range(SelectionRange { start, end: delete_end }, "");
}

/// Move the current page up or down. Direct port of C# `PageMove`.
///
/// Real bug fixed here (found live via the Reorder Pages dialog - the
/// listbox order changed but the real document never did): page
/// boundaries use a LEADING page-break marker - `page_boundary_offsets`
/// returns `offsets[i]` as the position of the `\f` character that STARTS
/// page `i`, for every page except page 0 (which has no marker before it,
/// there being no prior page to break from). A page's own range therefore
/// looks like `[\f]content` for every page but the first, which is just
/// `content`. A naive whole-range content swap silently drags each page's
/// leading marker along with it into the wrong slot - the marker needs to
/// track the DESTINATION slot's index (present unless landing at page 0),
/// not the source page's original marker.
pub(crate) fn move_page(editor: &dyn EditorBackend, up: bool) {
    let count = page_count(editor);
    if count <= 1 { return; }
    let cur = current_page_index(editor);
    let offsets = editor.page_boundary_offsets();

    if up && cur == 0 { return; }
    if !up && cur == count - 1 { return; }

    let swap_idx = if up { cur - 1 } else { cur + 1 };
    let (p_idx, q_idx) = if cur < swap_idx { (cur, swap_idx) } else { (swap_idx, cur) };

    let p_start = offsets.get(p_idx as usize).copied().unwrap_or(0);
    let p_end = offsets.get((p_idx + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    let q_start = offsets.get(q_idx as usize).copied().unwrap_or(0);
    let q_end = offsets.get((q_idx + 1) as usize).copied().unwrap_or_else(|| editor.document_length());

    let p_content = if p_idx == 0 {
        editor.text_range(SelectionRange { start: p_start, end: p_end })
    } else {
        editor.text_range(SelectionRange { start: p_start + 1, end: p_end })
    };
    let q_content = editor.text_range(SelectionRange { start: q_start + 1, end: q_end });

    let new_p_slot = if p_idx == 0 { q_content } else { format!("{PAGE_BREAK_CHAR}{q_content}") };
    let new_q_slot = format!("{PAGE_BREAK_CHAR}{p_content}");

    editor.replace_range(SelectionRange { start: q_start, end: q_end }, &new_q_slot);
    editor.replace_range(SelectionRange { start: p_start, end: p_end }, &new_p_slot);

    go_to_page(editor, swap_idx);
}

/// Compute the page marker value for the current page - direct port of
/// C# `SetPageMarker`. Multi-tab Stage 5: no longer writes the module-level
/// `PAGE_MARKER` thread_local itself (that was genuinely per-app, not
/// per-tab, a real bug - setting a marker in tab A and calling
/// `select_marked` after switching to tab B would have selected using tab
/// A's marker position against tab B's document). The caller stores the
/// returned value in the ACTIVE `DocumentTab`'s own `page_marker` field.
pub(crate) fn set_page_marker(editor: &dyn EditorBackend) -> i32 {
    current_page_index(editor)
}

/// Moves page `from_1based` to position `to_1based` (both 1-based, matching
/// how the Reorder Pages dialog prompts the user) - built from repeated
/// single-step `move_page` swaps rather than a new bulk-move primitive.
/// This is a genuinely correct general reorder (any distance, not just
/// adjacent-page swap), just implemented by walking the page there one
/// adjacent swap at a time, reusing the existing, already-tested
/// `move_page` primitive.
pub(crate) fn reorder_page(editor: &dyn EditorBackend, from_1based: i32, to_1based: i32) {
    let count = page_count(editor);
    let from = (from_1based - 1).clamp(0, count - 1);
    let to = (to_1based - 1).clamp(0, count - 1);
    if from == to { return; }
    go_to_page(editor, from);
    if to < from {
        for _ in 0..(from - to) {
            move_page(editor, true);
        }
    } else {
        for _ in 0..(to - from) {
            move_page(editor, false);
        }
    }
}

// -----------------------------------------------------------------------
// Select page commands — direct port of C# SelectPage
// -----------------------------------------------------------------------

/// Select all text in the current page.
pub(crate) fn select_current_page(editor: &dyn EditorBackend) {
    let offsets = editor.page_boundary_offsets();
    let cur = current_page_index(editor);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    editor.set_selection(SelectionRange { start, end });
}

/// Select a specific page by index.
pub(crate) fn select_page(editor: &dyn EditorBackend, index: i32) {
    let count = page_count(editor);
    let clamped = index.clamp(0, count - 1);
    let offsets = editor.page_boundary_offsets();
    let start = offsets.get(clamped as usize).copied().unwrap_or(0);
    let end = offsets.get((clamped + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    editor.set_selection(SelectionRange { start, end });
}

/// Select all pages (the whole document).
pub(crate) fn select_all_pages(editor: &dyn EditorBackend) {
    editor.select_all();
}

/// Select a real page range (1-based, inclusive, matching how the dialog
/// prompts the user) - direct extension of `select_page`'s own
/// offsets-lookup pattern to a two-endpoint range instead of one page.
pub(crate) fn select_page_range(editor: &dyn EditorBackend, first_1based: i32, last_1based: i32) {
    let count = page_count(editor);
    let first = (first_1based - 1).clamp(0, count - 1);
    let last = (last_1based - 1).clamp(first, count - 1);
    let offsets = editor.page_boundary_offsets();
    let start = offsets.get(first as usize).copied().unwrap_or(0);
    let end = offsets.get((last + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    editor.set_selection(SelectionRange { start, end });
}

/// Select from `marker` (the ACTIVE tab's own stored marker - see
/// `set_page_marker`'s doc comment) to the current page.
pub(crate) fn select_marked(editor: &dyn EditorBackend, marker: i32) {
    let cur = current_page_index(editor);
    let offsets = editor.page_boundary_offsets();
    let start = offsets.get(marker.min(cur) as usize).copied().unwrap_or(0);
    let end = offsets.get((marker.max(cur) + 1) as usize).copied().unwrap_or_else(|| editor.document_length());
    editor.set_selection(SelectionRange { start, end });
}

// -----------------------------------------------------------------------
// Status bar helpers
// -----------------------------------------------------------------------

/// Just the "Page X of Y" part. Calls page_boundary_offsets(), which
/// scans the whole document, so callers should cache the result and
/// only refresh it when the document text actually changes - do NOT
/// call it on every SelectionChanged (that stalls typing).
pub(crate) fn page_only_status_string(editor: &dyn EditorBackend) -> String {
    let cur = current_page_index(editor);
    let count = page_count(editor);
    format!("Page {} of {}", cur + 1, count)
}

/// The cheap per-caret bits (Ln/Col). O(1) on Qt via QTextCursor.
pub(crate) fn caret_only_status_string(editor: &dyn EditorBackend) -> String {
    let (line, col) = editor.caret_line_col();
    format!("Ln {}, Col {}", line, col)
}

/// Combines the two above; safe to call on infrequent events. Do NOT
/// call this on every keystroke.
pub(crate) fn page_status_string(editor: &dyn EditorBackend) -> String {
    format!("{}   {}", page_only_status_string(editor), caret_only_status_string(editor))
}
