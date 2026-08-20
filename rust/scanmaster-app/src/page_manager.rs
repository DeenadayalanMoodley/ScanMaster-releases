//! Page manager — coordinates page navigation, heading navigation, and
//! page management for the continuous RichEdit editor model.
//!
//! The Rust app uses a **continuous editor model**: the entire document
//! lives in one RichEdit control, with page breaks tracked as character
//! offsets via `RichEditBridge::page_break_offsets`. "Pages" are the
//! segments between consecutive page-break offsets. Page navigation means
//! moving the caret to the appropriate page-break offset.
//!
//! This is a direct port of the C# `MainWindow.xaml.cs` page-related
//! methods (`GoToPage`, `NavigateByHeadingLevel`, `PageInsertAfter`,
//! `PageDelete`, `PageMove`, etc.), adapted for the continuous model.

use std::sync::Arc;


use crate::richedit_bridge::{RichEditBridge, PAGE_BREAK_CHAR};

// -----------------------------------------------------------------------
// Page state
// -----------------------------------------------------------------------

// Multi-tab Stage 5: the old `CURRENT_PAGE`/`PAGE_MARKER` module-level
// thread_locals are gone. `CURRENT_PAGE` was genuinely dead even before
// multi-tab existed - written by `go_to_page` but never read anywhere in
// this codebase (`current_page_index` always recomputes live from the
// caret position instead). `PAGE_MARKER` was real but per-app, not
// per-tab - a real bug once multiple tabs exist (see `set_page_marker`'s
// doc comment) - its replacement lives in the active `DocumentTab`'s own
// `page_marker` field, threaded through as a plain parameter/return value
// instead of a thread_local.

/// Get the number of pages in the current document. Pages are delimited
/// by page-break offsets tracked by the bridge.
pub(crate) fn page_count(bridge: &Arc<RichEditBridge>) -> i32 {
    let offsets = bridge.get_page_boundary_offsets();
    // offsets = [0, break1, break2, ..., doc_length]
    // number of pages = offsets.len() - 1
    (offsets.len() as i32).max(1) - 1
}

/// Get the current page index (0-based) based on the caret position.
pub(crate) fn current_page_index(bridge: &Arc<RichEditBridge>) -> i32 {
    let (caret, _) = bridge.get_selection();
    let offsets = bridge.get_page_boundary_offsets();
    // Find which page the caret is in
    let mut page = 0i32;
    for (i, &offset) in offsets.iter().enumerate() {
        if caret >= offset {
            page = i as i32;
        } else {
            break;
        }
    }
    // page is the index of the last offset <= caret, which is the page index
    page.min(offsets.len() as i32 - 2).max(0)
}

/// Navigate to a specific page (0-based). Moves the caret to the start
/// of the page. Direct port of C# `GoToPage`.
pub(crate) fn go_to_page(bridge: &Arc<RichEditBridge>, index: i32) {
    let count = page_count(bridge);
    let clamped = index.clamp(0, count - 1);
    let offsets = bridge.get_page_boundary_offsets();
    if let Some(&offset) = offsets.get(clamped as usize) {
        bridge.select(offset, offset);
        bridge.focus();
    }
}

/// Navigate to the next/previous/first/last page.
pub(crate) fn go_to_page_relative(bridge: &Arc<RichEditBridge>, direction: PageDirection) {
    let cur = current_page_index(bridge);
    let count = page_count(bridge);
    let target = match direction {
        PageDirection::Next => (cur + 1).min(count - 1),
        PageDirection::Prev => (cur - 1).max(0),
        PageDirection::First => 0,
        PageDirection::Last => count - 1,
    };
    go_to_page(bridge, target);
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
pub(crate) fn navigate_by_heading(bridge: &Arc<RichEditBridge>, level: i32, forward: bool) {
    let ranges = bridge.get_paragraph_style_ranges();
    let (caret, _) = bridge.get_selection();

    // The style ranges give us (start, end, style_name) for each paragraph.
    // Heading paragraphs have style names like "Heading 1", "Heading 2", etc.
    let target_style = format!("Heading {level}");

    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && *style == target_style)
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && *style == target_style)
    };

    if let Some((start, end, _)) = target {
        bridge.select(*start, *end);
        bridge.focus();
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
/// `bridge.extract_pages()` rather than trusting the active tab's cached
/// `DocumentTab.document` snapshot (which is only refreshed at Save/
/// Header-Footer-edit/scan-attach elsewhere in this codebase) - C#'s own
/// `model.Dom.Pages` is a live-synced DOM by construction (ProseMirror),
/// this port's continuous-RichEdit model has no equivalent, so a stale
/// cached snapshot here would be a real, silent staleness bug (Browse Mode
/// navigating to a page that no longer has the table/list/quote/image the
/// user just typed). `extract_pages()` is already used at several
/// existing interactive call sites (Save, Insert Header/Footer, the
/// page-image panel refresh), so its cost is already accepted here.
///
/// Returns the target page index (0-based) on a match, `None` if there's
/// no more matching page in that direction.
pub(crate) fn navigate_by_block_kind(
    bridge: &Arc<RichEditBridge>,
    kind: scanmaster_core::dom::BlockType,
    forward: bool,
) -> Option<i32> {
    let (document, _) = bridge.extract_pages();
    let pages = &document.pages;
    if pages.is_empty() {
        return None;
    }
    let cur = current_page_index(bridge);
    let has_kind = |page: &scanmaster_core::dom::Page| {
        page.blocks.iter().any(|b| b.block_kind == kind)
    };

    let target = if forward {
        ((cur + 1)..pages.len() as i32).find(|&pi| has_kind(&pages[pi as usize]))
    } else {
        (0..cur).rev().find(|&pi| has_kind(&pages[pi as usize]))
    };

    if let Some(target) = target {
        go_to_page(bridge, target);
    }
    target
}

/// Navigate to the next/previous heading of any level (1-6).
pub(crate) fn navigate_by_any_heading(bridge: &Arc<RichEditBridge>, forward: bool) {
    let ranges = bridge.get_paragraph_style_ranges();
    let (caret, _) = bridge.get_selection();

    let target = if forward {
        ranges.iter().find(|(start, _, style)| *start > caret && style.starts_with("Heading"))
    } else {
        ranges.iter().rev().find(|(start, _, style)| *start < caret && style.starts_with("Heading"))
    };

    if let Some((start, end, _)) = target {
        bridge.select(*start, *end);
        bridge.focus();
    }
}

// -----------------------------------------------------------------------
// Page management — direct port of C# PageInsertAfter/PageDelete/etc.
// In the continuous model, page management means inserting/removing
// page breaks at the caret position.
// -----------------------------------------------------------------------

/// Insert a page break after the current page (at the end of the current
/// page's content). Direct port of C# `PageInsertAfter`.
pub(crate) fn insert_page_after(bridge: &Arc<RichEditBridge>) {
    let offsets = bridge.get_page_boundary_offsets();
    let cur = current_page_index(bridge);
    // Insert at the end of the current page (the next page boundary)
    let insert_pos = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    // Move caret there and insert a page break
    bridge.select(insert_pos, insert_pos);
    bridge.insert_page_break_at_caret();
}

/// Insert a page break before the current page (at the start of the
/// current page). Direct port of C# `PageInsertBefore`.
pub(crate) fn insert_page_before(bridge: &Arc<RichEditBridge>) {
    let offsets = bridge.get_page_boundary_offsets();
    let cur = current_page_index(bridge);
    let insert_pos = offsets.get(cur as usize).copied().unwrap_or(0);
    bridge.select(insert_pos, insert_pos);
    bridge.insert_page_break_at_caret();
}

/// Copy the current page's content and insert it as a new page after.
/// Direct port of C# `PageCopy`.
pub(crate) fn copy_page(bridge: &Arc<RichEditBridge>) {
    let offsets = bridge.get_page_boundary_offsets();
    let cur = current_page_index(bridge);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    let content = bridge.get_text_range(start, end);
    // Insert the content + a page break after the current page
    let insert_pos = end;
    bridge.select(insert_pos, insert_pos);
    bridge.insert_page_break_at_caret();
    bridge.insert_text_at_caret(&content);
}

/// Delete the current page. Direct port of C# `PageDelete`.
pub(crate) fn delete_page(bridge: &Arc<RichEditBridge>) {
    let count = page_count(bridge);
    if count <= 1 {
        // Last page: clear content instead of removing
        let len = bridge.get_document_length();
        bridge.replace_range(0, len, "");
        return;
    }
    let offsets = bridge.get_page_boundary_offsets();
    let cur = current_page_index(bridge);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    // Delete the page content. If this is not the last page, also delete
    // the page break that follows (the \f character at `end`).
    let delete_end = if cur < count - 1 { end + 1 } else { end };
    bridge.replace_range(start, delete_end, "");
}

/// Move the current page up or down. Direct port of C# `PageMove`.
///
/// Real bug fixed here (found live via the Reorder Pages dialog - the
/// listbox order changed but the real document never did): page
/// boundaries use a LEADING page-break marker - `get_page_boundary_offsets`
/// returns `offsets[i]` as the position of the `\f` character that STARTS
/// page `i`, for every page except page 0 (which has no marker before it,
/// there being no prior page to break from). A page's own range therefore
/// looks like `[\f]content` for every page but the first, which is just
/// `content`. A naive whole-range content swap silently drags each page's
/// leading marker along with it into the wrong slot - the marker needs to
/// track the DESTINATION slot's index (present unless landing at page 0),
/// not the source page's original marker.
pub(crate) fn move_page(bridge: &Arc<RichEditBridge>, up: bool) {
    let count = page_count(bridge);
    if count <= 1 { return; }
    let cur = current_page_index(bridge);
    let offsets = bridge.get_page_boundary_offsets();

    if up && cur == 0 { return; }
    if !up && cur == count - 1 { return; }

    let swap_idx = if up { cur - 1 } else { cur + 1 };
    // p is always the earlier (lower-index) of the two adjacent pages,
    // q the later one - regardless of which direction "cur" is moving.
    let (p_idx, q_idx) = if cur < swap_idx { (cur, swap_idx) } else { (swap_idx, cur) };

    let p_start = offsets.get(p_idx as usize).copied().unwrap_or(0);
    let p_end = offsets.get((p_idx + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    let q_start = offsets.get(q_idx as usize).copied().unwrap_or(0);
    let q_end = offsets.get((q_idx + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());

    // Extract each page's TRUE content, stripping its own leading marker
    // (page 0 never has one to strip).
    let p_content = if p_idx == 0 {
        bridge.get_text_range(p_start, p_end)
    } else {
        bridge.get_text_range(p_start + 1, p_end)
    };
    // `q_idx == p_idx + 1 >= 1` always, so q always has a leading marker.
    let q_content = bridge.get_text_range(q_start + 1, q_end);

    // Rebuild each slot for its new occupant, adding a leading marker
    // unless that slot is now page 0.
    let new_p_slot = if p_idx == 0 { q_content } else { format!("{PAGE_BREAK_CHAR}{q_content}") };
    let new_q_slot = format!("{PAGE_BREAK_CHAR}{p_content}");

    // Replace the LATER range first so the EARLIER range's offsets stay valid.
    bridge.replace_range(q_start, q_end, &new_q_slot);
    bridge.replace_range(p_start, p_end, &new_p_slot);

    // Navigate to the swapped page
    go_to_page(bridge, swap_idx);
}

/// Compute the page marker value for the current page - direct port of
/// C# `SetPageMarker`. Multi-tab Stage 5: no longer writes the module-level
/// `PAGE_MARKER` thread_local itself (that was genuinely per-app, not
/// per-tab, a real bug - setting a marker in tab A and calling
/// `select_marked` after switching to tab B would have selected using tab
/// A's marker position against tab B's document). The caller stores the
/// returned value in the ACTIVE `DocumentTab`'s own `page_marker` field.
pub(crate) fn set_page_marker(bridge: &Arc<RichEditBridge>) -> i32 {
    current_page_index(bridge)
}

/// Moves page `from_1based` to position `to_1based` (both 1-based, matching
/// how the Reorder Pages dialog prompts the user) - built from repeated
/// single-step `move_page` swaps rather than a new bulk-move bridge
/// primitive. This is a genuinely correct general reorder (any distance,
/// not just adjacent-page swap), just implemented by walking the page there
/// one adjacent swap at a time, reusing the existing, already-tested
/// `move_page` primitive instead of duplicating its offset/replace-range
/// logic for an arbitrary-distance move.
pub(crate) fn reorder_page(bridge: &Arc<RichEditBridge>, from_1based: i32, to_1based: i32) {
    let count = page_count(bridge);
    let from = (from_1based - 1).clamp(0, count - 1);
    let to = (to_1based - 1).clamp(0, count - 1);
    if from == to { return; }
    go_to_page(bridge, from);
    if to < from {
        for _ in 0..(from - to) {
            move_page(bridge, true);
        }
    } else {
        for _ in 0..(to - from) {
            move_page(bridge, false);
        }
    }
}

// -----------------------------------------------------------------------
// Select page commands — direct port of C# SelectPage
// -----------------------------------------------------------------------

/// Select all text in the current page.
pub(crate) fn select_current_page(bridge: &Arc<RichEditBridge>) {
    let offsets = bridge.get_page_boundary_offsets();
    let cur = current_page_index(bridge);
    let start = offsets.get(cur as usize).copied().unwrap_or(0);
    let end = offsets.get((cur + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    bridge.select(start, end);
}

/// Select a specific page by index.
pub(crate) fn select_page(bridge: &Arc<RichEditBridge>, index: i32) {
    let count = page_count(bridge);
    let clamped = index.clamp(0, count - 1);
    let offsets = bridge.get_page_boundary_offsets();
    let start = offsets.get(clamped as usize).copied().unwrap_or(0);
    let end = offsets.get((clamped + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    bridge.select(start, end);
}

/// Select all pages (the whole document).
pub(crate) fn select_all_pages(bridge: &Arc<RichEditBridge>) {
    bridge.select_all();
}

/// Select a real page range (1-based, inclusive, matching how the dialog
/// prompts the user) - direct extension of `select_page`'s own
/// offsets-lookup pattern to a two-endpoint range instead of one page.
pub(crate) fn select_page_range(bridge: &Arc<RichEditBridge>, first_1based: i32, last_1based: i32) {
    let count = page_count(bridge);
    let first = (first_1based - 1).clamp(0, count - 1);
    let last = (last_1based - 1).clamp(first, count - 1);
    let offsets = bridge.get_page_boundary_offsets();
    let start = offsets.get(first as usize).copied().unwrap_or(0);
    let end = offsets.get((last + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    bridge.select(start, end);
}

/// Select from `marker` (the ACTIVE tab's own stored marker - see
/// `set_page_marker`'s doc comment) to the current page.
pub(crate) fn select_marked(bridge: &Arc<RichEditBridge>, marker: i32) {
    let cur = current_page_index(bridge);
    let offsets = bridge.get_page_boundary_offsets();
    let start = offsets.get(marker.min(cur) as usize).copied().unwrap_or(0);
    let end = offsets.get((marker.max(cur) + 1) as usize).copied().unwrap_or_else(|| bridge.get_document_length());
    bridge.select(start, end);
}

// -----------------------------------------------------------------------
// Status bar helpers
// -----------------------------------------------------------------------

/// Build the page status string for the status bar.
pub(crate) fn page_status_string(bridge: &Arc<RichEditBridge>) -> String {
    let cur = current_page_index(bridge);
    let count = page_count(bridge);
    format!("Page {} of {}", cur + 1, count)
}