// SAPI5 offline renderer — System.Speech with output redirected to a WAV stream.
// Synchronous Speak() to a MemoryStream gives playback-free synthesis suitable
// for background-thread batch rendering.

using System;
using System.IO;
using System.Linq;
using System.Speech.Synthesis;
using System.Threading;

namespace ScanMaster.Core.Audio;

public sealed class Sapi5Renderer : IAudioRenderer
{
    private readonly SpeechSynthesizer _synth = new();
    private string? _currentVoice;

    public string Engine => "sapi5";

    public RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(22050);
        ct.ThrowIfCancellationRequested();

        if (!string.IsNullOrEmpty(voice) && voice != _currentVoice)
        {
            try { _synth.SelectVoice(voice); _currentVoice = voice; } catch { /* keep current */ }
        }
        // SpeechSynthesizer.Rate is natively −10..+10 — the caller already
        // hands us SAPI scale (AudioExportSupport.BuildResolver), so no
        // conversion is needed here. A previous version treated this as
        // legacy WPM and ran it through the WPM→SAPI formula a second time,
        // which silently rendered every export at the wrong (much slower)
        // speed — e.g. rate 0 (normal) came out as −8.
        _synth.Rate   = Math.Clamp(rate, -10, 10);
        _synth.Volume = Math.Clamp(volume, 0, 100);

        using var ms = new MemoryStream();
        _synth.SetOutputToWaveStream(ms);
        try
        {
            _synth.Speak(text);
        }
        finally
        {
            _synth.SetOutputToNull();
        }
        ms.Position = 0;
        return WavCodec.Read(ms.ToArray());
    }

    public void Dispose() => _synth.Dispose();
}
