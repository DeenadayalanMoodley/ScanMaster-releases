//! Real port of `legacy/ScanMaster.Core/Ai/OcrProofreader.cs` - the AI step that
//! runs after OCR to fix recognition errors, optionally reflow into real
//! structured DOM blocks (headings/lists/tables/quotes), and generate
//! alt-text for a page's image. Was entirely missing from this port - a
//! real, user-confirmed gap ("the AI features is not in that dialog... it
//! is not a true reflection from the C# port"), not a deliberate cut.
//!
//! Three independent options, same shape as C#'s `ProofreadOptions`:
//! `fix_errors` (clean up OCR letter-swaps/joined-words/hyphenation),
//! `preserve_layout` (ask the AI to return structured JSON mapping onto
//! real DOM blocks instead of a flat corrected string), `describe_images`
//! (vision-model alt-text). Graceful degrade throughout, matching C#'s own
//! "the OCR pipeline must never throw because the AI step failed" framing:
//! any failure (AI disabled, no provider configured, a request erroring)
//! falls back to the original OCR text unchanged, never an `Err` the
//! caller has to handle specially.
//!
//! **Real, deliberate difference from C#, not hidden**: C#'s
//! `OcrPagePayload.EmbeddedImages` is a list (PDFs can have multiple
//! embedded images per page, extracted separately from the page render).
//! This Rust port's PDF-import pipeline (`pdf_render.rs`) only ever
//! produces ONE image per page - the whole page rasterized for OCR, no
//! separate embedded-image extraction exists. `describe_images` here
//! therefore always describes that one page image (matching C#'s own
//! fallback path when `EmbeddedImages` is empty: `PageImage` is used
//! instead), returning a single `Option<String>` rather than a list.

use scanmaster_core::dom::{Block, BlockType, Run};

use crate::ai_tasks::AiTask;
use crate::preferences_db::PreferencesDb;

#[derive(Clone, Copy, Default)]
pub(crate) struct ProofreadOptions<'a> {
    pub fix_errors: bool,
    pub preserve_layout: bool,
    pub describe_images: bool,
    pub language: &'a str,
}

pub(crate) struct ProofreadResult {
    pub text: String,
    pub image_alt: Option<String>,
    pub structured_blocks: Option<Vec<Block>>,
}

/// Direct port of `OcrProofreader.ProofreadAsync`. `page_text` is the raw
/// OCR output; `page_image` is the page's own rendered PNG (used for
/// `describe_images` - see this module's own doc comment for why that's a
/// single image here, not a list). Synchronous, like every other AI call
/// in this port (`ai_assistant.rs`'s `do_send`, `dictionary.rs`'s
/// `try_ai_thesaurus_fallback` already set this precedent) - already
/// called from a background thread by every real call site (PDF import's
/// OCR path already runs off the UI thread), so no new async plumbing is
/// needed just to keep this off it too.
pub(crate) fn proofread_page(
    db: &PreferencesDb,
    page_text: &str,
    page_image: &[u8],
    opt: &ProofreadOptions,
) -> ProofreadResult {
    let fallback = || ProofreadResult { text: page_text.to_string(), image_alt: None, structured_blocks: None };

    if !db.get_setting_bool("prefs.ai_enabled", false) {
        return fallback();
    }
    if !opt.fix_errors && !opt.preserve_layout && !opt.describe_images {
        return fallback();
    }

    let mut out_text = page_text.to_string();
    let mut structured_blocks = None;

    // ── Text proofread (and optional layout preservation) ──────────────
    // Each job uses its own provider and model (Tools > Preferences > AI
    // Tasks): Layout when the layout is rebuilt (that also fixes errors),
    // Proofreading otherwise.
    if (opt.fix_errors || opt.preserve_layout) && !page_text.trim().is_empty() {
        let task = if opt.preserve_layout { AiTask::Layout } else { AiTask::Proofread };
        match crate::ai_tasks::configured_in(db, task) {
            Err(e) => println!("[scanmaster-app] AI {}: {e}", task.label()),
            Ok(c) => match crate::ai_providers::get(&c.provider_key) {
                None => println!("[scanmaster-app] AI {}: provider '{}' not recognised", task.label(), c.provider_key),
                Some(provider) if opt.preserve_layout => match proofread_structured(db, page_text, opt, &*provider, &c.cfg) {
                    Ok(blocks) => structured_blocks = Some(blocks),
                    Err(e) => println!("[scanmaster-app] AI proofread (structured) failed: {e}"),
                },
                Some(provider) => match proofread_plain(db, page_text, opt, &*provider, &c.cfg) {
                    Ok(text) => out_text = text,
                    Err(e) => println!("[scanmaster-app] AI proofread failed: {e}"),
                },
            },
        }
    }

    // ── Image description ───────────────────────────────────────────────
    let mut image_alt = None;
    if opt.describe_images && !page_image.is_empty() {
        match crate::ai_tasks::configured_in(db, AiTask::Describe) {
            Err(e) => println!("[scanmaster-app] AI image description: {e}"),
            Ok(c) if !c.vision => println!("[scanmaster-app] AI image description: {} can't read images", c.provider_name),
            Ok(c) => {
                let custom_alt_prompt = db.get_setting("prefs.ai_image_alt_prompt").filter(|p| !p.trim().is_empty());
                let result = match custom_alt_prompt {
                    // The prompt for the picture's type (detected first) - see `ai_describe`.
                    None => crate::ai_describe::describe(&c, &crate::ai_describe::descriptions(), page_image, None, scanmaster_core::image_classes::Length::Short, "")
                        .map(|(_, alt)| alt),
                    Some(alt_prompt) => {
                        let req = scanmaster_core::ai::AiCompletionRequest {
                            system_prompt: alt_prompt,
                            user_prompt: "Describe this figure.".to_string(),
                            temperature: 0.2,
                            max_tokens: 256,
                        };
                        crate::ai_providers::get(&c.provider_key)
                            .ok_or_else(|| "provider not recognised".to_string())
                            .and_then(|p| p.complete_with_images(&req, &[page_image.to_vec()], &c.cfg).map_err(|e| e.to_string()))
                            .map(|alt| alt.trim().to_string())
                    }
                };
                match result {
                    Ok(alt) => image_alt = Some(alt),
                    Err(e) => println!("[scanmaster-app] AI vision call failed: {e}"),
                }
            }
        }
    }

    ProofreadResult { text: out_text, image_alt, structured_blocks }
}

fn proofread_plain(
    db: &PreferencesDb,
    input_text: &str,
    opt: &ProofreadOptions,
    provider: &dyn crate::ai_providers::AiProvider,
    cfg: &scanmaster_core::ai::AiProviderConfig,
) -> Result<String, String> {
    let system_prompt = db.get_setting("prefs.ai_proofread_prompt")
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_PROOFREAD_PROMPT.to_string());
    let max_tokens = (input_text.len() as i64 * 2).clamp(1024, 8192);
    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt,
        user_prompt: format!(
            "[OCR output — language: {}]\nCorrect any OCR errors and return the fixed text only.\n\n{}",
            opt.language, input_text
        ),
        temperature: 0.1,
        max_tokens,
    };
    let reply = provider.complete(&req, cfg)?;
    Ok(strip_code_fence_wrapper(&reply))
}

fn proofread_structured(
    db: &PreferencesDb,
    input_text: &str,
    opt: &ProofreadOptions,
    provider: &dyn crate::ai_providers::AiProvider,
    cfg: &scanmaster_core::ai::AiProviderConfig,
) -> Result<Vec<Block>, String> {
    let system_prompt = db.get_setting("prefs.ai_layout_prompt")
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_STRUCTURED_PROMPT.to_string());
    let max_tokens = (input_text.len() as i64 * 3).clamp(2048, 16384);
    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt,
        user_prompt: format!(
            "[OCR output — language: {}]\nFix OCR errors and return the structured JSON.\n\n{}",
            opt.language, input_text
        ),
        temperature: 0.1,
        max_tokens,
    };
    let reply = provider.complete(&req, cfg)?;
    let json = extract_json(&reply);
    parse_structured_blocks(&json).ok_or_else(|| "could not parse the AI's structured JSON reply".to_string())
}

// ── JSON parsing -> DOM blocks - direct port of OcrProofreader.cs's
// ParseStructuredBlocksFull/ParseBlock/ParseRuns/ParseTable/ExpandListItems ──

fn parse_structured_blocks(json: &str) -> Option<Vec<Block>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let blocks_arr = if value.is_array() {
        value.as_array()?.clone()
    } else {
        value.get("blocks")?.as_array()?.clone()
    };

    let mut result = Vec::with_capacity(blocks_arr.len());
    for el in &blocks_arr {
        let block_type = el.get("type").and_then(|t| t.as_str()).unwrap_or("paragraph").to_lowercase();
        if block_type == "list" && el.get("items").is_some() {
            result.extend(expand_list_items(el));
        } else {
            result.push(parse_block(el));
        }
    }
    Some(result)
}

fn parse_block(el: &serde_json::Value) -> Block {
    let block_type = el.get("type").and_then(|t| t.as_str()).unwrap_or("paragraph").to_lowercase();
    match block_type.as_str() {
        "heading" => parse_heading(el),
        "list" => parse_list(el),
        "table" => parse_table(el),
        "quote" | "blockquote" => Block { block_kind: BlockType::Quote, runs: parse_runs(el), ..Default::default() },
        "code" => {
            let text = el.get("text").and_then(|t| t.as_str())
                .or_else(|| el.get("content").and_then(|c| c.as_str()))
                .unwrap_or("").to_string();
            Block { block_kind: BlockType::Code, runs: vec![Run { text, ..Default::default() }], ..Default::default() }
        }
        _ => parse_paragraph(el),
    }
}

fn parse_heading(el: &serde_json::Value) -> Block {
    let level = el.get("level").and_then(|l| l.as_i64()).unwrap_or(1).clamp(1, 6) as i32;
    Block {
        block_kind: BlockType::Heading,
        style: format!("Heading {level}"),
        level,
        runs: parse_runs(el),
        ..Default::default()
    }
}

fn parse_paragraph(el: &serde_json::Value) -> Block {
    let alignment = el.get("alignment").and_then(|a| a.as_str()).unwrap_or("left").to_string();
    Block { block_kind: BlockType::Paragraph, alignment, runs: parse_runs(el), ..Default::default() }
}

fn parse_list(el: &serde_json::Value) -> Block {
    let ordered = el.get("ordered").and_then(|o| o.as_bool()).unwrap_or(false);
    let level = el.get("level").and_then(|l| l.as_i64()).unwrap_or(1) as i32;
    let list_style = if ordered { "arabic" } else { "bullet" }.to_string();

    if let Some(items) = el.get("items").and_then(|i| i.as_array()) {
        // Mirrors C#'s ParseList: with an "items" array, the FIRST item is
        // returned here (as a real list block); the rest are picked up by
        // expand_list_items, called separately by the caller - matching
        // C#'s own "we return the first item here; the caller collects the
        // rest" comment exactly.
        let runs = match items.first() {
            Some(v) if v.is_string() => vec![Run { text: v.as_str().unwrap_or("").to_string(), ..Default::default() }],
            Some(v) if v.is_object() => parse_runs(v),
            _ => Vec::new(),
        };
        return Block { block_kind: BlockType::List, is_ordered: ordered, list_style, level, runs, ..Default::default() };
    }

    Block { block_kind: BlockType::List, is_ordered: ordered, list_style, level, runs: parse_runs(el), ..Default::default() }
}

fn expand_list_items(el: &serde_json::Value) -> Vec<Block> {
    let ordered = el.get("ordered").and_then(|o| o.as_bool()).unwrap_or(false);
    let level = el.get("level").and_then(|l| l.as_i64()).unwrap_or(1) as i32;
    let list_style = if ordered { "arabic" } else { "bullet" }.to_string();
    let mut blocks = Vec::new();
    if let Some(items) = el.get("items").and_then(|i| i.as_array()) {
        for item in items {
            let runs = if let Some(s) = item.as_str() {
                vec![Run { text: s.to_string(), ..Default::default() }]
            } else if item.is_object() {
                parse_runs(item)
            } else {
                Vec::new()
            };
            blocks.push(Block { block_kind: BlockType::List, is_ordered: ordered, list_style: list_style.clone(), level, runs, ..Default::default() });
        }
    }
    blocks
}

fn parse_table(el: &serde_json::Value) -> Block {
    let mut table_rows: Vec<Vec<Vec<Block>>> = Vec::new();

    if let Some(headers) = el.get("headers").and_then(|h| h.as_array()) {
        let header_row: Vec<Vec<Block>> = headers.iter().map(|cell| {
            let text = cell.as_str().unwrap_or("").to_string();
            vec![Block { block_kind: BlockType::Paragraph, runs: vec![Run { text, bold: true, ..Default::default() }], ..Default::default() }]
        }).collect();
        if !header_row.is_empty() { table_rows.push(header_row); }
    }

    if let Some(rows) = el.get("rows").and_then(|r| r.as_array()) {
        for row in rows {
            let Some(cells) = row.as_array() else { continue };
            let dom_row: Vec<Vec<Block>> = cells.iter().map(|cell| {
                let text = cell.as_str().unwrap_or("").to_string();
                vec![Block { block_kind: BlockType::Paragraph, runs: vec![Run { text, ..Default::default() }], ..Default::default() }]
            }).collect();
            table_rows.push(dom_row);
        }
    }

    Block { block_kind: BlockType::Table, table_rows: Some(table_rows), ..Default::default() }
}

fn parse_runs(el: &serde_json::Value) -> Vec<Run> {
    if let Some(runs_arr) = el.get("runs").and_then(|r| r.as_array()) {
        let runs: Vec<Run> = runs_arr.iter().filter_map(|r| {
            let text = r.get("text").and_then(|t| t.as_str()).unwrap_or("");
            if text.is_empty() { return None; }
            Some(Run {
                text: text.to_string(),
                bold: r.get("bold").and_then(|b| b.as_bool()).unwrap_or(false),
                italic: r.get("italic").and_then(|b| b.as_bool()).unwrap_or(false),
                underline: r.get("underline").and_then(|b| b.as_bool()).unwrap_or(false),
                strikethrough: r.get("strikethrough").and_then(|b| b.as_bool()).unwrap_or(false),
                superscript: r.get("superscript").and_then(|b| b.as_bool()).unwrap_or(false),
                subscript: r.get("subscript").and_then(|b| b.as_bool()).unwrap_or(false),
                ..Default::default()
            })
        }).collect();
        if !runs.is_empty() { return runs; }
    }

    let text = el.get("text").and_then(|t| t.as_str())
        .or_else(|| el.get("content").and_then(|c| c.as_str()))
        .unwrap_or("").to_string();
    vec![Run { text, ..Default::default() }]
}

/// Direct port of `OcrProofreader.ExtractJson` - strips markdown code
/// fences and leading/trailing prose LLMs sometimes add despite the
/// system prompt telling them not to.
pub(crate) fn extract_json(reply: &str) -> String {
    let mut reply = reply.trim();
    if reply.starts_with("```") {
        if let Some(nl) = reply.find('\n') {
            reply = &reply[nl + 1..];
            reply = reply.strip_suffix("```").unwrap_or(reply).trim();
        }
    }
    let start = reply.find(['{', '[']);
    let end_brace = reply.rfind('}');
    let end_bracket = reply.rfind(']');
    let end = end_brace.into_iter().chain(end_bracket).max();
    match (start, end) {
        (Some(s), Some(e)) if e > s => reply[s..=e].to_string(),
        _ => reply.to_string(),
    }
}

fn strip_code_fence_wrapper(reply: &str) -> String {
    let reply = reply.trim();
    if !reply.starts_with("```") { return reply.to_string(); }
    let Some(nl) = reply.find('\n') else { return reply.to_string() };
    let inner = &reply[nl + 1..];
    inner.strip_suffix("```").unwrap_or(inner).trim_end().to_string()
}

pub(crate) const DEFAULT_PROOFREAD_PROMPT: &str =
    "You are an OCR error corrector. Your ONLY job is to fix scanning/OCR artefacts \
    in the text below. Fix: letter swaps (rn→m, l→1, O→0), joined or split words, \
    broken hyphenation across line breaks, stray punctuation from misrecognition, \
    and garbled characters.\n\n\
    CRITICAL RULES:\n\
    - Output ONLY the corrected text. Nothing else.\n\
    - Do NOT summarise, analyse, comment on, or describe the content.\n\
    - Do NOT add any preamble, headers, notes, or explanation.\n\
    - Do NOT paraphrase or rewrite — keep the author's exact wording.\n\
    - Do NOT translate or change the language.\n\
    - If the text looks correct, return it unchanged.\n\
    - Your response must contain ONLY the corrected version of the input text.";

pub(crate) const DEFAULT_STRUCTURED_PROMPT: &str =
    "You are an OCR error corrector that preserves document structure. \
    Fix OCR artefacts (letter swaps, joined/split words, broken hyphenation, \
    garbled characters) while preserving the document's exact layout and formatting.\n\n\
    Return a JSON object with a \"blocks\" array. Each block has a \"type\" and content.\n\n\
    Block types and their fields:\n\
    - {\"type\":\"heading\", \"level\":1-6, \"text\":\"...\"}\n\
    - {\"type\":\"paragraph\", \"text\":\"...\"}\n\
    \x20 Or with inline formatting: {\"type\":\"paragraph\", \"runs\":[{\"text\":\"normal \"}, \
    {\"text\":\"bold part\", \"bold\":true}, {\"text\":\" and \"},  {\"text\":\"italic\", \"italic\":true}]}\n\
    - {\"type\":\"list\", \"ordered\":false, \"items\":[\"item 1\", \"item 2\"]}\n\
    - {\"type\":\"table\", \"headers\":[\"Col A\",\"Col B\"], \"rows\":[[\"r1c1\",\"r1c2\"],[\"r2c1\",\"r2c2\"]]}\n\
    - {\"type\":\"quote\", \"text\":\"...\"}\n\
    - {\"type\":\"code\", \"text\":\"...\"}\n\n\
    Run formatting flags (all optional, default false): bold, italic, underline, strikethrough, \
    superscript, subscript.\n\n\
    CRITICAL RULES:\n\
    - Return ONLY valid JSON. No preamble, no explanation, no markdown fences.\n\
    - Fix OCR errors but do NOT rewrite, summarise, or rephrase the author's words.\n\
    - Reproduce the document's actual structure — do NOT invent headings, lists, or \
    formatting that aren't present in the original.\n\
    - Every piece of text from the input must appear in the output.\n\
    - Use \"runs\" with formatting flags only where the original text clearly has \
    bold, italic, or other emphasis. Plain text should use the simple \"text\" field.";

pub(crate) const DEFAULT_IMAGE_ALT_PROMPT: &str =
    "Write a concise, neutral alt-text description for this figure, suitable for a \
    blind screen-reader user. One or two sentences. No commentary, no preamble, \
    no 'image of' or 'this picture shows' — just the description.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences_db::PreferencesDb;

    #[test]
    fn proofread_page_falls_back_to_original_text_when_ai_is_not_configured() {
        // Real end-to-end call against a real (in-memory) PreferencesDb with
        // no AI provider/key ever set — the exact state a fresh install (or
        // this sandbox) is in. Confirms the whole "must never throw, never
        // block the OCR pipeline on missing AI config" contract without
        // needing a live network call.
        let db = PreferencesDb::open_in_memory().unwrap();
        let opt = ProofreadOptions { fix_errors: true, preserve_layout: true, describe_images: true, language: "eng" };
        let result = proofread_page(&db, "raw 0CR text w1th errors", &[], &opt);
        assert_eq!(result.text, "raw 0CR text w1th errors");
        assert!(result.image_alt.is_none());
        assert!(result.structured_blocks.is_none());
    }

    #[test]
    fn proofread_page_falls_back_when_ai_enabled_but_no_flags_requested() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.set_setting_bool("prefs.ai_enabled", true).unwrap();
        let opt = ProofreadOptions { fix_errors: false, preserve_layout: false, describe_images: false, language: "eng" };
        let result = proofread_page(&db, "unchanged", &[], &opt);
        assert_eq!(result.text, "unchanged");
    }

    #[test]
    fn extracts_clean_json_object() {
        let json = extract_json(r#"{"blocks":[{"type":"heading","level":1,"text":"Hi"}]}"#);
        assert_eq!(json, r#"{"blocks":[{"type":"heading","level":1,"text":"Hi"}]}"#);
    }

    #[test]
    fn strips_markdown_fence_and_prose_around_json() {
        let reply = "Sure, here you go:\n```json\n{\"blocks\":[]}\n```\nHope that helps!";
        assert_eq!(extract_json(reply), r#"{"blocks":[]}"#);
    }

    #[test]
    fn parses_heading_paragraph_and_list() {
        let json = r#"{"blocks":[
            {"type":"heading","level":2,"text":"Section"},
            {"type":"paragraph","text":"Body text."},
            {"type":"list","ordered":false,"items":["one","two","three"]}
        ]}"#;
        let blocks = parse_structured_blocks(json).unwrap();
        assert_eq!(blocks.len(), 5); // heading + paragraph + 3 expanded list items
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].level, 2);
        assert_eq!(blocks[0].runs[0].text, "Section");
        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[2].block_kind, BlockType::List);
        assert_eq!(blocks[2].runs[0].text, "one");
        assert_eq!(blocks[3].runs[0].text, "two");
        assert_eq!(blocks[4].runs[0].text, "three");
    }

    #[test]
    fn parses_runs_with_inline_formatting() {
        let json = r#"{"blocks":[{"type":"paragraph","runs":[
            {"text":"normal "},{"text":"bold","bold":true},{"text":" text"}
        ]}]}"#;
        let blocks = parse_structured_blocks(json).unwrap();
        let runs = &blocks[0].runs;
        assert_eq!(runs.len(), 3);
        assert!(!runs[0].bold);
        assert!(runs[1].bold);
        assert_eq!(runs[1].text, "bold");
    }

    #[test]
    fn parses_table_with_headers_and_rows() {
        let json = r#"{"blocks":[{"type":"table","headers":["A","B"],"rows":[["1","2"],["3","4"]]}]}"#;
        let blocks = parse_structured_blocks(json).unwrap();
        let rows = blocks[0].table_rows.as_ref().unwrap();
        assert_eq!(rows.len(), 3); // header + 2 data rows
        assert_eq!(rows[0][0][0].runs[0].text, "A");
        assert!(rows[0][0][0].runs[0].bold);
        assert_eq!(rows[1][1][0].runs[0].text, "2");
    }

    #[test]
    fn garbage_json_returns_none_not_a_panic() {
        assert!(parse_structured_blocks("not json at all").is_none());
        assert!(parse_structured_blocks("").is_none());
    }

    #[test]
    fn top_level_array_is_accepted_same_as_a_blocks_wrapper_object() {
        let json = r#"[{"type":"paragraph","text":"hi"}]"#;
        let blocks = parse_structured_blocks(json).unwrap();
        assert_eq!(blocks.len(), 1);
    }
}
