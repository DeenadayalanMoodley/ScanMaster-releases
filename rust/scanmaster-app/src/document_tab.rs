//! `DocumentTab` — the per-tab unit of state for multi-document support.
//! Stage 1 of the multi-tab plan: this struct exists and is populated for
//! the single startup tab, but most call sites in `main.rs`/`page_manager.rs`
//! still read the old single-slot thread_locals (`CURRENT_DOCUMENT`,
//! `CURRENT_FILE_PATH`, `BOOKMARKS`, `page_manager::CURRENT_PAGE`/
//! `PAGE_MARKER`) directly rather than through a tab - that migration is
//! Stage 5's job, done deliberately later and reviewed on its own, not
//! bundled into the data-model introduction. Only `bridge` and `tab_label`
//! are load-bearing in Stage 1 (used by `richedit_bridge_clone()` and the
//! tab strip UI); the rest of the fields exist now so the struct's shape is
//! settled before later stages start writing to them.

use std::path::PathBuf;
use std::sync::Arc;

use crate::richedit_bridge::RichEditBridge;

/// A document annotation, anchored to a caret position - real Rust port of
/// `ScanMaster.Core/Dom/Comment.cs`'s `Comment` record. Kept per-tab (not
/// persisted to the DOM/.smdx, matching the C# original's own design -
/// comments live in an in-memory `CommentStore` alongside the document, not
/// inside it), the same "session state, not document state" treatment this
/// port already gives bookmarks.
///
/// One real, deliberate simplification vs. the C# original, flagged not
/// hidden: C# anchors a comment to `(PageIndex, BlockIndex, CharStart,
/// CharEnd)` - a DOM-level position, since the C# editor works over its own
/// `Document`/`Page`/`Block` model. This Rust port's live editor is a
/// single continuous RichEdit stream with real TOM character offsets
/// available directly, so a comment here anchors to a single TOM character
/// offset (`caret_offset`) instead - a strictly more precise anchor for
/// this architecture's own live-editor navigation (`select`/`focus`),
/// not a loss of information relative to C#'s block-level anchor.
#[derive(Clone)]
pub(crate) struct Comment {
    pub(crate) id: String,
    pub(crate) author: String,
    pub(crate) text: String,
    /// TOM character offset in the live document this comment is anchored to.
    pub(crate) caret_offset: i32,
    /// Snippet of the anchored text, for display in the Manage Comments list.
    pub(crate) anchor_text: String,
    pub(crate) resolved: bool,
}

#[allow(dead_code)] // fields other than `bridge`/`tab_label` are unused until Stage 5 migrates their call sites - see module doc comment
pub(crate) struct DocumentTab {
    /// Owns this tab's live RICHEDIT50W control and TOM bridge - the one
    /// thing every stage of the plan needs from day one.
    pub(crate) bridge: Arc<RichEditBridge>,
    /// Replaces the old single `CURRENT_DOCUMENT` slot once Stage 5 migrates
    /// its call sites. Unused (`None`) before then.
    pub(crate) document: Option<scanmaster_core::Document>,
    /// Replaces the old single `CURRENT_FILE_PATH` slot once Stage 5
    /// migrates its call sites. Unused (`None`) before then.
    pub(crate) file_path: Option<PathBuf>,
    /// Replaces the old single `BOOKMARKS` slot once Stage 5 migrates its
    /// call sites. Unused (empty) before then.
    pub(crate) bookmarks: Vec<(String, i32)>,
    /// Replaces `page_manager::CURRENT_PAGE` once Stage 5 migrates
    /// `page_manager.rs`'s function signatures. Unused (`0`) before then.
    pub(crate) current_page: i32,
    /// Replaces `page_manager::PAGE_MARKER` once Stage 5 migrates
    /// `page_manager.rs`'s function signatures. Unused (`0`) before then.
    pub(crate) page_marker: i32,
    /// Replaces the old single `RICHEDIT_ORIGINAL_WNDPROC` cell once Stage 4
    /// gives `richedit_subclass_proc` per-instance (HWND-keyed) bridge
    /// resolution instead of resolving through "whichever tab is active".
    /// Unused (`0`) before then.
    pub(crate) original_wndproc: isize,
    /// Display text for this tab's entry in the tab strip - filename via
    /// `Path::file_name()`, or an "Untitled"/"Untitled N" convention for
    /// unsaved documents (Stage 2).
    pub(crate) tab_label: String,
    /// Real port of C#'s `CommentStore` (see `Comment`'s own doc comment)
    /// - one store per tab, matching `bookmarks`' own per-tab treatment
    /// (C# only ever has one document open, so its single global
    /// `_commentStore` is the correct 1:1 equivalent of this field, not a
    /// design difference).
    pub(crate) comments: Vec<Comment>,
}

impl DocumentTab {
    /// Wrap an already-created bridge into a tab. Used both by Stage 1's
    /// startup tab and Stage 2's `open_new_tab` helper.
    pub(crate) fn new(bridge: Arc<RichEditBridge>, tab_label: String) -> Self {
        Self {
            bridge,
            document: None,
            file_path: None,
            bookmarks: Vec::new(),
            current_page: 0,
            page_marker: 0,
            original_wndproc: 0,
            tab_label,
            comments: Vec::new(),
        }
    }

    /// Return an owned trait-object wrapper over this tab's editor.
    /// Callers use this whenever they'd otherwise write
    /// `RichEditAdapter(tab.bridge.clone())` to reach a trait method -
    /// centralising the wrapper here means the eventual Phase F tab
    /// storage change (Arc<dyn EditorBackend> or an EditorHandle enum)
    /// only touches this one function.
    pub(crate) fn editor(&self) -> crate::editor_backend::richedit_adapter::RichEditAdapter {
        crate::editor_backend::richedit_adapter::RichEditAdapter(self.bridge.clone())
    }
}
