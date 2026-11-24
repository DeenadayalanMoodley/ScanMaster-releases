//! Runs the actual Supertonic ONNX pipeline (4 chained models: duration
//! predictor, text encoder, iterative-denoising vector estimator,
//! vocoder) - Rust port of the ONNX-`Session`-driving half of
//! `legacy/ScanMaster.Core/Speech/SupertonicInference.cs` (itself a port of
//! Supertone Inc.'s MIT-licensed reference implementation). Text
//! preprocessing/chunking/voice-style parsing is pure and lives in
//! `scanmaster_core::supertonic` instead; this module only holds the 4
//! `ort::Session`s and the iterative-denoising loop.
//!
//! Input/output tensor names and shapes for all 4 models were read
//! directly off the real downloaded ONNX files
//! (`examples/supertonic_ort_probe.rs`, since deleted after use) before
//! writing this, not assumed from the C# comment alone - they matched
//! exactly: `duration_predictor` (`text_ids`/`style_dp`/`text_mask` ->
//! `duration`), `text_encoder` (`text_ids`/`style_ttl`/`text_mask` ->
//! `text_emb`), `vector_estimator` (`noisy_latent`/`text_emb`/`style_ttl`/
//! `latent_mask`/`text_mask`/`current_step`/`total_step` ->
//! `denoised_latent`), `vocoder` (`latent` -> `wav_tts`). The
//! `vector_estimator`'s real `noisy_latent`/`denoised_latent` channel
//! dimension (144) also confirmed the config's `latent_dim (24) *
//! chunk_compress_factor (6) = 144` derivation is correct, not just
//! plausible.
//!
//! Scoped to batch-size-1 (single-speaker sequential synthesis) throughout,
//! the only path `SupertonicEngine.cs` actually uses (`Call`/`CallChunk`
//! are always bsz=1). The C# original's own batch-N generality is real but
//! unexercised code, not carried forward here as unnecessary surface.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use ort::session::Session;
use ort::value::Tensor;
use rand::Rng;
use scanmaster_core::supertonic::{self, SupertonicConfig, SupertonicStyle, UnicodeIndexer};
use std::f64::consts::PI;
use std::path::Path;

pub struct SupertonicInference {
    cfg: SupertonicConfig,
    indexer: UnicodeIndexer,
    dp: Session,
    text_enc: Session,
    vec_est: Session,
    vocoder: Session,
}

impl SupertonicInference {
    pub fn load(onnx_dir: &Path) -> Result<Self, String> {
        let cfg_json = std::fs::read_to_string(onnx_dir.join("tts.json")).map_err(|e| e.to_string())?;
        let cfg = SupertonicConfig::parse(&cfg_json)?;
        let indexer_json = std::fs::read_to_string(onnx_dir.join("unicode_indexer.json")).map_err(|e| e.to_string())?;
        let indexer = UnicodeIndexer::parse(&indexer_json)?;

        let load = |name: &str| -> Result<Session, String> {
            Session::builder().map_err(|e| e.to_string())?.commit_from_file(onnx_dir.join(name)).map_err(|e| e.to_string())
        };
        Ok(Self {
            cfg,
            indexer,
            dp: load("duration_predictor.onnx")?,
            text_enc: load("text_encoder.onnx")?,
            vec_est: load("vector_estimator.onnx")?,
            vocoder: load("vocoder.onnx")?,
        })
    }

    pub fn sample_rate(&self) -> i64 {
        self.cfg.sample_rate
    }

    pub fn load_style(json: &str) -> Result<SupertonicStyle, String> {
        supertonic::load_voice_style(json)
    }

    /// Synthesizes `text` in one shot, splitting into synthesis-friendly
    /// chunks and stitching the results with real inter-chunk silence -
    /// direct port of `SupertonicTextToSpeech.Call`.
    pub fn synthesize(
        &mut self,
        text: &str,
        lang: &str,
        style: &SupertonicStyle,
        total_step: i32,
        speed: f32,
        silence_duration: f32,
    ) -> Result<(Vec<f32>, f32), String> {
        if style.ttl_shape[0] != 1 {
            return Err("Single-speaker TTS requires batch-size 1 style".to_string());
        }
        let chunks = supertonic::chunk_text(text, supertonic::max_chunk_len(lang));
        let mut wav_out: Vec<f32> = Vec::new();
        let mut dur_total = 0.0f32;

        for chunk in &chunks {
            let (w, d) = self.synthesize_chunk(chunk, lang, style, total_step, speed)?;
            if wav_out.is_empty() {
                wav_out = w;
                dur_total = d;
            } else {
                wav_out.extend(std::iter::repeat(0.0f32).take((silence_duration * self.cfg.sample_rate as f32) as usize));
                wav_out.extend(w);
                dur_total += d + silence_duration;
            }
        }
        Ok((wav_out, dur_total))
    }

    /// Synthesizes a single already-chunked piece of text - direct port of
    /// `SupertonicTextToSpeech.CallChunk`.
    pub fn synthesize_chunk(
        &mut self,
        chunk_text: &str,
        lang: &str,
        style: &SupertonicStyle,
        total_step: i32,
        speed: f32,
    ) -> Result<(Vec<f32>, f32), String> {
        if style.ttl_shape[0] != 1 {
            return Err("Single-speaker TTS requires batch-size 1 style".to_string());
        }

        let (text_ids, text_mask, seq_len) =
            supertonic::text_to_ids(&self.indexer, &[chunk_text.to_string()], &[lang.to_string()])?;
        let seq_len = seq_len as i64;

        let text_ids_flat: Vec<i64> = text_ids[0].clone();
        let text_mask_flat: Vec<f32> = text_mask[0].clone();

        let text_ids_tensor = Tensor::from_array(([1i64, seq_len], text_ids_flat.clone())).map_err(|e| e.to_string())?;
        let text_mask_tensor =
            Tensor::from_array(([1i64, 1i64, seq_len], text_mask_flat.clone())).map_err(|e| e.to_string())?;
        let style_dp_tensor = Tensor::from_array((style.dp_shape.clone(), style.dp.clone())).map_err(|e| e.to_string())?;

        // 1. Duration predictor.
        let dp_out = self
            .dp
            .run(ort::inputs![
                "text_ids" => text_ids_tensor,
                "style_dp" => style_dp_tensor,
                "text_mask" => text_mask_tensor,
            ])
            .map_err(|e| e.to_string())?;
        let (_dshape, dur_raw) = dp_out["duration"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        let duration: f32 = dur_raw.first().copied().unwrap_or(0.0) / speed;
        drop(dp_out);

        // 2. Text encoder.
        let text_ids_tensor2 = Tensor::from_array(([1i64, seq_len], text_ids_flat.clone())).map_err(|e| e.to_string())?;
        let text_mask_tensor2 =
            Tensor::from_array(([1i64, 1i64, seq_len], text_mask_flat.clone())).map_err(|e| e.to_string())?;
        let style_ttl_tensor = Tensor::from_array((style.ttl_shape.clone(), style.ttl.clone())).map_err(|e| e.to_string())?;
        let enc_out = self
            .text_enc
            .run(ort::inputs![
                "text_ids" => text_ids_tensor2,
                "style_ttl" => style_ttl_tensor,
                "text_mask" => text_mask_tensor2,
            ])
            .map_err(|e| e.to_string())?;
        let (emb_shape, text_emb_raw) = enc_out["text_emb"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
        let text_emb: Vec<f32> = text_emb_raw.to_vec();
        let emb_shape: Vec<i64> = emb_shape.to_vec();
        drop(enc_out);

        // 3. Sample noisy latent.
        let chunk_size = (self.cfg.base_chunk_size * self.cfg.chunk_compress_factor) as f64;
        let lat_dim = (self.cfg.latent_dim * self.cfg.chunk_compress_factor) as usize;
        let wav_len = (duration as f64) * self.cfg.sample_rate as f64;
        let lat_len = (((wav_len + chunk_size - 1.0) / chunk_size).ceil() as usize).max(1);

        let mut rng = rand::rng();
        let mut xt = vec![0.0f32; lat_dim * lat_len];
        for v in xt.iter_mut() {
            let u1: f64 = 1.0 - rng.random::<f64>();
            let u2: f64 = 1.0 - rng.random::<f64>();
            *v = ((-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()) as f32;
        }
        // Single-item batch: the mask's own length equals `lat_len` (both
        // derived from the same one duration value), so every position is
        // valid - unlike the true multi-item-batch case the C# original
        // supports (where shorter items get masked against the batch max).
        let latent_mask = vec![1.0f32; lat_len];
        for d in 0..lat_dim {
            for t in 0..lat_len {
                xt[d * lat_len + t] *= latent_mask[t];
            }
        }

        // Tensors that stay constant across the denoising loop.
        let text_emb_tensor = Tensor::from_array((emb_shape, text_emb)).map_err(|e| e.to_string())?;
        let style_ttl_tensor2 = Tensor::from_array((style.ttl_shape.clone(), style.ttl.clone())).map_err(|e| e.to_string())?;
        let text_mask_tensor3 =
            Tensor::from_array(([1i64, 1i64, seq_len], text_mask_flat.clone())).map_err(|e| e.to_string())?;

        // 4. Iterative denoising.
        for step in 0..total_step {
            let noisy_latent_tensor =
                Tensor::from_array(([1i64, lat_dim as i64, lat_len as i64], xt.clone())).map_err(|e| e.to_string())?;
            let latent_mask_tensor =
                Tensor::from_array(([1i64, 1i64, lat_len as i64], latent_mask.clone())).map_err(|e| e.to_string())?;
            let total_step_tensor = Tensor::from_array(([1i64], vec![total_step as f32])).map_err(|e| e.to_string())?;
            let current_step_tensor = Tensor::from_array(([1i64], vec![step as f32])).map_err(|e| e.to_string())?;

            let ve_out = self
                .vec_est
                .run(ort::inputs![
                    "noisy_latent" => noisy_latent_tensor,
                    "text_emb" => &text_emb_tensor,
                    "style_ttl" => &style_ttl_tensor2,
                    "latent_mask" => latent_mask_tensor,
                    "text_mask" => &text_mask_tensor3,
                    "current_step" => current_step_tensor,
                    "total_step" => total_step_tensor,
                ])
                .map_err(|e| e.to_string())?;
            let (_dshape, denoised) = ve_out["denoised_latent"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;
            xt.copy_from_slice(denoised);
        }

        // 5. Vocoder.
        let latent_tensor = Tensor::from_array(([1i64, lat_dim as i64, lat_len as i64], xt)).map_err(|e| e.to_string())?;
        let voc_out = self.vocoder.run(ort::inputs!["latent" => latent_tensor]).map_err(|e| e.to_string())?;
        let (_wshape, wav) = voc_out["wav_tts"].try_extract_tensor::<f32>().map_err(|e| e.to_string())?;

        Ok((wav.to_vec(), duration))
    }
}
