// Optional DSP effects for a voice's audio output -- either a speech
// profile's "default" voice, or one per-style/element voice override
// (ScanMaster.Core.Preferences.ElementSpeechStyle).
//
// Two-layer design:
//   EffectSelection  -- what a speech profile / element style actually
//                        stores: per effect type, just "enabled?" + "which
//                        named preset?". Lightweight, and always reflects
//                        the CURRENT preset definition (presets are
//                        editable via Preferences > Effect Presets), not a
//                        frozen snapshot of parameters at save time.
//   VoiceEffectSettings -- the fully-resolved parameter bundle the DSP
//                        chain (EffectsChainBuilder) actually consumes.
//                        Built by resolving an EffectSelection's preset
//                        names against PreferencesDb's effect_presets
//                        table (see EffectPresetResolver).
//
// Each effect's own parameter record is persisted (as JSON) inside a
// PreferencesDb effect_presets row, keyed by effect type + preset name.

using System;
using System.Text.Json;

namespace ScanMaster.Core.Speech;

/// <summary>The 8 supported voice effects. String values (not the enum
/// itself) are what's actually persisted -- see EffectTypeNames.</summary>
public enum EffectType
{
    Reverb, Echo, Compression, Chorus, Distortion, Flanger, Gargle, Equalizer,
}

public static class EffectTypeNames
{
    public static readonly EffectType[] All =
    {
        EffectType.Reverb, EffectType.Echo, EffectType.Compression, EffectType.Chorus,
        EffectType.Distortion, EffectType.Flanger, EffectType.Gargle, EffectType.Equalizer,
    };

    public static string DisplayName(EffectType t) => t switch
    {
        EffectType.Reverb      => "Reverb",
        EffectType.Echo        => "Echo",
        EffectType.Compression => "Compression",
        EffectType.Chorus      => "Chorus",
        EffectType.Distortion  => "Distortion",
        EffectType.Flanger     => "Flanger",
        EffectType.Gargle      => "Gargle",
        EffectType.Equalizer   => "Equalizer",
        _ => t.ToString(),
    };
}

// ── Per-effect parameter records (what a preset row actually stores) ───────

public sealed record ReverbParams(float Mix = 0.3f, float RoomSize = 0.5f);

public sealed record EchoParams(float DelayMs = 250f, float Feedback = 0.35f, float Mix = 0.3f);

public sealed record CompressionParams(float ThresholdDb = -18f, float Ratio = 3f);

public sealed record ChorusParams(float Mix = 0.3f, float DepthMs = 4f, float RateHz = 1.0f, float Feedback = 0.15f);

public sealed record DistortionParams(float GainDb = 6f, float Edge = 30f);

public sealed record FlangerParams(float Mix = 0.4f, float DepthMs = 2.5f, float RateHz = 0.3f, float Feedback = 0.4f);

public sealed record GargleParams(float RateHz = 20f, bool SquareWave = true);

/// <summary>3-band EQ: low-shelf / peaking-mid / high-shelf, each independently gained.</summary>
public sealed record EqualizerParams(float BassDb = 0f, float MidDb = 0f, float TrebleDb = 0f);

// ── EffectSelection: what a speech profile / element style stores ──────────

public sealed record EffectSlot(bool Enabled = false, string? PresetName = null);

public sealed record EffectSelection(
    EffectSlot? Reverb = null, EffectSlot? Echo = null, EffectSlot? Compression = null,
    EffectSlot? Chorus = null, EffectSlot? Distortion = null, EffectSlot? Flanger = null,
    EffectSlot? Gargle = null, EffectSlot? Equalizer = null)
{
    public static readonly EffectSelection None = new();

    public EffectSlot Get(EffectType t) => t switch
    {
        EffectType.Reverb      => Reverb      ?? new EffectSlot(),
        EffectType.Echo        => Echo        ?? new EffectSlot(),
        EffectType.Compression => Compression ?? new EffectSlot(),
        EffectType.Chorus      => Chorus      ?? new EffectSlot(),
        EffectType.Distortion  => Distortion  ?? new EffectSlot(),
        EffectType.Flanger     => Flanger     ?? new EffectSlot(),
        EffectType.Gargle      => Gargle      ?? new EffectSlot(),
        EffectType.Equalizer   => Equalizer   ?? new EffectSlot(),
        _ => new EffectSlot(),
    };

    public EffectSelection With(EffectType t, EffectSlot slot) => t switch
    {
        EffectType.Reverb      => this with { Reverb = slot },
        EffectType.Echo        => this with { Echo = slot },
        EffectType.Compression => this with { Compression = slot },
        EffectType.Chorus      => this with { Chorus = slot },
        EffectType.Distortion  => this with { Distortion = slot },
        EffectType.Flanger     => this with { Flanger = slot },
        EffectType.Gargle      => this with { Gargle = slot },
        EffectType.Equalizer   => this with { Equalizer = slot },
        _ => this,
    };

    public bool IsNoOp =>
        !(Reverb?.Enabled ?? false) && !(Echo?.Enabled ?? false) && !(Compression?.Enabled ?? false) &&
        !(Chorus?.Enabled ?? false) && !(Distortion?.Enabled ?? false) && !(Flanger?.Enabled ?? false) &&
        !(Gargle?.Enabled ?? false) && !(Equalizer?.Enabled ?? false);

    public string ToJson() => JsonSerializer.Serialize(this);

    public static EffectSelection? FromJson(string? json)
    {
        if (string.IsNullOrWhiteSpace(json)) return null;
        try { return JsonSerializer.Deserialize<EffectSelection>(json); }
        catch { return null; }
    }
}

// ── VoiceEffectSettings: the resolved bundle the DSP chain consumes ────────

public sealed record VoiceEffectSettings(
    bool ReverbEnabled = false, ReverbParams? Reverb = null,
    bool EchoEnabled = false, EchoParams? Echo = null,
    bool CompressionEnabled = false, CompressionParams? Compression = null,
    bool ChorusEnabled = false, ChorusParams? Chorus = null,
    bool DistortionEnabled = false, DistortionParams? Distortion = null,
    bool FlangerEnabled = false, FlangerParams? Flanger = null,
    bool GargleEnabled = false, GargleParams? Gargle = null,
    bool EqualizerEnabled = false, EqualizerParams? Equalizer = null)
{
    public static readonly VoiceEffectSettings None = new();

    public bool IsNoOp => !ReverbEnabled && !EchoEnabled && !CompressionEnabled &&
        !ChorusEnabled && !DistortionEnabled && !FlangerEnabled && !GargleEnabled && !EqualizerEnabled;
}
