//! Size limits for reading content that comes from other people's files and
//! from the network. A small compressed file can expand to gigabytes, and a
//! nested file can be deep enough to overflow the stack; these keep one bad
//! file from taking the program down. The limits are well above real books.

use std::cell::Cell;
use std::io::{self, Read};

/// The largest single entry read from an archive.
pub const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
/// The most that is read from one archive in total.
pub const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The most entries an archive may hold.
pub const MAX_ARCHIVE_ENTRIES: usize = 100_000;
/// The deepest nesting of elements accepted in XML.
pub const MAX_XML_DEPTH: usize = 512;
/// The largest text answer (XML, JSON) taken from a device or server.
pub const MAX_HTTP_TEXT_BYTES: u64 = 16 * 1024 * 1024;
/// The largest picture (a scanned page) taken from a device or server.
pub const MAX_HTTP_IMAGE_BYTES: u64 = 512 * 1024 * 1024;
/// The largest plain text, HTML, Markdown or RTF file opened.
pub const MAX_TEXT_FILE_BYTES: u64 = 512 * 1024 * 1024;
/// The largest document of any other kind opened.
pub const MAX_DOCUMENT_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The largest book downloaded from a library (audio books are big).
pub const MAX_LIBRARY_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// A message for the user when `path` is too large to open, judged by its kind.
pub fn check_document_size(path: &std::path::Path) -> Result<(), String> {
    let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else { return Ok(()) };
    let text = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["txt", "htm", "html", "xhtml", "md", "markdown", "rtf"].iter().any(|t| e.eq_ignore_ascii_case(t)));
    let max = if text { MAX_TEXT_FILE_BYTES } else { MAX_DOCUMENT_FILE_BYTES };
    check_size(size, max)
}

fn check_size(size: u64, max: u64) -> Result<(), String> {
    if size <= max {
        return Ok(());
    }
    const MB: u64 = 1024 * 1024;
    Err(format!("This file is too large to open: it is {} MB, and ScanMaster opens files of this kind up to {} MB.", size.div_ceil(MB), max / MB))
}

/// The largest text a book may unpack to.
pub const MAX_BOOK_TEXT_BYTES: usize = 512 * 1024 * 1024;

fn too_big(what: &str, max: u64) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{what} is larger than the {} MB limit", max / (1024 * 1024)))
}

/// All of `reader`, or an error if it holds more than `max` bytes. The bytes are
/// counted as they arrive, not taken from a size the file declares.
pub fn read_limited(reader: impl Read, max: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    reader.take(max.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(too_big("the data", max));
    }
    Ok(out)
}

thread_local! {
    static ARCHIVE_LEFT: Cell<u64> = const { Cell::new(MAX_ARCHIVE_BYTES) };
    static REFUSED: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Why a part of the archive last begun on this thread was refused as too large, in words for
/// the person: a reader that treats a refused part as missing would otherwise say "not found".
pub fn refused() -> Option<String> {
    REFUSED.with(Cell::get).map(|what| format!("This file is too large to open: {what}."))
}

/// Starts counting the bytes read from a new archive on this thread.
pub fn begin_archive() {
    ARCHIVE_LEFT.with(|c| c.set(MAX_ARCHIVE_BYTES));
    REFUSED.with(|r| r.set(None));
}

/// Fails if an archive holds too many entries.
pub fn check_entry_count(count: usize) -> io::Result<()> {
    if count > MAX_ARCHIVE_ENTRIES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the archive holds {count} entries; the limit is {MAX_ARCHIVE_ENTRIES}")));
    }
    Ok(())
}

/// One entry of the archive begun with `begin_archive`: all its bytes, or an
/// error when it is over the per-entry limit or the archive is over its total.
pub fn read_archive_entry(reader: impl Read) -> io::Result<Vec<u8>> {
    let left = ARCHIVE_LEFT.with(Cell::get);
    let allowed = MAX_ENTRY_BYTES.min(left);
    let bytes = read_limited(reader, allowed).map_err(|e| {
        // (A damaged entry is not a large one.)
        if !e.to_string().contains("limit") {
            return e;
        }
        let total = left < MAX_ENTRY_BYTES;
        REFUSED.with(|r| r.set(Some(if total { "unpacked, it is larger than the 2048 MB limit" } else { "a part inside it is larger than the 256 MB limit" })));
        if total { too_big("the archive", MAX_ARCHIVE_BYTES) } else { too_big("an entry of the archive", MAX_ENTRY_BYTES) }
    })?;
    ARCHIVE_LEFT.with(|c| c.set(left - bytes.len() as u64));
    Ok(bytes)
}

/// The XML parse error for nesting deeper than `MAX_XML_DEPTH`.
pub fn depth_error() -> quick_xml::Error {
    quick_xml::Error::Io(std::sync::Arc::new(io::Error::new(io::ErrorKind::InvalidData, "the XML is nested too deeply")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_is_too_large_is_said_to_be_too_large() {
        begin_archive();
        assert!(read_archive_entry(std::io::repeat(0).take(10)).is_ok());
        assert_eq!(refused(), None);
        assert!(read_archive_entry(std::io::repeat(0).take(MAX_ENTRY_BYTES + 1)).is_err());
        assert!(refused().unwrap().contains("too large to open"));
        begin_archive();
        assert_eq!(refused(), None);
    }

    #[test]
    fn read_limited_stops_at_the_limit() {
        assert_eq!(read_limited(&b"abcd"[..], 4).unwrap(), b"abcd");
        assert!(read_limited(&b"abcde"[..], 4).is_err());
        // An endless source must stop, not fill memory.
        assert!(read_limited(io::repeat(0), 1024).is_err());
    }

    #[test]
    fn archive_total_is_counted_across_entries() {
        begin_archive();
        ARCHIVE_LEFT.with(|c| c.set(10));
        assert_eq!(read_archive_entry(&b"123456"[..]).unwrap().len(), 6);
        assert!(read_archive_entry(&b"1234567"[..]).is_err(), "the second entry goes over the total");
        assert_eq!(read_archive_entry(&b"1234"[..]).unwrap().len(), 4);
        begin_archive();
        assert_eq!(read_archive_entry(&b"x"[..]).unwrap().len(), 1);
    }

    #[test]
    fn a_file_over_the_limit_is_refused_with_both_sizes() {
        assert!(check_size(5, 5).is_ok());
        let message = check_size(3 * 1024 * 1024 + 1, 2 * 1024 * 1024).unwrap_err();
        assert!(message.contains("4 MB") && message.contains("2 MB"), "{message}");
    }

    #[test]
    fn too_many_entries_are_refused() {
        assert!(check_entry_count(MAX_ARCHIVE_ENTRIES).is_ok());
        assert!(check_entry_count(MAX_ARCHIVE_ENTRIES + 1).is_err());
    }
}
