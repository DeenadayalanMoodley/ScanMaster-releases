//! Importer for Docling's lossless JSON (`DoclingDocument`, as written by
//! `docling-rs --to json`). Docling does layout analysis on PDFs and scans -
//! headings, lists, tables, code, pictures with captions, reading order, page
//! headers/footers removed - and this turns that into ScanMaster's `Document`:
//!
//! - one `Page` per PDF page (every item carries its page number in `prov`);
//! - `title` -> Heading 1, `section_header` -> Heading 2 and deeper, with the
//!   level taken from a leading section number ("1.2 Foo" -> Heading 3), else
//!   from the header's printed size relative to the other headers (estimated
//!   from its box and length), since Docling itself reports every section
//!   header as level 1;
//! - `list` groups -> list items (ordered when the item is `enumerated`,
//!   nested lists one level deeper);
//! - tables -> `table_rows` grids (spanned cells keep their text in the
//!   top-left slot; header cells bold), with the caption as a "Caption"
//!   paragraph before the table;
//! - pictures -> image blocks (embedded bytes into `image_data`, caption as alt
//!   text and as a "Caption" paragraph after it);
//! - `code` -> code blocks; everything in the `furniture` layer is skipped.
//!
//! Text cleanup: Docling keeps a PDF's justified spacing ("writing  shell")
//! and letter-spacing splits ("Histor  y"). Runs of spaces become one space;
//! with an `is_word` dictionary, a split is re-joined when the halves are not
//! both words but the joined form is ("Histor" + "y" -> "History").

use std::collections::HashMap;

use serde_json::Value;

use crate::dom::{Block, BlockType, Document, Page, Run};

/// Dictionary check used to re-join letter-spaced words; see the module docs.
pub type IsWord<'a> = &'a dyn Fn(&str) -> bool;

pub fn import_docling_json(json: &str, title: &str, is_word: Option<IsWord<'_>>) -> Result<Document, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("not Docling JSON: {e}"))?;
    if root.get("body").is_none() || root.get("texts").is_none() {
        return Err("not Docling JSON: no body/texts".to_string());
    }
    let page_count = root
        .get("pages")
        .and_then(Value::as_object)
        .map(|pages| pages.values().filter_map(|p| p.get("page_no").and_then(Value::as_u64)).max().unwrap_or(0))
        .unwrap_or(0)
        .max(1) as usize;

    let size_levels = root.get("texts").and_then(Value::as_array).map(|t| font_size_levels(t)).unwrap_or_default();
    let mut b = Builder {
        root: &root,
        size_levels,
        is_word,
        pages: vec![Vec::new(); page_count],
        current_page: 1,
        image_data: HashMap::new(),
        sheets: 0,
    };
    if let Some(children) = root["body"].get("children").and_then(Value::as_array) {
        for child in children {
            b.visit(child, 0);
        }
    }

    let mut doc = Document::default();
    doc.metadata.title = title.to_string();
    doc.pages = b
        .pages
        .into_iter()
        .enumerate()
        .map(|(i, blocks)| Page { number: i as i32 + 1, blocks, ..Default::default() })
        .collect();
    doc.image_data = b.image_data;
    Ok(doc)
}

struct Builder<'a> {
    root: &'a Value,
    /// Heading levels from printed size, by `texts` item address.
    size_levels: HashMap<usize, i32>,
    is_word: Option<IsWord<'a>>,
    /// Blocks per page, index = page number - 1.
    pages: Vec<Vec<Block>>,
    current_page: usize,
    image_data: HashMap<String, Vec<u8>>,
    /// Spreadsheet sheets seen so far (sheet N is page N).
    sheets: usize,
}

impl<'a> Builder<'a> {
    /// `{"$ref": "#/texts/12"}` -> the referenced item.
    fn resolve(&self, reference: &Value) -> Option<&'a Value> {
        let path = reference.get("$ref")?.as_str()?.strip_prefix("#/")?;
        let (kind, idx) = path.split_once('/')?;
        self.root.get(kind)?.get(idx.parse::<usize>().ok()?)
    }

    fn push(&mut self, item: &Value, block: Block) {
        if let Some(page) = item
            .get("prov")
            .and_then(Value::as_array)
            .and_then(|p| p.first())
            .and_then(|p| p.get("page_no"))
            .and_then(Value::as_u64)
        {
            self.current_page = (page as usize).clamp(1, self.pages.len());
        }
        self.pages[self.current_page - 1].push(block);
    }

    fn visit(&mut self, reference: &Value, list_depth: i32) {
        let Some(item) = self.resolve(reference) else { return };
        if item.get("content_layer").and_then(Value::as_str) == Some("furniture") {
            return; // running headers/footers, page numbers
        }
        let is_group = reference["$ref"].as_str().is_some_and(|r| r.starts_with("#/groups/"));
        let label = item.get("label").and_then(Value::as_str).unwrap_or("");
        if is_group && label == "sheet" {
            // A spreadsheet sheet: its own page, headed by the sheet's name.
            self.sheets += 1;
            self.current_page = self.sheets.clamp(1, self.pages.len());
            if let Some(name) = item.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()) {
                let runs = vec![Run { text: name.trim().to_string(), ..Default::default() }];
                self.pages[self.current_page - 1].push(Block { block_kind: BlockType::Heading, level: 1, style: "Heading 1".into(), runs, ..Default::default() });
            }
        }
        if is_group {
            let depth = if matches!(label, "list" | "ordered_list") { list_depth + 1 } else { list_depth };
            self.visit_children(item, depth);
            return;
        }
        let kind = reference["$ref"].as_str().unwrap_or("");
        if kind.starts_with("#/tables/") {
            self.table(item);
        } else if kind.starts_with("#/pictures/") {
            self.picture(item);
        } else if kind.starts_with("#/texts/") {
            self.text(item, label, list_depth);
        }
        // Nested content (e.g. a sub-list under a list item).
        self.visit_children(item, list_depth);
    }

    fn visit_children(&mut self, item: &Value, list_depth: i32) {
        if let Some(children) = item.get("children").and_then(Value::as_array) {
            for child in children {
                self.visit(child, list_depth);
            }
        }
    }

    fn clean(&self, text: &str) -> String {
        clean_text(text, self.is_word)
    }

    fn runs(&self, item: &Value) -> Vec<Run> {
        let raw = item.get("text").and_then(Value::as_str).unwrap_or("");
        // Code keeps its exact spacing ("cat ch?" is a real command).
        let text = if item.get("label").and_then(Value::as_str) == Some("code") { raw.trim().to_string() } else { self.clean(raw) };
        let f = item.get("formatting");
        let flag = |k: &str| f.and_then(|f| f.get(k)).and_then(Value::as_bool).unwrap_or(false);
        let script = f.and_then(|f| f.get("script")).and_then(Value::as_str).unwrap_or("");
        vec![Run {
            text,
            bold: flag("bold"),
            italic: flag("italic"),
            underline: flag("underline"),
            strikethrough: flag("strikethrough"),
            superscript: script == "super",
            subscript: script == "sub",
            ..Default::default()
        }]
    }

    fn text(&mut self, item: &Value, label: &str, list_depth: i32) {
        let runs = self.runs(item);
        if runs.iter().all(|r| r.text.trim().is_empty()) {
            return;
        }
        let block = match label {
            "title" => Block { block_kind: BlockType::Heading, level: 1, style: "Heading 1".into(), runs, ..Default::default() },
            "section_header" => {
                let docling_level = item.get("level").and_then(Value::as_i64).unwrap_or(1);
                let level = match section_number_depth(&runs[0].text) {
                    Some(_) => heading_level(&runs[0].text, docling_level),
                    None => self.size_levels.get(&(item as *const Value as usize)).copied().unwrap_or_else(|| heading_level(&runs[0].text, docling_level)),
                };
                Block { block_kind: BlockType::Heading, level, style: format!("Heading {level}"), runs, ..Default::default() }
            }
            "list_item" => Block {
                block_kind: BlockType::List,
                is_ordered: item.get("enumerated").and_then(Value::as_bool).unwrap_or(false),
                level: list_depth.max(1),
                style: "Normal".into(),
                runs,
                ..Default::default()
            },
            "code" => Block { block_kind: BlockType::Code, style: "Code".into(), runs, ..Default::default() },
            // Captions are written next to their table/picture instead.
            "caption" if item.get("parent").is_some_and(|p| !is_body_ref(p)) => return,
            "caption" => Block { style: "Caption".into(), runs, ..Default::default() },
            _ => Block { style: "Normal".into(), runs, ..Default::default() },
        };
        self.push(item, block);
    }

    fn caption_text(&self, item: &Value) -> Option<String> {
        let caps = item.get("captions")?.as_array()?;
        let text: Vec<String> = caps
            .iter()
            .filter_map(|c| self.resolve(c))
            .filter_map(|c| c.get("text").and_then(Value::as_str))
            .map(|t| self.clean(t))
            .filter(|t| !t.is_empty())
            .collect();
        (!text.is_empty()).then(|| text.join(" "))
    }

    fn table(&mut self, item: &Value) {
        let Some(data) = item.get("data") else { return };
        let rows = data.get("num_rows").and_then(Value::as_u64).unwrap_or(0) as usize;
        let cols = data.get("num_cols").and_then(Value::as_u64).unwrap_or(0) as usize;
        if rows == 0 || cols == 0 || rows * cols > 100_000 {
            return;
        }
        let mut grid: Vec<Vec<Vec<Block>>> = vec![vec![Vec::new(); cols]; rows];
        for cell in data.get("table_cells").and_then(Value::as_array).into_iter().flatten() {
            let r = cell.get("start_row_offset_idx").and_then(Value::as_u64).unwrap_or(0) as usize;
            let c = cell.get("start_col_offset_idx").and_then(Value::as_u64).unwrap_or(0) as usize;
            if r >= rows || c >= cols || !grid[r][c].is_empty() {
                continue;
            }
            let text = self.clean(cell.get("text").and_then(Value::as_str).unwrap_or(""));
            let header = ["column_header", "row_header"]
                .iter()
                .any(|k| cell.get(*k).and_then(Value::as_bool).unwrap_or(false));
            grid[r][c].push(Block { style: "Normal".into(), runs: vec![Run { text, bold: header, ..Default::default() }], ..Default::default() });
        }
        for row in grid.iter_mut() {
            for cell in row.iter_mut() {
                if cell.is_empty() {
                    cell.push(Block { style: "Normal".into(), ..Default::default() });
                }
            }
        }
        if let Some(caption) = self.caption_text(item) {
            self.push(item, Block { style: "Caption".into(), runs: vec![Run { text: caption, ..Default::default() }], ..Default::default() });
        }
        self.push(item, Block { block_kind: BlockType::Table, table_rows: Some(grid), ..Default::default() });
    }

    fn picture(&mut self, item: &Value) {
        let caption = self.caption_text(item);
        let bytes = item
            .get("image")
            .and_then(|i| i.get("uri"))
            .and_then(Value::as_str)
            .and_then(decode_data_uri);
        if let Some(bytes) = bytes {
            let ext = if bytes.starts_with(&[0xFF, 0xD8]) { "jpg" } else { "png" };
            let key = format!("images/docling_p{:04}_{}.{ext}", self.current_page, self.image_data.len() + 1);
            self.image_data.insert(key.clone(), bytes);
            let alt = caption.clone().unwrap_or_else(|| format!("Image on page {}", self.current_page));
            self.push(item, Block { block_kind: BlockType::Image, image_path: Some(key), image_alt: Some(alt).filter(|a| !a.trim().is_empty()), ..Default::default() });
        }
        if let Some(caption) = caption {
            self.push(item, Block { style: "Caption".into(), runs: vec![Run { text: caption, ..Default::default() }], ..Default::default() });
        }
    }
}

fn is_body_ref(parent: &Value) -> bool {
    parent.get("$ref").and_then(Value::as_str) == Some("#/body")
}

fn decode_data_uri(uri: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let (meta, payload) = uri.strip_prefix("data:")?.split_once(',')?;
    if !meta.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(payload.trim()).ok()
}

/// Printed size of a text item, estimated from its box: area / characters
/// ~ 0.55 x size^2 (character width ~ 0.55 em at ~1.0-1.2 line height), which
/// holds for wrapped headers too, unlike the box height alone.
fn estimated_font_size(item: &Value) -> Option<f64> {
    let b = item.get("prov")?.as_array()?.first()?.get("bbox")?;
    let (l, r, t, bottom) = (b.get("l")?.as_f64()?, b.get("r")?.as_f64()?, b.get("t")?.as_f64()?, b.get("b")?.as_f64()?);
    let chars = item.get("text")?.as_str()?.chars().filter(|c| !c.is_whitespace()).count();
    let area = (r - l).abs() * (t - bottom).abs();
    (chars > 0 && area > 0.0).then(|| (area / (0.55 * chars as f64)).sqrt())
}

/// Heading levels for the unnumbered section headers, from their printed
/// size: sizes are grouped into tiers (a new tier starts below 87% of the
/// current tier's largest), the biggest tiers become Heading 2, 3 and 4, and
/// headers no bigger than body text (run-in headings) the lowest level. A
/// lone header far bigger than the rest (a cover or book title) is Heading 1.
/// Empty when sizes don't separate into at least two tiers - the caller then
/// keeps Docling's own level.
fn font_size_levels(texts: &[Value]) -> HashMap<usize, i32> {
    let mut body: Vec<f64> = texts
        .iter()
        .filter(|t| t.get("label").and_then(Value::as_str) == Some("text"))
        .filter_map(estimated_font_size)
        .collect();
    body.sort_by(f64::total_cmp);
    let body_size = body.get(body.len() / 2).copied().unwrap_or(0.0);
    let mut headers: Vec<(usize, f64)> = texts
        .iter()
        .filter(|t| t.get("label").and_then(Value::as_str) == Some("section_header"))
        .filter(|t| t.get("text").and_then(Value::as_str).is_some_and(|x| section_number_depth(x).is_none()))
        .filter_map(|t| Some((t as *const Value as usize, estimated_font_size(t)?)))
        .collect();
    headers.sort_by(|a, b| b.1.total_cmp(&a.1));
    let run_in_limit = body_size * 1.1;
    let mut tiers: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut run_in: Vec<usize> = Vec::new();
    for (key, size) in headers {
        if body_size > 0.0 && size <= run_in_limit {
            run_in.push(key);
        } else if tiers.last().is_some_and(|t| size >= t[0].1 * 0.87) {
            tiers.last_mut().unwrap().push((key, size));
        } else {
            tiers.push(vec![(key, size)]);
        }
    }
    if tiers.len() + usize::from(!run_in.is_empty()) < 2 {
        return HashMap::new();
    }
    let mut out = HashMap::new();
    let mut next = 2;
    for (i, tier) in tiers.iter().enumerate() {
        let title_like = i == 0 && tier.len() == 1 && tiers.get(1).is_some_and(|t| tier[0].1 > t[0].1 * 1.8);
        let level = if title_like { 1 } else { let l = next.min(4); next += 1; l };
        for (key, _) in tier {
            out.insert(*key, level);
        }
    }
    let lowest = next.clamp(2, 4);
    for key in run_in {
        out.insert(key, lowest);
    }
    out
}

/// Depth of a leading section number ("3.1 Words" -> 2), `None` if unnumbered.
fn section_number_depth(text: &str) -> Option<usize> {
    let number = text.split_whitespace().next()?.trim_end_matches('.');
    let parts: Vec<&str> = number.split('.').collect();
    let numbered = !number.is_empty()
        && parts.len() <= 5
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
        && text.split_whitespace().count() > 1;
    numbered.then_some(parts.len())
}

/// Heading level for a Docling section header. Docling reports nearly every
/// header as level 1 (measured on real books), so a leading section number
/// decides when present: "3 Foo" -> 2, "3.1 Foo" -> 3, "3.1.4 Foo" -> 4. Otherwise
/// Docling's own level + 1 (the title is Heading 1). Capped at 6.
fn heading_level(text: &str, docling_level: i64) -> i32 {
    let first = text.split_whitespace().next().unwrap_or("");
    let number = first.trim_end_matches('.');
    let parts: Vec<&str> = number.split('.').collect();
    let numbered = !number.is_empty()
        && parts.len() <= 5
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
        && text.split_whitespace().count() > 1;
    let level = if numbered { parts.len() as i64 + 1 } else { docling_level.max(1) + 1 };
    level.clamp(1, 6) as i32
}

/// Collapses runs of spaces to one, re-joining letter-spaced words first when
/// a dictionary is available (see the module docs).
pub fn clean_text(text: &str, is_word: Option<IsWord<'_>>) -> String {
    // Words with the width of the gap before each (1 = one space, 2 = wider).
    let mut tokens: Vec<(usize, &str)> = Vec::new();
    let mut gap = 0usize;
    let mut start = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                tokens.push((gap, &text[s..i]));
                gap = 0;
            }
            gap += 1;
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        tokens.push((gap, &text[s..]));
    }
    if tokens.is_empty() {
        return String::new();
    }
    // Justified text has wide gaps between many of its words; letter-spaced
    // splits are rare. Only in text that doesn't look justified may a split
    // with a real-word half ("For ms" -> "Forms") be joined. (Headings and
    // list items are too short to be justified.)
    let wide_gaps = tokens.iter().skip(1).filter(|(g, _)| *g >= 2).count();
    let justified = tokens.len() >= 8 && wide_gaps * 3 > tokens.len();
    let mut out = String::from(tokens[0].1);
    for (gap, word) in &tokens[1..] {
        let joinable = is_word.is_some_and(|is_word| {
            let left = out.rsplit(' ').next().unwrap_or("");
            // A single space only joins on the strongest evidence (a half
            // that is not a word): "librar y", "Sor t".
            should_join(left, word, is_word, *gap >= 2 && !justified)
        });
        if !joinable {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `allow_short_word_half`: also join when both halves are words but one is
/// only one or two letters ("For ms", "Ar guments": "ms" and "ar" are in the
/// dictionary too).
fn should_join(left: &str, right: &str, is_word: &dyn Fn(&str) -> bool, allow_short_word_half: bool) -> bool {
    let l = left.trim_start_matches(|c: char| !c.is_alphabetic());
    let r = right.trim_end_matches(|c: char| !c.is_alphabetic());
    if l.is_empty() || r.is_empty() || !l.chars().all(char::is_alphabetic) || !r.chars().all(char::is_alphabetic) {
        return false;
    }
    // A split's second half starts lowercase ("Histor y", "Ar guments").
    if !r.chars().next().is_some_and(char::is_lowercase) {
        return false;
    }
    if !is_word(&format!("{l}{r}")) {
        return false;
    }
    let a_half_is_not_a_word = !is_word(l) || !is_word(r);
    let a_half_is_tiny = l.chars().count() <= 2 || r.chars().count() <= 2;
    a_half_is_not_a_word || (allow_short_word_half && a_half_is_tiny)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &str) -> bool {
        ["history", "arguments", "forms", "writing", "shell", "scripts", "over", "view", "the", "a", "ar", "ms", "for", "in", "to", "into", "log", "then"]
            .contains(&w.to_lowercase().as_str())
    }

    #[test]
    fn clean_text_rejoins_letter_spaced_words_but_not_justified_gaps() {
        let is_word: IsWord = &words;
        assert_eq!(clean_text("Histor  y", Some(is_word)), "History");
        assert_eq!(clean_text("Ar  guments, For  ms.", Some(is_word)), "Arguments, Forms.");
        assert_eq!(clean_text("writing  shell  scripts", Some(is_word)), "writing shell scripts");
        assert_eq!(clean_text("Over  view", Some(is_word)), "Over view", "both halves are words: left alone");
        assert_eq!(clean_text("Histor  y", None), "Histor y", "no dictionary: spaces collapse only");
        assert_eq!(clean_text("Redirection  For  ms", Some(is_word)), "Redirection Forms", "short real-word half joins outside justified text");
        assert_eq!(clean_text("the readline histor y for input", Some(is_word)), "the readline history for input", "single space, non-word half");
        assert_eq!(clean_text("log in to", Some(is_word)), "log in to", "single space, both halves words: never joined");
        assert_eq!(
            clean_text("log  in  to  the  shell  then  writing  scripts", Some(is_word)),
            "log in to the shell then writing scripts",
            "justified text: \"in to\" is not glued into \"into\""
        );
    }

    #[test]
    fn unnumbered_headers_get_levels_from_their_printed_size() {
        // A header `size` points tall and one line long gets a box of
        // height ~size and width ~0.55 x size x chars.
        let item = |label: &str, text: &str, size: f64| {
            let chars = text.chars().filter(|c| !c.is_whitespace()).count() as f64;
            serde_json::json!({"label": label, "text": text, "level": 1,
                "prov": [{"page_no": 1, "bbox": {"l": 50.0, "r": 50.0 + 0.55 * size * chars, "t": 700.0, "b": 700.0 - size}}]})
        };
        let texts = vec![
            item("section_header", "Book Title", 46.0),
            item("section_header", "Chapter", 17.0),
            item("section_header", "Another Chapter", 16.0),
            item("section_header", "Section", 13.0),
            item("section_header", "Subsection", 11.0),
            item("section_header", "Run in", 9.2),
            item("section_header", "2.1 Numbered", 30.0),
            item("text", "Body text of the book at nine points.", 9.0),
            item("text", "More body text.", 9.0),
        ];
        let levels = font_size_levels(&texts);
        let level_of = |i: usize| levels.get(&(&texts[i] as *const Value as usize)).copied();
        assert_eq!(level_of(0), Some(1), "a lone huge header is the title");
        assert_eq!((level_of(1), level_of(2)), (Some(2), Some(2)));
        assert_eq!(level_of(3), Some(3));
        assert_eq!(level_of(4), Some(4));
        assert_eq!(level_of(5), Some(4), "body-sized run-in header -> lowest level");
        assert_eq!(level_of(6), None, "numbered headers keep the section-number rule");
        // Every header the same size: no information, Docling's level stays.
        let flat = vec![item("section_header", "A", 12.0), item("section_header", "B", 12.0), item("text", "body", 9.0)];
        assert!(font_size_levels(&flat).is_empty());
    }

    /// Heading levels for a real Docling JSON: `SM_DOCLING_JSON=path cargo
    /// test ... real_docling_heading_levels -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_docling_heading_levels() {
        let path = std::env::var("SM_DOCLING_JSON").expect("SM_DOCLING_JSON");
        let doc = import_docling_json(&std::fs::read_to_string(path).unwrap(), "t", None).unwrap();
        for b in doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| b.block_kind == BlockType::Heading).take(40) {
            println!("H{} {}{}", b.level, "  ".repeat(b.level as usize), b.runs.iter().map(|r| r.text.as_str()).collect::<String>());
        }
    }

    #[test]
    fn heading_level_uses_section_numbers_else_docling_level_plus_one() {
        assert_eq!(heading_level("Introduction", 1), 2);
        assert_eq!(heading_level("3 Shell Grammar", 1), 2);
        assert_eq!(heading_level("3.1 Words", 1), 3);
        assert_eq!(heading_level("3.1.4. Quoting", 1), 4);
        assert_eq!(heading_level("1999", 1), 2, "a bare number is not a section number");
        assert_eq!(heading_level("x", 9), 6);
    }

    const SAMPLE: &str = r##"{
      "schema_name": "DoclingDocument",
      "body": {"self_ref": "#/body", "children": [
        {"$ref": "#/texts/0"}, {"$ref": "#/texts/1"}, {"$ref": "#/groups/0"},
        {"$ref": "#/tables/0"}, {"$ref": "#/texts/5"}, {"$ref": "#/pictures/0"}, {"$ref": "#/texts/7"}
      ]},
      "groups": [{"self_ref": "#/groups/0", "label": "list", "children": [{"$ref": "#/texts/2"}, {"$ref": "#/texts/3"}]}],
      "texts": [
        {"label": "title", "text": "Book  Title", "prov": [{"page_no": 1}]},
        {"label": "text", "text": "Plain  text.", "prov": [{"page_no": 1}], "formatting": {"bold": true, "italic": false}},
        {"label": "list_item", "text": "one", "enumerated": true, "prov": [{"page_no": 1}]},
        {"label": "list_item", "text": "two", "enumerated": true, "prov": [{"page_no": 1}]},
        {"label": "caption", "text": "Table 1: Keys", "parent": {"$ref": "#/tables/0"}, "prov": [{"page_no": 2}]},
        {"label": "section_header", "text": "2.1 Details", "level": 1, "prov": [{"page_no": 2}]},
        {"label": "caption", "text": "A cat", "parent": {"$ref": "#/pictures/0"}, "prov": [{"page_no": 3}]},
        {"label": "page_footer", "text": "17", "content_layer": "furniture", "prov": [{"page_no": 3}]}
      ],
      "tables": [{"label": "table", "prov": [{"page_no": 2}], "captions": [{"$ref": "#/texts/4"}],
        "data": {"num_rows": 2, "num_cols": 2, "table_cells": [
          {"start_row_offset_idx": 0, "start_col_offset_idx": 0, "text": "vi", "column_header": true},
          {"start_row_offset_idx": 0, "start_col_offset_idx": 1, "text": "Emacs", "column_header": true},
          {"start_row_offset_idx": 1, "start_col_offset_idx": 0, "text": "k"}
        ]}}],
      "pictures": [{"label": "picture", "prov": [{"page_no": 3}], "captions": [{"$ref": "#/texts/6"}],
        "image": {"uri": "data:image/png;base64,iVBORw0KGgo="}}],
      "pages": {"1": {"page_no": 1}, "2": {"page_no": 2}, "3": {"page_no": 3}}
    }"##;

    #[test]
    fn imports_pages_headings_lists_tables_pictures_and_drops_furniture() {
        let doc = import_docling_json(SAMPLE, "Doc", None).unwrap();
        assert_eq!(doc.pages.len(), 3);
        let p1 = &doc.pages[0].blocks;
        assert_eq!((p1[0].block_kind.clone(), p1[0].level, p1[0].runs[0].text.as_str()), (BlockType::Heading, 1, "Book Title"));
        assert!(p1[1].runs[0].bold);
        assert_eq!(p1[1].runs[0].text, "Plain text.");
        assert!(p1[2..4].iter().all(|b| b.block_kind == BlockType::List && b.is_ordered));

        let p2 = &doc.pages[1].blocks;
        assert_eq!((p2[0].style.as_str(), p2[0].runs[0].text.as_str()), ("Caption", "Table 1: Keys"));
        let rows = p2[1].table_rows.as_ref().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows[0][0][0].runs[0].bold, "header cells bold");
        assert_eq!(rows[1][0][0].runs[0].text, "k");
        assert!(rows[1][1][0].runs.is_empty(), "missing cell stays an empty slot");
        assert_eq!((p2[2].block_kind.clone(), p2[2].level), (BlockType::Heading, 3), "2.1 -> Heading 3");
        assert_eq!(p2.len(), 3, "the table caption is not repeated as a loose paragraph");

        let p3 = &doc.pages[2].blocks;
        assert_eq!(p3[0].block_kind, BlockType::Image);
        assert_eq!(p3[0].image_alt.as_deref(), Some("A cat"));
        assert_eq!(doc.image_data.get(p3[0].image_path.as_deref().unwrap()).map(|b| &b[..4]), Some(&[0x89, b'P', b'N', b'G'][..]));
        assert_eq!((p3[1].style.as_str(), p3[1].runs[0].text.as_str()), ("Caption", "A cat"));
        assert_eq!(p3.len(), 2, "furniture (page footer) dropped");
    }

    #[test]
    fn spreadsheet_sheets_become_pages_headed_by_their_names() {
        let json = r##"{
          "body": {"children": [{"$ref": "#/groups/0"}, {"$ref": "#/groups/1"}]},
          "groups": [
            {"label": "sheet", "name": "Grades", "children": [{"$ref": "#/tables/0"}]},
            {"label": "sheet", "name": "Empty", "children": []}
          ],
          "texts": [],
          "tables": [{"prov": [{"page_no": 1}], "data": {"num_rows": 1, "num_cols": 2, "table_cells": [
            {"start_row_offset_idx": 0, "start_col_offset_idx": 0, "text": "Greg"},
            {"start_row_offset_idx": 0, "start_col_offset_idx": 1, "text": "B"}]}}],
          "pages": {"1": {"page_no": 1}, "2": {"page_no": 2}}
        }"##;
        let doc = import_docling_json(json, "Book", None).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[0].blocks[0].runs[0].text, "Grades");
        assert_eq!(doc.pages[0].blocks[1].block_kind, BlockType::Table);
        assert_eq!(doc.pages[1].blocks.len(), 1, "an empty sheet still shows its name");
        assert_eq!(doc.pages[1].blocks[0].runs[0].text, "Empty");
    }

    #[test]
    fn rejects_non_docling_json() {
        assert!(import_docling_json("{\"a\":1}", "x", None).is_err());
        assert!(import_docling_json("not json", "x", None).is_err());
    }
}
