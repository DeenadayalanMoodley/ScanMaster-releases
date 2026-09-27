//! The structured-JSON document format AI providers are asked to return
//! (File > Upload to AI), and its conversion into a `Document` with real
//! headings, lists, tables and quotes - so the result is navigable with a
//! screen reader and editable like any other document.
//!
//! The model is told the format in `SYSTEM_PROMPT`. Replies are parsed
//! leniently: code fences and chatter around the JSON are ignored, a reply
//! cut off mid-way (the model ran out of output tokens) keeps every block
//! that was complete, and a reply with no JSON at all is taken as Markdown.

use crate::Document;
use serde_json::Value;

/// Tells the model exactly what to return.
pub const SYSTEM_PROMPT: &str = r#"You convert documents into a structured JSON representation for an accessible document editor used by blind and low-vision readers.
Reply with ONE JSON object and nothing else (no Markdown fences, no commentary), in this form:
{
  "title": "document title",
  "blocks": [
    {"type": "heading", "level": 1, "text": "..."},
    {"type": "paragraph", "text": "..."},
    {"type": "list", "ordered": false, "items": ["...", {"text": "...", "items": ["nested item"]}]},
    {"type": "table", "caption": "...", "header": ["column", "column"], "rows": [["cell", "cell"]]},
    {"type": "quote", "text": "..."},
    {"type": "code", "language": "...", "text": "..."},
    {"type": "image", "description": "what the image shows, as alt text"},
    {"type": "page_break"}
  ]
}
Rules: keep ALL of the document's text, in reading order; use heading levels 1-6 for the real document structure; one paragraph per block (join lines broken only by the page layout); tables as real rows and cells; describe every image, chart or diagram in an image block; leave out page headers, footers and page numbers; inside "text" you may use **bold** and *italic*. Escape JSON strings correctly."#;

/// Parses a reply into (title, blocks), or None if it holds no usable JSON.
pub fn parse_reply(reply: &str) -> Option<(String, Vec<Value>)> {
    let start = reply.find('{')?;
    let body = &reply[start..];
    let value: Value = match serde_json::from_str::<Value>(body.trim_end().trim_end_matches("```").trim_end()) {
        Ok(v) => v,
        Err(_) => {
            // Take the longest prefix that parses (trailing chatter), else
            // repair a cut-off reply by closing it after its last whole block.
            let end = body.rfind('}')?;
            serde_json::from_str::<Value>(&body[..=end]).ok().or_else(|| repair_truncated(body))?
        }
    };
    let title = value.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let blocks = match value.get("blocks") {
        Some(Value::Array(b)) => b.clone(),
        _ => match value.get("pages") {
            // Also accept {"pages": [{"blocks": [...]}, ...]}.
            Some(Value::Array(pages)) => {
                let mut all = Vec::new();
                for (i, page) in pages.iter().enumerate() {
                    if i > 0 {
                        all.push(serde_json::json!({"type": "page_break"}));
                    }
                    if let Some(Value::Array(b)) = page.get("blocks") {
                        all.extend(b.iter().cloned());
                    }
                }
                all
            }
            _ => return None,
        },
    };
    Some((title, blocks))
}

/// A reply cut off inside the blocks array: keep the complete blocks.
fn repair_truncated(body: &str) -> Option<Value> {
    let blocks_at = body.find("\"blocks\"")?;
    let array_at = blocks_at + body[blocks_at..].find('[')?;
    // Walk the array, tracking nesting and strings, remembering where each
    // top-level block ends.
    let bytes = body.as_bytes();
    let (mut depth, mut in_string, mut escaped, mut last_block_end) = (0i32, false, false, None);
    for (i, &b) in bytes.iter().enumerate().skip(array_at + 1) {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 && b == b'}' {
                    last_block_end = Some(i);
                }
                if depth < 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    let end = last_block_end?;
    serde_json::from_str(&format!("{}]}}", &body[..=end])).ok()
}

/// Builds the document for `blocks`: HTML with real structure, imported the
/// way ScanMaster opens web pages. Each `page_break` starts a new page.
/// `image` blocks become a described image paragraph, or - when
/// `image_bytes` is given (a single uploaded picture) - that picture with
/// the description as its alt text.
pub fn to_document(title: &str, blocks: &[Value], image_bytes: Option<&[u8]>) -> Document {
    let mut pages_html: Vec<String> = vec![String::new()];
    let mut image_used = false;
    for block in blocks {
        let kind = block.get("type").and_then(Value::as_str).unwrap_or("paragraph").to_ascii_lowercase();
        let text = block_text(block);
        let html = pages_html.last_mut().expect("at least one page");
        match kind.as_str() {
            "page_break" | "pagebreak" | "page-break" => {
                pages_html.push(String::new());
            }
            "heading" | "title" => {
                let level = block.get("level").and_then(Value::as_i64).unwrap_or(if kind == "title" { 1 } else { 2 }).clamp(1, 6);
                html.push_str(&format!("<h{level}>{}</h{level}>\n", inline(&text)));
            }
            "list" => html.push_str(&list_html(block)),
            "table" => html.push_str(&table_html(block)),
            "quote" | "blockquote" => html.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", inline(&text))),
            "code" => html.push_str(&format!("<pre><code>{}</code></pre>\n", escape(&text))),
            "image" | "figure" => {
                let description = block.get("description").or_else(|| block.get("alt")).and_then(Value::as_str).map(str::to_string).unwrap_or(text);
                if image_bytes.is_some() && !image_used {
                    image_used = true;
                    html.push_str(&format!("<p><img src=\"uploaded-image\" alt=\"{}\"></p>\n", escape(&description)));
                } else {
                    html.push_str(&format!("<p><em>Image: {}</em></p>\n", inline(&description)));
                }
            }
            _ => {
                if looks_like_markdown(&text) {
                    // Models often put a list or table inside a paragraph as
                    // Markdown lines ("- item"); make those real structure.
                    html.push_str(&markdown_html(&text));
                } else if !text.trim().is_empty() {
                    for para in text.split("\n\n") {
                        html.push_str(&format!("<p>{}</p>\n", inline(para.trim()).replace('\n', "<br>")));
                    }
                }
            }
        }
    }
    let title = if title.trim().is_empty() { "Untitled" } else { title.trim() };
    let mut doc = Document::default();
    doc.metadata.title = title.to_string();
    for (i, html) in pages_html.iter().enumerate() {
        let html = if html.trim().is_empty() { "<p></p>".to_string() } else { html.clone() };
        let mut part = crate::html::import_html(&html, title);
        if let Some(bytes) = image_bytes {
            crate::html::resolve_html_images(&mut part, &|src| (src == "uploaded-image").then(|| bytes.to_vec()));
        }
        doc.image_data.extend(part.image_data.drain());
        let blocks: Vec<crate::dom::Block> = part.pages.into_iter().flat_map(|p| p.blocks).collect();
        doc.pages.push(crate::dom::Page { number: i as i32 + 1, blocks, ..Default::default() });
    }
    doc
}

/// A document from a reply that wasn't JSON: read as Markdown.
pub fn markdown_fallback(reply: &str, title: &str) -> Document {
    let md = reply.trim().trim_start_matches("```markdown").trim_start_matches("```").trim_end_matches("```");
    crate::markdown::import_markdown(md, title)
}

/// True when text has Markdown block syntax on its own lines: list items,
/// numbered items, headings or table rows.
fn looks_like_markdown(text: &str) -> bool {
    text.lines().count() > 1
        && text.lines().any(|l| {
            let t = l.trim_start();
            t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || t.starts_with("# ") || t.starts_with("## ") || t.starts_with('|')
                || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit()))
        })
}

fn markdown_html(text: &str) -> String {
    use pulldown_cmark::{html, Options, Parser};
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(text, options));
    out
}

fn block_text(block: &Value) -> String {
    match block.get("text").or_else(|| block.get("content")) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n"),
        Some(other) if !other.is_null() => other.to_string(),
        _ => String::new(),
    }
}

fn list_html(block: &Value) -> String {
    let ordered = block.get("ordered").and_then(Value::as_bool).unwrap_or(false);
    let tag = if ordered { "ol" } else { "ul" };
    let mut out = format!("<{tag}>\n");
    if let Some(Value::Array(items)) = block.get("items") {
        for item in items {
            match item {
                Value::String(s) => out.push_str(&format!("<li>{}</li>\n", inline(s))),
                Value::Object(_) => {
                    out.push_str(&format!("<li>{}", inline(&block_text(item))));
                    if item.get("items").is_some() {
                        out.push_str(&list_html(item));
                    }
                    out.push_str("</li>\n");
                }
                other => out.push_str(&format!("<li>{}</li>\n", escape(&other.to_string()))),
            }
        }
    }
    out.push_str(&format!("</{tag}>\n"));
    out
}

fn table_html(block: &Value) -> String {
    let cell = |v: &Value| match v {
        Value::String(s) => inline(s),
        Value::Null => String::new(),
        other => escape(&other.to_string()),
    };
    let mut out = String::from("<table>\n");
    if let Some(caption) = block.get("caption").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) {
        out.push_str(&format!("<caption>{}</caption>\n", inline(caption)));
    }
    if let Some(Value::Array(header)) = block.get("header") {
        if !header.is_empty() {
            out.push_str("<tr>");
            for h in header {
                out.push_str(&format!("<th>{}</th>", cell(h)));
            }
            out.push_str("</tr>\n");
        }
    }
    if let Some(Value::Array(rows)) = block.get("rows") {
        for row in rows {
            out.push_str("<tr>");
            match row {
                Value::Array(cells) => {
                    for c in cells {
                        out.push_str(&format!("<td>{}</td>", cell(c)));
                    }
                }
                other => out.push_str(&format!("<td>{}</td>", cell(other))),
            }
            out.push_str("</tr>\n");
        }
    }
    out.push_str("</table>\n");
    out
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Escapes text and turns **bold** and *italic* into real formatting.
fn inline(s: &str) -> String {
    static BOLD: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\*\*(.+?)\*\*").expect("valid"));
    static ITALIC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\*([^*\s][^*]*?)\*").expect("valid"));
    let escaped = escape(s);
    let bold = BOLD.replace_all(&escaped, "<strong>$1</strong>");
    ITALIC.replace_all(&bold, "<em>$1</em>").into_owned()
}

/// The same JSON format for a finished document (used when a document
/// service - not an AI model - did the conversion, and for "Also open the
/// JSON"), so every route gives one structured representation.
pub fn document_to_json(doc: &Document) -> Value {
    use crate::dom::{Block, BlockType};
    fn text(b: &Block) -> String {
        b.runs.iter().map(|r| r.text.as_str()).collect::<String>().trim().to_string()
    }
    fn list_value(items: &[&Block], start: usize, level: i32) -> (Value, usize) {
        let ordered = items.get(start).is_some_and(|b| b.is_ordered);
        let mut out = Vec::new();
        let mut i = start;
        while i < items.len() && items[i].level >= level {
            if items[i].level > level {
                let (nested, next) = list_value(items, i, items[i].level);
                if let Some(Value::Object(last)) = out.last_mut() {
                    last.insert("items".into(), nested["items"].clone());
                } else {
                    out.push(serde_json::json!({"text": "", "items": nested["items"].clone()}));
                }
                i = next;
            } else {
                out.push(serde_json::json!({"text": text(items[i])}));
                i += 1;
            }
        }
        (serde_json::json!({"type": "list", "ordered": ordered, "items": out}), i)
    }
    let mut blocks = Vec::new();
    for (p, page) in doc.pages.iter().enumerate() {
        if p > 0 {
            blocks.push(serde_json::json!({"type": "page_break"}));
        }
        let mut i = 0;
        while i < page.blocks.len() {
            let b = &page.blocks[i];
            match b.block_kind {
                BlockType::List => {
                    let run: Vec<&Block> = page.blocks[i..].iter().take_while(|x| x.block_kind == BlockType::List).collect();
                    let base = run.iter().map(|x| x.level).min().unwrap_or(1);
                    let (list, used) = list_value(&run, 0, base);
                    blocks.push(list);
                    i += used.max(1);
                    continue;
                }
                BlockType::Heading => blocks.push(serde_json::json!({"type": "heading", "level": b.level.clamp(1, 6), "text": text(b)})),
                BlockType::Quote => blocks.push(serde_json::json!({"type": "quote", "text": text(b)})),
                BlockType::Code => blocks.push(serde_json::json!({"type": "code", "text": b.runs.iter().map(|r| r.text.as_str()).collect::<String>()})),
                BlockType::Image => blocks.push(serde_json::json!({"type": "image", "description": b.image_alt.clone().unwrap_or_default()})),
                BlockType::Break => {}
                BlockType::Table => {
                    let rows: Vec<Vec<String>> = b.table_rows.as_ref().map(|rows| {
                        rows.iter().map(|row| row.iter().map(|cell| cell.iter().map(text).collect::<Vec<_>>().join(" ")).collect()).collect()
                    }).unwrap_or_default();
                    let (header, body) = match rows.split_first() {
                        Some((h, rest)) => (h.clone(), rest.to_vec()),
                        None => (Vec::new(), Vec::new()),
                    };
                    blocks.push(serde_json::json!({"type": "table", "header": header, "rows": body}));
                }
                BlockType::Paragraph => {
                    let t = text(b);
                    if !t.is_empty() {
                        blocks.push(serde_json::json!({"type": "paragraph", "text": t}));
                    }
                }
            }
            i += 1;
        }
    }
    serde_json::json!({"title": doc.metadata.title, "blocks": blocks})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::BlockType;

    fn kinds(doc: &Document) -> Vec<BlockType> {
        doc.pages.iter().flat_map(|p| p.blocks.iter().map(|b| b.block_kind)).collect()
    }

    #[test]
    fn a_full_reply_becomes_headings_lists_tables_and_pages() {
        let reply = r#"Here you go:
```json
{"title": "Report", "blocks": [
  {"type": "heading", "level": 1, "text": "Report"},
  {"type": "paragraph", "text": "Some **bold** text & more."},
  {"type": "list", "ordered": true, "items": ["one", {"text": "two", "items": ["two a"]}]},
  {"type": "page_break"},
  {"type": "table", "caption": "Figures", "header": ["Year", "Total"], "rows": [["2025", "10"], ["2026", 12]]},
  {"type": "quote", "text": "A quote"},
  {"type": "image", "description": "A bar chart"}
]}
```"#;
        let (title, blocks) = parse_reply(reply).expect("parses");
        assert_eq!(title, "Report");
        let doc = to_document(&title, &blocks, None);
        assert_eq!(doc.pages.len(), 2, "page_break starts a new page");
        let k = kinds(&doc);
        assert!(k.contains(&BlockType::Heading));
        assert!(k.contains(&BlockType::Table));
        assert!(k.iter().any(|b| matches!(b, BlockType::List)), "{k:?}");
        let text: String = doc.pages.iter().flat_map(|p| p.blocks.iter()).flat_map(|b| b.runs.iter()).map(|r| r.text.as_str()).collect();
        assert!(text.contains("Some bold text & more."), "{text}");
        assert!(text.contains("Image: A bar chart"));
        let bold = doc.pages[0].blocks.iter().flat_map(|b| b.runs.iter()).any(|r| r.text == "bold" && r.bold);
        assert!(bold, "**bold** became real bold");
    }

    #[test]
    fn a_document_round_trips_through_the_json_format() {
        let reply = r#"{"title":"R","blocks":[{"type":"heading","level":2,"text":"H"},{"type":"list","ordered":true,"items":["a",{"text":"b","items":["b1"]}]},{"type":"table","header":["x","y"],"rows":[["1","2"]]},{"type":"page_break"},{"type":"paragraph","text":"p"}]}"#;
        let (title, blocks) = parse_reply(reply).unwrap();
        let doc = to_document(&title, &blocks, None);
        let json = document_to_json(&doc);
        let s = json.to_string();
        assert!(s.contains(r#""type":"heading""#) && s.contains(r#""type":"table""#) && s.contains(r#""type":"page_break""#), "{s}");
        assert!(s.contains(r#""ordered":true"#) && s.contains("b1"), "{s}");
        let again = to_document("R", json["blocks"].as_array().unwrap(), None);
        assert_eq!(kinds(&again), kinds(&doc));
    }

    #[test]
    fn markdown_lists_inside_a_paragraph_become_real_lists() {
        let (_, blocks) = parse_reply(r#"{"blocks":[{"type":"paragraph","text":"New capabilities:\n- CAP_ONE Does one\n- CAP_TWO Does two"}]}"#).unwrap();
        let doc = to_document("T", &blocks, None);
        let k = kinds(&doc);
        assert_eq!(k.iter().filter(|b| **b == BlockType::List).count(), 2, "{k:?}");
        let (_, plain) = parse_reply(r#"{"blocks":[{"type":"paragraph","text":"Just a line\nand another - with a dash"}]}"#).unwrap();
        assert!(!kinds(&to_document("T", &plain, None)).contains(&BlockType::List));
    }

    #[test]
    fn a_cut_off_reply_keeps_its_complete_blocks() {
        let reply = r#"{"title":"T","blocks":[{"type":"paragraph","text":"first"},{"type":"paragraph","text":"sec"#;
        let (_, blocks) = parse_reply(reply).expect("repaired");
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn pages_form_and_no_json_are_handled() {
        let (_, blocks) = parse_reply(r#"{"pages":[{"blocks":[{"type":"paragraph","text":"a"}]},{"blocks":[{"type":"paragraph","text":"b"}]}]}"#).unwrap();
        assert_eq!(to_document("", &blocks, None).pages.len(), 2);
        assert!(parse_reply("# Just markdown\n\nNo JSON here.").is_none());
        let doc = markdown_fallback("# Just markdown\n\nNo JSON here.", "T");
        assert_eq!(kinds(&doc)[0], BlockType::Heading);
    }
}
