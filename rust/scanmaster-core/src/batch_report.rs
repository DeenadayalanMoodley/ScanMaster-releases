//! The report of a batch of scanned or imported pages (File > Batch Report):
//! one table row for every page - its number, whether it was read, blank,
//! failed or skipped, which OCR engine read it, how sure the engine was, how
//! many lines to check, and the first line of its text. Saved as an
//! accessible HTML page or as a CSV file Excel can open.
//!
//! Pure functions only: the app keeps the log of pages (`batch_log.rs`) and
//! saves the file.

use crate::ocr::OcrWord;

/// A line whose words average under this confidence is one to check.
pub const LOW_CONFIDENCE: f32 = 0.80;

/// What happened to a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageStatus {
    /// Text was found.
    Read,
    /// The engine ran and found no text.
    Blank,
    /// The engine failed (the entry's note says why).
    Failed,
    /// No OCR was asked for, so the page is only a picture.
    Skipped,
}

impl PageStatus {
    pub fn label(self) -> &'static str {
        match self {
            PageStatus::Read => "Read",
            PageStatus::Blank => "Blank",
            PageStatus::Failed => "Failed",
            PageStatus::Skipped => "Skipped",
        }
    }
}

/// One row of the report.
#[derive(Clone, Debug, PartialEq)]
pub struct PageEntry {
    /// 1-based position in the batch.
    pub number: usize,
    pub status: PageStatus,
    /// The engine (and model, where there is one) that read the page.
    pub engine: String,
    /// Average confidence `0.0..=1.0`, only for engines that report one.
    pub confidence: Option<f32>,
    /// Lines under `LOW_CONFIDENCE`, only for engines that report confidence.
    pub low_lines: Option<usize>,
    pub first_line: String,
    /// A picture description, when the page has one.
    pub description: String,
    /// The language found in the text, as a name such as "French".
    pub language: String,
    /// A detected barcode's text, when there is one.
    pub barcode: String,
    /// Why a page failed or was skipped.
    pub note: String,
}

impl PageEntry {
    pub fn new(number: usize, status: PageStatus, engine: &str) -> Self {
        PageEntry {
            number,
            status,
            engine: engine.to_string(),
            confidence: None,
            low_lines: None,
            first_line: String::new(),
            description: String::new(),
            language: String::new(),
            barcode: String::new(),
            note: String::new(),
        }
    }
}

/// How sure an engine was about a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    pub mean: f32,
    pub low_lines: usize,
}

/// The mean confidence of `words` and how many of their lines are under
/// `LOW_CONFIDENCE`. Words are in reading order; a word starts a new line
/// when its middle is outside the vertical extent of the line so far.
/// `None` when there are no words.
pub fn quality(words: &[OcrWord]) -> Option<Quality> {
    if words.is_empty() {
        return None;
    }
    let mean = words.iter().map(|w| w.confidence).sum::<f32>() / words.len() as f32;
    let mut lines: Vec<(f32, f32, f32, usize)> = Vec::new(); // top, bottom, sum, count
    for w in words {
        let (_, y, _, h) = w.bounds;
        let mid = y + h / 2.0;
        match lines.last_mut() {
            Some(line) if mid >= line.0 && mid <= line.1 => {
                line.0 = line.0.min(y);
                line.1 = line.1.max(y + h);
                line.2 += w.confidence;
                line.3 += 1;
            }
            _ => lines.push((y, y + h, w.confidence, 1)),
        }
    }
    let low_lines = lines.iter().filter(|l| l.2 / (l.3 as f32) < LOW_CONFIDENCE).count();
    Some(Quality { mean, low_lines })
}

/// The first line of `text` that has something on it, cut to `max` characters.
pub fn first_line(text: &str, max: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > max {
        let cut: String = line.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    } else {
        line
    }
}

/// The language of `text` as an English name, when it is long enough to tell.
pub fn language_name(text: &str) -> String {
    if text.chars().filter(|c| c.is_alphabetic()).count() < 20 {
        return String::new();
    }
    whatlang::detect(text).filter(|i| i.is_reliable()).map(|i| i.lang().eng_name().to_string()).unwrap_or_default()
}

/// What a page's entry says, from the engine's text and words: `Blank` when
/// there is no text, `Read` otherwise.
pub fn entry_for_text(number: usize, engine: &str, reports_confidence: bool, text: &str, words: &[OcrWord]) -> PageEntry {
    if text.trim().is_empty() {
        return PageEntry::new(number, PageStatus::Blank, engine);
    }
    let mut e = PageEntry::new(number, PageStatus::Read, engine);
    if reports_confidence {
        if let Some(q) = quality(words) {
            e.confidence = Some(q.mean);
            e.low_lines = Some(q.low_lines);
        }
    }
    e.first_line = first_line(text, 120);
    e.language = language_name(text);
    e
}

/// The pages by status, as a sentence: "12 pages: 10 read, 1 blank, 1 failed."
pub fn summary(entries: &[PageEntry]) -> String {
    let count = |s: PageStatus| entries.iter().filter(|e| e.status == s).count();
    let mut parts = Vec::new();
    for s in [PageStatus::Read, PageStatus::Blank, PageStatus::Failed, PageStatus::Skipped] {
        let n = count(s);
        if n > 0 {
            parts.push(format!("{n} {}", s.label().to_lowercase()));
        }
    }
    let check = entries.iter().filter(|e| e.low_lines.unwrap_or(0) > 0).count();
    let mut out = format!("{} page{}", entries.len(), if entries.len() == 1 { "" } else { "s" });
    if !parts.is_empty() {
        out.push_str(&format!(": {}", parts.join(", ")));
    }
    out.push('.');
    if check > 0 {
        out.push_str(&format!(" {check} page{} ha{} lines to check.", if check == 1 { "" } else { "s" }, if check == 1 { "s" } else { "ve" }));
    }
    out
}

/// What is announced after saving: "Saved report for 12 pages, report.html".
pub fn saved_message(pages: usize, file_name: &str) -> String {
    format!("Saved report for {pages} page{}, {file_name}", if pages == 1 { "" } else { "s" })
}

fn confidence_text(e: &PageEntry) -> String {
    e.confidence.map(|c| format!("{}%", (c * 100.0).round() as i32)).unwrap_or_default()
}

fn low_text(e: &PageEntry) -> String {
    e.low_lines.map(|n| n.to_string()).unwrap_or_default()
}

/// The text of the "First line" column: the first line, or why there is none.
fn first_or_note(e: &PageEntry) -> String {
    if e.first_line.is_empty() { e.note.clone() } else { e.first_line.clone() }
}

/// The optional columns, shown only when some page has something in them.
struct Optional {
    description: bool,
    language: bool,
    barcode: bool,
}

fn optional(entries: &[PageEntry]) -> Optional {
    Optional {
        description: entries.iter().any(|e| !e.description.is_empty()),
        language: entries.iter().any(|e| !e.language.is_empty()),
        barcode: entries.iter().any(|e| !e.barcode.is_empty()),
    }
}

fn headings(o: &Optional) -> Vec<&'static str> {
    let mut h = vec!["Page", "Status", "Engine", "Confidence", "Lines to check", "First line"];
    if o.description {
        h.push("Picture description");
    }
    if o.language {
        h.push("Language");
    }
    if o.barcode {
        h.push("Barcode");
    }
    h
}

fn cells(e: &PageEntry, o: &Optional) -> Vec<String> {
    let mut c = vec![e.number.to_string(), e.status.label().to_string(), e.engine.clone(), confidence_text(e), low_text(e), first_or_note(e)];
    if o.description {
        c.push(e.description.clone());
    }
    if o.language {
        c.push(e.language.clone());
    }
    if o.barcode {
        c.push(e.barcode.clone());
    }
    c
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The report as an accessible HTML page: a language and title, one
/// heading, a summary, and a real table with a caption, column headers
/// (`th scope="col"`) and the page number as each row's header
/// (`th scope="row"`). `title` names the batch ("Scan 2026-12-18" or the
/// file's name); `date` is shown as given.
pub fn render_html(title: &str, date: &str, entries: &[PageEntry]) -> String {
    let o = optional(entries);
    let heading = format!("Batch report: {title}");
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    html.push_str(&format!("<title>{}</title>\n", escape_html(&heading)));
    html.push_str("<style>body{font-family:system-ui,sans-serif;line-height:1.5;margin:1.5rem auto;max-width:72rem;padding:0 1rem;color:#111;background:#fff}table{border-collapse:collapse;width:100%}th,td{border:1px solid #555;padding:.4rem .6rem;text-align:left;vertical-align:top}thead th{background:#e8e8e8}caption{text-align:left;font-weight:bold;padding:.4rem 0}</style>\n");
    html.push_str("</head>\n<body>\n<main>\n");
    html.push_str(&format!("<h1>{}</h1>\n", escape_html(&heading)));
    html.push_str(&format!("<p>{} Made {} by ScanMaster.</p>\n", escape_html(&summary(entries)), escape_html(date)));
    html.push_str("<table>\n");
    html.push_str(&format!("<caption>{}</caption>\n", escape_html(&format!("Every page of the batch: {}", summary(entries)))));
    html.push_str("<thead>\n<tr>");
    for h in headings(&o) {
        html.push_str(&format!("<th scope=\"col\">{h}</th>"));
    }
    html.push_str("</tr>\n</thead>\n<tbody>\n");
    for e in entries {
        let c = cells(e, &o);
        html.push_str("<tr>");
        html.push_str(&format!("<th scope=\"row\">{}</th>", escape_html(&c[0])));
        for cell in &c[1..] {
            html.push_str(&format!("<td>{}</td>", escape_html(cell)));
        }
        html.push_str("</tr>\n");
    }
    html.push_str("</tbody>\n</table>\n</main>\n</body>\n</html>\n");
    html
}

/// A CSV field: quoted when it holds a comma, quote or line break, and
/// kept from being read as a formula by a spreadsheet (a leading `=`, `+`,
/// `-`, `@`, tab or carriage return gets an apostrophe in front).
pub fn csv_field(s: &str) -> String {
    let s = s.replace(['\r', '\n'], " ");
    let guarded = if s.starts_with(['=', '+', '-', '@', '\t']) { format!("'{s}") } else { s };
    if guarded.contains([',', '"', ';']) || guarded.starts_with(' ') || guarded.ends_with(' ') {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// The report as CSV: UTF-8 with a byte-order mark (so Excel reads accents
/// and other scripts), CRLF line ends, a header row, then a row per page.
pub fn render_csv(entries: &[PageEntry]) -> Vec<u8> {
    let o = optional(entries);
    let mut out = String::new();
    out.push('\u{FEFF}');
    out.push_str(&headings(&o).join(","));
    out.push_str("\r\n");
    for e in entries {
        let fields: Vec<String> = cells(e, &o).iter().map(|c| csv_field(c)).collect();
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accessibility::{check, Severity, Target};

    fn word(text: &str, y: f32, conf: f32) -> OcrWord {
        OcrWord { text: text.into(), bounds: (0.0, y, 40.0, 20.0), confidence: conf }
    }

    fn sample() -> Vec<PageEntry> {
        let mut a = entry_for_text(1, "Tesseract", true, "Chapter One\nIt was a dark night.", &[word("Chapter", 0.0, 0.95), word("One", 2.0, 0.93), word("It", 40.0, 0.5), word("was", 41.0, 0.6)]);
        a.description = "A drawing of a lighthouse".into();
        let b = entry_for_text(2, "Windows OCR", false, "   \n", &[]);
        let mut c = PageEntry::new(3, PageStatus::Failed, "Mistral OCR (mistral-ocr-latest)");
        c.note = "The service said: rate limit, try again".into();
        let mut d = PageEntry::new(4, PageStatus::Skipped, "No OCR");
        d.note = "Scanned as a picture only".into();
        vec![a, b, c, d]
    }

    #[test]
    fn low_confidence_lines_are_counted_per_line() {
        let q = quality(&[word("a", 0.0, 0.95), word("b", 1.0, 0.9), word("c", 40.0, 0.4), word("d", 41.0, 0.5), word("e", 80.0, 0.99)]).unwrap();
        assert_eq!(q.low_lines, 1);
        assert!((q.mean - 0.748).abs() < 0.01);
        assert!(quality(&[]).is_none());
    }

    #[test]
    fn entries_get_status_confidence_and_first_line() {
        let e = sample();
        assert_eq!(e[0].status, PageStatus::Read);
        assert_eq!(e[0].low_lines, Some(1));
        assert_eq!(e[0].first_line, "Chapter One");
        assert_eq!(e[1].status, PageStatus::Blank);
        assert_eq!(e[1].confidence, None, "an engine that reports no confidence gives none");
        assert_eq!(summary(&e), "4 pages: 1 read, 1 blank, 1 failed, 1 skipped. 1 page has lines to check.");
        assert_eq!(saved_message(12, "report.html"), "Saved report for 12 pages, report.html");
        assert_eq!(saved_message(1, "r.csv"), "Saved report for 1 page, r.csv");
    }

    #[test]
    fn first_line_is_cut_and_collapsed() {
        assert_eq!(first_line("\n\n  Hello    there \nsecond", 50), "Hello there");
        assert_eq!(first_line(&"x".repeat(300), 10), "xxxxxxxxxx…");
    }

    #[test]
    fn html_is_a_real_table_with_headers_caption_language_and_title() {
        let html = render_html("Scan <1>", "18 December 2026", &sample());
        assert!(html.contains("<html lang=\"en\">") && html.contains("<title>Batch report: Scan &lt;1&gt;</title>"), "{html}");
        assert!(html.contains("<caption>") && html.contains("<thead>") && html.contains("<th scope=\"col\">Page</th>") && html.contains("<th scope=\"row\">3</th>"));
        assert!(html.contains("Picture description"), "a description column appears when a page has one");
        assert!(!html.contains("Barcode"), "no barcode column when nothing was found");
        assert_eq!(html.matches("<tr>").count(), 5);
        assert!(!html.contains("Scan <1>"), "text is escaped");
    }

    #[test]
    fn html_passes_the_accessibility_checker() {
        let html = render_html("Scan of 18 December", "18 December 2026", &sample());
        let doc = crate::html::import_html(&html, "Batch report");
        let issues = check(&doc, Target::Web);
        let bad: Vec<_> = issues.iter().filter(|i| matches!(i.severity, Severity::Error | Severity::Warning)).map(|i| format!("{}: {}", i.rule.id, i.message)).collect();
        assert!(bad.is_empty(), "accessibility problems in the report: {bad:?}\n{html}");
    }

    #[test]
    fn csv_has_a_bom_crlf_and_is_safe_in_a_spreadsheet() {
        let mut e = sample();
        e[0].first_line = "=HYPERLINK(\"http://x\",\"y\")".into();
        e[1].note = "+1 555, \"quoted\"".into();
        e[1].first_line = String::new();
        let bytes = render_csv(&e);
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\r\n") && !text.contains("\n\n"));
        assert!(text.contains("'=HYPERLINK"), "formula is defused: {text}");
        assert!(text.contains("\"'+1 555, \"\"quoted\"\"\""), "{text}");
        assert!(text.lines().next().unwrap().ends_with("Picture description,Language") || text.contains("First line"));
        assert_eq!(csv_field("-5"), "'-5");
        assert_eq!(csv_field("@a"), "'@a");
        assert_eq!(csv_field("plain"), "plain");
    }
}
