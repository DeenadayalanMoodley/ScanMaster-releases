// Resolves an EffectSelection (per-effect enabled flag + preset name,
// what a speech profile/element style actually stores) into a fully
// parameterized VoiceEffectSettings (what the DSP chain actually needs),
// by looking up each enabled effect's named preset in PreferencesDb.
//
// Resolving fresh at apply time (rather than freezing parameters into the
// profile/style at save time) is deliberate: editing a preset in
// Preferences > Effect Presets should immediately change the sound of
// every profile/style that references it by name, not just new ones.

using System;
using System.Text.Json;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Speech;

public static class EffectPresetResolver
{
    public static VoiceEffectSettings Resolve(PreferencesDb db, EffectSelection? selection)
    {
        if (selection is null || selection.IsNoOp) return VoiceEffectSettings.None;

        var reverbSlot = selection.Get(EffectType.Reverb);
        var echoSlot = selection.Get(EffectType.Echo);
        var compSlot = selection.Get(EffectType.Compression);
        var chorusSlot = selection.Get(EffectType.Chorus);
        var distSlot = selection.Get(EffectType.Distortion);
        var flangerSlot = selection.Get(EffectType.Flanger);
        var gargleSlot = selection.Get(EffectType.Gargle);
        var eqSlot = selection.Get(EffectType.Equalizer);

        return new VoiceEffectSettings(
            ReverbEnabled: reverbSlot.Enabled,
            Reverb: reverbSlot.Enabled ? Load<ReverbParams>(db, EffectType.Reverb, reverbSlot.PresetName) : null,
            EchoEnabled: echoSlot.Enabled,
            Echo: echoSlot.Enabled ? Load<EchoParams>(db, EffectType.Echo, echoSlot.PresetName) : null,
            CompressionEnabled: compSlot.Enabled,
            Compression: compSlot.Enabled ? Load<CompressionParams>(db, EffectType.Compression, compSlot.PresetName) : null,
            ChorusEnabled: chorusSlot.Enabled,
            Chorus: chorusSlot.Enabled ? Load<ChorusParams>(db, EffectType.Chorus, chorusSlot.PresetName) : null,
            DistortionEnabled: distSlot.Enabled,
            Distortion: distSlot.Enabled ? Load<DistortionParams>(db, EffectType.Distortion, distSlot.PresetName) : null,
            FlangerEnabled: flangerSlot.Enabled,
            Flanger: flangerSlot.Enabled ? Load<FlangerParams>(db, EffectType.Flanger, flangerSlot.PresetName) : null,
            GargleEnabled: gargleSlot.Enabled,
            Gargle: gargleSlot.Enabled ? Load<GargleParams>(db, EffectType.Gargle, gargleSlot.PresetName) : null,
            EqualizerEnabled: eqSlot.Enabled,
            Equalizer: eqSlot.Enabled ? Load<EqualizerParams>(db, EffectType.Equalizer, eqSlot.PresetName) : null);
    }

    private static T? Load<T>(PreferencesDb db, EffectType type, string? presetName) where T : class
    {
        if (string.IsNullOrEmpty(presetName)) return null;
        var preset = db.GetEffectPreset(EffectTypeNames.DisplayName(type), presetName);
        if (preset is null) return null;
        try { return JsonSerializer.Deserialize<T>(preset.ParamsJson); }
        catch { return null; }
    }
}
