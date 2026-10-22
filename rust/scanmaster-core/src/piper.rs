//! Piper (VITS neural TTS) - pure, OS-independent halves: voice config
//! parsing and phoneme-to-ONNX-input-id tokenization. Direct ports of
//! `legacy/ScanMaster.Core/Speech/Piper/PiperVoiceConfig.cs` and
//! `PiperTokenizer.cs`. The espeak-ng phonemizer and ONNX inference are
//! runtime/OS-dependent (dynamic library loading, ONNX Runtime) and live in
//! `scanmaster-app` instead, per this project's established split.

use std::collections::HashMap;

/// Direct port of `PiperVoiceConfig` - field names/shapes transcribed from
/// piper1-gpl's `config.py` and confirmed against a real voice's
/// `<voice>.onnx.json` sidecar file (`en_US-lessac-high.onnx.json`), not
/// guessed.
#[derive(Debug, Clone)]
pub struct PiperVoiceConfig {
    pub sample_rate: u32,
    pub espeak_voice: String,
    pub noise_scale: f32,
    pub length_scale: f32,
    pub noise_w_scale: f32,
    pub num_speakers: i32,
    pub phoneme_id_map: HashMap<String, Vec<i32>>,
}

impl PiperVoiceConfig {
    /// Parses a `<voice>.onnx.json` sidecar - same defaults as the C#
    /// original when `inference`/`num_speakers` are absent.
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("invalid Piper voice JSON: {e}"))?;

        let sample_rate = root
            .get("audio")
            .and_then(|a| a.get("sample_rate"))
            .and_then(|v| v.as_u64())
            .ok_or("missing audio.sample_rate")? as u32;

        let espeak_voice = root
            .get("espeak")
            .and_then(|e| e.get("voice"))
            .and_then(|v| v.as_str())
            .unwrap_or("en-us")
            .to_string();

        let inference = root.get("inference");
        let noise_scale = inference
            .and_then(|i| i.get("noise_scale"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.667) as f32;
        let length_scale = inference
            .and_then(|i| i.get("length_scale"))
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0) as f32;
        let noise_w_scale = inference
            .and_then(|i| i.get("noise_w"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.8) as f32;

        let num_speakers = root
            .get("num_speakers")
            .and_then(|v| v.as_i64())
            .unwrap_or(1) as i32;

        let mut phoneme_id_map = HashMap::new();
        if let Some(map) = root.get("phoneme_id_map").and_then(|v| v.as_object()) {
            for (symbol, ids) in map {
                let ids: Vec<i32> = ids
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_i64()).map(|v| v as i32).collect())
                    .unwrap_or_default();
                phoneme_id_map.insert(symbol.clone(), ids);
            }
        }

        Ok(Self {
            sample_rate,
            espeak_voice,
            noise_scale,
            length_scale,
            noise_w_scale,
            num_speakers,
            phoneme_id_map,
        })
    }
}

const BOS: &str = "^";
const EOS: &str = "$";
const PAD: &str = "_";

/// Direct port of `PiperTokenizer.PhonemesToIds` - BOS+PAD, then each
/// phoneme id followed by a PAD id, then EOS. Unknown phonemes are skipped,
/// matching the C# original (and piper1-gpl's own Python behavior).
pub fn phonemes_to_ids(phonemes: &[String], id_map: &HashMap<String, Vec<i32>>) -> Vec<i64> {
    let mut ids = Vec::new();

    let add_symbol = |ids: &mut Vec<i64>, symbol: &str| {
        if let Some(mapped) = id_map.get(symbol) {
            ids.extend(mapped.iter().map(|&id| id as i64));
        }
    };

    add_symbol(&mut ids, BOS);
    add_symbol(&mut ids, PAD);

    for phoneme in phonemes {
        if !id_map.contains_key(phoneme.as_str()) {
            continue;
        }
        add_symbol(&mut ids, phoneme);
        add_symbol(&mut ids, PAD);
    }

    add_symbol(&mut ids, EOS);

    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config_json() -> &'static str {
        r#"{
            "audio": {"sample_rate": 22050},
            "espeak": {"voice": "en-us"},
            "inference": {"noise_scale": 0.667, "length_scale": 1.0, "noise_w": 0.8},
            "num_speakers": 1,
            "phoneme_id_map": {"_": [0], "^": [1], "$": [2], "a": [14], "b": [15]}
        }"#
    }

    #[test]
    fn parse_reads_real_field_shapes() {
        let cfg = PiperVoiceConfig::parse(sample_config_json()).unwrap();
        assert_eq!(cfg.sample_rate, 22050);
        assert_eq!(cfg.espeak_voice, "en-us");
        assert!((cfg.noise_scale - 0.667).abs() < 1e-6);
        assert_eq!(cfg.num_speakers, 1);
        assert_eq!(cfg.phoneme_id_map.get("a"), Some(&vec![14]));
    }

    #[test]
    fn parse_falls_back_to_documented_defaults_when_inference_is_absent() {
        let json = r#"{"audio": {"sample_rate": 16000}, "espeak": {"voice": "en-us"}, "phoneme_id_map": {}}"#;
        let cfg = PiperVoiceConfig::parse(json).unwrap();
        assert_eq!(cfg.noise_scale, 0.667);
        assert_eq!(cfg.length_scale, 1.0);
        assert_eq!(cfg.noise_w_scale, 0.8);
        assert_eq!(cfg.num_speakers, 1);
    }

    #[test]
    fn phonemes_to_ids_wraps_bos_pad_eos_and_skips_unknown_phonemes() {
        let cfg = PiperVoiceConfig::parse(sample_config_json()).unwrap();
        let phonemes = vec!["a".to_string(), "z".to_string(), "b".to_string()];
        let ids = phonemes_to_ids(&phonemes, &cfg.phoneme_id_map);
        // ^ _ a _ b _ $  ("z" has no mapping and is skipped)
        assert_eq!(ids, vec![1, 0, 14, 0, 15, 0, 2]);
    }

    #[test]
    fn phonemes_to_ids_of_empty_input_still_wraps_bos_eos() {
        let cfg = PiperVoiceConfig::parse(sample_config_json()).unwrap();
        let ids = phonemes_to_ids(&[], &cfg.phoneme_id_map);
        assert_eq!(ids, vec![1, 0, 2]);
    }
}
