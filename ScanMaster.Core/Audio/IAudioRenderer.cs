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
    /// <summary>Engine identifier: "sapi5", "winrt" or "supertonic".</summary>
    string Engine { get; }

    /// <summary>Synthesises <paramref name="text"/> to a mono float buffer.
    /// <paramref name="voice"/> is the engine-specific voice name (null = default),
    /// <paramref name="rateWpm"/> is the speaking rate in words/minute,
    /// <paramref name="volume"/> is 0–100.</summary>
    RenderedAudio Render(string text, string? voice, int rateWpm, int volume, CancellationToken ct);
}

public static class AudioRendererFactory
{
    /// <summary>Creates a renderer for the named engine, falling back to SAPI5.</summary>
    public static IAudioRenderer Create(string engine) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => new WinRtRenderer(),
        "supertonic" => new SupertonicRenderer(),
        _            => new Sapi5Renderer(),
    };

    /// <summary>Engine names that can actually produce audio on this machine.</summary>
    public static bool IsAvailable(string engine) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => OperatingSystem.IsWindowsVersionAtLeast(10, 0, 19041),
        "supertonic" => SupertonicRenderer.Available,
        _            => true,   // SAPI5 is always present on Windows
    };
}
