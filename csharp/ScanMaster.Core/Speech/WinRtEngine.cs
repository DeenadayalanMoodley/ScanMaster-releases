// WinRT SpeechSynthesis engine — Microsoft neural voices (Aria, Jenny, Guy, etc.)
// Uses Windows.Media.SpeechSynthesis WinRT API, available on Windows 10+.
// Playback via Windows.Media.Playback.MediaPlayer.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Windows.Media.Playback;
using Windows.Media.SpeechSynthesis;
using Windows.Media.Core;

namespace ScanMaster.Core.Speech;

public sealed class WinRtEngine : ISpeechEngine, IDisposable
{
    private readonly SpeechSynthesizer _synth  = new();
    private readonly MediaPlayer       _player = new();
    private string?  _voiceName;
    private double   _rate   = 1.0;  // normal speed
    private double   _volume = 1.0;  // 0.0–1.0

    public string Name      => "WinRT";
    public bool   Available => OperatingSystem.IsWindowsVersionAtLeast(10, 0, 19041);

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        return SpeechSynthesizer.AllVoices
            .Select(v => new VoiceInfo(v.DisplayName, v.Language,
                v.Gender == VoiceGender.Male ? "Male" : "Female", "WinRT"))
            .ToList()
            .AsReadOnly();
    }

    public void SetVoice(string name)
    {
        _voiceName = name;
        var voice  = SpeechSynthesizer.AllVoices
            .FirstOrDefault(v => v.DisplayName == name
                              || v.Id == name);
        if (voice is not null) _synth.Voice = voice;
    }

    public void SetRate(int wordsPerMinute)
    {
        // WinRT SpeechAppendedSilence: SpeakingRate range 0.5–6.0; default=1.0
        // Map 50–500 wpm linearly to 0.5–4.0
        _rate = Math.Clamp(wordsPerMinute / 200.0, 0.5, 4.0);
        _synth.Options.SpeakingRate = _rate;
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _player.Volume = _volume;
    }

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();

        var stream = await _synth.SynthesizeTextToStreamAsync(text).AsTask(ct);
        _player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);

        var tcs = new TaskCompletionSource<bool>();
        void OnEnded(MediaPlayer sender, object args) { tcs.TrySetResult(true); }
        _player.MediaEnded += OnEnded;

        using var reg = ct.Register(() =>
        {
            _player.Pause();
            tcs.TrySetCanceled();
        });

        _player.Play();
        try   { await tcs.Task; }
        finally { _player.MediaEnded -= OnEnded; }
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        var stream = await _synth.SynthesizeSsmlToStreamAsync(ssml).AsTask(ct);
        _player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);

        var tcs = new TaskCompletionSource<bool>();
        void OnEnded(MediaPlayer sender, object args) { tcs.TrySetResult(true); }
        _player.MediaEnded += OnEnded;

        using var reg = ct.Register(() => { _player.Pause(); tcs.TrySetCanceled(); });
        _player.Play();
        try   { await tcs.Task; }
        finally { _player.MediaEnded -= OnEnded; }
    }

    public void Stop() => _player.Pause();

    public void Dispose()
    {
        _player.Dispose();
        _synth.Dispose();
    }
}
