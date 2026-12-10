//! Turning the bytes of a text, HTML or Markdown file into text. Plenty of files are not UTF-8:
//! Notepad's "Unicode" is UTF-16, and old e-mail exports and DOS-era books use a code page.

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8};

/// The file's text. `system_code_page` is the one to assume for a file that says nothing and
/// is not UTF-8 (the computer's ANSI code page).
pub fn decode_text(bytes: &[u8], system_code_page: u32) -> String {
    decode(bytes, None, system_code_page)
}

/// As [`decode_text`], and a web page's own `<meta charset>` (or XML declaration) is believed.
pub fn decode_html(bytes: &[u8], system_code_page: u32) -> String {
    decode(bytes, declared_encoding(bytes), system_code_page)
}

fn decode(bytes: &[u8], declared: Option<&'static Encoding>, system_code_page: u32) -> String {
    // A byte order mark settles it.
    if let Some((encoding, skip)) = Encoding::for_bom(bytes) {
        return encoding.decode_without_bom_handling(&bytes[skip..]).0.into_owned();
    }
    if let Some(encoding) = utf16_without_mark(bytes) {
        return encoding.decode_without_bom_handling(bytes).0.into_owned();
    }
    if let Some(encoding) = declared.filter(|e| *e != UTF_8) {
        return encoding.decode_without_bom_handling(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        // UTF-8 with a few damaged bytes stays UTF-8; anything else is the code page.
        Err(_) if declared == Some(UTF_8) || mostly_utf8(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        Err(_) => {
            let page = if system_code_page == 65001 || system_code_page == 0 { 1252 } else { system_code_page };
            crate::text_encoding::for_code_page(page).decode_without_bom_handling(bytes).0.into_owned()
        }
    }
}

/// UTF-16 with no byte order mark: mostly-Latin text has a zero in every other byte.
fn utf16_without_mark(bytes: &[u8]) -> Option<&'static Encoding> {
    let sample = &bytes[..bytes.len().min(4096) & !1];
    if sample.len() < 8 {
        return None;
    }
    let pairs = sample.len() / 2;
    let first = sample.chunks_exact(2).filter(|p| p[0] == 0).count();
    let second = sample.chunks_exact(2).filter(|p| p[1] == 0).count();
    if second * 10 > pairs * 4 && first * 20 < pairs {
        Some(UTF_16LE)
    } else if first * 10 > pairs * 4 && second * 20 < pairs {
        Some(UTF_16BE)
    } else {
        None
    }
}

fn mostly_utf8(bytes: &[u8]) -> bool {
    let (mut good, mut bad) = (0usize, 0usize);
    for chunk in bytes.utf8_chunks() {
        good += chunk.valid().chars().filter(|c| !c.is_ascii()).count();
        if !chunk.invalid().is_empty() {
            bad += 1;
        }
    }
    good > bad * 4
}

/// The encoding a page names in `<meta charset=...>`, `content="...; charset=..."` or its XML
/// declaration.
fn declared_encoding(bytes: &[u8]) -> Option<&'static Encoding> {
    let head: String = bytes.iter().take(4096).map(|&b| b.to_ascii_lowercase() as char).collect();
    let after = |key: &str, within: &str| -> Option<&'static Encoding> {
        let mut from = 0;
        while let Some(at) = head[from..].find(key) {
            let at = from + at;
            from = at + key.len();
            // Only inside the tag that can declare it.
            let tag_start = head[..at].rfind('<')?;
            if !head[tag_start..].starts_with(within) {
                continue;
            }
            let value: String = head[from..].trim_start_matches(['"', '\'', ' ']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_:.".contains(*c)).collect();
            if let Some(e) = Encoding::for_label(value.as_bytes()) {
                // A page that says UTF-16 in plain bytes is not UTF-16.
                return Some(if e == UTF_16LE || e == UTF_16BE { UTF_8 } else { e });
            }
        }
        None
    };
    after("charset=", "<meta").or_else(|| after("encoding=", "<?xml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: &str = "caf\u{E9} na\u{EF}ve r\u{E9}sum\u{E9} \u{201C}quoted\u{201D} \u{20AC}5\r\nsecond line";

    #[test]
    fn reads_the_encodings_people_have() {
        let ansi = encoding_rs::WINDOWS_1252.encode(WORDS).0.into_owned();
        assert!(std::str::from_utf8(&ansi).is_err());
        assert_eq!(decode_text(&ansi, 1252), WORDS);
        assert_eq!(decode_text(&ansi, 65001), WORDS);
        assert_eq!(decode_text(WORDS.as_bytes(), 1252), WORDS);
        let with_mark = [b"\xEF\xBB\xBF".as_slice(), WORDS.as_bytes()].concat();
        assert_eq!(decode_text(&with_mark, 1252), WORDS);
        let le: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let be: Vec<u8> = WORDS.encode_utf16().flat_map(u16::to_be_bytes).collect();
        assert_eq!(decode_text(&[b"\xFF\xFE".as_slice(), &le].concat(), 1252), WORDS);
        assert_eq!(decode_text(&[b"\xFE\xFF".as_slice(), &be].concat(), 1252), WORDS);
        assert_eq!(decode_text(&le, 1252), WORDS);
        assert_eq!(decode_text(&be, 1252), WORDS);
        // The computer's code page is used: Cyrillic on a Russian system.
        let cyrillic = encoding_rs::WINDOWS_1251.encode("\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}").0.into_owned();
        assert_eq!(decode_text(&cyrillic, 1251), "\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}");
        // One damaged byte does not turn a UTF-8 file into nonsense.
        let mut damaged = "\u{E9}\u{E8}\u{EA}\u{EB}\u{E0}\u{E2} ".repeat(3).into_bytes();
        damaged.push(0xFF);
        assert!(decode_text(&damaged, 1252).starts_with("\u{E9}\u{E8}"));
    }

    #[test]
    fn a_web_page_is_read_in_the_encoding_it_names() {
        for head in ["<meta charset=\"windows-1251\">", "<meta http-equiv='Content-Type' content='text/html; charset=windows-1251'>", "<?xml version=\"1.0\" encoding=\"windows-1251\"?>"] {
            let page = format!("<html><head>{head}</head><body><p>\u{41C}\u{438}\u{440}</p></body></html>");
            let bytes = encoding_rs::WINDOWS_1251.encode(&page).0.into_owned();
            assert_eq!(decode_html(&bytes, 1252), page, "{head}");
        }
        // The words "charset=" in the text of the page declare nothing.
        let page = "<html><body><p>charset=koi8-r is \u{E9}</p></body></html>";
        assert_eq!(decode_html(page.as_bytes(), 1252), page);
    }
}
