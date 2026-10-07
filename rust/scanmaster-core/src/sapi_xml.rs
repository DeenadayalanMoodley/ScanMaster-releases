//! SAPI speech tags in document text (`<rate speed="5">`, `<silence
//! msec="500"/>`, `<emph>`, ... - what Speech > Insert SAPI Tag puts in).
//!
//! Text is read a piece at a time, so a tag opened in one piece and closed
//! in a later one has to be re-opened around each piece in between, and the
//! ordinary text (which may contain `&` or `<`) escaped, before a SAPI voice
//! can be given it as XML. Engines that don't read SAPI XML get the text
//! with the tags taken out (`<silence>` becoming a pause).

/// SAPI 5 XML element names.
const SAPI_TAGS: &[&str] = &[
    "volume", "rate", "pitch", "emph", "spell", "silence", "pron", "bookmark", "partofsp", "context", "voice", "lang", "sapi",
];

/// A SAPI tag at the start of `s`: its length in bytes, lower-cased name,
/// and whether it closes (`</rate>`) or stands alone (`<silence .../>`).
struct Tag {
    len: usize,
    name: String,
    closing: bool,
    self_closing: bool,
}

fn tag_at(s: &str) -> Option<Tag> {
    let rest = s.strip_prefix('<')?;
    let end = rest.char_indices().take(300).find(|&(_, c)| c == '>' || c == '<')?;
    if end.1 != '>' {
        return None;
    }
    let inner = &rest[..end.0];
    let (closing, body) = match inner.strip_prefix('/') {
        Some(b) => (true, b),
        None => (false, inner),
    };
    let name: String = body.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
    if !SAPI_TAGS.contains(&name.as_str()) {
        return None;
    }
    let after = &body[name.len()..];
    if !(after.is_empty() || after.starts_with([' ', '\t', '/', '\r', '\n'])) {
        return None;
    }
    Some(Tag { len: end.0 + 2, name, closing, self_closing: inner.trim_end().ends_with('/') })
}

/// Whether `text` holds any SAPI tag.
pub fn has_tags(text: &str) -> bool {
    text.match_indices('<').any(|(i, _)| tag_at(&text[i..]).is_some())
}

/// The tags still open after `text`, starting with `open` (each the full
/// opening tag, e.g. `<rate speed="5">`).
pub fn open_tags_after(text: &str, open: &[String]) -> Vec<String> {
    let mut stack = open.to_vec();
    for (i, _) in text.match_indices('<') {
        let Some(tag) = tag_at(&text[i..]) else { continue };
        apply(&mut stack, &tag, &text[i..i + tag.len]);
    }
    stack
}

fn apply(stack: &mut Vec<String>, tag: &Tag, raw: &str) {
    if tag.self_closing {
        return;
    }
    if tag.closing {
        if let Some(pos) = stack.iter().rposition(|t| tag_at(t).is_some_and(|o| o.name == tag.name)) {
            stack.remove(pos);
        }
    } else {
        stack.push(raw.to_string());
    }
}

/// `piece` as SAPI XML: the tags open before it (`open`) re-opened, its
/// own tags kept, everything else escaped, and every tag still open at its
/// end closed. Also gives, for each UTF-16 position of the XML, the UTF-16
/// position in `piece` it came from (to place the voice's word events),
/// and the tags open after the piece.
pub fn to_sapi_xml(piece: &str, open: &[String]) -> (String, Vec<u32>, Vec<String>) {
    let mut xml = String::new();
    let mut map: Vec<u32> = Vec::new();
    let mut push = |xml: &mut String, map: &mut Vec<u32>, s: &str, at: u32| {
        xml.push_str(s);
        map.extend(std::iter::repeat_n(at, s.encode_utf16().count()));
    };
    for t in open {
        push(&mut xml, &mut map, t, 0);
    }
    let mut stack = open.to_vec();
    let mut pos16 = 0u32;
    let mut i = 0;
    while i < piece.len() {
        let rest = &piece[i..];
        if let Some(tag) = rest.starts_with('<').then(|| tag_at(rest)).flatten() {
            let raw = &rest[..tag.len];
            push(&mut xml, &mut map, raw, pos16);
            apply(&mut stack, &tag, raw);
            pos16 += raw.encode_utf16().count() as u32;
            i += tag.len;
            continue;
        }
        let c = rest.chars().next().unwrap();
        let escaped = match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            c => c.to_string(),
        };
        push(&mut xml, &mut map, &escaped, pos16);
        pos16 += c.len_utf16() as u32;
        i += c.len_utf8();
    }
    let after = stack.clone();
    for t in stack.iter().rev() {
        if let Some(tag) = tag_at(t) {
            push(&mut xml, &mut map, &format!("</{}>", tag.name), pos16);
        }
    }
    (xml, map, after)
}

/// `text` without its SAPI tags, as pieces of text each followed by the
/// silence (ms) its `<silence msec="...">` tags asked for - for engines that
/// don't read SAPI XML.
pub fn plain_parts(text: &str) -> Vec<(String, u32)> {
    let mut parts: Vec<(String, u32)> = vec![(String::new(), 0)];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if let Some(tag) = rest.starts_with('<').then(|| tag_at(rest)).flatten() {
            if tag.name == "silence" && !tag.closing {
                let ms = attribute(&rest[..tag.len], "msec").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                if ms > 0 {
                    parts.last_mut().unwrap().1 += ms;
                    parts.push((String::new(), 0));
                }
            }
            i += tag.len;
            continue;
        }
        let c = rest.chars().next().unwrap();
        parts.last_mut().unwrap().0.push(c);
        i += c.len_utf8();
    }
    parts.retain(|(t, ms)| !t.trim().is_empty() || *ms > 0);
    parts
}

/// `text` with its SAPI tags taken out.
pub fn strip_tags(text: &str) -> String {
    plain_parts(text).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let at = tag.to_ascii_lowercase().find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let value = &rest[1..];
    Some(value[..value.find(quote)?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_recognised_and_other_angle_brackets_are_not() {
        assert!(has_tags("say <rate speed=\"5\">fast</rate> now"));
        assert!(has_tags("<silence msec=\"500\"/>"));
        assert!(!has_tags("if a < b and c > d, R&D"));
        assert!(!has_tags("<html> is not a SAPI tag"));
    }

    #[test]
    fn a_piece_inside_an_open_tag_is_reopened_and_closed() {
        let open = open_tags_after("Start <rate speed=\"5\">fast", &[]);
        assert_eq!(open, vec!["<rate speed=\"5\">".to_string()]);
        let (xml, map, after) = to_sapi_xml("still fast & loud</rate> normal.", &open);
        assert_eq!(xml, "<rate speed=\"5\">still fast &amp; loud</rate> normal.");
        assert!(after.is_empty());
        // "normal" in the XML maps back to its place in the piece.
        let x = xml.find("normal").unwrap();
        let p = "still fast & loud</rate> normal.".find("normal").unwrap();
        assert_eq!(map[x], p as u32);
        // A tag left open is closed at the end of the piece.
        let (xml, _, after) = to_sapi_xml("<emph>very", &[]);
        assert_eq!(xml, "<emph>very</emph>");
        assert_eq!(after, vec!["<emph>".to_string()]);
    }

    #[test]
    fn plain_parts_drop_tags_and_keep_silences() {
        let parts = plain_parts("One <rate speed=\"-3\">two</rate>.<silence msec=\"700\"/> Three");
        assert_eq!(parts, vec![("One two.".to_string(), 700), (" Three".to_string(), 0)]);
        assert_eq!(strip_tags("a <emph>b</emph> c"), "a b c");
    }
}
