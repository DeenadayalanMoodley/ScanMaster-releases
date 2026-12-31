//! Pure request-body construction and response parsing for the AI provider
//! integrations - direct port of the JSON-shape logic in
//! `legacy/ScanMaster.Core/Ai/*.cs` (`AiTypes.cs`, and the body/response-shape
//! halves of `OpenAiCompatibleProvider.cs`/`AnthropicProvider.cs`/
//! `GeminiProvider.cs`/`OllamaProvider.cs`/`OllamaCloudProvider.cs`/
//! `HuggingFaceProvider.cs`). Pure `serde_json` construction/parsing, no
//! HTTP - the actual `ureq` dispatch and the `AiProvider` trait
//! implementations live in `scanmaster-app::ai_providers`, matching this
//! session's established core/app split (pure algorithm vs. real network
//! I/O).

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use serde_json::{Value, json};

#[derive(Debug, Clone, Default)]
pub struct AiProviderConfig {
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub model: String,
}

#[derive(Debug, Clone)]
pub struct AiCompletionRequest {
    pub system_prompt: String,
    pub user_prompt: String,
    pub temperature: f64,
    pub max_tokens: i64,
}

impl Default for AiCompletionRequest {
    fn default() -> Self {
        Self { system_prompt: String::new(), user_prompt: String::new(), temperature: 0.1, max_tokens: 4096 }
    }
}

pub mod provider_keys {
    pub const OPENAI: &str = "openai";
    pub const ANTHROPIC: &str = "anthropic";
    pub const GEMINI: &str = "gemini";
    pub const MISTRAL: &str = "mistral";
    pub const OPENROUTER: &str = "openrouter";
    pub const OLLAMA: &str = "ollama";
    pub const OLLAMA_CLOUD: &str = "ollama_cloud";
    pub const HUGGINGFACE: &str = "huggingface";

    pub const ALL: &[&str] = &[OPENAI, ANTHROPIC, GEMINI, MISTRAL, OPENROUTER, OLLAMA, OLLAMA_CLOUD, HUGGINGFACE];
}

/// Sniffs JPEG vs PNG by magic bytes, defaulting to JPEG - direct port of
/// every provider's own private `Sniff` helper (identical in each).
pub fn sniff_image_mime(img: &[u8]) -> &'static str {
    if img.len() >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF {
        return "image/jpeg";
    }
    if img.len() >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47 {
        return "image/png";
    }
    "image/jpeg"
}

fn truncate_snippet(body: &str, max: usize) -> String {
    if body.len() <= max { body.to_string() } else { format!("{}…", &body[..max]) }
}

// ---------------------------------------------------------------------
// OpenAI-compatible wire format (OpenAI, Mistral, OpenRouter, HuggingFace)
// ---------------------------------------------------------------------

pub fn build_openai_chat_body(req: &AiCompletionRequest, model: &str, images: Option<&[Vec<u8>]>) -> String {
    let messages = match images {
        None => json!([
            { "role": "system", "content": req.system_prompt },
            { "role": "user", "content": req.user_prompt },
        ]),
        Some(imgs) => {
            let mut content = vec![json!({ "type": "text", "text": req.user_prompt })];
            for img in imgs {
                let b64 = base64_encode_std(img);
                let mime = sniff_image_mime(img);
                content.push(json!({ "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{b64}") } }));
            }
            json!([
                { "role": "system", "content": req.system_prompt },
                { "role": "user", "content": content },
            ])
        }
    };
    json!({ "model": model, "messages": messages, "temperature": req.temperature, "max_tokens": req.max_tokens }).to_string()
}

/// Rewrites an OpenAI-style chat body for OpenAI's own API: the output limit
/// as `max_completion_tokens` (OpenAI refuses `max_tokens` for its newer
/// models: "'max_tokens' is not supported with this model. Use
/// 'max_completion_tokens'") when `completion_tokens`, and, with
/// `drop_temperature`, no
/// `temperature` (its reasoning models accept only the default).
pub fn adapt_openai_body(body: &str, completion_tokens: bool, drop_temperature: bool) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(body) else { return body.to_string() };
    if let Some(obj) = v.as_object_mut() {
        if completion_tokens {
            if let Some(limit) = obj.remove("max_tokens") {
                obj.insert("max_completion_tokens".to_string(), limit);
            }
        }
        if drop_temperature {
            obj.remove("temperature");
        }
    }
    v.to_string()
}

/// What an OpenAI-compatible error says to change, if it's one of the two
/// fixable refusals: (use `max_completion_tokens`, leave out `temperature`).
pub fn openai_body_fix(error_body: &str) -> (bool, bool) {
    let lower = error_body.to_lowercase();
    let tokens = lower.contains("max_completion_tokens");
    let temperature = lower.contains("temperature") && (lower.contains("unsupported") || lower.contains("not support") || lower.contains("only the default"));
    (tokens, temperature)
}

/// Whether an error says the request must also set `top_p` to 1 (Mistral:
/// "top_p must be 1 when using greedy sampling", which a `temperature` of 0 is).
pub fn needs_top_p_one(error_body: &str) -> bool {
    let lower = error_body.to_lowercase();
    lower.contains("top_p") && lower.contains("must be 1")
}

/// The body with `top_p` set to 1, which is the default everywhere else.
pub fn with_top_p_one(body: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(body) else { return body.to_string() };
    if let Some(obj) = v.as_object_mut() {
        obj.insert("top_p".to_string(), json!(1));
    }
    v.to_string()
}

/// Direct port of `OpenAiCompatibleProvider.PostChatAsync`'s defensive
/// parse - falls back through `choices[0].message.content`,
/// `choices[0].text`, then an Anthropic-shape `content[]` array (some
/// OpenRouter routes proxy Anthropic models under an OpenAI-looking
/// envelope), before giving up with a real, diagnosable error.
pub fn parse_openai_chat_response(body: &str, display_name: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("{display_name} returned unparseable JSON: {e}"))?;

    if let Some(choices) = root.get("choices").and_then(|v| v.as_array()) {
        if let Some(choice) = choices.first() {
            if let Some(s) = choice.pointer("/message/content").and_then(|v| v.as_str()) {
                if !s.is_empty() {
                    return Ok(s.to_string());
                }
            }
            // Mistral's reasoning models answer with a list of parts: a "thinking" part, then the "text".
            if let Some(parts) = choice.pointer("/message/content").and_then(|v| v.as_array()) {
                let text: String = parts
                    .iter()
                    .filter(|p| p.get("type").and_then(|t| t.as_str()).is_none_or(|t| t == "text"))
                    .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                    .collect();
                if !text.is_empty() {
                    return Ok(text);
                }
            }
            if let Some(s) = choice.get("text").and_then(|v| v.as_str()) {
                if !s.is_empty() {
                    return Ok(s.to_string());
                }
            }
        }
    }
    if let Some(content_arr) = root.get("content").and_then(|v| v.as_array()) {
        for part in content_arr {
            if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                return Ok(t.to_string());
            }
        }
    }
    Err(format!("{display_name} returned an unrecognised response shape: {}", truncate_snippet(body, 900)))
}

pub fn parse_openai_models_response(body: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let mut list: Vec<String> = root.get("data").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|item| item.get("id").and_then(|v| v.as_str())).filter(|s| !s.trim().is_empty()).map(str::to_string).collect();
    list.sort();
    list.dedup();
    list
}

// ---------------------------------------------------------------------
// Anthropic
// ---------------------------------------------------------------------

pub fn build_anthropic_text_body(req: &AiCompletionRequest, model: &str) -> String {
    json!({ "model": model, "max_tokens": req.max_tokens, "temperature": req.temperature, "system": req.system_prompt, "messages": [{ "role": "user", "content": req.user_prompt }] }).to_string()
}

pub fn build_anthropic_vision_body(req: &AiCompletionRequest, images: &[Vec<u8>], model: &str) -> String {
    let mut content: Vec<Value> = images.iter().map(|img| json!({ "type": "image", "source": { "type": "base64", "media_type": sniff_image_mime(img), "data": base64_encode_std(img) } })).collect();
    content.push(json!({ "type": "text", "text": req.user_prompt }));
    json!({ "model": model, "max_tokens": req.max_tokens, "temperature": req.temperature, "system": req.system_prompt, "messages": [{ "role": "user", "content": content }] }).to_string()
}

pub fn parse_anthropic_response(body: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("Anthropic returned unparseable JSON: {e}"))?;
    let mut out = String::new();
    if let Some(content) = root.get("content").and_then(|v| v.as_array()) {
        for block in content {
            if block.get("type").and_then(|v| v.as_str()) == Some("text") {
                if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                    out.push_str(t);
                }
            }
        }
    }
    Ok(out)
}

pub fn parse_anthropic_models_response(body: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let mut list: Vec<String> = root.get("data").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|item| item.get("id").and_then(|v| v.as_str())).filter(|s| !s.trim().is_empty()).map(str::to_string).collect();
    list.sort();
    list.dedup();
    list.reverse(); // OrderByDescending in the C# original
    list
}

// ---------------------------------------------------------------------
// Google Gemini
// ---------------------------------------------------------------------

pub fn build_gemini_body(req: &AiCompletionRequest, images: Option<&[Vec<u8>]>) -> String {
    let mut parts = vec![json!({ "text": req.user_prompt })];
    if let Some(imgs) = images {
        for img in imgs {
            parts.push(json!({ "inlineData": { "mimeType": sniff_image_mime(img), "data": base64_encode_std(img) } }));
        }
    }
    json!({
        "contents": [{ "role": "user", "parts": parts }],
        "systemInstruction": { "parts": [{ "text": req.system_prompt }] },
        "generationConfig": { "temperature": req.temperature, "maxOutputTokens": req.max_tokens },
    })
    .to_string()
}

pub fn parse_gemini_response(body: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("Gemini returned unparseable JSON: {e}"))?;
    let mut out = String::new();
    if let Some(cands) = root.get("candidates").and_then(|v| v.as_array()) {
        for cand in cands {
            if let Some(parts) = cand.pointer("/content/parts").and_then(|v| v.as_array()) {
                for part in parts {
                    if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
                        out.push_str(t);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Direct port of `GeminiProvider.ListModelsAsync`'s filtering: strips the
/// `"models/"` prefix and keeps only models advertising `generateContent`
/// support.
pub fn parse_gemini_models_response(body: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let mut list = Vec::new();
    if let Some(models) = root.get("models").and_then(|v| v.as_array()) {
        for item in models {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else { continue };
            let short = name.rsplit('/').next().unwrap_or(name);
            if let Some(methods) = item.get("supportedGenerationMethods").and_then(|v| v.as_array()) {
                if !methods.iter().any(|m| m.as_str() == Some("generateContent")) {
                    continue;
                }
            }
            if !short.trim().is_empty() {
                list.push(short.to_string());
            }
        }
    }
    list.sort();
    list.dedup();
    list
}

// ---------------------------------------------------------------------
// Ollama / Ollama Cloud (identical wire shape, different base URL + auth)
// ---------------------------------------------------------------------

pub fn build_ollama_chat_body(req: &AiCompletionRequest, model: &str, images: Option<&[Vec<u8>]>) -> String {
    let images_field: Value = match images {
        None => Value::Null,
        Some(imgs) => Value::Array(imgs.iter().map(|b| Value::String(base64_encode_std(b))).collect()),
    };
    let user_msg = json!({ "role": "user", "content": req.user_prompt, "images": images_field });
    json!({
        "model": model,
        "stream": false,
        // A model that thinks first (qwen3, deepseek-r1...) would spend the whole reply on its thinking and return
        // nothing (seen live: minutes of waiting, then an empty answer); every task here wants the answer itself.
        "think": false,
        "messages": [{ "role": "system", "content": req.system_prompt }, user_msg],
        "options": { "temperature": req.temperature, "num_predict": req.max_tokens, "num_ctx": ollama_context_size(req, images.map_or(0, <[Vec<u8>]>::len)) },
    })
    .to_string()
}

/// The context window to ask Ollama for. Its default (4,096 tokens) is too
/// small for a page image plus instructions plus the reply - seen live:
/// "request (8415 tokens) exceeds the available context size (4096
/// tokens)" for two page images - so it's sized to the request: about 3
/// characters per token of text, about 4,000 tokens per page image, plus
/// the reply, rounded up to a multiple of 2,048.
pub fn ollama_context_size(req: &AiCompletionRequest, images: usize) -> i64 {
    let text_tokens = ((req.system_prompt.len() + req.user_prompt.len()) / 3) as i64;
    let needed = text_tokens + images as i64 * 4000 + req.max_tokens.max(512) + 512;
    let rounded = (needed + 2047) / 2048 * 2048;
    rounded.clamp(4096, 131_072)
}

/// Direct port of `OllamaProvider.PostChatAsync` (native shape only).
pub fn parse_ollama_response(body: &str) -> String {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return String::new() };
    root.pointer("/message/content").and_then(|v| v.as_str()).unwrap_or("").to_string()
}

/// Direct port of `OllamaCloudProvider.PostChatAsync`'s defensive parse -
/// native `/api/chat` shape first, then falls back to an OpenAI-shape
/// envelope some turbo models return.
pub fn parse_ollama_cloud_response(body: &str) -> Result<String, String> {
    let root: Value = serde_json::from_str(body).map_err(|e| format!("Ollama Cloud returned unparseable JSON: {e}"))?;
    if let Some(s) = root.pointer("/message/content").and_then(|v| v.as_str()) {
        if !s.is_empty() {
            return Ok(s.to_string());
        }
    }
    if let Some(s) = root.pointer("/choices/0/message/content").and_then(|v| v.as_str()) {
        if !s.is_empty() {
            return Ok(s.to_string());
        }
    }
    Err(format!("Ollama Cloud returned an unrecognised response shape: {}", truncate_snippet(body, 900)))
}

pub fn parse_ollama_models_response(body: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let mut list: Vec<String> = root.get("models").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|item| item.get("name").and_then(|v| v.as_str())).filter(|s| !s.trim().is_empty()).map(str::to_string).collect();
    list.sort();
    list.dedup();
    list
}

// ---------------------------------------------------------------------
// HuggingFace model-search response (distinct shape from /v1/models)
// ---------------------------------------------------------------------

pub fn parse_huggingface_models_response(body: &str) -> Vec<String> {
    let Ok(root) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let Some(arr) = root.as_array() else { return Vec::new() };
    let mut list: Vec<String> = arr.iter().filter_map(|item| item.get("id").and_then(|v| v.as_str())).filter(|s| !s.trim().is_empty()).map(str::to_string).collect();
    list.sort();
    list.dedup();
    list
}

/// Small dependency-free RFC 4648 standard-alphabet base64 encoder,
/// matching C#'s `Convert.ToBase64String` byte-for-byte - same duplicated
/// helper pattern already used in `preferences_db.rs`/`clip_store.rs` for
/// this exact algorithm, rather than adding a `base64` crate dependency
/// (already present in `scanmaster-app`, but this module deliberately has
/// no such dependency since it's pure/portable).
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode_std(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { B64_ALPHABET[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_ALPHABET[(b2 & 0x3F) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_image_mime_recognizes_real_jpeg_and_png_magic_bytes() {
        assert_eq!(sniff_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), "image/jpeg");
        assert_eq!(sniff_image_mime(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]), "image/png");
        assert_eq!(sniff_image_mime(&[0x00, 0x01]), "image/jpeg");
    }

    #[test]
    fn a_reasoning_model_answer_in_parts_gives_its_text_not_its_thinking() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":[{"type":"thinking","thinking":[{"type":"text","text":"The user wants OK."}],"closed":true},{"type":"text","text":"OK"}]}}]}"#;
        assert_eq!(parse_openai_chat_response(body, "Mistral AI").unwrap(), "OK");
        let two = r#"{"choices":[{"message":{"content":[{"type":"text","text":"A"},{"type":"text","text":"B"}]}}]}"#;
        assert_eq!(parse_openai_chat_response(two, "x").unwrap(), "AB");
        assert!(parse_openai_chat_response(r#"{"choices":[{"message":{"content":[{"type":"thinking","thinking":[]}]}}]}"#, "x").is_err());
    }

    #[test]
    fn mistral_greedy_sampling_refusal_is_answered_with_top_p_one() {
        let err = r#"{"object":"error","message":"top_p must be 1 when using greedy sampling.","type":"invalid_request_greedy_sampling"}"#;
        assert!(needs_top_p_one(err));
        assert!(!needs_top_p_one(r#"{"error":"bad key"}"#));
        let req = AiCompletionRequest { system_prompt: "s".into(), user_prompt: "u".into(), temperature: 0.0, max_tokens: 10 };
        let body = with_top_p_one(&build_openai_chat_body(&req, "m", None));
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["top_p"], 1);
        assert_eq!(v["temperature"], 0.0);
    }

    #[test]
    fn openai_bodies_use_max_completion_tokens_and_can_drop_temperature() {
        let req = AiCompletionRequest { system_prompt: "s".into(), user_prompt: "u".into(), temperature: 0.1, max_tokens: 100 };
        let body = build_openai_chat_body(&req, "gpt-5", None);
        let v: Value = serde_json::from_str(&adapt_openai_body(&body, true, false)).unwrap();
        assert_eq!(v["max_completion_tokens"], 100);
        assert!(v.get("max_tokens").is_none());
        assert!(v.get("temperature").is_some());
        let v: Value = serde_json::from_str(&adapt_openai_body(&body, true, true)).unwrap();
        assert!(v.get("temperature").is_none());
        assert_eq!(
            openai_body_fix(r#"{"error":{"message":"Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead."}}"#),
            (true, false)
        );
        assert_eq!(
            openai_body_fix(r#"{"error":{"message":"Unsupported value: 'temperature' does not support 0.1 with this model. Only the default (1) value is supported."}}"#),
            (false, true)
        );
    }

    #[test]
    fn build_openai_chat_body_without_images_has_plain_string_content() {
        let req = AiCompletionRequest { system_prompt: "You are helpful.".to_string(), user_prompt: "Hi".to_string(), ..Default::default() };
        let body = build_openai_chat_body(&req, "gpt-4o", None);
        let json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["model"], "gpt-4o");
        assert_eq!(json["messages"][0]["role"], "system");
        assert_eq!(json["messages"][1]["content"], "Hi");
    }

    #[test]
    fn build_openai_chat_body_with_images_produces_the_openai_content_array_shape() {
        let req = AiCompletionRequest { user_prompt: "Describe this".to_string(), ..Default::default() };
        let png = vec![0x89, 0x50, 0x4E, 0x47, 0, 0, 0, 0];
        let body = build_openai_chat_body(&req, "gpt-4o", Some(&[png]));
        let json: Value = serde_json::from_str(&body).unwrap();
        let content = json["messages"][1]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image_url");
        assert!(content[1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png;base64,"));
    }

    /// A real, representative OpenAI `/v1/chat/completions` response shape.
    #[test]
    fn parse_openai_chat_response_extracts_message_content() {
        let body = r#"{"choices":[{"message":{"role":"assistant","content":"Hello there!"}}]}"#;
        assert_eq!(parse_openai_chat_response(body, "OpenAI").unwrap(), "Hello there!");
    }

    #[test]
    fn parse_openai_chat_response_falls_back_to_anthropic_shape_content_array() {
        // Real, documented OpenRouter behavior: some routes proxy Anthropic
        // models under this envelope instead of the OpenAI choices[] shape.
        let body = r#"{"content":[{"type":"text","text":"proxied Anthropic reply"}]}"#;
        assert_eq!(parse_openai_chat_response(body, "OpenRouter").unwrap(), "proxied Anthropic reply");
    }

    #[test]
    fn parse_openai_chat_response_errors_cleanly_on_an_unrecognised_shape() {
        let result = parse_openai_chat_response(r#"{"unexpected": true}"#, "OpenAI");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("unrecognised response shape"));
    }

    #[test]
    fn parse_openai_models_response_extracts_sorted_deduped_ids() {
        let body = r#"{"data":[{"id":"gpt-4o"},{"id":"gpt-3.5-turbo"},{"id":"gpt-4o"}]}"#;
        assert_eq!(parse_openai_models_response(body), vec!["gpt-3.5-turbo".to_string(), "gpt-4o".to_string()]);
    }

    #[test]
    fn build_and_parse_anthropic_text_round_trip() {
        let req = AiCompletionRequest { system_prompt: "sys".to_string(), user_prompt: "hi".to_string(), ..Default::default() };
        let body = build_anthropic_text_body(&req, "claude-sonnet-4");
        let json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["system"], "sys");
        assert_eq!(json["messages"][0]["content"], "hi");
    }

    #[test]
    fn parse_anthropic_response_concatenates_only_text_blocks() {
        let body = r#"{"content":[{"type":"text","text":"Part one. "},{"type":"tool_use","id":"x"},{"type":"text","text":"Part two."}]}"#;
        assert_eq!(parse_anthropic_response(body).unwrap(), "Part one. Part two.");
    }

    #[test]
    fn parse_anthropic_models_response_sorts_descending() {
        let body = r#"{"data":[{"id":"claude-3-opus"},{"id":"claude-sonnet-4-5"}]}"#;
        assert_eq!(parse_anthropic_models_response(body), vec!["claude-sonnet-4-5".to_string(), "claude-3-opus".to_string()]);
    }

    #[test]
    fn build_gemini_body_has_system_instruction_and_generation_config() {
        let req = AiCompletionRequest { system_prompt: "sys".to_string(), user_prompt: "hi".to_string(), temperature: 0.5, max_tokens: 100 };
        let body = build_gemini_body(&req, None);
        let json: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["systemInstruction"]["parts"][0]["text"], "sys");
        assert_eq!(json["generationConfig"]["maxOutputTokens"], 100);
    }

    #[test]
    fn parse_gemini_response_concatenates_candidate_parts() {
        let body = r#"{"candidates":[{"content":{"parts":[{"text":"Hello "},{"text":"world."}]}}]}"#;
        assert_eq!(parse_gemini_response(body).unwrap(), "Hello world.");
    }

    #[test]
    fn parse_gemini_models_response_strips_prefix_and_filters_unsupported() {
        let body = r#"{"models":[
            {"name":"models/gemini-1.5-pro","supportedGenerationMethods":["generateContent"]},
            {"name":"models/embedding-001","supportedGenerationMethods":["embedContent"]}
        ]}"#;
        assert_eq!(parse_gemini_models_response(body), vec!["gemini-1.5-pro".to_string()]);
    }

    #[test]
    fn parse_ollama_response_reads_native_message_content() {
        let body = r#"{"message":{"role":"assistant","content":"local reply"}}"#;
        assert_eq!(parse_ollama_response(body), "local reply");
    }

    #[test]
    fn parse_ollama_cloud_response_falls_back_to_openai_shape() {
        let body = r#"{"choices":[{"message":{"content":"turbo model reply"}}]}"#;
        assert_eq!(parse_ollama_cloud_response(body).unwrap(), "turbo model reply");
    }

    #[test]
    fn parse_ollama_models_response_extracts_tag_names() {
        let body = r#"{"models":[{"name":"llama3:latest"},{"name":"llava:latest"}]}"#;
        assert_eq!(parse_ollama_models_response(body), vec!["llama3:latest".to_string(), "llava:latest".to_string()]);
    }

    #[test]
    fn parse_huggingface_models_response_reads_the_flat_array_shape() {
        let body = r#"[{"id":"Qwen/Qwen2-VL-7B-Instruct"},{"id":"meta-llama/Llama-3.3-70B-Instruct"}]"#;
        assert_eq!(parse_huggingface_models_response(body), vec!["Qwen/Qwen2-VL-7B-Instruct".to_string(), "meta-llama/Llama-3.3-70B-Instruct".to_string()]);
    }

    #[test]
    fn ollama_is_asked_not_to_think_first() {
        let body: Value = serde_json::from_str(&build_ollama_chat_body(&AiCompletionRequest::default(), "qwen3", None)).unwrap();
        assert_eq!(body["think"], Value::Bool(false));
    }

    #[test]
    fn build_ollama_chat_body_omits_images_field_content_when_none() {
        let req = AiCompletionRequest::default();
        let body = build_ollama_chat_body(&req, "llama3", None);
        let json: Value = serde_json::from_str(&body).unwrap();
        assert!(json["messages"][1]["images"].is_null());
    }

    #[test]
    fn build_ollama_chat_body_base64_encodes_real_images() {
        let req = AiCompletionRequest::default();
        let body = build_ollama_chat_body(&req, "llava", Some(&[vec![1, 2, 3]]));
        let json: Value = serde_json::from_str(&body).unwrap();
        let images = json["messages"][1]["images"].as_array().unwrap();
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].as_str().unwrap(), base64_encode_std(&[1, 2, 3]));
    }
}

// ---------------------------------------------------------------------
// Whole documents (PDF) sent as files - File > Upload to AI
// ---------------------------------------------------------------------

/// OpenAI / OpenRouter chat body with a file part (`file_data` data URL).
pub fn build_openai_document_body(req: &AiCompletionRequest, model: &str, bytes: &[u8], mime: &str, filename: &str) -> String {
    let content = json!([
        { "type": "file", "file": { "filename": filename, "file_data": format!("data:{mime};base64,{}", base64_encode_std(bytes)) } },
        { "type": "text", "text": req.user_prompt },
    ]);
    json!({
        "model": model,
        "messages": [{ "role": "system", "content": req.system_prompt }, { "role": "user", "content": content }],
        "temperature": req.temperature,
        "max_tokens": req.max_tokens,
    })
    .to_string()
}

/// Anthropic Messages body with a base64 `document` block.
pub fn build_anthropic_document_body(req: &AiCompletionRequest, model: &str, bytes: &[u8], mime: &str) -> String {
    let content = json!([
        { "type": "document", "source": { "type": "base64", "media_type": mime, "data": base64_encode_std(bytes) } },
        { "type": "text", "text": req.user_prompt },
    ]);
    json!({ "model": model, "max_tokens": req.max_tokens, "temperature": req.temperature, "system": req.system_prompt, "messages": [{ "role": "user", "content": content }] }).to_string()
}

/// Gemini body with the document as `inlineData`.
pub fn build_gemini_document_body(req: &AiCompletionRequest, bytes: &[u8], mime: &str) -> String {
    json!({
        "contents": [{ "role": "user", "parts": [{ "inlineData": { "mimeType": mime, "data": base64_encode_std(bytes) } }, { "text": req.user_prompt }] }],
        "systemInstruction": { "parts": [{ "text": req.system_prompt }] },
        "generationConfig": { "temperature": req.temperature, "maxOutputTokens": req.max_tokens },
    })
    .to_string()
}

#[cfg(test)]
mod document_body_tests {
    use super::*;

    #[test]
    fn ollama_context_fits_images_text_and_reply() {
        let req = AiCompletionRequest { system_prompt: "x".repeat(1900), user_prompt: "y".repeat(200), temperature: 0.1, max_tokens: 8192 };
        let ctx = ollama_context_size(&req, 2);
        assert!(ctx >= 8415 + 8192, "{ctx}");
        assert_eq!(ctx % 2048, 0);
        let small = AiCompletionRequest { max_tokens: 100, ..req.clone() };
        assert_eq!(ollama_context_size(&AiCompletionRequest { system_prompt: String::new(), user_prompt: "hi".into(), ..small }, 0), 4096);
        let body: Value = serde_json::from_str(&build_ollama_chat_body(&req, "m", Some(&[vec![1u8], vec![2u8]]))).unwrap();
        assert_eq!(body["options"]["num_ctx"].as_i64(), Some(ctx));
    }

    #[test]
    fn document_bodies_carry_the_file_and_both_prompts() {
        let req = AiCompletionRequest { system_prompt: "SYS".into(), user_prompt: "USER".into(), temperature: 0.1, max_tokens: 100 };
        let pdf = b"%PDF-1.4 test";
        let b64 = base64_encode_std(pdf);
        for body in [
            build_openai_document_body(&req, "m", pdf, "application/pdf", "a.pdf"),
            build_anthropic_document_body(&req, "m", pdf, "application/pdf"),
            build_gemini_document_body(&req, pdf, "application/pdf"),
        ] {
            let v: Value = serde_json::from_str(&body).unwrap();
            let s = v.to_string();
            assert!(s.contains(&b64) && s.contains("SYS") && s.contains("USER") && s.contains("application/pdf"), "{s}");
        }
    }
}
