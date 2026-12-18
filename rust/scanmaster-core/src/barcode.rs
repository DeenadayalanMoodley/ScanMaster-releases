//! Barcodes and QR codes found on a scanned page, read offline with the `rxing` crate (Apache-2.0).
//!
//! What a code holds is only ever *described* ("a web address"); nothing is opened, visited or dialled, and the
//! contents are never spoken by the page announcement - they are shown, one note per code, where the user asks.
//! The pictures come from scanners, cameras and other people's files, so reading is defensive: the size is checked
//! before decoding, a very large page is shrunk, and a panic inside the reader is caught and means "no codes".

use std::panic::{catch_unwind, AssertUnwindSafe};

/// The most codes kept for one page.
pub const MAX_CODES: usize = 40;
/// The most characters of one code's contents kept.
pub const MAX_CONTENT_CHARS: usize = 4096;
/// Pictures with more pixels than this are not read at all.
const MAX_PIXELS: u64 = 250_000_000;
/// A page is shrunk so its longer side is at most this (barcodes on a 600 dpi A4 are still large enough).
const MAX_SIDE: u32 = 3600;

/// One code found on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    /// "QR code", "barcode (EAN-13)" and so on, for the user.
    pub kind: String,
    pub is_qr: bool,
    /// What it holds in a few words: "a web address".
    pub what: String,
    /// More about it when the payload could be taken apart ("Wi-Fi network named Home, security WPA").
    pub detail: String,
    /// The contents exactly as read (capped at [`MAX_CONTENT_CHARS`]).
    pub text: String,
}

/// Reads every code in a picture file (PNG, JPEG, BMP, TIFF, ...). Never panics; a bad picture gives none.
pub fn read_codes_in_image(bytes: &[u8]) -> Vec<Code> {
    catch_unwind(AssertUnwindSafe(|| read_inner(bytes))).unwrap_or_default()
}

fn read_inner(bytes: &[u8]) -> Vec<Code> {
    use image::ImageReader;
    let Ok(reader) = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else { return Vec::new() };
    let Ok((w, h)) = reader.into_dimensions() else { return Vec::new() };
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Vec::new();
    }
    let Ok(mut reader) = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else { return Vec::new() };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1536 * 1024 * 1024);
    reader.limits(limits);
    let Ok(img) = reader.decode() else { return Vec::new() };
    let mut gray = img.to_luma8();
    drop(img);
    let longest = gray.width().max(gray.height());
    if longest > MAX_SIDE {
        let scale = f64::from(MAX_SIDE) / f64::from(longest);
        let nw = ((f64::from(gray.width()) * scale) as u32).max(1);
        let nh = ((f64::from(gray.height()) * scale) as u32).max(1);
        gray = image::imageops::resize(&gray, nw, nh, image::imageops::FilterType::Triangle);
    }
    let (w, h) = gray.dimensions();
    read_codes_luma(gray.into_raw(), w, h)
}

/// Reads every code in a grey picture (one byte a pixel, rows top to bottom).
pub fn read_codes_luma(luma: Vec<u8>, width: u32, height: u32) -> Vec<Code> {
    if width == 0 || height == 0 || luma.len() as u64 != u64::from(width) * u64::from(height) {
        return Vec::new();
    }
    let found = catch_unwind(AssertUnwindSafe(|| rxing::helpers::detect_multiple_in_luma(luma, width, height)));
    let Ok(Ok(results)) = found else { return Vec::new() };
    let mut out: Vec<Code> = Vec::new();
    for r in results {
        if out.len() >= MAX_CODES {
            break;
        }
        let (kind, is_qr) = format_name(r.getBarcodeFormat());
        let text: String = r.getText().chars().take(MAX_CONTENT_CHARS).collect();
        if text.trim().is_empty() {
            continue;
        }
        let (what, detail) = classify(&text);
        let code = Code { kind: kind.to_string(), is_qr, what, detail, text };
        if !out.iter().any(|c| c.kind == code.kind && c.text == code.text) {
            out.push(code);
        }
    }
    out
}

/// The name for the user and whether it is a QR-family symbol.
fn format_name(format: &rxing::BarcodeFormat) -> (&'static str, bool) {
    use rxing::BarcodeFormat as F;
    match format {
        F::QR_CODE => ("QR code", true),
        F::MICRO_QR_CODE => ("Micro QR code", true),
        F::RECTANGULAR_MICRO_QR_CODE => ("rectangular QR code", true),
        F::DATA_MATRIX => ("Data Matrix code", false),
        F::AZTEC => ("Aztec code", false),
        F::PDF_417 => ("PDF417 code", false),
        F::MAXICODE => ("MaxiCode", false),
        F::EAN_13 => ("barcode (EAN-13)", false),
        F::EAN_8 => ("barcode (EAN-8)", false),
        F::UPC_A => ("barcode (UPC-A)", false),
        F::UPC_E => ("barcode (UPC-E)", false),
        F::CODE_39 => ("barcode (Code 39)", false),
        F::CODE_93 => ("barcode (Code 93)", false),
        F::CODE_128 => ("barcode (Code 128)", false),
        F::CODABAR => ("barcode (Codabar)", false),
        F::ITF => ("barcode (ITF)", false),
        F::RSS_14 => ("barcode (GS1 DataBar)", false),
        F::RSS_EXPANDED => ("barcode (GS1 DataBar Expanded)", false),
        _ => ("barcode", false),
    }
}

/// Whether `digits` (all ASCII digits) has a correct GS1 check digit (EAN-8, UPC-A, EAN-13, GTIN-14).
pub fn gtin_check_ok(digits: &str) -> bool {
    let n = digits.len();
    if ![8, 12, 13, 14].contains(&n) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let d: Vec<u32> = digits.bytes().map(|b| u32::from(b - b'0')).collect();
    let sum: u32 = d[..n - 1].iter().rev().enumerate().map(|(i, v)| if i % 2 == 0 { v * 3 } else { *v }).sum();
    (10 - sum % 10) % 10 == d[n - 1]
}

/// Whether `d` (digits only) is shaped like a USPS tracking number: 20 or 22 digits starting 91-95, or the longer
/// forms starting with the 420 + ZIP routing prefix. A guess from the shape alone, and the note says so.
fn usps_shape(d: &str) -> bool {
    match d.len() {
        20 | 22 => ["91", "92", "93", "94", "95"].iter().any(|p| d.starts_with(p)),
        26 | 30 | 31 | 34 => d.starts_with("420"),
        _ => false,
    }
}

/// The few-word description and the more detailed line for one code's contents. Never contacts anything.
pub fn classify(text: &str) -> (String, String) {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    let starts = |p: &str| lower.starts_with(p);
    if starts("http://") || starts("https://") || starts("www.") {
        return ("a web address".into(), format!("web address, not opened: {}", host_of(t)));
    }
    if starts("wifi:") {
        let name = field(t, "S:").unwrap_or_default();
        let kind = field(t, "T:").unwrap_or_default();
        let mut d = String::from("Wi-Fi network");
        if !name.is_empty() {
            d.push_str(&format!(" named {name}"));
        }
        if !kind.is_empty() {
            d.push_str(&format!(", security {kind}"));
        }
        if field(t, "P:").is_some_and(|p| !p.is_empty()) {
            d.push_str(", with a password");
        }
        return ("a Wi-Fi network".into(), d);
    }
    if starts("begin:vcard") || starts("mecard:") {
        let name = vcard_name(t);
        return ("a contact".into(), if name.is_empty() { "contact card".into() } else { format!("contact card for {name}") });
    }
    if starts("begin:vevent") || starts("begin:vcalendar") {
        let title = ical_value(t, "SUMMARY");
        return ("a calendar event".into(), if title.is_empty() { "calendar event".into() } else { format!("calendar event: {title}") });
    }
    if starts("mailto:") || starts("matmsg:") {
        let a = t.split_once(':').map_or("", |x| x.1).split(['?', ';']).next().unwrap_or("").trim();
        return ("an email address".into(), if a.is_empty() { "email".into() } else { format!("email to {a}") });
    }
    if starts("tel:") {
        return ("a phone number".into(), format!("phone number {}", t[4..].trim()));
    }
    if starts("sms:") || starts("smsto:") || starts("mms:") {
        let n = t.split_once(':').map_or("", |x| x.1).split(':').next().unwrap_or("").trim();
        return ("a text message".into(), format!("text message to {n}"));
    }
    if starts("geo:") {
        return ("a map location".into(), format!("map location {}", t[4..].trim()));
    }
    if looks_like_email(t) {
        return ("an email address".into(), format!("email address {t}"));
    }
    let compact: String = t.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if !compact.is_empty() && compact.bytes().all(|b| b.is_ascii_digit()) {
        if usps_shape(&compact) {
            return ("a USPS tracking number".into(), "number shaped like a USPS tracking number (judged from its length and start only)".into());
        }
        if compact.len() == 13 && (compact.starts_with("978") || compact.starts_with("979")) && gtin_check_ok(&compact) {
            return ("a book number (ISBN)".into(), format!("book number, ISBN {compact}"));
        }
        if gtin_check_ok(&compact) {
            return ("a product number".into(), format!("product number (GTIN {compact})"));
        }
        return ("a number".into(), format!("number {compact}"));
    }
    if t.starts_with("(01)") || t.starts_with("]C1") || t.contains('\u{1d}') || is_gs1_parenthesised(t) {
        return ("GS1 data".into(), "GS1 data: product, batch or date fields".into());
    }
    ("text".into(), "plain text".into())
}

fn is_gs1_parenthesised(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() > 4 && b[0] == b'(' && b[1].is_ascii_digit() && b[2].is_ascii_digit() && (b[3] == b')' || (b[3].is_ascii_digit() && b[4] == b')'))
}

fn looks_like_email(t: &str) -> bool {
    if t.contains(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = t.split_once('@') else { return false };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !domain.contains('@')
}

/// The host of a web address, for the note ("example.com").
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit('@').next().unwrap_or(host);
    host.chars().take(120).collect()
}

/// A `KEY:value;` field of a Wi-Fi style payload, with `\;` and `\\` escapes undone.
fn field(t: &str, key: &str) -> Option<String> {
    let body = t.split_once(':').map_or(t, |x| x.1);
    let chars: Vec<char> = body.chars().collect();
    let k: Vec<char> = key.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i..].starts_with(&k) {
            let mut out = String::new();
            let mut j = i + k.len();
            while j < chars.len() && chars[j] != ';' {
                if chars[j] == '\\' && j + 1 < chars.len() {
                    j += 1;
                }
                out.push(chars[j]);
                j += 1;
            }
            return Some(out);
        }
        // Skip to the start of the next field.
        while i < chars.len() && chars[i] != ';' {
            if chars[i] == '\\' {
                i += 1;
            }
            i += 1;
        }
        i += 1;
    }
    None
}

fn vcard_name(t: &str) -> String {
    for line in t.lines() {
        let l = line.trim();
        if l.len() > 3 && l.is_char_boundary(3) && l[..3].eq_ignore_ascii_case("FN:") {
            return l[3..].trim().to_string();
        }
    }
    if let Some(v) = field(t, "N:") {
        return v.split(',').rev().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    }
    String::new()
}

fn ical_value(t: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    for line in t.lines() {
        let l = line.trim();
        if l.len() >= prefix.len() && l.is_char_boundary(prefix.len()) && l[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            return l[prefix.len()..].trim().to_string();
        }
    }
    String::new()
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// "a, b and c".
fn join_phrases(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        n => format!("{} and {}", items[..n - 1].join(", "), items[n - 1]),
    }
}

/// The one sentence announced after a page is read; empty when no code was found. It names how many codes and what
/// each holds, never what they say. `show_key` is how the user opens the page information ("Alt+Enter").
pub fn announcement(codes: &[Code], show_key: &str) -> String {
    let n = codes.len();
    if n == 0 {
        return String::new();
    }
    if n == 1 {
        return format!("1 {}: {}. {show_key} shows it.", codes[0].kind, codes[0].what);
    }
    let noun = if codes.iter().all(|c| c.is_qr) {
        "QR codes"
    } else if codes.iter().all(|c| c.kind.starts_with("barcode")) {
        "barcodes"
    } else {
        "codes"
    };
    let mut list = join_phrases(&codes.iter().take(4).map(|c| c.what.clone()).collect::<Vec<_>>());
    if n > 4 {
        list.push_str(&format!(" and {} more", n - 4));
    }
    format!("{n} {noun}: {list}. {show_key} shows them.")
}

impl Code {
    /// The line for one code's note: what it is.
    fn what_line(&self) -> String {
        if self.detail.is_empty() {
            capitalised(&self.what)
        } else {
            capitalised(&self.detail)
        }
    }

    /// For the Batch Report's barcode column.
    pub fn report_text(&self) -> String {
        format!("{}: {}", self.kind, self.text.replace(['\r', '\n'], " "))
    }
}

/// One note per code, for the page information: what it is, then its contents to read or copy.
pub fn notes(codes: &[Code]) -> Vec<String> {
    let n = codes.len();
    codes
        .iter()
        .enumerate()
        .map(|(i, c)| format!("{} {} of {}: {}. Contents: {}", capitalised(&c.kind), i + 1, n, c.what_line(), c.text.replace(['\r', '\n'], " ")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> String {
        classify(text).0
    }

    fn code(is_qr: bool, k: &str, text: &str) -> Code {
        let (what, detail) = classify(text);
        Code { kind: k.into(), is_qr, what, detail, text: text.into() }
    }

    #[test]
    fn payloads_are_recognised_without_opening_anything() {
        assert_eq!(kind("https://example.com/a?b=1"), "a web address");
        assert_eq!(kind("WIFI:T:WPA;S:Home Net;P:secret;;"), "a Wi-Fi network");
        assert_eq!(classify("WIFI:T:WPA;S:Home Net;P:secret;;").1, "Wi-Fi network named Home Net, security WPA, with a password");
        assert_eq!(kind("BEGIN:VCARD\nVERSION:3.0\nFN:Ada Lovelace\nEND:VCARD"), "a contact");
        assert_eq!(classify("BEGIN:VCARD\nFN:Ada Lovelace\nEND:VCARD").1, "contact card for Ada Lovelace");
        assert_eq!(kind("MECARD:N:Lovelace,Ada;TEL:123;;"), "a contact");
        assert_eq!(kind("mailto:a@b.org?subject=x"), "an email address");
        assert_eq!(kind("tel:+15551234567"), "a phone number");
        assert_eq!(kind("smsto:555:hi"), "a text message");
        assert_eq!(kind("BEGIN:VEVENT\nSUMMARY:Lunch\nEND:VEVENT"), "a calendar event");
        assert_eq!(kind("geo:48.2,16.3"), "a map location");
        assert_eq!(kind("a@b.org"), "an email address");
        assert_eq!(kind("hello there"), "text");
    }

    #[test]
    fn numbers_are_told_apart() {
        assert_eq!(kind("9780306406157"), "a book number (ISBN)");
        assert_eq!(kind("4006381333931"), "a product number");
        assert_eq!(kind("4006381333932"), "a number");
        assert_eq!(kind("9400111899223197428490"), "a USPS tracking number");
        assert_eq!(kind("(01)09506000134352(10)A1"), "GS1 data");
        assert!(gtin_check_ok("036000291452"));
        assert!(!gtin_check_ok("036000291453"));
    }

    #[test]
    fn announcement_names_kinds_never_contents() {
        let c = code(true, "QR code", "https://secret.example/token123");
        let s = announcement(&[c.clone()], "Alt+Enter");
        assert_eq!(s, "1 QR code: a web address. Alt+Enter shows it.");
        assert!(!s.contains("secret") && !s.contains("token"));
        let w = code(true, "QR code", "WIFI:S:x;;");
        let b = code(false, "barcode (EAN-13)", "4006381333931");
        let s = announcement(&[c, w, b], "Alt+Enter");
        assert_eq!(s, "3 codes: a web address, a Wi-Fi network and a product number. Alt+Enter shows them.");
        assert_eq!(announcement(&[], "Alt+Enter"), "");
    }

    #[test]
    fn notes_hold_the_contents() {
        let n = notes(&[code(true, "QR code", "https://example.com/x")]);
        assert_eq!(n, vec!["QR code 1 of 1: Web address, not opened: example.com. Contents: https://example.com/x".to_string()]);
    }

    #[test]
    fn crafted_input_never_panics() {
        assert!(read_codes_in_image(&[]).is_empty());
        assert!(read_codes_in_image(b"not a picture").is_empty());
        assert!(read_codes_luma(vec![0; 10], 100, 100).is_empty());
        assert!(read_codes_luma(Vec::new(), 0, 0).is_empty());
        // A PNG header that claims an enormous size.
        let mut huge = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        huge.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 8, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(read_codes_in_image(&huge).is_empty());
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use rxing::{BarcodeFormat, MultiFormatWriter, Writer};

    /// A page-sized white picture with `contents` drawn as a code, with a quiet margin, as a PNG.
    fn page_with(format: BarcodeFormat, contents: &str, w: u32, h: u32) -> Vec<u8> {
        let m = MultiFormatWriter::default().encode(contents, &format, w as i32, h as i32).expect("encode");
        let (mw, mh) = (m.getWidth(), m.getHeight());
        let (pw, ph) = (mw + 80, mh + 80);
        let mut img = image::GrayImage::from_pixel(pw, ph, image::Luma([255]));
        for y in 0..mh {
            for x in 0..mw {
                if m.get(x, y) {
                    img.put_pixel(x + 40, y + 40, image::Luma([0]));
                }
            }
        }
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn reads_a_qr_code_and_a_barcode() {
        let qr = page_with(BarcodeFormat::QR_CODE, "https://example.com/hello", 300, 300);
        let found = read_codes_in_image(&qr);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].kind, "QR code");
        assert_eq!(found[0].what, "a web address");
        assert_eq!(found[0].text, "https://example.com/hello");
        let ean = page_with(BarcodeFormat::EAN_13, "4006381333931", 400, 150);
        let found = read_codes_in_image(&ean);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].what, "a product number");
    }

    #[test]
    fn mutated_pictures_never_panic() {
        let base = page_with(BarcodeFormat::QR_CODE, "WIFI:T:WPA;S:Net;P:pw;;", 260, 260);
        // Flip bytes and cut the file at many places and with several seeds; reading must always come back.
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..300 {
            let mut b = base.clone();
            let flips = 1 + (next() % 12) as usize;
            for _ in 0..flips {
                let i = (next() as usize) % b.len();
                b[i] = next() as u8;
            }
            if round % 3 == 0 {
                let cut = (next() as usize) % b.len();
                b.truncate(cut);
            }
            let _ = read_codes_in_image(&b);
        }
        // Noise and extreme shapes in the grey reader.
        for (w, h) in [(1u32, 1u32), (1, 4000), (4000, 1), (37, 41), (640, 480)] {
            let px: Vec<u8> = (0..(w * h)).map(|_| next() as u8).collect();
            let _ = read_codes_luma(px, w, h);
        }
        let _ = read_codes_luma(vec![255; 500 * 500], 500, 500);
        let _ = read_codes_luma(vec![0; 500 * 500], 500, 500);
    }
}

#[cfg(test)]
mod sample_pages {
    use super::*;
    use rxing::{BarcodeFormat, MultiFormatWriter, Writer};

    /// Writes `qr.png` into the folder named by SCANMASTER_SAMPLE_DIR, for the end-to-end test.
    #[test]
    #[ignore]
    fn write_sample_qr_page() {
        let dir = std::env::var("SCANMASTER_SAMPLE_DIR").expect("SCANMASTER_SAMPLE_DIR");
        let m = MultiFormatWriter::default().encode("https://example.com/scanmaster-e2e", &BarcodeFormat::QR_CODE, 300, 300).unwrap();
        let mut img = image::GrayImage::from_pixel(m.getWidth() + 200, m.getHeight() + 200, image::Luma([255]));
        for y in 0..m.getHeight() {
            for x in 0..m.getWidth() {
                if m.get(x, y) {
                    img.put_pixel(x + 100, y + 100, image::Luma([0]));
                }
            }
        }
        img.save(std::path::Path::new(&dir).join("qr.png")).unwrap();
    }
}
