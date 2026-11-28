//! The Phonon voices (Gradium's Phonon model, run by the native library of the "Phonon" NVDA add-on): what
//! the add-on does around the library, ported so the engine program (`phonon-host`) sounds as the add-on
//! does. The voice list and its languages, the add-on's rate and pitch scales, its pause lengths, the removal
//! of a click the decoder makes before speech, and the voices a user imported.

use std::path::{Path, PathBuf};

pub const SAMPLE_RATE: u32 = 24_000;
/// The longest text the library takes in one request, in characters.
pub const MAX_INPUT: usize = 4096;
/// The languages the model speaks (`ptts_set_language`).
pub const LANGUAGES: [&str; 5] = ["en", "fr", "de", "es", "pt"];

/// Voice names per locale, from Gradium's published catalogue as the add-on lists them (Apache-2.0). The
/// character voices are English without a region.
pub const CATALOGUE: [(&str, &[&str]); 8] = [
    ("en", &["Captain Silas Blackwater", "Morwenna of the Deep", "Old Mortlake", "Azgorath", "Fennick the Young Elf", "The Thing Under the Stairs", "Vyrmathrax the Ancient", "Grub the Ogre", "Master Aldric", "The Snow Queen", "Sir Bramwell", "Fairy Godmother"]),
    ("de-DE", &["Nele", "Jette", "Annika", "Jule", "Lotta", "Josefine", "Anton", "Mirko", "Mats", "Henrik", "Leon", "Mika", "Svea"]),
    ("en-GB", &["Maeve", "Freya", "Pippa", "Elodie-Rose", "Imogen", "Lottie", "Alfie", "Hugh", "Edwin", "Spencer", "Toby", "Teddy", "Bryony"]),
    ("en-US", &["Zoey", "Juniper", "Everly", "Harper", "Hadley", "Delia", "Easton", "Micah", "Trevor", "Russell", "Preston", "Miles"]),
    ("es-ES", &["Noa", "Luc\u{ed}a-Sol", "Candela", "Celia", "Alba", "Alicia", "Marcos", "Borja", "Iker", "Nuno", "Izan", "Guillermo", "Nerea"]),
    ("es-MX", &["Rebeca", "Regina", "Danae", "Azucena", "Jimena", "Ximena", "Lalo", "Aldo", "Yael", "Ulises", "Leonel", "Nico"]),
    ("fr-FR", &["No\u{e9}mie", "Coralie", "Tiphaine", "Ma\u{eb}lys", "Orianne", "Sol\u{e8}ne", "Augustin", "Arnaud", "Jules", "Baptiste", "Lucien", "Marius", "Ninon", "Lilou", "H\u{e9}l\u{e8}ne"]),
    ("pt-BR", &["Manuela-Lu", "Isadora", "D\u{e9}bora", "Rafaela", "Clarice", "Fl\u{e1}via", "Davi", "Igor", "Kau\u{e3}", "Vitor", "Ot\u{e1}vio", "Marcelo"]),
];

/// The voice the add-on starts with.
pub const DEFAULT_VOICE: &str = "Freya";

/// A voice the engine offers: a catalogue voice (id = its name) or an imported one (with the file to load).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// BCP-47, e.g. `fr-FR`.
    pub locale: String,
    /// The voice file of an imported voice.
    pub imported: Option<PathBuf>,
}

/// The library's language for a locale such as `fr-FR` (English when it is not one of its five).
pub fn language_of(locale: &str) -> &'static str {
    let primary = locale.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    LANGUAGES.iter().copied().find(|l| *l == primary).unwrap_or("en")
}

/// The catalogue voices whose files are present in `voices_dir` (`<name>.safetensors`), in catalogue order.
pub fn stock_voices(voices_dir: &Path) -> Vec<Voice> {
    let files: std::collections::HashMap<String, String> = std::fs::read_dir(voices_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "safetensors"))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .map(|stem| (stem.to_lowercase(), stem))
                .collect()
        })
        .unwrap_or_default();
    CATALOGUE
        .iter()
        .flat_map(|(locale, names)| names.iter().map(move |n| (*locale, *n)))
        .filter_map(|(locale, name)| files.get(&name.to_lowercase()).map(|stem| Voice { id: stem.clone(), name: name.to_string(), locale: locale.to_string(), imported: None }))
        .collect()
}

const IMPORT_LIMIT: u64 = 4 * 1024 * 1024;

fn voice_file_ok(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= IMPORT_LIMIT)
}

/// The imported voices in `dir`, in two layouts: the add-on's own (`imported-<32 hex>/voice.json` with the
/// name and locale, and `voice.safetensors`; copy the add-on's `phononLocalVoices` folder here), and plain files
/// named `Name.fr_FR.safetensors` (without a locale, British English). Sorted by name.
pub fn imported_voices(dir: &Path) -> Vec<Voice> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    let known: Vec<&str> = CATALOGUE.iter().map(|(l, _)| *l).filter(|l| *l != "en").collect();
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            let id_part = file_name.strip_prefix("imported-").unwrap_or("");
            if id_part.len() != 32 || !id_part.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) {
                continue;
            }
            let tensor = path.join("voice.safetensors");
            let Ok(text) = std::fs::read_to_string(path.join("voice.json")) else { continue };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let name = value["name"].as_str().unwrap_or("").trim().to_string();
            let locale = value["locale"].as_str().unwrap_or("").replace('_', "-");
            if !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control) && known.contains(&locale.as_str()) && voice_file_ok(&tensor) {
                out.push(Voice { id: file_name, name, locale, imported: Some(tensor) });
            }
        } else if path.extension().is_some_and(|x| x == "safetensors") && voice_file_ok(&path) {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let (name, locale) = match stem.rsplit_once('.') {
                Some((n, l)) if known.contains(&l.replace('_', "-").as_str()) => (n.to_string(), l.replace('_', "-")),
                _ => (stem.clone(), "en-GB".to_string()),
            };
            if !name.trim().is_empty() {
                out.push(Voice { id: format!("file:{stem}"), name: name.trim().to_string(), locale, imported: Some(path) });
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
    out
}

/// The add-on's rate scale for its 0..100 slider: 1.0 in the middle; above it `3 ^ position` (three times as
/// fast at 100), below it `2 ^ position` (half as fast at 0), where position is -1..1. With its "Rate boost",
/// `2 ^ (position + 1)`: 1.0 at 0, four times as fast at 100.
pub fn speed_for_slider(slider: i32, boost: bool) -> f32 {
    let position = (slider.clamp(0, 100) - 50) as f32 / 50.0;
    if boost {
        2f32.powf(position + 1.0)
    } else {
        (if position > 0.0 { 3.0f32 } else { 2.0 }).powf(position)
    }
}

/// The add-on's pitch scale, as semitones: its 0..100 slider is a pitch factor of `2 ^ ((slider - 50) / 100)`.
pub fn semitones_for_slider(slider: i32) -> f32 {
    12.0 * (slider.clamp(0, 100) - 50) as f32 / 100.0
}

/// The add-on's slider for the pipe protocol's rate percentage (`50 + 3 * ScanMaster's -50..50 rate`): the
/// middle (ScanMaster 0) is the add-on's default, 50.
pub fn slider_for_protocol_rate(percent: i32) -> i32 {
    (50.0 + (percent - 50) as f32 / 3.0).round().clamp(0.0, 100.0) as i32
}

/// The add-on's slider for ScanMaster's pitch (-50..50), which the protocol sends as it is.
pub fn slider_for_pitch(pitch: i32) -> i32 {
    (50 + pitch).clamp(0, 100)
}

/// The three "Pause length" choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseLength {
    Shorter,
    Default,
    Longer,
}

impl PauseLength {
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "shorter" => Some(Self::Shorter),
            "default" => Some(Self::Default),
            "longer" => Some(Self::Longer),
            _ => None,
        }
    }
}

const FRAME: usize = (SAMPLE_RATE as usize) * 5 / 1000;
const QUIET_PEAK: f32 = 96.0 / 32767.0;
const SHORT_HEAD_FRAMES: usize = 95 / 5;
const SHORT_TAIL_FRAMES: usize = 25 / 5;
const LONG_MIN_FRAMES: usize = 120 / 5;
const LONG_EXTRA_FRAMES: usize = 80 / 5;

/// The add-on's pause adjuster: it changes long quiet gaps inside the speech, not the punctuation. Shorter keeps
/// the first 95 ms and the last 25 ms of a pause; Longer adds 80 ms to a pause of 120 ms or more.
pub fn adjust_pauses(pcm: &[f32], mode: PauseLength) -> Vec<f32> {
    if mode == PauseLength::Default {
        return pcm.to_vec();
    }
    let mut out = Vec::with_capacity(pcm.len());
    let mut heard = false;
    let mut quiet = 0usize;
    let mut tail: std::collections::VecDeque<&[f32]> = Default::default();
    let end = pcm.len() - pcm.len() % FRAME;
    for frame in pcm[..end].chunks(FRAME) {
        if frame.iter().any(|s| s.abs() > QUIET_PEAK) {
            if mode == PauseLength::Shorter {
                for f in tail.drain(..) {
                    out.extend_from_slice(f);
                }
            } else if quiet >= LONG_MIN_FRAMES {
                out.extend(std::iter::repeat_n(0.0, LONG_EXTRA_FRAMES * FRAME));
            }
            quiet = 0;
            heard = true;
        } else if heard {
            quiet += 1;
            if mode == PauseLength::Shorter && quiet > SHORT_HEAD_FRAMES {
                // Both edges of the pause stay; only its quiet middle goes.
                if tail.len() == SHORT_TAIL_FRAMES {
                    tail.pop_front();
                }
                tail.push_back(frame);
                continue;
            }
        }
        out.extend_from_slice(frame);
    }
    for f in tail {
        out.extend_from_slice(f);
    }
    out.extend_from_slice(&pcm[end..]);
    out
}

/// The waveform the model's decoder puts before speech, as the add-on recognises it: `(sample index, value)` in
/// 16-bit units, on the audio before any speed or pitch change.
const DECODER_CLICK: [(usize, i32); 10] = [(0, -35), (2, -66), (4, -170), (10, -244), (21, -192), (32, 70), (49, 66), (64, 84), (80, 2), (110, -16)];
const CLICK_TOLERANCE: f32 = 16.0;

pub fn starts_with_decoder_click(raw: &[f32]) -> bool {
    raw.len() > DECODER_CLICK[DECODER_CLICK.len() - 1].0 && DECODER_CLICK.iter().all(|&(i, v)| (raw[i] * 32767.0 - v as f32).abs() <= CLICK_TOLERANCE)
}

/// Silences the click in the first 20 ms of the finished audio, only when 5 ms of quiet separate it from speech.
pub fn quiet_decoder_click(pcm: &mut [f32]) {
    let scan = (SAMPLE_RATE as usize) * 20 / 1000;
    let quiet_needed = (SAMPLE_RATE as usize) * 5 / 1000;
    let mut quiet = 0;
    for i in 0..pcm.len().min(scan) {
        let peak = pcm[i].abs() * 32767.0;
        if peak > 512.0 {
            return;
        }
        quiet = if peak <= 31.0 { quiet + 1 } else { 0 };
        if quiet == quiet_needed {
            let cutoff = i + 1 - quiet;
            pcm[..cutoff].iter_mut().for_each(|s| *s = 0.0);
            return;
        }
    }
}

/// Cuts text into pieces of at most `limit` characters, at spaces where it can (the add-on's rule).
pub fn chunks(text: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest: Vec<char> = text.replace('\0', " ").trim().chars().collect();
    while rest.len() > limit {
        let cut = rest[..=limit].iter().rposition(|c| *c == ' ').filter(|&i| i >= limit / 2).unwrap_or(limit);
        out.push(rest[..cut].iter().collect::<String>());
        let after: String = rest[cut..].iter().collect();
        rest = after.trim_start().chars().collect();
    }
    if !rest.is_empty() {
        out.push(rest.iter().collect());
    }
    out.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_is_the_addons_scale() {
        assert!((speed_for_slider(50, false) - 1.0).abs() < 1e-6);
        assert!((speed_for_slider(100, false) - 3.0).abs() < 1e-5);
        assert!((speed_for_slider(0, false) - 0.5).abs() < 1e-6);
        assert!((speed_for_slider(75, false) - 3f32.sqrt()).abs() < 1e-5);
        assert!((speed_for_slider(25, false) - 0.5f32.sqrt()).abs() < 1e-5);
        assert!((speed_for_slider(50, true) - 2.0).abs() < 1e-6);
        assert!((speed_for_slider(100, true) - 4.0).abs() < 1e-5);
        assert!((speed_for_slider(0, true) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_pitch_is_the_addons_scale() {
        assert_eq!(semitones_for_slider(50), 0.0);
        assert!((semitones_for_slider(100) - 6.0).abs() < 1e-5);
        assert!((semitones_for_slider(0) + 6.0).abs() < 1e-5);
        assert_eq!((slider_for_pitch(0), slider_for_pitch(50), slider_for_pitch(-50), slider_for_pitch(99)), (50, 100, 0, 100));
    }

    #[test]
    fn the_protocol_rate_maps_back_to_the_slider() {
        // ScanMaster sends 50 + 3 * rate for its -50..50 units: that comes back as the slider 50 + rate.
        for rate in -50..=50 {
            let percent = (50 + 3 * rate).clamp(-100, 200);
            assert_eq!(slider_for_protocol_rate(percent), 50 + rate);
        }
    }

    #[test]
    fn locales_give_the_librarys_language() {
        for (locale, language) in [("en-GB", "en"), ("fr-FR", "fr"), ("de_DE", "de"), ("es-MX", "es"), ("pt-BR", "pt"), ("en", "en"), ("zu-ZA", "en")] {
            assert_eq!(language_of(locale), language, "{locale}");
        }
    }

    #[test]
    fn the_catalogue_has_the_addons_hundred_and_two_voices() {
        let total: usize = CATALOGUE.iter().map(|(_, n)| n.len()).sum();
        assert_eq!(total, 102);
        let mut seen = std::collections::HashSet::new();
        assert!(CATALOGUE.iter().flat_map(|(_, n)| n.iter()).all(|n| seen.insert(n.to_lowercase())), "no name twice");
        assert!(CATALOGUE.iter().any(|(l, n)| *l == "en-GB" && n.contains(&DEFAULT_VOICE)));
    }

    #[test]
    fn stock_voices_are_the_catalogue_voices_whose_files_are_there() {
        let dir = std::env::temp_dir().join(format!("sm-phonon-stock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["Freya.safetensors", "H\u{e9}l\u{e8}ne.safetensors", "Nobody.safetensors", "notes.txt"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let v = stock_voices(&dir);
        assert_eq!(v.iter().map(|v| (v.id.as_str(), v.locale.as_str())).collect::<Vec<_>>(), vec![("Freya", "en-GB"), ("H\u{e9}l\u{e8}ne", "fr-FR")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn imported_voices_come_from_both_layouts() {
        let dir = std::env::temp_dir().join(format!("sm-phonon-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nvda = dir.join("imported-0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&nvda).unwrap();
        std::fs::write(nvda.join("voice.json"), r#"{"name":"My Voice","locale":"fr_FR"}"#).unwrap();
        std::fs::write(nvda.join("voice.safetensors"), b"tensor").unwrap();
        std::fs::write(dir.join("Zed.de_DE.safetensors"), b"tensor").unwrap();
        std::fs::write(dir.join("Plain.safetensors"), b"tensor").unwrap();
        std::fs::write(dir.join("empty.safetensors"), b"").unwrap();
        std::fs::create_dir_all(dir.join("imported-nothex")).unwrap();
        let v = imported_voices(&dir);
        assert_eq!(v.iter().map(|v| (v.name.as_str(), v.locale.as_str())).collect::<Vec<_>>(), vec![("My Voice", "fr-FR"), ("Plain", "en-GB"), ("Zed", "de-DE")]);
        assert!(v.iter().all(|v| v.imported.is_some()));
        assert!(imported_voices(&dir.join("missing")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tone(ms: usize, level: f32) -> Vec<f32> {
        (0..SAMPLE_RATE as usize * ms / 1000).map(|i| level * (i as f32 * 0.2).sin()).collect()
    }

    #[test]
    fn shorter_pauses_keep_both_edges_and_longer_ones_add_eighty_ms() {
        let mut audio = tone(100, 0.5);
        audio.extend(vec![0.0; SAMPLE_RATE as usize * 400 / 1000]);
        audio.extend(tone(100, 0.5));
        let ms = |v: &Vec<f32>| v.len() * 1000 / SAMPLE_RATE as usize;
        assert_eq!(adjust_pauses(&audio, PauseLength::Default), audio);
        // 400 ms of quiet becomes 95 + 25 ms.
        let shorter = adjust_pauses(&audio, PauseLength::Shorter);
        assert!(ms(&shorter).abs_diff(200 + 120) <= 10, "{} ms", ms(&shorter));
        let longer = adjust_pauses(&audio, PauseLength::Longer);
        assert!(ms(&longer).abs_diff(600 + 80) <= 10, "{} ms", ms(&longer));
        // A short gap (60 ms) is left alone.
        let mut short_gap = tone(100, 0.5);
        short_gap.extend(vec![0.0; SAMPLE_RATE as usize * 60 / 1000]);
        short_gap.extend(tone(100, 0.5));
        assert_eq!(adjust_pauses(&short_gap, PauseLength::Longer).len(), short_gap.len());
        assert_eq!(adjust_pauses(&short_gap, PauseLength::Shorter).len(), short_gap.len());
    }

    #[test]
    fn the_decoder_click_is_recognised_and_silenced_only_when_quiet_follows() {
        let mut raw = vec![0.0f32; 2000];
        for &(i, v) in &DECODER_CLICK {
            raw[i] = v as f32 / 32767.0;
        }
        assert!(starts_with_decoder_click(&raw));
        assert!(!starts_with_decoder_click(&vec![0.0; 2000]));
        assert!(!starts_with_decoder_click(&raw[..50]));
        // Click, then quiet: the click goes, later audio stays.
        let mut audio = vec![0.0f32; 1000];
        audio[..40].iter_mut().for_each(|s| *s = 300.0 / 32767.0);
        audio[600..].iter_mut().for_each(|s| *s = 0.4);
        quiet_decoder_click(&mut audio);
        assert!(audio[..40].iter().all(|&s| s == 0.0) && audio[700] == 0.4);
        // Loud at once: nothing is touched.
        let mut loud = vec![0.4f32; 1000];
        quiet_decoder_click(&mut loud);
        assert!(loud.iter().all(|&s| s == 0.4));
    }

    #[test]
    fn long_text_is_cut_at_spaces() {
        let text = "word ".repeat(2000);
        let pieces = chunks(&text, MAX_INPUT);
        assert!(pieces.len() >= 3 && pieces.iter().all(|p| p.chars().count() <= MAX_INPUT));
        assert_eq!(pieces.join(" "), text.trim());
        assert!(chunks("  ", MAX_INPUT).is_empty());
    }
}
