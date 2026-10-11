//! What each AI model can do - read pictures ("vision") and chat - so the
//! AI Tasks page can offer only models that suit a job: models that can see
//! for Image descriptions and OCR, chat models for proofreading, grammar and
//! the rest. Providers that say what a model can do (Ollama, OpenRouter,
//! Mistral) are asked; for the others the name is read (`guess`).

use std::collections::HashMap;

use scanmaster_core::ai::{provider_keys, AiProviderConfig};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Caps {
    /// Can be sent pictures.
    pub vision: bool,
    /// Can chat (not an embedding, speech, drawing or moderation model).
    pub chat: bool,
}

/// Models that cannot chat, by what their names say.
fn name_is_not_chat(n: &str) -> bool {
    const NOT_CHAT: &[&str] = &[
        "embed", "tts", "whisper", "transcribe", "dall-e", "gpt-image", "moderation", "realtime", "audio", "speech", "rerank", "imagen", "veo",
        "text-to-image", "-ocr", "ocr-", "ocr:", "aqa",
    ];
    NOT_CHAT.iter().any(|s| n.contains(s)) || n.ends_with("ocr") || n.starts_with("ocr")
}

/// What a model's name says it can do (used where the provider doesn't say).
pub(crate) fn guess(name: &str) -> Caps {
    let n = name.to_ascii_lowercase();
    let chat = !name_is_not_chat(&n);
    const SEES: &[&str] = &[
        "vision", "llava", "-vl", "vl:", "vl-", "vl/", "qwen2.5vl", "qwen3-vl", "gemma3", "gemma4", "moondream", "minicpm-v", "pixtral", "gpt-4o", "gpt-4.1",
        "gpt-4-turbo", "gpt-5", "o3", "o4-mini", "llama-4", "llama4", "gemini", "mistral-small", "mistral-medium", "mistral-large", "grok", "internvl",
        "paligemma", "molmo", "smolvlm", "ocr",
    ];
    let claude = n.contains("claude") && !n.contains("claude-2") && !n.contains("instant");
    let o1 = n == "o1" || n.starts_with("o1-") && !n.contains("mini");
    let vision = (SEES.iter().any(|s| n.contains(s)) || claude || o1) && !n.contains("embed");
    Caps { vision, chat }
}

/// Whether a model suits a job that needs pictures (`needs_vision`) or text.
pub(crate) fn suits(caps: Caps, needs_vision: bool) -> bool {
    if needs_vision { caps.vision } else { caps.chat }
}

fn encode(map: &HashMap<String, Caps>) -> String {
    let mut lines: Vec<String> = map
        .iter()
        .map(|(n, c)| format!("{n}\t{}{}", if c.vision { "v" } else { "" }, if c.chat { "c" } else { "" }))
        .collect();
    lines.sort();
    lines.join("\n")
}

pub(crate) fn decode(text: &str) -> HashMap<String, Caps> {
    text.lines()
        .filter_map(|l| {
            let (name, flags) = l.split_once('\t')?;
            Some((name.to_string(), Caps { vision: flags.contains('v'), chat: flags.contains('c') }))
        })
        .collect()
}

fn get_json(url: &str, auth: Option<(&str, String)>) -> Option<serde_json::Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", "ScanMaster");
    if let Some((header, value)) = auth {
        request = request.header(header, value);
    }
    let mut response = request.call().ok()?;
    if !(200..300).contains(&response.status().as_u16()) {
        return None;
    }
    let mut body = String::new();
    std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body).ok()?;
    serde_json::from_str(&body).ok()
}

/// Asks Ollama what each model can do (`/api/show`), several at a time.
fn ollama_caps(base: &str, key: &str, names: &[String]) -> HashMap<String, Caps> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let ask = |name: &str| -> Option<Caps> {
        let body = serde_json::json!({ "model": name }).to_string();
        let mut request = agent.post(format!("{base}/api/show")).header("Content-Type", "application/json").header("User-Agent", "ScanMaster");
        if !key.is_empty() {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let mut response = request.send(body).ok()?;
        if !(200..300).contains(&response.status().as_u16()) {
            return None;
        }
        let mut text = String::new();
        std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut text).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let caps: Vec<&str> = value.get("capabilities")?.as_array()?.iter().filter_map(|c| c.as_str()).collect();
        let named = guess(name);
        Some(Caps { vision: caps.contains(&"vision"), chat: caps.contains(&"completion") && named.chat })
    };
    let results = std::sync::Mutex::new(HashMap::new());
    for chunk in names.chunks(8) {
        std::thread::scope(|scope| {
            for name in chunk {
                let (ask, results) = (&ask, &results);
                scope.spawn(move || {
                    let caps = ask(name).unwrap_or_else(|| guess(name));
                    results.lock().unwrap().insert(name.clone(), caps);
                });
            }
        });
    }
    results.into_inner().unwrap()
}

/// What each of `names` can do, as the lines `decode` reads; for a provider
/// that does not say, from the names.
pub(crate) fn fetch(provider: &str, cfg: &AiProviderConfig, names: &[String]) -> String {
    let key = cfg.api_key.as_deref().unwrap_or("").trim().to_string();
    let mut map: HashMap<String, Caps> = names.iter().map(|n| (n.clone(), guess(n))).collect();
    match provider {
        provider_keys::OLLAMA | provider_keys::OLLAMA_CLOUD => {
            let default = if provider == provider_keys::OLLAMA { "http://localhost:11434" } else { "https://ollama.com" };
            let base = cfg.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(default).trim_end_matches('/').to_string();
            map.extend(ollama_caps(&base, &key, names));
        }
        provider_keys::OPENROUTER => {
            if let Some(v) = get_json("https://openrouter.ai/api/v1/models", None) {
                for m in v.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
                    let Some(id) = m.get("id").and_then(|i| i.as_str()) else { continue };
                    let arch = m.get("architecture");
                    let has = |field: &str, what: &str| {
                        arch.and_then(|a| a.get(field)).and_then(|f| f.as_array()).is_some_and(|f| f.iter().any(|x| x.as_str() == Some(what)))
                    };
                    map.insert(id.to_string(), Caps { vision: has("input_modalities", "image"), chat: has("output_modalities", "text") && !name_is_not_chat(&id.to_ascii_lowercase()) });
                }
            }
        }
        provider_keys::MISTRAL if !key.is_empty() => {
            if let Some(v) = get_json("https://api.mistral.ai/v1/models", Some(("Authorization", format!("Bearer {key}")))) {
                for m in v.get("data").and_then(|d| d.as_array()).into_iter().flatten() {
                    let Some(id) = m.get("id").and_then(|i| i.as_str()) else { continue };
                    let cap = |f: &str| m.get("capabilities").and_then(|c| c.get(f)).and_then(|x| x.as_bool());
                    if let (Some(vision), Some(chat)) = (cap("vision"), cap("completion_chat")) {
                        map.insert(id.to_string(), Caps { vision, chat });
                    }
                }
            }
        }
        _ => {}
    }
    map.retain(|n, _| names.contains(n));
    encode(&map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_what_a_model_can_do() {
        assert_eq!(guess("llama3.2-vision:11b"), Caps { vision: true, chat: true });
        assert_eq!(guess("qwen2.5vl:7b"), Caps { vision: true, chat: true });
        assert_eq!(guess("gpt-4o-mini"), Caps { vision: true, chat: true });
        assert_eq!(guess("claude-sonnet-5-5"), Caps { vision: true, chat: true });
        assert_eq!(guess("llama3.1:8b"), Caps { vision: false, chat: true });
        assert_eq!(guess("qwen2.5-coder:14b"), Caps { vision: false, chat: true });
        assert_eq!(guess("nomic-embed-text:latest"), Caps { vision: false, chat: false });
        assert!(!guess("text-embedding-3-small").chat);
        assert!(!guess("deepseek-ocr:latest").chat, "OCR-only models are not for proofreading");
        assert!(guess("deepseek-ocr:latest").vision);
        assert!(!guess("claude-2.1").vision);
    }

    #[test]
    fn jobs_pick_their_kind_of_model() {
        let sees = Caps { vision: true, chat: true };
        let text = Caps { vision: false, chat: true };
        assert!(suits(sees, true) && !suits(text, true));
        assert!(suits(text, false) && suits(sees, false));
        assert!(!suits(Caps { vision: false, chat: false }, false));
    }

    #[test]
    fn capabilities_round_trip() {
        let mut m = HashMap::new();
        m.insert("a".to_string(), Caps { vision: true, chat: true });
        m.insert("b".to_string(), Caps { vision: false, chat: true });
        assert_eq!(decode(&encode(&m)), m);
    }

    /// Against the Ollama on this computer: `cargo test -p scanmaster-app ollama_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ollama_live() {
        let cfg = AiProviderConfig { api_key: None, base_url: None, model: String::new() };
        let names: Vec<String> = crate::ai_providers::get("ollama").unwrap().list_models(&cfg).unwrap();
        let lines = fetch("ollama", &cfg, &names);
        let map = decode(&lines);
        for n in &names {
            println!("{n}: {:?}", map[n]);
        }
        assert!(map["llama3.2-vision:11b"].vision);
        assert!(!map["llama3.1:8b"].vision && map["llama3.1:8b"].chat);
        assert!(!map["nomic-embed-text:latest"].chat);
    }
}
