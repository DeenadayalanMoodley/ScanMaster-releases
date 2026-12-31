//! Named presets for the eight voice effects, shared by Preferences >
//! Effect Presets (where presets are created, edited, renamed and deleted)
//! and the Voice Effects picker in Speech Settings (where a profile or a
//! document element chooses, per effect, Off or one of these presets).
//!
//! Each effect's settings are handled as a list of numbers in the order of
//! `EffectKind::fields` (a yes/no setting is 0 or 1), so both dialogs can
//! treat all eight effects the same way.

use scanmaster_core::audio_effects::{
    ChorusParams, CompressionParams, DistortionParams, EchoParams, EqualizerParams, FlangerParams, GargleParams, ReverbParams,
    VoiceEffectSettings,
};

use crate::preferences_db::PreferencesDb;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum EffectKind {
    Reverb,
    Echo,
    Compression,
    Chorus,
    Distortion,
    Flanger,
    Gargle,
    Equalizer,
}

/// One setting of an effect: its label and whether it is a yes/no setting.
pub(crate) struct Field {
    pub label: &'static str,
    pub yes_no: bool,
}

const fn num(label: &'static str) -> Field {
    Field { label, yes_no: false }
}

pub(crate) const ALL: [EffectKind; 8] = [
    EffectKind::Reverb,
    EffectKind::Echo,
    EffectKind::Compression,
    EffectKind::Chorus,
    EffectKind::Distortion,
    EffectKind::Flanger,
    EffectKind::Gargle,
    EffectKind::Equalizer,
];

impl EffectKind {
    pub(crate) fn label(self) -> &'static str {
        match self {
            EffectKind::Reverb => "Reverb",
            EffectKind::Echo => "Echo",
            EffectKind::Compression => "Compression",
            EffectKind::Chorus => "Chorus",
            EffectKind::Distortion => "Distortion",
            EffectKind::Flanger => "Flanger",
            EffectKind::Gargle => "Gargle",
            EffectKind::Equalizer => "Equalizer",
        }
    }

    pub(crate) fn fields(self) -> &'static [Field] {
        static REVERB: [Field; 2] = [num("Mix (0 to 1)"), num("Room size (0 to 1)")];
        static ECHO: [Field; 3] = [num("Delay (ms)"), num("Feedback (0 to 1)"), num("Mix (0 to 1)")];
        static COMPRESSION: [Field; 2] = [num("Threshold (dB)"), num("Ratio")];
        static CHORUS: [Field; 4] = [num("Mix (0 to 1)"), num("Depth (ms)"), num("Rate (Hz)"), num("Feedback (0 to 1)")];
        static DISTORTION: [Field; 2] = [num("Gain (dB)"), num("Edge (0 to 100)")];
        static GARGLE: [Field; 2] = [num("Rate (Hz)"), Field { label: "Square wave", yes_no: true }];
        static EQUALIZER: [Field; 3] = [num("Bass (dB)"), num("Mid (dB)"), num("Treble (dB)")];
        match self {
            EffectKind::Reverb => &REVERB,
            EffectKind::Echo => &ECHO,
            EffectKind::Compression => &COMPRESSION,
            EffectKind::Chorus | EffectKind::Flanger => &CHORUS,
            EffectKind::Distortion => &DISTORTION,
            EffectKind::Gargle => &GARGLE,
            EffectKind::Equalizer => &EQUALIZER,
        }
    }

    /// The default settings of a new preset.
    pub(crate) fn defaults(self) -> Vec<f32> {
        let mut s = VoiceEffectSettings::default();
        match self {
            EffectKind::Reverb => s.reverb = Some(ReverbParams::default()),
            EffectKind::Echo => s.echo = Some(EchoParams::default()),
            EffectKind::Compression => s.compression = Some(CompressionParams::default()),
            EffectKind::Chorus => s.chorus = Some(ChorusParams::default()),
            EffectKind::Distortion => s.distortion = Some(DistortionParams::default()),
            EffectKind::Flanger => s.flanger = Some(FlangerParams::default()),
            EffectKind::Gargle => s.gargle = Some(GargleParams::default()),
            EffectKind::Equalizer => s.equalizer = Some(EqualizerParams::default()),
        }
        self.values_in(&s).unwrap_or_default()
    }

    /// This effect's settings in `s`, or None when it is off.
    pub(crate) fn values_in(self, s: &VoiceEffectSettings) -> Option<Vec<f32>> {
        match self {
            EffectKind::Reverb => s.reverb.map(|p| vec![p.mix, p.room_size]),
            EffectKind::Echo => s.echo.map(|p| vec![p.delay_ms, p.feedback, p.mix]),
            EffectKind::Compression => s.compression.map(|p| vec![p.threshold_db, p.ratio]),
            EffectKind::Chorus => s.chorus.map(|p| vec![p.mix, p.depth_ms, p.rate_hz, p.feedback]),
            EffectKind::Distortion => s.distortion.map(|p| vec![p.gain_db, p.edge]),
            EffectKind::Flanger => s.flanger.map(|p| vec![p.mix, p.depth_ms, p.rate_hz, p.feedback]),
            EffectKind::Gargle => s.gargle.map(|p| vec![p.rate_hz, if p.square_wave { 1.0 } else { 0.0 }]),
            EffectKind::Equalizer => s.equalizer.map(|p| vec![p.bass_db, p.mid_db, p.treble_db]),
        }
    }

    /// Sets (or with None, turns off) this effect in `s`.
    pub(crate) fn set_in(self, s: &mut VoiceEffectSettings, values: Option<&[f32]>) {
        let v = |i: usize| values.and_then(|v| v.get(i).copied()).unwrap_or(0.0);
        let on = values.is_some();
        match self {
            EffectKind::Reverb => s.reverb = on.then(|| ReverbParams { mix: v(0), room_size: v(1) }),
            EffectKind::Echo => s.echo = on.then(|| EchoParams { delay_ms: v(0), feedback: v(1), mix: v(2) }),
            EffectKind::Compression => s.compression = on.then(|| CompressionParams { threshold_db: v(0), ratio: v(1) }),
            EffectKind::Chorus => s.chorus = on.then(|| ChorusParams { mix: v(0), depth_ms: v(1), rate_hz: v(2), feedback: v(3) }),
            EffectKind::Distortion => s.distortion = on.then(|| DistortionParams { gain_db: v(0), edge: v(1) }),
            EffectKind::Flanger => s.flanger = on.then(|| FlangerParams { mix: v(0), depth_ms: v(1), rate_hz: v(2), feedback: v(3) }),
            EffectKind::Gargle => s.gargle = on.then(|| GargleParams { rate_hz: v(0), square_wave: v(1) >= 0.5 }),
            EffectKind::Equalizer => s.equalizer = on.then(|| EqualizerParams { bass_db: v(0), mid_db: v(1), treble_db: v(2) }),
        }
    }
}

/// The saved presets of `kind`: (name, settings), sorted by name.
pub(crate) fn list(db: &PreferencesDb, kind: EffectKind) -> Vec<(String, Vec<f32>)> {
    fn map<T>(r: Result<Vec<crate::preferences_db::NamedPreset<T>>, String>, kind: EffectKind, wrap: impl Fn(T) -> VoiceEffectSettings) -> Vec<(String, Vec<f32>)> {
        r.unwrap_or_default().into_iter().filter_map(|p| Some((p.name, kind.values_in(&wrap(p.params))?))).collect()
    }
    let d = VoiceEffectSettings::default;
    match kind {
        EffectKind::Reverb => map(db.get_reverb_presets(), kind, |p| VoiceEffectSettings { reverb: Some(p), ..d() }),
        EffectKind::Echo => map(db.get_echo_presets(), kind, |p| VoiceEffectSettings { echo: Some(p), ..d() }),
        EffectKind::Compression => map(db.get_compression_presets(), kind, |p| VoiceEffectSettings { compression: Some(p), ..d() }),
        EffectKind::Chorus => map(db.get_chorus_presets(), kind, |p| VoiceEffectSettings { chorus: Some(p), ..d() }),
        EffectKind::Distortion => map(db.get_distortion_presets(), kind, |p| VoiceEffectSettings { distortion: Some(p), ..d() }),
        EffectKind::Flanger => map(db.get_flanger_presets(), kind, |p| VoiceEffectSettings { flanger: Some(p), ..d() }),
        EffectKind::Gargle => map(db.get_gargle_presets(), kind, |p| VoiceEffectSettings { gargle: Some(p), ..d() }),
        EffectKind::Equalizer => map(db.get_equalizer_presets(), kind, |p| VoiceEffectSettings { equalizer: Some(p), ..d() }),
    }
}

/// Creates or replaces the preset `name` of `kind` with `values`.
pub(crate) fn save(db: &PreferencesDb, kind: EffectKind, name: &str, values: &[f32]) -> Result<(), String> {
    let mut s = VoiceEffectSettings::default();
    kind.set_in(&mut s, Some(values));
    match kind {
        EffectKind::Reverb => db.upsert_reverb_preset(name, &s.reverb.unwrap()),
        EffectKind::Echo => db.upsert_echo_preset(name, &s.echo.unwrap()),
        EffectKind::Compression => db.upsert_compression_preset(name, &s.compression.unwrap()),
        EffectKind::Chorus => db.upsert_chorus_preset(name, &s.chorus.unwrap()),
        EffectKind::Distortion => db.upsert_distortion_preset(name, &s.distortion.unwrap()),
        EffectKind::Flanger => db.upsert_flanger_preset(name, &s.flanger.unwrap()),
        EffectKind::Gargle => db.upsert_gargle_preset(name, &s.gargle.unwrap()),
        EffectKind::Equalizer => db.upsert_equalizer_preset(name, &s.equalizer.unwrap()),
    }
}

pub(crate) fn delete(db: &PreferencesDb, kind: EffectKind, name: &str) -> Result<(), String> {
    match kind {
        EffectKind::Reverb => db.delete_reverb_preset(name),
        EffectKind::Echo => db.delete_echo_preset(name),
        EffectKind::Compression => db.delete_compression_preset(name),
        EffectKind::Chorus => db.delete_chorus_preset(name),
        EffectKind::Distortion => db.delete_distortion_preset(name),
        EffectKind::Flanger => db.delete_flanger_preset(name),
        EffectKind::Gargle => db.delete_gargle_preset(name),
        EffectKind::Equalizer => db.delete_equalizer_preset(name),
    }
}

// ── Sound effect presets ─────────────────────────────────────────────
//
// A sound effect preset is a whole set of effects under one name
// ("Telephone", "Cathedral"), chosen at the top of Voice Effects. Some are
// built in; sound packs add more, kept in the settings database.

pub(crate) struct SoundEffect {
    pub name: String,
    pub settings: VoiceEffectSettings,
    pub built_in: bool,
}

fn built_in_sound_effects() -> Vec<(&'static str, VoiceEffectSettings)> {
    let none = VoiceEffectSettings::default;
    let eq = |bass_db, mid_db, treble_db| Some(EqualizerParams { bass_db, mid_db, treble_db });
    let comp = |threshold_db, ratio| Some(CompressionParams { threshold_db, ratio });
    let dist = |gain_db, edge| Some(DistortionParams { gain_db, edge });
    let reverb = |mix, room_size| Some(ReverbParams { mix, room_size });
    let echo = |delay_ms, feedback, mix| Some(EchoParams { delay_ms, feedback, mix });
    let chorus = |mix, depth_ms, rate_hz, feedback| Some(ChorusParams { mix, depth_ms, rate_hz, feedback });
    let flanger = |mix, depth_ms, rate_hz, feedback| Some(FlangerParams { mix, depth_ms, rate_hz, feedback });
    let gargle = |rate_hz, square_wave| Some(GargleParams { rate_hz, square_wave });
    vec![
        ("Telephone", VoiceEffectSettings { equalizer: eq(-24.0, 5.0, -18.0), compression: comp(-24.0, 6.0), ..none() }),
        ("Old radio", VoiceEffectSettings { equalizer: eq(-18.0, 3.0, -12.0), distortion: dist(7.0, 25.0), ..none() }),
        ("Megaphone", VoiceEffectSettings { equalizer: eq(-20.0, 2.0, -6.0), distortion: dist(12.0, 70.0), echo: echo(70.0, 0.15, 0.2), ..none() }),
        ("Robot", VoiceEffectSettings { flanger: flanger(0.7, 0.2, 0.02, 0.9), gargle: gargle(55.0, false), ..none() }),
        ("Alien", VoiceEffectSettings { flanger: flanger(0.6, 6.0, 1.8, 0.8), chorus: chorus(0.5, 9.0, 3.5, 0.3), ..none() }),
        ("Underwater", VoiceEffectSettings { equalizer: eq(8.0, -4.0, -24.0), chorus: chorus(0.7, 12.0, 2.2, 0.35), ..none() }),
        ("Small room", VoiceEffectSettings { reverb: reverb(0.22, 0.3), ..none() }),
        ("Cathedral", VoiceEffectSettings { reverb: reverb(0.5, 0.9), ..none() }),
        ("Canyon echo", VoiceEffectSettings { echo: echo(450.0, 0.7, 0.7), ..none() }),
        ("Choir", VoiceEffectSettings { chorus: chorus(0.55, 7.0, 0.9, 0.2), reverb: reverb(0.25, 0.6), ..none() }),
        ("Dream", VoiceEffectSettings { chorus: chorus(0.4, 5.0, 0.4, 0.2), echo: echo(320.0, 0.35, 0.3), reverb: reverb(0.35, 0.75), ..none() }),
        ("Broadcast voice", VoiceEffectSettings { compression: comp(-20.0, 4.0), equalizer: eq(5.0, 0.0, 4.0), ..none() }),
        ("Warm", VoiceEffectSettings { equalizer: eq(7.0, 0.0, -6.0), ..none() }),
        ("Bright", VoiceEffectSettings { equalizer: eq(-6.0, 1.0, 9.0), ..none() }),
    ]
}

/// Every sound effect preset: the built-in ones, then imported ones (A to Z).
pub(crate) fn sound_effects(db: &PreferencesDb) -> Vec<SoundEffect> {
    let mut out: Vec<SoundEffect> = built_in_sound_effects()
        .into_iter()
        .map(|(name, settings)| SoundEffect { name: name.into(), settings, built_in: true })
        .collect();
    let mine = db.get_sound_effect_presets().unwrap_or_default();
    out.extend(mine.into_iter().map(|(name, settings)| SoundEffect { name, settings, built_in: false }));
    out
}

/// Settings match when every number agrees to 3 decimals (the database
/// stores them as floats).
pub(crate) fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0005)
}

/// After a preset's settings change from `old` to `new`: every speech
/// profile and document-element style that was using the old settings for
/// this effect (i.e. had that preset chosen) gets the new ones. Returns how
/// many were updated.
pub(crate) fn propagate(db: &PreferencesDb, kind: EffectKind, old: &[f32], new: &[f32]) -> usize {
    if same(old, new) {
        return 0;
    }
    let mut updated = 0;
    for mut profile in db.get_speech_profiles().unwrap_or_default() {
        if kind.values_in(&profile.effects).is_some_and(|v| same(&v, old)) {
            kind.set_in(&mut profile.effects, Some(new));
            if db.upsert_speech_profile(&profile).is_ok() {
                updated += 1;
            }
        }
        for mut style in db.get_element_speech_styles(profile.id).unwrap_or_default() {
            if kind.values_in(&style.effects).is_some_and(|v| same(&v, old)) {
                kind.set_in(&mut style.effects, Some(new));
                if db
                    .upsert_element_speech_style(
                        profile.id,
                        &style.element,
                        &style.voice_id,
                        style.rate,
                        style.volume,
                        style.pitch,
                        style.pan,
                        &style.effects,
                        style.pause_before_ms,
                        style.pause_after_ms,
                    )
                    .is_ok()
                {
                    updated += 1;
                }
            }
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_sound_effect_audibly_changes_the_sound() {
        let rate = 22050u32;
        // One second of a voice-like tone with pauses.
        let dry: Vec<f32> = (0..rate)
            .map(|i| {
                let t = i as f32 / rate as f32;
                let gate = if (t * 4.0) as u32 % 2 == 0 { 1.0 } else { 0.1 };
                let w = |f: f32| (2.0 * std::f32::consts::PI * f * t).sin();
                gate * (0.25 * w(130.0) + 0.15 * w(700.0) + 0.08 * w(2900.0) + 0.04 * w(5200.0))
            })
            .collect();
        let all = built_in_sound_effects();
        for (i, (name, settings)) in all.iter().enumerate() {
            let mut wet = dry.clone();
            let mut chain = scanmaster_core::audio_effects::build_chain(rate, 1, settings);
            scanmaster_core::audio_effects::apply_chain(&mut chain, &mut wet, 1);
            assert!(wet.iter().all(|v| v.is_finite() && v.abs() < 1.5), "{name}: peak {}", wet.iter().fold(0.0f32, |m, v| m.max(v.abs())));
            let energy = |v: &mut dyn Iterator<Item = f32>| v.map(|x| x * x).sum::<f32>();
            let change = energy(&mut wet.iter().zip(&dry).map(|(a, b)| a - b)) / energy(&mut dry.iter().copied());
            assert!(change > 0.05, "{name} hardly changes the sound ({change})");
            assert!(energy(&mut wet.iter().copied()) > 0.02 * energy(&mut dry.iter().copied()), "{name} is nearly silent");
            assert!(all.iter().skip(i + 1).all(|(n, s)| n != name && s != settings), "{name} is there twice");
        }
    }

    #[test]
    fn every_effect_round_trips_through_values() {
        for kind in ALL {
            let values = kind.defaults();
            assert_eq!(values.len(), kind.fields().len(), "{kind:?}");
            let mut s = VoiceEffectSettings::default();
            kind.set_in(&mut s, Some(&values));
            assert!(same(&kind.values_in(&s).unwrap(), &values), "{kind:?}");
            kind.set_in(&mut s, None);
            assert!(kind.values_in(&s).is_none());
        }
    }
}
