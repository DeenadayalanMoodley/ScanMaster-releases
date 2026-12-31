//! Importing sound packs (`.smpack`) and single earcon presets (`.smearcons`).
//!
//! A sound pack is a ZIP file holding `pack.json` and, optionally, WAV files
//! in a `sounds` folder (the format is in the help, "Sound packs"). It adds
//! earcon presets (kept like your own, in the `earcons` folder of the user
//! data folder) and sound effect presets (kept in the settings database).
//!
//! The file is someone else's, so it is never unpacked to disk: entries are
//! read into memory by the names `pack.json` gives, with limits on every size
//! and count, and the whole pack is checked before anything is saved.

use std::io::{Read, Seek};
use std::path::Path;

use scanmaster_core::audio_effects::VoiceEffectSettings;
use scanmaster_core::limits::read_limited;
use serde::Deserialize;

use crate::earcons::{self, Preset, Sound};
use crate::preferences_db::PreferencesDb;

pub(crate) const EXTENSION: &str = "smpack";
const FORMAT_NAME: &str = "ScanMaster sound pack";

const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ENTRIES: usize = 200;
const MAX_JSON_BYTES: u64 = 1024 * 1024;
/// The same limit as a sound chosen with Browse in Preferences.
const MAX_SOUND_BYTES: u64 = 4 * 1024 * 1024;
/// All the sounds of the presets together, once unpacked. A sound used by
/// several events counts each time, because each preset keeps its own copy.
const MAX_TOTAL_SOUND_BYTES: u64 = 32 * 1024 * 1024;
const MAX_EARCON_PRESETS: usize = 20;
const MAX_EFFECT_PRESETS: usize = 100;
const MAX_NAME_CHARS: usize = 60;
/// A `.smearcons` file holds its sounds as base64 text.
const MAX_PRESET_FILE_BYTES: u64 = 48 * 1024 * 1024;

const EFFECT_KEYS: [&str; 8] = ["reverb", "echo", "compression", "chorus", "distortion", "flanger", "gargle", "equalizer"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pack {
    #[serde(default)]
    format: String,
    #[serde(default)]
    version: u32,
    #[serde(default)]
    earcons: Vec<PackEarcons>,
    #[serde(default)]
    effects: Vec<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Deserialize)]
struct PackEarcons {
    name: String,
    /// Event key to a built-in sound's name, "sounds/x.wav", or "" / null for none.
    #[serde(default)]
    sounds: std::collections::BTreeMap<String, Option<String>>,
}

/// What an import added.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Imported {
    /// The earcon presets added (as named here, which may have a number added).
    pub earcons: Vec<String>,
    pub effects: Vec<String>,
    /// Presets left out because an identical one is already there.
    pub already_there: Vec<String>,
}

impl Imported {
    pub(crate) fn summary(&self) -> String {
        let mut out = Vec::new();
        let list = |names: &[String]| names.join(", ");
        if !self.earcons.is_empty() {
            out.push(format!(
                "Added {} earcon preset{}: {}. Choose one in Preferences, Earcons.",
                self.earcons.len(),
                if self.earcons.len() == 1 { "" } else { "s" },
                list(&self.earcons)
            ));
        }
        if !self.effects.is_empty() {
            out.push(format!(
                "Added {} sound effect preset{}: {}. Choose them in Speech Settings, Voice Effects.",
                self.effects.len(),
                if self.effects.len() == 1 { "" } else { "s" },
                list(&self.effects)
            ));
        }
        if !self.already_there.is_empty() {
            out.push(format!("Already there, so not added again: {}.", list(&self.already_there)));
        }
        out.join("\n\n")
    }
}

/// Imports the file at `path`, a sound pack or a `.smearcons` preset.
pub(crate) fn import(path: &Path, db: &PreferencesDb) -> Result<Imported, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("the file can't be opened ({e})"))?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut file = std::io::BufReader::new(file);
    let mut magic = [0u8; 2];
    let is_zip = file.read_exact(&mut magic).is_ok() && &magic == b"PK";
    file.rewind().map_err(|e| e.to_string())?;
    let (earcon_presets, effects) = if is_zip {
        if size > MAX_FILE_BYTES {
            return Err(format!("the sound pack is too big (over {} MB)", MAX_FILE_BYTES >> 20));
        }
        read_pack(file)?
    } else {
        let bytes = read_limited(file, MAX_PRESET_FILE_BYTES).map_err(|_| "the file is too big".to_string())?;
        (vec![read_preset_file(&bytes)?], Vec::new())
    };
    save(db, earcon_presets, effects)
}

/// A single `.smearcons` preset, checked.
fn read_preset_file(bytes: &[u8]) -> Result<Preset, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "this isn't a sound pack or an earcons preset".to_string())?;
    let mut preset = earcons::parse(text)?;
    preset.name = clean_name(&preset.name)?;
    preset.sounds.retain(|key, _| earcons::EVENTS.iter().any(|e| e.key == key));
    for sound in preset.sounds.values() {
        match sound {
            Sound::None => {}
            Sound::Builtin(n) if earcons::is_built_in_sound(n) => {}
            Sound::Builtin(n) => return Err(format!("it uses a sound this version doesn't have, \"{}\"", short(n))),
            Sound::Wav { data, .. } => {
                use base64::Engine as _;
                let wav = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| "one of its sounds is damaged".to_string())?;
                check_wav(&wav, "one of its sounds")?;
            }
        }
    }
    Ok(preset)
}

type EffectPresets = Vec<(String, VoiceEffectSettings)>;

/// Everything in a sound pack, checked.
fn read_pack<R: Read + Seek>(reader: R) -> Result<(Vec<Preset>, EffectPresets), String> {
    let mut zip = zip::ZipArchive::new(reader).map_err(|_| "it isn't a readable sound pack (ZIP) file".to_string())?;
    if zip.len() > MAX_ENTRIES {
        return Err(format!("the sound pack holds too many files (over {MAX_ENTRIES})"));
    }
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|_| "the sound pack is damaged".to_string())?;
        if entry.enclosed_name().is_none() {
            return Err("the sound pack holds a file with an unsafe path".into());
        }
    }
    let json = read_entry(&mut zip, "pack.json", MAX_JSON_BYTES)?;
    let text = std::str::from_utf8(&json).map_err(|_| "pack.json isn't UTF-8 text".to_string())?;
    let pack: Pack = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("pack.json can't be read ({e})"))?;
    if pack.format != FORMAT_NAME {
        return Err("this isn't a ScanMaster sound pack".into());
    }
    if pack.version != 1 {
        return Err("this sound pack is for a newer version of ScanMaster".into());
    }
    if pack.earcons.is_empty() && pack.effects.is_empty() {
        return Err("the sound pack has no presets in it".into());
    }
    if pack.earcons.len() > MAX_EARCON_PRESETS || pack.effects.len() > MAX_EFFECT_PRESETS {
        return Err(format!("the sound pack has too many presets (at most {MAX_EARCON_PRESETS} earcon and {MAX_EFFECT_PRESETS} effect presets)"));
    }

    let mut total = 0u64;
    let mut presets = Vec::new();
    for p in pack.earcons {
        let mut preset = Preset { name: clean_name(&p.name)?, ..Default::default() };
        for (key, value) in p.sounds {
            if !earcons::EVENTS.iter().any(|e| e.key == key) {
                return Err(format!("\"{}\" uses an unknown event, \"{}\"", preset.name, short(&key)));
            }
            let value = value.unwrap_or_default();
            let sound = if value.is_empty() {
                Sound::None
            } else if let Some(file) = value.strip_prefix("sounds/") {
                if file.is_empty() || file.contains(['/', '\\', ':']) || !file.to_lowercase().ends_with(".wav") {
                    return Err(format!("\"{}\" names a sound that isn't a WAV file in the sounds folder", preset.name));
                }
                let wav = read_entry(&mut zip, &value, MAX_SOUND_BYTES)?;
                total += wav.len() as u64;
                if total > MAX_TOTAL_SOUND_BYTES {
                    return Err(format!("the sound pack's sounds add up to over {} MB", MAX_TOTAL_SOUND_BYTES >> 20));
                }
                check_wav(&wav, &short(&value))?;
                use base64::Engine as _;
                Sound::Wav { name: file.to_string(), data: base64::engine::general_purpose::STANDARD.encode(&wav) }
            } else if earcons::is_built_in_sound(&value) {
                Sound::Builtin(value)
            } else {
                return Err(format!("\"{}\" uses a sound this version doesn't have, \"{}\"", preset.name, short(&value)));
            };
            preset.sounds.insert(key, sound);
        }
        // Events the pack doesn't mention keep Standard's sound.
        presets.push(preset);
    }

    let mut effects = Vec::new();
    for mut map in pack.effects {
        let name = map.remove("name").and_then(|v| v.as_str().map(String::from)).ok_or("an effect preset has no name")?;
        let name = clean_name(&name)?;
        if let Some(bad) = map.keys().find(|k| !EFFECT_KEYS.contains(&k.as_str())) {
            return Err(format!("\"{name}\" uses an unknown effect, \"{}\"", short(bad)));
        }
        let settings: VoiceEffectSettings = serde_json::from_value(serde_json::Value::Object(map))
            .map_err(|e| format!("the settings of \"{name}\" can't be read ({e})"))?;
        if settings.is_no_op() {
            return Err(format!("\"{name}\" turns no effect on"));
        }
        let numbers_ok = crate::effect_presets::ALL
            .iter()
            .filter_map(|k| k.values_in(&settings))
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 10_000.0);
        if !numbers_ok {
            return Err(format!("\"{name}\" has a setting that is out of range"));
        }
        effects.push((name, settings));
    }
    Ok((presets, effects))
}

/// One entry's bytes, counted as they are unpacked.
fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str, max: u64) -> Result<Vec<u8>, String> {
    let entry = zip.by_name(name).map_err(|_| format!("the sound pack has no {} that can be read", short(name)))?;
    read_limited(entry, max).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            format!("{} is too big or damaged", short(name))
        } else {
            format!("{} can't be read ({e})", short(name))
        }
    })
}

fn check_wav(bytes: &[u8], what: &str) -> Result<(), String> {
    if bytes.len() as u64 > MAX_SOUND_BYTES {
        return Err(format!("{what} is over {} MB", MAX_SOUND_BYTES >> 20));
    }
    // A sample rate this low would make resampling produce an enormous sound.
    let rate = bytes.windows(4).position(|w| w == b"fmt ").and_then(|i| bytes.get(i + 12..i + 16));
    if rate.is_some_and(|r| !(4000..=384_000).contains(&u32::from_le_bytes([r[0], r[1], r[2], r[3]]))) {
        return Err(format!("{what} has a sample rate that isn't supported"));
    }
    match earcons::decode_wav(bytes) {
        Ok(samples) if !samples.is_empty() => Ok(()),
        Ok(_) => Err(format!("{what} is empty")),
        Err(e) => Err(format!("{what}: {e}")),
    }
}

/// A piece of the file's own text, short enough to show in a message.
fn short(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(MAX_NAME_CHARS).collect()
}

/// A preset name from the file, made safe to use as a file name too.
fn clean_name(name: &str) -> Result<String, String> {
    let mapped: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let joined = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = joined.chars().take(MAX_NAME_CHARS).collect();
    out = out.trim_matches(|c| c == ' ' || c == '.').to_string();
    if out.is_empty() {
        return Err("a preset in it has no name".into());
    }
    let stem = out.split('.').next().unwrap_or("").trim().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    Ok(if device { format!("Preset {out}") } else { out })
}

fn save(db: &PreferencesDb, presets: Vec<Preset>, effects: EffectPresets) -> Result<Imported, String> {
    let mut done = Imported::default();
    let fail = |done: &Imported, e: String| {
        let added: Vec<&str> = done.earcons.iter().chain(&done.effects).map(String::as_str).collect();
        if added.is_empty() { e } else { format!("{e} (already added: {})", added.join(", ")) }
    };
    for mut preset in presets {
        // The same preset imported twice is not added again.
        let there = earcons::load(&preset.name);
        if there.is_some_and(|old| earcons::EVENTS.iter().all(|e| old.sound(e.key) == preset.sound(e.key))) {
            done.already_there.push(preset.name);
            continue;
        }
        preset.name = earcons::unused_name(&preset.name);
        earcons::save(&preset).map_err(|e| fail(&done, format!("\"{}\" couldn't be saved: {e}", preset.name)))?;
        done.earcons.push(preset.name);
    }
    for (name, settings) in effects {
        let existing = crate::effect_presets::sound_effects(db);
        if existing.iter().any(|p| p.name.eq_ignore_ascii_case(&name) && p.settings == settings) {
            done.already_there.push(name);
            continue;
        }
        let taken = |n: &str| existing.iter().any(|p| p.name.eq_ignore_ascii_case(n));
        let free = if !taken(&name) {
            name
        } else {
            (2..).map(|i| format!("{name} ({i})")).find(|n| !taken(n)).unwrap()
        };
        db.upsert_sound_effect_preset(&free, &settings).map_err(|e| fail(&done, format!("\"{free}\" couldn't be saved: {e}")))?;
        done.effects.push(free);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn wav(rate: u32) -> Vec<u8> {
        let data: Vec<u8> = (0..800i16).flat_map(|i| ((i % 40) * 400).to_le_bytes()).collect();
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * 2).to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    fn read(json: &str, extra: &[(&str, &[u8])]) -> Result<(Vec<Preset>, EffectPresets), String> {
        let mut entries: Vec<(&str, &[u8])> = vec![("pack.json", json.as_bytes())];
        entries.extend_from_slice(extra);
        read_pack(Cursor::new(zip_of(&entries)))
    }

    fn pack(body: &str) -> String {
        format!(r#"{{"format":"ScanMaster sound pack","version":1,{body}}}"#)
    }

    #[test]
    fn a_good_pack_is_read() {
        let json = pack(
            r#""earcons":[{"name":"My: pack","sounds":{"bold_on":"sounds/ding.wav","italic_on":"Wood: Bell","comment":null}}],
               "effects":[{"name":"Cave","reverb":{"mix":0.5,"room_size":0.9}}]"#,
        );
        let (presets, effects) = read(&json, &[("sounds/ding.wav", &wav(22050))]).unwrap();
        assert_eq!(presets[0].name, "My pack");
        assert!(matches!(presets[0].sound("bold_on"), Sound::Wav { ref name, .. } if name == "ding.wav"));
        assert_eq!(presets[0].sound("italic_on"), Sound::Builtin("Wood: Bell".into()));
        assert_eq!(presets[0].sound("comment"), Sound::None);
        assert_eq!(effects[0].0, "Cave");
        assert_eq!(effects[0].1.reverb.unwrap().room_size, 0.9);
    }

    #[test]
    fn bad_packs_are_refused() {
        let ding = wav(22050);
        let slow = wav(1);
        let one = |sound: &str| pack(&format!(r#""earcons":[{{"name":"x","sounds":{{"bold_on":"{sound}"}}}}]"#));
        let cases: &[(String, &[(&str, &[u8])], &str)] = &[
            (one("sounds/../a.wav"), &[("sounds/a.wav", &ding)], "sounds folder"),
            (one("sounds/sub/a.wav"), &[], "sounds folder"),
            (one("sounds/a.wav"), &[], "no sounds/a.wav"),
            (one("sounds/a.wav"), &[("sounds/a.wav", b"hello")], "not a WAV"),
            (one("sounds/a.wav"), &[("sounds/a.wav", &slow)], "sample rate"),
            (one("Trumpet"), &[], "doesn't have"),
            (one("Bell"), &[("../evil.txt", b"x")], "unsafe path"),
            (pack(r#""earcons":[{"name":"x","sounds":{"nope":"Bell"}}]"#), &[], "unknown event"),
            (pack(r#""effects":[{"name":"x"}]"#), &[], "no effect"),
            (pack(r#""effects":[{"name":"x","reverbe":{}}]"#), &[], "unknown effect"),
            (pack(r#""effects":[{"name":"x","reverb":{"mix":1e30,"room_size":0}}]"#), &[], "out of range"),
            (pack(r#""effects":[{"name":" . ","reverb":{"mix":0.1,"room_size":0}}]"#), &[], "no name"),
            (pack(r#""effects":[]"#), &[], "no presets"),
            (r#"{"format":"other","version":1}"#.into(), &[], "isn't a ScanMaster"),
        ];
        for (json, extra, expected) in cases {
            let error = read(json, extra).expect_err(json);
            assert!(error.contains(expected), "{json}: {error}");
        }
        assert!(read_pack(Cursor::new(b"PK not a zip".to_vec())).is_err());
        assert!(read_pack(Cursor::new(zip_of(&[("readme.txt", b"x")]))).is_err());
    }

    #[test]
    fn oversized_contents_are_refused() {
        // Small when compressed, over the limit once unpacked.
        let big = vec![0u8; MAX_SOUND_BYTES as usize + 1];
        let json = pack(r#""earcons":[{"name":"x","sounds":{"bold_on":"sounds/a.wav"}}]"#);
        assert!(read(&json, &[("sounds/a.wav", &big)]).unwrap_err().contains("too big"));
        let many: Vec<(String, &[u8])> = (0..=MAX_ENTRIES).map(|i| (format!("f{i}"), &b""[..])).collect();
        let many: Vec<(&str, &[u8])> = many.iter().map(|(n, b)| (n.as_str(), *b)).collect();
        assert!(read(&json, &many).unwrap_err().contains("too many files"));
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(clean_name("..\\..\\a/b").unwrap(), "a b");
        assert_eq!(clean_name("con").unwrap(), "Preset con");
        assert_eq!(clean_name("COM1.x").unwrap(), "Preset COM1.x");
        assert_eq!(clean_name(&"a".repeat(500)).unwrap().len(), MAX_NAME_CHARS);
        assert!(clean_name("...").is_err());
    }
}
