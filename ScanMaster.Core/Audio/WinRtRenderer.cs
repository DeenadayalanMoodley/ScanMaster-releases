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

    public string Engine => "winrt";

    public RenderedAudio Render(string text, string? voice, int rateWpm, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(24000);
        ct.ThrowIfCancellationRequested();

        if (!string.IsNullOrEmpty(voice))
        {
            var v = SpeechSynthesizer.AllVoices.FirstOrDefault(x => x.DisplayName == voice || x.Id == voice);
            if (v is not null) _synth.Voice = v;
        }
        _synth.Options.SpeakingRate = Math.Clamp(rateWpm / 200.0, 0.5, 4.0);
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
