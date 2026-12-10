//! Old Word documents (`.doc`, Word 97 to 2003): the text with its headings, lists, tables,
//! bold, italic, underline, links, footnotes and page breaks. Looks beyond that are not read;
//! saving the file as `.docx` in Word keeps them.
//!
//! The file is a "compound file" (a small file system) holding the `WordDocument` stream and a
//! table stream; the layouts are Microsoft's published [MS-CFB] and [MS-DOC].

use crate::dom::{Block, BlockType, Document, Note, Page, Run};

const SAVE_AS_DOCX: &str = "Open it in Word (or WordPad or LibreOffice), save it as a .docx document, and open that.";

/// Whether the bytes are a compound file, the container of old Office documents.
pub fn is_compound_file(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

fn damaged() -> String {
    format!("This .doc file is damaged or is not a Word document. {SAVE_AS_DOCX}")
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

// ---------------------------------------------------------------------------
// The compound file
// ---------------------------------------------------------------------------

const END_OF_CHAIN: u32 = 0xFFFF_FFFA; // this value and above are not sector numbers

struct Compound<'a> {
    bytes: &'a [u8],
    sector: usize,
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    mini_stream: Vec<u8>,
    mini_limit: usize,
    /// (name, start sector, size) of every stream.
    streams: Vec<(String, u32, usize)>,
}

impl<'a> Compound<'a> {
    fn open(bytes: &'a [u8]) -> Option<Self> {
        if !is_compound_file(bytes) {
            return None;
        }
        let shift = u16_at(bytes, 0x1E)?;
        if shift != 9 && shift != 12 {
            return None;
        }
        let sector = 1usize << shift;
        let sectors = bytes.len() / sector;
        let mut c = Compound { bytes, sector, fat: Vec::new(), mini_fat: Vec::new(), mini_stream: Vec::new(), mini_limit: u32_at(bytes, 0x38)? as usize, streams: Vec::new() };
        // Which sectors hold the allocation table: 109 listed in the header, the rest chained.
        let mut table: Vec<u32> = (0..109).filter_map(|i| u32_at(bytes, 0x4C + i * 4)).filter(|s| *s < END_OF_CHAIN).collect();
        let mut next = u32_at(bytes, 0x44)?;
        let mut seen = 0;
        while next < END_OF_CHAIN && seen <= sectors {
            let s = c.sector_bytes(next)?;
            table.extend((0..sector / 4 - 1).filter_map(|i| u32_at(s, i * 4)).filter(|s| *s < END_OF_CHAIN));
            next = u32_at(s, sector - 4)?;
            seen += 1;
        }
        if table.len() > sectors {
            return None;
        }
        for s in table {
            let data = c.sector_bytes(s)?;
            c.fat.extend(data.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])));
        }
        let directory = c.chain(u32_at(bytes, 0x30)?)?;
        let mut root = None;
        for entry in directory.chunks_exact(128) {
            let length = (u16_at(entry, 64)? as usize).min(64);
            let units: Vec<u16> = entry[..length.saturating_sub(2)].chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]])).collect();
            let (start, size) = (u32_at(entry, 116)?, u32_at(entry, 120)? as usize);
            match entry[66] {
                5 => root = Some((start, size)),
                2 => c.streams.push((String::from_utf16_lossy(&units), start, size)),
                _ => {}
            }
        }
        let first_mini = u32_at(bytes, 0x3C)?;
        if first_mini < END_OF_CHAIN {
            c.mini_fat = c.chain(first_mini)?.chunks_exact(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        }
        if let Some((start, size)) = root.filter(|(s, _)| *s < END_OF_CHAIN) {
            c.mini_stream = c.chain(start)?;
            c.mini_stream.truncate(size);
        }
        Some(c)
    }

    fn sector_bytes(&self, n: u32) -> Option<&'a [u8]> {
        let start = (n as usize).checked_add(1)?.checked_mul(self.sector)?;
        self.bytes.get(start..start.checked_add(self.sector)?.min(self.bytes.len()))
    }

    fn chain(&self, mut n: u32) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut steps = 0;
        while n < END_OF_CHAIN {
            out.extend_from_slice(self.sector_bytes(n)?);
            n = *self.fat.get(n as usize)?;
            steps += 1;
            if steps > self.bytes.len() / self.sector {
                return None; // a loop
            }
        }
        Some(out)
    }

    fn stream(&self, name: &str) -> Option<Vec<u8>> {
        let (_, start, size) = self.streams.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name))?;
        let (mut n, size) = (*start, (*size).min(self.bytes.len()));
        if size >= self.mini_limit {
            let mut data = self.chain(n)?;
            data.truncate(size);
            return Some(data);
        }
        let mut out = Vec::new();
        while n < END_OF_CHAIN && out.len() < size {
            let at = (n as usize).checked_mul(64)?;
            out.extend_from_slice(self.mini_stream.get(at..at.checked_add(64)?)?);
            n = *self.mini_fat.get(n as usize)?;
        }
        out.truncate(size);
        Some(out)
    }
}

// ---------------------------------------------------------------------------
// Formatting records
// ---------------------------------------------------------------------------

/// The (sprm, operand) pairs of a property list.
fn sprms(mut list: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    while let Some(sprm) = u16_at(list, 0) {
        list = &list[2..];
        let size = match sprm >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            3 => 4,
            7 => 3,
            _ if sprm == 0xD608 => u16_at(list, 0).map_or(usize::MAX, |n| n as usize + 1),
            _ => list.first().map_or(usize::MAX, |n| *n as usize + 1),
        };
        let Some(operand) = list.get(..size) else { break };
        out.push((sprm, operand));
        list = &list[size..];
    }
    out
}

#[derive(Clone, Copy, Default, PartialEq)]
struct ParagraphLook {
    style: u16,
    outline: Option<u8>,
    in_table: bool,
    row_end: bool,
    list: u16,
    level: u8,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct CharLook {
    bold: bool,
    italic: bool,
    underline: bool,
}

/// The file ranges that carry each formatting record, from the table of formatted disk pages.
/// Sorted by where they start.
fn formatted_ranges<T: Copy>(word: &[u8], table: &[u8], at: usize, entry: usize, read: impl Fn(&[u8], usize) -> T) -> Vec<(u32, u32, T)> {
    let mut out = Vec::new();
    let (Some(fc), Some(lcb)) = (u32_at(word, at), u32_at(word, at + 4)) else { return out };
    let Some(plc) = table.get(fc as usize..(fc as usize).saturating_add(lcb as usize)) else { return out };
    if plc.len() < 12 {
        return out;
    }
    let n = (plc.len() - 4) / 8;
    for i in 0..n {
        let Some(page_number) = u32_at(plc, (n + 1) * 4 + i * 4) else { break };
        let start = (page_number & 0x3F_FFFF) as usize * 512;
        let Some(page) = word.get(start..start + 512) else { continue };
        let runs = page[511] as usize;
        for r in 0..runs {
            let offsets = (runs + 1) * 4 + r * entry;
            let (Some(from), Some(to), Some(offset)) = (u32_at(page, r * 4), u32_at(page, (r + 1) * 4), page.get(offsets)) else { break };
            out.push((from, to, read(page, *offset as usize * 2)));
        }
        if out.len() > 4_000_000 {
            break;
        }
    }
    out.sort_by_key(|r| r.0);
    out
}

fn range_at<T: Copy + Default>(ranges: &[(u32, u32, T)], fc: u32) -> T {
    let i = ranges.partition_point(|r| r.0 <= fc);
    i.checked_sub(1).and_then(|i| ranges.get(i)).filter(|r| fc < r.1).map(|r| r.2).unwrap_or_default()
}

fn paragraph_look(page: &[u8], at: usize) -> ParagraphLook {
    let mut look = ParagraphLook::default();
    if at == 0 {
        return look;
    }
    let (start, length) = match page.get(at) {
        Some(0) => (at + 2, page.get(at + 1).map_or(0, |n| *n as usize * 2)),
        Some(n) => (at + 1, (*n as usize * 2).saturating_sub(1)),
        None => return look,
    };
    let Some(data) = page.get(start..(start + length).min(page.len())) else { return look };
    look.style = u16_at(data, 0).unwrap_or(0);
    for (sprm, operand) in sprms(data.get(2..).unwrap_or_default()) {
        let byte = operand.first().copied().unwrap_or(0);
        match sprm {
            0x2416 => look.in_table = byte != 0,
            0x2417 => look.row_end = byte != 0,
            0x2640 => look.outline = (byte < 9).then_some(byte),
            0x460B => look.list = u16_at(operand, 0).unwrap_or(0),
            0x260A => look.level = byte.min(8),
            _ => {}
        }
    }
    look
}

fn char_look(page: &[u8], at: usize) -> CharLook {
    let mut look = CharLook::default();
    let Some(length) = page.get(at).copied().filter(|_| at != 0) else { return look };
    let Some(data) = page.get(at + 1..(at + 1 + length as usize).min(page.len())) else { return look };
    for (sprm, operand) in sprms(data) {
        let byte = operand.first().copied().unwrap_or(0);
        // 1 is on; 0x81 is the opposite of the style, which is off for ordinary text.
        let on = byte == 1 || byte == 0x81;
        match sprm {
            0x0835 => look.bold = on,
            0x0836 => look.italic = on,
            0x2A3E => look.underline = byte != 0,
            _ => {}
        }
    }
    look
}

// ---------------------------------------------------------------------------
// The document
// ---------------------------------------------------------------------------

/// A character of the document and where it is stored.
#[derive(Clone, Copy)]
struct Piece {
    c: char,
    fc: u32,
}

/// The characters in document order, from the piece table.
fn characters(word: &[u8], table: &[u8]) -> Option<Vec<Piece>> {
    let (fc, lcb) = (u32_at(word, 0x1A2)? as usize, u32_at(word, 0x1A6)? as usize);
    let mut clx = table.get(fc..fc.checked_add(lcb)?)?;
    while clx.first() == Some(&1) {
        let n = u16_at(clx, 1)? as usize;
        clx = clx.get(3 + n..)?;
    }
    if clx.first() != Some(&2) {
        return None;
    }
    let length = u32_at(clx, 1)? as usize;
    let plc = clx.get(5..5usize.checked_add(length)?)?;
    let n = plc.len().checked_sub(4)? / 12;
    let mut out: Vec<Piece> = Vec::new();
    for i in 0..n {
        let from = u32_at(plc, i * 4)? as usize;
        let to = u32_at(plc, (i + 1) * 4)? as usize;
        let stored = u32_at(plc, (n + 1) * 4 + i * 8 + 2)?;
        let count = to.checked_sub(from)?;
        if count > word.len() || out.len() + count > crate::limits::MAX_BOOK_TEXT_BYTES / 8 {
            return None;
        }
        if stored & 0x4000_0000 != 0 {
            // One byte a character (Windows-1252).
            let start = (stored & 0x3FFF_FFFF) as usize / 2;
            let bytes = word.get(start..start.checked_add(count)?)?;
            let text = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0;
            out.extend(text.chars().enumerate().map(|(k, c)| Piece { c, fc: (start + k) as u32 }));
        } else {
            let start = stored as usize;
            let bytes = word.get(start..start.checked_add(count * 2)?)?;
            let units = bytes.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]));
            let mut at = start as u32;
            for c in char::decode_utf16(units) {
                let c = c.unwrap_or('\u{FFFD}');
                out.push(Piece { c, fc: at });
                at += c.len_utf16() as u32 * 2;
            }
        }
    }
    Some(out)
}

/// The address in a field's instructions, if it is a link.
fn field_link(code: &str) -> Option<String> {
    let rest = code.trim_start().strip_prefix("HYPERLINK")?.trim_start();
    // `\l "bookmark"` is a place in the same document.
    let (local, rest) = match rest.strip_prefix("\\l") {
        Some(r) => (true, r.trim_start()),
        None => (false, rest),
    };
    let target = rest.strip_prefix('"')?.split('"').next()?;
    crate::safe_markup::safe_href(&if local { format!("#{target}") } else { target.to_string() })
}

struct Builder {
    blocks: Vec<Vec<Block>>,
    runs: Vec<Run>,
    rows: Vec<Vec<Vec<Block>>>,
    row: Vec<Vec<Block>>,
    cell: Vec<Block>,
    /// Open fields: the instructions so far, and whether the result has begun.
    fields: Vec<(String, bool)>,
    notes: usize,
}

impl Builder {
    fn text(&mut self, c: char, look: CharLook) {
        // Inside a field's instructions: not text of the document.
        if let Some((code, false)) = self.fields.last_mut() {
            code.push(c);
            return;
        }
        let link = self.fields.iter().rev().find_map(|(code, _)| field_link(code));
        match self.runs.last_mut() {
            Some(r) if r.note_ref.is_none() && r.bold == look.bold && r.italic == look.italic && r.underline == look.underline && r.link == link => r.text.push(c),
            _ => self.runs.push(Run { text: c.to_string(), bold: look.bold, italic: look.italic, underline: look.underline, link, ..Default::default() }),
        }
    }

    fn paragraph(&mut self, look: ParagraphLook) -> Block {
        let mut block = Block { runs: std::mem::take(&mut self.runs), ..Default::default() };
        let heading = look.outline.map(|o| o + 1).or_else(|| (1..=9).contains(&look.style).then_some(look.style as u8));
        if let Some(level) = heading {
            block.block_kind = BlockType::Heading;
            block.level = i32::from(level.min(6));
        } else if look.list > 0 && look.list < 0x7FF {
            block.block_kind = BlockType::List;
            block.level = i32::from(look.level) + 1;
        }
        block
    }

    fn end_table(&mut self) {
        if !self.cell.is_empty() {
            self.row.push(std::mem::take(&mut self.cell));
        }
        if !self.row.is_empty() {
            self.rows.push(std::mem::take(&mut self.row));
        }
        if !self.rows.is_empty() {
            let table = Block { block_kind: BlockType::Table, table_rows: Some(std::mem::take(&mut self.rows)), ..Default::default() };
            self.push(table);
        }
    }

    fn push(&mut self, block: Block) {
        if let Some(page) = self.blocks.last_mut() {
            page.push(block);
        }
    }
}

/// A file named `.doc`. Many are something else under that name: RTF, a web page saved by
/// Word, or a .docx.
pub fn read_doc_file(bytes: &[u8], title: &str, system_code_page: u32) -> Result<Document, String> {
    if is_compound_file(bytes) {
        return read_doc(bytes, title);
    }
    if crate::rtf_read::is_rtf(bytes) {
        return Ok(crate::rtf_read::import_rtf(bytes, title));
    }
    if bytes.starts_with(b"PK") {
        return crate::docx::read_docx(bytes, title).map_err(|e| format!("failed to parse: {e}"));
    }
    let text = crate::text_decode::decode_html(bytes, system_code_page);
    let start = text.trim_start().get(..200.min(text.trim_start().len())).unwrap_or("<").to_ascii_lowercase();
    if start.starts_with("<!doctype html") || start.starts_with("<html") || start.starts_with("<?xml") && text.contains("<html") {
        return Ok(crate::html::import_html(&text, title));
    }
    Err(damaged())
}

pub fn read_doc(bytes: &[u8], title: &str) -> Result<Document, String> {
    let compound = Compound::open(bytes).ok_or_else(damaged)?;
    if compound.stream("EncryptedPackage").is_some() {
        return Err("This document is protected with a password. Remove the password in Word, then open it again.".into());
    }
    let word = compound.stream("WordDocument").ok_or_else(damaged)?;
    let version = u16_at(&word, 2).ok_or_else(damaged)?;
    if u16_at(&word, 0) != Some(0xA5EC) || version < 0x00C0 {
        return Err(format!("This document was made by a version of Word older than Word 97, which Scan Master cannot read. {SAVE_AS_DOCX}"));
    }
    let flags = u16_at(&word, 0x0A).ok_or_else(damaged)?;
    if flags & 0x0100 != 0 {
        return Err("This document is protected with a password. Remove the password in Word, then open it again.".into());
    }
    let table = compound.stream(if flags & 0x0200 != 0 { "1Table" } else { "0Table" }).ok_or_else(damaged)?;
    let text = characters(&word, &table).ok_or_else(damaged)?;
    let length = |at: usize| u32_at(&word, at).unwrap_or(0) as usize;
    let (body_length, note_length) = (length(0x4C).min(text.len()), length(0x50));
    let paragraphs = formatted_ranges(&word, &table, 0x102, 13, paragraph_look);
    let looks = formatted_ranges(&word, &table, 0xFA, 1, char_look);

    // The footnotes' own text follows the body: each begins with its reference mark.
    let notes_end = body_length.saturating_add(note_length).min(text.len());
    let mut notes: Vec<Note> = Vec::new();
    for p in &text[body_length..notes_end] {
        match p.c {
            '\u{2}' => notes.push(Note { id: format!("n{}", notes.len() + 1), ..Default::default() }),
            c => {
                if let Some(note) = notes.last_mut() {
                    let c = if c == '\r' || c == '\u{b}' { '\n' } else { c };
                    if c == '\n' || c == '\t' || !c.is_control() {
                        match note.runs.last_mut() {
                            Some(r) => r.text.push(c),
                            None => note.runs.push(Run { text: c.to_string(), ..Default::default() }),
                        }
                    }
                }
            }
        }
    }
    for note in &mut notes {
        if let Some(r) = note.runs.last_mut() {
            r.text = r.text.trim_end().to_string();
        }
        if let Some(r) = note.runs.first_mut() {
            r.text = r.text.trim_start().to_string();
        }
    }

    let mut b = Builder { blocks: vec![Vec::new()], runs: Vec::new(), rows: Vec::new(), row: Vec::new(), cell: Vec::new(), fields: Vec::new(), notes: 0 };
    for p in &text[..body_length] {
        match p.c {
            '\r' | '\u{7}' | '\u{c}' => {
                let look = range_at(&paragraphs, p.fc);
                // A form feed ends a page (or a section) as well as its paragraph.
                if p.c == '\u{c}' {
                    if !b.runs.is_empty() {
                        let block = b.paragraph(look);
                        b.push(block);
                    }
                    b.end_table();
                    if b.blocks.last().is_some_and(|p| !p.is_empty()) {
                        b.blocks.push(Vec::new());
                    }
                } else if p.c == '\u{7}' && look.row_end {
                    b.runs.clear();
                    if !b.row.is_empty() {
                        let row = std::mem::take(&mut b.row);
                        b.rows.push(row);
                    }
                } else if p.c == '\u{7}' {
                    let block = b.paragraph(look);
                    b.cell.push(block);
                    let cell = std::mem::take(&mut b.cell);
                    b.row.push(cell);
                } else if look.in_table {
                    let block = b.paragraph(look);
                    b.cell.push(block);
                } else {
                    b.end_table();
                    let block = b.paragraph(look);
                    b.push(block);
                }
            }
            '\u{13}' => b.fields.push((String::new(), false)),
            '\u{14}' => {
                if let Some(field) = b.fields.last_mut() {
                    field.1 = true;
                }
            }
            '\u{15}' => {
                b.fields.pop();
            }
            '\u{2}' => {
                if b.notes < notes.len() {
                    let id = notes[b.notes].id.clone();
                    b.notes += 1;
                    b.runs.push(Run { text: b.notes.to_string(), note_ref: Some(id), superscript: true, ..Default::default() });
                }
            }
            '\u{b}' => b.text('\n', range_at(&looks, p.fc)),
            '\u{1e}' => b.text('-', range_at(&looks, p.fc)),
            '\t' => b.text('\t', range_at(&looks, p.fc)),
            c if c.is_control() => {} // pictures, drawings, optional hyphens
            c => b.text(c, range_at(&looks, p.fc)),
        }
    }
    if !b.runs.is_empty() {
        let block = b.paragraph(ParagraphLook::default());
        b.push(block);
    }
    b.end_table();
    if b.blocks.len() > 1 && b.blocks.last().is_some_and(Vec::is_empty) {
        b.blocks.pop();
    }

    let mut doc = Document { styles: crate::builtin_styles::create_default(), ..Default::default() };
    doc.metadata.title = title.to_string();
    doc.pages = b.blocks.into_iter().enumerate().map(|(i, blocks)| Page { number: i as i32 + 1, blocks, ..Default::default() }).collect();
    doc.notes = notes.into_iter().take(b.notes).collect();
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_files_are_refused_with_advice() {
        let magic = [0xD0u8, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        let mut looping = magic.to_vec();
        looping.resize(4096, 0); // every chain points at sector 0
        looping[0x1E] = 9;
        for bad in [Vec::new(), b"plain words".to_vec(), magic.to_vec(), looping] {
            assert!(read_doc(&bad, "x").unwrap_err().contains(".docx"));
        }
    }

    #[test]
    fn link_fields_are_understood() {
        assert_eq!(field_link(" HYPERLINK \"https://example.com/x\" \\o \"tip\" ").as_deref(), Some("https://example.com/x"));
        assert_eq!(field_link("HYPERLINK \\l \"chapter2\"").as_deref(), Some("#chapter2"));
        assert_eq!(field_link("HYPERLINK \"file:///c:/windows/x.exe\""), None);
        assert_eq!(field_link("PAGE"), None);
    }

    /// Every .doc named in the folder list is read: `SM_DOC_SAMPLES=a.doc;b.doc cargo test
    /// -p scanmaster-core doc_samples -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs sample files"]
    fn doc_samples() {
        for path in std::env::var("SM_DOC_SAMPLES").unwrap_or_default().split(';').filter(|p| !p.is_empty()) {
            let doc = read_doc(&std::fs::read(path).expect("read"), "x").unwrap_or_else(|e| panic!("{path}: {e}"));
            println!("== {path}: {} pages, {} notes", doc.pages.len(), doc.notes.len());
            for b in doc.pages.iter().flat_map(|p| &p.blocks) {
                let text: String = b.runs.iter().map(|r| r.text.as_str()).collect();
                match &b.table_rows {
                    Some(rows) => println!("Table {} rows", rows.len()),
                    None => println!("{:?}{} {}", b.block_kind, b.level, text),
                }
            }
        }
    }
}
