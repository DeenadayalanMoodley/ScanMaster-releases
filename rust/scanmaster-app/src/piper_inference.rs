//! Runs a Piper voice's ONNX (VITS) model - Rust port of
//! `legacy/ScanMaster.Core/Speech/Piper/PiperInference.cs`, via the `ort` crate
//! (already a dependency for PaddleOCR) instead of
//! `Microsoft.ML.OnnxRuntime`. Input/output names and shapes confirmed
//! against the real `en_US-lessac-high.onnx` model's own reported
//! signature (`examples/piper_ort_probe.rs`, not assumed from the C#
//! comment alone): `input` int64 `[1,seq]`, `input_lengths` int64 `[1]`,
//! `scales` float32 `[3]` = `[noise_scale, length_scale, noise_w_scale]`,
//! optional `sid` int64 `[1]` for multi-speaker models -> `output` float32
//! `[batch, 1, 1, samples]`.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use ort::session::Session;
use ort::value::Tensor;
use scanmaster_core::piper::{phonemes_to_ids, PiperVoiceConfig};
use std::path::Path;

pub struct PiperInference {
    session: Session,
    pub config: PiperVoiceConfig,
    frontend: Option<scanmaster_core::voicecreator_frontend::VoiceCreatorFrontend>,
}

impl PiperInference {
    pub fn load(onnx_path: &Path, json_path: &Path) -> Result<Self, String> {
        let json = std::fs::read_to_string(json_path)
            .map_err(|e| format!("failed to read {}: {e}", json_path.display()))?;
        let config = PiperVoiceConfig::parse(&json)?;
        let session = Session::builder()
            .map_err(|e| e.to_string())?
            .commit_from_file(onnx_path)
            .map_err(|e| format!("failed to load ONNX model {}: {e}", onnx_path.display()))?;
        let metadata: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let frontend = match metadata.get("phoneme_type").and_then(|v| v.as_str()).unwrap_or("espeak") {
            "text" => {
                let path = onnx_path.with_extension("frontend.json");
                let data = std::fs::read_to_string(&path).map_err(|e| format!("Custom Piper voice requires matching frontend {}: {e}", path.display()))?;
                Some(scanmaster_core::voicecreator_frontend::VoiceCreatorFrontend::parse(&data)?)
            },
            "espeak" => None,
            _ => return Err("Unsupported Piper phoneme type".into()),
        };
        Ok(Self { session, config, frontend })
    }

    pub fn phonemize(&self, text: &str, dll_path: &Path, data_root: &Path) -> Result<Vec<Vec<String>>, String> {
        if let Some(frontend) = &self.frontend {
            Ok(vec![frontend.phonemize(text)?])
        } else {
            crate::piper_espeak::phonemize(dll_path, data_root, &self.config.espeak_voice, text)
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    /// Synthesizes already-phonemized text (one sentence's worth of
    /// phonemes) into raw float32 PCM at `sample_rate()` - direct
    /// equivalent of `PiperInference.Synthesize`.
    pub fn synthesize(
        &mut self,
        phonemes: &[String],
        speaker_id: Option<i64>,
        length_scale_override: Option<f32>,
    ) -> Result<Vec<f32>, String> {
        if self.frontend.is_some() {
            for symbol in ["^", "_", "$"].into_iter().chain(phonemes.iter().map(String::as_str)) {
                if !self.config.phoneme_id_map.get(symbol).is_some_and(|ids| !ids.is_empty()) {
                    return Err(format!("Custom frontend produced a symbol absent from the voice model: {symbol}"));
                }
            }
        }
        let ids = phonemes_to_ids(phonemes, &self.config.phoneme_id_map);
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let seq_len = ids.len() as i64;

        let input = Tensor::from_array(([1i64, seq_len], ids)).map_err(|e| e.to_string())?;
        let lengths = Tensor::from_array(([1i64], vec![seq_len])).map_err(|e| e.to_string())?;
        let scales = Tensor::from_array((
            [3i64],
            vec![
                self.config.noise_scale,
                length_scale_override.unwrap_or(self.config.length_scale),
                self.config.noise_w_scale,
            ],
        ))
        .map_err(|e| e.to_string())?;

        let outputs = if self.config.num_speakers > 1 {
            let sid = Tensor::from_array(([1i64], vec![speaker_id.unwrap_or(0)])).map_err(|e| e.to_string())?;
            self.session
                .run(ort::inputs![
                    "input" => input,
                    "input_lengths" => lengths,
                    "scales" => scales,
                    "sid" => sid,
                ])
                .map_err(|e| e.to_string())?
        } else {
            self.session
                .run(ort::inputs![
                    "input" => input,
                    "input_lengths" => lengths,
                    "scales" => scales,
                ])
                .map_err(|e| e.to_string())?
        };

        let (_shape, data) = outputs[0].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        Ok(data.to_vec())
    }
}
