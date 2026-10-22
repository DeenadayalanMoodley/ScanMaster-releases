using System;
using ScanMaster.Core.Audio;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

/// <summary>Shared helpers for building the per-block voice resolver used by both
/// the single-document and batch audio exporters.</summary>
public static class AudioExportSupport
{
    /// <summary>Builds a resolver that maps each block to an
    /// engine/voice/rate/volume. Rates flow through as SAPI scale (−10..+10)
    /// — the engines accept that natively (Sapi5 directly; WinRT and
    /// Supertonic map to their native speed ranges internally).</summary>
    public static Func<Block, RenderVoice> BuildResolver(AudioExportOptions opt, PreferencesDb prefs)
    {
        if (!opt.UsePerStyleProfile)
        {
            var fixedVoice = new RenderVoice(opt.Engine, opt.Voice, opt.Rate, opt.Volume);
            return _ => fixedVoice;
        }

        var profile = prefs.GetActiveSpeechProfile();
        if (profile is null)
        {
            var fixedVoice = new RenderVoice(opt.Engine, opt.Voice, opt.Rate, opt.Volume);
            return _ => fixedVoice;
        }

        string engine       = NormalizeEngine(profile.Engine);
        int    profileRate  = profile.Rate;
        int    profileVol   = profile.Volume <= 0 ? 100 : profile.Volume;
        int    profileId    = profile.Id;
        string defaultVoice = profile.Voice;

        return block =>
        {
            var es = prefs.GetElementSpeechStyle(profileId, block.Style);
            string? voice = es is not null && !string.IsNullOrEmpty(es.VoiceId) ? es.VoiceId : defaultVoice;
            int rate = es is not null && es.Rate != 0 ? es.Rate : profileRate;
            int vol  = es is not null ? (es.Volume <= 0 ? profileVol : es.Volume) : profileVol;
            return new RenderVoice(engine, voice, rate, vol);
        };
    }

    public static string NormalizeEngine(string? engine) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => "winrt",
        "supertonic" => "supertonic",
        "kokoro"     => "kokoro",
        "piper"      => "piper",
        _            => "sapi5",
    };
}
