//! Shared AI helpers for describing graphics by type and cataloguing
//! documents, using the provider and model set in Preferences > AI and the
//! prompts in `image_descriptions.json` (see `scanmaster_core::image_classes`).
//! Used by Describe Image, PDF import, Upload to AI and Document Properties.
//! All calls block: run them off the UI thread.

use scanmaster_core::ai::{AiCompletionRequest, AiProviderConfig};
use scanmaster_core::image_classes::{ImageDescriptions, Length};

/// The types, prompts and cataloguing prompts: `image_descriptions.json` in
/// the data folder if there is one (so they can be edited), else built in.
pub(crate) fn descriptions() -> ImageDescriptions {
    let custom = crate::app_paths_for_dialogs().ok().map(|p| p.user_data_directory.join("image_descriptions.json"));
    if let Some(path) = custom.filter(|p| p.is_file()) {
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| ImageDescriptions::parse(&s)) {
            Ok(d) => return d,
            Err(e) => scanmaster_core::logging::log_warn("Describe", &format!("{}: {e}; using the built-in types", path.display())),
        }
    }
    ImageDescriptions::builtin()
}

/// The provider set in Preferences > AI, ready to call - or why it can't be.
pub(crate) struct Configured {
    pub provider_key: String,
    pub provider_name: String,
    pub cfg: AiProviderConfig,
    pub vision: bool,
}

impl Configured {
    /// A given provider and model (as chosen in Upload to AI), with the
    /// key and host from Preferences.
    pub(crate) fn for_provider(provider_key: &str, model: &str) -> Result<Self, String> {
        let db = crate::preferences_db_for_dialogs().ok_or("Preferences are not available.")?;
        let provider = crate::ai_providers::get(provider_key).ok_or("Unknown AI provider.")?;
        let api_key = db.get_setting(&format!("prefs.ai_api_key_{provider_key}")).map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        let base_url = (provider_key == scanmaster_core::ai::provider_keys::OLLAMA)
            .then(|| db.get_setting("prefs.ai_ollama_host").unwrap_or_else(|| "http://localhost:11434".to_string()));
        Ok(Configured {
            provider_name: provider.display_name().to_string(),
            vision: provider.supports_vision(),
            provider_key: provider_key.to_string(),
            cfg: AiProviderConfig { api_key, base_url, model: model.to_string() },
        })
    }
}

/// The provider and model set for image descriptions (Tools > Preferences >
/// AI Tasks), ready to call - or why it can't be.
pub(crate) fn configured() -> Result<Configured, String> {
    crate::ai_tasks::configured(crate::ai_tasks::AiTask::Describe)
}

const DESCRIBE_SYSTEM: &str = "You describe images in documents for blind and low-vision readers, accurately and without guessing beyond what is shown.";

fn ask_image(c: &Configured, system: &str, user: String, image: &[u8], max_tokens: i64) -> Result<String, String> {
    let p = crate::ai_providers::get(&c.provider_key).ok_or("Provider not recognised.")?;
    let req = AiCompletionRequest { system_prompt: system.to_string(), user_prompt: user, temperature: 0.2, max_tokens };
    p.complete_with_images(&req, &[image.to_vec()], &c.cfg).map(|r| r.trim().to_string()).map_err(|e| e.to_string())
}

const READ_SYSTEM: &str = "You are an OCR engine. You read the text in images exactly as it is written, without adding, correcting or commenting on anything.";

/// Has the model read the text of a page picture (AI vision OCR): the text in reading order, paragraphs
/// separated by a blank line, headings on their own lines, table rows one to a line. Empty when the
/// picture has no text.
pub(crate) fn read_text(c: &Configured, image: &[u8], language: &str) -> Result<String, String> {
    if !c.vision {
        return Err(format!("{} can't read images. Choose a vision-capable model for OCR in Tools > Preferences > AI Tasks.", c.provider_name));
    }
    let hint = if language.trim().is_empty() { String::new() } else { format!(" The text is probably in the language with code \"{}\".", language.trim()) };
    let prompt = format!(
        "Transcribe all the text in this picture of a page, in reading order. Separate paragraphs with a blank line, put each heading on its own line, and write a table with one row to a line and the cells separated by a tab. Do not describe the picture, add comments or use Markdown symbols.{hint} If there is no text at all, reply with exactly NO TEXT. Reply with the transcription only."
    );
    let reply = ask_image(c, READ_SYSTEM, prompt, image, 8192)?;
    Ok(if reply.trim().eq_ignore_ascii_case("NO TEXT") { String::new() } else { reply })
}

/// Asks which type an image is; the type's path ("Chart > Bar chart") or
/// None when the model can't place it.
pub(crate) fn classify(c: &Configured, d: &ImageDescriptions, image: &[u8]) -> Result<Option<String>, String> {
    let reply = ask_image(c, "You classify images for an accessibility tool.", d.classification_prompt(), image, 60)?;
    Ok(d.parse_classification(&reply).map(|e| e.path))
}

/// Describes an image with the prompt for its type: `type_path` if given,
/// else the type detected first. Returns (detected type, description).
pub(crate) fn describe(
    c: &Configured,
    d: &ImageDescriptions,
    image: &[u8],
    type_path: Option<&str>,
    length: Length,
    extra: &str,
) -> Result<(Option<String>, String), String> {
    if !c.vision {
        return Err(format!("{} can't read images. Choose a vision-capable provider in Tools > Preferences > AI.", c.provider_name));
    }
    let (detected, path) = match type_path.filter(|t| !t.trim().is_empty()) {
        Some(t) => (None, Some(t.to_string())),
        None => {
            let found = classify(c, d, image)?;
            (Some(found.clone().unwrap_or_else(|| "not recognised (general description)".to_string())), found)
        }
    };
    let entry = path.as_deref().and_then(|p| d.find(p));
    let prompt = d.description_prompt(entry.as_ref().map(|e| e.class), length, extra);
    let text = ask_image(c, DESCRIBE_SYSTEM, prompt, image, if length == Length::Long { 4096 } else { 600 })?;
    Ok((detected, text))
}

/// Describes every figure of `doc` that has its picture (e.g. the figures a
/// cloud OCR service cut out of the pages) with the short prompt for its
/// type, setting each one's alt text. `status(done, total)` reports progress.
/// Returns how many were described; stops at the first error after the
/// first figure only if nothing could be described.
pub(crate) fn describe_document_figures(c: &Configured, doc: &mut scanmaster_core::Document, status: &dyn Fn(usize, usize)) -> Result<usize, String> {
    use scanmaster_core::dom::BlockType;
    if !c.vision {
        return Err(format!("{} can't read images.", c.provider_name));
    }
    let d = descriptions();
    let targets: Vec<(usize, usize, String)> = doc
        .pages
        .iter()
        .enumerate()
        .flat_map(|(p, page)| page.blocks.iter().enumerate().map(move |(b, block)| (p, b, block)))
        .filter(|(_, _, b)| b.block_kind == BlockType::Image)
        .filter_map(|(p, b, block)| block.image_path.clone().filter(|k| doc.image_data.contains_key(k)).map(|k| (p, b, k)))
        .collect();
    let total = targets.len();
    let mut done = 0;
    for (i, (p, b, key)) in targets.into_iter().enumerate() {
        status(i, total);
        let bytes = doc.image_data[&key].clone();
        match describe(c, &d, &bytes, None, Length::Short, "") {
            Ok((_, alt)) => {
                doc.pages[p].blocks[b].image_alt = Some(alt);
                done += 1;
            }
            Err(e) if done == 0 && i == 0 => return Err(e),
            Err(e) => scanmaster_core::logging::log_warn("Describe", &format!("figure {}: {e}", i + 1)),
        }
    }
    status(total, total);
    Ok(done)
}

/// One cataloguing answer (`field` as in `ImageDescriptions::metadata_prompt`)
/// from the document's opening text; None when the model found nothing
/// ("No title found" and the like).
pub(crate) fn catalogue(c: &Configured, d: &ImageDescriptions, field: &str, document_text: &str) -> Result<Option<String>, String> {
    let Some(prompt) = d.metadata_prompt(field) else { return Ok(None) };
    let p = crate::ai_providers::get(&c.provider_key).ok_or("Provider not recognised.")?;
    let req = AiCompletionRequest {
        system_prompt: format!("{prompt}\nReply with the answer only, no explanation."),
        user_prompt: format!("The document:\n\n{document_text}"),
        temperature: 0.1,
        max_tokens: 300,
    };
    let reply = p.complete(&req, &c.cfg).map_err(|e| e.to_string())?;
    let value = clean_catalogue_reply(&reply);
    Ok(if field == "publication_date" { value.map(|v| unpadded_date(&v, document_text)) } else { value })
}

/// The date prompt asks for dd/mm/yyyy, so a book that only gives the year
/// comes back as "01/01/2019". Keep just the year unless the day really is
/// in the text.
pub(crate) fn unpadded_date(value: &str, document_text: &str) -> String {
    let parts: Vec<&str> = value.split(['/', '-', '.']).collect();
    if let [day, month, year] = parts[..] {
        let lower = document_text.to_ascii_lowercase();
        if day.trim_start_matches('0') == "1" && month.trim_start_matches('0') == "1" && year.len() == 4 && !lower.contains("january") && !lower.contains(&format!("01/01/{year}")) && !lower.contains(&format!("1/1/{year}")) {
            return year.to_string();
        }
    }
    value.to_string()
}

/// Strips quotes and labels from a cataloguing reply; None for "No ... found".
pub(crate) fn clean_catalogue_reply(reply: &str) -> Option<String> {
    let mut r = reply.trim().trim_matches(|c: char| c == '"' || c == '*' || c == '`').trim().to_string();
    // "Title: Foo" -> "Foo"
    if let Some((label, rest)) = r.split_once(':') {
        if ["title", "authors", "author", "publisher", "isbn", "language", "keywords", "subject", "summary", "publication date", "date"].contains(&label.trim().to_ascii_lowercase().as_str()) {
            r = rest.trim().to_string();
        }
    }
    let lower = r.to_ascii_lowercase();
    if r.is_empty() || lower.starts_with("no ") && (lower.contains("found") || lower.contains("determined")) {
        return None;
    }
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::{clean_catalogue_reply, unpadded_date};

    #[test]
    fn a_year_only_date_is_not_padded() {
        assert_eq!(unpadded_date("01/01/2019", "First published 2019."), "2019");
        assert_eq!(unpadded_date("01/01/2019", "Published 1 January 2019."), "01/01/2019");
        assert_eq!(unpadded_date("15/03/2021", "Published 15 March 2021."), "15/03/2021");
    }

    #[test]
    fn catalogue_replies_are_cleaned_and_not_found_is_none() {
        assert_eq!(clean_catalogue_reply("\"Advanced C\"").as_deref(), Some("Advanced C"));
        assert_eq!(clean_catalogue_reply("Title: Advanced C").as_deref(), Some("Advanced C"));
        assert_eq!(clean_catalogue_reply("ISBN: 0-672-30168-7").as_deref(), Some("0-672-30168-7"));
        assert_eq!(clean_catalogue_reply("No ISBN found"), None);
        assert_eq!(clean_catalogue_reply("No language determined"), None);
        assert_eq!(clean_catalogue_reply("Peter Hipson; Jane Doe").as_deref(), Some("Peter Hipson; Jane Doe"));
    }
}
