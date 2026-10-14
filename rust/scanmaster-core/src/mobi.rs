//! Kindle books without DRM: `.mobi`/`.prc` (MOBI 6) and `.azw3`/`.azw`
//! (KF8, alone or combined with a MOBI 6 section).
//!
//! Both are PalmDB files. Record 0 holds the PalmDOC and MOBI headers (and
//! the EXTH metadata); the following records hold the book's markup,
//! PalmDOC-compressed, followed by the image records.
//!
//! - MOBI 6: the text is one HTML stream; `<mbp:pagebreak/>` separates
//!   pages and images are `<img recindex="N">` (N-th image record).
//! - KF8: the text holds each XHTML file as a "skeleton" with its content
//!   "fragments" stored after it; the SKEL and FRAG indexes say where each
//!   fragment is inserted, so the files are rebuilt from them. Images are
//!   `src="kindle:embed:XXXX"` (base-32 image number).
//!
//! Not supported, with an explanatory error: DRM-protected books, Amazon's
//! HUFF/CDIC compression and KFX (a different container altogether).

use crate::dom::{Document, Page};

pub fn read_mobi(bytes: &[u8], fallback_title: &str) -> Result<Document, String> {
    let db = PalmDb::parse(bytes)?;
    let rec0 = db.record(0).ok_or("the book has no header record")?;
    let header = MobiHeader::parse(rec0)?;

    // A combined file carries a KF8 section after the MOBI 6 one (EXTH 121
    // is its first record). The MOBI 6 section is complete and simpler, so
    // it is preferred; a KF8-only book is rebuilt from its indexes.
    let (html_pages, first_image) = if header.version >= 8 {
        (kf8_pages(&db, 0, &header)?, header.first_image)
    } else {
        (mobi6_pages(&db, 0, &header)?, header.first_image)
    };

    let mut doc = Document::default();
    doc.metadata.title = header.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| fallback_title.to_string());
    if let Some(author) = &header.author {
        doc.metadata.author = author.clone();
    }
    if let Some(lang) = &header.language {
        doc.metadata.lang = lang.clone();
    }
    for html in html_pages {
        let part = crate::html::import_html(&html, "");
        let blocks: Vec<_> = part.pages.into_iter().flat_map(|p| p.blocks).collect();
        if !blocks.is_empty() {
            doc.pages.push(Page { number: doc.pages.len() as i32 + 1, blocks, ..Default::default() });
        }
    }
    if doc.pages.is_empty() {
        doc.pages.push(Page { number: 1, ..Default::default() });
    }
    crate::html::resolve_html_images(&mut doc, &|src| {
        let n = image_number(src)?;
        let rec = first_image.checked_add(n.checked_sub(1)?)?;
        db.record(rec as usize).map(<[u8]>::to_vec)
    });
    Ok(doc)
}

/// Image number from `mobi-image:N` (MOBI 6, rewritten from recindex) or
/// `kindle:embed:XXXX?mime=...` (KF8, base 32 with digits 0-9A-V).
fn image_number(src: &str) -> Option<u32> {
    if let Some(n) = src.strip_prefix("mobi-image:") {
        return n.trim().parse().ok();
    }
    let code = src.strip_prefix("kindle:embed:")?;
    let code = code.split(['?', '#']).next()?;
    u32::from_str_radix(code, 32).ok()
}

struct PalmDb<'a> {
    bytes: &'a [u8],
    offsets: Vec<usize>,
}

impl<'a> PalmDb<'a> {
    fn bytes_len(&self) -> usize {
        self.bytes.len()
    }

    fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 78 {
            return Err("not a Kindle book (file too short)".to_string());
        }
        let kind = &bytes[60..68];
        if kind != b"BOOKMOBI" && kind != b"TEXtREAd" {
            if bytes.starts_with(b"\xeaDRMION") || bytes.starts_with(b"CONT") {
                return Err("this is a KFX Kindle book, which ScanMaster can't open. Convert it to EPUB with Calibre first.".to_string());
            }
            return Err("not a MOBI/AZW3 Kindle book".to_string());
        }
        let count = u16::from_be_bytes([bytes[76], bytes[77]]) as usize;
        let mut offsets = Vec::with_capacity(count + 1);
        for i in 0..count {
            let at = 78 + i * 8;
            let off = be32(bytes, at).ok_or("damaged record list")? as usize;
            offsets.push(off.min(bytes.len()));
        }
        offsets.push(bytes.len());
        Ok(PalmDb { bytes, offsets })
    }

    fn record(&self, i: usize) -> Option<&'a [u8]> {
        let (start, end) = (*self.offsets.get(i)?, *self.offsets.get(i + 1)?);
        (start <= end).then(|| &self.bytes[start..end])
    }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

struct MobiHeader {
    compression: u16,
    text_length: usize,
    text_records: usize,
    utf8: bool,
    version: u32,
    first_image: u32,
    extra_flags: u16,
    fdst: u32,
    frag_index: u32,
    skel_index: u32,
    title: Option<String>,
    author: Option<String>,
    language: Option<String>,
}

impl MobiHeader {
    fn parse(rec0: &[u8]) -> Result<Self, String> {
        let compression = be16(rec0, 0).ok_or("damaged header")?;
        let encryption = be16(rec0, 12).unwrap_or(0);
        if encryption != 0 {
            return Err("this Kindle book is protected by DRM, so it can't be opened.".to_string());
        }
        if compression == 17480 {
            return Err("this Kindle book uses Amazon's HUFF/CDIC compression, which ScanMaster can't read yet. Convert it to EPUB with Calibre first.".to_string());
        }
        let mut h = MobiHeader {
            compression,
            text_length: be32(rec0, 4).unwrap_or(0) as usize,
            text_records: be16(rec0, 8).unwrap_or(0) as usize,
            utf8: false,
            version: 0,
            first_image: u32::MAX,
            extra_flags: 0,
            fdst: u32::MAX,
            frag_index: u32::MAX,
            skel_index: u32::MAX,
            title: None,
            author: None,
            language: None,
        };
        if rec0.get(16..20) != Some(b"MOBI") {
            return Ok(h); // plain PalmDOC text
        }
        let header_len = be32(rec0, 20).unwrap_or(0) as usize;
        h.utf8 = be32(rec0, 28) == Some(65001);
        h.version = be32(rec0, 0x24).unwrap_or(0);
        h.first_image = be32(rec0, 0x6C).unwrap_or(u32::MAX);
        if header_len + 16 >= 0xF4 {
            h.extra_flags = be16(rec0, 0xF2).unwrap_or(0);
        }
        if h.version >= 8 {
            h.fdst = be32(rec0, 0xC0).unwrap_or(u32::MAX);
            h.frag_index = be32(rec0, 0xF8).unwrap_or(u32::MAX);
            h.skel_index = be32(rec0, 0xFC).unwrap_or(u32::MAX);
        }
        let decode = |b: &[u8]| if h.utf8 { String::from_utf8_lossy(b).into_owned() } else { cp1252(b) };
        let name_off = be32(rec0, 0x54).unwrap_or(0) as usize;
        let name_len = be32(rec0, 0x58).unwrap_or(0) as usize;
        if let Some(name) = rec0.get(name_off..name_off + name_len) {
            h.title = Some(decode(name));
        }
        // EXTH metadata, when flagged.
        if be32(rec0, 0x80).unwrap_or(0) & 0x40 != 0 {
            let exth = 16 + header_len;
            if rec0.get(exth..exth + 4) == Some(b"EXTH") {
                let count = be32(rec0, exth + 8).unwrap_or(0) as usize;
                let mut at = exth + 12;
                for _ in 0..count {
                    let (Some(kind), Some(len)) = (be32(rec0, at), be32(rec0, at + 4)) else { break };
                    let len = len as usize;
                    if len < 8 {
                        break;
                    }
                    let data = rec0.get(at + 8..at + len).unwrap_or(&[]);
                    match kind {
                        100 => h.author = Some(decode(data)),
                        503 => h.title = Some(decode(data)),
                        524 => h.language = Some(decode(data)),
                        _ => {}
                    }
                    at += len;
                }
            }
        }
        Ok(h)
    }
}

/// The book's markup: text records 1..=N, trailing entries trimmed,
/// decompressed and joined.
fn raw_text(db: &PalmDb, base: usize, h: &MobiHeader) -> Result<Vec<u8>, String> {
    // `text_length` is what the file claims; the room reserved follows what is
    // really there, and the text may not grow past the limit.
    let mut out = Vec::with_capacity(h.text_length.min(db.bytes_len().saturating_mul(8)).min(crate::limits::MAX_BOOK_TEXT_BYTES));
    for i in 1..=h.text_records {
        if out.len() > crate::limits::MAX_BOOK_TEXT_BYTES {
            return Err("the book's text is larger than ScanMaster will unpack".to_string());
        }
        let rec = db.record(base + i).ok_or("a text record is missing")?;
        let rec = trim_trailing_entries(rec, h.extra_flags);
        match h.compression {
            1 => out.extend_from_slice(rec),
            2 => palmdoc_decompress(rec, &mut out),
            other => return Err(format!("unknown Kindle compression ({other})")),
        }
    }
    if h.text_length > 0 && out.len() > h.text_length {
        out.truncate(h.text_length);
    }
    Ok(out)
}

/// Drops the extra data some Kindle writers append to each text record.
fn trim_trailing_entries(rec: &[u8], flags: u16) -> &[u8] {
    let mut data = rec;
    let mut extra = flags >> 1;
    while extra != 0 {
        if extra & 1 != 0 {
            // A backward-encoded size: the last 4 bytes, restarting at a
            // byte with the high bit set.
            let mut size = 0usize;
            for &b in &data[data.len().saturating_sub(4)..] {
                if b & 0x80 != 0 {
                    size = 0;
                }
                size = (size << 7) | (b & 0x7F) as usize;
            }
            data = &data[..data.len().saturating_sub(size)];
        }
        extra >>= 1;
    }
    if flags & 1 != 0 {
        if let Some(&last) = data.last() {
            let n = (last & 3) as usize + 1;
            data = &data[..data.len().saturating_sub(n)];
        }
    }
    data
}

/// PalmDOC (LZ77-style) decompression.
fn palmdoc_decompress(data: &[u8], out: &mut Vec<u8>) {
    let start = out.len();
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        i += 1;
        match c {
            0x01..=0x08 => {
                let end = (i + c as usize).min(data.len());
                out.extend_from_slice(&data[i..end]);
                i = end;
            }
            0x00 | 0x09..=0x7F => out.push(c),
            0x80..=0xBF => {
                let Some(&c2) = data.get(i) else { break };
                i += 1;
                let pair = (((c as usize) << 8) | c2 as usize) & 0x3FFF;
                let dist = pair >> 3;
                let len = (pair & 7) + 3;
                if dist == 0 || dist > out.len() - start {
                    continue;
                }
                for _ in 0..len {
                    let b = out[out.len() - dist];
                    out.push(b);
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
    }
}

fn cp1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}',
        '\u{2039}', '\u{0152}', '\u{8D}', '\u{017D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
        '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{9D}', '\u{017E}', '\u{0178}',
    ];
    bytes.iter().map(|&b| if (0x80..0xA0).contains(&b) { HIGH[(b - 0x80) as usize] } else { b as char }).collect()
}

/// MOBI 6: split the HTML at `<mbp:pagebreak>` and turn `recindex="N"`
/// into an image source the resolver understands.
fn mobi6_pages(db: &PalmDb, base: usize, h: &MobiHeader) -> Result<Vec<String>, String> {
    let raw = raw_text(db, base, h)?;
    let html = if h.utf8 { String::from_utf8_lossy(&raw).into_owned() } else { cp1252(&raw) };
    let recindex = regex::Regex::new(r#"(?i)recindex\s*=\s*["']?0*(\d+)["']?"#).unwrap();
    let html = recindex.replace_all(&html, r#"src="mobi-image:$1""#);
    let pagebreak = regex::Regex::new(r"(?i)<mbp:pagebreak\s*/?>").unwrap();
    Ok(pagebreak.split(&html).map(str::to_string).collect())
}

/// KF8: rebuild each XHTML file from its skeleton and fragments.
fn kf8_pages(db: &PalmDb, base: usize, h: &MobiHeader) -> Result<Vec<String>, String> {
    let raw = raw_text(db, base, h)?;
    // Flow 0 is the XHTML; later flows (CSS, SVG) aren't needed.
    let mut text: &[u8] = &raw;
    if h.fdst != u32::MAX {
        if let Some(fdst) = db.record(base + h.fdst as usize).filter(|r| r.starts_with(b"FDST")) {
            if let (Some(start), Some(end)) = (be32(fdst, 12), be32(fdst, 16)) {
                let (start, end) = (start as usize, (end as usize).min(raw.len()));
                if start < end {
                    text = &raw[start..end];
                }
            }
        }
    }
    let decode = |b: &[u8]| if h.utf8 { String::from_utf8_lossy(b).into_owned() } else { cp1252(b) };
    if h.skel_index == u32::MAX || h.frag_index == u32::MAX {
        return Ok(vec![decode(text)]);
    }
    let skels = read_index(db, base + h.skel_index as usize)?;
    let frags = read_index(db, base + h.frag_index as usize)?;
    let mut parts = Vec::new();
    let mut frag_at = 0;
    for (_, tags) in &skels {
        let frag_count = tags.get(&1).and_then(|v| v.first()).copied().unwrap_or(0) as usize;
        let (Some(&skel_pos), Some(&skel_len)) = (tags.get(&6).and_then(|v| v.first()), tags.get(&6).and_then(|v| v.get(1))) else { continue };
        let (skel_pos, skel_len) = (skel_pos as usize, skel_len as usize);
        let mut base_ptr = skel_pos + skel_len;
        let mut skeleton: Vec<u8> = text.get(skel_pos..base_ptr.min(text.len())).unwrap_or(&[]).to_vec();
        for _ in 0..frag_count {
            let Some((name, ftags)) = frags.get(frag_at) else { break };
            frag_at += 1;
            let insert_pos: usize = String::from_utf8_lossy(name).trim().parse().unwrap_or(0);
            let length = ftags.get(&6).and_then(|v| v.get(1)).copied().unwrap_or(0) as usize;
            let slice = text.get(base_ptr..(base_ptr + length).min(text.len())).unwrap_or(&[]);
            let at = insert_pos.saturating_sub(skel_pos).min(skeleton.len());
            skeleton.splice(at..at, slice.iter().copied());
            base_ptr += length;
        }
        parts.push(decode(&skeleton));
    }
    if parts.is_empty() {
        parts.push(decode(text));
    }
    Ok(parts)
}

type TagMap = std::collections::HashMap<u8, Vec<u64>>;

/// A KF8 INDX index: (entry name, tag values) per entry, from the header
/// record's TAGX table and the entry records that follow it.
fn read_index(db: &PalmDb, idx: usize) -> Result<Vec<(Vec<u8>, TagMap)>, String> {
    let head = db.record(idx).filter(|r| r.starts_with(b"INDX")).ok_or("damaged book index")?;
    let header_len = be32(head, 4).unwrap_or(0) as usize;
    let entry_records = be32(head, 24).unwrap_or(0) as usize;
    // TAGX: (tag, values per entry, mask, end flag) quads.
    let mut tag_table = Vec::new();
    let mut control_bytes = 0usize;
    if head.get(header_len..header_len + 4) == Some(b"TAGX") {
        let first_entry = be32(head, header_len + 4).unwrap_or(12) as usize;
        control_bytes = be32(head, header_len + 8).unwrap_or(0) as usize;
        let mut i = 12;
        while i + 4 <= first_entry {
            let p = header_len + i;
            if let Some(q) = head.get(p..p + 4) {
                tag_table.push((q[0], q[1] as usize, q[2], q[3]));
            }
            i += 4;
        }
    }
    let mut out = Vec::new();
    for r in idx + 1..=idx + entry_records {
        let Some(data) = db.record(r) else { break };
        let idxt = be32(data, 20).unwrap_or(0) as usize;
        let count = be32(data, 24).unwrap_or(0) as usize;
        let mut positions: Vec<usize> = (0..count).filter_map(|j| be16(data, idxt + 4 + 2 * j).map(|p| p as usize)).collect();
        positions.push(idxt);
        for w in positions.windows(2) {
            let (start, end) = (w[0], w[1]);
            let Some(&name_len) = data.get(start) else { continue };
            let name = data.get(start + 1..start + 1 + name_len as usize).unwrap_or(&[]).to_vec();
            let tags = tag_map(data, start + 1 + name_len as usize, end, control_bytes, &tag_table);
            out.push((name, tags));
        }
    }
    Ok(out)
}

fn forward_varint(data: &[u8], at: usize) -> (usize, u64) {
    let mut value = 0u64;
    let mut used = 0;
    while let Some(&b) = data.get(at + used) {
        used += 1;
        value = (value << 7) | (b & 0x7F) as u64;
        if b & 0x80 != 0 {
            break;
        }
    }
    (used.max(1), value)
}

fn tag_map(data: &[u8], start: usize, end: usize, control_bytes: usize, table: &[(u8, usize, u8, u8)]) -> TagMap {
    let mut plan: Vec<(u8, Option<u64>, Option<u64>, usize)> = Vec::new();
    let mut control_index = 0;
    let mut pos = start + control_bytes;
    for &(tag, per_entry, mask, end_flag) in table {
        if end_flag == 1 {
            control_index += 1;
            continue;
        }
        let Some(&cbyte) = data.get(start + control_index) else { break };
        let mut value = cbyte & mask;
        if value == 0 {
            continue;
        }
        if value == mask {
            if mask.count_ones() > 1 {
                let (used, bytes) = forward_varint(data, pos);
                pos += used;
                plan.push((tag, None, Some(bytes), per_entry));
            } else {
                plan.push((tag, Some(1), None, per_entry));
            }
        } else {
            let mut m = mask;
            while m & 1 == 0 {
                m >>= 1;
                value >>= 1;
            }
            plan.push((tag, Some(value as u64), None, per_entry));
        }
    }
    let mut map = TagMap::new();
    for (tag, count, byte_len, per_entry) in plan {
        let mut values = Vec::new();
        if let Some(count) = count {
            for _ in 0..count as usize * per_entry.max(1) {
                if pos >= end {
                    break;
                }
                let (used, v) = forward_varint(data, pos);
                pos += used;
                values.push(v);
            }
        } else if let Some(byte_len) = byte_len {
            let stop = pos + byte_len as usize;
            while pos < stop && pos < end {
                let (used, v) = forward_varint(data, pos);
                pos += used;
                values.push(v);
            }
        }
        map.insert(tag, values);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal MOBI 6 file: PalmDB header, record 0 (PalmDOC + MOBI +
    /// EXTH), the text records, then image records.
    pub(crate) fn build_mobi(text_records: &[Vec<u8>], compression: u16, text_len: usize, images: &[&[u8]], encryption: u16) -> Vec<u8> {
        let mut rec0 = vec![0u8; 16 + 0xE8];
        rec0[0..2].copy_from_slice(&compression.to_be_bytes());
        rec0[4..8].copy_from_slice(&(text_len as u32).to_be_bytes());
        rec0[8..10].copy_from_slice(&(text_records.len() as u16).to_be_bytes());
        rec0[10..12].copy_from_slice(&4096u16.to_be_bytes());
        rec0[12..14].copy_from_slice(&encryption.to_be_bytes());
        rec0[16..20].copy_from_slice(b"MOBI");
        rec0[20..24].copy_from_slice(&0xE8u32.to_be_bytes());
        rec0[28..32].copy_from_slice(&65001u32.to_be_bytes());
        rec0[0x24..0x28].copy_from_slice(&6u32.to_be_bytes());
        rec0[0x6C..0x70].copy_from_slice(&(1 + text_records.len() as u32).to_be_bytes());
        rec0[0x80..0x84].copy_from_slice(&0x40u32.to_be_bytes());
        rec0[0xF2..0xF4].copy_from_slice(&0u16.to_be_bytes());
        // EXTH: author (100) and title (503).
        let mut exth = b"EXTH".to_vec();
        let items: [(u32, &[u8]); 2] = [(100, b"Jane Author"), (503, b"A Kindle Book")];
        let body_len: usize = items.iter().map(|(_, d)| 8 + d.len()).sum();
        exth.extend_from_slice(&((12 + body_len) as u32).to_be_bytes());
        exth.extend_from_slice(&(items.len() as u32).to_be_bytes());
        for (kind, data) in items {
            exth.extend_from_slice(&kind.to_be_bytes());
            exth.extend_from_slice(&((8 + data.len()) as u32).to_be_bytes());
            exth.extend_from_slice(data);
        }
        rec0.extend_from_slice(&exth);
        let mut records = vec![rec0];
        records.extend(text_records.iter().cloned());
        records.extend(images.iter().map(|i| i.to_vec()));
        let mut out = vec![0u8; 78];
        out[..8].copy_from_slice(b"testbook");
        out[60..68].copy_from_slice(b"BOOKMOBI");
        out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
        let mut offset = 78 + records.len() * 8 + 2;
        for (i, r) in records.iter().enumerate() {
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(i as u32).to_be_bytes());
            offset += r.len();
        }
        out.extend_from_slice(&[0, 0]);
        for r in &records {
            out.extend_from_slice(r);
        }
        out
    }

    #[test]
    fn reads_an_uncompressed_mobi6_book_with_pages_images_and_metadata() {
        let html = b"<html><body><h1>Chapter One</h1><p>First page.</p><mbp:pagebreak/><h1>Chapter Two</h1><p>Second page.</p><p><img recindex=\"00001\" alt=\"A picture\"></p></body></html>";
        let bytes = build_mobi(&[html.to_vec()], 1, html.len(), &[b"IMAGEBYTES"], 0);
        let doc = read_mobi(&bytes, "fallback").unwrap();
        assert_eq!(doc.metadata.title, "A Kindle Book");
        assert_eq!(doc.metadata.author, "Jane Author");
        assert_eq!(doc.pages.len(), 2);
        let text = |p: &Page| p.blocks.iter().flat_map(|b| &b.runs).map(|r| r.text.as_str()).collect::<String>();
        assert!(text(&doc.pages[0]).contains("First page."));
        assert!(text(&doc.pages[1]).contains("Second page."));
        let img = doc.pages[1].blocks.iter().find(|b| b.image_path.is_some()).expect("an image block");
        assert_eq!(doc.image_data.get(img.image_path.as_ref().unwrap()).map(Vec::as_slice), Some(&b"IMAGEBYTES"[..]));
    }

    #[test]
    fn palmdoc_decompression_handles_literals_back_references_and_space_pairs() {
        // "ab" literal, then a back-reference (distance 2, length 3) -> "aba",
        // a space+'c' pair (0xE3), then a 2-byte literal run.
        let mut out = Vec::new();
        let dist_len: u16 = 0x8000 | (2 << 3) | (3 - 3);
        let data = [b'a', b'b', (dist_len >> 8) as u8, dist_len as u8, 0xE3, 0x02, b'x', b'y'];
        palmdoc_decompress(&data, &mut out);
        assert_eq!(out, b"ababa cxy");
    }

    #[test]
    fn compressed_text_records_with_trailing_entries_decode() {
        // "Hello" as PalmDOC literals, plus one trailing entry of size 3
        // (flag bit 1) - the entry's last byte holds its size.
        let mut rec = b"<p>Hello</p>".to_vec();
        rec.extend_from_slice(&[0xAA, 0xBB, 0x83]);
        let mut bytes = build_mobi(&[rec], 2, 12, &[], 0);
        // set extra flags = 0b10 in record 0 (offset of rec0 is read from the list)
        let rec0_off = u32::from_be_bytes(bytes[78..82].try_into().unwrap()) as usize;
        bytes[rec0_off + 0xF2..rec0_off + 0xF4].copy_from_slice(&2u16.to_be_bytes());
        let doc = read_mobi(&bytes, "t").unwrap();
        let text: String = doc.pages[0].blocks.iter().flat_map(|b| &b.runs).map(|r| r.text.as_str()).collect();
        assert_eq!(text, "Hello");
    }

    #[test]
    fn drm_and_non_kindle_files_are_refused_with_a_reason() {
        let bytes = build_mobi(&[b"x".to_vec()], 1, 1, &[], 2);
        assert!(read_mobi(&bytes, "t").unwrap_err().contains("DRM"));
        assert!(read_mobi(b"not a book at all, just some bytes that are long enough to have a header here....", "t").is_err());
    }

    #[test]
    fn kindle_embed_numbers_are_base_32() {
        assert_eq!(image_number("kindle:embed:0001?mime=image/jpeg"), Some(1));
        assert_eq!(image_number("kindle:embed:000A"), Some(10));
        assert_eq!(image_number("mobi-image:12"), Some(12));
        assert_eq!(image_number("images/x.png"), None);
    }

    /// Real bug this guards against: the room for the text was reserved from the
    /// length the file's header claims, so a tiny file claiming 4 GB reserved 4 GB.
    #[test]
    fn a_header_claiming_a_huge_text_does_not_reserve_it() {
        let html = b"<p>Tiny.</p>";
        let bytes = build_mobi(&[html.to_vec()], 1, u32::MAX as usize, &[], 0);
        let doc = read_mobi(&bytes, "fallback");
        assert!(doc.is_ok(), "{:?}", doc.err());
    }
}
