//! Hyperlinks in the text: where the caret is on one, opening it, and
//! the commands of the editor's context menu (open, edit, select, copy the
//! address, remove). The link itself - its address on a stretch of text - is
//! kept by the editor (`EditorBackend::set_link` and friends).

use crate::editor_backend::{EditorBackend, SelectionRange};

/// A hyperlink in the text: where it is and where it goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Link {
    pub start: i32,
    pub end: i32,
    pub url: String,
}

/// The hyperlink the caret is on (or inside, or at the end of), or the one
/// a selection starts in.
pub(crate) fn at_caret(editor: &dyn EditorBackend) -> Option<Link> {
    let sel = editor.selection();
    let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
    editor
        .link_ranges()
        .into_iter()
        // A bare caret may also sit just after the link's last character.
        .find(|(s, e, _)| *s <= start && (start < *e || (start == end && start == *e)))
        .map(|(start, end, url)| Link { start, end, url })
}

/// Whether `url` (already known to be a safe link) has a scheme worth opening;
/// a relative address has none and is not opened from here.
fn is_opened_scheme(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p))
}

/// Opens `url` in the default browser (or mail program, for an address).
pub(crate) fn open(url: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    // A bare "www.example.com" or "example.com/page" needs a scheme to open.
    let target = if url.contains("://") || url.starts_with("mailto:") || url.starts_with("tel:") {
        url.to_string()
    } else if url.contains('@') && !url.contains('/') {
        format!("mailto:{url}")
    } else {
        format!("https://{url}")
    };
    // Only web, mail and phone links are handed to Windows: a `file:` link or an
    // application protocol (`ms-msdt:` and the like) would run something else.
    if scanmaster_core::safe_markup::safe_href(&target).is_none_or(|t| !is_opened_scheme(&t)) {
        crate::announce_for_screen_reader("That kind of link is not opened.".to_string());
        return;
    }
    let verb = crate::dialogs::framework::to_wide("open");
    let target_w = crate::dialogs::framework::to_wide(&target);
    unsafe {
        ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(target_w.as_ptr()), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
    }
}

/// Selects the whole link.
pub(crate) fn select(editor: &dyn EditorBackend, link: &Link) {
    editor.set_selection(SelectionRange { start: link.start, end: link.end });
}

/// Takes the link off the text, leaving the words.
pub(crate) fn remove(editor: &dyn EditorBackend, link: &Link) {
    let keep = editor.selection();
    select(editor, link);
    editor.set_link(None);
    editor.set_selection(keep);
}

thread_local! {
    /// The address the caret was last on, for the announcement.
    static LAST_AT_CARET: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// After the cursor moves: "link" when it has just moved onto one (what a
/// screen reader is told, as it is for a link on a web page).
pub(crate) fn entered_link(editor: &dyn EditorBackend) -> Option<String> {
    let sel = editor.selection();
    let now = if sel.start == sel.end { at_caret(editor).map(|l| l.url) } else { None };
    LAST_AT_CARET.with(|c| {
        let mut last = c.borrow_mut();
        let changed = *last != now;
        *last = now.clone();
        if changed { now.map(|_| "link".to_string()) } else { None }
    })
}

#[cfg(test)]
mod tests {
    use super::is_opened_scheme;

    #[test]
    fn only_web_mail_and_phone_links_are_opened() {
        for ok in ["https://example.com", "HTTP://example.com", "mailto:a@b.c", "tel:+1"] {
            assert!(is_opened_scheme(ok), "{ok}");
        }
        for bad in ["file:///C:/x", "javascript:1", "ms-msdt:/id", "page.html", "#top"] {
            assert!(!is_opened_scheme(bad), "{bad}");
        }
    }
}
