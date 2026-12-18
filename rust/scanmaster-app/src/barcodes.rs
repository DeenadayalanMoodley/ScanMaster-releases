//! Barcodes and QR codes on scanned pages: every page that is read by OCR is also looked at for codes
//! (offline, `scanmaster_core::barcode`). The result is kept by the picture's content so the page can be
//! announced after it is read, listed in the Batch Report, and shown in Scan > Page Information without
//! reading the picture twice. Nothing a code holds is ever opened, visited or spoken by the announcement.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use scanmaster_core::barcode::{self, Code};

/// Pictures read recently, newest last.
static CACHE: Mutex<Vec<((u64, usize), Arc<Vec<Code>>)>> = Mutex::new(Vec::new());
const CACHE_LIMIT: usize = 64;

thread_local! {
    /// The codes of the page this thread read last, for the Batch Report entry made straight after.
    static LAST: RefCell<Vec<Code>> = const { RefCell::new(Vec::new()) };
}

fn key(bytes: &[u8]) -> (u64, usize) {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    (h.finish(), bytes.len())
}

/// Preferences > Scanning "Look for barcodes and QR codes" (on unless turned off).
pub(crate) fn enabled() -> bool {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.read_codes")).is_none_or(|v| v != "0")
}

/// The codes on the picture, read now if this picture has not been looked at yet.
pub(crate) fn codes_for(bytes: &[u8]) -> Arc<Vec<Code>> {
    if bytes.is_empty() {
        return Arc::new(Vec::new());
    }
    let k = key(bytes);
    if let Some(found) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(c, _)| *c == k).map(|(_, v)| v.clone()) {
        return found;
    }
    let started = std::time::Instant::now();
    let codes = Arc::new(barcode::read_codes_in_image(bytes));
    scanmaster_core::logging::log_info("Barcodes", &format!("looked at a {} byte picture in {} ms: {} code(s)", bytes.len(), started.elapsed().as_millis(), codes.len()));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= CACHE_LIMIT {
        cache.remove(0);
    }
    cache.push((k, codes.clone()));
    codes
}

/// Called by every place that reads a page with OCR, on the thread that reads it: looks for codes (when the
/// setting is on) and remembers them for the Batch Report entry that follows.
pub(crate) fn note_page(bytes: &[u8]) {
    let codes = if enabled() { codes_for(bytes) } else { Arc::new(Vec::new()) };
    LAST.with(|l| *l.borrow_mut() = (*codes).clone());
}

/// For the Batch Report's barcode column: what `note_page` found on this thread, once.
pub(crate) fn take_report_text() -> String {
    LAST.with(|l| std::mem::take(&mut *l.borrow_mut())).iter().map(Code::report_text).collect::<Vec<_>>().join("; ")
}

/// Forgets what `note_page` found (a page whose text did not come from reading a picture).
pub(crate) fn clear_last() {
    LAST.with(|l| l.borrow_mut().clear());
}

/// How the user opens Scan > Page Information, as they have it set ("Alt+Enter").
pub(crate) fn show_key() -> String {
    let chord = crate::dialogs::keyboard_manager::effective_chord(crate::dialogs::keyboard_manager::active_profile_id(), "scan.page_information");
    if chord.trim().is_empty() {
        "Scan, Page Information".to_string()
    } else {
        crate::keybindings::display_chord(&chord)
    }
}

/// The sentence for a page just read, from the codes already found (empty: none, or looking is off).
pub(crate) fn announcement(bytes: &[u8]) -> String {
    if !enabled() {
        return String::new();
    }
    barcode::announcement(&codes_for(bytes), &show_key())
}

/// Says what the page holds, when it holds any code.
pub(crate) fn announce_page(bytes: &[u8]) {
    let s = announcement(bytes);
    if !s.is_empty() {
        crate::announce_for_screen_reader(s);
    }
}
