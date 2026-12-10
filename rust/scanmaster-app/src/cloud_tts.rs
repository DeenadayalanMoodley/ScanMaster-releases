//! Cloud text-to-speech: the providers saved in Preferences > Cloud TTS and
//! speaking through them. What each service takes and sends is in
//! `scanmaster_core::cloud_tts`; this sends the requests.

use std::time::Duration;

use scanmaster_core::cloud_tts::{self as core, CloudProvider, CloudVoice, HttpRequest};

const SETTING: &str = "prefs.cloud_tts_providers";

/// Tests set the providers here instead of in the settings database.
#[cfg(test)]
pub(crate) static TEST_PROVIDERS: std::sync::Mutex<Option<Vec<CloudProvider>>> = std::sync::Mutex::new(None);
const USER_AGENT: &str = "ScanMaster-Rust/0.0.1 (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)";

/// The providers saved in Preferences, in the order added.
pub(crate) fn providers() -> Vec<CloudProvider> {
    #[cfg(test)]
    if let Some(list) = TEST_PROVIDERS.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return list;
    }
    let Some(db) = crate::preferences_db_for_dialogs() else { return Vec::new() };
    let mut list = db.get_setting(SETTING).map(|json| core::providers_from_json(&json)).unwrap_or_default();
    for p in &mut list {
        p.api_key = key_for(&db, p);
    }
    list
}

/// The key of a provider: the one entered on the API Keys page for its service
/// (a key still in the provider's own settings, from before that page, until it is moved).
fn key_for(db: &crate::preferences_db::PreferencesDb, p: &CloudProvider) -> String {
    let stored = crate::api_keys::key_of(db, scanmaster_core::api_keys::service_for_tts(p.kind));
    if stored.is_empty() { p.api_key.trim().to_string() } else { stored }
}

/// Saves the providers. Their keys are not saved with them: they live on the API Keys page.
pub(crate) fn save_providers(list: &[CloudProvider]) -> Result<(), String> {
    let db = crate::preferences_db_for_dialogs().ok_or("The settings could not be opened.")?;
    let without_keys: Vec<CloudProvider> = list.iter().cloned().map(|mut p| { p.api_key.clear(); p }).collect();
    db.set_setting(SETTING, &core::providers_to_json(&without_keys))
}

/// Moves the key of each provider that still holds one into the API Keys
/// store (unless that service already has a key there) and saves the providers without keys.
pub(crate) fn migrate_keys(db: &crate::preferences_db::PreferencesDb) {
    let Some(json) = db.get_setting(SETTING) else { return };
    let mut list = core::providers_from_json(&json);
    if list.iter().all(|p| p.api_key.trim().is_empty()) {
        return;
    }
    for p in &mut list {
        let key = p.api_key.trim().to_string();
        if key.is_empty() {
            continue;
        }
        let id = scanmaster_core::api_keys::service_for_tts(p.kind);
        if crate::api_keys::key_of(db, id).is_empty() {
            let _ = crate::api_keys::set(db, id, &crate::api_keys::Entry { key, ..Default::default() });
        }
        p.api_key.clear();
    }
    let _ = db.set_setting(SETTING, &core::providers_to_json(&list));
}

/// The provider an engine name (`cloud:c1`) stands for.
pub(crate) fn provider_for_engine(engine: &str) -> Option<CloudProvider> {
    let id = core::provider_id_of_engine(engine)?;
    providers().into_iter().find(|p| p.id == id)
}

pub(crate) fn is_cloud_engine(engine: &str) -> bool {
    core::provider_id_of_engine(engine).is_some()
}

/// Whether reading with this engine can be tried: the provider is still set up.
pub(crate) fn is_ready(engine: &str) -> bool {
    provider_for_engine(engine).is_some_and(|p| p.check().is_ok())
}

/// `(voice name, voice id)` for a provider, as the pickers list them.
pub(crate) fn voice_list(engine: &str) -> Vec<(String, String)> {
    provider_for_engine(engine).map(|p| p.voices_or_builtin().into_iter().map(|v| (voice_label(&v), v.id)).collect()).unwrap_or_default()
}

/// How a voice is named in lists: its name, with the gender when known.
pub(crate) fn voice_label(v: &CloudVoice) -> String {
    if v.gender.is_empty() { v.name.clone() } else { format!("{} ({})", v.name, v.gender) }
}

/// The voice to use when none (or one of another engine) is chosen.
pub(crate) fn voice_or_first(p: &CloudProvider, chosen: Option<&str>) -> String {
    let voices = p.voices_or_builtin();
    chosen.filter(|c| voices.iter().any(|v| v.id == *c)).map(str::to_string).or_else(|| voices.first().map(|v| v.id.clone())).unwrap_or_default()
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(timeout))).http_status_as_error(false).build().into()
}

/// Sends one request: `(status, body)`. The key is taken out of any error
/// (Google's is part of the address).
fn send(req: &HttpRequest, key: &str, timeout: u64) -> Result<(u16, Vec<u8>), String> {
    send_detailed(req, key, timeout).map(|(status, body, _)| (status, body))
}

/// `send`, also giving the seconds the service asked to wait (`Retry-After`), when it did.
fn send_detailed(req: &HttpRequest, key: &str, timeout: u64) -> Result<(u16, Vec<u8>, Option<u64>), String> {
    let agent = agent(timeout);
    let hide = |text: String| if key.len() >= 6 { text.replace(key, "…") } else { text };
    let result = if req.method == "GET" {
        let mut r = agent.get(&req.url).header("User-Agent", USER_AGENT);
        for (n, v) in &req.headers {
            r = r.header(n, v);
        }
        r.call()
    } else {
        let mut r = agent.post(&req.url).header("User-Agent", USER_AGENT);
        for (n, v) in &req.headers {
            r = r.header(n, v);
        }
        r.send(&req.body[..])
    };
    let mut response = result.map_err(|e| hide(e.to_string()))?;
    let status = response.status().as_u16();
    let retry_after = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    // Up to 5 minutes of speech is about 14 MB.
    let body = response.body_mut().with_config().limit(96 * 1024 * 1024).read_to_vec().map_err(|e| hide(e.to_string()))?;
    Ok((status, body, retry_after))
}

// ── Not asking faster than the service allows ──────────────────────────

/// How many requests to one provider may be in flight at once. Audio export renders several
/// chapters together and each asks paragraph by paragraph; unchecked, that goes over per-minute quotas.
const MAX_AT_ONCE: usize = 3;

#[derive(Default)]
struct Gate {
    active: usize,
    resume_at: Option<std::time::Instant>,
}

static GATES: std::sync::Mutex<Option<std::collections::HashMap<String, Gate>>> = std::sync::Mutex::new(None);
static GATE_CHANGED: std::sync::Condvar = std::sync::Condvar::new();

/// A place in line for a provider; leaving it lets the next request go.
struct Permit(String);

impl Drop for Permit {
    fn drop(&mut self) {
        let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(gate) = gates.get_or_insert_with(Default::default).get_mut(&self.0) {
            gate.active = gate.active.saturating_sub(1);
        }
        GATE_CHANGED.notify_all();
    }
}

/// Waits until a request to `provider` may go (not more than `MAX_AT_ONCE` together, and not
/// during a cool-down some request started after being told to slow down).
fn wait_turn(provider: &str) -> Permit {
    let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let gate = gates.get_or_insert_with(Default::default).entry(provider.to_string()).or_default();
        let now = std::time::Instant::now();
        match gate.resume_at {
            Some(t) if t > now => {
                let wait = t - now;
                gates = GATE_CHANGED.wait_timeout(gates, wait).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            _ => {}
        }
        if gate.active < MAX_AT_ONCE {
            gate.active += 1;
            return Permit(provider.to_string());
        }
        gates = GATE_CHANGED.wait_timeout(gates, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Every request to `provider` waits `seconds` (the service said it is being asked too fast).
fn cool_down(provider: &str, wait: Duration) {
    let mut gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    let gate = gates.get_or_insert_with(Default::default).entry(provider.to_string()).or_default();
    let until = std::time::Instant::now() + wait;
    if gate.resume_at.is_none_or(|t| t < until) {
        gate.resume_at = Some(until);
    }
    GATE_CHANGED.notify_all();
}

/// The pause for `seconds` (the tests do not wait that long).
fn pause(seconds: u64) -> Duration {
    if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(seconds) }
}

/// Seconds to wait after the `attempt`th refusal for asking too fast: what the service asked for,
/// else 5, 10, 20, 30, then a minute (per-minute quotas clear within that).
fn rate_limit_wait(attempt: u32, asked: Option<u64>) -> u64 {
    let schedule = [5u64, 10, 20, 30, 60];
    asked.unwrap_or(schedule[(attempt as usize - 1).min(schedule.len() - 1)]).clamp(1, 120)
}

/// Rate-limit refusals tried again before giving up: about ten minutes of patience.
const RATE_LIMIT_TRIES: u32 = 12;

fn http_error(p: &CloudProvider, status: u16, body: &[u8]) -> String {
    let mut text = format!("{} answered {status}: {}", p.name, core::error_message(body));
    if status == 401 || status == 403 {
        text.push_str(" Check the API key in Preferences > Cloud TTS.");
    }
    if status == 429 {
        text.push_str(" The service kept refusing because it is being asked too often or the quota is used up. ScanMaster waited and tried again for several minutes. Check the quota in the provider's console, then save the audio again: what was already made is kept and is not asked for again.");
    }
    text
}

/// The service's voices (the built-in list for one that has none to ask for).
pub(crate) fn fetch_voices(p: &CloudProvider) -> Result<Vec<CloudVoice>, String> {
    p.check()?;
    let Some(req) = core::voices_request(p) else { return Ok(core::builtin_voices(p.kind)) };
    let (status, body) = send(&req, &p.api_key, 30).map_err(|e| format!("{} could not be reached: {e}", p.name))?;
    if !(200..300).contains(&status) {
        return Err(http_error(p, status, &body));
    }
    core::parse_voices(p.kind, &body)
}

/// Speaks `text` in `voice` at the app's `rate`; mono samples and their rate.
/// Long text goes in pieces; a busy or failing service is tried again a few
/// times (it may be limiting how many requests are made at once).
pub(crate) fn synthesize(p: &CloudProvider, voice: &str, text: &str, rate: i32) -> Result<(Vec<f32>, u32), String> {
    // A service that calls a sentence too long is asked again with shorter ones, step by step, until
    // it accepts them (the limit depends on the service and the voice; some voices allow only about a
    // hundred characters). The size that worked is kept for the next requests to the same voice.
    let key = format!("{}|{voice}", p.id);
    let first = SENTENCE_CAPS_LEARNED.lock().unwrap_or_else(|e| e.into_inner()).get(&key).copied().unwrap_or(0);
    let mut result = Err(String::new());
    for (step, cap) in SENTENCE_CAPS.iter().enumerate().skip(first) {
        result = synthesize_with(p, voice, text, rate, *cap);
        match &result {
            Err(e) if e.contains("too long") => {
                scanmaster_core::logging::log_warn("Speech", &format!("{}: a sentence of up to {cap} characters was refused as too long; trying shorter ones. {e}", p.name));
            }
            Ok(_) => {
                if step > first {
                    SENTENCE_CAPS_LEARNED.lock().unwrap_or_else(|e| e.into_inner()).insert(key, step);
                }
                break;
            }
            Err(_) => break,
        }
    }
    result
}

/// The longest sentence (in bytes) asked of a service, from the usual down to the shortest tried.
const SENTENCE_CAPS: [usize; 5] = [core::SENTENCE_CAP, 160, 100, 60, 30];

/// For each `provider|voice`, the first of `SENTENCE_CAPS` to use: the one that was accepted before.
static SENTENCE_CAPS_LEARNED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn synthesize_with(p: &CloudProvider, voice: &str, text: &str, rate: i32, sentence_cap: usize) -> Result<(Vec<f32>, u32), String> {
    let mut pcm = Vec::new();
    let mut sample_rate = 24000;
    let text = core::speakable(text);
    // Nothing but quotation marks: nothing to say, so a moment of silence rather than an error.
    if text.trim().is_empty() {
        return Ok((vec![0.0; 2400], sample_rate));
    }
    for piece in core::split_text_with(&text, request_limit(p.kind, sentence_cap), sentence_cap) {
        let req = core::synth_request(p, voice, &piece, rate)?;
        let mut delay = 1;
        let mut attempt = 1;
        let mut limited = 0;
        let body = loop {
            let outcome = {
                let _turn = wait_turn(&p.id);
                send_detailed(&req, &p.api_key, 90)
            };
            let (retry, asked) = match &outcome {
                Ok((429, _, asked)) => (limited + 1 < RATE_LIMIT_TRIES, *asked),
                Ok((status, _, _)) => (*status >= 500 && attempt < FAULT_TRIES, None),
                Err(_) => (attempt < FAULT_TRIES, None),
            };
            if !retry {
                match outcome {
                    Ok((status, body, _)) if (200..300).contains(&status) => break body,
                    Ok((status, body, _)) => return Err(http_error(p, status, &body)),
                    Err(e) => return Err(format!("{} could not be reached: {e}", p.name)),
                }
            }
            if matches!(outcome, Ok((429, _, _))) {
                limited += 1;
                let wait = rate_limit_wait(limited, asked);
                scanmaster_core::logging::log_warn("Speech", &format!("{}: asked too often (try {limited}), waiting {wait} s", p.name));
                // Every request to this provider waits, not just this one.
                cool_down(&p.id, pause(wait));
                continue;
            }
            let why = match &outcome {
                Ok((status, body, _)) => format!("answered {status}: {}", core::error_message(body)),
                Err(e) => format!("could not be reached: {e}"),
            };
            scanmaster_core::logging::log_warn("Speech", &format!("{}: try {attempt} of {FAULT_TRIES} failed ({why}), trying again in {delay} s", p.name));
            std::thread::sleep(Duration::from_secs(delay));
            delay = (delay * 2).min(20);
            attempt += 1;
        };
        let (part, r) = core::parse_audio(p.kind, &body)?;
        sample_rate = r;
        pcm.extend(part);
    }
    if pcm.is_empty() {
        return Err(format!("{} sent no audio.", p.name));
    }
    Ok((pcm, sample_rate))
}

/// The most bytes one request carries. Google refuses long requests as "sentences too long", so when
/// it still refuses at the first size, each shorter sentence size also means smaller requests.
fn request_limit(kind: core::Kind, sentence_cap: usize) -> usize {
    if kind != core::Kind::Google {
        return kind.max_bytes();
    }
    match sentence_cap {
        300.. => kind.max_bytes(),
        160..=299 => 300,
        100..=159 => 200,
        60..=99 => 120,
        _ => 80,
    }
}

/// How many times a request is tried when the service or the connection fails in passing.
const FAULT_TRIES: u32 = 8;

// ── Keeping what was paid for ──────────────────────────────────────────

fn cache_dir() -> std::path::PathBuf {
    // Tests get a folder of their own per run: a mock server that gets the same port as in an
    // earlier run would otherwise be answered from that run's files, and see no request.
    #[cfg(test)]
    return std::env::temp_dir().join(format!("ScanMaster-cloud-tts-cache-test-{}", std::process::id()));
    #[cfg(not(test))]
    crate::app_paths_for_dialogs()
        .map(|p| p.cache_directory().join("cloud-speech"))
        .unwrap_or_else(|_| std::env::temp_dir().join("ScanMaster-cloud-speech"))
}

/// The name an answer is kept under: SHA-256 of everything that decides what it sounds like.
fn cache_key(parts: &[&str]) -> String {
    let mut all = Vec::new();
    for part in parts {
        all.extend_from_slice(part.as_bytes());
        all.push(0);
    }
    scanmaster_core::download_verify::sha256_hex_bytes(&all)
}

/// `synthesize`, keeping each answer on disk: asking again for the same words in the same voice
/// (saving the audio again after a failure) costs nothing and is quick. The files hold the words
/// as speech, so they are kept in ScanMaster's own folder and removed after two days.
pub(crate) fn synthesize_cached(p: &CloudProvider, voice: &str, text: &str, rate: i32) -> Result<(Vec<f32>, u32), String> {
    static TIDIED: std::sync::Once = std::sync::Once::new();
    let dir = cache_dir();
    TIDIED.call_once(|| {
        // Where earlier versions kept them.
        #[cfg(not(test))]
        let _ = std::fs::remove_dir_all(std::env::temp_dir().join("ScanMaster-cloud-tts-cache"));
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let kept = Duration::from_secs(2 * 24 * 3600);
            for entry in entries.flatten() {
                let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > kept);
                if old {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    });
    let key = cache_key(&[&p.id, p.kind.label(), &p.model, &p.endpoint, voice, &rate.to_string(), text]);
    let path = dir.join(format!("{key}.wav"));
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(audio) = scanmaster_core::audio_export::read_wav(&bytes) {
            if !audio.samples.is_empty() {
                return Ok((audio.samples, audio.sample_rate));
            }
        }
    }
    let (pcm, sample_rate) = synthesize(p, voice, text, rate)?;
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(&path, scanmaster_core::audio_export::write_wav(&pcm, sample_rate));
    }
    Ok((pcm, sample_rate))
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    pub(crate) fn wav() -> Vec<u8> {
        let data: Vec<u8> = (0..480i16).flat_map(|s| (s * 10).to_le_bytes()).collect();
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        for v in [16u32.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 1u16.to_le_bytes().to_vec(), 24000u32.to_le_bytes().to_vec(), 48000u32.to_le_bytes().to_vec(), 2u16.to_le_bytes().to_vec(), 16u16.to_le_bytes().to_vec()] {
            w.extend_from_slice(&v);
        }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    /// A local server answering each request with the next of `answers`
    /// (status, body); the requests it got are collected.
    pub(crate) fn serve(answers: Vec<(u16, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    request.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    if let Some(split) = text.find("\r\n\r\n") {
                        let length = text[..split].lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if request.len() >= split + 4 + length {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&request).to_string());
                let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (address, seen)
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::cloud_tts::Kind;
    use super::test_support::{serve, wav};
    use std::net::TcpListener;

    fn provider(kind: Kind, endpoint: &str) -> CloudProvider {
        CloudProvider { id: "c1".into(), kind, name: "Mock".into(), endpoint: endpoint.into(), model: String::new(), api_key: "SECRETKEY".into(), voices: Vec::new() }
    }

    #[test]
    fn a_compatible_server_is_asked_and_its_audio_read() {
        let (address, seen) = serve(vec![(200, wav())]);
        let mut p = provider(Kind::OpenAiCompatible, &format!("{address}/v1"));
        p.api_key.clear();
        let (pcm, rate) = synthesize(&p, "af_bella", "Hello there.", 0).unwrap();
        assert_eq!((pcm.len(), rate), (480, 24000));
        let request = seen.lock().unwrap()[0].clone();
        assert!(request.starts_with("POST /v1/audio/speech "), "{request}");
        assert!(request.contains("\"voice\":\"af_bella\"") && request.contains("Hello there."));
    }

    #[test]
    fn a_busy_service_is_tried_again() {
        let (address, seen) = serve(vec![(429, br#"{"detail":"Too many concurrent requests"}"#.to_vec()), (200, wav())]);
        let p = provider(Kind::OpenAiCompatible, &format!("{address}/v1"));
        assert!(synthesize(&p, "x", "Hi.", 0).is_ok());
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_sentence_the_service_calls_too_long_is_asked_again_in_shorter_ones() {
        let refusal = br#"{"error":{"message":"This request contains sentences that are too long."}}"#.to_vec();
        let (address, seen) = serve(vec![(400, refusal.clone()), (400, refusal), (200, wav()), (200, wav())]);
        let mut p = provider(Kind::OpenAiCompatible, &format!("{address}/v1"));
        p.id = "too-long-test".into();
        let text = "a clause with some words, ".repeat(30);
        assert!(synthesize(&p, "x", &text, 0).is_ok());
        let asked = seen.lock().unwrap().clone();
        assert_eq!(asked.len(), 3, "asked again, with shorter sentences each time, until accepted");
        // Later requests to the voice start at the size that was accepted.
        assert!(synthesize(&p, "x", &text, 0).is_ok());
        assert_eq!(seen.lock().unwrap().len(), 4);
    }

    #[test]
    fn google_gets_small_requests_and_smaller_ones_when_it_still_refuses() {
        use scanmaster_core::cloud_tts::Kind;
        assert_eq!(request_limit(Kind::Google, 300), 450);
        assert!(request_limit(Kind::Google, 160) < request_limit(Kind::Google, 300));
        assert!(request_limit(Kind::Google, 30) < request_limit(Kind::Google, 100));
        assert_eq!(request_limit(Kind::OpenAi, 30), Kind::OpenAi.max_bytes());
        let text = "This is one more sentence of the book. ".repeat(60);
        assert!(core::split_text_with(&text, request_limit(Kind::Google, 300), 300).iter().all(|piece| piece.len() <= 450));
    }

    #[test]
    fn brackets_used_as_quotation_marks_are_not_spoken() {
        assert_eq!(core::speakable("⟪There⟫ and 《here》").split_whitespace().collect::<Vec<_>>(), ["There", "and", "here"]);
    }

    #[test]
    fn a_refused_key_gives_the_services_message_and_a_hint_without_retrying() {
        let (address, seen) = serve(vec![(401, br#"{"error":{"message":"Incorrect API key provided"}}"#.to_vec())]);
        let p = provider(Kind::OpenAi, &address);
        let e = synthesize(&p, "nova", "Hi.", 0).unwrap_err();
        assert!(e.contains("Incorrect API key provided") && e.contains("Preferences > Cloud TTS"), "{e}");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[test]
    fn voices_are_fetched_and_the_key_never_appears_in_an_error() {
        let (address, seen) = serve(vec![(200, br#"{"voices":[{"voice_id":"v1","name":"Ana","labels":{"gender":"female"}}]}"#.to_vec())]);
        let voices = fetch_voices(&provider(Kind::ElevenLabs, &address)).unwrap();
        assert_eq!(voices[0].id, "v1");
        let request = seen.lock().unwrap()[0].to_lowercase();
        assert!(request.starts_with("get /v1/voices ") && request.contains("xi-api-key: secretkey"));
        // Nothing listens here: the error must not show the key that is part of Google's address.
        let dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let gone = format!("http://{}", dead.local_addr().unwrap());
        drop(dead);
        let e = fetch_voices(&provider(Kind::Google, &gone)).unwrap_err();
        assert!(!e.contains("SECRETKEY"), "{e}");
    }

    #[test]
    fn a_voice_that_is_not_the_providers_falls_back_to_its_first() {
        let p = provider(Kind::OpenAi, "");
        assert_eq!(voice_or_first(&p, Some("nova")), "nova");
        assert_eq!(voice_or_first(&p, Some("af_sarah")), "alloy");
        assert_eq!(voice_or_first(&p, None), "alloy");
    }
}

#[cfg(test)]
mod rate_limit_tests {
    use super::*;
    use scanmaster_core::cloud_tts::Kind;
    use test_support::{serve, wav};

    #[test]
    fn the_wait_after_each_refusal_grows_to_a_minute_unless_the_service_says_otherwise() {
        assert_eq!(rate_limit_wait(1, None), 5);
        assert_eq!(rate_limit_wait(3, None), 20);
        assert_eq!(rate_limit_wait(9, None), 60);
        assert_eq!(rate_limit_wait(1, Some(7)), 7);
        assert_eq!(rate_limit_wait(1, Some(100_000)), 120);
    }

    #[test]
    fn a_quota_refusal_is_tried_again_and_then_the_answer_is_kept_on_disk() {
        let (address, seen) = serve(vec![(429, br#"{"error":{"message":"Quota exceeded"}}"#.to_vec()), (200, wav())]);
        let p = CloudProvider { id: "cache-test".into(), kind: Kind::OpenAiCompatible, name: "Mock".into(), endpoint: format!("{address}/v1"), model: String::new(), api_key: String::new(), voices: Vec::new() };
        // The first request is refused with 429; the wait before asking again is shortened in tests.
        let text = format!("A sentence for the cache test {}.", std::process::id());
        let started = std::time::Instant::now();
        let first = synthesize_cached(&p, "af_mock", &text, 0).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(150), "it waited before asking again");
        assert_eq!(seen.lock().unwrap().len(), 2, "refused once, then answered");
        // Asking again needs no request at all.
        let second = synthesize_cached(&p, "af_mock", &text, 0).unwrap();
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert_eq!(first.1, second.1);
        assert_eq!(first.0.len(), second.0.len());
    }
}

#[cfg(test)]
mod key_migration_tests {
    use super::*;
    use scanmaster_core::cloud_tts::Kind;

    fn provider(id: &str, kind: Kind, key: &str) -> CloudProvider {
        CloudProvider { id: id.into(), kind, name: id.into(), endpoint: String::new(), model: String::new(), api_key: key.into(), voices: Vec::new() }
    }

    #[test]
    fn a_providers_key_moves_to_the_api_keys_store_and_out_of_the_providers() {
        let db = crate::preferences_db::PreferencesDb::open_in_memory().unwrap();
        let list = vec![provider("c1", Kind::ElevenLabs, " el-key "), provider("c2", Kind::OpenAi, "oa-key")];
        db.set_setting(SETTING, &core::providers_to_json(&list)).unwrap();
        // OpenAI already has a key on the API Keys page: that one is kept.
        crate::api_keys::set(&db, "openai", &crate::api_keys::Entry { key: "existing".into(), ..Default::default() }).unwrap();
        migrate_keys(&db);
        assert_eq!(crate::api_keys::key_of(&db, "elevenlabs"), "el-key");
        assert_eq!(crate::api_keys::key_of(&db, "openai"), "existing");
        let stored = core::providers_from_json(&db.get_setting(SETTING).unwrap());
        assert_eq!(stored.len(), 2);
        assert!(stored.iter().all(|p| p.api_key.is_empty()), "no key stays in the providers");
        // Running it again changes nothing.
        migrate_keys(&db);
        assert_eq!(crate::api_keys::key_of(&db, "elevenlabs"), "el-key");
    }

    #[test]
    fn a_provider_without_a_stored_key_still_uses_the_one_it_holds() {
        let db = crate::preferences_db::PreferencesDb::open_in_memory().unwrap();
        let p = provider("c1", Kind::Deepgram, "dg");
        assert_eq!(key_for(&db, &p), "dg");
        crate::api_keys::set(&db, "deepgram", &crate::api_keys::Entry { key: "stored".into(), ..Default::default() }).unwrap();
        assert_eq!(key_for(&db, &p), "stored");
    }
}
