//! The log behind File > Batch Report: one entry for every page that was
//! scanned or imported and read (or not) by OCR since the last batch began.
//!
//! A batch begins when the Scan dialog opens, a PDF is imported with page
//! by page OCR, or a picture is opened. The log lives in memory only; it is
//! the batch you just made, not a property of the document, because pages
//! can later be edited, moved and deleted. Pages read by a document service
//! that takes the whole file at once (Mistral, Mathpix, Datalab or Docling
//! on a PDF) are not logged page by page.

use std::sync::Mutex;

use scanmaster_core::batch_report::{self, PageEntry, PageStatus};
use scanmaster_core::ocr::OcrResult;

use crate::pdf_render::OcrEngineChoice;

struct Batch {
    source: String,
    started: String,
    pages: Vec<PageEntry>,
}

static BATCH: Mutex<Option<Batch>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Batch>> {
    BATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts a new batch, forgetting the last one. `source` names it in the
/// report ("Scan", "Import of book.pdf").
pub(crate) fn begin(source: &str) {
    *lock() = Some(Batch { source: source.to_string(), started: today(), pages: Vec::new() });
}

/// Starts a batch only when none has been started yet (a scan that begins
/// without the dialog having been opened, as in the tests).
pub(crate) fn begin_if_none(source: &str) {
    let mut g = lock();
    if g.is_none() {
        *g = Some(Batch { source: source.to_string(), started: today(), pages: Vec::new() });
    }
}

fn today() -> String {
    // "18 December 2026" from the system clock, in UTC days: enough for a report's date.
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{d} {} {y}", MONTHS[(m as usize).clamp(1, 12) - 1])
}

/// Days since 1970-01-01 to (year, month, day) (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The engine's name for the report, and whether it reports confidence.
pub(crate) fn label(engine: &OcrEngineChoice) -> (String, bool) {
    match engine {
        OcrEngineChoice::Windows => ("Windows OCR".into(), false),
        OcrEngineChoice::Tesseract => ("Tesseract".into(), true),
        OcrEngineChoice::Paddle => ("PaddleOCR".into(), true),
        OcrEngineChoice::Mistral { model, .. } => (if model.is_empty() { "Mistral OCR".into() } else { format!("Mistral OCR ({model})") }, false),
        OcrEngineChoice::Mathpix { .. } => ("Mathpix".into(), false),
        OcrEngineChoice::Datalab { .. } => ("Datalab".into(), false),
        OcrEngineChoice::Docling { .. } => ("Docling".into(), false),
        OcrEngineChoice::Formulas => ("Equation reader (LaTeX)".into(), false),
    }
}

/// The same for the Scan dialog's engine choice.
pub(crate) fn scan_label(engine: crate::scanner::OcrEngine, keys: &crate::scanner::CloudOcrKeys) -> (String, bool) {
    use crate::scanner::OcrEngine as E;
    match engine {
        E::Tesseract => ("Tesseract".into(), true),
        E::Paddle => ("PaddleOCR".into(), true),
        E::MistralOcr => (if keys.mistral_model.is_empty() { "Mistral OCR".into() } else { format!("Mistral OCR ({})", keys.mistral_model) }, false),
        E::Mathpix => ("Mathpix".into(), false),
        E::Datalab => ("Datalab".into(), false),
        _ => ("Windows OCR".into(), false),
    }
}

fn push(make: impl FnOnce(usize) -> PageEntry) {
    let mut g = lock();
    let batch = g.get_or_insert_with(|| Batch { source: "Pages".into(), started: today(), pages: Vec::new() });
    let n = batch.pages.len() + 1;
    batch.pages.push(make(n));
}

/// Logs a page an OCR engine just read (or failed on).
pub(crate) fn record_result(engine_name: &str, reports_confidence: bool, result: &Result<OcrResult, String>) {
    let barcode = crate::barcodes::take_report_text();
    push(|n| {
        let mut entry = match result {
            Ok(r) => batch_report::entry_for_text(n, engine_name, reports_confidence, &r.text, &r.words),
            Err(e) => {
                let mut entry = PageEntry::new(n, PageStatus::Failed, engine_name);
                entry.note = e.clone();
                entry
            }
        };
        entry.barcode = barcode;
        entry
    });
}

/// Logs a page whose text came from the PDF itself.
pub(crate) fn record_text_layer(text: &str) {
    crate::barcodes::clear_last();
    push(|n| batch_report::entry_for_text(n, "PDF text layer (no OCR)", false, text, &[]));
}

/// Logs a page that was not read: only scanned as a picture.
pub(crate) fn record_skipped(reason: &str) {
    crate::barcodes::clear_last();
    push(|n| {
        let mut e = PageEntry::new(n, PageStatus::Skipped, "No OCR");
        e.note = reason.to_string();
        e
    });
}

/// Adds a picture description to the page `number` (1-based), when the AI
/// described it.
pub(crate) fn set_description(number: usize, description: &str) {
    if let Some(batch) = lock().as_mut() {
        if let Some(e) = batch.pages.get_mut(number.wrapping_sub(1)) {
            e.description = description.split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }
}

/// The batch as it stands: its name, date and pages. `None` when no page
/// has been logged.
pub(crate) fn snapshot() -> Option<(String, String, Vec<PageEntry>)> {
    lock().as_ref().filter(|b| !b.pages.is_empty()).map(|b| (b.source.clone(), b.started.clone(), b.pages.clone()))
}

/// Saves the batch as HTML or CSV (by the file's extension) and returns the
/// announcement: "Saved report for 12 pages, report.html".
pub(crate) fn save(path: &std::path::Path) -> Result<String, String> {
    let (source, date, pages) = snapshot().ok_or("There are no pages in a batch yet. Scan pages or import a PDF or a picture first.")?;
    let csv = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("csv"));
    let bytes = if csv { batch_report::render_csv(&pages) } else { batch_report::render_html(&source, &date, &pages).into_bytes() };
    std::fs::write(path, bytes).map_err(|e| format!("{} could not be saved: {e}", path.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("the report");
    Ok(batch_report::saved_message(pages.len(), name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::ocr::OcrWord;

    #[test]
    fn the_log_numbers_pages_and_saves_html_and_csv() {
        begin("Test batch");
        let words = vec![OcrWord { text: "Hello".into(), bounds: (0.0, 0.0, 10.0, 10.0), confidence: 0.5 }];
        record_result("Tesseract", true, &Ok(OcrResult { text: "Hello there world".into(), words }));
        record_result("Tesseract", true, &Ok(OcrResult::default()));
        record_result("Mistral OCR", false, &Err("no key".into()));
        record_skipped("Scanned only");
        record_text_layer("Typed text on a PDF page");
        set_description(1, "A  lighthouse\non a rock");
        let (_, _, pages) = snapshot().unwrap();
        assert_eq!(pages.iter().map(|p| p.status.label()).collect::<Vec<_>>(), ["Read", "Blank", "Failed", "Skipped", "Read"]);
        assert_eq!(pages[0].low_lines, Some(1));
        assert_eq!(pages[0].description, "A lighthouse on a rock");
        let dir = std::env::temp_dir().join(format!("sm_batch_log_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let msg = save(&dir.join("report.html")).unwrap();
        assert_eq!(msg, "Saved report for 5 pages, report.html");
        assert!(std::fs::read_to_string(dir.join("report.html")).unwrap().contains("<th scope=\"row\">5</th>"));
        save(&dir.join("report.csv")).unwrap();
        assert_eq!(&std::fs::read(dir.join("report.csv")).unwrap()[..3], &[0xEF, 0xBB, 0xBF]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dates_come_from_days_since_the_epoch() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_805), (2026, 12, 18));
    }
}
