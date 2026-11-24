//! Runs the actual Kokoro ONNX model - Rust port of
//! `legacy/ScanMaster.Core/Speech/Kokoro/KokoroInference.cs`, via the `ort` crate
//! (already a dependency for PaddleOCR/Piper) instead of
//! `Microsoft.ML.OnnxRuntime`. Input/output tensor names and shapes
//! confirmed against the real `kokoro-v1.0.onnx` model's own reported
//! signature before writing this (not assumed from the C# comment alone):
//! `tokens` int64 `[1,seq]`, `style` float32 `[1,256]`, `speed` float32
//! `[1]` -> `audio` float32 `[-1]` at 24kHz - matched exactly.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use ort::session::Session;
use ort::value::Tensor;
use scanmaster_core::kokoro::vocab;
use scanmaster_core::kokoro::KokoroVoicePack;
use std::path::Path;

pub const SAMPLE_RATE: u32 = 24000;
const MAX_PHONEME_LENGTH: usize = 510;

pub struct KokoroInference {
    session: Session,
    voices: KokoroVoicePack,
}

impl KokoroInference {
    pub fn load(model_path: &Path, voices_path: &Path) -> Result<Self, String> {
        let session = Session::builder()
            .map_err(|e| e.to_string())?
            .commit_from_file(model_path)
            .map_err(|e| format!("failed to load ONNX model {}: {e}", model_path.display()))?;
        let voices = KokoroVoicePack::load(voices_path)?;
        Ok(Self { session, voices })
    }

    pub fn voice_ids(&self) -> Vec<&str> {
        self.voices.voice_ids()
    }

    /// Synthesizes `phonemes` (as produced by `KokoroG2P::phonemize`) with
    /// the given voice and speed multiplier (1.0 = normal). Returns raw
    /// float32 PCM samples at 24kHz.
    pub fn synthesize(&mut self, phonemes: &str, voice_id: &str, speed: f32) -> Result<Vec<f32>, String> {
        let phonemes = if phonemes.chars().count() > MAX_PHONEME_LENGTH {
            phonemes.chars().take(MAX_PHONEME_LENGTH).collect::<String>()
        } else {
            phonemes.to_string()
        };

        let mut ids = vocab::tokenize(&phonemes);
        if ids.len() > MAX_PHONEME_LENGTH {
            ids.truncate(MAX_PHONEME_LENGTH);
        }

        let style = self.voices.style_for(voice_id, ids.len())?.to_vec();

        let mut padded = Vec::with_capacity(ids.len() + 2);
        padded.push(0i64);
        padded.extend_from_slice(&ids);
        padded.push(0i64);
        let seq_len = padded.len() as i64;

        let tokens_tensor = Tensor::from_array(([1i64, seq_len], padded)).map_err(|e| e.to_string())?;
        let style_len = style.len() as i64;
        let style_tensor = Tensor::from_array(([1i64, style_len], style)).map_err(|e| e.to_string())?;
        let speed_tensor = Tensor::from_array(([1i64], vec![speed])).map_err(|e| e.to_string())?;

        let outputs = self
            .session
            .run(ort::inputs![
                "tokens" => tokens_tensor,
                "style" => style_tensor,
                "speed" => speed_tensor,
            ])
            .map_err(|e| e.to_string())?;

        let (_shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        Ok(data.to_vec())
    }
}
