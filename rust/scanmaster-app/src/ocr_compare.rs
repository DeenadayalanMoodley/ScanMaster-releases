//! Reading one page with several OCR engines to compare them (Tools >
//! Compare OCR Results). The engines are those installed or set up here:
//! Windows OCR, Tesseract, PaddleOCR, and the online services whose key is
//! saved (Mistral OCR, Mathpix, Datalab). Docling reads whole documents, not
//! one page picture, so it isn't offered. The comparison itself (lines that
//! differ, the AI request) is `scanmaster_core::ocr_compare`.

use std::time::Instant;

use scanmaster_core::batch_report;
use scanmaster_core::ocr::OcrResult;
use scanmaster_core::ocr_compare::EngineRun;

use crate::pdf_render::OcrEngineChoice;

/// An engine the dialog can offer.
#[derive(Clone)]
pub(crate) struct Candidate {
    /// The checkbox's label, with its keyboard shortcut.
    pub label: String,
    /// The engine's name in results and in what is sent to the AI.
    pub name: String,
    pub engine: OcrEngineChoice,
    /// The picture of the page goes to an online service.
    pub online: bool,
    /// Why it can't be used here, if so.
    pub unavailable: Option<String>,
    pub reports_confidence: bool,
}

fn setting(key: &str) -> String {
    crate::dialogs::pdf_import::cloud_ocr_setting(key)
}

/// Every engine, available or not (an unavailable one says why).
pub(crate) fn candidates() -> Vec<Candidate> {
    let mistral_key = setting("prefs.ocr_mistral_key");
    let mistral_model = crate::ocr_cloud::normalize_mistral_ocr_model(&setting("prefs.ocr_mistral_model"));
    let mathpix = (setting("prefs.ocr_mathpix_app_id"), setting("prefs.ocr_mathpix_app_key"));
    let datalab = setting("prefs.ocr_datalab_key");
    let need_key = |name: &str| Some(format!("{name} needs a key: add it in Tools > Preferences > API Keys."));
    vec![
        Candidate {
            label: "&Windows OCR".into(),
            name: "Windows OCR".into(),
            engine: OcrEngineChoice::Windows,
            online: false,
            unavailable: (!crate::ocr_windows::is_available()).then(|| "Windows OCR isn't available on this computer.".to_string()),
            reports_confidence: false,
        },
        Candidate {
            label: "&Tesseract".into(),
            name: "Tesseract".into(),
            engine: OcrEngineChoice::Tesseract,
            online: false,
            unavailable: (!crate::ocr_tesseract::is_available()).then(|| "Tesseract isn't installed.".to_string()),
            reports_confidence: true,
        },
        Candidate {
            label: "&PaddleOCR".into(),
            name: "PaddleOCR".into(),
            engine: OcrEngineChoice::Paddle,
            online: false,
            unavailable: (!crate::ocr_paddle::is_available()).then(|| "PaddleOCR has nowhere to keep its models.".to_string()),
            reports_confidence: true,
        },
        Candidate {
            label: "&Mistral OCR (online)".into(),
            name: format!("Mistral OCR ({mistral_model})"),
            engine: OcrEngineChoice::Mistral { api_key: mistral_key.clone(), model: mistral_model },
            online: true,
            unavailable: mistral_key.is_empty().then(|| need_key("Mistral OCR")).flatten(),
            reports_confidence: false,
        },
        Candidate {
            label: "Mat&hpix (online)".into(),
            name: "Mathpix".into(),
            engine: OcrEngineChoice::Mathpix { app_id: mathpix.0.clone(), app_key: mathpix.1.clone() },
            online: true,
            unavailable: (mathpix.0.is_empty() || mathpix.1.is_empty()).then(|| need_key("Mathpix")).flatten(),
            reports_confidence: false,
        },
        Candidate {
            label: "Data&lab (online)".into(),
            name: "Datalab".into(),
            engine: OcrEngineChoice::Datalab { api_key: datalab.clone() },
            online: true,
            unavailable: datalab.is_empty().then(|| need_key("Datalab")).flatten(),
            reports_confidence: false,
        },
    ]
}

/// Reads `png` with the engine and times it (blocking; call off the UI thread).
pub(crate) fn run(candidate: &Candidate, png: &[u8], lang: &str) -> EngineRun {
    let start = Instant::now();
    let result: Result<OcrResult, String> = match &candidate.engine {
        OcrEngineChoice::Windows => crate::ocr_windows::recognize_blocking(png, lang),
        OcrEngineChoice::Tesseract => crate::ocr_tesseract::recognize(png, lang),
        OcrEngineChoice::Paddle => crate::ocr_paddle::recognize(png, lang),
        OcrEngineChoice::Mistral { api_key, model } => crate::ocr_cloud::mistral_ocr(png, api_key, model),
        OcrEngineChoice::Mathpix { app_id, app_key } => crate::ocr_cloud::mathpix_ocr(png, app_id, app_key),
        OcrEngineChoice::Datalab { api_key } => crate::ocr_cloud::datalab_ocr(png, api_key),
        _ => Err("This engine can't read a single page here.".to_string()),
    };
    let seconds = start.elapsed().as_secs_f32();
    match result {
        Ok(r) => {
            let confidence = candidate.reports_confidence.then(|| batch_report::quality(&r.words).map(|q| q.mean)).flatten();
            EngineRun { name: candidate.name.clone(), seconds, confidence, text: r.text, error: None }
        }
        Err(e) => EngineRun { name: candidate.name.clone(), seconds, confidence: None, text: String::new(), error: Some(e) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_has_its_own_shortcut_and_a_name() {
        let c = candidates();
        assert_eq!(c.len(), 6);
        let keys: Vec<char> = c.iter().filter_map(|c| c.label.split('&').nth(1).and_then(|s| s.chars().next())).map(|ch| ch.to_ascii_lowercase()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(keys.len(), sorted.len(), "shortcuts repeat: {keys:?}");
        assert!(c.iter().filter(|c| c.online).all(|c| c.label.contains("(online)")), "online engines say so");
    }
}
