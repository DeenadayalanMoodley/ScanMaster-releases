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

/// An encoding the user can choose to read a file as: its `encoding_rs` label and what it is called.
pub struct EncodingChoice {
    pub label: &'static str,
    pub name: &'static str,
}

/// The encodings offered when a file reads as nonsense, the usual ones first.
pub const ENCODING_CHOICES: &[EncodingChoice] = &[
    EncodingChoice { label: "utf-8", name: "Unicode (UTF-8)" },
    EncodingChoice { label: "windows-1252", name: "Western European (Windows 1252)" },
    EncodingChoice { label: "utf-16le", name: "Unicode (UTF-16, little endian)" },
    EncodingChoice { label: "utf-16be", name: "Unicode (UTF-16, big endian)" },
    EncodingChoice { label: "windows-1250", name: "Central European (Windows 1250)" },
    EncodingChoice { label: "windows-1251", name: "Cyrillic (Windows 1251)" },
    EncodingChoice { label: "koi8-r", name: "Cyrillic (KOI8-R)" },
    EncodingChoice { label: "windows-1253", name: "Greek (Windows 1253)" },
    EncodingChoice { label: "windows-1254", name: "Turkish (Windows 1254)" },
    EncodingChoice { label: "windows-1255", name: "Hebrew (Windows 1255)" },
    EncodingChoice { label: "windows-1256", name: "Arabic (Windows 1256)" },
    EncodingChoice { label: "windows-1257", name: "Baltic (Windows 1257)" },
    EncodingChoice { label: "windows-1258", name: "Vietnamese (Windows 1258)" },
    EncodingChoice { label: "windows-874", name: "Thai (Windows 874)" },
    EncodingChoice { label: "shift_jis", name: "Japanese (Shift JIS)" },
    EncodingChoice { label: "euc-jp", name: "Japanese (EUC-JP)" },
    EncodingChoice { label: "gb18030", name: "Chinese, Simplified (GB 18030)" },
    EncodingChoice { label: "big5", name: "Chinese, Traditional (Big5)" },
    EncodingChoice { label: "euc-kr", name: "Korean (EUC-KR)" },
    EncodingChoice { label: "macintosh", name: "Mac Roman (Macintosh)" },
];

/// The bytes as text in the encoding the user chose (by `label`, one of [`ENCODING_CHOICES`]), whatever
/// the file says about itself. A byte order mark of that same encoding is dropped. `None` for an unknown label.
pub fn decode_as(bytes: &[u8], label: &str) -> Option<String> {
    let encoding = Encoding::for_label(label.as_bytes())?;
    Some(encoding.decode_with_bom_removal(bytes).0.into_owned())
}

/// Whether `text` reads like a file opened in the wrong encoding: replacement characters where bytes
/// were not understood, or the telltale pairs UTF-8 makes when read as Windows 1252 ("Ã©", "â€™", "Â ").
pub fn looks_garbled(text: &str) -> bool {
    let sample: String = text.chars().take(20_000).collect();
    let replaced = sample.matches('\u{FFFD}').count();
    if replaced >= 3 || (replaced >= 1 && replaced * 200 >= sample.chars().count()) {
        return true;
    }
    let mut pairs = 0usize;
    let chars: Vec<char> = sample.chars().collect();
    for w in chars.windows(2) {
        let (a, b) = (w[0], w[1]);
        let lead = matches!(a, '\u{C2}'..='\u{DF}'); // Â..ß: the first byte of a two-byte UTF-8 letter
        let tail = matches!(b, '\u{80}'..='\u{BF}' | '\u{2018}'..='\u{203A}' | '\u{20AC}' | '\u{192}' | '\u{2C6}' | '\u{160}' | '\u{152}' | '\u{17D}' | '\u{2DC}' | '\u{161}' | '\u{153}' | '\u{17E}' | '\u{178}');
        if lead && tail || (a == '\u{E2}' && (b == '\u{20AC}' || b == '\u{201A}')) {
            pairs += 1;
        }
    }
    pairs >= 2 && pairs * 400 >= chars.len().max(1) / 4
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
    fn a_chosen_encoding_wins_over_what_the_file_looks_like() {
        // UTF-8 text opened as Windows 1252 reads as nonsense; chosen as UTF-8 it is right.
        let utf8 = "caf\u{E9} \u{201C}na\u{EF}ve\u{201D} r\u{E9}sum\u{E9}".as_bytes();
        let wrong = decode_as(utf8, "windows-1252").unwrap();
        assert!(wrong.contains("Ã©") && looks_garbled(&wrong), "{wrong}");
        assert_eq!(decode_as(utf8, "utf-8").unwrap(), "caf\u{E9} \u{201C}na\u{EF}ve\u{201D} r\u{E9}sum\u{E9}");
        // Cyrillic in Windows 1251 opened as Western European, then chosen right.
        let cyr = encoding_rs::WINDOWS_1251.encode("\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}").0.into_owned();
        assert_eq!(decode_as(&cyr, "windows-1251").unwrap(), "\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}");
        assert_ne!(decode_as(&cyr, "windows-1252").unwrap(), "\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442}");
        // A byte order mark of the chosen encoding is not part of the text; a mark of another does not override the choice.
        assert_eq!(decode_as(b"\xEF\xBB\xBFabc", "utf-8").unwrap(), "abc");
        let le: Vec<u8> = "abc".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_as(&[b"\xFF\xFE".as_slice(), &le].concat(), "utf-16le").unwrap(), "abc");
        assert!(decode_as(b"x", "no-such-encoding").is_none());
    }

    #[test]
    fn every_choice_is_a_real_encoding_with_a_name() {
        let mut seen = std::collections::HashSet::new();
        for c in ENCODING_CHOICES {
            assert!(Encoding::for_label(c.label.as_bytes()).is_some(), "{}", c.label);
            assert!(!c.name.is_empty() && seen.insert(c.label), "{}", c.label);
        }
    }

    #[test]
    fn nonsense_is_told_from_text() {
        assert!(!looks_garbled("Plain English text, with an \u{E9} or two: caf\u{E9} \u{201C}quoted\u{201D}."));
        assert!(!looks_garbled("\u{41F}\u{440}\u{438}\u{432}\u{435}\u{442} \u{43C}\u{438}\u{440}"));
        assert!(!looks_garbled(""));
        // Unknown bytes became replacement characters.
        assert!(looks_garbled("abc \u{FFFD}\u{FFFD}\u{FFFD} def"));
        // UTF-8 read as Windows 1252, and as Windows 1251 text with no pairs of its own is not flagged.
        let mojibake = encoding_rs::WINDOWS_1252.decode("Caf\u{E9} \u{2019}n r\u{E9}sum\u{E9} na\u{EF}ve".as_bytes()).0.into_owned();
        assert!(looks_garbled(&mojibake), "{mojibake}");
        assert!(!looks_garbled("one \u{C9}cole"));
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
