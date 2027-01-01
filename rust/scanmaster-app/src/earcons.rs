//! Earcons: short sounds that say what the cursor has reached - a comment,
//! a bookmark, a heading, a list or table, and the formatting of the text
//! (bold starts, bold ends, a link, a highlight and so on).
//!
//! Which sound each event makes is an earcon preset: the built-in presets
//! (Standard, Essentials and the packs in `STYLES`) and any number of your own, kept as
//! `.smearcons` files (JSON; sound files you chose are inside them) in the
//! `earcons` folder of the user data folder, so a preset can be exported,
//! shared and imported as a single file. Preferences > Earcons chooses the
//! preset, edits your own, and turns the sounds on or off.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// An event that can have a sound: (key, what it is, Standard's sound).
pub(crate) struct Event {
    pub key: &'static str,
    pub label: &'static str,
    standard: &'static str,
}

const fn ev(key: &'static str, label: &'static str, standard: &'static str) -> Event {
    Event { key, label, standard }
}

pub(crate) const EVENTS: &[Event] = &[
    ev("comment", "Cursor on a comment", "Rising chime"),
    ev("comment_line", "Line with a comment", "Soft note"),
    ev("bookmark", "Cursor on a bookmark", "Bell"),
    ev("bookmark_line", "Line with a bookmark", "Tick"),
    ev("heading_1", "Heading 1", "Step 1"),
    ev("heading_2", "Heading 2", "Step 2"),
    ev("heading_3", "Heading 3", "Step 3"),
    ev("heading_4", "Heading 4", "Step 4"),
    ev("heading_5", "Heading 5", "Step 5"),
    ev("heading_6", "Heading 6", "Step 6"),
    ev("heading_off", "Leaving a heading", ""),
    ev("list_on", "List starts", "Chord up"),
    ev("list_off", "List ends", "Chord down"),
    ev("list_item", "Another list item (bullet or number)", "Pop"),
    ev("table_on", "Table starts", "Low bell"),
    ev("table_off", "Table ends", "Knock"),
    ev("quote_on", "Quote starts", "Trill"),
    ev("quote_off", "Quote ends", ""),
    ev("paragraph_style", "Other paragraph style", ""),
    ev("align", "Alignment changes", ""),
    ev("bold_on", "Bold starts", "Rising pair"),
    ev("bold_off", "Bold ends", "Falling pair"),
    ev("italic_on", "Italic starts", "Rising sweep"),
    ev("italic_off", "Italic ends", "Falling sweep"),
    ev("underline_on", "Underline starts", "Up pluck"),
    ev("underline_off", "Underline ends", "Down pluck"),
    ev("strike_on", "Strikethrough starts", "Up buzz"),
    ev("strike_off", "Strikethrough ends", "Down buzz"),
    ev("superscript_on", "Superscript starts", "High blip"),
    ev("superscript_off", "Superscript ends", ""),
    ev("subscript_on", "Subscript starts", "Low blip"),
    ev("subscript_off", "Subscript ends", ""),
    ev("highlight_on", "Highlight starts", "Up wood"),
    ev("highlight_off", "Highlight ends", "Down wood"),
    ev("link_on", "Link starts", "Double tap"),
    ev("link_off", "Link ends", ""),
    ev("colour", "Text colour changes", "Tock"),
    ev("font", "Font changes", ""),
    ev("size", "Font size changes", ""),
    ev("char_style", "Character style (speaker) changes", ""),
    ev("equation", "Equation", ""),
    ev("image", "Picture", "Shutter"),
    ev("camera_shutter", "Camera shutter (a picture is taken from the camera)", "Camera shutter"),
];

/// The events the Essentials preset keeps (the rest are silent in it).
const ESSENTIALS: &[&str] = &[
    "comment", "comment_line", "bookmark", "bookmark_line", "heading_1", "heading_2", "heading_3", "heading_4",
    "heading_5", "heading_6", "list_on", "list_off", "list_item", "table_on", "table_off", "link_on", "image", "camera_shutter",
];

pub(crate) const BUILT_IN_PRESETS: &[&str] =
    &["Standard", "Essentials", "Wood blocks", "Retro game", "Glass chimes", "Soft tones", "Drums"];
pub(crate) const FILE_EXTENSION: &str = "smearcons";
const FORMAT_NAME: &str = "ScanMaster earcons";

// ── Sounds ──

/// What an event sounds like.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Sound {
    /// No sound.
    None,
    /// One of the built-in sounds, by name (`BUILT_IN_SOUNDS`).
    Builtin(String),
    /// A sound file you chose (a WAV file), kept in the preset.
    Wav {
        /// The file's name, for showing.
        name: String,
        /// The file itself, base64.
        data: String,
    },
}

impl Sound {
    /// What the sound is called, for showing.
    pub(crate) fn describe(&self) -> String {
        match self {
            Sound::None => "None".into(),
            Sound::Builtin(n) => n.clone(),
            Sound::Wav { name, .. } => format!("File: {name}"),
        }
    }
}

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
    /// Odd harmonics, softened.
    Square,
    /// A plucked string: a fast-fading bright sound.
    Pluck,
    /// A bell's inharmonic partials, with a long ring.
    Bell,
    Noise,
}

/// A built-in sound: notes (frequency, seconds; frequency 0 is a rest)
/// played in turn, or with `sweep` one note gliding to the next's pitch.
struct Synth {
    name: &'static str,
    wave: Wave,
    notes: &'static [(f32, f32)],
    sweep: bool,
    volume: f32,
}

const fn s(name: &'static str, wave: Wave, notes: &'static [(f32, f32)], sweep: bool, volume: f32) -> Synth {
    Synth { name, wave, notes, sweep, volume }
}

const SYNTHS: &[Synth] = &[
    s("Rising chime", Wave::Sine, &[(1047.0, 0.07), (1319.0, 0.09)], false, 0.22),
    s("Falling chime", Wave::Sine, &[(1319.0, 0.07), (1047.0, 0.09)], false, 0.22),
    s("Soft note", Wave::Sine, &[(1568.0, 0.045)], false, 0.12),
    s("Tick", Wave::Triangle, &[(3000.0, 0.012)], false, 0.18),
    s("Tock", Wave::Triangle, &[(900.0, 0.02)], false, 0.2),
    s("Bell", Wave::Bell, &[(1760.0, 0.35)], false, 0.16),
    s("Low bell", Wave::Bell, &[(880.0, 0.35)], false, 0.18),
    s("High blip", Wave::Sine, &[(1760.0, 0.04)], false, 0.18),
    s("Low blip", Wave::Sine, &[(440.0, 0.05)], false, 0.24),
    s("Rising pair", Wave::Triangle, &[(880.0, 0.045), (1175.0, 0.06)], false, 0.18),
    s("Falling pair", Wave::Triangle, &[(1175.0, 0.045), (880.0, 0.06)], false, 0.18),
    s("Rising sweep", Wave::Sine, &[(600.0, 0.09), (1400.0, 0.0)], true, 0.18),
    s("Falling sweep", Wave::Sine, &[(1400.0, 0.09), (600.0, 0.0)], true, 0.18),
    s("Up pluck", Wave::Pluck, &[(523.0, 0.05), (784.0, 0.08)], false, 0.24),
    s("Down pluck", Wave::Pluck, &[(784.0, 0.05), (523.0, 0.08)], false, 0.24),
    s("Up buzz", Wave::Square, &[(220.0, 0.05), (330.0, 0.06)], false, 0.14),
    s("Down buzz", Wave::Square, &[(330.0, 0.05), (220.0, 0.06)], false, 0.14),
    s("Up wood", Wave::Triangle, &[(1200.0, 0.025), (1600.0, 0.035)], false, 0.2),
    s("Down wood", Wave::Triangle, &[(1600.0, 0.025), (1200.0, 0.035)], false, 0.2),
    s("Double tap", Wave::Triangle, &[(1175.0, 0.03), (0.0, 0.03), (1175.0, 0.03)], false, 0.18),
    s("Pop", Wave::Sine, &[(300.0, 0.045), (150.0, 0.0)], true, 0.3),
    s("Chord up", Wave::Sine, &[(523.0, 0.035), (659.0, 0.035), (784.0, 0.06)], false, 0.2),
    s("Chord down", Wave::Sine, &[(784.0, 0.035), (659.0, 0.035), (523.0, 0.06)], false, 0.2),
    s("Trill", Wave::Sine, &[(1319.0, 0.03), (1480.0, 0.03), (1319.0, 0.03), (1480.0, 0.03)], false, 0.16),
    s("Shutter", Wave::Noise, &[(1.0, 0.03), (0.0, 0.03), (1.0, 0.03)], false, 0.12),
    // A camera: a sharp click as the shutter opens, a short gap, a softer one as it closes.
    s("Camera shutter", Wave::Noise, &[(1.0, 0.012), (0.0, 0.055), (0.7, 0.02)], false, 0.32),
    s("Knock", Wave::Pluck, &[(180.0, 0.06)], false, 0.35),
    s("Step 1", Wave::Triangle, &[(1047.0, 0.07)], false, 0.2),
    s("Step 2", Wave::Triangle, &[(932.0, 0.07)], false, 0.2),
    s("Step 3", Wave::Triangle, &[(831.0, 0.07)], false, 0.2),
    s("Step 4", Wave::Triangle, &[(740.0, 0.07)], false, 0.21),
    s("Step 5", Wave::Triangle, &[(659.0, 0.07)], false, 0.22),
    s("Step 6", Wave::Triangle, &[(587.0, 0.07)], false, 0.23),
];

/// An earcon pack's instrument: it plays the built-in sounds' tunes in its
/// own voice. Its sounds are named "Wood: Rising chime" and so on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Style {
    Wood,
    Retro,
    Glass,
    Soft,
    Drum,
}

/// (the pack's preset name, the prefix of its sounds, the instrument)
const STYLES: &[(&str, &str, Style)] = &[
    ("Wood blocks", "Wood", Style::Wood),
    ("Retro game", "Retro", Style::Retro),
    ("Glass chimes", "Glass", Style::Glass),
    ("Soft tones", "Soft", Style::Soft),
    ("Drums", "Drum", Style::Drum),
];

/// The built-in sound called `name`: its tune, and the pack instrument if the name has one.
fn find_built_in(name: &str) -> Option<(&'static Synth, Option<Style>)> {
    let (style, base) = match name.split_once(": ") {
        Some((prefix, base)) => (Some(STYLES.iter().find(|s| s.1 == prefix)?.2), base),
        None => (None, name),
    };
    SYNTHS.iter().find(|s| s.name == base).map(|s| (s, style))
}

/// Whether `name` is a built-in sound.
pub(crate) fn is_built_in_sound(name: &str) -> bool {
    find_built_in(name).is_some()
}

/// The sounds to offer for a preset using `sound_names`: those of the packs it
/// uses, then the standard ones.
pub(crate) fn sounds_to_offer<'a>(sound_names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let used: std::collections::HashSet<&str> = sound_names.filter_map(|n| n.split_once(": ").map(|p| p.0)).collect();
    let mut out = Vec::new();
    for (_, prefix, _) in STYLES.iter().filter(|s| used.contains(s.1)) {
        out.extend(built_in_sounds().map(|n| format!("{prefix}: {n}")));
    }
    out.extend(built_in_sounds().map(String::from));
    out
}

/// A tune played by a pack's instrument.
fn synth_styled(sy: &Synth, style: Style) -> Vec<f32> {
    // The camera and picture shutters are noise, the same in every pack but for level.
    if matches!(sy.wave, Wave::Noise) {
        return synth(sy);
    }
    // (pitch factor, lowest, highest, length factor)
    let (pitch, low, high, stretch) = match style {
        Style::Wood => (0.75, 160.0, 2200.0, 1.6),
        Style::Retro => (1.0, 110.0, 3000.0, 1.0),
        Style::Glass => (2.0, 700.0, 6000.0, 1.0),
        Style::Soft => (0.5, 130.0, 1200.0, 1.8),
        Style::Drum => (0.5, 80.0, 1500.0, 1.4),
    };
    let tune = |f: f32| if f <= 0.0 { 0.0 } else { (f * pitch).clamp(low, high) };
    let tau = 2.0 * std::f32::consts::PI;
    let mut out: Vec<f32> = Vec::new();
    let mut start = 0usize;
    let mut noise: u32 = 0x9e37_79b9;
    for (i, &(freq, secs)) in sy.notes.iter().enumerate() {
        if sy.sweep && secs <= 0.0 {
            continue;
        }
        let n = (secs * stretch * RATE as f32) as usize;
        let to = if sy.sweep { sy.notes.get(i + 1).map_or(freq, |x| x.0) } else { freq };
        let (from, to) = (tune(freq), tune(to));
        // Glass notes go on ringing over the ones that follow.
        let len = if style == Style::Glass { n + (0.22 * RATE as f32) as usize } else { n };
        if out.len() < start + len {
            out.resize(start + len, 0.0);
        }
        let attack_secs = if style == Style::Soft { 0.022 } else { 0.002 };
        let attack = ((attack_secs * RATE as f32) as usize).min(n / 2).max(1);
        let mut phase = 0.0f32;
        for k in 0..len {
            if from <= 0.0 {
                break;
            }
            let t = (k as f32 / n.max(1) as f32).min(1.0);
            let mut f = from + (to - from) * t;
            let secs_in = k as f32 / RATE as f32;
            match style {
                // An arpeggio of a note and the fifth above it.
                Style::Retro if (secs_in / 0.016) as usize % 2 == 1 => f *= 1.5,
                // A drum: the pitch drops quickly after the hit.
                Style::Drum => f *= 0.45 + 1.1 * (-secs_in / 0.018).exp(),
                _ => {}
            }
            phase += tau * f / RATE as f32;
            let into = |d: f32| if k < attack { k as f32 / attack as f32 } else { (-((k - attack) as f32) / (n.max(1) as f32 * d)).exp() };
            // Fades the last 4 ms, so a note cut short doesn't click.
            let release = ((len - k) as f32 / (0.004 * RATE as f32)).min(1.0);
            let v = match style {
                Style::Wood => (phase.sin() + 0.45 * (4.0 * phase).sin() * (-secs_in / 0.012).exp()) * into(0.17) * 1.5,
                Style::Retro => {
                    let square = if phase.sin() >= 0.0 { 1.0 } else { -1.0 };
                    square * into(1.6) * 0.5
                }
                Style::Glass => (phase.sin() + 0.45 * (2.76 * phase).sin() + 0.2 * (5.4 * phase).sin()) * into(1.1) * 0.6,
                Style::Soft => phase.sin() * into(0.6) * 1.1,
                Style::Drum => {
                    noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let hiss = (noise >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
                    (phase.sin() + 0.7 * hiss * (-secs_in / 0.004).exp()) * into(0.3) * 1.3
                }
            };
            out[start + k] += v * release * sy.volume;
        }
        start += n;
    }
    for v in &mut out {
        *v = v.clamp(-1.0, 1.0);
    }
    out
}

/// The built-in sounds' names, in the order they are offered.
pub(crate) fn built_in_sounds() -> impl Iterator<Item = &'static str> {
    SYNTHS.iter().map(|s| s.name)
}

const RATE: u32 = 22050;
/// Custom sounds are cut off after this long.
const MAX_SECONDS: f32 = 4.0;

fn synth(sy: &Synth) -> Vec<f32> {
    let mut out = Vec::new();
    let mut noise: u32 = 0x1234_5678;
    for (i, &(freq, secs)) in sy.notes.iter().enumerate() {
        if sy.sweep && secs <= 0.0 {
            continue;
        }
        let n = (secs * RATE as f32) as usize;
        let attack = ((0.004 * RATE as f32) as usize).min(n / 2).max(1);
        let to = if sy.sweep { sy.notes.get(i + 1).map_or(freq, |x| x.0) } else { freq };
        let (decay, ring) = match sy.wave {
            Wave::Pluck => (0.18, 1.0),
            Wave::Bell => (0.45, 1.0),
            _ => (0.35, 1.0),
        };
        let mut phase = 0.0f32;
        for k in 0..n {
            let t = k as f32 / n.max(1) as f32;
            let f = freq + (to - freq) * t;
            phase += 2.0 * std::f32::consts::PI * f / RATE as f32;
            let env = if k < attack { k as f32 / attack as f32 } else { (-((k - attack) as f32) / (n as f32 * decay)).exp() * ring };
            let v = if freq <= 0.0 {
                0.0
            } else {
                match sy.wave {
                    Wave::Sine => phase.sin(),
                    Wave::Triangle => (2.0 / std::f32::consts::PI) * phase.sin().asin(),
                    Wave::Square => phase.sin() + (3.0 * phase).sin() / 3.0 + (5.0 * phase).sin() / 5.0,
                    Wave::Pluck => phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin(),
                    Wave::Bell => phase.sin() + 0.6 * (2.76 * phase).sin() + 0.3 * (5.4 * phase).sin(),
                    Wave::Noise => {
                        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (noise >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
                    }
                }
            };
            out.push(v * env * sy.volume);
        }
    }
    out
}

/// The samples (mono, `RATE`) of a sound, at full volume.
pub(crate) fn samples(sound: &Sound) -> Vec<f32> {
    match sound {
        Sound::None => Vec::new(),
        Sound::Builtin(name) => match find_built_in(name) {
            Some((sy, Some(style))) => synth_styled(sy, style),
            Some((sy, None)) => synth(sy),
            None => Vec::new(),
        },
        Sound::Wav { data, .. } => {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .ok()
                .and_then(|b| decode_wav(&b).ok())
                .unwrap_or_default()
        }
    }
}

/// A WAV file (PCM 8/16/24/32-bit or 32-bit float, any channels and rate)
/// as mono samples at `RATE`, at most `MAX_SECONDS` long.
pub(crate) fn decode_wav(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut format, mut channels, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut data: Option<&[u8]> = None;
    let mut i = 12;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &bytes[i + 8..(i + 8 + len).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            format = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
            if format == 0xFFFE && body.len() >= 26 {
                format = u16::from_le_bytes([body[24], body[25]]);
            }
        } else if id == b"data" {
            data = Some(body);
        }
        i += 8 + len + (len & 1);
    }
    let data = data.ok_or("the WAV file has no sound data")?;
    if channels == 0 || rate == 0 {
        return Err("the WAV file's format is missing".into());
    }
    let width = (bits as usize).div_ceil(8);
    let frame = width * channels as usize;
    if frame == 0 {
        return Err("the WAV file's format is missing".into());
    }
    let sample = |b: &[u8]| -> f32 {
        match (format, bits) {
            (3, 32) => f32::from_le_bytes(b[0..4].try_into().unwrap()),
            (1, 8) => (b[0] as f32 - 128.0) / 128.0,
            (1, 16) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            (1, 24) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            (1, 32) => i32::from_le_bytes(b[0..4].try_into().unwrap()) as f32 / 2_147_483_648.0,
            _ => 0.0,
        }
    };
    if !matches!((format, bits), (3, 32) | (1, 8) | (1, 16) | (1, 24) | (1, 32)) {
        return Err(format!("this kind of WAV file isn't supported (format {format}, {bits}-bit)"));
    }
    let max_in = (MAX_SECONDS * rate as f32) as usize;
    let mono: Vec<f32> = data
        .chunks_exact(frame)
        .take(max_in)
        .map(|f| f.chunks_exact(width).map(sample).sum::<f32>() / channels as f32)
        .collect();
    // Resample (linear) to RATE.
    if rate == RATE {
        return Ok(mono);
    }
    let out_len = (mono.len() as f64 * RATE as f64 / rate as f64) as usize;
    Ok((0..out_len)
        .map(|k| {
            let pos = k as f64 * rate as f64 / RATE as f64;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = mono.get(j).copied().unwrap_or(0.0);
            let b = mono.get(j + 1).copied().unwrap_or(a);
            a + (b - a) * frac
        })
        .collect())
}

/// Mono 16-bit WAV file bytes of `samples`.
fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

// ── Presets ──

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preset {
    /// "ScanMaster earcons", so an import can tell it is one.
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub version: u32,
    pub name: String,
    /// Each event's sound, by `Event::key`. An event that isn't here (one
    /// added after the preset was made) has Standard's sound.
    #[serde(default)]
    pub sounds: BTreeMap<String, Sound>,
}

impl Preset {
    fn new(name: &str) -> Self {
        Preset { format: FORMAT_NAME.into(), version: 1, name: name.into(), sounds: BTreeMap::new() }
    }

    /// The sound of event `key`.
    pub(crate) fn sound(&self, key: &str) -> Sound {
        if let Some(s) = self.sounds.get(key) {
            return s.clone();
        }
        standard_sound(key)
    }
}

fn standard_sound(key: &str) -> Sound {
    match EVENTS.iter().find(|e| e.key == key) {
        Some(e) if !e.standard.is_empty() => Sound::Builtin(e.standard.into()),
        _ => Sound::None,
    }
}

/// A built-in preset, every event set.
fn built_in(name: &str) -> Option<Preset> {
    let essentials = name == "Essentials";
    let style = STYLES.iter().find(|s| s.0 == name);
    if !essentials && style.is_none() && name != "Standard" {
        return None;
    }
    let mut p = Preset::new(name);
    for e in EVENTS {
        let sound = match (standard_sound(e.key), style) {
            _ if essentials && !ESSENTIALS.contains(&e.key) => Sound::None,
            (Sound::Builtin(n), Some((_, prefix, _))) => Sound::Builtin(format!("{prefix}: {n}")),
            (sound, _) => sound,
        };
        p.sounds.insert(e.key.into(), sound);
    }
    Some(p)
}

pub(crate) fn is_built_in(name: &str) -> bool {
    BUILT_IN_PRESETS.iter().any(|b| b.eq_ignore_ascii_case(name))
}

/// The folder your presets are kept in.
fn folder() -> Option<std::path::PathBuf> {
    let paths = crate::app_paths::AppPaths::resolve().ok()?;
    let dir = paths.user_data_directory.join("earcons");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

/// A file name for preset `name` (characters Windows doesn't allow replaced).
fn file_name(name: &str) -> String {
    let safe: String = name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
    format!("{}.{FILE_EXTENSION}", safe.trim())
}

/// Every preset's name: the built-in ones, then yours (A to Z).
pub(crate) fn preset_names() -> Vec<String> {
    let mut mine: Vec<String> = folder()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case(FILE_EXTENSION)))
        .filter_map(|e| read_file(&e.path()).ok().map(|p| p.name))
        .filter(|n| !is_built_in(n))
        .collect();
    mine.sort_by_key(|n| n.to_lowercase());
    mine.dedup();
    BUILT_IN_PRESETS.iter().map(|s| s.to_string()).chain(mine).collect()
}

fn read_file(path: &std::path::Path) -> Result<Preset, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&text)
}

/// A preset from the text of a `.smearcons` file.
pub(crate) fn parse(text: &str) -> Result<Preset, String> {
    let p: Preset = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("this isn't an earcons preset ({e})"))?;
    if p.format != FORMAT_NAME {
        return Err("this isn't an earcons preset".into());
    }
    if p.name.trim().is_empty() {
        return Err("the preset has no name".into());
    }
    Ok(p)
}

/// Preset `name` (a built-in one or yours).
pub(crate) fn load(name: &str) -> Option<Preset> {
    if let Some(p) = built_in(name) {
        return Some(p);
    }
    let dir = folder()?;
    // By file name first, then by the name inside (a file renamed by hand).
    read_file(&dir.join(file_name(name))).ok().filter(|p| p.name == name).or_else(|| {
        std::fs::read_dir(&dir).ok()?.flatten().find_map(|e| read_file(&e.path()).ok().filter(|p| p.name == name))
    })
}

/// Saves your preset (not a built-in one).
pub(crate) fn save(preset: &Preset) -> Result<(), String> {
    if is_built_in(&preset.name) {
        return Err(format!("\"{}\" is a built-in preset and can't be changed", preset.name));
    }
    let dir = folder().ok_or("the earcons folder can't be found")?;
    let mut p = preset.clone();
    p.format = FORMAT_NAME.into();
    p.version = 1;
    let text = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(file_name(&p.name)), text).map_err(|e| e.to_string())?;
    reload();
    Ok(())
}

/// Deletes your preset `name`.
pub(crate) fn delete(name: &str) -> Result<(), String> {
    if is_built_in(name) {
        return Err(format!("\"{name}\" is a built-in preset and can't be deleted"));
    }
    let dir = folder().ok_or("the earcons folder can't be found")?;
    let path = dir.join(file_name(name));
    if path.exists() {
        std::fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    reload();
    Ok(())
}

/// A name not yet used by a preset: `base`, or `base (2)` and so on.
pub(crate) fn unused_name(base: &str) -> String {
    let names = preset_names();
    let dir = folder();
    let taken = |n: &str| {
        names.iter().any(|x| x.eq_ignore_ascii_case(n)) || dir.as_ref().is_some_and(|d| d.join(file_name(n)).exists())
    };
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base} ({i})")).find(|n| !taken(n)).unwrap()
}

/// Makes `name` a copy of preset `from` (every event set, so it stays the
/// same even if Standard changes).
pub(crate) fn copy(from: &str, name: &str) -> Result<Preset, String> {
    let src = load(from).ok_or_else(|| format!("preset \"{from}\" wasn't found"))?;
    let mut p = Preset::new(name);
    for e in EVENTS {
        p.sounds.insert(e.key.into(), src.sound(e.key));
    }
    save(&p)?;
    Ok(p)
}

/// Writes preset `name` to `path`, sound files and all, for sharing.
pub(crate) fn export(name: &str, path: &std::path::Path) -> Result<(), String> {
    let src = load(name).ok_or_else(|| format!("preset \"{name}\" wasn't found"))?;
    let mut p = Preset::new(&src.name);
    for e in EVENTS {
        p.sounds.insert(e.key.into(), src.sound(e.key));
    }
    let text = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// A sound from a WAV file you chose (checked to be one we can play).
pub(crate) fn sound_from_file(path: &std::path::Path) -> Result<Sound, String> {
    use base64::Engine as _;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("the sound file is too big (over 4 MB); choose a short sound".into());
    }
    let samples = decode_wav(&bytes)?;
    if samples.is_empty() {
        return Err("the sound file is empty".into());
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("sound.wav").to_string();
    Ok(Sound::Wav { name, data: base64::engine::general_purpose::STANDARD.encode(bytes) })
}

// ── Settings and playing ──

struct Active {
    preset: Preset,
    enabled: bool,
    during_reading: bool,
    volume: f32,
    /// Each event's samples, made when first played.
    cache: BTreeMap<String, std::rc::Rc<Vec<f32>>>,
}

thread_local! {
    static ACTIVE: std::cell::RefCell<Option<Active>> = const { std::cell::RefCell::new(None) };
}

fn with_active<R>(f: impl FnOnce(&mut Active) -> R) -> R {
    ACTIVE.with(|c| {
        let mut slot = c.borrow_mut();
        if slot.is_none() {
            let db = crate::preferences_db_for_dialogs();
            let get = |k: &str| db.as_ref().and_then(|d| d.get_setting(k)).filter(|v| !v.is_empty());
            let name = get("prefs.earcon_preset").unwrap_or_else(|| "Standard".into());
            let preset = load(&name).or_else(|| built_in("Standard")).unwrap_or_default();
            *slot = Some(Active {
                preset,
                enabled: get("prefs.earcons_enabled").map_or(true, |v| v != "false" && v != "0"),
                during_reading: get("prefs.earcons_reading").map_or(true, |v| v != "false" && v != "0"),
                volume: get("prefs.earcon_volume").and_then(|v| v.parse::<f32>().ok()).unwrap_or(80.0).clamp(0.0, 100.0) / 100.0,
                cache: BTreeMap::new(),
            });
        }
        f(slot.as_mut().unwrap())
    })
}

/// Settings or presets changed: read them again next time.
pub(crate) fn reload() {
    ACTIVE.with(|c| *c.borrow_mut() = None);
}

pub(crate) fn enabled() -> bool {
    with_active(|a| a.enabled)
}

pub(crate) fn during_reading() -> bool {
    with_active(|a| a.during_reading)
}

/// Plays the sounds of `keys` (several at once are mixed, each a moment
/// after the one before), if earcons are on.
pub(crate) fn play(keys: &[&str]) {
    if keys.is_empty() {
        return;
    }
    let (on, volume, parts) = with_active(|a| {
        let parts: Vec<std::rc::Rc<Vec<f32>>> = keys
            .iter()
            .map(|k| {
                if let Some(s) = a.cache.get(*k) {
                    return s.clone();
                }
                let s = std::rc::Rc::new(samples(&a.preset.sound(k)));
                a.cache.insert(k.to_string(), s.clone());
                s
            })
            .filter(|s| !s.is_empty())
            .collect();
        (a.enabled, a.volume, parts)
    });
    if !on || parts.is_empty() {
        return;
    }
    let refs: Vec<&[f32]> = parts.iter().map(|p| p.as_slice()).collect();
    play_samples(&mix(&refs), volume);
}

/// Plays one sound now, at the volume set (for trying sounds out).
pub(crate) fn preview(sound: &Sound) {
    let volume = with_active(|a| a.volume);
    play_samples(&samples(sound), volume.max(0.05));
}

/// The sounds laid over each other, each 60 ms after the one before.
fn mix(parts: &[&[f32]]) -> Vec<f32> {
    let gap = (0.06 * RATE as f32) as usize;
    let len = parts.iter().enumerate().map(|(i, p)| i * gap + p.len()).max().unwrap_or(0);
    let mut out = vec![0.0f32; len];
    for (i, p) in parts.iter().enumerate() {
        for (k, v) in p.iter().enumerate() {
            out[i * gap + k] += v;
        }
    }
    out
}

fn play_samples(samples: &[f32], volume: f32) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    // The bytes being played; replaced only after stopping what plays.
    static PLAYING: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
    if samples.is_empty() || volume <= 0.0 {
        return;
    }
    let scaled: Vec<f32> = samples.iter().map(|s| s * volume).collect();
    let Ok(mut buf) = PLAYING.lock() else { return };
    unsafe {
        let _ = PlaySoundW(windows::core::PCWSTR::null(), None, SND_NODEFAULT);
        *buf = wav_bytes(&scaled);
        let _ = PlaySoundW(windows::core::PCWSTR(buf.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

// ── Formatting as the cursor moves ──

/// The formatting at a position (`EditorBackend::format_at`'s lines).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Format(BTreeMap<String, String>);

impl Format {
    pub(crate) fn parse(text: &str) -> Self {
        Format(
            text.lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    fn has(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    fn heading(&self) -> u32 {
        self.get("heading").and_then(|h| h.parse().ok()).unwrap_or(0)
    }

    fn quote(&self) -> bool {
        self.get("style").is_some_and(|s| s.to_lowercase().contains("quote"))
    }

    /// A paragraph style that isn't a heading, a quote or the normal one.
    fn other_style(&self) -> Option<&str> {
        self.get("style").filter(|s| self.heading() == 0 && !self.quote() && !s.eq_ignore_ascii_case("Normal"))
    }
}

/// The events moving from `old` to `new` makes.
pub(crate) fn changes(old: &Format, new: &Format) -> Vec<&'static str> {
    let mut out = Vec::new();
    // The paragraph.
    let (h0, h1) = (old.heading(), new.heading());
    if h1 != h0 {
        if (1..=6).contains(&h1) {
            out.push(["heading_1", "heading_2", "heading_3", "heading_4", "heading_5", "heading_6"][h1 as usize - 1]);
        } else if h1 == 0 {
            out.push("heading_off");
        }
    }
    for (key, on, off) in [("list", "list_on", "list_off"), ("table", "table_on", "table_off")] {
        match (old.has(key), new.has(key)) {
            (false, true) => out.push(on),
            (true, false) => out.push(off),
            _ => {}
        }
    }
    // Moving between the items of a list; the first one reached has the list's own sound.
    if old.has("list") && new.has("item") && old.get("item") != new.get("item") {
        out.push("list_item");
    }
    match (old.quote(), new.quote()) {
        (false, true) => out.push("quote_on"),
        (true, false) => out.push("quote_off"),
        _ => {}
    }
    if new.other_style().is_some() && new.other_style() != old.other_style() {
        out.push("paragraph_style");
    }
    if old.get("align") != new.get("align") {
        out.push("align");
    }
    // The text. A link's own look (underline, colour) isn't said as well.
    let link_changed = old.has("link") != new.has("link");
    let toggles = [
        ("bold", "bold_on", "bold_off"),
        ("italic", "italic_on", "italic_off"),
        ("underline", "underline_on", "underline_off"),
        ("strike", "strike_on", "strike_off"),
        ("superscript", "superscript_on", "superscript_off"),
        ("subscript", "subscript_on", "subscript_off"),
        ("highlight", "highlight_on", "highlight_off"),
        ("link", "link_on", "link_off"),
    ];
    for (key, on, off) in toggles {
        if key == "underline" && link_changed {
            continue;
        }
        match (old.has(key), new.has(key)) {
            (false, true) => out.push(on),
            (true, false) => out.push(off),
            _ => {}
        }
    }
    if !link_changed && old.get("colour") != new.get("colour") {
        out.push("colour");
    }
    if old.get("font") != new.get("font") {
        out.push("font");
    }
    if old.get("size") != new.get("size") {
        out.push("size");
    }
    if new.has("charstyle") && old.get("charstyle") != new.get("charstyle") {
        out.push("char_style");
    }
    if new.has("math") && !old.has("math") {
        out.push("equation");
    }
    if new.has("image") && !old.has("image") {
        out.push("image");
    }
    out
}

thread_local! {
    /// (tab, text length, formatting) where the cursor last was.
    static LAST_FORMAT: std::cell::RefCell<Option<(usize, i32, Format)>> = const { std::cell::RefCell::new(None) };
}

/// After the cursor moves: the formatting events, compared with where it
/// was. Nothing on the first look at a tab, or when the text changed (that
/// was typing, not moving).
pub(crate) fn format_events(tab: usize, length: i32, now: Format) -> Vec<&'static str> {
    LAST_FORMAT.with(|c| {
        let mut last = c.borrow_mut();
        let events = match last.as_ref() {
            Some((t, len, old)) if *t == tab && *len == length => changes(old, &now),
            _ => Vec::new(),
        };
        *last = Some((tab, length, now));
        events
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_sound_is_made_and_every_event_has_a_known_sound() {
        for sy in SYNTHS {
            assert!(!synth(sy).is_empty(), "{}", sy.name);
            assert!(synth(sy).iter().all(|v| v.abs() <= 1.0), "{} clips", sy.name);
        }
        for e in EVENTS {
            assert!(e.standard.is_empty() || SYNTHS.iter().any(|s| s.name == e.standard), "{}", e.key);
        }
        let keys: std::collections::HashSet<_> = EVENTS.iter().map(|e| e.key).collect();
        assert_eq!(keys.len(), EVENTS.len(), "event keys are unique");
        assert!(ESSENTIALS.iter().all(|k| keys.contains(k)));
    }

    #[test]
    fn every_pack_makes_every_sound_and_sounds_different() {
        for (preset, prefix, style) in STYLES {
            assert!(is_built_in(preset));
            for sy in SYNTHS {
                let v = synth_styled(sy, *style);
                assert!(v.iter().any(|x| x.abs() > 0.02), "{prefix}: {} is silent", sy.name);
                assert!(v.iter().all(|x| x.abs() < 0.999), "{prefix}: {} clips", sy.name);
                assert!(v.len() < RATE as usize, "{prefix}: {} is over a second", sy.name);
                assert!(is_built_in_sound(&format!("{prefix}: {}", sy.name)));
            }
            let p = built_in(preset).unwrap();
            assert_eq!(p.sound("bold_on"), Sound::Builtin(format!("{prefix}: Rising pair")));
            assert_eq!(p.sound("italic_off"), Sound::Builtin(format!("{prefix}: Falling sweep")));
            assert_eq!(p.sound("heading_off"), Sound::None);
        }
        let chime = &SYNTHS[0];
        let all: Vec<Vec<f32>> = std::iter::once(synth(chime)).chain(STYLES.iter().map(|s| synth_styled(chime, s.2))).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(all.iter().skip(i + 1).all(|b| a != b));
        }
        assert!(!is_built_in_sound("Brass: Rising chime"));
        assert!(!is_built_in_sound("Wood: Nothing"));
        assert_eq!(sounds_to_offer(std::iter::once("Wood: Bell"))[0], "Wood: Rising chime");
        assert_eq!(sounds_to_offer(std::iter::once("Bell")).len(), SYNTHS.len());
    }

    #[test]
    fn each_further_list_item_has_its_own_sound() {
        let f = |item: u32| Format::parse(&format!("list=bullet\nitem={item}\n"));
        assert_eq!(changes(&Format::parse(""), &f(3)), vec!["list_on"]);
        assert_eq!(changes(&f(3), &f(4)), vec!["list_item"]);
        assert!(changes(&f(4), &f(4)).is_empty());
        assert_eq!(changes(&f(4), &Format::parse("")), vec!["list_off"]);
    }

    #[test]
    fn a_wav_file_is_read_back() {
        let tone: Vec<f32> = (0..2205).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        let back = decode_wav(&wav_bytes(&tone)).unwrap();
        assert_eq!(back.len(), tone.len());
        assert!((back[100] - tone[100]).abs() < 0.001);
        // Stereo 44.1 kHz 16-bit comes back as mono at RATE.
        let mut st = wav_bytes(&[]);
        st[22] = 2; // channels
        st[24..28].copy_from_slice(&44100u32.to_le_bytes());
        let frames = 4410usize;
        let mut data = Vec::new();
        for _ in 0..frames { data.extend_from_slice(&1000i16.to_le_bytes()); data.extend_from_slice(&1000i16.to_le_bytes()); }
        st.truncate(40);
        st.extend_from_slice(&(data.len() as u32).to_le_bytes());
        st.extend_from_slice(&data);
        let mono = decode_wav(&st).unwrap();
        assert!((mono.len() as i32 - 2205).abs() <= 1, "{}", mono.len());
        assert!(decode_wav(b"not a wav").is_err());
    }

    #[test]
    fn presets_round_trip_and_fill_in_missing_events() {
        let mut p = Preset::new("Mine");
        p.sounds.insert("bold_on".into(), Sound::None);
        p.sounds.insert("comment".into(), Sound::Wav { name: "x.wav".into(), data: "AAAA".into() });
        let text = serde_json::to_string(&p).unwrap();
        let back = parse(&text).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.sound("bold_on"), Sound::None);
        assert_eq!(back.sound("italic_on"), Sound::Builtin("Rising sweep".into()));
        assert!(parse("{\"name\":\"x\"}").is_err(), "needs the format name");
        assert_eq!(built_in("Essentials").unwrap().sound("bold_on"), Sound::None);
        assert_eq!(built_in("Essentials").unwrap().sound("heading_2"), Sound::Builtin("Step 2".into()));
    }

    #[test]
    fn formatting_changes_make_the_right_events() {
        let f = Format::parse;
        assert_eq!(changes(&f(""), &f("bold=1\n")), vec!["bold_on"]);
        assert_eq!(changes(&f("bold=1\nitalic=1\n"), &f("")), vec!["bold_off", "italic_off"]);
        assert_eq!(changes(&f("style=Normal\n"), &f("style=Heading 2\nheading=2\n")), vec!["heading_2"]);
        assert_eq!(changes(&f("heading=2\n"), &f("")), vec!["heading_off"]);
        // A link's underline and colour come with it, unsaid.
        assert_eq!(changes(&f(""), &f("link=http://x\nunderline=1\ncolour=#0000ff\n")), vec!["link_on"]);
        assert_eq!(changes(&f("list=bullet\n"), &f("list=bullet\ntable=1\n")), vec!["table_on"]);
        assert_eq!(changes(&f("style=Quote\n"), &f("style=Normal\n")), vec!["quote_off"]);
        assert!(changes(&f("bold=1\n"), &f("bold=1\n")).is_empty());
    }

    #[test]
    fn typing_or_a_new_tab_makes_no_events() {
        let f = Format::parse;
        assert!(format_events(0, 10, f("")).is_empty(), "first look");
        assert_eq!(format_events(0, 10, f("bold=1\n")), vec!["bold_on"]);
        assert!(format_events(0, 11, f("")).is_empty(), "text changed: typing");
        assert!(format_events(1, 11, f("bold=1\n")).is_empty(), "another tab");
    }
}
