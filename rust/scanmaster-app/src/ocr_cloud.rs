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

use base64::Engine as _;
use scanmaster_core::ocr::OcrResult;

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
    let mut response = agent(90)
        .post("https://api.mistral.ai/v1/ocr")
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(|e| format!("Mistral OCR request failed: {e}"))?;
    let status = response.status().as_u16();
    let resp_body = read_body(&mut response);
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
    let mut response = agent(60)
        .post("https://api.mathpix.com/v3/text")
        .header("app_id", app_id)
        .header("app_key", app_key)
        .header("Content-Type", "application/json")
        .send(body)
        .map_err(|e| format!("Mathpix request failed: {e}"))?;
    let status = response.status().as_u16();
    let resp_body = read_body(&mut response);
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

    let mut response = agent(60)
        .post("https://www.datalab.to/api/v1/convert")
        .header("X-Api-Key", api_key)
        .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
        .send(&body[..])
        .map_err(|e| format!("Datalab request failed: {e}"))?;
    let status = response.status().as_u16();
    let resp_body = read_body(&mut response);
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

    poll_datalab_result(&check_url, api_key)
}

/// Polls `check_url` every 2s until the job completes, fails, or 120s
/// elapses - capped rather than unbounded, same "degrade gracefully
/// instead of blocking forever" contract `LanguageToolServer::
/// ensure_started`'s own 40s cap uses. Split out from `datalab_ocr` so the
/// polling logic itself is unit-testable against a fake server.
fn poll_datalab_result(check_url: &str, api_key: &str) -> Result<OcrResult, String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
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
                let text = result.get("markdown").and_then(|m| m.as_str()).unwrap_or_default().to_string();
                return Ok(OcrResult { text, words: Vec::new() });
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

#[cfg(test)]
mod tests {
    use super::*;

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
