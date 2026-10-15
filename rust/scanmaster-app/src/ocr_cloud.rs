//! Cloud OCR engines - Mistral OCR, Mathpix, Datalab.
//!
//! Real gap closed: Preferences > Cloud OCR had three real, working
//! API-key/credential fields (`prefs.ocr_mistral_key`, `prefs.
//! ocr_mathpix_app_id`/`_app_key`, `prefs.ocr_datalab_key`) that nothing in
//! the app ever read - this port had no cloud OCR engine code at all,
//! flagged as a deliberate, tracked scope cut in `dialogs::pdf_import`'s
//! own doc comment ("No cloud OCR engines... those don't exist anywhere in
//! this Rust port yet"). This module closes that gap for the three
//! providers Preferences actually has key fields for (Doctly/Tensorlake/
//! LlmVision were never in the UI either - no key field to read, so no
//! provider to wire).
//!
//! Each function takes one already-rendered page image (PNG bytes, as
//! `pdf_render.rs` already produces for the local engines) and returns an
//! `OcrResult` shaped exactly like the local engines' own `recognize()`
//! functions, so `pdf_render.rs`'s per-page dispatch can treat all six
//! engines identically. None of the three cloud APIs return real per-word
//! bounding boxes in their basic tier, so `words` is always empty -
//! `OcrResult` already treats an empty `words` list as "no word-level
//! data" elsewhere (matches how `ocr_tesseract.rs`'s own `words: vec![]`
//! fallback path is treated when TSV parsing finds nothing).
//!
//! API shapes below were confirmed against each provider's own current
//! documentation before writing this (not guessed): Mistral's OCR endpoint
//! (`docs.mistral.ai/api/endpoint/ocr`), Mathpix's Process Images endpoint
//! (`docs.mathpix.com/reference/post-v3-text`), and Datalab's current
//! (non-deprecated - the old `/marker` endpoint is deprecated in their own
//! docs) Convert endpoint (`documentation.datalab.to/docs/recipes/
//! conversion/conversion-api-overview`).
//!
//! **Whole-document functions** (`mistral_ocr_document`/`mathpix_ocr_document`/
//! `datalab_ocr_document`, added after a real user-reported failure): the
//! three per-page functions above exist because that's what the local OCR
//! engines (Tesseract/Windows/PaddleOCR) need - one rendered page image
//! per call, no alternative. But all three CLOUD providers separately
//! accept a whole PDF directly and return every page's text in one
//! response, which turns an N-page import from N sequential HTTP calls
//! (real failure mode hit live: a 584-page import fired 584 requests with
//! no pacing, blew through Mistral's per-minute rate limit almost
//! immediately, and every page after the first came back blank) into
//! exactly one call. `dialogs::pdf_import` prefers these for any of the
//! three cloud engines and only falls back to the old per-page path if a
//! provider's whole-document call itself fails.

use base64::Engine as _;

// ---------------------------------------------------------------------------
// Cancel + status for whole-document calls
// ---------------------------------------------------------------------------
//
// A whole-document call can wait minutes (rate-limit retries, a provider's
// processing queue). The import dialog's Cancel sets a flag and returns to the
// editor at once; these let the waits here notice it, and tell the dialog what
// is being waited for. Thread-local because the call runs synchronously on the
// import's own worker thread (see `with_context`).

thread_local! {
    static CONTEXT: std::cell::RefCell<Option<CallContext>> = const { std::cell::RefCell::new(None) };
}

struct CallContext {
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    status: Box<dyn Fn(&str)>,
}

/// Runs `f` with a cancel flag and a status callback that this module's
/// waits use on this thread.
pub fn with_context<R>(
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    status: Box<dyn Fn(&str)>,
    f: impl FnOnce() -> R,
) -> R {
    CONTEXT.with(|c| *c.borrow_mut() = Some(CallContext { cancel, status }));
    let result = f();
    CONTEXT.with(|c| *c.borrow_mut() = None);
    result
}

const CANCELLED: &str = "Import cancelled.";

fn cancelled() -> bool {
    CONTEXT.with(|c| c.borrow().as_ref().is_some_and(|ctx| ctx.cancel.load(std::sync::atomic::Ordering::Relaxed)))
}

fn report_status(text: &str) {
    CONTEXT.with(|c| {
        if let Some(ctx) = c.borrow().as_ref() {
            (ctx.status)(text);
        }
    });
}

/// Waits, if needed, so this provider gets no more than the share of its
/// per-minute limit chosen in Preferences (see `provider_rate`), then
/// counts `units` (pages or requests) as sent.
pub(crate) fn pace(id: &str, units: u32) -> Result<(), String> {
    // Asked again after every wait: another task may have used the room in the meantime.
    loop {
        match crate::provider_rate::reserve(id, units) {
            Ok(()) => return Ok(()),
            Err(wait) => {
                report_status(&format!(
                    "Keeping to the speed set in Preferences: waiting {} seconds before sending more…",
                    wait.as_secs().max(1)
                ));
                wait_or_cancel(wait)?;
            }
        }
    }
}

/// Sleeps for `wait`, waking early (with an error) if the import is cancelled.
fn wait_or_cancel(wait: std::time::Duration) -> Result<(), String> {
    let end = std::time::Instant::now() + wait;
    loop {
        if cancelled() {
            return Err(CANCELLED.to_string());
        }
        let now = std::time::Instant::now();
        if now >= end {
            return Ok(());
        }
        std::thread::sleep((end - now).min(std::time::Duration::from_millis(250)));
    }
}
use scanmaster_core::ocr::OcrResult;

/// Routes a cloud-engine PDF import through the provider's whole-document
/// endpoint (one request instead of one per page). A failure surfaces as
/// an error to the user rather than silently producing blank pages.
pub fn cloud_document_mode(engine: &crate::pdf_render::OcrEngineChoice) -> Option<CloudDocumentCall> {
    match engine {
        crate::pdf_render::OcrEngineChoice::Mistral { api_key, model } => {
            let (api_key, model) = (api_key.clone(), model.clone());
            Some(CloudDocumentCall::Mistral { api_key, model })
        }
        crate::pdf_render::OcrEngineChoice::Mathpix { app_id, app_key } => {
            Some(CloudDocumentCall::Mathpix { app_id: app_id.clone(), app_key: app_key.clone() })
        }
        crate::pdf_render::OcrEngineChoice::Datalab { api_key } => {
            Some(CloudDocumentCall::Datalab { api_key: api_key.clone() })
        }
        crate::pdf_render::OcrEngineChoice::Docling { lang } => {
            Some(CloudDocumentCall::Docling { lang: lang.clone(), title: String::new(), cancel: None })
        }
        _ => None,
    }
}

pub enum CloudDocumentCall {
    Mistral { api_key: String, model: String },
    Mathpix { app_id: String, app_key: String },
    Datalab { api_key: String },
    /// Local, not cloud - but the same whole-document shape, so it shares
    /// this path (progress, warnings, hand-off). See `ocr_docling.rs`.
    Docling { lang: String, title: String, cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>> },
}

/// One page of Markdown OCR output, plus the images it references by ID
/// (`![img-0.jpeg](img-0.jpeg)`), already decoded to raw bytes.
pub struct MarkdownPage {
    pub markdown: String,
    pub images: Vec<(String, Vec<u8>)>,
}

/// What a whole-document cloud call returned.
pub enum CloudDocumentResult {
    /// Plain text, one string per page in page order.
    Pages(Vec<String>),
    /// Markdown, one entry per page in page order (Mistral, Datalab) -
    /// imported as real headings, lists, tables and bold/italic rather than
    /// showing the Markdown symbols as text.
    Markdown(Vec<MarkdownPage>),
    /// A finished document (Docling's JSON, already converted).
    Structured(scanmaster_core::Document),
    /// A real Word document (Mathpix's DOCX conversion) - imported through
    /// `scanmaster_core::docx::read_docx`, which keeps headings, lists,
    /// tables, bold/italic and page breaks that the text path flattens.
    Docx(Vec<u8>),
}

impl CloudDocumentCall {
    /// `on_part(done, total)` is called before each part when a large PDF
    /// has to be sent in several parts (currently Mistral only).
    /// The result, plus a warning when only part of the document came back
    /// (a multi-part Mistral import whose later part failed keeps the pages
    /// already read - and paid for - instead of discarding them).
    pub fn run(&self, pdf_bytes: &[u8], on_part: &dyn Fn(u32, u32)) -> Result<(CloudDocumentResult, Option<String>), String> {
        match self {
            CloudDocumentCall::Mistral { api_key, model } => mistral_ocr_document(pdf_bytes, api_key, model, on_part)
                .map(|(pages, warning)| (CloudDocumentResult::Markdown(pages), warning)),
            CloudDocumentCall::Mathpix { app_id, app_key } => mathpix_ocr_document(pdf_bytes, app_id, app_key).map(|r| (r, None)),
            CloudDocumentCall::Datalab { api_key } => datalab_ocr_document(pdf_bytes, api_key).map(|pages| {
                (CloudDocumentResult::Markdown(pages.into_iter().map(|markdown| MarkdownPage { markdown, images: Vec::new() }).collect()), None)
            }),
            CloudDocumentCall::Docling { lang, title, cancel } => {
                crate::ocr_docling::convert(pdf_bytes, title, lang, on_part, cancel.as_deref())
                    .map(|doc| (CloudDocumentResult::Structured(doc), None))
            }
        }
    }
}

fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(timeout_secs)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn read_body(response: &mut ureq::http::Response<ureq::Body>) -> String {
    let mut body = String::new();
    let _ = std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut body);
    body
}

fn snippet(body: &str) -> String {
    if body.len() <= 240 { body.to_string() } else { format!("{}…", &body[..240]) }
}

fn image_data_url(image_bytes: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(image_bytes))
}

/// Real bug fixed here (found live, not in review): a multi-page PDF
/// import fires one HTTP request per page in a tight sequential loop with
/// no pacing at all, and these APIs have real per-second/per-minute rate
/// limits (Mistral's own docs: as low as 1 request/second on a lower
/// tier). A 584-page real-world import came back with every single page
/// blank - the first page (or an early one) hit `429 rate_limited`, and
/// since nothing retried, every page after it hit the exact same limit
/// immediately too, and `pdf_render.rs`'s per-page `unwrap_or_default()`
/// silently swallowed all 584 errors with zero indication to the user.
/// Retries a 429 up to `MAX_RETRIES` times, honoring a real `Retry-After`
/// header when the server sends one (capped at 60s so one page can't
/// stall an import indefinitely), falling back to exponential backoff
/// (2s/4s/8s/16s) otherwise.
const MAX_RETRIES: u32 = 4;

fn backoff_for_attempt(attempt: u32, retry_after_header: Option<&str>) -> std::time::Duration {
    if let Some(secs) = retry_after_header.and_then(|s| s.trim().parse::<u64>().ok()) {
        return std::time::Duration::from_secs(secs.min(60));
    }
    std::time::Duration::from_secs(2u64.saturating_pow(attempt).min(30))
}

/// Retries for whole-document calls. A document call can be hundreds of pages,
/// and providers limit pages per minute: after a 206-page Mistral part, the
/// next part got `429 rate_limited` and the quick policy's ~30s of waiting
/// wasn't enough for the per-minute window to reset (real report, 584-page
/// book). This waits 15s, 30s, then 60s steps - about five minutes in all -
/// honoring a Retry-After of up to two minutes.
const PATIENT_MAX_RETRIES: u32 = 6;

fn patient_backoff_for_attempt(attempt: u32, retry_after_header: Option<&str>) -> std::time::Duration {
    if let Some(secs) = retry_after_header.and_then(|s| s.trim().parse::<u64>().ok()) {
        return std::time::Duration::from_secs(secs.clamp(1, 120));
    }
    std::time::Duration::from_secs(match attempt {
        0 => 15,
        1 => 30,
        _ => 60,
    })
}

/// The Mistral OCR model presets offered in Preferences, verified against a
/// real account's `GET /v1/models` (2026-09-24). Mistral's IDs use hyphens
/// (`mistral-ocr-4-1`); `mistral-ocr-latest` tracks the newest model.
/// Preferences' Refresh button pulls the live list, since Mistral adds and
/// retires models over time.
pub const MISTRAL_OCR_MODEL_PRESETS: &[&str] = &["mistral-ocr-latest", "mistral-ocr-4-1", "mistral-ocr-4-0", "mistral-ocr-3"];

/// Maps model names an earlier build offered as presets, which Mistral
/// rejects with "Invalid model", to their real equivalents. Anything else
/// is passed through unchanged (trimmed; empty means `mistral-ocr-latest`).
pub fn normalize_mistral_ocr_model(model: &str) -> String {
    match model.trim() {
        "" | "mistral-ocr-2505" => "mistral-ocr-latest",
        "mistral-ocr-4.1" => "mistral-ocr-4-1",
        "mistral-ocr-4.0" => "mistral-ocr-4-0",
        "mistral-ocr-3-25.12" => "mistral-ocr-3",
        other => other,
    }
    .to_string()
}

/// Lists the OCR-capable model IDs this Mistral key can use
/// (`GET /v1/models`, keeping models whose `capabilities.ocr` is true),
/// with `mistral-ocr-latest` first and the rest sorted.
pub fn list_mistral_ocr_models(api_key: &str) -> Result<Vec<String>, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Enter a Mistral API key first.".to_string());
    }
    let (status, body) = send_with_retry(|| {
        agent(30)
            .get("https://api.mistral.ai/v1/models")
            .header("Authorization", format!("Bearer {api_key}"))
            .call()
            .map_err(|e| format!("Mistral model list request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mistral HTTP {status}: {}", snippet(&body)));
    }
    let doc: serde_json::Value = serde_json::from_str(&body).map_err(|e| format!("Mistral: invalid JSON response: {e}"))?;
    let mut ids: Vec<String> = doc
        .get("data")
        .and_then(|d| d.as_array())
        .map(|models| {
            models
                .iter()
                .filter(|m| m.pointer("/capabilities/ocr").and_then(|v| v.as_bool()).unwrap_or(false))
                .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids.dedup();
    if let Some(pos) = ids.iter().position(|id| id == "mistral-ocr-latest") {
        let latest = ids.remove(pos);
        ids.insert(0, latest);
    }
    if ids.is_empty() {
        return Err("This Mistral account didn't list any OCR models.".to_string());
    }
    Ok(ids)
}

/// Turns Mistral's `invalid_model` error into something actionable.
fn mistral_error(status: u16, body: &str, model: &str) -> String {
    if status == 400 && body.contains("invalid_model") {
        return format!(
            "Mistral doesn't recognise the OCR model \"{model}\". Pick another in Preferences > Cloud OCR \
             (Refresh loads the models this account can use)."
        );
    }
    format!("Mistral OCR HTTP {status}: {}", snippet(body))
}

fn zero_quota(response: &ureq::http::Response<ureq::Body>) -> bool {
    ["x-ratelimit-limit-req-minute", "x-ratelimit-limit-requests"].iter().any(|name| {
        response.headers().get(*name).and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim() == "0")
    })
}

/// Sends a request (rebuilt fresh by `send_request` on every attempt,
/// since a `ureq::Request` can't be replayed once consumed) and retries a
/// `429` response up to `MAX_RETRIES` times, reading the `Retry-After`
/// header if the server sent one. Returns `(status, body)` for the final
/// attempt (whether that's a success, an exhausted-retries 429, or any
/// other non-429 error - only 429 triggers a retry).
fn send_with_retry(
    send_request: impl FnMut() -> Result<ureq::http::Response<ureq::Body>, String>,
) -> Result<(u16, String), String> {
    send_with_retry_policy(send_request, MAX_RETRIES, backoff_for_attempt).map(|(s, b, _)| (s, b))
}

/// [`send_with_retry`] with the whole-document policy
/// ([`PATIENT_MAX_RETRIES`], [`patient_backoff_for_attempt`]).
fn send_with_patient_retry(
    send_request: impl FnMut() -> Result<ureq::http::Response<ureq::Body>, String>,
) -> Result<(u16, String), String> {
    send_with_retry_policy(send_request, PATIENT_MAX_RETRIES, patient_backoff_for_attempt).map(|(s, b, _)| (s, b))
}

/// Mistral's `x-ratelimit-remaining-ocr-pages-minute` header: OCR pages the
/// account may still send this minute (can be negative after one big call).
fn ocr_pages_remaining(response: &ureq::http::Response<ureq::Body>) -> Option<i64> {
    response
        .headers()
        .get("x-ratelimit-remaining-ocr-pages-minute")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
}

/// Returns `(status, body, OCR pages remaining this minute if reported)`.
fn send_with_retry_policy(
    mut send_request: impl FnMut() -> Result<ureq::http::Response<ureq::Body>, String>,
    max_retries: u32,
    backoff: fn(u32, Option<&str>) -> std::time::Duration,
) -> Result<(u16, String, Option<i64>), String> {
    let mut attempt = 0;
    loop {
        if cancelled() {
            return Err(CANCELLED.to_string());
        }
        let mut response = send_request()?;
        let status = response.status().as_u16();
        // A 429 whose own limit header says the quota is ZERO is an
        // account configuration problem, not transient throttling -
        // confirmed live against a real Mistral workspace reporting
        // `x-ratelimit-limit-req-minute: 0` on every inference endpoint
        // (OCR and chat alike) while its key was otherwise valid. Retrying
        // can never succeed, so stop immediately and say what's wrong.
        if status == 429 && zero_quota(&response) {
            let body = read_body(&mut response);
            return Ok((
                status,
                format!(
                    "this account's rate limit is 0 requests per minute, so every request is refused. \
                     The API key is valid, but the account has no request allowance - check the plan, \
                     billing and workspace limits in the provider's console. ({})",
                    snippet(&body)
                ),
                None,
            ));
        }
        // 502/503/504 are transient server failures (a real Mistral 503
        // "Service unavailable" was seen mid-import); retry them like 429.
        if matches!(status, 429 | 502 | 503 | 504) && attempt < max_retries {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let wait = backoff(attempt, retry_after.as_deref());
            scanmaster_core::logging::log_warn(
                "CloudOcr",
                &format!("HTTP {status}; retry {} of {max_retries} in {}s", attempt + 1, wait.as_secs()),
            );
            let why = if status == 429 { "is limiting requests" } else { "is temporarily unavailable" };
            report_status(&format!(
                "The OCR service {why} (HTTP {status}). Trying again in {} seconds (attempt {} of {max_retries})…",
                wait.as_secs(),
                attempt + 1
            ));
            wait_or_cancel(wait)?;
            attempt += 1;
            continue;
        }
        crate::provider_rate::learn_from_headers(crate::provider_rate::MISTRAL_OCR, response.headers());
        let remaining = ocr_pages_remaining(&response);
        let body = read_body(&mut response);
        return Ok((status, body, remaining));
    }
}

/// Mistral OCR - `POST /v1/ocr`, one page image per call (a page render is
/// already a single PNG, so the multi-page `document_url` form other
/// callers use doesn't apply here). `model` is user-choosable
/// (Preferences > Cloud OCR, `prefs.ocr_mistral_model`) - real gap fixed:
/// Mistral publishes several named OCR model versions (OCR 3/4/4.1, plus
/// dated pins like `mistral-ocr-2505`) with real behavior/pricing
/// differences, and this used to always hardcode `"mistral-ocr-latest"`.
pub fn mistral_ocr(image_bytes: &[u8], api_key: &str, model: &str) -> Result<OcrResult, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Mistral OCR: no API key set (Preferences > Cloud OCR).".to_string());
    }
    pace(crate::provider_rate::MISTRAL_OCR, 1)?;
    let model = normalize_mistral_ocr_model(model);
    let body = serde_json::json!({
        "model": model,
        "document": { "type": "image_url", "image_url": image_data_url(image_bytes) },
    })
    .to_string();
    let (status, resp_body) = send_with_retry(|| {
        agent(90)
            .post("https://api.mistral.ai/v1/ocr")
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("Mistral OCR request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(mistral_error(status, &resp_body, &model));
    }
    let doc: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Mistral OCR: invalid JSON response: {e}"))?;
    let pages = doc
        .get("pages")
        .and_then(|p| p.as_array())
        .ok_or_else(|| "Mistral OCR: response had no 'pages' array".to_string())?;
    let text = pages
        .iter()
        .filter_map(|p| p.get("markdown").and_then(|m| m.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(OcrResult { text, words: Vec::new() })
}

/// Mathpix "Process Images" - `POST /v3/text`.
pub fn mathpix_ocr(image_bytes: &[u8], app_id: &str, app_key: &str) -> Result<OcrResult, String> {
    let app_id = app_id.trim();
    let app_key = app_key.trim();
    if app_id.is_empty() || app_key.is_empty() {
        return Err("Mathpix: app ID/key not set (Preferences > Cloud OCR).".to_string());
    }
    pace(crate::provider_rate::MATHPIX, 1)?;
    let body = serde_json::json!({ "src": image_data_url(image_bytes), "formats": ["text"] }).to_string();
    let (status, resp_body) = send_with_retry(|| {
        agent(60)
            .post("https://api.mathpix.com/v3/text")
            .header("app_id", app_id)
            .header("app_key", app_key)
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("Mathpix request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mathpix HTTP {status}: {}", snippet(&resp_body)));
    }
    let doc: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Mathpix: invalid JSON response: {e}"))?;
    if let Some(err) = doc.get("error").and_then(|e| e.as_str()) {
        if !err.is_empty() {
            return Err(format!("Mathpix error: {err}"));
        }
    }
    let text = doc.get("text").and_then(|t| t.as_str()).unwrap_or_default().to_string();
    Ok(OcrResult { text, words: Vec::new() })
}

/// Datalab's current Convert endpoint - `POST /api/v1/convert`
/// (multipart), then poll `request_check_url` every 2s until `status` is
/// `"complete"`. Unlike Mistral/Mathpix this is a real async job, not a
/// single request/response - the only one of the three that needs a
/// polling loop.
pub fn datalab_ocr(image_bytes: &[u8], api_key: &str) -> Result<OcrResult, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Datalab: no API key set (Preferences > Cloud OCR).".to_string());
    }

    pace(crate::provider_rate::DATALAB, 1)?;
    let boundary = "----ScanMasterBoundary3f7c9a1e5b0d";
    let mut body = Vec::with_capacity(image_bytes.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"page.png\"\r\nContent-Type: image/png\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(image_bytes);
    body.extend_from_slice(b"\r\n");
    for (name, value) in [("output_format", "markdown"), ("mode", "accurate")] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let (status, resp_body) = send_with_retry(|| {
        agent(60)
            .post("https://www.datalab.to/api/v1/convert")
            .header("X-Api-Key", api_key)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])
            .map_err(|e| format!("Datalab request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Datalab HTTP {status}: {}", snippet(&resp_body)));
    }
    let submit: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Datalab: invalid JSON response: {e}"))?;
    if submit.get("success").and_then(|s| s.as_bool()) == Some(false) {
        let err = submit.get("error").and_then(|e| e.as_str()).unwrap_or("unknown error");
        return Err(format!("Datalab: {err}"));
    }
    let check_url = submit
        .get("request_check_url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| "Datalab: response had no request_check_url".to_string())?
        .to_string();

    let markdown = poll_datalab_markdown(&check_url, api_key, 120)?;
    Ok(OcrResult { text: markdown, words: Vec::new() })
}

/// Polls `check_url` every 2s until the job completes, fails, or
/// `deadline_secs` elapses - capped rather than unbounded, same "degrade
/// gracefully instead of blocking forever" contract `LanguageToolServer::
/// ensure_started`'s own 40s cap uses. Returns the raw `markdown` field so
/// callers can either use it as-is (single page) or split it by page
/// (whole-document mode, `datalab_ocr_document`). Split out from
/// `datalab_ocr` so the polling logic itself is unit-testable against a
/// fake server.
fn poll_datalab_markdown(check_url: &str, api_key: &str, deadline_secs: u64) -> Result<String, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(deadline_secs);
    loop {
        wait_or_cancel(std::time::Duration::from_secs(2))?;
        let mut poll_response = agent(30)
            .get(check_url)
            .header("X-Api-Key", api_key)
            .call()
            .map_err(|e| format!("Datalab poll failed: {e}"))?;
        let poll_status = poll_response.status().as_u16();
        let poll_body = read_body(&mut poll_response);
        if !(200..300).contains(&poll_status) {
            return Err(format!("Datalab poll HTTP {poll_status}: {}", snippet(&poll_body)));
        }
        let result: serde_json::Value =
            serde_json::from_str(&poll_body).map_err(|e| format!("Datalab: invalid poll JSON: {e}"))?;
        match result.get("status").and_then(|s| s.as_str()) {
            Some("complete") => {
                return Ok(result.get("markdown").and_then(|m| m.as_str()).unwrap_or_default().to_string());
            }
            Some("failed") => {
                let err = result.get("error").and_then(|e| e.as_str()).unwrap_or("job failed");
                return Err(format!("Datalab: {err}"));
            }
            _ => {
                if std::time::Instant::now() > deadline {
                    return Err("Datalab: timed out waiting for conversion to finish.".to_string());
                }
            }
        }
    }
}

/// Mistral's documented OCR limits are 50 MB and 1,000 pages per document.
/// Parts are kept well under both: a 101.7 MB, 584-page book sent whole (as
/// base64 JSON, ~136 MB) failed live with a 503; split into three ~35 MB
/// parts it fits. Fewer pages per request also bounds each request's
/// server-side processing time.
const MISTRAL_MAX_PART_BYTES: usize = 40_000_000;
/// Pages per part. Mistral also limits OCR pages per minute per account (a
/// real account reported `x-ratelimit-limit-ocr-pages-minute: 125`), and a
/// 206-page part left the next part refused with 429 - so parts stay under
/// that, and `mistral_ocr_document` waits for the minute to reset between
/// parts when the reported budget is too low.
const MISTRAL_MAX_PART_PAGES: u32 = 100;

/// Pages per Mistral part: [`MISTRAL_MAX_PART_PAGES`], or fewer when the
/// speed chosen in Preferences allows fewer pages a minute.
fn mistral_part_pages() -> u32 {
    let allowance = crate::provider_rate::get(crate::provider_rate::MISTRAL_OCR).allowance();
    allowance.map_or(MISTRAL_MAX_PART_PAGES, |a| a.min(MISTRAL_MAX_PART_PAGES))
}

/// Whole-document Mistral OCR. The PDF is split into parts under Mistral's
/// size/page limits (`scanmaster_core::pdf::split_pdf_by_size`); each part
/// is uploaded through the Files API (`POST /v1/files`, purpose `ocr` - raw
/// bytes, no base64 inflation), OCR'd via a short-lived signed URL, then
/// deleted from the account whether or not OCR succeeded. Returns one
/// markdown string per page, in order. `on_part(done, total)` reports
/// progress when there's more than one part.
fn mistral_ocr_document(
    pdf_bytes: &[u8],
    api_key: &str,
    model: &str,
    on_part: &dyn Fn(u32, u32),
) -> Result<(Vec<MarkdownPage>, Option<String>), String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Mistral OCR: no API key set (Preferences > Cloud OCR).".to_string());
    }
    let model = normalize_mistral_ocr_model(model);
    // If the PDF can't be split (e.g. lopdf can't parse it), still try it
    // whole - Mistral may read it fine, and a real size error from Mistral
    // is more useful than a local parse error.
    let parts: Vec<(u32, u32, Vec<u8>)> =
        match scanmaster_core::pdf::split_pdf_by_size(pdf_bytes, MISTRAL_MAX_PART_BYTES, mistral_part_pages()) {
            Ok(chunks) => chunks.into_iter().map(|c| (c.first_page, c.page_count, c.bytes)).collect(),
            Err(e) => {
                scanmaster_core::logging::log_warn("CloudOcr", &format!("Couldn't split PDF for Mistral ({e}); sending it whole"));
                vec![(1, 0, pdf_bytes.to_vec())]
            }
        };
    let total = parts.len() as u32;
    let mut pages = Vec::new();
    let mut budget: Option<i64> = None;
    for (i, (first_page, page_count, part)) in parts.iter().enumerate() {
        if total > 1 {
            on_part(i as u32 + 1, total);
        }
        if let Some(wait) = wait_for_page_budget(budget, *page_count) {
            scanmaster_core::logging::log_info(
                "CloudOcr",
                &format!("Mistral page budget {budget:?} < {page_count} pages; waiting {}s before part {}", wait.as_secs(), i + 1),
            );
            report_status(&format!(
                "Waiting {} seconds for Mistral's pages-per-minute limit before part {} of {total}…",
                wait.as_secs(),
                i + 1
            ));
            if let Err(e) = wait_or_cancel(wait) {
                return Err(e);
            }
        }
        if cancelled() {
            return Err(CANCELLED.to_string());
        }
        pace(crate::provider_rate::MISTRAL_OCR, (*page_count).max(1))?;
        match mistral_ocr_uploaded(part, api_key, &model) {
            Ok((part_pages, remaining)) => {
                budget = remaining;
                pages.extend(part_pages);
            }
            Err(e) if e == CANCELLED => return Err(e),
            Err(e) if i == 0 => {
                return Err(if total > 1 { format!("{e} (part 1 of {total}, starting at page {first_page})") } else { e });
            }
            Err(e) => {
                let warning = partial_import_warning(pages.len(), *first_page, &e);
                scanmaster_core::logging::log_warn("CloudOcr", &warning);
                return Ok((pages, Some(warning)));
            }
        }
    }
    Ok((pages, None))
}

/// How long to wait before sending a part of `pages` pages when Mistral last
/// reported `remaining` OCR pages for this minute: a full minute when the
/// part won't fit (the window resets within it), otherwise not at all.
fn wait_for_page_budget(remaining: Option<i64>, pages: u32) -> Option<std::time::Duration> {
    match remaining {
        Some(r) if r < i64::from(pages.max(1)) => Some(std::time::Duration::from_secs(61)),
        _ => None,
    }
}

/// Warning for a multi-part import that stopped after `pages_done` pages.
fn partial_import_warning(pages_done: usize, failed_from_page: u32, error: &str) -> String {
    format!(
        "Only pages 1 to {pages_done} were imported. Mistral OCR stopped at page {failed_from_page}: {error}\n\n\
         The pages already read have been kept. To get the rest, wait a few minutes, then import the PDF again, \
         or split off the remaining pages and import those."
    )
}

/// Uploads one PDF to the Mistral Files API, OCRs it through a signed URL,
/// and deletes the upload afterwards (even if OCR failed), so documents
/// don't pile up in the user's Mistral account.
fn mistral_ocr_uploaded(pdf: &[u8], api_key: &str, model: &str) -> Result<(Vec<MarkdownPage>, Option<i64>), String> {
    let file_id = mistral_upload_file(pdf, api_key)?;
    let result = mistral_signed_url(&file_id, api_key).and_then(|url| mistral_ocr_url(&url, api_key, model));
    mistral_delete_file(&file_id, api_key);
    result
}

fn mistral_upload_file(pdf: &[u8], api_key: &str) -> Result<String, String> {
    let boundary = "----ScanMasterBoundary5e1b7c3a9d24";
    let mut body = Vec::with_capacity(pdf.len() + 512);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"purpose\"\r\n\r\nocr\r\n").as_bytes());
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"document.pdf\"\r\nContent-Type: application/pdf\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(pdf);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let (status, resp) = send_with_patient_retry(|| {
        agent(600)
            .post("https://api.mistral.ai/v1/files")
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])
            .map_err(|e| format!("Mistral file upload failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mistral file upload HTTP {status}: {}", snippet(&resp)));
    }
    let json: serde_json::Value = serde_json::from_str(&resp).map_err(|e| format!("Mistral upload: invalid JSON response: {e}"))?;
    json.get("id").and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| "Mistral upload: response had no file id".to_string())
}

fn mistral_signed_url(file_id: &str, api_key: &str) -> Result<String, String> {
    let (status, resp) = send_with_patient_retry(|| {
        agent(60)
            .get(format!("https://api.mistral.ai/v1/files/{file_id}/url?expiry=1"))
            .header("Authorization", format!("Bearer {api_key}"))
            .call()
            .map_err(|e| format!("Mistral signed URL request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mistral signed URL HTTP {status}: {}", snippet(&resp)));
    }
    let json: serde_json::Value = serde_json::from_str(&resp).map_err(|e| format!("Mistral signed URL: invalid JSON response: {e}"))?;
    json.get("url").and_then(|v| v.as_str()).map(str::to_string).ok_or_else(|| "Mistral signed URL: response had no url".to_string())
}

fn mistral_delete_file(file_id: &str, api_key: &str) {
    let result = agent(60)
        .delete(format!("https://api.mistral.ai/v1/files/{file_id}"))
        .header("Authorization", format!("Bearer {api_key}"))
        .call();
    if !matches!(&result, Ok(r) if r.status().is_success()) {
        scanmaster_core::logging::log_warn("CloudOcr", "Couldn't delete an uploaded file from the Mistral account");
    }
}

/// `POST /v1/ocr` on an already-uploaded document's signed URL. The
/// response's `pages` array is sorted by each entry's own `index` rather
/// than trusting response order.
fn mistral_ocr_url(url: &str, api_key: &str, model: &str) -> Result<(Vec<MarkdownPage>, Option<i64>), String> {
    let body = serde_json::json!({
        "model": model,
        "document": { "type": "document_url", "document_url": url },
        "include_image_base64": true,
    })
    .to_string();
    let (status, resp_body, remaining) = send_with_retry_policy(|| {
        agent(900)
            .post("https://api.mistral.ai/v1/ocr")
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("Mistral OCR request failed: {e}"))
    }, PATIENT_MAX_RETRIES, patient_backoff_for_attempt)?;
    if !(200..300).contains(&status) {
        return Err(mistral_error(status, &resp_body, model));
    }
    let doc: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Mistral OCR: invalid JSON response: {e}"))?;
    let pages = doc
        .get("pages")
        .and_then(|p| p.as_array())
        .ok_or_else(|| "Mistral OCR: response had no 'pages' array".to_string())?;
    Ok((mistral_markdown_pages(pages), remaining))
}

/// Reads Mistral's `pages` array into `MarkdownPage`s sorted by each page's
/// own `index`, decoding each `images[].image_base64` (with or without a
/// `data:` URI prefix; undecodable images are skipped).
fn mistral_markdown_pages(pages: &[serde_json::Value]) -> Vec<MarkdownPage> {
    let mut indexed: Vec<(i64, MarkdownPage)> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let idx = p.get("index").and_then(|v| v.as_i64()).unwrap_or(i as i64);
            let markdown = p.get("markdown").and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let images = p
                .get("images")
                .and_then(|v| v.as_array())
                .map(|images| {
                    images
                        .iter()
                        .filter_map(|img| {
                            let id = img.get("id")?.as_str()?.to_string();
                            let data = img.get("image_base64")?.as_str()?;
                            let b64 = if data.starts_with("data:") { data.split_once(',')?.1 } else { data };
                            let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
                            Some((id, bytes))
                        })
                        .collect()
                })
                .unwrap_or_default();
            (idx, MarkdownPage { markdown, images })
        })
        .collect();
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, page)| page).collect()
}

/// Whole-document Mathpix OCR via `POST /v3/pdf` (multipart `file` +
/// `options_json`). Asks Mathpix to also convert the result to a Word
/// document (`conversion_formats: {"docx": true}`) and returns that DOCX
/// when the conversion succeeds: it keeps headings, lists, tables,
/// bold/italic and page breaks, which the plain-text path flattens.
///
/// If the DOCX conversion fails or times out, falls back to Mathpix's
/// default `.mmd` text, split into pages on `\pagebreak` (see
/// `split_on_pagebreak_markers`) with common LaTeX wrappers removed.
fn mathpix_ocr_document(pdf_bytes: &[u8], app_id: &str, app_key: &str) -> Result<CloudDocumentResult, String> {
    let app_id = app_id.trim();
    let app_key = app_key.trim();
    if app_id.is_empty() || app_key.is_empty() {
        return Err("Mathpix: app ID/key not set (Preferences > Cloud OCR).".to_string());
    }

    pace(crate::provider_rate::MATHPIX, 1)?;
    let boundary = "----ScanMasterBoundary9a1c4e7f2d63";
    let mut body = Vec::with_capacity(pdf_bytes.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"document.pdf\"\r\nContent-Type: application/pdf\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(pdf_bytes);
    body.extend_from_slice(b"\r\n");
    let options_json = serde_json::json!({
        "include_page_breaks": true,
        "conversion_formats": { "docx": true },
    })
    .to_string();
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"options_json\"\r\n\r\n{options_json}\r\n").as_bytes());
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let (status, resp_body) = send_with_retry(|| {
        agent(300)
            .post("https://api.mathpix.com/v3/pdf")
            .header("app_id", app_id)
            .header("app_key", app_key)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])
            .map_err(|e| format!("Mathpix request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mathpix HTTP {status}: {}", snippet(&resp_body)));
    }
    let submit: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Mathpix: invalid JSON response: {e}"))?;
    let pdf_id = submit
        .get("pdf_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Mathpix: response had no pdf_id".to_string())?
        .to_string();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    wait_for_mathpix(&pdf_id, app_id, app_key, deadline, "/status", "PDF processing")?;
    match wait_for_mathpix(&pdf_id, app_id, app_key, deadline, "/conversion_status/docx/status", "Word conversion")
        .and_then(|()| fetch_mathpix_result(&pdf_id, app_id, app_key, "docx"))
    {
        Ok(docx) if !docx.is_empty() => return Ok(CloudDocumentResult::Docx(docx)),
        Ok(_) => scanmaster_core::logging::log_warn("CloudOcr", "Mathpix returned an empty DOCX; using text result"),
        Err(e) => scanmaster_core::logging::log_warn("CloudOcr", &format!("Mathpix DOCX unavailable ({e}); using text result")),
    }

    let mmd = String::from_utf8_lossy(&fetch_mathpix_result(&pdf_id, app_id, app_key, "mmd")?).into_owned();
    Ok(CloudDocumentResult::Pages(
        split_on_pagebreak_markers(&mmd).into_iter().map(|page| strip_common_latex_wrappers(&page)).collect(),
    ))
}

/// Splits Mathpix's `\pagebreak`-delimited output into one string per
/// page, dropping empty segments: the marker follows every page including
/// the last, so a naive split leaves a trailing empty "page".
fn split_on_pagebreak_markers(text: &str) -> Vec<String> {
    let pages: Vec<String> = text.split("\\pagebreak").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if pages.is_empty() { vec![text.trim().to_string()] } else { pages }
}

/// Unwraps common LaTeX structural/styling commands (`\section*{X}` ->
/// `X`) that Mathpix emits even for ordinary headings and bold text, which
/// a screen reader would otherwise read out literally. Real math (`$x^2$`,
/// `\frac{1}{2}`) is left alone. Nested braces aren't handled - leaving
/// such a command untouched is safer than a wrong unwrap.
fn strip_common_latex_wrappers(text: &str) -> String {
    const WRAPPER_COMMANDS: &[&str] =
        &["section", "subsection", "subsubsection", "paragraph", "textbf", "textit", "emph", "underline", "title"];
    let mut out = text.to_string();
    for cmd in WRAPPER_COMMANDS {
        let pattern = format!(r"(?s)\\{cmd}\*?\{{([^{{}}]*)\}}");
        if let Ok(re) = regex::Regex::new(&pattern) {
            out = re.replace_all(&out, "$1").into_owned();
        }
    }
    out
}

/// Polls `GET /v3/pdf/{pdf_id}` every 3s until the status string at JSON
/// pointer `status_pointer` is `"completed"` (Ok) or `"error"` (Err), or
/// `deadline` passes. Used for both the main OCR status (`/status`) and a
/// requested conversion's status (`/conversion_status/docx/status`), which
/// Mathpix reports separately - the DOCX isn't ready when OCR finishes.
fn wait_for_mathpix(
    pdf_id: &str,
    app_id: &str,
    app_key: &str,
    deadline: std::time::Instant,
    status_pointer: &str,
    what: &str,
) -> Result<(), String> {
    loop {
        let mut poll_response = agent(30)
            .get(format!("https://api.mathpix.com/v3/pdf/{pdf_id}"))
            .header("app_id", app_id)
            .header("app_key", app_key)
            .call()
            .map_err(|e| format!("Mathpix poll failed: {e}"))?;
        let poll_status = poll_response.status().as_u16();
        let poll_body = read_body(&mut poll_response);
        if !(200..300).contains(&poll_status) {
            return Err(format!("Mathpix poll HTTP {poll_status}: {}", snippet(&poll_body)));
        }
        let result: serde_json::Value =
            serde_json::from_str(&poll_body).map_err(|e| format!("Mathpix: invalid poll JSON: {e}"))?;
        match result.pointer(status_pointer).and_then(|s| s.as_str()) {
            Some("completed") => return Ok(()),
            Some("error") => {
                let err = result.get("error").and_then(|e| e.as_str()).unwrap_or("processing error");
                return Err(format!("Mathpix {what} failed: {err}"));
            }
            _ => {
                if std::time::Instant::now() > deadline {
                    return Err(format!("Mathpix: timed out waiting for {what} to finish."));
                }
            }
        }
        wait_or_cancel(std::time::Duration::from_secs(3))?;
    }
}

/// Downloads `GET /v3/pdf/{pdf_id}.{ext}` as raw bytes (the DOCX is
/// binary, so this can't go through the text-only `read_body`).
fn fetch_mathpix_result(pdf_id: &str, app_id: &str, app_key: &str, ext: &str) -> Result<Vec<u8>, String> {
    let mut response = agent(120)
        .get(format!("https://api.mathpix.com/v3/pdf/{pdf_id}.{ext}"))
        .header("app_id", app_id)
        .header("app_key", app_key)
        .call()
        .map_err(|e| format!("Mathpix {ext} download failed: {e}"))?;
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut response.body_mut().as_reader(), &mut bytes)
        .map_err(|e| format!("Mathpix {ext} download failed: {e}"))?;
    if !(200..300).contains(&status) {
        return Err(format!("Mathpix {ext} download HTTP {status}: {}", snippet(&String::from_utf8_lossy(&bytes))));
    }
    Ok(bytes)
}

/// Whole-document Datalab OCR - reuses the same `/api/v1/convert`
/// endpoint `datalab_ocr` already submits to, but with the real PDF bytes
/// as the uploaded file (Datalab's own docs confirm this endpoint takes a
/// whole PDF directly, up to 200MB/7,000 pages - not just single images)
/// and `paginate: true` so the result markdown carries real page
/// boundaries. Datalab's paginate delimiter (confirmed via their own
/// GitHub issue tracker, not guessed) is a horizontal rule of the form
/// `\n\n{page_number}\n` + 48 `-` characters + `\n\n` - `PAGE_DELIMITER`
/// matches that shape without hardcoding a specific page count.
fn datalab_ocr_document(pdf_bytes: &[u8], api_key: &str) -> Result<Vec<String>, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Datalab: no API key set (Preferences > Cloud OCR).".to_string());
    }

    pace(crate::provider_rate::DATALAB, 1)?;
    let boundary = "----ScanMasterBoundary6c2e8a4f19b7";
    let mut body = Vec::with_capacity(pdf_bytes.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"document.pdf\"\r\nContent-Type: application/pdf\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(pdf_bytes);
    body.extend_from_slice(b"\r\n");
    for (name, value) in [("output_format", "markdown"), ("mode", "accurate"), ("paginate", "true")] {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let (status, resp_body) = send_with_retry(|| {
        agent(300)
            .post("https://www.datalab.to/api/v1/convert")
            .header("X-Api-Key", api_key)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])
            .map_err(|e| format!("Datalab request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Datalab HTTP {status}: {}", snippet(&resp_body)));
    }
    let submit: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Datalab: invalid JSON response: {e}"))?;
    if submit.get("success").and_then(|s| s.as_bool()) == Some(false) {
        let err = submit.get("error").and_then(|e| e.as_str()).unwrap_or("unknown error");
        return Err(format!("Datalab: {err}"));
    }
    let check_url = submit
        .get("request_check_url")
        .and_then(|u| u.as_str())
        .ok_or_else(|| "Datalab: response had no request_check_url".to_string())?
        .to_string();

    let markdown = poll_datalab_markdown(&check_url, api_key, 600)?;
    Ok(split_datalab_paginated_markdown(&markdown))
}

/// Splits Datalab's `paginate: true` markdown output on its page-boundary
/// horizontal rule (`\n\n{page_number}\n` + 48 `-` + `\n\n`) using a real
/// regex rather than a fixed dash count guess, so a provider-side
/// whitespace tweak can't silently break the split. Falls back to
/// treating the whole string as one page if no delimiter is found at all
/// (e.g. a single-page document, where there's nothing to delimit) -
/// never drops content by returning an empty page list.
fn split_datalab_paginated_markdown(markdown: &str) -> Vec<String> {
    let re = regex::Regex::new(r"\n{2,}\d+\n-{40,}\n{2,}").expect("static regex is valid");
    let parts: Vec<String> = re.split(markdown).map(|s| s.trim().to_string()).collect();
    if parts.is_empty() { vec![markdown.trim().to_string()] } else { parts }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_mistral_ocr_model_fixes_the_invalid_presets_an_earlier_build_offered() {
        // "mistral-ocr-4.1" was rejected live by Mistral as "Invalid model".
        assert_eq!(normalize_mistral_ocr_model("mistral-ocr-4.1"), "mistral-ocr-4-1");
        assert_eq!(normalize_mistral_ocr_model("mistral-ocr-4.0"), "mistral-ocr-4-0");
        assert_eq!(normalize_mistral_ocr_model("mistral-ocr-3-25.12"), "mistral-ocr-3");
        assert_eq!(normalize_mistral_ocr_model("mistral-ocr-2505"), "mistral-ocr-latest");
        assert_eq!(normalize_mistral_ocr_model("  "), "mistral-ocr-latest");
        assert_eq!(normalize_mistral_ocr_model("mistral-ocr-4-0"), "mistral-ocr-4-0");
    }

    #[test]
    fn mistral_error_explains_an_invalid_model() {
        let body = r#"{"object":"error","message":"Invalid model: foo","type":"invalid_model","code":"1500"}"#;
        let msg = mistral_error(400, body, "foo");
        assert!(msg.contains("doesn't recognise the OCR model \"foo\""), "{msg}");
        assert!(msg.contains("Refresh"), "{msg}");
    }

    #[test]
    fn split_on_pagebreak_markers_drops_the_trailing_empty_segment() {
        // Real bug: Mathpix appends `\pagebreak` AFTER every page
        // including the last, so a naive split on a 1-page document
        // leaves a trailing empty "page" - confirmed live.
        let pages = split_on_pagebreak_markers("Only page content.\\pagebreak");
        assert_eq!(pages, vec!["Only page content."]);
    }

    #[test]
    fn split_on_pagebreak_markers_handles_real_multi_page_text() {
        let pages = split_on_pagebreak_markers("Page one.\\pagebreak\nPage two.\\pagebreak\n");
        assert_eq!(pages, vec!["Page one.", "Page two."]);
    }

    #[test]
    fn strip_common_latex_wrappers_unwraps_a_real_section_heading() {
        // Real bug: a bold-styled run came back as literal
        // `\section*{...}` from Mathpix's default .mmd output - confirmed
        // live against a real account.
        let cleaned = strip_common_latex_wrappers("\\section*{ACCESSIBILITY CLOUD OCR TEST}");
        assert_eq!(cleaned, "ACCESSIBILITY CLOUD OCR TEST");
    }

    #[test]
    fn strip_common_latex_wrappers_leaves_real_math_untouched() {
        let math = "The area is $x^2$ and \\frac{1}{2} of the total.";
        assert_eq!(strip_common_latex_wrappers(math), math);
    }

    #[test]
    fn split_datalab_paginated_markdown_splits_on_the_real_delimiter_shape() {
        let dashes = "-".repeat(48);
        let markdown = format!("Page one content.\n\n1\n{dashes}\n\nPage two content.\n\n2\n{dashes}\n\nPage three content.");
        let pages = split_datalab_paginated_markdown(&markdown);
        assert_eq!(pages, vec!["Page one content.", "Page two content.", "Page three content."]);
    }

    #[test]
    fn split_datalab_paginated_markdown_returns_the_whole_text_as_one_page_when_unpaginated() {
        let pages = split_datalab_paginated_markdown("Just one page, no delimiter at all.");
        assert_eq!(pages, vec!["Just one page, no delimiter at all."]);
    }

    #[test]
    fn mistral_markdown_pages_sorts_by_index_and_decodes_images() {
        let pages = serde_json::json!([
            { "index": 1, "markdown": "second", "images": [] },
            { "index": 0, "markdown": "first ![img-0.jpeg](img-0.jpeg)", "images": [
                { "id": "img-0.jpeg", "image_base64": "data:image/jpeg;base64,AQID" },
                { "id": "img-1.jpeg", "image_base64": "BAUG" },
                { "id": "bad.jpeg", "image_base64": "%%%not base64" },
            ] },
        ]);
        let got = mistral_markdown_pages(pages.as_array().unwrap());
        assert_eq!(got.iter().map(|p| p.markdown.as_str()).collect::<Vec<_>>(), vec!["first ![img-0.jpeg](img-0.jpeg)", "second"]);
        assert_eq!(got[0].images, vec![("img-0.jpeg".to_string(), vec![1, 2, 3]), ("img-1.jpeg".to_string(), vec![4, 5, 6])]);
    }

    #[test]
    fn patient_backoff_waits_long_enough_for_a_per_minute_limit_to_reset() {
        let waits: Vec<u64> = (0..PATIENT_MAX_RETRIES).map(|a| patient_backoff_for_attempt(a, None).as_secs()).collect();
        assert_eq!(waits, vec![15, 30, 60, 60, 60, 60]);
        assert!(waits.iter().sum::<u64>() >= 240, "several minutes in all");
        assert_eq!(patient_backoff_for_attempt(0, Some("90")).as_secs(), 90);
        assert_eq!(patient_backoff_for_attempt(0, Some("9999")).as_secs(), 120);
        assert_eq!(patient_backoff_for_attempt(2, Some("junk")).as_secs(), 60);
    }

    #[test]
    fn wait_or_cancel_returns_early_when_the_import_is_cancelled() {
        use std::sync::{atomic::AtomicBool, Arc};
        let flag = Arc::new(AtomicBool::new(false));
        let statuses = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let seen = statuses.clone();
        let started = std::time::Instant::now();
        let result = with_context(flag.clone(), Box::new(move |s| seen.borrow_mut().push(s.to_string())), || {
            assert!(wait_or_cancel(std::time::Duration::from_millis(50)).is_ok());
            report_status("waiting");
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
            wait_or_cancel(std::time::Duration::from_secs(60))
        });
        assert_eq!(result, Err(CANCELLED.to_string()));
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "a cancel ends a long wait at once");
        assert_eq!(statuses.borrow().as_slice(), ["waiting"]);
        assert!(!cancelled(), "the context ends with the call");
    }

    #[test]
    fn wait_for_page_budget_waits_a_minute_only_when_the_next_part_will_not_fit() {
        assert_eq!(wait_for_page_budget(None, 100), None, "no budget reported yet");
        assert_eq!(wait_for_page_budget(Some(125), 100), None);
        assert_eq!(wait_for_page_budget(Some(25), 100).map(|d| d.as_secs()), Some(61));
        assert_eq!(wait_for_page_budget(Some(-81), 100).map(|d| d.as_secs()), Some(61));
    }

    #[test]
    fn mistral_parts_stay_under_a_125_page_per_minute_account_limit() {
        assert!(MISTRAL_MAX_PART_PAGES < 125);
    }

    #[test]
    fn partial_import_warning_names_the_pages_kept_and_the_cause() {
        let w = partial_import_warning(206, 207, "Mistral OCR HTTP 429: rate limited");
        assert!(w.starts_with("Only pages 1 to 206 were imported. Mistral OCR stopped at page 207: Mistral OCR HTTP 429"), "{w}");
    }

    #[test]
    fn backoff_for_attempt_honors_a_sane_retry_after_header() {
        assert_eq!(backoff_for_attempt(0, Some("5")), std::time::Duration::from_secs(5));
    }

    #[test]
    fn backoff_for_attempt_caps_an_absurd_retry_after_header() {
        assert_eq!(backoff_for_attempt(0, Some("99999")), std::time::Duration::from_secs(60));
    }

    #[test]
    fn backoff_for_attempt_falls_back_to_exponential_when_no_header() {
        assert_eq!(backoff_for_attempt(0, None), std::time::Duration::from_secs(1));
        assert_eq!(backoff_for_attempt(1, None), std::time::Duration::from_secs(2));
        assert_eq!(backoff_for_attempt(2, None), std::time::Duration::from_secs(4));
    }

    #[test]
    fn backoff_for_attempt_ignores_a_garbage_retry_after_header() {
        // Falls back to exponential backoff rather than panicking or hanging
        // forever on an unparseable header value.
        assert_eq!(backoff_for_attempt(0, Some("not-a-number")), std::time::Duration::from_secs(1));
    }

    #[test]
    fn mistral_ocr_refuses_an_empty_key_without_a_network_call() {
        let err = mistral_ocr(b"fake png bytes", "", "mistral-ocr-latest").unwrap_err();
        assert!(err.contains("no API key set"), "unexpected message: {err}");
    }

    #[test]
    fn mathpix_ocr_refuses_missing_credentials_without_a_network_call() {
        let err = mathpix_ocr(b"fake png bytes", "", "somekey").unwrap_err();
        assert!(err.contains("app ID/key not set"), "unexpected message: {err}");
        let err = mathpix_ocr(b"fake png bytes", "someid", "").unwrap_err();
        assert!(err.contains("app ID/key not set"), "unexpected message: {err}");
    }

    #[test]
    fn datalab_ocr_refuses_an_empty_key_without_a_network_call() {
        let err = datalab_ocr(b"fake png bytes", "").unwrap_err();
        assert!(err.contains("no API key set"), "unexpected message: {err}");
    }

    #[test]
    fn image_data_url_is_a_well_formed_base64_png_data_uri() {
        let url = image_data_url(&[137, 80, 78, 71]); // PNG magic bytes
        assert!(url.starts_with("data:image/png;base64,"));
        let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
        let decoded = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        assert_eq!(decoded, vec![137, 80, 78, 71]);
    }
}
