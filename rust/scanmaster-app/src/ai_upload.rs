//! File > Upload to AI: sends a file to an AI provider (or a document
//! service) and turns what comes back into a structured document - real
//! headings, lists, tables - in the structured JSON format of
//! `scanmaster_core::ai_structure`.
//!
//! How a file is sent depends on the file and the provider:
//! - PDF: as a document to providers that accept one (Claude, OpenAI,
//!   Gemini, OpenRouter), otherwise as page images; large PDFs go in parts.
//! - Pictures: as an image (vision).
//! - Anything ScanMaster can open (Word, EPUB, HTML, text...): its text, as
//!   Markdown so the existing structure is kept, in parts if it's long.
//! - Document services (Mistral OCR, Mathpix, Datalab, Docling) use their
//!   own conversion, as in PDF import.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use scanmaster_core::ai_structure;
use scanmaster_core::Document;

/// Where the file goes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    /// A chat model: provider key (`scanmaster_core::ai::provider_keys`) and model.
    Ai { provider: String, model: String },
    MistralOcr,
    Mathpix,
    Datalab,
    Docling,
}

/// The providers offered, in order: (label, target template, settings key).
pub(crate) fn targets() -> Vec<(String, Target)> {
    let mut out: Vec<(String, Target)> = crate::ai_providers::all()
        .into_iter()
        .map(|p| (p.display_name().to_string(), Target::Ai { provider: p.key().to_string(), model: String::new() }))
        .collect();
    out.push(("Mistral OCR (document service)".into(), Target::MistralOcr));
    out.push(("Mathpix (document service)".into(), Target::Mathpix));
    out.push(("Datalab (document service)".into(), Target::Datalab));
    out.push(("Docling (local, document service)".into(), Target::Docling));
    out
}

/// A stable name for a target, used to remember the choice.
pub(crate) fn target_key(target: &Target) -> String {
    match target {
        Target::Ai { provider, .. } => provider.clone(),
        Target::MistralOcr => "service:mistral_ocr".into(),
        Target::Mathpix => "service:mathpix".into(),
        Target::Datalab => "service:datalab".into(),
        Target::Docling => "service:docling".into(),
    }
}

/// What the dialog hands over. `text` is the file's content as Markdown for
/// formats that are neither PDF nor a picture (read on the UI thread, where
/// every importer can run).
pub(crate) struct UploadJob {
    pub path: PathBuf,
    pub target: Target,
    pub prompt: String,
    pub text: Option<String>,
    pub format: OutputFormat,
    /// After converting, describe every figure with the prompt for its type.
    pub describe_figures: bool,
}

/// What the model is asked to return (AI providers only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    /// The structured JSON format (`ai_structure`).
    Structured,
    /// Markdown, with each figure cut out of the page picture and kept
    /// (the conversion prompt that marks each figure's position).
    MarkdownWithFigures,
    /// Plain Markdown.
    Markdown,
}

pub(crate) const FORMATS: [(OutputFormat, &str); 3] = [
    (OutputFormat::Structured, "Structured document (JSON)"),
    (OutputFormat::MarkdownWithFigures, "Markdown, keeping figures (pages sent as pictures)"),
    (OutputFormat::Markdown, "Markdown (simple)"),
];

/// Page pictures for figure cutting are rendered at this resolution: small
/// enough that providers don't shrink them (Claude scales pictures over about
/// 1,568 pixels), so the positions the model reports match the picture.
const FIGURE_DPI: u32 = 120;

pub(crate) struct UploadResult {
    pub document: Document,
    /// The structured JSON representation of the result.
    pub json: String,
    /// Set when only part of a long file came back.
    pub warning: Option<String>,
}

/// Default instructions (the Prompt box; the JSON format itself is always
/// added as the system prompt).
pub(crate) const DEFAULT_PROMPT: &str = "Convert this file into the structured JSON document format. Keep all of its text, headings, lists and tables, and describe every image.";

/// Pages sent per request: a model can only write so much per reply.
const PDF_PAGES_PER_PART: u32 = 6;
const IMAGE_PAGES_PER_PART: u32 = 3;
const TEXT_CHARS_PER_PART: usize = 12_000;
/// Output limit per reply (fits Claude, GPT-4o, Gemini and most others).
const MAX_OUTPUT_TOKENS: i64 = 8192;

pub(crate) enum FileKind {
    Pdf,
    Image,
    Other,
}

pub(crate) fn file_kind(path: &Path) -> FileKind {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "pdf" => FileKind::Pdf,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "webp" => FileKind::Image,
        _ => FileKind::Other,
    }
}

fn title_of(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string()
}

/// Runs the upload. `progress(done, total)` counts parts; `status` describes
/// the current step. Returns early (with what's done so far) when `cancel`
/// is set between parts.
pub(crate) fn run(job: &UploadJob, progress: &dyn Fn(u32, u32), status: &dyn Fn(&str), cancel: &AtomicBool) -> Result<UploadResult, String> {
    match &job.target {
        Target::Ai { provider, model } => run_ai(job, provider, model, progress, status, cancel),
        service => {
            let mut result = run_service(job, service, progress, status, cancel)?;
            // Document services make no descriptions of their own: use the AI
            // set in Preferences > AI.
            if job.describe_figures && !result.document.image_data.is_empty() && !cancel.load(Ordering::Relaxed) {
                let report = |done: usize, total: usize| status(&format!("Describing figures ({done} of {total})"));
                match crate::ai_describe::configured().and_then(|c| crate::ai_describe::describe_document_figures(&c, &mut result.document, &report)) {
                    Ok(_) => result.json = serde_json::to_string_pretty(&ai_structure::document_to_json(&result.document)).unwrap_or_default(),
                    Err(e) => result.warning = Some(format!("The figures could not be described: {e}")),
                }
            }
            Ok(result)
        }
    }
}

pub(crate) fn ai_config(provider: &str, model: &str) -> scanmaster_core::ai::AiProviderConfig {
    let db = crate::preferences_db_for_dialogs();
    let setting = |k: &str| db.as_ref().and_then(|d| d.get_setting(k)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let base_url = if provider == scanmaster_core::ai::provider_keys::OLLAMA {
        setting("prefs.ai_ollama_host").or_else(|| Some("http://localhost:11434".to_string()))
    } else {
        None
    };
    scanmaster_core::ai::AiProviderConfig { api_key: setting(&format!("prefs.ai_api_key_{provider}")), base_url, model: model.to_string() }
}

/// The models a target offers for reading files, fetched from the provider.
/// Models that can't read a file (embeddings, speech, image generation,
/// moderation) are left out.
pub(crate) fn list_models(target: &Target) -> Result<Vec<String>, String> {
    let mut models = match target {
        Target::Ai { provider, .. } => {
            let p = crate::ai_providers::get(provider).ok_or("Unknown AI provider.")?;
            let cfg = ai_config(provider, "");
            if p.requires_api_key() && cfg.api_key.is_none() {
                return Err(format!("no {} API key yet; add it in Tools > Preferences > API Keys", p.display_name()));
            }
            p.list_models(&cfg)?
        }
        Target::MistralOcr => crate::ocr_cloud::list_mistral_ocr_models(&crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mistral_key"))?,
        _ => return Ok(Vec::new()),
    };
    models.retain(|m| is_file_model(m));
    models.dedup();
    Ok(models)
}

/// False for models that only embed, speak, transcribe, draw or moderate.
pub(crate) fn is_file_model(name: &str) -> bool {
    const SKIP: &[&str] = &["embed", "tts", "whisper", "transcribe", "dall-e", "gpt-image", "moderation", "realtime", "audio", "speech", "rerank", "imagen", "veo", "text-to-image"];
    let n = name.to_ascii_lowercase();
    !SKIP.iter().any(|s| n.contains(s))
}

/// The Mistral OCR model chosen in this dialog, else the Cloud OCR setting.
fn mistral_ocr_model() -> String {
    let chosen = crate::preferences_db_for_dialogs().and_then(|d| d.get_setting("prefs.ai_upload_model.service:mistral_ocr")).filter(|m| !m.trim().is_empty());
    crate::ocr_cloud::normalize_mistral_ocr_model(&chosen.unwrap_or_else(|| crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mistral_model")))
}

/// Checks the provider can be used, before anything is sent.
pub(crate) fn check_ready(target: &Target) -> Result<(), String> {
    match target {
        Target::Ai { provider, model } => {
            let p = crate::ai_providers::get(provider).ok_or("Unknown AI provider.")?;
            if model.trim().is_empty() {
                return Err("Choose or type a model (Refresh models lists the ones available).".into());
            }
            let cfg = ai_config(provider, model);
            if p.requires_api_key() && cfg.api_key.is_none() {
                return Err(format!("{} needs an API key: add it in Tools > Preferences > API Keys.", p.display_name()));
            }
            Ok(())
        }
        Target::MistralOcr if crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mistral_key").is_empty() => {
            Err("Mistral OCR needs an API key: add it in Tools > Preferences > API Keys.".into())
        }
        Target::Mathpix
            if crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mathpix_app_id").is_empty()
                || crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mathpix_app_key").is_empty() =>
        {
            Err("Mathpix needs an app ID and key: add them in Tools > Preferences > API Keys.".into())
        }
        Target::Datalab if crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_datalab_key").is_empty() => {
            Err("Datalab needs an API key: add it in Tools > Preferences > API Keys.".into())
        }
        Target::Docling if !crate::ocr_docling::is_available() => Err("Docling is not installed: add it from Tools > Plugin Manager.".into()),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// AI chat providers
// ---------------------------------------------------------------------------

/// One piece of the file to send.
enum Part {
    Document(Vec<u8>),
    Images(Vec<Vec<u8>>),
    Text(String),
}

fn run_ai(job: &UploadJob, provider_key: &str, model: &str, progress: &dyn Fn(u32, u32), status: &dyn Fn(&str), cancel: &AtomicBool) -> Result<UploadResult, String> {
    let provider = crate::ai_providers::get(provider_key).ok_or("Unknown AI provider.")?;
    let cfg = ai_config(provider_key, model);
    let title = title_of(&job.path);
    let filename = job.path.file_name().and_then(|n| n.to_str()).unwrap_or("document").to_string();
    let mut single_image: Option<Vec<u8>> = None;
    let descriptions = crate::ai_describe::descriptions();
    // Figures can only be cut out of page pictures (PDFs and pictures).
    let format = match (job.format, file_kind(&job.path)) {
        (OutputFormat::MarkdownWithFigures, FileKind::Other) => OutputFormat::Markdown,
        (f, _) => f,
    };
    // The page picture behind each part, for cutting figures out.
    let mut page_pictures: Vec<Option<Vec<u8>>> = Vec::new();

    status("Preparing the file");
    let (parts, paged) = match file_kind(&job.path) {
        FileKind::Pdf if format == OutputFormat::MarkdownWithFigures => {
            if !provider.supports_vision() {
                return Err(format!("{} can't read pictures; keeping figures needs a vision model.", provider.display_name()));
            }
            let bytes = std::fs::read(&job.path).map_err(|e| format!("Could not read the file: {e}"))?;
            let chunks = scanmaster_core::pdf::split_pdf_by_size(&bytes, 50 * 1024 * 1024, 1)?;
            let mut parts = Vec::new();
            for (i, chunk) in chunks.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled.".into());
                }
                status(&format!("Rendering page {} of {}", i + 1, chunks.len()));
                let page = crate::pdf_render::render_all_blocking(&chunk.bytes, FIGURE_DPI)?.into_iter().next().ok_or("A page could not be rendered.")?;
                page_pictures.push(Some(page.clone()));
                parts.push(Part::Images(vec![page]));
            }
            (parts, true)
        }
        FileKind::Pdf => {
            let bytes = std::fs::read(&job.path).map_err(|e| format!("Could not read the file: {e}"))?;
            if provider.supports_documents() {
                let chunks = scanmaster_core::pdf::split_pdf_by_size(&bytes, 25 * 1024 * 1024, PDF_PAGES_PER_PART)?;
                (chunks.into_iter().map(|c| Part::Document(c.bytes)).collect::<Vec<_>>(), true)
            } else {
                // No document input: send the pages as pictures, a few at a time.
                // Local models get one page at a time (a smaller context and
                // less memory on this machine).
                let local = provider_key == scanmaster_core::ai::provider_keys::OLLAMA || provider_key == scanmaster_core::ai::provider_keys::OLLAMA_CLOUD;
                let per_part = if local { 1 } else { IMAGE_PAGES_PER_PART };
                let chunks = scanmaster_core::pdf::split_pdf_by_size(&bytes, 50 * 1024 * 1024, per_part)?;
                let mut parts = Vec::new();
                for (i, chunk) in chunks.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Cancelled.".into());
                    }
                    status(&format!("Rendering pages (part {} of {})", i + 1, chunks.len()));
                    parts.push(Part::Images(crate::pdf_render::render_all_blocking(&chunk.bytes, 150)?));
                }
                (parts, true)
            }
        }
        FileKind::Image => {
            let bytes = std::fs::read(&job.path).map_err(|e| format!("Could not read the file: {e}"))?;
            let png_or_jpeg = image_for_upload(&bytes)?;
            single_image = Some(png_or_jpeg.clone());
            page_pictures.push(Some(png_or_jpeg.clone()));
            (vec![Part::Images(vec![png_or_jpeg])], false)
        }
        FileKind::Other => {
            let text = job.text.clone().ok_or("This kind of file can't be read. Open it in ScanMaster first to check it works.")?;
            (split_text(&text, TEXT_CHARS_PER_PART).into_iter().map(Part::Text).collect(), false)
        }
    };
    if parts.is_empty() {
        return Err("The file is empty.".into());
    }

    let total = parts.len() as u32;
    let mut documents: Vec<Document> = Vec::new();
    let mut all_blocks: Vec<serde_json::Value> = Vec::new();
    let mut doc_title = String::new();
    let mut warning = None;
    for (i, part) in parts.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        progress(i as u32, total);
        status(&if total > 1 { format!("Waiting for {} (part {} of {total})", provider.display_name(), i + 1) } else { format!("Waiting for {}", provider.display_name()) });
        let mut user_prompt = job.prompt.trim().to_string();
        if user_prompt.is_empty() || (format != OutputFormat::Structured && user_prompt == DEFAULT_PROMPT) {
            user_prompt = match format {
                OutputFormat::Structured => DEFAULT_PROMPT.to_string(),
                _ => "Convert this to Markdown, following the instructions.".to_string(),
            };
        }
        if paged && format == OutputFormat::Structured {
            user_prompt.push_str("\n\nPut a page_break block between the pages.");
        }
        if total > 1 {
            user_prompt.push_str(&format!("\n\nThis is part {} of {total} of the file; convert just this part.", i + 1));
        }
        if let Part::Text(text) = part {
            user_prompt.push_str("\n\nThe file (as Markdown):\n\n");
            user_prompt.push_str(text);
        }
        let system_prompt = match format {
            OutputFormat::Structured => ai_structure::SYSTEM_PROMPT.to_string(),
            OutputFormat::MarkdownWithFigures if !descriptions.pdf_claude_conversion_prompt.trim().is_empty() => descriptions.pdf_claude_conversion_prompt.clone(),
            _ => {
                let p = descriptions.pdf_gemini_conversion_prompt.trim();
                format!("{}\nReply with the Markdown only.", if p.is_empty() { "Convert this document to Markdown." } else { p })
            }
        };
        let req = scanmaster_core::ai::AiCompletionRequest {
            system_prompt,
            user_prompt,
            temperature: 0.1,
            max_tokens: MAX_OUTPUT_TOKENS,
        };
        let reply = match part {
            Part::Document(bytes) => provider.complete_with_document(&req, bytes, "application/pdf", &filename, &cfg),
            Part::Images(images) => provider.complete_with_images(&req, images, &cfg),
            Part::Text(_) => provider.complete(&req, &cfg),
        };
        let reply = match reply {
            Ok(r) => r,
            Err(e) if i > 0 => {
                // Keep the parts already converted (and paid for).
                warning = Some(format!("Only {i} of {total} parts were converted; part {} failed: {e}", i + 1));
                break;
            }
            Err(e) => return Err(e),
        };
        if i > 0 && paged {
            all_blocks.push(serde_json::json!({"type": "page_break"}));
        }
        if format != OutputFormat::Structured {
            let picture = page_pictures.get(i).cloned().flatten();
            let doc = match (format, picture) {
                (OutputFormat::MarkdownWithFigures, Some(page)) => figures_markdown_to_document(&reply, &page, &title, i),
                _ => ai_structure::markdown_fallback(&reply, &title),
            };
            if let Some(serde_json::Value::Array(b)) = ai_structure::document_to_json(&doc).get("blocks") {
                all_blocks.extend(b.iter().cloned());
            }
            documents.push(doc);
            continue;
        }
        match ai_structure::parse_reply(&reply) {
            Some((t, blocks)) => {
                if doc_title.is_empty() {
                    doc_title = t;
                }
                let image = if i == 0 { single_image.as_deref() } else { None };
                documents.push(ai_structure::to_document(&title, &blocks, image));
                all_blocks.extend(blocks);
            }
            None => {
                // No JSON: take the reply as Markdown rather than losing it.
                let doc = ai_structure::markdown_fallback(&reply, &title);
                if let Some(serde_json::Value::Array(b)) = ai_structure::document_to_json(&doc).get("blocks") {
                    all_blocks.extend(b.iter().cloned());
                }
                documents.push(doc);
            }
        }
    }
    progress(total, total);
    let title = if doc_title.trim().is_empty() { title } else { doc_title };
    let mut document = join_documents(documents, &title);
    if document.pages.iter().all(|p| p.blocks.is_empty()) {
        return Err(format!("{} returned nothing usable.", provider.display_name()));
    }
    document.metadata.title = title.clone();
    if job.describe_figures && !document.image_data.is_empty() && !cancel.load(Ordering::Relaxed) {
        let c = crate::ai_describe::Configured::for_provider(provider_key, model)?;
        let report = |done: usize, total: usize| status(&format!("Describing figures ({done} of {total})"));
        match crate::ai_describe::describe_document_figures(&c, &mut document, &report) {
            Ok(_) => {}
            Err(e) => warning = Some(format!("The figures could not be described: {e}")),
        }
    }
    let json = if job.describe_figures || format != OutputFormat::Structured {
        // Built from the finished document so it includes the descriptions.
        serde_json::to_string_pretty(&ai_structure::document_to_json(&document)).unwrap_or_default()
    } else {
        serde_json::to_string_pretty(&serde_json::json!({"title": title, "blocks": all_blocks})).unwrap_or_default()
    };
    Ok(UploadResult { document, json, warning })
}

/// A page converted with the figure-marking prompt: each
/// `<!-- image: id=..., description=..., bbox_px: x=, y=, w=, h= -->` note
/// is used to cut the figure out of `page_png`, and the `![...](images/....jpg)`
/// that follows becomes that picture, with the description as its alt text.
/// Figures without a usable position become an "Image: description" line.
pub(crate) fn figures_markdown_to_document(reply: &str, page_png: &[u8], title: &str, page_index: usize) -> Document {
    static NOTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?s)<!--\s*image:\s*id=([^,\n]+?),\s*description=(.*?)\s*bbox_px:\s*x=(\d+),\s*y=(\d+),\s*w=(\d+),\s*h=(\d+).*?-->").expect("valid")
    });
    static ANY_NOTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?s)<!--.*?-->").expect("valid"));
    static IMAGE_REF: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[([^\]]*)\]\(([^)\s]*)\)").expect("valid"));
    let markdown = reply.trim().trim_start_matches("```markdown").trim_start_matches("```").trim_end_matches("```");
    let page = image::load_from_memory(page_png).ok();
    // id -> (description, cropped picture)
    let mut figures: std::collections::HashMap<String, (String, Option<Vec<u8>>)> = std::collections::HashMap::new();
    for caps in NOTE.captures_iter(markdown) {
        let id = caps[1].trim().to_string();
        let description = caps[2].trim().trim_end_matches(',').trim().to_string();
        let num = |i: usize| caps[i].parse::<u32>().unwrap_or(0);
        let crop = page.as_ref().and_then(|img| {
            let (pw, ph) = (img.width(), img.height());
            let (x, y) = (num(3).min(pw.saturating_sub(1)), num(4).min(ph.saturating_sub(1)));
            let (w, h) = (num(5).min(pw - x), num(6).min(ph - y));
            if w < 8 || h < 8 {
                return None;
            }
            let mut out = std::io::Cursor::new(Vec::new());
            img.crop_imm(x, y, w, h).write_to(&mut out, image::ImageFormat::Png).ok()?;
            Some(out.into_inner())
        });
        figures.insert(id, (description, crop));
    }
    let without_notes = ANY_NOTE.replace_all(markdown, "");
    let mut pictures: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
    let with_images = IMAGE_REF.replace_all(&without_notes, |caps: &regex::Captures| {
        let alt = caps[1].trim();
        let src = &caps[2];
        let id = src.rsplit('/').next().unwrap_or(src).trim_end_matches(".jpg").trim_end_matches(".png").trim_end_matches(".jpeg");
        match figures.get(id) {
            Some((description, Some(bytes))) => {
                let key = format!("images/upload_p{:04}_{id}.png", page_index + 1);
                pictures.insert(key.clone(), bytes.clone());
                let alt = if description.is_empty() { alt } else { description.as_str() };
                format!("![{}]({key})", alt.replace(['[', ']'], ""))
            }
            Some((description, None)) if !description.is_empty() => format!("*Image: {description}*"),
            _ if !alt.is_empty() => format!("*Image: {alt}*"),
            _ => String::new(),
        }
    });
    let mut doc = scanmaster_core::markdown::import_markdown(&with_images, title);
    scanmaster_core::html::resolve_html_images(&mut doc, &|src| pictures.get(src).cloned());
    doc
}

/// Pictures go as PNG or JPEG (the formats every provider takes).
fn image_for_upload(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let is_png = bytes.starts_with(b"\x89PNG");
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8]);
    if is_png || is_jpeg {
        return Ok(bytes.to_vec());
    }
    let img = image::load_from_memory(bytes).map_err(|e| format!("The picture could not be read: {e}"))?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| format!("The picture could not be converted: {e}"))?;
    Ok(out.into_inner())
}

/// Splits text into parts of about `max` characters at paragraph breaks.
fn split_text(text: &str, max: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for para in text.split("\n\n") {
        if !current.is_empty() && current.len() + para.len() + 2 > max {
            parts.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(para);
        // A single paragraph longer than a part is cut at a line break or space.
        while current.len() > max * 2 {
            let cut = current[..max].rfind(['\n', ' ']).filter(|&c| c > max / 2).unwrap_or_else(|| {
                let mut c = max;
                while !current.is_char_boundary(c) {
                    c -= 1;
                }
                c
            });
            parts.push(current[..cut].to_string());
            current = current[cut..].trim_start().to_string();
        }
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

/// One document from several parts' documents: pages in order, renumbered.
fn join_documents(documents: Vec<Document>, title: &str) -> Document {
    let mut out = Document::default();
    out.metadata.title = title.to_string();
    for doc in documents {
        out.image_data.extend(doc.image_data);
        for mut page in doc.pages {
            page.number = out.pages.len() as i32 + 1;
            out.pages.push(page);
        }
    }
    if out.pages.is_empty() {
        out.pages.push(scanmaster_core::dom::Page { number: 1, ..Default::default() });
    }
    out
}

// ---------------------------------------------------------------------------
// Document services
// ---------------------------------------------------------------------------

fn run_service(job: &UploadJob, target: &Target, progress: &dyn Fn(u32, u32), status: &dyn Fn(&str), cancel: &AtomicBool) -> Result<UploadResult, String> {
    use crate::dialogs::pdf_import::{build_document_from_markdown_pages, cloud_ocr_setting, promote_visual_headings};
    let title = title_of(&job.path);
    let bytes = std::fs::read(&job.path).map_err(|e| format!("Could not read the file: {e}"))?;
    status("Sending the file");
    let document = match file_kind(&job.path) {
        FileKind::Pdf => {
            let call = match target {
                Target::MistralOcr => crate::ocr_cloud::CloudDocumentCall::Mistral { api_key: cloud_ocr_setting("prefs.ocr_mistral_key"), model: mistral_ocr_model() },
                Target::Mathpix => crate::ocr_cloud::CloudDocumentCall::Mathpix {
                    app_id: cloud_ocr_setting("prefs.ocr_mathpix_app_id"),
                    app_key: cloud_ocr_setting("prefs.ocr_mathpix_app_key"),
                },
                Target::Datalab => crate::ocr_cloud::CloudDocumentCall::Datalab { api_key: cloud_ocr_setting("prefs.ocr_datalab_key") },
                Target::Docling => crate::ocr_cloud::CloudDocumentCall::Docling {
                    lang: crate::preferences_db_for_dialogs().and_then(|d| d.get_setting("prefs.ocr_lang")).unwrap_or_else(|| "eng".into()),
                    title: title.clone(),
                    cancel: None,
                },
                Target::Ai { .. } => unreachable!(),
            };
            let (result, warning) = call.run(&bytes, progress)?;
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled.".into());
            }
            let doc = match result {
                crate::ocr_cloud::CloudDocumentResult::Markdown(pages) => build_document_from_markdown_pages(pages, &title),
                crate::ocr_cloud::CloudDocumentResult::Structured(doc) => doc,
                crate::ocr_cloud::CloudDocumentResult::Pages(texts) => {
                    let docs = texts.iter().map(|t| scanmaster_core::text::import_text(t, &title)).collect();
                    join_documents(docs, &title)
                }
                crate::ocr_cloud::CloudDocumentResult::Docx(docx) => {
                    let mut doc = scanmaster_core::docx::read_docx(&docx, &title).map_err(|e| format!("The returned Word document could not be read: {e}"))?;
                    promote_visual_headings(&mut doc);
                    doc
                }
            };
            return finish_service(doc, warning, &title);
        }
        FileKind::Image => {
            let image = image_for_upload(&bytes)?;
            let text = match target {
                Target::MistralOcr => crate::ocr_cloud::mistral_ocr(&image, &cloud_ocr_setting("prefs.ocr_mistral_key"), &mistral_ocr_model())?.text,
                Target::Mathpix => crate::ocr_cloud::mathpix_ocr(&image, &cloud_ocr_setting("prefs.ocr_mathpix_app_id"), &cloud_ocr_setting("prefs.ocr_mathpix_app_key"))?.text,
                Target::Datalab => crate::ocr_cloud::datalab_ocr(&image, &cloud_ocr_setting("prefs.ocr_datalab_key"))?.text,
                _ => return Err("Docling reads PDF, PowerPoint and Excel files; for a picture choose an AI provider or another service.".into()),
            };
            // These services return Markdown.
            scanmaster_core::markdown::import_markdown(&text, &title)
        }
        FileKind::Other => {
            let ext = job.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if *target == Target::Docling && crate::ocr_docling::OFFICE_EXTENSIONS.contains(&ext.as_str()) {
                crate::ocr_docling::convert_office_file(&job.path, &title)?
            } else {
                return Err("Document services read PDFs and pictures (Docling also PowerPoint and Excel). For other files choose an AI provider.".into());
            }
        }
    };
    finish_service(document, None, &title)
}

fn finish_service(mut document: Document, warning: Option<String>, title: &str) -> Result<UploadResult, String> {
    if document.metadata.title.trim().is_empty() {
        document.metadata.title = title.to_string();
    }
    let json = serde_json::to_string_pretty(&ai_structure::document_to_json(&document)).unwrap_or_default();
    Ok(UploadResult { document, json, warning })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_split_at_paragraphs_and_nothing_is_lost() {
        let text = (0..200).map(|i| format!("Paragraph {i} with some words in it.")).collect::<Vec<_>>().join("\n\n");
        let parts = split_text(&text, 1000);
        assert!(parts.len() > 5);
        assert!(parts.iter().all(|p| p.len() <= 1100), "{:?}", parts.iter().map(String::len).collect::<Vec<_>>());
        assert_eq!(parts.join("\n\n"), text);
        let huge = "word ".repeat(10_000);
        let parts = split_text(&huge, 1000);
        assert!(parts.iter().all(|p| p.len() <= 2000));
        assert_eq!(parts.join(" ").split_whitespace().count(), 10_000);
    }

    #[test]
    fn models_that_cannot_read_files_are_left_out() {
        for keep in ["gpt-4o", "claude-sonnet-4-5", "gemini-2.5-pro", "llava:13b", "mistral-ocr-latest", "pixtral-large-latest"] {
            assert!(is_file_model(keep), "{keep}");
        }
        for skip in ["text-embedding-3-large", "tts-1", "whisper-1", "dall-e-3", "gpt-image-1", "omni-moderation-latest", "gpt-4o-realtime-preview", "nomic-embed-text"] {
            assert!(!is_file_model(skip), "{skip}");
        }
    }

    #[test]
    fn figures_are_cut_out_of_the_page_and_described() {
        // A 200x100 page with a 40x30 red block at (50, 20).
        let mut img = image::RgbImage::from_pixel(200, 100, image::Rgb([255, 255, 255]));
        for x in 50..90 {
            for y in 20..50 {
                img.put_pixel(x, y, image::Rgb([255, 0, 0]));
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let reply = "# Results\n\nSome text.\n\n<!-- image: id=fig_1, description=A red square marking the result\n     bbox_px: x=50, y=20, w=40, h=30\n     note: coordinates are pixels from top-left of the source page image -->\n![A red square](images/fig_1.jpg)\n\n*Figure 1: the result*\n\n![Lost](images/missing.jpg)";
        let doc = figures_markdown_to_document(reply, &png.into_inner(), "T", 0);
        let blocks: Vec<_> = doc.pages.iter().flat_map(|p| p.blocks.iter()).collect();
        let image = blocks.iter().find(|b| b.block_kind == scanmaster_core::dom::BlockType::Image).expect("an image block");
        assert_eq!(image.image_alt.as_deref(), Some("A red square marking the result"));
        let bytes = &doc.image_data[image.image_path.as_ref().unwrap()];
        let cropped = image::load_from_memory(bytes).unwrap();
        assert_eq!((cropped.width(), cropped.height()), (40, 30));
        let text: String = blocks.iter().flat_map(|b| b.runs.iter()).map(|r| r.text.as_str()).collect();
        assert!(text.contains("Image: Lost") && !text.contains("bbox"), "{text}");
        assert_eq!(blocks[0].block_kind, scanmaster_core::dom::BlockType::Heading);
    }

    #[test]
    fn every_ai_provider_and_service_is_offered_once() {
        let t = targets();
        assert_eq!(t.len(), 12);
        let keys: std::collections::HashSet<String> = t.iter().map(|(_, t)| target_key(t)).collect();
        assert_eq!(keys.len(), 12);
    }
}
