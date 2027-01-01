//! Says "Bullet", or an item's number, as the cursor arrives on a list item:
//! the editor's text holds neither, so a screen reader cannot read them.

thread_local! {
    /// The list item (tab, paragraph) the cursor was last in.
    static LAST: std::cell::Cell<Option<(usize, u32)>> = const { std::cell::Cell::new(None) };
}

/// The paragraph number and what to say, from the editor's `format_at` lines.
fn item_in(format: &str) -> Option<(u32, String)> {
    let value = |key: &str| format.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('='));
    let item = value("item")?.parse().ok()?;
    let mut said = value("marker").filter(|m| !m.is_empty()).unwrap_or("Bullet").to_string();
    if let Some(level) = value("level").and_then(|l| l.parse::<u32>().ok()).filter(|l| *l > 1) {
        said.push_str(&format!(" level {level}"));
    }
    Some((item, said))
}

/// After the cursor moves: what to say if it has arrived on another list item.
pub(crate) fn entered_item(tab: usize, format: &str) -> Option<String> {
    let now = item_in(format);
    let key = now.as_ref().map(|(item, _)| (tab, *item));
    let changed = LAST.with(|c| c.replace(key)) != key;
    now.filter(|_| changed).map(|(_, said)| said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_said_once_when_the_cursor_arrives() {
        let bullet = "list=bullet\nitem=4\nlevel=1\n";
        let third = "list=numbered\nitem=5\nlevel=2\nmarker=c.\n";
        assert_eq!(entered_item(0, bullet).as_deref(), Some("Bullet"));
        assert_eq!(entered_item(0, bullet), None);
        assert_eq!(entered_item(0, third).as_deref(), Some("c. level 2"));
        assert_eq!(entered_item(0, "bold=1\n"), None);
        assert_eq!(entered_item(0, third).as_deref(), Some("c. level 2"));
    }
}
