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
use scanmaster_core::ocr::OcrResult;

/// Real fix, not a workaround: routes a cloud-engine PDF import through
/// each provider's own whole-document endpoint first (one HTTP call,
/// immune to per-page rate limiting), falling back to the old
/// render-every-page-then-OCR-each-one path only if that fails (e.g. a
/// provider-side size/page limit, or a transient outage) - so an import
/// that used to be "584 rate-limited blank pages" now either succeeds in
/// one shot or degrades to the slower-but-still-working per-page path,
/// never silently blank.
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
        _ => None,
    }
}

pub enum CloudDocumentCall {
    Mistral { api_key: String, model: String },
    Mathpix { app_id: String, app_key: String },
    Datalab { api_key: String },
}

impl CloudDocumentCall {
    /// Runs the whole-document call. Returns one string per page, in page
    /// order.
    pub fn run(&self, pdf_bytes: &[u8]) -> Result<Vec<String>, String> {
        match self {
            CloudDocumentCall::Mistral { api_key, model } => mistral_ocr_document(pdf_bytes, api_key, model),
            CloudDocumentCall::Mathpix { app_id, app_key } => mathpix_ocr_document(pdf_bytes, app_id, app_key),
            CloudDocumentCall::Datalab { api_key } => datalab_ocr_document(pdf_bytes, api_key),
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

/// Sends a request (rebuilt fresh by `send_request` on every attempt,
/// since a `ureq::Request` can't be replayed once consumed) and retries a
/// `429` response up to `MAX_RETRIES` times, reading the `Retry-After`
/// header if the server sent one. Returns `(status, body)` for the final
/// attempt (whether that's a success, an exhausted-retries 429, or any
/// other non-429 error - only 429 triggers a retry).
fn zero_quota(response: &ureq::http::Response<ureq::Body>) -> bool {
    ["x-ratelimit-limit-req-minute", "x-ratelimit-limit-requests"].iter().any(|name| {
        response.headers().get(*name).and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim() == "0")
    })
}

fn send_with_retry(
    mut send_request: impl FnMut() -> Result<ureq::http::Response<ureq::Body>, String>,
) -> Result<(u16, String), String> {
    let mut attempt = 0;
    loop {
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
            ));
        }
        if status == 429 && attempt < MAX_RETRIES {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            std::thread::sleep(backoff_for_attempt(attempt, retry_after.as_deref()));
            attempt += 1;
            continue;
        }
        let body = read_body(&mut response);
        return Ok((status, body));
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
    let model = if model.trim().is_empty() { "mistral-ocr-latest" } else { model.trim() };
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
        return Err(format!("Mistral OCR HTTP {status}: {}", snippet(&resp_body)));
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
        std::thread::sleep(std::time::Duration::from_secs(2));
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

fn pdf_data_url(pdf_bytes: &[u8]) -> String {
    format!("data:application/pdf;base64,{}", base64::engine::general_purpose::STANDARD.encode(pdf_bytes))
}

/// Whole-document Mistral OCR - same `/v1/ocr` endpoint as `mistral_ocr`,
/// but `document.type` is `"document_url"` with a `data:application/pdf`
/// URI instead of `"image_url"` with a `data:image/png` one. Confirmed
/// against Mistral's own docs/examples before writing (not guessed): a
/// base64 PDF uses `{"type": "document_url", "document_url":
/// "data:application/pdf;base64,<...>"}`, the exact same data-URI
/// convention as the image case, just a different MIME prefix. The
/// response's `pages` array already covers the whole document in one
/// call, each entry carrying its own `index` - sorted by that field
/// rather than assumed to arrive in order, then returned as one string
/// per page. Timeout is much longer than the single-page call's 90s
/// since Mistral processes every page of a potentially large document
/// before responding at all.
fn mistral_ocr_document(pdf_bytes: &[u8], api_key: &str, model: &str) -> Result<Vec<String>, String> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err("Mistral OCR: no API key set (Preferences > Cloud OCR).".to_string());
    }
    let model = if model.trim().is_empty() { "mistral-ocr-latest" } else { model.trim() };
    let body = serde_json::json!({
        "model": model,
        "document": { "type": "document_url", "document_url": pdf_data_url(pdf_bytes) },
    })
    .to_string();
    let (status, resp_body) = send_with_retry(|| {
        agent(300)
            .post("https://api.mistral.ai/v1/ocr")
            .header("Authorization", format!("Bearer {api_key}"))
            .header("Content-Type", "application/json")
            .send(&body)
            .map_err(|e| format!("Mistral OCR request failed: {e}"))
    })?;
    if !(200..300).contains(&status) {
        return Err(format!("Mistral OCR HTTP {status}: {}", snippet(&resp_body)));
    }
    let doc: serde_json::Value =
        serde_json::from_str(&resp_body).map_err(|e| format!("Mistral OCR: invalid JSON response: {e}"))?;
    let pages = doc
        .get("pages")
        .and_then(|p| p.as_array())
        .ok_or_else(|| "Mistral OCR: response had no 'pages' array".to_string())?;
    Ok(sorted_pages_by_index(pages, "markdown"))
}

/// Reads `field` (a markdown/text string) out of each element of a
/// provider's `pages` array, sorted by that element's own `index` (rather
/// than trusting response order) - shared by whichever whole-document
/// callers get a real per-page array back instead of one big blob to
/// split themselves.
fn sorted_pages_by_index(pages: &[serde_json::Value], field: &str) -> Vec<String> {
    let mut indexed: Vec<(i64, String)> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let idx = p.get("index").and_then(|v| v.as_i64()).unwrap_or(i as i64);
            let text = p.get(field).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            (idx, text)
        })
        .collect();
    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, text)| text).collect()
}

/// Whole-document Mathpix OCR - `POST /v3/pdf` (multipart: `file` +
/// `options_json`), poll `GET /v3/pdf/{id}` until `status` is
/// `"completed"`/`"error"`, then `GET /v3/pdf/{id}.mmd` for the combined
/// Markdown result. `include_page_breaks: true` makes Mathpix insert a
/// literal `\pagebreak` marker between each page's content in that
/// result (confirmed via Mathpix's own docs) - the only page-boundary
/// signal this endpoint gives, so that's what's split on.
///
/// Real, deliberate choice made after testing the alternative live:
/// Mathpix's `conversion_formats: {"md": true}` option produces cleaner,
/// non-LaTeX text, but converting to standard Markdown does NOT reliably
/// preserve the `\pagebreak` markers (confirmed live: a real 2-page test
/// document came back as a single merged page from `.md`, vs. correctly
/// split from `.mmd`) - and needs a second, separately-polled async
/// conversion phase on top. Staying on `.mmd` keeps real page-splitting
/// working and needs only one polling phase; `strip_common_latex_wrappers`
/// below cleans up the worst screen-reader-unfriendly artifacts (a styled
/// run coming back as literal `\section*{...}` instead of its plain
/// text, confirmed live on a real bold heading) without the conversion
/// endpoint's page-loss tradeoff.
///
/// **Known real limitation, not silently swallowed**: `\pagebreak`
/// insertion depends on Mathpix's own server-side page-detection actually
/// firing per page, which doesn't always happen - confirmed live on a
/// genuinely well-formed 2-page test PDF, whose `.mmd` result came back
/// as both pages' text concatenated with only ONE trailing marker for
/// the whole document (not the "N pages -> N markers" their own docs
/// describe). When that happens, `split_on_pagebreak_markers` correctly
/// falls back to treating the whole result as one page rather than
/// guessing at a wrong split - all the text still comes through
/// correctly, just without per-page boundaries. A real scanned book is
/// more likely to trigger Mathpix's page detection than a minimal
/// synthetic test file; not chased further since it's a server-side
/// detection accuracy question, not something client-side parsing can
/// fix.
fn mathpix_ocr_document(pdf_bytes: &[u8], app_id: &str, app_key: &str) -> Result<Vec<String>, String> {
    let app_id = app_id.trim();
    let app_key = app_key.trim();
    if app_id.is_empty() || app_key.is_empty() {
        return Err("Mathpix: app ID/key not set (Preferences > Cloud OCR).".to_string());
    }

    let boundary = "----ScanMasterBoundary9a1c4e7f2d63";
    let mut body = Vec::with_capacity(pdf_bytes.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"document.pdf\"\r\nContent-Type: application/pdf\r\n\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(pdf_bytes);
    body.extend_from_slice(b"\r\n");
    // Real bug found and fixed live: `include_page_breaks` inserts a
    // marker AFTER every page including the last, so naively splitting on
    // it leaves a trailing empty segment (confirmed live: a real 1-page
    // test PDF came back as 2 "pages", the second one blank) -
    // `split_on_pagebreak_markers` below drops empty segments to fix this.
    let options_json = serde_json::json!({ "include_page_breaks": true }).to_string();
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

    let mmd = poll_mathpix_pdf_result(&pdf_id, app_id, app_key, 600)?;
    Ok(split_on_pagebreak_markers(&mmd).into_iter().map(|page| strip_common_latex_wrappers(&page)).collect())
}

/// Splits Mathpix's `\pagebreak`-delimited output into one string per
/// page, dropping empty segments - real bug fixed: the marker is
/// appended AFTER every page including the last, so a naive split leaves
/// a trailing empty "page" (confirmed live on a real 1-page document).
fn split_on_pagebreak_markers(text: &str) -> Vec<String> {
    let pages: Vec<String> = text.split("\\pagebreak").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if pages.is_empty() { vec![text.trim().to_string()] } else { pages }
}

/// Strips the small set of LaTeX/Mathpix-Markdown wrapper commands that
/// show up even on completely ordinary text (headings, bold/italic runs)
/// - confirmed live: a single bold-styled heading came back as literal
/// `\section*{ACCESSIBILITY CLOUD OCR TEST}`, which a screen reader would
/// read character-by-character as gibberish. Deliberately narrow: only
/// unwraps `\command{...}`/`\command*{...}` down to its inner text for a
/// fixed list of common structural/styling commands - real math
/// (`$x^2$`, `\frac{1}{2}`, etc.) is left untouched, since Mathpix's
/// whole reason for existing is STEM content and there's no way to make
/// genuine math notation read naturally as plain text without losing the
/// mathematical meaning entirely.
fn strip_common_latex_wrappers(text: &str) -> String {
    const WRAPPER_COMMANDS: &[&str] =
        &["section", "subsection", "subsubsection", "paragraph", "textbf", "textit", "emph", "underline", "title"];
    let mut out = text.to_string();
    for cmd in WRAPPER_COMMANDS {
        // `\cmd{...}` or `\cmd*{...}` -> just `...`. `(?s)` lets `.` match
        // newlines (a wrapped block can legitimately span lines); `[^{}]*`
        // deliberately doesn't handle nested braces - good enough for the
        // plain single-run case this exists for, and leaving a genuinely
        // nested command alone (not mangling it) is safer than a wrong
        // "fix".
        let pattern = format!(r"(?s)\\{cmd}\*?\{{([^{{}}]*)\}}");
        if let Ok(re) = regex::Regex::new(&pattern) {
            out = re.replace_all(&out, "$1").into_owned();
        }
    }
    out
}

/// Polls `GET /v3/pdf/{pdf_id}` every 3s until `status` is `"completed"`
/// or `"error"` (per Mathpix's own documented status values - `received`/
/// `loaded`/`split` all mean "still working"), then fetches the combined
/// `.mmd` (Mathpix Markdown) result. `deadline_secs` is generous (default
/// caller passes 600 = 10 minutes) since a real multi-hundred-page
/// document can take a while server-side.
fn poll_mathpix_pdf_result(pdf_id: &str, app_id: &str, app_key: &str, deadline_secs: u64) -> Result<String, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(deadline_secs);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3));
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
        match result.get("status").and_then(|s| s.as_str()) {
            Some("completed") => break,
            Some("error") => {
                let err = result.get("error").and_then(|e| e.as_str()).unwrap_or("processing error");
                return Err(format!("Mathpix: {err}"));
            }
            _ => {
                if std::time::Instant::now() > deadline {
                    return Err("Mathpix: timed out waiting for PDF processing to finish.".to_string());
                }
            }
        }
    }

    let mut mmd_response = agent(60)
        .get(format!("https://api.mathpix.com/v3/pdf/{pdf_id}.mmd"))
        .header("app_id", app_id)
        .header("app_key", app_key)
        .call()
        .map_err(|e| format!("Mathpix result fetch failed: {e}"))?;
    let mmd_status = mmd_response.status().as_u16();
    let mmd_body = read_body(&mut mmd_response);
    if !(200..300).contains(&mmd_status) {
        return Err(format!("Mathpix result fetch HTTP {mmd_status}: {}", snippet(&mmd_body)));
    }
    Ok(mmd_body)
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
    fn sorted_pages_by_index_orders_by_the_real_index_field_not_array_order() {
        let pages = serde_json::json!([
            { "index": 2, "markdown": "second" },
            { "index": 0, "markdown": "zeroth" },
            { "index": 1, "markdown": "first" },
        ]);
        let sorted = sorted_pages_by_index(pages.as_array().unwrap(), "markdown");
        assert_eq!(sorted, vec!["zeroth", "first", "second"]);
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
