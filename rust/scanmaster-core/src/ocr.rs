//! OCR result data shapes - Rust port of `legacy/ScanMaster.Core/Ocr/IOcrEngine.cs`'s
//! `OcrResult`/`OcrWord` records.
//!
//! Only the DATA SHAPE lives here. Every actual OCR engine (Windows OCR via
//! WinRT, PaddleOCR via `oar-ocr`, Tesseract via FFI) is OS/runtime/model-
//! file dependent and lives in `scanmaster-app`, matching this project's
//! established placement rule for `chm.rs`/`pandoc.rs` - real OS-process or
//! native-runtime dependencies don't belong in the OS-independent core
//! crate, only the plain data both sides agree on does.

/// One recognized word with its pixel-space bounding box.
#[derive(Debug, Clone, PartialEq)]
pub struct OcrWord {
    pub text: String,
    /// `(x, y, width, height)` in image pixel coordinates.
    pub bounds: (f32, f32, f32, f32),
    /// `0.0..=1.0`. Not every engine reports a real per-word confidence
    /// (Windows OCR doesn't - see `ocr_windows.rs`'s own note); `1.0` is
    /// used as the "engine doesn't report this" sentinel, matching the C#
    /// original's identical `WindowsOcrEngine.cs` behavior.
    pub confidence: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OcrResult {
    pub text: String,
    pub words: Vec<OcrWord>,
}
