//! What ScanMaster can find out about each cloud provider account, for
//! Preferences' Cloud OCR and AI pages: credits, usage, limits and prices.
//!
//! Every check is a free, read-only request; none sends a document or runs
//! a model. What each provider tells an API key differs a lot (checked
//! against real accounts, October 2026):
//! - OpenRouter: credits bought and used (`/api/v1/credits`), the key's own
//!   spending cap and what's left of it (`/api/v1/key`), and live per-model
//!   prices (`/api/v1/models`).
//! - Mathpix: this month's request counts (`/v3/ocr-usage`).
//! - HuggingFace: the account's plan (`/api/whoami-v2`).
//! - Mistral, OpenAI, Anthropic, Gemini, Ollama Cloud, Datalab: no balance
//!   or usage for API keys; the check confirms the key works. Their
//!   per-minute limits arrive in the replies to real work and are learned
//!   then (`provider_rate`).
//! Credits can only be bought on each provider's own site, so "Buy
//! credits" opens its billing page in the browser.

use scanmaster_core::ai::provider_keys;
use std::time::Duration;

/// Static facts about one provider.
pub struct ProviderInfo {
    /// `provider_rate` id.
    pub id: &'static str,
    pub name: &'static str,
    /// Where credits are bought or the plan is changed.
    pub billing_url: &'static str,
    pub pricing_url: &'static str,
    /// Prices ScanMaster's use costs, as published (date in the text).
    pub prices: &'static str,
    /// What ScanMaster can and can't find out about this account.
    pub reports: &'static str,
}

pub const CLOUD_OCR: [ProviderInfo; 3] = [
    ProviderInfo {
        id: crate::provider_rate::MISTRAL_OCR,
        name: "Mistral",
        billing_url: "https://console.mistral.ai/billing",
        pricing_url: "https://mistral.ai/pricing",
        prices: "OCR: US$4 per 1,000 pages (Mistral's price list, October 2026).",
        reports: "Mistral doesn't tell an API key its credit balance; see it on the billing page. \
                  Its pages-per-minute limit comes with each OCR reply and is filled in after an import.",
    },
    ProviderInfo {
        id: crate::provider_rate::MATHPIX,
        name: "Mathpix",
        billing_url: "https://console.mathpix.com",
        pricing_url: "https://mathpix.com/pricing/api",
        prices: "PDF: US$0.005 a page; page images: US$0.002 each; less above a million a month. \
                 One-time US$19.99 setup fee (Mathpix's price list, October 2026).",
        reports: "Mathpix reports this month's usage. It doesn't tell an API key its balance or its \
                  per-minute limit, which depends on the plan; type it in if you know it.",
    },
    ProviderInfo {
        id: crate::provider_rate::DATALAB,
        name: "Datalab",
        billing_url: "https://www.datalab.to/app",
        pricing_url: "https://www.datalab.to/pricing",
        prices: "ScanMaster uses the accurate mode: US$10 per 1,000 pages. The free plan includes \
                 US$10 to US$20 of use a month (Datalab's price list, October 2026).",
        reports: "Datalab has no balance or usage request. Its limit is 25 requests a minute on the free \
                  plan and 400 on Team; type yours in.",
    },
];

pub fn ai_info(key: &str) -> ProviderInfo {
    use provider_keys::*;
    match key {
        ANTHROPIC => ProviderInfo {
            id: ANTHROPIC,
            name: "Anthropic",
            billing_url: "https://console.anthropic.com/settings/billing",
            pricing_url: "https://www.anthropic.com/pricing#api",
            prices: "Priced per million tokens in and out, by model; see the price list.",
            reports: "Anthropic doesn't tell an API key its balance. Its requests-per-minute limit comes \
                      with each reply and is filled in after the first use.",
        },
        GEMINI => ProviderInfo {
            id: GEMINI,
            name: "Gemini",
            billing_url: "https://aistudio.google.com/usage",
            pricing_url: "https://ai.google.dev/gemini-api/docs/pricing",
            prices: "Free tier with daily limits; paid use per million tokens, by model.",
            reports: "Google doesn't tell an API key its balance or its limits (see AI Studio); \
                      type the requests-per-minute limit in if you want ScanMaster to keep under it.",
        },
        MISTRAL => ProviderInfo {
            id: MISTRAL,
            name: "Mistral",
            billing_url: "https://console.mistral.ai/billing",
            pricing_url: "https://mistral.ai/pricing",
            prices: "Per million tokens, by model; for example Mistral Large US$0.50 in, US$1.50 out \
                     (October 2026).",
            reports: "Mistral doesn't tell an API key its balance. Its requests-per-minute limit comes with \
                      each reply and is filled in after the first use.",
        },
        OPENROUTER => ProviderInfo {
            id: OPENROUTER,
            name: "OpenRouter",
            billing_url: "https://openrouter.ai/settings/credits",
            pricing_url: "https://openrouter.ai/models",
            prices: "Per model; Check shows the selected model's live price.",
            reports: "OpenRouter reports credits bought and used, this key's spending cap, and live prices.",
        },
        OLLAMA => ProviderInfo {
            id: OLLAMA,
            name: "Ollama",
            billing_url: "",
            pricing_url: "",
            prices: "Free: models run on this computer.",
            reports: "Ollama runs on this computer, so there are no credits or limits.",
        },
        OLLAMA_CLOUD => ProviderInfo {
            id: OLLAMA_CLOUD,
            name: "Ollama Cloud",
            billing_url: "https://ollama.com/settings",
            pricing_url: "https://ollama.com/pricing",
            prices: "Plans (Free, Pro, Max) with hourly and weekly usage limits rather than per-use prices.",
            reports: "Ollama Cloud doesn't tell an API key its usage; see it on the settings page.",
        },
        HUGGINGFACE => ProviderInfo {
            id: HUGGINGFACE,
            name: "HuggingFace",
            billing_url: "https://huggingface.co/settings/billing",
            pricing_url: "https://huggingface.co/pricing",
            prices: "Monthly inference credits by plan, then pay as you go.",
            reports: "HuggingFace reports the account's plan.",
        },
        _ => ProviderInfo {
            id: OPENAI,
            name: "OpenAI",
            billing_url: "https://platform.openai.com/settings/organization/billing/overview",
            pricing_url: "https://openai.com/api/pricing",
            prices: "Per million tokens in and out, by model; see the price list.",
            reports: "OpenAI doesn't tell an API key its balance. Its requests-per-minute limit comes with each \
                      reply and is filled in after the first use.",
        },
    }
}

/// The credentials and model a check uses (straight from the dialog, so
/// unsaved edits are checked).
#[derive(Clone, Default)]
pub struct Credentials {
    pub key: String,
    /// Mathpix's app ID.
    pub app_id: String,
    pub model: String,
    pub ollama_host: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).http_status_as_error(false).build().into()
}

fn get_json(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>, who: &str) -> Result<serde_json::Value, String> {
    let mut response = request.call().map_err(|e| format!("Couldn't reach {who}: {e}"))?;
    let status = response.status().as_u16();
    let mut body = String::new();
    let _ = std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body);
    match status {
        200..=299 => serde_json::from_str(&body).map_err(|e| format!("{who} sent an unreadable reply: {e}")),
        401 | 403 => Err(format!("{who} refused the key (HTTP {status}). Check that it's typed correctly and still active.")),
        _ => Err(format!("{who} HTTP {status}: {}", body.chars().take(200).collect::<String>())),
    }
}

fn money(v: f64) -> String {
    format!("US${v:.2}")
}

/// Checks a Cloud OCR account (`id` from [`CLOUD_OCR`]). Returns lines to show.
pub fn check_cloud_ocr(id: &str, creds: &Credentials) -> Result<Vec<String>, String> {
    let key = creds.key.trim();
    match id {
        crate::provider_rate::MISTRAL_OCR => {
            if key.is_empty() {
                return Err("Type the Mistral API key first.".into());
            }
            let models = crate::ocr_cloud::list_mistral_ocr_models(key)?;
            Ok(vec![format!("The key works. OCR models this account can use: {}.", models.join(", "))])
        }
        crate::provider_rate::MATHPIX => {
            let app_id = creds.app_id.trim();
            if app_id.is_empty() || key.is_empty() {
                return Err("Type the Mathpix app ID and app key first.".into());
            }
            let doc = get_json(
                agent().get("https://api.mathpix.com/v3/ocr-usage?group_by=usage_type&timespan=month").header("app_id", app_id).header("app_key", key),
                "Mathpix",
            )?;
            Ok(vec![mathpix_usage_line(&doc)])
        }
        _ => {
            if key.is_empty() {
                return Err("Type the Datalab API key first.".into());
            }
            Ok(vec!["Datalab has no request for checking an account, so the key is checked when you import.".into()])
        }
    }
}

fn mathpix_usage_line(doc: &serde_json::Value) -> String {
    let mut by_type: Vec<(String, u64)> = Vec::new();
    for record in doc.get("ocr_usage").and_then(|u| u.as_array()).into_iter().flatten() {
        let kind = record.get("usage_type").and_then(|v| v.as_str()).unwrap_or("other").to_string();
        let count = record.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
        match by_type.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += count,
            None => by_type.push((kind, count)),
        }
    }
    if by_type.is_empty() {
        "The key works. No Mathpix use so far this month.".into()
    } else {
        format!(
            "The key works. Used this month: {}.",
            by_type.iter().map(|(k, n)| format!("{n} {}", k.replace('-', " "))).collect::<Vec<_>>().join(", ")
        )
    }
}

/// Checks an AI provider account. Returns lines to show.
pub fn check_ai(key_name: &str, creds: &Credentials) -> Result<Vec<String>, String> {
    use provider_keys::*;
    let key = creds.key.trim();
    match key_name {
        OPENROUTER => {
            if key.is_empty() {
                return Err("Type the OpenRouter API key first.".into());
            }
            let auth = format!("Bearer {key}");
            let mut lines = Vec::new();
            if let Ok(credits) = get_json(agent().get("https://openrouter.ai/api/v1/credits").header("Authorization", &auth), "OpenRouter") {
                lines.push(openrouter_credits_line(&credits));
            }
            let info = get_json(agent().get("https://openrouter.ai/api/v1/key").header("Authorization", &auth), "OpenRouter")?;
            lines.extend(openrouter_key_lines(&info));
            Ok(lines)
        }
        HUGGINGFACE => {
            if key.is_empty() {
                return Err("Type the HuggingFace token first.".into());
            }
            let doc = get_json(agent().get("https://huggingface.co/api/whoami-v2").header("Authorization", format!("Bearer {key}")), "HuggingFace")?;
            let plan = if doc.get("isPro").and_then(|v| v.as_bool()).unwrap_or(false) { "PRO" } else { "free" };
            let can_pay = doc.get("canPay").and_then(|v| v.as_bool()).unwrap_or(false);
            Ok(vec![format!(
                "The token works. Plan: {plan}. {}",
                if can_pay { "A payment method is set up, so use beyond the monthly credits is billed." } else { "No payment method is set up, so use stops at the monthly credits." }
            )])
        }
        OLLAMA => {
            let host = if creds.ollama_host.trim().is_empty() { "http://localhost:11434" } else { creds.ollama_host.trim() };
            let doc = get_json(agent().get(format!("{}/api/tags", host.trim_end_matches('/'))), "Ollama")?;
            let n = doc.get("models").and_then(|m| m.as_array()).map_or(0, Vec::len);
            Ok(vec![format!("Ollama is running at {host} with {n} model{} installed. It's free and has no limits.", if n == 1 { "" } else { "s" })])
        }
        _ => {
            // The rest: a model list is the only free request; it confirms the key.
            if key.is_empty() {
                return Err(format!("Type the {} API key first.", ai_info(key_name).name));
            }
            let provider = crate::ai_providers::get(key_name).ok_or("Unknown provider.")?;
            let cfg = scanmaster_core::ai::AiProviderConfig {
                api_key: Some(key.to_string()),
                model: creds.model.clone(),
                ..Default::default()
            };
            let models = provider.list_models(&cfg)?;
            Ok(vec![format!("The key works; {} models are available.", models.len())])
        }
    }
}

fn openrouter_credits_line(doc: &serde_json::Value) -> String {
    let total = doc.pointer("/data/total_credits").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let used = doc.pointer("/data/total_usage").and_then(|v| v.as_f64()).unwrap_or(0.0);
    format!("Account credits: {} left ({} bought, {} used).", money((total - used).max(0.0)), money(total), money(used))
}

fn openrouter_key_lines(doc: &serde_json::Value) -> Vec<String> {
    let data = &doc["data"];
    let mut lines = Vec::new();
    match (data["limit"].as_f64(), data["limit_remaining"].as_f64()) {
        (Some(limit), Some(left)) => {
            let mut line = format!("This key's spending cap: {}, with {} left.", money(limit), money(left.max(0.0)));
            if left <= 0.0 {
                line.push_str(" The cap is used up, so requests with this key will be refused until you raise it on OpenRouter's Keys page.");
            }
            lines.push(line);
        }
        _ => lines.push("This key has no spending cap of its own.".into()),
    }
    if let (Some(day), Some(month)) = (data["usage_daily"].as_f64(), data["usage_monthly"].as_f64()) {
        lines.push(format!("Spent with this key today: {}; this month: {}.", money(day), money(month)));
    }
    if let Some(free) = data.get("free_model_daily_requests").filter(|f| f.is_object()) {
        if let (Some(left), Some(limit)) = (free["remaining"].as_u64(), free["limit"].as_u64()) {
            lines.push(format!("Free models: {left} of {limit} requests left today."));
        }
    }
    if data["is_free_tier"].as_bool() == Some(true) {
        lines.push("This account hasn't bought credits, so it's on the free tier.".into());
    }
    lines
}

fn per_million(per_token: &serde_json::Value) -> Option<f64> {
    per_token.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| per_token.as_f64()).map(|v| v * 1_000_000.0)
}

/// The text the connection test's picture shows (Cloud OCR).
pub const TEST_TEXT: &str = "ScanMaster connection test 2468";

/// Sends one small real request and reports how long the answer took and
/// what came back. Unlike the account check this runs the model or the OCR
/// service, so it costs a few tokens (or one OCR page), but it proves the
/// whole path works.
pub fn test_connection(is_ocr: bool, id: &str, creds: &Credentials) -> Result<Vec<String>, String> {
    let started = std::time::Instant::now();
    // What the model can do (AI models only), found out after the question is answered.
    let mut abilities: Vec<String> = Vec::new();
    let mut answered_in: Option<f32> = None;
    let answer = if is_ocr {
        let png = test_image_png()?;
        let model = if creds.model.trim().is_empty() { "mistral-ocr-latest" } else { creds.model.trim() };
        let result = match id {
            crate::provider_rate::MATHPIX => crate::ocr_cloud::mathpix_ocr(&png, &creds.app_id, &creds.key),
            crate::provider_rate::DATALAB => crate::ocr_cloud::datalab_ocr(&png, &creds.key),
            _ => crate::ocr_cloud::mistral_ocr(&png, &creds.key, model),
        }?;
        result.text
    } else {
        let provider = crate::ai_providers::get(id).ok_or("Unknown provider.")?;
        if creds.model.trim().is_empty() {
            return Err("Choose a model first: the test asks it a question.".into());
        }
        let base_url = (id == provider_keys::OLLAMA && !creds.ollama_host.trim().is_empty()).then(|| creds.ollama_host.trim().to_string());
        let cfg = scanmaster_core::ai::AiProviderConfig {
            api_key: (!creds.key.trim().is_empty()).then(|| creds.key.trim().to_string()),
            base_url,
            model: creds.model.trim().to_string(),
        };
        let req = scanmaster_core::ai::AiCompletionRequest {
            system_prompt: "Answer with the single word OK.".into(),
            user_prompt: "Connection test. Answer OK.".into(),
            temperature: 0.0,
            // Room for a reasoning model to think and then say OK.
            max_tokens: 600,
        };
        crate::ai_model_probe::reset_reply_notes();
        let facts = crate::ai_model_probe::lookup(id, &cfg);
        let reply = match provider.complete(&req, &cfg) {
            Ok(reply) => reply,
            Err(e) => {
                // A model that is not for chatting (embeddings, speech, OCR only) is described, not failed.
                if facts.chat.is_some_and(|f| !f.yes) {
                    let mut lines = vec![format!("Connected, but {} is not a chat model, so it did not answer the question ({e}).", cfg.model)];
                    lines.extend(crate::ai_model_probe::report(facts, &crate::ai_model_probe::Tested::default()));
                    return Ok(lines);
                }
                return Err(e);
            }
        };
        answered_in = Some(started.elapsed().as_secs_f32());
        let thought = crate::ai_model_probe::reply_thought();
        // A model the provider says cannot see is not sent the picture.
        let cannot_see = facts.vision.is_some_and(|f| !f.yes && f.basis == crate::ai_model_probe::Basis::Provider);
        let read_picture = if cannot_see { None } else { probe_picture(provider.as_ref(), &cfg) };
        abilities = crate::ai_model_probe::report(facts, &crate::ai_model_probe::Tested { answered: true, thought, read_picture });
        reply
    };
    let secs = answered_in.unwrap_or_else(|| started.elapsed().as_secs_f32());
    let answer = answer.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown: String = answer.chars().take(120).collect();
    let mut lines = vec![format!("Connected: the {} answered in {secs:.1} seconds.", if is_ocr { "OCR service" } else { "model" })];
    lines.push(if shown.is_empty() { "The answer was empty.".into() } else { format!("Answer: {shown}") });
    if is_ocr {
        let matched = normalise_words(&answer).contains(&normalise_words(TEST_TEXT));
        lines.push(if matched { "It read the test picture correctly.".into() } else { format!("The test picture said: {TEST_TEXT}.") });
    }
    lines.extend(abilities);
    Ok(lines)
}

/// Sends the test picture and says whether the model read it: `Some(true)` it did, `Some(false)` the
/// model refused pictures or read it wrongly, `None` it could not be tried (a network fault, say).
fn probe_picture(provider: &dyn crate::ai_providers::AiProvider, cfg: &scanmaster_core::ai::AiProviderConfig) -> Option<bool> {
    let png = test_image_png().ok()?;
    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt: "Read the words in the picture. Reply with those words only.".into(),
        user_prompt: "What does the picture say?".into(),
        temperature: 0.0,
        max_tokens: 600,
    };
    match provider.complete_with_images(&req, &[png], cfg) {
        Ok(text) => Some(normalise_words(&text).contains(&normalise_words(TEST_TEXT))),
        Err(e) => {
            let e = e.to_lowercase();
            ["400", "image", "vision", "multimodal", "not support", "unsupported"].iter().any(|w| e.contains(w)).then_some(false)
        }
    }
}

fn normalise_words(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A small black-on-white picture of [`TEST_TEXT`], as PNG.
fn test_image_png() -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::*;
    const W: i32 = 900;
    const H: i32 = 140;
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W,
                biHeight: -H,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).map_err(|e| format!("Couldn't make the test picture: {e}"))?;
        let old = SelectObject(dc, bitmap.into());
        FillRect(dc, &RECT { left: 0, top: 0, right: W, bottom: H }, HBRUSH(GetStockObject(WHITE_BRUSH).0));
        let face = crate::dialogs::framework::to_wide("Arial");
        let font = CreateFontW(56, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, windows::core::PCWSTR(face.as_ptr()));
        let old_font = SelectObject(dc, font.into());
        SetTextColor(dc, COLORREF(0));
        SetBkMode(dc, TRANSPARENT);
        let mut text: Vec<u16> = TEST_TEXT.encode_utf16().collect();
        let mut r = RECT { left: 0, top: 0, right: W, bottom: H };
        DrawTextW(dc, &mut text, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        let _ = GdiFlush();
        let raw = std::slice::from_raw_parts(bits as *const u8, (W * H * 4) as usize);
        let mut rgb = Vec::with_capacity((W * H * 3) as usize);
        for px in raw.chunks_exact(4) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        let img = image::RgbImage::from_raw(W as u32, H as u32, rgb).ok_or("Couldn't make the test picture.")?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        Ok(png)
    }
}

/// OpenRouter's public model list (no key needed), fetched once.
static CATALOGUE: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

fn catalogue() -> Result<serde_json::Value, String> {
    if let Some(c) = CATALOGUE.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(c);
    }
    let c = get_json(agent().get("https://openrouter.ai/api/v1/models"), "OpenRouter's model list")?;
    *CATALOGUE.lock().unwrap_or_else(|e| e.into_inner()) = Some(c.clone());
    Ok(c)
}

/// One line giving the price of `model` on this provider. OpenAI,
/// Anthropic, Google and Mistral publish no price data for programs, but
/// OpenRouter's public list carries their models at the providers' own
/// prices, so that's where the price comes from.
pub fn model_price(provider: &str, model: &str) -> String {
    use provider_keys::*;
    let model = model.trim();
    if model.is_empty() {
        return "Choose a model to see its price.".into();
    }
    match provider {
        OLLAMA => return format!("{model} runs on this computer: free."),
        OLLAMA_CLOUD => return format!("{model} is included in your Ollama Cloud plan; there's no per-use price."),
        HUGGINGFACE => return format!("HuggingFace bills {model} by the compute time it uses, so there's no fixed price per token."),
        _ => {}
    }
    match catalogue() {
        Ok(doc) => model_price_from(&doc, provider, model),
        Err(e) => format!("The price of {model} couldn't be looked up: {e}"),
    }
}

/// The OpenRouter id prefix for a provider's own models.
fn catalogue_prefix(provider: &str) -> Option<&'static str> {
    use provider_keys::*;
    match provider {
        OPENAI => Some("openai/"),
        ANTHROPIC => Some("anthropic/"),
        GEMINI => Some("google/"),
        MISTRAL => Some("mistralai/"),
        OPENROUTER => Some(""),
        _ => None,
    }
}

/// A model id reduced for matching across naming styles: Gemini's
/// "models/" prefix, date stamps ("-20250929", "-2024-08-06") and "4.5"
/// versus "4-5" are ignored. ("-latest" is kept: it names the newest
/// version, which [`model_price_from`] looks for separately.)
fn match_key(id: &str) -> String {
    let id = id.trim().to_lowercase();
    let id = id.strip_prefix("models/").unwrap_or(&id).to_string();
    let mut parts: Vec<&str> = id.split(['-', '.', '_', ':']).filter(|p| !p.is_empty()).collect();
    // Trailing dates: "20250929", or "2024" "08" "06".
    while let Some(last) = parts.last() {
        let digits = last.chars().all(|c| c.is_ascii_digit());
        let n = parts.len();
        let split_date = n >= 4 && digits && last.len() == 2 && parts[n - 2].len() == 2 && parts[n - 3].len() == 4 && parts[n - 3].starts_with("20");
        if split_date {
            parts.truncate(n - 3);
        } else if digits && last.len() == 8 {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join("-")
}

fn model_price_from(doc: &serde_json::Value, provider: &str, model: &str) -> String {
    let Some(prefix) = catalogue_prefix(provider) else { return format!("No price is published for {model}.") };
    let models = doc["data"].as_array().cloned().unwrap_or_default();
    let found = if prefix.is_empty() {
        models.iter().find(|m| m["id"].as_str() == Some(model)).cloned()
    } else {
        let want = match_key(model);
        let key_of = |field: &str, m: &serde_json::Value| m[field].as_str().and_then(|id| id.strip_prefix(prefix)).map(match_key);
        match want.strip_suffix("-latest") {
            // "mistral-large-latest": the newest "mistral-large" version
            // listed (the bare "mistral-large" can be an older one).
            Some(family) => models
                .iter()
                // Not variants such as ":batch" or ":free".
                .filter(|m| !m["id"].as_str().unwrap_or(":").contains(':'))
                .filter(|m| key_of("id", m).is_some_and(|k| k == family || k.starts_with(&format!("{family}-"))))
                .max_by_key(|m| m["created"].as_i64().unwrap_or(0))
                .cloned(),
            None => models
                .iter()
                .find(|m| key_of("id", m).as_deref() == Some(want.as_str()))
                .or_else(|| models.iter().find(|m| key_of("canonical_slug", m).as_deref() == Some(want.as_str())))
                .cloned(),
        }
    };
    let Some(m) = found else {
        return format!("{model} isn't in OpenRouter's price list, so its price can't be shown here; see the provider's price list.");
    };
    let company = if provider == provider_keys::GEMINI { "Google" } else { ai_info(provider).name };
    let mut notes = Vec::new();
    if !prefix.is_empty() {
        notes.push(format!("OpenRouter's list, which charges {company}'s own prices"));
    }
    if model.ends_with("-latest") {
        if let Some(id) = m["id"].as_str() {
            notes.push(format!("the newest version is {}", id.strip_prefix(prefix).unwrap_or(id)));
        }
    }
    let source = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join("; ")) };
    match (per_million(&m["pricing"]["prompt"]), per_million(&m["pricing"]["completion"])) {
        (Some(input), Some(output)) if input == 0.0 && output == 0.0 => format!("{model} is free{source}."),
        (Some(input), Some(output)) => {
            let mut line = format!("{model}: {} per million tokens in, {} per million out", money(input), money(output));
            if let Some(image) = m["pricing"]["image"].as_str().and_then(|s| s.parse::<f64>().ok()).filter(|v| *v > 0.0) {
                // Below a cent per thousand, images are really billed as tokens.
                if image >= 0.01 {
                    line.push_str(&format!(", {} per image", money(image)));
                } else if image * 1000.0 >= 0.01 {
                    line.push_str(&format!(", {} per 1,000 images", money(image * 1000.0)));
                }
            }
            line.push_str(&source);
            line.push('.');
            line
        }
        _ => format!("No price is listed for {model}."),
    }
}

/// Opens a provider page in the default browser.
pub fn open_page(owner: windows::Win32::Foundation::HWND, url: &str) {
    if url.is_empty() {
        return;
    }
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    let verb = crate::dialogs::framework::to_wide("open");
    let url_w = crate::dialogs::framework::to_wide(url);
    unsafe {
        ShellExecuteW(Some(owner), PCWSTR(verb.as_ptr()), PCWSTR(url_w.as_ptr()), PCWSTR::null(), PCWSTR::null(), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn openrouter_lines_say_what_is_left_and_flag_a_used_up_cap() {
        assert_eq!(
            openrouter_credits_line(&json!({"data": {"total_credits": 50, "total_usage": 16.157328}})),
            "Account credits: US$33.84 left (US$50.00 bought, US$16.16 used)."
        );
        let lines = openrouter_key_lines(&json!({"data": {"limit": 15, "limit_remaining": 0, "usage_daily": 0, "usage_monthly": 1.5,
            "free_model_daily_requests": {"limit": 1000, "remaining": 990, "used": 10}, "is_free_tier": false}}));
        assert!(lines[0].starts_with("This key's spending cap: US$15.00, with US$0.00 left. The cap is used up"), "{lines:?}");
        assert_eq!(lines[1], "Spent with this key today: US$0.00; this month: US$1.50.");
        assert_eq!(lines[2], "Free models: 990 of 1000 requests left today.");
        assert_eq!(openrouter_key_lines(&json!({"data": {"limit": null}}))[0], "This key has no spending cap of its own.");
    }

    #[test]
    fn model_prices_are_found_across_naming_styles() {
        let doc = json!({"data": [
            {"id": "openai/gpt-4o", "pricing": {"prompt": "0.0000025", "completion": "0.00001"}},
            {"id": "anthropic/claude-sonnet-4.5", "canonical_slug": "anthropic/claude-4.5-sonnet-20250929", "pricing": {"prompt": "0.000003", "completion": "0.000015", "image": "0.0048"}},
            {"id": "google/gemini-2.5-pro", "pricing": {"prompt": "0.00000125", "completion": "0.00001"}},
            {"id": "mistralai/mistral-large", "created": 100, "pricing": {"prompt": "0.000002", "completion": "0.000006"}},
            {"id": "mistralai/mistral-large-2512", "created": 300, "pricing": {"prompt": "0.0000005", "completion": "0.0000015"}},
            {"id": "mistralai/mistral-large-2512:batch", "created": 400, "pricing": {"prompt": "0.00000025", "completion": "0.00000075"}},
            {"id": "mistralai/mistral-large-2411", "created": 200, "pricing": {"prompt": "0.000002", "completion": "0.000006"}},
            {"id": "google/gemini-2.5-flash", "pricing": {"prompt": "0.0000003", "completion": "0.0000025", "image": "0.001238"}},
            {"id": "meta/free-one", "pricing": {"prompt": "0", "completion": "0"}}
        ]});
        assert_eq!(
            model_price_from(&doc, "openai", "gpt-4o"),
            "gpt-4o: US$2.50 per million tokens in, US$10.00 per million out (OpenRouter's list, which charges OpenAI's own prices)."
        );
        let sonnet = model_price_from(&doc, "anthropic", "claude-sonnet-4-5-20250929");
        assert!(sonnet.starts_with("claude-sonnet-4-5-20250929: US$3.00 per million tokens in, US$15.00 per million out, US$4.80 per 1,000 images"), "{sonnet}");
        let gemini = model_price_from(&doc, "gemini", "models/gemini-2.5-pro");
        assert!(gemini.starts_with("models/gemini-2.5-pro: US$1.25"), "{gemini}");
        assert_eq!(
            model_price_from(&doc, "mistral", "mistral-large-latest"),
            "mistral-large-latest: US$0.50 per million tokens in, US$1.50 per million out (OpenRouter's list, which charges Mistral's own prices; the newest version is mistral-large-2512)."
        );
        assert_eq!(model_price_from(&doc, "mistral", "mistral-large-2411").split(':').nth(1).unwrap().trim(), "US$2.00 per million tokens in, US$6.00 per million out (OpenRouter's list, which charges Mistral's own prices).");
        let flash = model_price_from(&doc, "gemini", "gemini-2.5-flash");
        assert!(flash.contains("US$1.24 per 1,000 images (OpenRouter's list, which charges Google's own prices)"), "{flash}");
        assert_eq!(model_price_from(&doc, "openrouter", "meta/free-one"), "meta/free-one is free.");
        assert_eq!(model_price_from(&doc, "openrouter", "openai/gpt-4o"), "openai/gpt-4o: US$2.50 per million tokens in, US$10.00 per million out.");
        assert!(model_price_from(&doc, "huggingface", "x").starts_with("No price"));
    }

    #[test]
    fn match_key_ignores_dates_latest_and_dots() {
        assert_eq!(match_key("claude-sonnet-4-5-20250929"), "claude-sonnet-4-5");
        assert_eq!(match_key("claude-sonnet-4.5"), "claude-sonnet-4-5");
        assert_eq!(match_key("mistral-large-latest"), "mistral-large-latest");
        assert_eq!(match_key("models/gemini-2.5-flash"), "gemini-2-5-flash");
        assert_eq!(match_key("gpt-4o-2024-08-06"), "gpt-4o");
        assert_eq!(match_key("gpt-4o"), "gpt-4o");
    }

    #[test]
    fn the_test_picture_is_a_png() {
        let png = test_image_png().unwrap();
        let img = image::load_from_memory(&png).unwrap().to_luma8();
        assert_eq!(img.dimensions(), (900, 140));
        let dark = img.pixels().filter(|p| p.0[0] < 100).count();
        assert!(dark > 2000, "text was drawn ({dark} dark pixels)");
    }

    #[test]
    fn mathpix_usage_adds_up_by_type() {
        let doc = json!({"ocr_usage": [
            {"usage_type": "image", "count": 3}, {"usage_type": "pdf-async", "count": 40}, {"usage_type": "image", "count": 2}
        ]});
        assert_eq!(mathpix_usage_line(&doc), "The key works. Used this month: 5 image, 40 pdf async.");
        assert_eq!(mathpix_usage_line(&json!({"ocr_usage": []})), "The key works. No Mathpix use so far this month.");
    }

    /// Live, read-only checks with the saved keys (no credits used).
    #[test]
    #[ignore]
    fn live_checks() {
        let path = std::path::PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("ScanMaster").join("scan_master.db");
        let db = crate::preferences_db::PreferencesDb::open(&path).unwrap();
        let k = |n: &str| db.get_setting(n).unwrap_or_default();
        let or = Credentials { key: k("prefs.ai_api_key_openrouter"), model: k("prefs.ai_model"), ..Default::default() };
        println!("OpenRouter: {:?}", check_ai(provider_keys::OPENROUTER, &or));
        println!("Mistral OCR: {:?}", check_cloud_ocr(crate::provider_rate::MISTRAL_OCR, &Credentials { key: k("prefs.ocr_mistral_key"), ..Default::default() }));
        println!("Mathpix: {:?}", check_cloud_ocr(crate::provider_rate::MATHPIX, &Credentials { key: k("prefs.ocr_mathpix_app_key"), app_id: k("prefs.ocr_mathpix_app_id"), ..Default::default() }));
        println!("Ollama: {:?}", check_ai(provider_keys::OLLAMA, &Credentials::default()));
        println!("Anthropic (no key): {:?}", check_ai(provider_keys::ANTHROPIC, &Credentials::default()));
    }
}

#[cfg(test)]
mod live_capability_tests {
    use super::*;

    /// Live: Test connection for the provider named in SM_PROVIDER, with its key and model from the
    /// settings copy at SM_DB; SM_MODEL overrides the model.
    #[test]
    #[ignore]
    fn test_connection_reports_what_the_model_can_do() {
        let (Ok(path), Ok(provider)) = (std::env::var("SM_DB"), std::env::var("SM_PROVIDER")) else { return };
        let db = crate::preferences_db::PreferencesDb::open(std::path::Path::new(&path)).unwrap();
        let entry = crate::api_keys::get(&db, &provider);
        let model = std::env::var("SM_MODEL").ok().or_else(|| db.get_setting(&format!("prefs.ai_model_{provider}"))).unwrap_or_default();
        let creds = Credentials { key: entry.key, model, ollama_host: entry.host, ..Default::default() };
        match test_connection(false, &provider, &creds) {
            Ok(lines) => println!("{}", lines.join("
")),
            Err(e) => println!("ERROR: {e}"),
        }
    }
}
