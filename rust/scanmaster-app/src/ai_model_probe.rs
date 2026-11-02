//! What a model can do, found out when the connection is tested (Preferences >
//! AI > Test connection): chat with text, think before answering (reasoning),
//! read pictures, read the text in them (OCR), call tools, listen to audio,
//! speak, transcribe, embed text, or draw. Each fact comes from the best source
//! there is, and the report says which:
//! - tested: the model was asked (it answered; it read a test picture; its reply
//!   showed it thinking);
//! - the provider: what the service's own model details say (Mistral, Ollama,
//!   OpenRouter, Gemini, Anthropic);
//! - the name: what the model's name suggests, where nothing better is known.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Basis {
    Tested,
    Provider,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fact {
    pub yes: bool,
    pub basis: Basis,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    pub chat: Option<Fact>,
    pub reasoning: Option<Fact>,
    pub vision: Option<Fact>,
    pub ocr: Option<Fact>,
    pub tools: Option<Fact>,
    pub audio_in: Option<Fact>,
    pub speech_out: Option<Fact>,
    pub transcription: Option<Fact>,
    pub embedding: Option<Fact>,
    pub image_out: Option<Fact>,
}

fn fact(yes: bool, basis: Basis) -> Option<Fact> {
    Some(Fact { yes, basis })
}

impl Facts {
    /// Takes `other`'s facts over this one's where `other` has them.
    fn overlay(&mut self, other: Facts) {
        macro_rules! take {
            ($($f:ident),*) => { $( if other.$f.is_some() { self.$f = other.$f; } )* };
        }
        take!(chat, reasoning, vision, ocr, tools, audio_in, speech_out, transcription, embedding, image_out);
    }
}

// ---------------------------------------------------------------------
// What the reply showed (set by the provider code that read it)
// ---------------------------------------------------------------------

thread_local! {
    static REPLY_THOUGHT: Cell<bool> = const { Cell::new(false) };
}

/// Forgets what earlier replies showed.
pub(crate) fn reset_reply_notes() {
    REPLY_THOUGHT.with(|c| c.set(false));
}

/// Whether a reply since the last reset showed the model thinking.
pub(crate) fn reply_thought() -> bool {
    REPLY_THOUGHT.with(Cell::get)
}

/// Called with each reply's text (JSON) by the code that sends the chat requests.
pub(crate) fn note_reply(body: &str) {
    if reply_shows_thinking(body) {
        REPLY_THOUGHT.with(|c| c.set(true));
    }
}

/// Whether a chat reply shows the model thought before answering: reasoning tokens counted,
/// a "thinking" part in the answer, or reasoning text beside it.
pub(crate) fn reply_shows_thinking(body: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return false };
    let counted = v.pointer("/usage/completion_tokens_details/reasoning_tokens").and_then(|t| t.as_u64()).is_some_and(|t| t > 0);
    let non_empty = |p: &str| v.pointer(p).is_some_and(|x| x.as_str().is_some_and(|s| !s.trim().is_empty()));
    let text_beside = ["/message/thinking", "/message/reasoning", "/message/reasoning_content", "/choices/0/message/reasoning", "/choices/0/message/reasoning_content", "/choices/0/message/thinking"]
        .iter()
        .any(|p| non_empty(p));
    let parts = v
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_array())
        .is_some_and(|parts| parts.iter().any(|p| matches!(p.get("type").and_then(|t| t.as_str()), Some("thinking") | Some("reasoning"))));
    counted || text_beside || parts
}

// ---------------------------------------------------------------------
// From the name
// ---------------------------------------------------------------------

/// What a model's name suggests. Only what a name can say is filled in.
pub(crate) fn from_name(name: &str) -> Facts {
    let n = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    let mut f = Facts::default();
    let embedding = has(&["embed"]);
    let speech_out = has(&["tts", "-speech", "text-to-speech"]);
    let transcription = has(&["whisper", "transcribe", "-stt"]);
    let image_out = has(&["dall-e", "gpt-image", "imagen", "stable-diffusion", "flux"]);
    let ocr = has(&["ocr"]);
    let audio_in = has(&["audio", "realtime", "voxtral"]);
    if embedding {
        f.embedding = fact(true, Basis::Name);
    }
    if speech_out {
        f.speech_out = fact(true, Basis::Name);
    }
    if transcription {
        f.transcription = fact(true, Basis::Name);
    }
    if image_out {
        f.image_out = fact(true, Basis::Name);
    }
    if ocr {
        f.ocr = fact(true, Basis::Name);
    }
    if audio_in {
        f.audio_in = fact(true, Basis::Name);
    }
    let caps = crate::ai_model_caps::guess(name);
    f.chat = fact(caps.chat && !embedding && !speech_out && !transcription && !image_out, Basis::Name);
    f.vision = fact(caps.vision, Basis::Name);
    let thinks = has(&["reason", "thinking", "magistral", "qwq", "-r1", "deepseek-r1", "gpt-oss", "glm-4.5", "glm-5", "gpt-5"])
        || ["o1", "o3", "o4"].iter().any(|p| n == *p || n.starts_with(&format!("{p}-")));
    if thinks {
        f.reasoning = fact(true, Basis::Name);
    }
    f
}

// ---------------------------------------------------------------------
// From the provider's own model details
// ---------------------------------------------------------------------

/// Mistral: `GET /v1/models/<id>` has `capabilities` with true/false flags.
pub(crate) fn from_mistral(v: &serde_json::Value) -> Facts {
    let mut f = Facts::default();
    let Some(caps) = v.get("capabilities").filter(|c| c.is_object()) else { return f };
    let flag = |name: &str| caps.get(name).and_then(|x| x.as_bool());
    let p = |b: bool| fact(b, Basis::Provider);
    if let Some(b) = flag("completion_chat") {
        f.chat = p(b);
    }
    if let Some(b) = flag("vision") {
        f.vision = p(b);
    }
    if let Some(b) = flag("function_calling") {
        f.tools = p(b);
    }
    if let Some(b) = flag("ocr") {
        f.ocr = p(b);
    }
    if let Some(b) = flag("audio") {
        f.audio_in = p(b);
    }
    if let Some(b) = flag("audio_transcription") {
        f.transcription = p(b);
    }
    f
}

/// Ollama: `POST /api/show` has `capabilities`, a list of words.
pub(crate) fn from_ollama(v: &serde_json::Value) -> Facts {
    let mut f = Facts::default();
    let Some(list) = v.get("capabilities").and_then(|c| c.as_array()) else { return f };
    let has = |w: &str| list.iter().any(|c| c.as_str() == Some(w));
    let p = |b: bool| fact(b, Basis::Provider);
    f.chat = p(has("completion"));
    f.vision = p(has("vision"));
    f.tools = p(has("tools"));
    f.reasoning = p(has("thinking"));
    if has("embedding") {
        f.embedding = p(true);
    }
    if has("audio") {
        f.audio_in = p(true);
    }
    f
}

/// OpenRouter: one entry of the model list, with its input and output kinds.
pub(crate) fn from_openrouter(m: &serde_json::Value) -> Facts {
    let mut f = Facts::default();
    let list = |path: &str| -> Vec<String> {
        m.pointer(path).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
    };
    let (input, output, params) = (list("/architecture/input_modalities"), list("/architecture/output_modalities"), list("/supported_parameters"));
    let p = |b: bool| fact(b, Basis::Provider);
    if !input.is_empty() {
        f.vision = p(input.iter().any(|x| x == "image"));
        f.audio_in = p(input.iter().any(|x| x == "audio"));
    }
    if !output.is_empty() {
        f.chat = p(output.iter().any(|x| x == "text"));
        f.image_out = p(output.iter().any(|x| x == "image"));
        f.speech_out = p(output.iter().any(|x| x == "audio"));
        if output.iter().any(|x| x == "embeddings") {
            f.embedding = p(true);
        }
    }
    if !params.is_empty() {
        f.tools = p(params.iter().any(|x| x == "tools"));
        f.reasoning = p(params.iter().any(|x| x == "reasoning" || x == "include_reasoning"));
    }
    f
}

/// Gemini: `GET /models/<id>` lists the methods it supports, and says whether it thinks.
pub(crate) fn from_gemini(v: &serde_json::Value) -> Facts {
    let mut f = Facts::default();
    if let Some(methods) = v.get("supportedGenerationMethods").and_then(|m| m.as_array()) {
        let has = |w: &str| methods.iter().any(|m| m.as_str() == Some(w));
        f.chat = fact(has("generateContent"), Basis::Provider);
        if has("embedContent") {
            f.embedding = fact(true, Basis::Provider);
        }
    }
    if let Some(t) = v.get("thinking").and_then(|t| t.as_bool()) {
        f.reasoning = fact(t, Basis::Provider);
    }
    f
}

/// Anthropic: `GET /v1/models/<id>` has `capabilities`, each with a `supported` flag.
pub(crate) fn from_anthropic(v: &serde_json::Value) -> Facts {
    let mut f = Facts::default();
    let Some(caps) = v.get("capabilities").filter(|c| c.is_object()) else { return f };
    let supported = |name: &str| caps.get(name).and_then(|c| c.get("supported")).and_then(|s| s.as_bool());
    if let Some(b) = supported("image_input") {
        f.vision = fact(b, Basis::Provider);
    }
    if let Some(b) = supported("thinking") {
        f.reasoning = fact(b, Basis::Provider);
    }
    f.chat = fact(true, Basis::Provider);
    f
}

fn http_json(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Option<serde_json::Value> {
    let mut response = request.header("User-Agent", "ScanMaster").call().ok()?;
    if !(200..300).contains(&response.status().as_u16()) {
        return None;
    }
    let mut body = String::new();
    std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body).ok()?;
    serde_json::from_str(&body).ok()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).http_status_as_error(false).build().into()
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// What the name says, with the provider's own details laid over it where the
/// provider has them (one quick request; nothing is lost if it fails).
pub(crate) fn lookup(provider: &str, cfg: &scanmaster_core::ai::AiProviderConfig) -> Facts {
    use scanmaster_core::ai::provider_keys as k;
    let model = cfg.model.trim();
    let key = cfg.api_key.as_deref().unwrap_or("").trim();
    let mut facts = from_name(model);
    let from_provider = match provider {
        k::MISTRAL if !key.is_empty() => {
            http_json(agent().get(format!("https://api.mistral.ai/v1/models/{}", encode(model))).header("Authorization", format!("Bearer {key}"))).map(|v| from_mistral(&v))
        }
        k::OLLAMA | k::OLLAMA_CLOUD => {
            let default = if provider == k::OLLAMA { "http://localhost:11434" } else { "https://ollama.com" };
            let base = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(default).trim_end_matches('/').to_string();
            let mut request = agent().post(format!("{base}/api/show")).header("Content-Type", "application/json").header("User-Agent", "ScanMaster");
            if !key.is_empty() {
                request = request.header("Authorization", format!("Bearer {key}"));
            }
            let body = serde_json::json!({ "model": model }).to_string();
            request.send(body).ok().filter(|r| (200..300).contains(&r.status().as_u16())).and_then(|mut r| {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut r.body_mut().as_reader(), &mut text).ok()?;
                serde_json::from_str::<serde_json::Value>(&text).ok()
            }).map(|v| from_ollama(&v))
        }
        k::OPENROUTER => http_json(agent().get("https://openrouter.ai/api/v1/models")).and_then(|v| {
            v.get("data")?.as_array()?.iter().find(|m| m.get("id").and_then(|i| i.as_str()) == Some(model)).map(from_openrouter)
        }),
        k::GEMINI if !key.is_empty() => {
            let name = model.strip_prefix("models/").unwrap_or(model);
            http_json(agent().get(format!("https://generativelanguage.googleapis.com/v1beta/models/{}?key={}", encode(name), encode(key)))).map(|v| from_gemini(&v))
        }
        k::ANTHROPIC if !key.is_empty() => http_json(
            agent().get(format!("https://api.anthropic.com/v1/models/{}", encode(model))).header("x-api-key", key).header("anthropic-version", "2023-06-01"),
        )
        .map(|v| from_anthropic(&v)),
        _ => None,
    };
    if let Some(p) = from_provider {
        facts.overlay(p);
    }
    facts
}

// ---------------------------------------------------------------------
// The report
// ---------------------------------------------------------------------

/// What the live requests showed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tested {
    /// The model answered the text question.
    pub answered: bool,
    /// The reply showed it thinking.
    pub thought: bool,
    /// `Some(true)`: it read the test picture; `Some(false)`: it took the picture but read it wrongly,
    /// or refused pictures; `None`: not tried.
    pub read_picture: Option<bool>,
}

fn basis_words(b: Basis) -> &'static str {
    match b {
        Basis::Tested => "tested",
        Basis::Provider => "the provider says so",
        Basis::Name => "judging by its name",
    }
}

/// "Reads the text (OCR)" -> "reads the text (OCR)": only the first letter changes.
fn lower_first(label: &str) -> String {
    let mut c = label.chars();
    c.next().map(|f| f.to_lowercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The report as lines: what the model can do, what it can't, what isn't known.
pub(crate) fn report(mut facts: Facts, tested: &Tested) -> Vec<String> {
    if tested.answered {
        facts.chat = fact(true, Basis::Tested);
    }
    if tested.thought {
        facts.reasoning = fact(true, Basis::Tested);
    }
    match tested.read_picture {
        Some(true) => {
            facts.vision = fact(true, Basis::Tested);
            facts.ocr = fact(true, Basis::Tested);
        }
        Some(false) => {
            facts.vision = fact(false, Basis::Tested);
        }
        None => {}
    }
    let rows: [(&str, &str, Option<Fact>); 10] = [
        ("chat", "Chats with text", facts.chat),
        ("reasoning", "Reasons (thinks before it answers)", facts.reasoning),
        ("vision", "Reads pictures", facts.vision),
        ("ocr", "Reads the text in pictures (OCR)", facts.ocr),
        ("tools", "Calls tools (function calling)", facts.tools),
        ("audio", "Listens to audio", facts.audio_in),
        ("speech", "Speaks (text to speech)", facts.speech_out),
        ("transcription", "Transcribes speech", facts.transcription),
        ("embedding", "Turns text into embeddings", facts.embedding),
        ("image", "Draws pictures", facts.image_out),
    ];
    let mut lines = vec!["What this model can do:".to_string()];
    let (mut no, mut unknown) = (Vec::new(), Vec::new());
    for (_, label, f) in rows {
        match f {
            Some(Fact { yes: true, basis }) => lines.push(format!("  Yes: {label} ({}).", basis_words(basis))),
            Some(Fact { yes: false, basis: Basis::Name }) => unknown.push(lower_first(label)),
            Some(Fact { yes: false, .. }) => no.push(lower_first(label)),
            None => unknown.push(lower_first(label)),
        }
    }
    if !no.is_empty() {
        lines.push(format!("  No: {}.", no.join("; ")));
    }
    if !unknown.is_empty() {
        lines.push(format!("  Not known: {}.", unknown.join("; ")));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn yes(f: Option<Fact>) -> bool {
        f.is_some_and(|f| f.yes)
    }

    #[test]
    fn a_name_says_what_kind_of_model_it_is() {
        let e = from_name("text-embedding-3-small");
        assert!(yes(e.embedding) && !yes(e.chat));
        let w = from_name("whisper-1");
        assert!(yes(w.transcription) && !yes(w.chat));
        let o = from_name("mistral-ocr-latest");
        assert!(yes(o.ocr) && !yes(o.chat));
        let g = from_name("gpt-4o-mini");
        assert!(yes(g.chat) && yes(g.vision) && g.reasoning.is_none());
        assert!(yes(from_name("o3-mini").reasoning));
        assert!(from_name("llama3.1:8b").reasoning.is_none());
    }

    #[test]
    fn mistral_details_are_read() {
        let v = json!({"capabilities": {"completion_chat": true, "vision": true, "function_calling": true, "ocr": false, "audio": false, "audio_transcription": false}});
        let f = from_mistral(&v);
        assert!(yes(f.chat) && yes(f.vision) && yes(f.tools));
        assert_eq!(f.ocr, Some(Fact { yes: false, basis: Basis::Provider }));
        assert!(from_mistral(&json!({})).chat.is_none());
    }

    #[test]
    fn ollama_openrouter_gemini_and_anthropic_details_are_read() {
        let o = from_ollama(&json!({"capabilities": ["completion", "vision", "tools", "thinking"]}));
        assert!(yes(o.chat) && yes(o.vision) && yes(o.tools) && yes(o.reasoning));
        let e = from_ollama(&json!({"capabilities": ["embedding"]}));
        assert!(!yes(e.chat) && yes(e.embedding));
        let r = from_openrouter(&json!({"architecture": {"input_modalities": ["text", "image"], "output_modalities": ["text"]}, "supported_parameters": ["tools", "reasoning"]}));
        assert!(yes(r.chat) && yes(r.vision) && yes(r.tools) && yes(r.reasoning) && !yes(r.image_out));
        let g = from_gemini(&json!({"supportedGenerationMethods": ["generateContent", "countTokens"], "thinking": true}));
        assert!(yes(g.chat) && yes(g.reasoning));
        let a = from_anthropic(&json!({"capabilities": {"image_input": {"supported": true}, "thinking": {"supported": false}}}));
        assert!(yes(a.vision) && !yes(a.reasoning) && a.reasoning.is_some());
    }

    #[test]
    fn a_reply_shows_thinking_in_any_of_the_ways_services_do() {
        assert!(reply_shows_thinking(r#"{"usage":{"completion_tokens_details":{"reasoning_tokens":33}},"choices":[{"message":{"content":"OK"}}]}"#));
        assert!(reply_shows_thinking(r#"{"choices":[{"message":{"content":[{"type":"thinking","thinking":[]},{"type":"text","text":"OK"}]}}]}"#));
        assert!(reply_shows_thinking(r#"{"message":{"role":"assistant","content":"OK","thinking":"hmm"}}"#));
        assert!(reply_shows_thinking(r#"{"choices":[{"message":{"content":"OK","reasoning_content":"hmm"}}]}"#));
        assert!(!reply_shows_thinking(r#"{"usage":{"completion_tokens_details":{"reasoning_tokens":0}},"choices":[{"message":{"content":"OK"}}]}"#));
        assert!(!reply_shows_thinking("not json"));
    }

    #[test]
    fn the_report_says_how_each_thing_is_known_and_what_is_not() {
        let facts = Facts { vision: fact(false, Basis::Provider), tools: fact(true, Basis::Provider), ..Default::default() };
        let lines = report(facts, &Tested { answered: true, thought: true, read_picture: None });
        let text = lines.join("\n");
        assert!(text.contains("Yes: Chats with text (tested)"), "{text}");
        assert!(text.contains("Yes: Reasons (thinks before it answers) (tested)"), "{text}");
        assert!(text.contains("Yes: Calls tools (function calling) (the provider says so)"), "{text}");
        assert!(text.contains("No: reads pictures"), "{text}");
        assert!(text.contains("Not known:"), "{text}");
    }

    #[test]
    fn reading_the_test_picture_proves_vision_and_ocr() {
        let lines = report(from_name("llama3.1:8b"), &Tested { answered: true, thought: false, read_picture: Some(true) });
        let text = lines.join("\n");
        assert!(text.contains("Yes: Reads pictures (tested)") && text.contains("Yes: Reads the text in pictures (OCR) (tested)"), "{text}");
        let refused = report(from_name("gpt-4o"), &Tested { answered: true, thought: false, read_picture: Some(false) }).join("\n");
        assert!(refused.contains("No: reads pictures"), "{refused}");
    }
}
