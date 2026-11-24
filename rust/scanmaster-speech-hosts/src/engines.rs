//! The three engines behind the pipe server: how each lists its voices and speaks a text. The speaking code
//! is what ScanMaster itself used when the engines were built into it, so the audio is the same.

use crate::kokoro_inference::KokoroInference;
use crate::piper_inference::PiperInference;
use crate::server::{speed_of, Args, Engine, VoiceInfo};
use crate::supertonic_inference::SupertonicInference;
use scanmaster_core::kokoro::language::Lang;
use scanmaster_core::kokoro::KokoroPhonemizer;
use scanmaster_core::supertonic::{LanguageGuess, SupertonicStyle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ── Kokoro ───────────────────────────────────────────────────────────────

struct Kokoro {
    inference: KokoroInference,
    espeak_dir: Option<PathBuf>,
    phonemizers: Vec<KokoroPhonemizer>,
}

pub fn open_kokoro(args: &Args) -> Result<Box<dyn Engine>, String> {
    let model = args.models.join("kokoro-v1.0.onnx");
    if !model.is_file() {
        return Err(format!("{} is missing.", model.display()));
    }
    let inference = KokoroInference::load(&model, &args.models.join("voices-v1.0.bin"))?;
    Ok(Box::new(Kokoro { inference, espeak_dir: args.espeak.clone(), phonemizers: Vec::new() }))
}

impl Kokoro {
    /// Every voice ScanMaster can speak: those of the pack whose language it can phonemise, and the isiZulu,
    /// isiXhosa and Setswana readings of the Spanish, Italian and Portuguese ones.
    fn voice_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> =
            self.inference.voice_ids().into_iter().filter(|id| Lang::of_voice(id).is_some_and(|l| l.is_supported())).map(str::to_string).collect();
        let bantu: Vec<String> = ids
            .iter()
            .filter(|id| Lang::BANTU_BASE_VOICES.contains(&id.as_str()))
            .flat_map(|id| ["zu", "xh", "tn"].map(|code| format!("{id}@{code}")))
            .collect();
        ids.extend(bantu);
        ids.sort_unstable();
        ids
    }

    fn phonemizer_index(&mut self, lang: Lang) -> Result<usize, String> {
        if let Some(i) = self.phonemizers.iter().position(|p| p.lang() == lang) {
            return Ok(i);
        }
        let espeak: Option<std::sync::Arc<dyn scanmaster_core::kokoro::espeak_map::Espeak>> =
            self.espeak_dir.as_deref().and_then(crate::kokoro_espeak::KokoroEspeak::in_dir).map(|e| std::sync::Arc::new(e) as _);
        let reader = if lang == Lang::Ja { Some(crate::kokoro_japanese::shared()?) } else { None };
        self.phonemizers.push(KokoroPhonemizer::new_with_reader(lang, espeak, reader)?);
        Ok(self.phonemizers.len() - 1)
    }
}

impl Engine for Kokoro {
    fn voices(&mut self) -> Vec<VoiceInfo> {
        self.voice_ids()
            .into_iter()
            .map(|id| {
                let locale = Lang::of_voice(&id).map_or("", |l| l.display_name()).to_string();
                let gender = match id.chars().nth(1) {
                    Some('f') => "Female",
                    Some('m') => "Male",
                    _ => "",
                }
                .to_string();
                VoiceInfo { name: id.clone(), id, locale, gender }
            })
            .collect()
    }

    fn speak(&mut self, voice: &str, rate_percent: i32, text: &str) -> Result<(Vec<f32>, u32), String> {
        let lang = Lang::of_voice(voice).ok_or_else(|| format!("{voice} is not a Kokoro voice."))?;
        if !self.voice_ids().iter().any(|v| v == voice) {
            return Err(format!("{voice} is not one of the Kokoro voices."));
        }
        let i = self.phonemizer_index(lang)?;
        crate::kokoro_synth::speak(&mut self.inference, &self.phonemizers[i], voice, text, speed_of(rate_percent))
    }
}

// ── Piper ────────────────────────────────────────────────────────────────

struct Piper {
    dir: PathBuf,
    /// The voices loaded, most recently used last (a model is 60 to 115 MB, so only the last few are kept).
    loaded: Vec<(String, PiperInference)>,
}

pub fn open_piper(args: &Args) -> Result<Box<dyn Engine>, String> {
    let dir = args.models.clone();
    if !dir.join("voices").is_dir() {
        return Err(format!("{} has no voices folder.", dir.display()));
    }
    Ok(Box::new(Piper { dir, loaded: Vec::new() }))
}

fn piper_voice_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join("voices")) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("onnx"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .collect();
    ids.sort();
    ids
}

impl Engine for Piper {
    fn voices(&mut self) -> Vec<VoiceInfo> {
        piper_voice_ids(&self.dir)
            .into_iter()
            .map(|id| {
                // en_US-lessac-high: the part before the first dash is the locale.
                let locale = id.split('-').next().unwrap_or("").replace('_', "-");
                VoiceInfo { name: id.clone(), id, locale, gender: String::new() }
            })
            .collect()
    }

    fn speak(&mut self, voice: &str, rate_percent: i32, text: &str) -> Result<(Vec<f32>, u32), String> {
        let at = match self.loaded.iter().position(|(id, _)| id == voice) {
            Some(i) => i,
            None => {
                if !piper_voice_ids(&self.dir).iter().any(|v| v == voice) {
                    return Err(format!("{voice} is not one of the Piper voices installed."));
                }
                let onnx = self.dir.join("voices").join(format!("{voice}.onnx"));
                let json = self.dir.join("voices").join(format!("{voice}.onnx.json"));
                let inference = PiperInference::load(&onnx, &json)?;
                if self.loaded.len() >= 2 {
                    self.loaded.remove(0);
                }
                self.loaded.push((voice.to_string(), inference));
                self.loaded.len() - 1
            }
        };
        // Most recently used last.
        let entry = self.loaded.remove(at);
        self.loaded.push(entry);
        let inference = &mut self.loaded.last_mut().expect("just pushed").1;
        let speed = speed_of(rate_percent);
        let sentences = inference.phonemize(text, &self.dir.join("libespeak-ng.dll"), &self.dir.join("espeak-ng-data"))?;
        let length_scale = if speed > 0.0 { Some(1.0 / speed) } else { None };
        let mut pcm = Vec::new();
        for sentence in &sentences {
            pcm.extend(inference.synthesize(sentence, None, length_scale)?);
        }
        Ok((pcm, inference.sample_rate()))
    }
}

// ── Supertonic ───────────────────────────────────────────────────────────

struct Supertonic {
    dir: PathBuf,
    inference: SupertonicInference,
    styles: HashMap<String, SupertonicStyle>,
    language: LanguageGuess,
}

pub fn open_supertonic(args: &Args) -> Result<Box<dyn Engine>, String> {
    let onnx = args.models.join("onnx");
    if !onnx.join("tts.json").is_file() {
        return Err(format!("{} is missing.", onnx.join("tts.json").display()));
    }
    let inference = SupertonicInference::load(&onnx)?;
    Ok(Box::new(Supertonic { dir: args.models.clone(), inference, styles: HashMap::new(), language: LanguageGuess::default() }))
}

fn supertonic_voice_ids(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join("voice_styles")) else { return Vec::new() };
    let mut ids: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_string))
        .collect();
    ids.sort();
    ids
}

impl Engine for Supertonic {
    fn voices(&mut self) -> Vec<VoiceInfo> {
        supertonic_voice_ids(&self.dir)
            .into_iter()
            .map(|id| {
                let gender = match id.chars().next() {
                    Some('F') => "Female",
                    Some('M') => "Male",
                    _ => "",
                }
                .to_string();
                // The voices have no language of their own: the language is found from the text.
                VoiceInfo { name: id.clone(), id, locale: "multilingual".to_string(), gender }
            })
            .collect()
    }

    fn speak(&mut self, voice: &str, rate_percent: i32, text: &str) -> Result<(Vec<f32>, u32), String> {
        if !self.styles.contains_key(voice) {
            if !supertonic_voice_ids(&self.dir).iter().any(|v| v == voice) {
                return Err(format!("{voice} is not one of the Supertonic voices installed."));
            }
            let json = std::fs::read_to_string(self.dir.join("voice_styles").join(format!("{voice}.json"))).map_err(|e| e.to_string())?;
            self.styles.insert(voice.to_string(), SupertonicInference::load_style(&json)?);
        }
        let style = &self.styles[voice];
        let lang = self.language.of(text);
        let (pcm, _duration) = self.inference.synthesize(text, lang, style, 8, speed_of(rate_percent), 0.3)?;
        Ok((pcm, self.inference.sample_rate() as u32))
    }
}
