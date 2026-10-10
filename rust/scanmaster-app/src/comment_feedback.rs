//! Comments and bookmarks you can hear: an earcon (from the earcon preset,
//! see `earcons`) and, if wanted, the comment read out or the bookmark named
//! when the cursor reaches one, and a softer sound when it moves onto a line
//! that has one on it.
//!
//! Both live on the text itself (the Qt editor's comment and bookmark
//! properties, see `EditorBackend::set_comment` / `set_bookmark`), so they
//! move with the text as it is edited. Preferences > Speech "Comment
//! feedback" (`prefs.comment_feedback`) picks sound and speech, sound only,
//! speech only, or off, for both.

use crate::document_tab::Comment;
use crate::editor_backend::{EditorBackend, SelectionRange};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Both,
    Sound,
    Speech,
    Off,
}

impl Mode {
    fn sound(self) -> bool { matches!(self, Mode::Both | Mode::Sound) }
    fn speech(self) -> bool { matches!(self, Mode::Both | Mode::Speech) }
}

/// Comments (index 0) and bookmarks (index 1).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Comment = 0,
    Bookmark = 1,
}

type Ranges = Vec<(i32, i32, String)>;

thread_local! {
    static MODE: std::cell::Cell<Option<Mode>> = const { std::cell::Cell::new(None) };
    /// Each kind's stretches of text, ((tab, text length), ranges), until it changes.
    static RANGES: std::cell::RefCell<[Option<((usize, i32), Ranges)>; 2]> = const { std::cell::RefCell::new([None, None]) };
    /// The comment / bookmark the cursor was last in.
    static LAST: std::cell::RefCell<[Option<String>; 2]> = const { std::cell::RefCell::new([None, None]) };
    /// The start of the line the cursor was last on.
    static LAST_LINE: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
}

pub(crate) fn mode() -> Mode {
    if let Some(m) = MODE.with(std::cell::Cell::get) {
        return m;
    }
    let saved = crate::preferences_db_for_dialogs().and_then(|d| d.get_setting("prefs.comment_feedback")).unwrap_or_default();
    let m = match saved.as_str() {
        "sound" => Mode::Sound,
        "speech" => Mode::Speech,
        "off" => Mode::Off,
        _ => Mode::Both,
    };
    MODE.with(|c| c.set(Some(m)));
    m
}

/// Preferences changed: read the setting again next time.
pub(crate) fn reload_mode() {
    MODE.with(|c| c.set(None));
}

/// The text (or its comments or bookmarks) changed: find them again.
pub(crate) fn invalidate() {
    RANGES.with(|c| *c.borrow_mut() = [None, None]);
}

/// Don't announce comment `id` again just because the cursor is still in
/// it (after a command that has said it already).
pub(crate) fn mark_announced(id: Option<&str>) {
    LAST.with(|c| c.borrow_mut()[Kind::Comment as usize] = id.map(str::to_string));
}

/// The same for bookmark `name`.
pub(crate) fn mark_bookmark_announced(name: Option<&str>) {
    LAST.with(|c| c.borrow_mut()[Kind::Bookmark as usize] = name.map(str::to_string));
}

fn ranges(editor: &dyn EditorBackend, tab: usize, kind: Kind) -> Ranges {
    // The length too, in case a change (a load, say) came without an event.
    let key = (tab, editor.document_length());
    RANGES.with(|c| {
        let mut cache = c.borrow_mut();
        if let Some((k, r)) = cache[kind as usize].as_ref() {
            if *k == key {
                return r.clone();
            }
        }
        let r = match kind {
            Kind::Comment => editor.comment_ranges(),
            Kind::Bookmark => editor.bookmark_ranges(),
        };
        cache[kind as usize] = Some((key, r.clone()));
        r
    })
}

/// The stretch `pos` is in, if any.
fn range_at(ranges: &[(i32, i32, String)], pos: i32) -> Option<&(i32, i32, String)> {
    ranges.iter().find(|(s, e, _)| *s <= pos && pos < *e)
}

/// Where the line (paragraph) holding `pos` starts and ends.
fn line_bounds(editor: &dyn EditorBackend, pos: i32) -> (i32, i32) {
    const WINDOW: i32 = 4000;
    let len = editor.document_length();
    let from = (pos - WINDOW).max(0);
    let to = (pos + WINDOW).min(len);
    let text: Vec<u16> = editor.text_range(SelectionRange { start: from, end: to }).encode_utf16().collect();
    let rel = ((pos - from).max(0) as usize).min(text.len());
    let is_break = |u: u16| matches!(u, 0x0A | 0x0D | 0x2028 | 0x2029);
    let start = text[..rel].iter().rposition(|u| is_break(*u)).map(|i| i + 1).unwrap_or(0);
    let end = text[rel..].iter().position(|u| is_break(*u)).map(|i| rel + i).unwrap_or(text.len());
    (from + start as i32, from + end as i32)
}

/// How a comment is read out.
pub(crate) fn describe(comments: &[Comment], id: &str) -> String {
    match comments.iter().find(|c| c.id == id) {
        Some(c) if c.resolved => format!("Resolved comment by {}: {}", c.author, c.text),
        Some(c) => format!("Comment by {}: {}", c.author, c.text),
        None => "Comment".to_string(),
    }
}

/// After the cursor moves: the earcon events for reaching a comment or a
/// bookmark, or a line with one, and what to say (if anything). While
/// reading aloud (`reading`), only sounds, so nothing talks over the reading.
pub(crate) fn after_caret_move(editor: &dyn EditorBackend, tab: usize, comments: &[Comment], reading: bool) -> (Option<String>, Vec<&'static str>) {
    let mode = mode();
    let mut events = Vec::new();
    let mut said: Vec<String> = Vec::new();
    if mode == Mode::Off {
        return (None, events);
    }
    let caret = editor.selection().start;
    let all = [ranges(editor, tab, Kind::Comment), ranges(editor, tab, Kind::Bookmark)];
    if all.iter().all(Vec::is_empty) {
        LAST.with(|c| *c.borrow_mut() = [None, None]);
        LAST_LINE.with(|c| c.set(-1));
        return (None, events);
    }
    let (line_start, line_end) = line_bounds(editor, caret);
    let new_line = LAST_LINE.with(|c| c.replace(line_start)) != line_start;
    for (kind, ranges) in [(Kind::Comment, &all[0]), (Kind::Bookmark, &all[1])] {
        let now = range_at(ranges, caret).map(|(_, _, id)| id.clone());
        let entered = LAST.with(|c| {
            let mut last = c.borrow_mut();
            let changed = last[kind as usize] != now;
            last[kind as usize] = now.clone();
            if changed { now.clone() } else { None }
        });
        let (what, on, line_event, has) = match kind {
            Kind::Comment => ("comment", "comment", "comment_line", "Has comment"),
            Kind::Bookmark => ("bookmark", "bookmark", "bookmark_line", "Has bookmark"),
        };
        if let Some(id) = entered {
            scanmaster_core::logging::log_info("Comments", &format!("cursor reached {what} {id} at {caret}"));
            if mode.sound() {
                events.push(on);
            }
            if mode.speech() && !reading {
                said.push(match kind {
                    Kind::Comment => describe(comments, &id),
                    Kind::Bookmark => format!("Bookmark: {id}"),
                });
            }
        } else if now.is_none() && new_line && ranges.iter().any(|(s, e, _)| *s < line_end.max(line_start + 1) && *e > line_start) {
            scanmaster_core::logging::log_info("Comments", &format!("line with a {what} at {line_start}"));
            if mode.sound() {
                events.push(line_event);
            } else if !reading {
                said.push(has.to_string());
            }
        }
    }
    ((!said.is_empty()).then(|| said.join(". ")), events)
}

/// The commented stretches of the active text, for the commands.
pub(crate) fn current_ranges(editor: &dyn EditorBackend, tab: usize) -> Ranges {
    ranges(editor, tab, Kind::Comment)
}

/// The bookmarked stretches of the active text, for the commands.
pub(crate) fn current_bookmarks(editor: &dyn EditorBackend, tab: usize) -> Ranges {
    ranges(editor, tab, Kind::Bookmark)
}

/// Plays earcon `key` (from the preset), unless the comment feedback
/// setting turns sounds off.
pub(crate) fn play_if_wanted(key: &str) {
    if mode().sound() {
        crate::earcons::play(&[key]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_stretch_at_a_position() {
        let r = vec![(5, 10, "a".to_string()), (20, 22, "b".to_string())];
        assert_eq!(range_at(&r, 5).map(|x| x.2.as_str()), Some("a"));
        assert_eq!(range_at(&r, 9).map(|x| x.2.as_str()), Some("a"));
        assert!(range_at(&r, 10).is_none());
        assert_eq!(range_at(&r, 21).map(|x| x.2.as_str()), Some("b"));
    }
}
