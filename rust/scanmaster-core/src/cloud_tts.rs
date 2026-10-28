//! Cloud text-to-speech providers: what is saved for each one, the web
//! requests each service takes and the audio it sends back. Nothing here
//! touches the network - the app sends the requests (`cloud_tts` in
//! `scanmaster-app`) - so every provider's wire format is tested here.
//!
//! A provider's engine name in speech profiles is `cloud:<id>`; its voice is
//! the service's own voice id.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    OpenAi,
    OpenAiCompatible,
    ElevenLabs,
    Azure,
    Google,
    Deepgram,
    Mistral,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::OpenAi, Kind::OpenAiCompatible, Kind::ElevenLabs, Kind::Azure, Kind::Google, Kind::Deepgram, Kind::Mistral];

    pub fn label(self) -> &'static str {
        match self {
            Kind::OpenAi => "OpenAI",
            Kind::OpenAiCompatible => "OpenAI-compatible server",
            Kind::ElevenLabs => "ElevenLabs",
            Kind::Azure => "Microsoft Azure Speech",
            Kind::Google => "Google Cloud Text-to-Speech",
            Kind::Deepgram => "Deepgram Aura",
            Kind::Mistral => "Mistral Voxtral",
        }
    }

    /// The label of the address box in the add/edit window.
    pub fn endpoint_label(self) -> &'static str {
        match self {
            Kind::OpenAiCompatible => "&Server address (for example http://localhost:8880/v1):",
            Kind::Azure => "&Region (for example eastus):",
            _ => "&Server address (leave empty for the service's own):",
        }
    }

    pub fn needs_endpoint(self) -> bool {
        matches!(self, Kind::OpenAiCompatible | Kind::Azure)
    }

    pub fn needs_key(self) -> bool {
        self != Kind::OpenAiCompatible
    }

    /// Whether the service has a model to choose.
    pub fn has_models(self) -> bool {
        matches!(self, Kind::OpenAi | Kind::OpenAiCompatible | Kind::ElevenLabs | Kind::Mistral)
    }

    /// Whether the voices are typed in (the service has no list to ask for).
    pub fn voices_typed(self) -> bool {
        self == Kind::OpenAiCompatible
    }

    pub fn models(self) -> &'static [&'static str] {
        match self {
            Kind::OpenAi => &["gpt-4o-mini-tts", "tts-1-hd", "tts-1"],
            Kind::OpenAiCompatible => &["tts-1", "kokoro", "tts-1-hd"],
            Kind::Mistral => &["voxtral-mini-tts-3-0", "voxtral-mini-tts-2603"],
            Kind::ElevenLabs => &["eleven_multilingual_v2", "eleven_flash_v2_5", "eleven_turbo_v2_5", "eleven_v3"],
            _ => &[],
        }
    }

    pub fn default_model(self) -> &'static str {
        self.models().first().copied().unwrap_or("")
    }

    /// The longest text one request takes, in bytes (longer text is sent in pieces).
    pub fn max_bytes(self) -> usize {
        match self {
            Kind::OpenAi | Kind::OpenAiCompatible | Kind::Google => 4000,
            Kind::ElevenLabs => 4500,
            Kind::Azure => 3000,
            Kind::Deepgram => 1800,
            Kind::Mistral => 1500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudVoice {
    pub id: String,
    pub name: String,
    /// BCP 47 tag (`en-US`), or empty when the service doesn't say.
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub gender: String,
}

impl CloudVoice {
    fn new(id: &str, name: &str, language: &str, gender: &str) -> Self {
        Self { id: id.into(), name: name.into(), language: language.into(), gender: gender.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudProvider {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Server address, or the region for Azure; empty = the service's own.
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub voices: Vec<CloudVoice>,
}

pub const ENGINE_PREFIX: &str = "cloud:";

impl CloudProvider {
    /// The engine name speech profiles and settings use for this provider.
    pub fn engine(&self) -> String {
        format!("{ENGINE_PREFIX}{}", self.id)
    }

    fn base(&self) -> String {
        let e = self.endpoint.trim().trim_end_matches('/');
        match self.kind {
            Kind::OpenAi if e.is_empty() => "https://api.openai.com/v1".into(),
            Kind::ElevenLabs if e.is_empty() => "https://api.elevenlabs.io".into(),
            Kind::Google if e.is_empty() => "https://texttospeech.googleapis.com".into(),
            Kind::Deepgram if e.is_empty() => "https://api.deepgram.com".into(),
            Kind::Mistral if e.is_empty() => "https://api.mistral.ai/v1".into(),
            Kind::Azure if !e.starts_with("http") => format!("https://{e}.tts.speech.microsoft.com"),
            _ => e.to_string(),
        }
    }

    fn model_or_default(&self) -> String {
        let m = self.model.trim();
        if m.is_empty() { self.kind.default_model().to_string() } else { m.to_string() }
    }

    /// What is wrong with this provider's settings, if anything.
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("Give the provider a name.".into());
        }
        if self.kind.needs_key() && self.api_key.trim().is_empty() {
            return Err(format!("{} needs an API key.", self.kind.label()));
        }
        let e = self.endpoint.trim();
        if self.kind.needs_endpoint() && e.is_empty() {
            return Err(if self.kind == Kind::Azure { "Give the Azure region, for example eastus." } else { "Give the address of the server." }.into());
        }
        if self.kind == Kind::Azure && !e.starts_with("http") {
            if !e.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err("The Azure region is a short name such as eastus or westeurope.".into());
            }
            return Ok(());
        }
        if !e.is_empty() {
            if !(e.starts_with("https://") || e.starts_with("http://")) || e.len() < 10 || e.contains(char::is_whitespace) {
                return Err("The address must start with http:// or https://.".into());
            }
            if e.starts_with("http://") && !self.api_key.trim().is_empty() && !is_local_address(e) {
                return Err("The API key would be sent without protection to an http:// address. Use an https:// address.".into());
            }
        }
        Ok(())
    }

    /// The voices to offer: those saved, else the service's built-in list.
    pub fn voices_or_builtin(&self) -> Vec<CloudVoice> {
        if self.voices.is_empty() { builtin_voices(self.kind) } else { self.voices.clone() }
    }
}

/// Whether an `http://` address is this computer or the local network (where
/// a key doesn't cross the internet).
fn is_local_address(url: &str) -> bool {
    let host = url.trim_start_matches("http://").split(['/', ':']).next().unwrap_or("").to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".local") || host == "[::1]" || host.starts_with("127.") || host.starts_with("10.") || host.starts_with("192.168.") {
        return true;
    }
    if let Some(rest) = host.strip_prefix("172.") {
        return rest.split('.').next().and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (16..=31).contains(&n));
    }
    false
}

/// A new, unused provider id.
pub fn new_id(existing: &[CloudProvider]) -> String {
    let mut n = 1;
    loop {
        let id = format!("c{n}");
        if !existing.iter().any(|p| p.id == id) {
            return id;
        }
        n += 1;
    }
}

pub fn providers_from_json(json: &str) -> Vec<CloudProvider> {
    serde_json::from_str(json).unwrap_or_default()
}

pub fn providers_to_json(providers: &[CloudProvider]) -> String {
    serde_json::to_string(providers).unwrap_or_else(|_| "[]".into())
}

/// The provider id in an engine name (`cloud:c2` -> `c2`).
pub fn provider_id_of_engine(engine: &str) -> Option<&str> {
    engine.strip_prefix(ENGINE_PREFIX).filter(|id| !id.is_empty())
}

// ── Voices ───────────────────────────────────────────────────────────

pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    fn get(url: String, headers: Vec<(String, String)>) -> Self {
        Self { method: "GET", url, headers, body: Vec::new() }
    }
}

fn header(name: &str, value: impl Into<String>) -> (String, String) {
    (name.to_string(), value.into())
}

fn bearer(p: &CloudProvider) -> Vec<(String, String)> {
    let key = p.api_key.trim();
    if key.is_empty() { Vec::new() } else { vec![header("Authorization", format!("Bearer {key}"))] }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The request that lists the service's voices; `None` when it has no such
/// list (its voices are built in, or typed).
pub fn voices_request(p: &CloudProvider) -> Option<HttpRequest> {
    voices_request_at(p, 0)
}

/// How many voices Mistral is asked for at a time.
pub const MISTRAL_VOICES_PER_PAGE: usize = 100;

/// `voices_request` for the page of a long list that starts at `offset`
/// (only Mistral lists its voices in pages).
pub fn voices_request_at(p: &CloudProvider, offset: usize) -> Option<HttpRequest> {
    let base = p.base();
    match p.kind {
        Kind::OpenAi | Kind::Deepgram => None,
        Kind::Mistral => Some(HttpRequest::get(format!("{base}/audio/voices?limit={MISTRAL_VOICES_PER_PAGE}&offset={offset}"), bearer(p))),
        Kind::OpenAiCompatible => Some(HttpRequest::get(format!("{base}/audio/voices"), bearer(p))),
        Kind::ElevenLabs => Some(HttpRequest::get(format!("{base}/v1/voices"), vec![header("xi-api-key", p.api_key.trim())])),
        Kind::Azure => Some(HttpRequest::get(format!("{base}/cognitiveservices/voices/list"), vec![header("Ocp-Apim-Subscription-Key", p.api_key.trim())])),
        Kind::Google => Some(HttpRequest::get(format!("{base}/v1/voices?key={}", percent_encode(p.api_key.trim())), Vec::new())),
    }
}

/// The voices of a service that has no list to ask for.
pub fn builtin_voices(kind: Kind) -> Vec<CloudVoice> {
    match kind {
        Kind::OpenAi | Kind::OpenAiCompatible => ["alloy", "ash", "ballad", "cedar", "coral", "echo", "fable", "marin", "nova", "onyx", "sage", "shimmer", "verse"]
            .iter()
            .map(|v| CloudVoice::new(v, &capitalise(v), "", ""))
            .collect(),
        Kind::Deepgram => [
            ("aura-2-thalia-en", "Thalia (Aura 2)", "F"), ("aura-2-andromeda-en", "Andromeda (Aura 2)", "F"), ("aura-2-helena-en", "Helena (Aura 2)", "F"),
            ("aura-2-apollo-en", "Apollo (Aura 2)", "M"), ("aura-2-arcas-en", "Arcas (Aura 2)", "M"), ("aura-2-aries-en", "Aries (Aura 2)", "M"),
            ("aura-asteria-en", "Asteria", "F"), ("aura-luna-en", "Luna", "F"), ("aura-stella-en", "Stella", "F"), ("aura-athena-en", "Athena", "F"), ("aura-hera-en", "Hera", "F"),
            ("aura-orion-en", "Orion", "M"), ("aura-arcas-en", "Arcas", "M"), ("aura-perseus-en", "Perseus", "M"), ("aura-angus-en", "Angus", "M"), ("aura-orpheus-en", "Orpheus", "M"),
            ("aura-helios-en", "Helios", "M"), ("aura-zeus-en", "Zeus", "M"),
        ]
        .iter()
        .map(|(id, name, g)| CloudVoice::new(id, name, "en", if *g == "F" { "Female" } else { "Male" }))
        .collect(),
        Kind::Mistral => [
            ("voice_478", "Sheila", "en-US"),
            ("voice_447", "Margaret", "en-US"),
            ("voice_485", "Rob", "en-US"),
            ("voice_3150", "James", "en-US"),
            ("voice_1787", "Mary", "en-GB"),
            ("voice_1786", "Sky", "en-GB"),
            ("voice_1788", "David", "en-GB"),
            ("voice_590", "Harriet", "en-GB"),
            ("voice_591", "Fred", "en-GB"),
            ("voice_3149", "Hugo", "en-GB"),
            ("voice_3147", "Howard", "en-GB"),
            ("voice_592", "Marie", "fr-FR"),
            ("voice_3137", "Manon", "fr-FR"),
            ("voice_589", "Lea", "fr-FR"),
            ("voice_3141", "Camille", "fr-FR"),
            ("voice_483", "Elena", "es-ES"),
            ("voice_481", "Heidi", "de-DE"),
            ("voice_482", "Lorenzo", "it-IT"),
            ("voice_480", "Gabriela", "pt-PT"),
            ("voice_479", "Maryam", "ar"),
            ("voice_3143", "Jordi", "ca-ES"),
            ("voice_3139", "Ananya", "hi-IN"),
            ("voice_3153", "Himanshu", "hi-IN"),
            ("voice_3146", "Olivia", "hu-HU"),
            ("voice_3133", "Haruto", "ja-JP"),
            ("voice_3136", "Sung", "ko-KR"),
            ("voice_3135", "Jin", "ko-KR"),
            ("voice_3145", "Lotte", "nl-NL"),
            ("voice_3134", "Lars", "nb-NO"),
            ("voice_3154", "Leon", "pl-PL"),
            ("voice_3155", "Irina", "ro-RO"),
            ("voice_3132", "Tatiana", "ru-RU"),
            ("voice_3138", "Oran", "tr-TR"),
            ("voice_3140", "Taras", "uk-UA"),
            ("voice_3144", "Huong", "vi-VN"),
            ("voice_3142", "Mei", "zh-CN"),
            ("en_paul_neutral", "Paul (Voxtral 2)", "en-US"),
            ("gb_jane_neutral", "Jane (Voxtral 2)", "en-GB"),
            ("gb_oliver_neutral", "Oliver (Voxtral 2)", "en-GB"),
            ("fr_marie_neutral", "Marie (Voxtral 2)", "fr-FR"),
        ]
        .iter()
        .map(|(id, name, lang)| CloudVoice::new(id, name, lang, ""))
        .collect(),
        _ => Vec::new(),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn text_of(v: &serde_json::Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn title_gender(g: &str) -> String {
    capitalise(&g.to_lowercase())
}

/// For Mistral's paged voice list: how many voices one answer holds and how
/// many the service says there are in all.
pub fn mistral_page_counts(body: &[u8]) -> (usize, Option<usize>) {
    let json: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::Value::Null);
    let count = json.get("items").or_else(|| json.get("data")).and_then(|l| l.as_array()).map_or(0, |l| l.len());
    let total = json.get("total").and_then(|t| t.as_u64()).map(|t| t as usize);
    (count, total)
}

/// The voices in a service's answer to `voices_request`, sorted by language
/// and name.
pub fn parse_voices(kind: Kind, body: &[u8]) -> Result<Vec<CloudVoice>, String> {
    let json: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("The answer was not understood ({e})."))?;
    let mut voices: Vec<CloudVoice> = match kind {
        Kind::ElevenLabs => json
            .get("voices")
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|v| {
                        let id = text_of(v, "voice_id");
                        let name = text_of(v, "name");
                        if id.is_empty() {
                            return None;
                        }
                        let labels = v.get("labels");
                        let label = |k: &str| labels.map(|l| text_of(l, k)).unwrap_or_default();
                        let language = v
                            .get("verified_languages")
                            .and_then(|l| l.as_array())
                            .and_then(|l| l.first())
                            .map(|l| text_of(l, "locale"))
                            .filter(|l| !l.is_empty())
                            .unwrap_or_else(|| label("language"));
                        Some(CloudVoice { id, name: if name.is_empty() { "Voice".into() } else { name }, language, gender: title_gender(&label("gender")) })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Kind::Azure => json
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|v| {
                        let id = text_of(v, "ShortName");
                        if id.is_empty() {
                            return None;
                        }
                        let display = text_of(v, "DisplayName");
                        Some(CloudVoice { name: if display.is_empty() { id.clone() } else { display }, id, language: text_of(v, "Locale"), gender: title_gender(&text_of(v, "Gender")) })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Kind::Google => json
            .get("voices")
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|v| {
                        let id = text_of(v, "name");
                        if id.is_empty() {
                            return None;
                        }
                        let language = v.get("languageCodes").and_then(|l| l.as_array()).and_then(|l| l.first()).and_then(|l| l.as_str()).unwrap_or("").to_string();
                        Some(CloudVoice { name: id.clone(), id, language, gender: title_gender(&text_of(v, "ssmlGender")) })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        // Kokoro-FastAPI answers {"voices": ["af_bella", ...]}; others
        // {"voices": [{"id"|"name"|"voice_id": ...}]} or {"data": [...]}.
        Kind::OpenAiCompatible => {
            let list = json.get("voices").or_else(|| json.get("data")).unwrap_or(&json).as_array().cloned().unwrap_or_default();
            list.iter()
                .filter_map(|v| {
                    let id = match v.as_str() {
                        Some(s) => s.trim().to_string(),
                        None => ["id", "voice_id", "name"].iter().map(|k| text_of(v, k)).find(|s| !s.is_empty()).unwrap_or_default(),
                    };
                    (!id.is_empty()).then(|| CloudVoice::new(&id, &id, "", ""))
                })
                .collect()
        }
        // {"data": [{"id", "slug", "name", "languages": ["fr"], "gender"}]}; a voice is used by its slug when it has one.
        Kind::Mistral => {
            let list = json.get("data").or_else(|| json.get("items")).or_else(|| json.get("voices")).unwrap_or(&json).as_array().cloned().unwrap_or_default();
            let found: Vec<CloudVoice> = list
                .iter()
                .filter_map(|v| {
                    let slug = text_of(v, "slug");
                    let id = if slug.is_empty() { text_of(v, "id") } else { slug };
                    if id.is_empty() {
                        return None;
                    }
                    let name = text_of(v, "name");
                    let language = v.get("languages").and_then(|l| l.as_array()).and_then(|l| l.first()).and_then(|l| l.as_str()).unwrap_or("").to_string();
                    Some(CloudVoice { name: if name.is_empty() { id.clone() } else { name }, id, language, gender: title_gender(&text_of(v, "gender")) })
                })
                .collect();
            // An answer in a shape not understood still leaves the documented voices.
            if found.is_empty() { builtin_voices(kind) } else { found }
        }
        Kind::OpenAi | Kind::Deepgram => builtin_voices(kind),
    };
    if voices.is_empty() {
        return Err("The service listed no voices.".into());
    }
    voices.sort_by(|a, b| (a.language.to_lowercase(), a.name.to_lowercase()).cmp(&(b.language.to_lowercase(), b.name.to_lowercase())));
    voices.dedup_by(|a, b| a.id == b.id);
    Ok(voices)
}

/// Voices typed in one box, separated by commas or lines.
pub fn voices_from_text(text: &str) -> Vec<CloudVoice> {
    text.split([',', '\n', '\r', ';'])
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| CloudVoice::new(v, v, "", ""))
        .collect()
}

pub fn voices_to_text(voices: &[CloudVoice]) -> String {
    voices.iter().map(|v| v.id.as_str()).collect::<Vec<_>>().join(", ")
}

// ── Speaking ─────────────────────────────────────────────────────────

/// A reading speed from the app's rate (-10..10, 0 = normal): 10% a step.
fn speed_for(rate: i32, min: f64, max: f64) -> f64 {
    (1.0 + rate as f64 * 0.1).clamp(min, max)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// `en-US-Neural2-A` -> `en-US`.
fn language_of_voice_id(voice: &str) -> String {
    let mut parts = voice.split('-');
    match (parts.next(), parts.next()) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => format!("{a}-{b}"),
        _ => "en-US".into(),
    }
}

/// The request that speaks `text` in `voice` at the app's `rate`.
pub fn synth_request(p: &CloudProvider, voice: &str, text: &str, rate: i32) -> Result<HttpRequest, String> {
    let base = p.base();
    let json_headers = |mut h: Vec<(String, String)>| {
        h.push(header("Content-Type", "application/json"));
        h
    };
    let to_body = |v: serde_json::Value| v.to_string().into_bytes();
    Ok(match p.kind {
        Kind::OpenAi | Kind::OpenAiCompatible => {
            let model = p.model_or_default();
            let mut body = serde_json::json!({ "model": model, "input": text, "voice": voice, "response_format": "wav" });
            // gpt-4o-mini-tts has no speed setting.
            if rate != 0 && !model.starts_with("gpt-4o") {
                body["speed"] = serde_json::json!(speed_for(rate, 0.25, 4.0));
            }
            HttpRequest { method: "POST", url: format!("{base}/audio/speech"), headers: json_headers(bearer(p)), body: to_body(body) }
        }
        Kind::ElevenLabs => {
            let mut body = serde_json::json!({ "text": text, "model_id": p.model_or_default() });
            if rate != 0 {
                body["voice_settings"] = serde_json::json!({ "speed": speed_for(rate, 0.7, 1.2) });
            }
            HttpRequest {
                method: "POST",
                url: format!("{base}/v1/text-to-speech/{}?output_format=pcm_24000", percent_encode(voice)),
                headers: json_headers(vec![header("xi-api-key", p.api_key.trim())]),
                body: to_body(body),
            }
        }
        Kind::Azure => {
            let percent = (rate * 10).clamp(-50, 100);
            let ssml = format!(
                "<speak version='1.0' xml:lang='{lang}' xmlns='http://www.w3.org/2001/10/synthesis'><voice name='{voice}'><prosody rate='{percent:+}%'>{text}</prosody></voice></speak>",
                lang = language_of_voice_id(voice),
                voice = xml_escape(voice),
                text = xml_escape(text),
            );
            HttpRequest {
                method: "POST",
                url: format!("{base}/cognitiveservices/v1"),
                headers: vec![
                    header("Ocp-Apim-Subscription-Key", p.api_key.trim()),
                    header("Content-Type", "application/ssml+xml"),
                    header("X-Microsoft-OutputFormat", "riff-24khz-16bit-mono-pcm"),
                ],
                body: ssml.into_bytes(),
            }
        }
        Kind::Google => {
            let body = serde_json::json!({
                "input": { "text": text },
                "voice": { "languageCode": language_of_voice_id(voice), "name": voice },
                "audioConfig": { "audioEncoding": "LINEAR16", "sampleRateHertz": 24000, "speakingRate": speed_for(rate, 0.25, 4.0) },
            });
            HttpRequest { method: "POST", url: format!("{base}/v1/text:synthesize?key={}", percent_encode(p.api_key.trim())), headers: json_headers(Vec::new()), body: to_body(body) }
        }
        Kind::Mistral => {
            if voice.is_empty() {
                return Err("No voice is chosen.".into());
            }
            // There is no speed setting; the audio comes back as base64 in `audio_data`.
            let body = serde_json::json!({ "model": p.model_or_default(), "input": text, "voice_id": voice, "response_format": "wav" });
            HttpRequest { method: "POST", url: format!("{base}/audio/speech"), headers: json_headers(bearer(p)), body: to_body(body) }
        }
        Kind::Deepgram => {
            if voice.is_empty() {
                return Err("No voice is chosen.".into());
            }
            HttpRequest {
                method: "POST",
                url: format!("{base}/v1/speak?model={}&encoding=linear16&sample_rate=24000&container=wav", percent_encode(voice)),
                headers: json_headers(vec![header("Authorization", format!("Token {}", p.api_key.trim()))]),
                body: to_body(serde_json::json!({ "text": text })),
            }
        }
    })
}

/// Mono samples and sample rate from a service's answer to `synth_request`.
pub fn parse_audio(kind: Kind, body: &[u8]) -> Result<(Vec<f32>, u32), String> {
    match kind {
        // Raw 16-bit little-endian samples at 24 kHz (`pcm_24000`).
        Kind::ElevenLabs => {
            if body.len() < 2 {
                return Err("The service sent no audio.".into());
            }
            Ok((body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect(), 24000))
        }
        // JSON with the WAV in base64.
        Kind::Google | Kind::Mistral => {
            let json: serde_json::Value = serde_json::from_slice(body).map_err(|e| format!("The answer was not understood ({e})."))?;
            let b64 = json.get("audioContent").or_else(|| json.get("audio_data")).and_then(|a| a.as_str()).ok_or("The service sent no audio.")?;
            let wav = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| format!("The audio could not be decoded ({e})."))?;
            let audio = crate::audio_export::read_wav(&wav)?;
            Ok((audio.samples, audio.sample_rate))
        }
        _ => {
            let audio = crate::audio_export::read_wav(body)?;
            Ok((audio.samples, audio.sample_rate))
        }
    }
}

/// The message in a service's error answer, or a short piece of the answer.
pub fn error_message(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
        let candidates = [
            json.pointer("/error/message"),
            json.pointer("/detail/message"),
            json.pointer("/detail"),
            json.pointer("/err_msg"),
            json.pointer("/message"),
            json.pointer("/error"),
        ];
        if let Some(m) = candidates.into_iter().flatten().find_map(|v| v.as_str().filter(|s| !s.is_empty())) {
            return m.to_string();
        }
    }
    let trimmed = text.trim();
    if trimmed.chars().count() <= 200 { trimmed.to_string() } else { format!("{}…", trimmed.chars().take(200).collect::<String>()) }
}

/// `text` as it should be sent to a voice service: quotation marks and markup symbols are
/// dropped, because the services read them aloud ("quote", "asterisk"). A quotation mark
/// becomes a space, so the words either side stay apart; apostrophes in words are kept.
pub fn speakable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '‹' | '›' | '「' | '」' | '『' | '』' | '〝' | '〞' | '＂' | '⟪' | '⟫' | '⟦' | '⟧' | '《' | '》' | '〈' | '〉' | '❝' | '❞' | '❮' | '❯' => out.push(' '),
            '*' | '_' | '~' | '`' | '^' | '|' | '\\' | '#' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// The longest sentence sent to a service, in bytes.
pub const SENTENCE_CAP: usize = 300;

/// `sentence` as itself when short enough, else in parts of at most `cap` bytes cut after a comma,
/// semicolon or colon where possible (else between words), each ending in a full stop so the service
/// sees separate sentences.
fn break_long_sentence(sentence: &str, cap: usize) -> Vec<String> {
    if sentence.len() <= cap {
        return vec![sentence.to_string()];
    }
    let mut parts = Vec::new();
    let mut rest = sentence.trim();
    while rest.len() > cap {
        let mut limit = cap - 2; // room for the full stop and space added
        while !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        let head = &rest[..limit];
        let cut = head
            .rfind([',', ';', ':', '，', '、', '；', '：'])
            .map(|i| i + head[i..].chars().next().map_or(1, char::len_utf8))
            .filter(|&i| i > cap / 3)
            .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i > 0))
            .unwrap_or(limit);
        let part = rest[..cut].trim_end_matches(|c: char| c.is_whitespace() || ",;:，、；：".contains(c));
        if !part.is_empty() {
            parts.push(format!("{part}. "));
        }
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest.to_string());
    }
    parts
}

/// `text` in pieces of at most `max_bytes`, cut at sentence ends where
/// possible (else between words, else anywhere).
pub fn split_text(text: &str, max_bytes: usize) -> Vec<String> {
    split_text_with(text, max_bytes, SENTENCE_CAP)
}

/// `split_text` with its own longest sentence, in bytes (shorter when a service still refuses one).
pub fn split_text_with(text: &str, max_bytes: usize, sentence_cap: usize) -> Vec<String> {
    let max_bytes = max_bytes.max(16);
    let mut pieces = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, pieces: &mut Vec<String>| {
        if !current.trim().is_empty() {
            pieces.push(std::mem::take(current).trim().to_string());
        }
        current.clear();
    };
    let mut sentences: Vec<&str> = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        // A line break always ends a sentence (verse, headings and lists have no full stops).
        let ends_sentence = matches!(c, '\n' | '\r')
            || (matches!(c, '.' | '!' | '?' | '。' | '！' | '？') && bytes.get(end).is_none_or(|b| b.is_ascii_whitespace() || !b.is_ascii()));
        if ends_sentence {
            sentences.push(&text[start..end]);
            start = end;
        }
    }
    if start < text.len() {
        sentences.push(&text[start..]);
    }
    // Some services (Google) refuse a sentence of more than about 500 characters.
    let sentences: Vec<String> = sentences.into_iter().flat_map(|s| break_long_sentence(s, sentence_cap.max(16))).collect();
    for sentence in sentences.iter().map(String::as_str) {
        if sentence.len() > max_bytes {
            flush(&mut current, &mut pieces);
            let mut rest = sentence;
            while rest.len() > max_bytes {
                let mut cut = max_bytes;
                while !rest.is_char_boundary(cut) {
                    cut -= 1;
                }
                let cut = rest[..cut].rfind(char::is_whitespace).filter(|&w| w > 0).unwrap_or(cut);
                pieces.push(rest[..cut].trim().to_string());
                rest = rest[cut..].trim_start();
            }
            current.push_str(rest);
        } else if current.len() + sentence.len() > max_bytes {
            flush(&mut current, &mut pieces);
            current.push_str(sentence);
        } else {
            current.push_str(sentence);
        }
    }
    flush(&mut current, &mut pieces);
    pieces.retain(|p| !p.is_empty());
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(kind: Kind) -> CloudProvider {
        CloudProvider { id: "c1".into(), kind, name: "Test".into(), endpoint: String::new(), model: String::new(), api_key: "KEY123".into(), voices: Vec::new() }
    }

    fn body_json(r: &HttpRequest) -> serde_json::Value {
        serde_json::from_slice(&r.body).unwrap()
    }

    fn has_header(r: &HttpRequest, name: &str, value: &str) -> bool {
        r.headers.iter().any(|(n, v)| n == name && v == value)
    }

    #[test]
    fn openai_asks_for_wav_with_the_model_and_voice() {
        let r = synth_request(&provider(Kind::OpenAi), "nova", "Hello", 0).unwrap();
        assert_eq!(r.url, "https://api.openai.com/v1/audio/speech");
        assert!(has_header(&r, "Authorization", "Bearer KEY123"));
        let b = body_json(&r);
        assert_eq!((b["model"].as_str(), b["voice"].as_str(), b["input"].as_str(), b["response_format"].as_str()), (Some("gpt-4o-mini-tts"), Some("nova"), Some("Hello"), Some("wav")));
        assert!(b.get("speed").is_none(), "normal speed is not sent");
    }

    #[test]
    fn openai_speed_follows_the_rate_except_for_gpt_4o_models() {
        let mut p = provider(Kind::OpenAi);
        p.model = "tts-1".into();
        assert_eq!(body_json(&synth_request(&p, "nova", "x", 5).unwrap())["speed"].as_f64(), Some(1.5));
        assert_eq!(body_json(&synth_request(&p, "nova", "x", -10).unwrap())["speed"].as_f64(), Some(0.25));
        p.model = "gpt-4o-mini-tts".into();
        assert!(body_json(&synth_request(&p, "nova", "x", 5).unwrap()).get("speed").is_none());
    }

    #[test]
    fn a_compatible_server_uses_its_own_address_and_needs_no_key() {
        let mut p = provider(Kind::OpenAiCompatible);
        p.api_key.clear();
        p.endpoint = "http://localhost:8880/v1/".into();
        assert!(p.check().is_ok());
        let r = synth_request(&p, "af_bella", "Hi", 0).unwrap();
        assert_eq!(r.url, "http://localhost:8880/v1/audio/speech");
        assert!(!r.headers.iter().any(|(n, _)| n == "Authorization"));
        assert_eq!(voices_request(&p).unwrap().url, "http://localhost:8880/v1/audio/voices");
    }

    #[test]
    fn elevenlabs_asks_for_raw_pcm_and_reads_it() {
        let mut p = provider(Kind::ElevenLabs);
        p.model = "eleven_flash_v2_5".into();
        let r = synth_request(&p, "abc 123", "Hi", 2).unwrap();
        assert_eq!(r.url, "https://api.elevenlabs.io/v1/text-to-speech/abc%20123?output_format=pcm_24000");
        assert!(has_header(&r, "xi-api-key", "KEY123"));
        let b = body_json(&r);
        assert_eq!(b["model_id"], "eleven_flash_v2_5");
        assert_eq!(b["voice_settings"]["speed"].as_f64(), Some(1.2));
        let (pcm, rate) = parse_audio(Kind::ElevenLabs, &[0x00, 0x40, 0x00, 0xC0]).unwrap();
        assert_eq!(rate, 24000);
        assert_eq!(pcm, vec![0.5, -0.5]);
    }

    #[test]
    fn azure_sends_escaped_ssml_to_the_region_with_the_voices_language() {
        let mut p = provider(Kind::Azure);
        p.endpoint = "westeurope".into();
        assert!(p.check().is_ok());
        let r = synth_request(&p, "de-DE-KatjaNeural", "Tom & <Jerry>", -3).unwrap();
        assert_eq!(r.url, "https://westeurope.tts.speech.microsoft.com/cognitiveservices/v1");
        assert!(has_header(&r, "Ocp-Apim-Subscription-Key", "KEY123"));
        assert!(has_header(&r, "X-Microsoft-OutputFormat", "riff-24khz-16bit-mono-pcm"));
        let ssml = String::from_utf8(r.body).unwrap();
        assert!(ssml.contains("xml:lang='de-DE'") && ssml.contains("<voice name='de-DE-KatjaNeural'>"));
        assert!(ssml.contains("rate='-30%'"));
        assert!(ssml.contains("Tom &amp; &lt;Jerry&gt;"));
    }

    #[test]
    fn google_puts_the_key_in_the_address_and_decodes_the_wav() {
        let p = provider(Kind::Google);
        let r = synth_request(&p, "en-GB-Neural2-B", "Hi", 0).unwrap();
        assert_eq!(r.url, "https://texttospeech.googleapis.com/v1/text:synthesize?key=KEY123");
        let b = body_json(&r);
        assert_eq!((b["voice"]["languageCode"].as_str(), b["voice"]["name"].as_str()), (Some("en-GB"), Some("en-GB-Neural2-B")));
        assert_eq!(b["audioConfig"]["audioEncoding"], "LINEAR16");
        let wav = tiny_wav();
        let answer = serde_json::json!({ "audioContent": base64::engine::general_purpose::STANDARD.encode(&wav) }).to_string();
        let (pcm, rate) = parse_audio(Kind::Google, answer.as_bytes()).unwrap();
        assert_eq!((pcm.len(), rate), (2, 24000));
    }

    #[test]
    fn mistral_sends_the_voice_id_and_reads_base64_audio() {
        let p = provider(Kind::Mistral);
        let r = synth_request(&p, "voice_478", "Hello", 3).unwrap();
        assert_eq!(r.url, "https://api.mistral.ai/v1/audio/speech");
        assert!(has_header(&r, "Authorization", "Bearer KEY123"));
        let b = body_json(&r);
        assert_eq!((b["model"].as_str(), b["voice_id"].as_str(), b["input"].as_str(), b["response_format"].as_str()), (Some("voxtral-mini-tts-3-0"), Some("voice_478"), Some("Hello"), Some("wav")));
        let answer = serde_json::json!({ "audio_data": base64::engine::general_purpose::STANDARD.encode(tiny_wav()) }).to_string();
        let (pcm, rate) = parse_audio(Kind::Mistral, answer.as_bytes()).unwrap();
        assert_eq!((pcm.len(), rate), (2, 24000));
        assert_eq!(voices_request(&p).unwrap().url, "https://api.mistral.ai/v1/audio/voices?limit=100&offset=0");
        assert_eq!(voices_request_at(&p, 200).unwrap().url, "https://api.mistral.ai/v1/audio/voices?limit=100&offset=200");
        assert_eq!(mistral_page_counts(br#"{"items":[{"id":"a"},{"id":"b"}],"total":56}"#), (2, Some(56)));
    }

    #[test]
    fn mistral_voices_use_slugs_and_fall_back_to_the_documented_list() {
        let body = br#"{"data":[{"id":"u-1","slug":"gb_jane_neutral","name":"Jane","languages":["en"],"gender":"female","type":"preset"},{"id":"abc-123","slug":null,"name":"My clone","languages":[],"type":"custom"}]}"#;
        let v = parse_voices(Kind::Mistral, body).unwrap();
        let ids: Vec<&str> = v.iter().map(|x| x.id.as_str()).collect();
        assert!(ids.contains(&"gb_jane_neutral") && ids.contains(&"abc-123"), "{ids:?}");
        let fallback = parse_voices(Kind::Mistral, b"{}").unwrap();
        assert!(fallback.iter().any(|x| x.id == "voice_478"), "an unknown shape keeps the documented voices");
    }

    #[test]
    fn quotation_marks_and_markup_are_not_sent_to_be_read_aloud() {
        assert_eq!(speakable("He said \"hello\" and “bye”."), "He said  hello  and  bye .");
        assert_eq!(speakable("It's *bold* and don’t"), "It's  bold  and don’t");
        assert_eq!(speakable("\"\"").trim(), "");
    }

    #[test]
    fn deepgram_names_the_voice_in_the_address() {
        let r = synth_request(&provider(Kind::Deepgram), "aura-2-thalia-en", "Hi", 0).unwrap();
        assert_eq!(r.url, "https://api.deepgram.com/v1/speak?model=aura-2-thalia-en&encoding=linear16&sample_rate=24000&container=wav");
        assert!(has_header(&r, "Authorization", "Token KEY123"));
        assert!(voices_request(&provider(Kind::Deepgram)).is_none());
        assert!(builtin_voices(Kind::Deepgram).iter().any(|v| v.id == "aura-asteria-en"));
    }

    fn tiny_wav() -> Vec<u8> {
        let data: Vec<u8> = [1000i16, -1000].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&24000u32.to_le_bytes());
        w.extend_from_slice(&48000u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    #[test]
    fn a_wav_answer_is_read_even_when_its_sizes_are_unknown() {
        let (pcm, rate) = parse_audio(Kind::OpenAi, &tiny_wav()).unwrap();
        assert_eq!((pcm.len(), rate), (2, 24000));
        // Streaming services leave the sizes at their maximum.
        let mut streamed = tiny_wav();
        streamed[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        let n = streamed.len();
        streamed[n - 8..n - 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_audio(Kind::OpenAi, &streamed).is_ok());
    }

    #[test]
    fn elevenlabs_voices_are_read_with_language_and_gender() {
        let body = br#"{"voices":[{"voice_id":"v2","name":"Zed","labels":{"gender":"male","language":"en"}},
            {"voice_id":"v1","name":"Ana","labels":{"gender":"female"},"verified_languages":[{"locale":"es-ES","language":"es"}]}]}"#;
        let v = parse_voices(Kind::ElevenLabs, body).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].id.as_str(), v[0].language.as_str(), v[0].gender.as_str()), ("v2", "en", "Male"));
        assert_eq!((v[1].id.as_str(), v[1].language.as_str()), ("v1", "es-ES"));
    }

    #[test]
    fn azure_and_google_voices_are_read() {
        let azure = br#"[{"ShortName":"en-US-JennyNeural","DisplayName":"Jenny","Locale":"en-US","Gender":"Female"},{"ShortName":"fr-FR-DeniseNeural","DisplayName":"Denise","Locale":"fr-FR","Gender":"Female"}]"#;
        let v = parse_voices(Kind::Azure, azure).unwrap();
        assert_eq!((v[0].id.as_str(), v[0].name.as_str(), v[0].language.as_str()), ("en-US-JennyNeural", "Jenny", "en-US"));
        let google = br#"{"voices":[{"languageCodes":["en-US"],"name":"en-US-Neural2-A","ssmlGender":"MALE","naturalSampleRateHertz":24000}]}"#;
        let v = parse_voices(Kind::Google, google).unwrap();
        assert_eq!((v[0].id.as_str(), v[0].gender.as_str()), ("en-US-Neural2-A", "Male"));
        assert!(parse_voices(Kind::Google, b"{}").is_err());
    }

    #[test]
    fn a_compatible_server_may_list_voices_as_names_or_objects() {
        let names = parse_voices(Kind::OpenAiCompatible, br#"{"voices":["af_bella","am_adam"]}"#).unwrap();
        assert_eq!(names.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["af_bella", "am_adam"]);
        let objects = parse_voices(Kind::OpenAiCompatible, br#"{"data":[{"id":"x"},{"name":"y"}]}"#).unwrap();
        assert_eq!(objects.len(), 2);
        assert_eq!(voices_from_text("a, b;c\nd").len(), 4);
    }

    #[test]
    fn settings_are_checked() {
        let mut p = provider(Kind::OpenAi);
        assert!(p.check().is_ok());
        p.api_key.clear();
        assert!(p.check().is_err(), "a key is needed");
        let mut c = provider(Kind::OpenAiCompatible);
        assert!(c.check().is_err(), "an address is needed");
        c.endpoint = "http://example.com/v1".into();
        assert!(c.check().is_err(), "a key over plain http to the internet");
        c.endpoint = "http://192.168.1.5:8000/v1".into();
        assert!(c.check().is_ok(), "the local network is fine");
        let mut a = provider(Kind::Azure);
        a.endpoint = "east us".into();
        assert!(a.check().is_err());
        a.name = " ".into();
        a.endpoint = "eastus".into();
        assert!(a.check().is_err(), "a name is needed");
    }

    #[test]
    fn providers_round_trip_through_json_and_engine_names() {
        let mut p = provider(Kind::Azure);
        p.voices = builtin_voices(Kind::Deepgram);
        let json = providers_to_json(std::slice::from_ref(&p));
        assert_eq!(providers_from_json(&json), vec![p.clone()]);
        assert!(providers_from_json("not json").is_empty());
        assert_eq!(p.engine(), "cloud:c1");
        assert_eq!(provider_id_of_engine("cloud:c1"), Some("c1"));
        assert_eq!(provider_id_of_engine("kokoro"), None);
        assert_eq!(new_id(std::slice::from_ref(&p)), "c2");
    }

    #[test]
    fn error_answers_give_their_message() {
        assert_eq!(error_message(br#"{"error":{"message":"Incorrect API key","type":"x"}}"#), "Incorrect API key");
        assert_eq!(error_message(br#"{"detail":{"status":"invalid_api_key","message":"Invalid key"}}"#), "Invalid key");
        assert_eq!(error_message(b"  Unauthorized "), "Unauthorized");
    }

    #[test]
    fn long_text_is_cut_at_sentences_within_the_limit() {
        let text = "One sentence here. Another sentence follows! A third one? ".repeat(20);
        let pieces = split_text(&text, 100);
        assert!(pieces.len() > 5);
        assert!(pieces.iter().all(|p| p.len() <= 100 && !p.is_empty()));
        assert!(pieces.iter().all(|p| p.ends_with(['.', '!', '?'])), "cut between sentences");
        let joined = pieces.join(" ");
        assert_eq!(joined.split_whitespace().count(), text.split_whitespace().count(), "nothing is lost");
    }

    #[test]
    fn a_sentence_longer_than_the_limit_is_cut_between_words_then_anywhere() {
        let words = "word ".repeat(100);
        let pieces = split_text(&words, 50);
        assert!(pieces.iter().all(|p| p.len() <= 50));
        assert_eq!(pieces.join(" ").split_whitespace().count(), 100);
        let solid = "あ".repeat(100);
        let pieces = split_text(&solid, 50);
        assert!(pieces.iter().all(|p| p.len() <= 50), "multi-byte characters are never cut in half");
        assert_eq!(pieces.concat().chars().count(), 100);
        assert_eq!(split_text("Short.", 100), vec!["Short.".to_string()]);
        assert!(split_text("   ", 100).is_empty());
    }

    /// The longest run of text the service would see as one sentence.
    fn longest_sentence(pieces: &[String]) -> usize {
        pieces.iter().flat_map(|p| p.split(['.', '!', '?', '\n'])).map(|s| s.len()).max().unwrap_or(0)
    }

    #[test]
    fn lines_without_full_stops_are_separate_sentences() {
        let text = "The first line of a poem\nThe second line of a poem\nAnd a third line here\n".repeat(60);
        let pieces = split_text(&text, 4000);
        assert!(longest_sentence(&pieces) < 100, "line breaks end sentences");
    }

    #[test]
    fn one_enormous_sentence_is_broken_into_short_ones() {
        let text = format!("{}end.", "a clause with some words, ".repeat(100));
        let pieces = split_text(&text, 4000);
        assert!(longest_sentence(&pieces) <= SENTENCE_CAP, "{}", longest_sentence(&pieces));
        let words = |s: &str| s.split_whitespace().count();
        assert_eq!(words(&pieces.join(" ")), words(&text), "nothing is lost");
        let solid = "x".repeat(2000);
        assert!(longest_sentence(&split_text(&solid, 4000)) <= SENTENCE_CAP);
    }
}
