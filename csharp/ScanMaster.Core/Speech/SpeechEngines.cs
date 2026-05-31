// SAPI5 and WinRT speech engine implementations.
//
// Sapi5Engine:
//   Uses System.Speech.Synthesis — ships with .NET 8 on Windows.
//   No extra NuGet package needed.
//
// WinRtEngine:
//   Uses Windows.Media.SpeechSynthesis WinRT API.
//   Available on .NET 8 with net8.0-windows10.0.19041.0 TFM.
//   Neural voices: Microsoft Aria (en-US), Microsoft Jenny (en-US), etc.

using System;
using System.Collections.Generic;
using System.Speech.Synthesis;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Speech;

// -------------------------------------------------------------------------
// SAPI5 (System.Speech.Synthesis)
// -------------------------------------------------------------------------
public class Sapi5Engine : ISpeechEngine, IDisposable
{
    private readonly SpeechSynthesizer _synth = new();

    public string Name      => "SAPI5";
    public bool   Available => true;

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        var list = new List<VoiceInfo>();
        foreach (var v in _synth.GetInstalledVoices())
        {
            if (!v.Enabled) continue;
            var i = v.VoiceInfo;
            list.Add(new VoiceInfo(i.Name, i.Culture.Name,
                i.Gender.ToString(), "SAPI5"));
        }
        return list.AsReadOnly();
    }

    public void SetVoice(string name)
    {
        try { _synth.SelectVoice(name); }
        catch { /* voice not found — keep current */ }
    }

    public void SetRate(int wpm)
    {
        // SAPI5 rate: -10 (slowest) to +10 (fastest); 200wpm ≈ 0
        var rate = Math.Clamp((int)((wpm - 200) / 25.0), -10, 10);
        _synth.Rate = rate;
    }

    public void SetVolume(int percent)
        => _synth.Volume = Math.Clamp(percent, 0, 100);

    public Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();
        return Task.Run(() =>
        {
            _synth.Speak(text);
        }, ct);
    }

    public Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        return Task.Run(() =>
        {
            _synth.SpeakSsml(ssml);
        }, ct);
    }

    public void Stop() => _synth.SpeakAsyncCancelAll();

    public void Dispose() => _synth.Dispose();
}

// -------------------------------------------------------------------------
// WinRT SpeechSynthesis (neural voices)
// -------------------------------------------------------------------------
public class WinRtEngine : ISpeechEngine
{
    public string Name      => "WinRT";
    public bool   Available => OperatingSystem.IsWindowsVersionAtLeast(10);

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        // TODO: enumerate via Windows.Media.SpeechSynthesis.SpeechSynthesizer.AllVoices
        // return Windows.Media.SpeechSynthesis.SpeechSynthesizer.AllVoices
        //     .Select(v => new VoiceInfo(v.DisplayName, v.Language, v.Gender.ToString(), "WinRT"))
        //     .ToList().AsReadOnly();
        return Array.Empty<VoiceInfo>();
    }

    public void SetVoice(string name) { /* TODO */ }
    public void SetRate(int wpm)      { /* TODO */ }
    public void SetVolume(int pct)    { /* TODO */ }

    public Task SpeakAsync(string text, CancellationToken ct = default)
    {
        // TODO: var synth = new Windows.Media.SpeechSynthesis.SpeechSynthesizer();
        //       var stream = await synth.SynthesizeTextToStreamAsync(text);
        //       var player = new Windows.Media.Playback.MediaPlayer();
        //       player.Source = Windows.Media.Core.MediaSource.CreateFromStream(stream, stream.ContentType);
        //       player.Play();
        throw new NotImplementedException(
            "WinRT speech: implement via Windows.Media.SpeechSynthesis.SpeechSynthesizer.");
    }

    public Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
        => SpeakAsync(ssml, ct);

    public void Stop() { /* TODO: cancel in-progress media player */ }
}

// -------------------------------------------------------------------------
// Speech manager — selects engine and provides a unified interface
// -------------------------------------------------------------------------
public sealed class SpeechManager : IDisposable
{
    private ISpeechEngine _active;
    private readonly Sapi5Engine _sapi5 = new();
    private readonly WinRtEngine _winrt = new();

    public SpeechManager() => _active = _sapi5;

    public void UseEngine(string name)
    {
        _active = name.ToLowerInvariant() switch
        {
            "winrt" when _winrt.Available => _winrt,
            _                             => _sapi5,
        };
    }

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        var all = new List<VoiceInfo>(_sapi5.GetVoices());
        if (_winrt.Available) all.AddRange(_winrt.GetVoices());
        return all.AsReadOnly();
    }

    public void SetVoice(string name)  => _active.SetVoice(name);
    public void SetRate(int wpm)       => _active.SetRate(wpm);
    public void SetVolume(int pct)     => _active.SetVolume(pct);

    public Task SpeakAsync(string text,   CancellationToken ct = default) => _active.SpeakAsync(text, ct);
    public Task SpeakSsmlAsync(string ssml, CancellationToken ct = default) => _active.SpeakSsmlAsync(ssml, ct);
    public void Stop() => _active.Stop();

    public void Dispose()
    {
        _sapi5.Dispose();
    }
}
