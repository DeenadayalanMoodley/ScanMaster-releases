//! Windows OCR engine - Rust port of `legacy/ScanMaster.Core/Ocr/WindowsOcrEngine.cs`
//! via the `windows-rs` WinRT projection for `Windows.Media.Ocr`.
//!
//! Deliberately the first OCR engine ported (ahead of PaddleOCR/Tesseract):
//! it's built into Windows 10+ with no extra install and no model download,
//! so unlike the Phase 0 PaddleOCR spike (which needed real ONNX models
//! fetched from a GitHub mirror) this one is fully verifiable in a plain
//! dev sandbox with zero network access, using whatever language pack is
//! already on the machine.
//!
//! Real, deliberate simplification vs the C# original, flagged not hidden:
//! `WindowsOcrEngine.cs` reports `Confidence = 1f` for every word too - the
//! WinRT `OcrWord` type genuinely has no confidence property at all
//! (confirmed against the `windows` crate's generated bindings - `OcrWord`
//! only exposes `Text`/`BoundingRect`), so this isn't a Rust-side
//! regression, it's carrying forward a real limitation already present in
//! the engine itself.
//!
//! **Async, not blocking `.get()` - a real API-shape difference from the
//! C# original discovered while porting, not a stylistic choice.** Older
//! `windows-rs` releases exposed a blocking `IAsyncOperation::get()`; this
//! version (`windows` 0.62 / `windows-future` 0.3) does not - the type
//! instead implements `std::future::IntoFuture`, so `.await` is the only
//! public way to drive a WinRT async operation to completion (confirmed by
//! reading `windows-future`'s own source: its blocking `Async::join()` trait
//! is a private, non-`pub`-exported module, `.await`/`IntoFuture` is the
//! only externally-reachable path). `recognize()` is therefore a real async
//! fn; `recognize_blocking()` drives it via a throwaway single-threaded
//! Tokio runtime for callers (like the eventual OCR-dispatch code) that
//! call this from a plain worker thread rather than an existing async
//! context - the WinRT `Completed` handler still wakes the executor
//! correctly from a background OS thread either way.

// Not wired into any menu/command yet - real UI integration (Scan dialog's
// OCR-engine dropdown, matching `OcrDispatcher.cs`) is separate follow-up
// work. Silencing dead-code warnings here rather than leaving them on every
// real build in the meantime.
#![allow(dead_code)]

use scanmaster_core::ocr::{OcrResult, OcrWord};
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

/// Whether Windows OCR is usable at all for `language` (mirrors
/// `WindowsOcrEngine.Available`, which the C# original hardcodes to check
/// `"en"` specifically rather than the caller's actual requested language -
/// preserved as-is here, not "fixed", since it's the real existing
/// behavior being ported, not a new decision).
pub fn is_available() -> bool {
    Language::CreateLanguage(&HSTRING::from("en"))
        .and_then(|lang| OcrEngine::IsLanguageSupported(&lang))
        .unwrap_or(false)
}

/// Blocking wrapper around `recognize()` for callers on a plain worker
/// thread with no ambient async runtime - spins up a throwaway
/// single-threaded Tokio runtime just for this one call.
pub fn recognize_blocking(image_bytes: &[u8], language: &str) -> Result<OcrResult, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start OCR runtime: {e}"))?;
    rt.block_on(recognize(image_bytes, language))
}

pub async fn recognize(image_bytes: &[u8], language: &str) -> Result<OcrResult, String> {
    let wrap = |e: windows::core::Error| e.message();

    let engine = Language::CreateLanguage(&HSTRING::from(language))
        .ok()
        .and_then(|lang| OcrEngine::TryCreateFromLanguage(&lang).ok())
        .or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok())
        .ok_or_else(|| "No OCR language pack available.".to_string())?;

    // Decode image bytes -> SoftwareBitmap. WinRT has no direct
    // "bytes -> SoftwareBitmap" call; the documented path (same one the C#
    // original uses under the hood via `.AsRandomAccessStream()`) is to
    // write the bytes into an `InMemoryRandomAccessStream` via a
    // `DataWriter`, then hand that stream to `BitmapDecoder`.
    let stream = InMemoryRandomAccessStream::new().map_err(wrap)?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(wrap)?;
    writer.WriteBytes(image_bytes).map_err(wrap)?;
    writer.StoreAsync().map_err(wrap)?.await.map_err(wrap)?;
    writer.FlushAsync().map_err(wrap)?.await.map_err(wrap)?;
    writer.DetachStream().map_err(wrap)?;
    stream.Seek(0).map_err(wrap)?;

    let decoder = BitmapDecoder::CreateAsync(&stream).map_err(wrap)?.await.map_err(wrap)?;
    let mut bitmap = decoder.GetSoftwareBitmapAsync().map_err(wrap)?.await.map_err(wrap)?;

    if bitmap.BitmapPixelFormat().map_err(wrap)? != BitmapPixelFormat::Bgra8
        || bitmap.BitmapAlphaMode().map_err(wrap)? != BitmapAlphaMode::Premultiplied
    {
        bitmap = SoftwareBitmap::ConvertWithAlpha(&bitmap, BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)
            .map_err(wrap)?;
    }

    let ocr_result = engine.RecognizeAsync(&bitmap).map_err(wrap)?.await.map_err(wrap)?;

    let mut words = Vec::new();
    let mut text = String::new();
    for line in ocr_result.Lines().map_err(wrap)? {
        for word in line.Words().map_err(wrap)? {
            let r = word.BoundingRect().map_err(wrap)?;
            let word_text = word.Text().map_err(wrap)?.to_string();
            words.push(OcrWord {
                text: word_text.clone(),
                bounds: (r.X, r.Y, r.Width, r.Height),
                confidence: 1.0,
            });
            text.push_str(&word_text);
            text.push(' ');
        }
        text.push('\n');
    }

    Ok(OcrResult { text: text.trim_end().to_string(), words })
}
