// WinRT offline renderer — Windows.Media.SpeechSynthesis neural voices.
// SynthesizeTextToStreamAsync already returns a complete WAV stream, so no
// MediaPlayer is involved.  Blocking on the async call is safe here because the
// exporter runs on a background thread with no SynchronizationContext.

using System;
using System.IO;
using System.Linq;
using System.Threading;
using Windows.Media.SpeechSynthesis;
using Windows.Storage.Streams;

namespace ScanMaster.Core.Audio;

public sealed class WinRtRenderer : IAudioRenderer
{
    private readonly SpeechSynthesizer _synth = new();
    private string? _currentVoice;

    public string Engine => "winrt";

    public RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(24000);
        ct.ThrowIfCancellationRequested();

        // Cache the resolved voice like Sapi5Renderer does — AllVoices is a
        // linear scan over every installed voice, and re-running it on every
        // single block (thousands of times on a large book) when the voice
        // hasn't changed is pure waste.
        if (!string.IsNullOrEmpty(voice) && voice != _currentVoice)
        {
            var v = SpeechSynthesizer.AllVoices.FirstOrDefault(x => x.DisplayName == voice || x.Id == voice);
            if (v is not null) { _synth.Voice = v; _currentVoice = voice; }
        }
        // SpeakingRate is a 1.0-normal multiplier; map from the caller's SAPI
        // scale (−10..+10, 0 = normal) instead of treating it as WPM — the
        // old `rate / 200.0` formula made rate 0 (normal) evaluate to 0.0,
        // clamped to the 0.5 floor, so every export ran at minimum speed
        // unless the user cranked the rate slider to its maximum.
        _synth.Options.SpeakingRate = Math.Clamp(1.0 + rate * 0.1, 0.5, 4.0);
        _synth.Options.AudioVolume  = Math.Clamp(volume / 100.0, 0.0, 1.0);

        using SpeechSynthesisStream stream =
            _synth.SynthesizeTextToStreamAsync(text).AsTask(ct).GetAwaiter().GetResult();

        using var net = new MemoryStream();
        using (var src = stream.AsStreamForRead())
            src.CopyTo(net);

        return WavCodec.Read(net.ToArray());
    }

    public void Dispose() => _synth.Dispose();
}
