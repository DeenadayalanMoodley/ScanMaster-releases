// Offline (render-to-buffer) synthesis abstraction for audio export.
//
// Separate from ISpeechEngine on purpose: the live engines are wired to a
// MediaPlayer / the UI thread for playback, whereas export needs synchronous,
// playback-free synthesis on a background thread.  Each renderer wraps the same
// underlying TTS technology as its ISpeechEngine counterpart but produces a
// RenderedAudio buffer instead of pushing audio to the speakers.

using System;
using System.Threading;

namespace ScanMaster.Core.Audio;

public interface IAudioRenderer : IDisposable
{
    /// <summary>Engine identifier: "sapi5", "winrt", "supertonic", "kokoro" or "piper".</summary>
    string Engine { get; }

    /// <summary>Synthesises <paramref name="text"/> to a mono float buffer.
    /// <paramref name="voice"/> is the engine-specific voice name (null = default),
    /// <paramref name="rate"/> is the SAPI speaking-rate scale (−10..+10, 0 =
    /// normal — matches <c>AudioExportOptions.Rate</c> end-to-end; each
    /// implementation maps it to its own native speed range internally),
    /// <paramref name="volume"/> is 0–100.</summary>
    RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct);
}

public static class AudioRendererFactory
{
    /// <summary>Creates a renderer for the named engine, falling back to SAPI5.</summary>
    public static IAudioRenderer Create(string engine) => Create(engine, onnxThreads: 0);

    /// <summary>Creates a renderer with a cap on intra-op ONNX threads (Supertonic
    /// only — SAPI5 and WinRT ignore the value). 0 = ORT default. Used by the
    /// audio export's low priority levels to throttle CPU during long renders.</summary>
    public static IAudioRenderer Create(string engine, int onnxThreads) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => new WinRtRenderer(),
        "supertonic" => new SupertonicRenderer(onnxThreads),
        "kokoro"     => new KokoroRenderer(),
        "piper"      => new PiperRenderer(),
        _            => new Sapi5Renderer(),
    };

    /// <summary>Engine names that can actually produce audio on this machine.</summary>
    public static bool IsAvailable(string engine) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => OperatingSystem.IsWindowsVersionAtLeast(10, 0, 19041),
        "supertonic" => SupertonicRenderer.Available,
        "kokoro"     => KokoroRenderer.Available,
        "piper"      => PiperRenderer.Available,
        _            => true,   // SAPI5 is always present on Windows
    };
}
