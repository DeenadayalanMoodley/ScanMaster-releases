//! AI provider abstraction for chat-completion LLMs - direct port of
//! `legacy/ScanMaster.Core/Ai/IAiProvider.cs` + `AiProviderRegistry.cs` + the 8
//! concrete provider classes. Real HTTP dispatch via `ureq` (matching this
//! session's non-async `ureq`-module convention), so this lives in
//! `scanmaster-app`; the pure JSON body/response shape logic each provider
//! calls into lives in `scanmaster_core::ai`.

use scanmaster_core::ai::{self, AiCompletionRequest, AiProviderConfig, provider_keys};
use std::time::Duration;

const USER_AGENT: &str = "ScanMaster-Rust/0.0.1 (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)";

fn agent() -> ureq::Agent {
    // `http_status_as_error(false)` is required: ureq's default (`true`)
    // turns a non-2xx response into an `Err` BEFORE the body can be read,
    // which would silently discard the real error body every provider
    // needs to surface a diagnosable message (matching the C# original's
    // `AiHttp.Snippet(body)` in every provider's error path) - confirmed
    // via a real, live unauthenticated request during verification: the
    // default behavior produced a bare "http status: 401" with no body
    // content at all.
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).http_status_as_error(false).build().into()
}

/// Local models (Ollama on this computer) can take many minutes for a long
/// reply - a page image turned into a structured document took well over
/// the 120 s cloud timeout on a real machine - so they get 30 minutes.
/// Cancel in the progress window still returns at once.
fn local_agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(1800))).http_status_as_error(false).build().into()
}

fn read_body(response: &mut ureq::http::Response<ureq::Body>) -> String {
    let mut body = String::new();
    let _ = std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body);
    body
}

fn http_error(display_name: &str, action: &str, status: u16, body: &str) -> String {
    let snippet = if body.len() <= 240 { body.to_string() } else { format!("{}…", &body[..240]) };
    let hint = if body.contains("unknown model architecture") {
        "\n\nThis Ollama is too old to run that model (it does not know the model's design, for example mllama for Llama 3.2 Vision). Update Ollama to the latest version and pull the model again, or choose a different model in Preferences > AI."
    } else {
        ""
    };
    format!("{display_name} {action} HTTP {status}: {snippet}{hint}")
}

pub trait AiProvider {
    fn key(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn requires_api_key(&self) -> bool;
    fn requires_base_url(&self) -> bool;
    fn supports_vision(&self) -> bool;

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String>;
    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String>;

    /// Default implementation throws, matching the C# default-interface-
    /// method `throw new NotSupportedException(...)` - only vision-capable
    /// providers override it.
    fn complete_with_images(&self, _req: &AiCompletionRequest, _images: &[Vec<u8>], _cfg: &AiProviderConfig) -> Result<String, String> {
        Err(format!("{} does not support vision input.", self.display_name()))
    }

    /// Whether whole PDF files can be sent as documents (File > Upload to
    /// AI); other providers get the pages as images.
    fn supports_documents(&self) -> bool {
        false
    }

    fn complete_with_document(&self, _req: &AiCompletionRequest, _bytes: &[u8], _mime: &str, _filename: &str, _cfg: &AiProviderConfig) -> Result<String, String> {
        Err(format!("{} does not accept documents.", self.display_name()))
    }
}

// ---------------------------------------------------------------------
// OpenAI-compatible wire format: OpenAI, Mistral, OpenRouter, HuggingFace
// ---------------------------------------------------------------------

enum ModelsSource {
    StandardV1Models,
    HuggingFaceSearch,
}

pub struct OpenAiCompatible {
    key: &'static str,
    display_name: &'static str,
    default_chat_url: &'static str,
    default_models_url: &'static str,
    default_chat_path: &'static str,
    default_models_path: &'static str,
    models_source: ModelsSource,
}

impl OpenAiCompatible {
    pub fn openai() -> Self {
        Self { key: provider_keys::OPENAI, display_name: "OpenAI", default_chat_url: "https://api.openai.com/v1/chat/completions", default_models_url: "https://api.openai.com/v1/models", default_chat_path: "/v1/chat/completions", default_models_path: "/v1/models", models_source: ModelsSource::StandardV1Models }
    }

    pub fn mistral() -> Self {
        Self { key: provider_keys::MISTRAL, display_name: "Mistral AI", default_chat_url: "https://api.mistral.ai/v1/chat/completions", default_models_url: "https://api.mistral.ai/v1/models", default_chat_path: "/v1/chat/completions", default_models_path: "/v1/models", models_source: ModelsSource::StandardV1Models }
    }

    pub fn openrouter() -> Self {
        Self { key: provider_keys::OPENROUTER, display_name: "OpenRouter", default_chat_url: "https://openrouter.ai/api/v1/chat/completions", default_models_url: "https://openrouter.ai/api/v1/models", default_chat_path: "/api/v1/chat/completions", default_models_path: "/api/v1/models", models_source: ModelsSource::StandardV1Models }
    }

    pub fn huggingface() -> Self {
        Self { key: provider_keys::HUGGINGFACE, display_name: "HuggingFace Inference", default_chat_url: "https://router.huggingface.co/v1/chat/completions", default_models_url: "https://huggingface.co/api/models", default_chat_path: "/v1/chat/completions", default_models_path: "/v1/models", models_source: ModelsSource::HuggingFaceSearch }
    }

    fn resolve_chat_url(&self, cfg: &AiProviderConfig) -> String {
        match cfg.base_url.as_deref() {
            Some(base) if !base.trim().is_empty() => combine(base, self.default_chat_path),
            _ => self.default_chat_url.to_string(),
        }
    }

    fn post_chat(&self, json: String, cfg: &AiProviderConfig) -> Result<String, String> {
        // OpenAI's own API takes `max_completion_tokens` (see
        // `adapt_openai_body`); the other OpenAI-style services take
        // `max_tokens`, but get the same fixes if they refuse.
        let openai = self.key == provider_keys::OPENAI;
        let mut json = if openai { ai::adapt_openai_body(&json, true, false) } else { json };
        // Mistral refuses a temperature of 0 (greedy sampling) unless top_p is 1.
        if self.key == provider_keys::MISTRAL {
            json = ai::with_top_p_one(&json);
        }
        let mut retried = false;
        let mut top_p_set = self.key == provider_keys::MISTRAL;
        loop {
            let (status, body) = self.send_chat(&json, cfg)?;
            if (200..300).contains(&status) {
                crate::ai_model_probe::note_reply(&body);
                return ai::parse_openai_chat_response(&body, self.display_name);
            }
            if status == 400 && !top_p_set && ai::needs_top_p_one(&body) {
                top_p_set = true;
                json = ai::with_top_p_one(&json);
                continue;
            }
            let (tokens, temperature) = ai::openai_body_fix(&body);
            if status == 400 && !retried && (tokens || temperature) {
                retried = true;
                json = ai::adapt_openai_body(&json, tokens, temperature);
                continue;
            }
            return Err(http_error(self.display_name, "chat", status, &body));
        }
    }

    fn send_chat(&self, json: &str, cfg: &AiProviderConfig) -> Result<(u16, String), String> {
        let url = self.resolve_chat_url(cfg);
        let key = cfg.api_key.as_deref().unwrap_or("").trim();
        let mut request = agent().post(url).header("Content-Type", "application/json").header("User-Agent", USER_AGENT);
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        crate::ocr_cloud::pace(self.key, 1)?;
        let mut response = request.send(json).map_err(|e| format!("{} chat request failed: {e}", self.display_name))?;
        crate::provider_rate::learn_from_headers(self.key, response.headers());
        let status = response.status().as_u16();
        Ok((status, read_body(&mut response)))
    }
}

impl AiProvider for OpenAiCompatible {
    fn key(&self) -> &'static str {
        self.key
    }
    fn display_name(&self) -> &'static str {
        self.display_name
    }
    fn requires_api_key(&self) -> bool {
        true
    }
    fn requires_base_url(&self) -> bool {
        false
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
        let key = cfg.api_key.as_deref().unwrap_or("").trim();
        let url = match self.models_source {
            ModelsSource::StandardV1Models => match cfg.base_url.as_deref() {
                Some(base) if !base.trim().is_empty() => combine(base, self.default_models_path),
                _ => self.default_models_url.to_string(),
            },
            ModelsSource::HuggingFaceSearch => "https://huggingface.co/api/models?pipeline_tag=image-text-to-text&inference_provider=hf-inference&sort=downloads&direction=-1&limit=50".to_string(),
        };
        let mut request = agent().get(&url).header("User-Agent", USER_AGENT);
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let mut response = request.call().map_err(|e| format!("{} models request failed: {e}", self.display_name))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error(self.display_name, "models list", status, &body));
        }
        Ok(match self.models_source {
            ModelsSource::StandardV1Models => ai::parse_openai_models_response(&body),
            ModelsSource::HuggingFaceSearch => ai::parse_huggingface_models_response(&body),
        })
    }

    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_chat(ai::build_openai_chat_body(req, &cfg.model, None), cfg)
    }

    fn complete_with_images(&self, req: &AiCompletionRequest, images: &[Vec<u8>], cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_chat(ai::build_openai_chat_body(req, &cfg.model, Some(images)), cfg)
    }

    // OpenAI and OpenRouter take PDFs as `file` parts; Mistral's and
    // HuggingFace's chat endpoints don't, so they get page images.
    fn supports_documents(&self) -> bool {
        self.key == provider_keys::OPENAI || self.key == provider_keys::OPENROUTER
    }

    fn complete_with_document(&self, req: &AiCompletionRequest, bytes: &[u8], mime: &str, filename: &str, cfg: &AiProviderConfig) -> Result<String, String> {
        if !self.supports_documents() {
            return Err(format!("{} does not accept documents.", self.display_name));
        }
        self.post_chat(ai::build_openai_document_body(req, &cfg.model, bytes, mime, filename), cfg)
    }
}

fn combine(base_url: &str, path: &str) -> String {
    format!("{}/{}", base_url.trim_end_matches('/'), path.trim_start_matches('/'))
}

// ---------------------------------------------------------------------
// Anthropic
// ---------------------------------------------------------------------

pub struct AnthropicProvider;

const ANTHROPIC_CHAT_URL: &str = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_MODELS_URL: &str = "https://api.anthropic.com/v1/models";
const ANTHROPIC_API_VERSION: &str = "2023-06-01";

impl AnthropicProvider {
    fn post_messages(&self, json: String, cfg: &AiProviderConfig) -> Result<String, String> {
        crate::ocr_cloud::pace(provider_keys::ANTHROPIC, 1)?;
        let mut response = agent()
            .post(ANTHROPIC_CHAT_URL)
            .header("Content-Type", "application/json")
            .header("x-api-key", cfg.api_key.as_deref().unwrap_or(""))
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .header("User-Agent", USER_AGENT)
            .send(json)
            .map_err(|e| format!("Anthropic chat request failed: {e}"))?;
        crate::provider_rate::learn_from_headers(provider_keys::ANTHROPIC, response.headers());
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Anthropic", "chat", status, &body));
        }
        ai::parse_anthropic_response(&body)
    }
}

impl AiProvider for AnthropicProvider {
    fn key(&self) -> &'static str {
        provider_keys::ANTHROPIC
    }
    fn display_name(&self) -> &'static str {
        "Anthropic Claude"
    }
    fn requires_api_key(&self) -> bool {
        true
    }
    fn requires_base_url(&self) -> bool {
        false
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
        let mut response = agent()
            .get(ANTHROPIC_MODELS_URL)
            .header("x-api-key", cfg.api_key.as_deref().unwrap_or(""))
            .header("anthropic-version", ANTHROPIC_API_VERSION)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| format!("Anthropic models request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Anthropic", "models", status, &body));
        }
        Ok(ai::parse_anthropic_models_response(&body))
    }

    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_messages(ai::build_anthropic_text_body(req, &cfg.model), cfg)
    }

    fn complete_with_images(&self, req: &AiCompletionRequest, images: &[Vec<u8>], cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_messages(ai::build_anthropic_vision_body(req, images, &cfg.model), cfg)
    }

    fn supports_documents(&self) -> bool {
        true
    }

    fn complete_with_document(&self, req: &AiCompletionRequest, bytes: &[u8], mime: &str, _filename: &str, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_messages(ai::build_anthropic_document_body(req, &cfg.model, bytes, mime), cfg)
    }
}

// ---------------------------------------------------------------------
// Google Gemini
// ---------------------------------------------------------------------

pub struct GeminiProvider;

const GEMINI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta";

impl GeminiProvider {
    fn post(&self, json: String, cfg: &AiProviderConfig) -> Result<String, String> {
        let key = cfg.api_key.as_deref().unwrap_or("");
        let url = format!("{GEMINI_BASE}/models/{}:generateContent", urlencode(&cfg.model));
        crate::ocr_cloud::pace(provider_keys::GEMINI, 1)?;
        let mut response = agent().post(url).header("x-goog-api-key", key).header("Content-Type", "application/json").header("User-Agent", USER_AGENT).send(json).map_err(|e| format!("Gemini chat request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Gemini", "chat", status, &body));
        }
        ai::parse_gemini_response(&body)
    }
}

impl AiProvider for GeminiProvider {
    fn key(&self) -> &'static str {
        provider_keys::GEMINI
    }
    fn display_name(&self) -> &'static str {
        "Google Gemini"
    }
    fn requires_api_key(&self) -> bool {
        true
    }
    fn requires_base_url(&self) -> bool {
        false
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
        let key = cfg.api_key.as_deref().unwrap_or("");
        let url = format!("{GEMINI_BASE}/models");
        let mut response = agent().get(url).header("x-goog-api-key", key).header("User-Agent", USER_AGENT).call().map_err(|e| format!("Gemini models request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Gemini", "models", status, &body));
        }
        Ok(ai::parse_gemini_models_response(&body))
    }

    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post(ai::build_gemini_body(req, None), cfg)
    }

    fn complete_with_images(&self, req: &AiCompletionRequest, images: &[Vec<u8>], cfg: &AiProviderConfig) -> Result<String, String> {
        self.post(ai::build_gemini_body(req, Some(images)), cfg)
    }

    fn supports_documents(&self) -> bool {
        true
    }

    fn complete_with_document(&self, req: &AiCompletionRequest, bytes: &[u8], mime: &str, _filename: &str, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post(ai::build_gemini_document_body(req, bytes, mime), cfg)
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------
// Ollama (local) / Ollama Cloud
// ---------------------------------------------------------------------

pub struct OllamaProvider;
pub struct OllamaCloudProvider;

const OLLAMA_LOCAL_DEFAULT: &str = "http://localhost:11434";
const OLLAMA_CLOUD_DEFAULT: &str = "https://ollama.com";

fn resolve_ollama_base(cfg: &AiProviderConfig, default: &str) -> String {
    match cfg.base_url.as_deref() {
        Some(base) if !base.trim().is_empty() => base.trim_end_matches('/').to_string(),
        _ => default.to_string(),
    }
}

/// Whether an Ollama model can read pictures, from `/api/show` (its
/// `capabilities` list); `None` if the server does not say.
fn ollama_model_sees(base: &str, key: &str, model: &str) -> Option<bool> {
    let body = serde_json::json!({ "model": model }).to_string();
    let mut request = agent().post(format!("{base}/api/show")).header("Content-Type", "application/json").header("User-Agent", USER_AGENT);
    if !key.is_empty() {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let mut response = request.send(body).ok()?;
    if !(200..300).contains(&response.status().as_u16()) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(&read_body(&mut response)).ok()?;
    let caps = value.get("capabilities")?.as_array()?;
    Some(caps.iter().any(|c| c.as_str() == Some("vision")))
}

/// The error for a picture sent to a model that cannot read pictures: says
/// so, and names the installed models that can, so the choice is clear.
fn ollama_not_vision_error(display_name: &str, base: &str, key: &str, model: &str) -> String {
    let mut request = agent().get(format!("{base}/api/tags")).header("User-Agent", USER_AGENT);
    if !key.is_empty() {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let installed: Vec<String> = request
        .call()
        .ok()
        .and_then(|mut r| (200..300).contains(&r.status().as_u16()).then(|| read_body(&mut r)))
        .map(|b| ai::parse_ollama_models_response(&b))
        .unwrap_or_default();
    let seeing: Vec<String> = installed.into_iter().take(40).filter(|m| ollama_model_sees(base, key, m) == Some(true)).collect();
    let advice = if seeing.is_empty() {
        format!("Pick a model that can read images (for example llama3.2-vision, qwen2.5vl, gemma3 or llava; with {display_name}, install one first)")
    } else {
        format!("Models you have that can read images: {}", seeing.join(", "))
    };
    format!(
        "{display_name} model \"{model}\" can't read images, so it can't describe them. {advice}. Choose it for Image descriptions in Tools > Preferences > AI."
    )
}

/// True if an Ollama chat failure says the model has no vision.
fn ollama_says_not_multimodal(status: u16, body: &str) -> bool {
    status == 400 && body.to_ascii_lowercase().contains("multimodal")
}

impl AiProvider for OllamaProvider {
    fn key(&self) -> &'static str {
        provider_keys::OLLAMA
    }
    fn display_name(&self) -> &'static str {
        "Ollama (local)"
    }
    fn requires_api_key(&self) -> bool {
        false
    }
    fn requires_base_url(&self) -> bool {
        true
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
        let url = resolve_ollama_base(cfg, OLLAMA_LOCAL_DEFAULT) + "/api/tags";
        let mut response = agent().get(url).header("User-Agent", USER_AGENT).call().map_err(|e| format!("Ollama models request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Ollama", "models", status, &body));
        }
        Ok(ai::parse_ollama_models_response(&body))
    }

    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String> {
        let url = resolve_ollama_base(cfg, OLLAMA_LOCAL_DEFAULT) + "/api/chat";
        let json = ai::build_ollama_chat_body(req, &cfg.model, None);
        let mut response = local_agent().post(url).header("Content-Type", "application/json").header("User-Agent", USER_AGENT).send(json).map_err(|e| format!("Ollama chat request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Ollama", "chat", status, &body));
        }
        crate::ai_model_probe::note_reply(&body);
        Ok(ai::parse_ollama_response(&body))
    }

    fn complete_with_images(&self, req: &AiCompletionRequest, images: &[Vec<u8>], cfg: &AiProviderConfig) -> Result<String, String> {
        let url = resolve_ollama_base(cfg, OLLAMA_LOCAL_DEFAULT) + "/api/chat";
        let json = ai::build_ollama_chat_body(req, &cfg.model, Some(images));
        let mut response = local_agent().post(url).header("Content-Type", "application/json").header("User-Agent", USER_AGENT).send(json).map_err(|e| format!("Ollama chat request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if ollama_says_not_multimodal(status, &body) {
            return Err(ollama_not_vision_error("Ollama", &resolve_ollama_base(cfg, OLLAMA_LOCAL_DEFAULT), "", &cfg.model));
        }
        if !(200..300).contains(&status) {
            return Err(http_error("Ollama", "chat", status, &body));
        }
        crate::ai_model_probe::note_reply(&body);
        Ok(ai::parse_ollama_response(&body))
    }
}

impl AiProvider for OllamaCloudProvider {
    fn key(&self) -> &'static str {
        provider_keys::OLLAMA_CLOUD
    }
    fn display_name(&self) -> &'static str {
        "Ollama Cloud"
    }
    fn requires_api_key(&self) -> bool {
        true
    }
    fn requires_base_url(&self) -> bool {
        false
    }
    fn supports_vision(&self) -> bool {
        true
    }

    fn list_models(&self, cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
        let url = resolve_ollama_base(cfg, OLLAMA_CLOUD_DEFAULT) + "/api/tags";
        let key = cfg.api_key.as_deref().unwrap_or("").trim();
        let mut request = agent().get(&url).header("User-Agent", USER_AGENT);
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let mut response = request.call().map_err(|e| format!("Ollama Cloud models request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Ollama Cloud", "models", status, &body));
        }
        Ok(ai::parse_ollama_models_response(&body))
    }

    fn complete(&self, req: &AiCompletionRequest, cfg: &AiProviderConfig) -> Result<String, String> {
        self.post_chat(ai::build_ollama_chat_body(req, &cfg.model, None), cfg)
    }

    fn complete_with_images(&self, req: &AiCompletionRequest, images: &[Vec<u8>], cfg: &AiProviderConfig) -> Result<String, String> {
        match self.post_chat(ai::build_ollama_chat_body(req, &cfg.model, Some(images)), cfg) {
            Err(e) if ollama_says_not_multimodal(400, &e) => {
                let key = cfg.api_key.as_deref().unwrap_or("").trim();
                Err(ollama_not_vision_error("Ollama Cloud", &resolve_ollama_base(cfg, OLLAMA_CLOUD_DEFAULT), key, &cfg.model))
            }
            other => other,
        }
    }
}

impl OllamaCloudProvider {
    fn post_chat(&self, json: String, cfg: &AiProviderConfig) -> Result<String, String> {
        let url = resolve_ollama_base(cfg, OLLAMA_CLOUD_DEFAULT) + "/api/chat";
        let key = cfg.api_key.as_deref().unwrap_or("").trim();
        let mut request = agent().post(url).header("Content-Type", "application/json").header("User-Agent", USER_AGENT);
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        crate::ocr_cloud::pace(provider_keys::OLLAMA_CLOUD, 1)?;
        let mut response = request.send(json).map_err(|e| format!("Ollama Cloud chat request failed: {e}"))?;
        let status = response.status().as_u16();
        let body = read_body(&mut response);
        if !(200..300).contains(&status) {
            return Err(http_error("Ollama Cloud", "chat", status, &body));
        }
        crate::ai_model_probe::note_reply(&body);
        ai::parse_ollama_cloud_response(&body)
    }
}

// ---------------------------------------------------------------------
// Registry - direct port of `AiProviderRegistry.cs`
// ---------------------------------------------------------------------

pub fn all() -> Vec<Box<dyn AiProvider>> {
    vec![Box::new(OpenAiCompatible::openai()), Box::new(AnthropicProvider), Box::new(GeminiProvider), Box::new(OpenAiCompatible::mistral()), Box::new(OpenAiCompatible::openrouter()), Box::new(OllamaProvider), Box::new(OllamaCloudProvider), Box::new(OpenAiCompatible::huggingface())]
}

pub fn get(key: &str) -> Option<Box<dyn AiProvider>> {
    all().into_iter().find(|p| p.key().eq_ignore_ascii_case(key))
}

pub fn vision_capable() -> Vec<Box<dyn AiProvider>> {
    all().into_iter().filter(|p| p.supports_vision()).collect()
}

#[cfg(test)]
mod tests {
    use super::ollama_says_not_multimodal;

    #[test]
    fn a_400_about_multimodal_is_a_model_without_vision() {
        let body = r#"{"error":"{\"error\":{\"code\":400,\"message\":\"Multimodal data provided, but model does not support multimodal requests.\"}}"}"#;
        assert!(ollama_says_not_multimodal(400, body));
        assert!(!ollama_says_not_multimodal(500, body));
        assert!(!ollama_says_not_multimodal(400, "bad request"));
    }

    use super::*;

    /// Live: one tiny request to Mistral with the key and model in the settings copy at SM_DB
    /// (a temperature of 0, as Test connection sends).
    #[test]
    #[ignore]
    fn mistral_accepts_a_greedy_request() {
        let Ok(path) = std::env::var("SM_DB") else { return };
        let db = crate::preferences_db::PreferencesDb::open(std::path::Path::new(&path)).unwrap();
        let key = crate::api_keys::key_of(&db, "mistral");
        let model = db.get_setting("prefs.ai_model_mistral").unwrap_or_default();
        assert!(!key.is_empty() && !model.is_empty(), "no Mistral key or model in the copy");
        let cfg = AiProviderConfig { api_key: Some(key), base_url: None, model };
        let req = AiCompletionRequest { system_prompt: "Answer with one word.".into(), user_prompt: "Say OK.".into(), temperature: 0.0, max_tokens: 300 };
        let reply = get("mistral").unwrap().complete(&req, &cfg).unwrap();
        println!("reply: {reply}");
        assert!(!reply.trim().is_empty());
    }

    #[test]
    fn all_returns_all_8_providers_with_the_expected_keys() {
        let providers = all();
        assert_eq!(providers.len(), 8);
        for key in provider_keys::ALL {
            assert!(providers.iter().any(|p| p.key() == *key), "missing provider for key {key}");
        }
    }

    #[test]
    fn get_is_case_insensitive_and_returns_none_for_unknown_keys() {
        assert!(get("OPENAI").is_some());
        assert!(get("Anthropic").is_some());
        assert!(get("not-a-real-provider").is_none());
    }

    #[test]
    fn ollama_local_is_the_only_provider_that_does_not_require_an_api_key() {
        let ollama = get(provider_keys::OLLAMA).unwrap();
        assert!(!ollama.requires_api_key());
        assert!(ollama.requires_base_url());
        for key in provider_keys::ALL.iter().filter(|k| **k != provider_keys::OLLAMA) {
            let p = get(key).unwrap();
            assert!(p.requires_api_key(), "{key} should require an API key");
        }
    }

    #[test]
    fn every_registered_provider_supports_vision() {
        // Real, current state of the C# original: every one of the 8
        // providers sets SupportsVision = true today (some vision-only
        // models within a provider may reject it at the API level, but the
        // provider-level flag is uniformly true).
        assert_eq!(vision_capable().len(), 8);
    }

    #[test]
    fn a_provider_without_a_complete_with_images_override_returns_the_default_not_supported_error() {
        // No current provider actually hits this path (all 8 override it),
        // but the trait's default must still behave like the C# default
        // interface method rather than panicking - verified via a tiny
        // local no-op provider exercising only the default.
        struct NoVisionStub;
        impl AiProvider for NoVisionStub {
            fn key(&self) -> &'static str {
                "stub"
            }
            fn display_name(&self) -> &'static str {
                "Stub Provider"
            }
            fn requires_api_key(&self) -> bool {
                false
            }
            fn requires_base_url(&self) -> bool {
                false
            }
            fn supports_vision(&self) -> bool {
                false
            }
            fn list_models(&self, _cfg: &AiProviderConfig) -> Result<Vec<String>, String> {
                Ok(vec![])
            }
            fn complete(&self, _req: &AiCompletionRequest, _cfg: &AiProviderConfig) -> Result<String, String> {
                Ok(String::new())
            }
        }
        let stub = NoVisionStub;
        let err = stub.complete_with_images(&AiCompletionRequest::default(), &[], &AiProviderConfig::default()).unwrap_err();
        assert_eq!(err, "Stub Provider does not support vision input.");
    }
}
