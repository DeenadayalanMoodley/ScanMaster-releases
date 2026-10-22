// Supertonic offline renderer — on-device ONNX neural TTS.
// Loads its own model/style instances (independent of the live SupertonicEngine)
// and synthesises whole blocks via SupertonicTextToSpeech.Call, which handles
// internal chunking and returns concatenated float PCM.

using System;
using System.IO;
using System.Text.RegularExpressions;
using System.Threading;
using ScanMaster.Core.Speech;

namespace ScanMaster.Core.Audio;

public sealed class SupertonicRenderer : IAudioRenderer
{
    private static string OnnxDir   => Path.Combine(SupertonicEngine.ModelsRoot, "onnx");
    private static string StylesDir => Path.Combine(SupertonicEngine.ModelsRoot, "voice_styles");
    private static string NativeDir => Path.Combine(SupertonicEngine.ModelsRoot, "native");

    public static bool Available =>
        SupertonicEngine.ModelsPresent() &&
        File.Exists(Path.Combine(NativeDir, "onnxruntime.dll"));

    private SupertonicTextToSpeech? _tts;
    private SupertonicStyle?        _style;
    private string?                 _styleVoice;
    private readonly int            _onnxThreads;

    private static readonly Regex _wordRe = new(@"\b\w[\w'’]*\b",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);

    public string Engine => "supertonic";

    /// <summary>Creates a renderer using the ORT default thread count (all cores).</summary>
    public SupertonicRenderer() : this(onnxThreads: 0) { }

    /// <summary>Creates a renderer with a cap on intra-op ONNX threads.
    /// 0 = ORT default (current behaviour); a positive value pins the session to
    /// at most that many cores, which is what the audio export uses for the
    /// non-Normal priority levels to keep the system responsive.</summary>
    public SupertonicRenderer(int onnxThreads) => _onnxThreads = onnxThreads;

    public RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(_tts?.SampleRate ?? 44100);
        ct.ThrowIfCancellationRequested();

        EnsureLoaded(voice);

        // Strip any SSML/SAPI tags and normalise ALL-CAPS words (neural prosody).
        text = Regex.Replace(text, @"<[^>]+>", " ").Trim();
        text = NormaliseCaps(text);
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(_tts!.SampleRate);

        // 1.0-normal multiplier mapped from the caller's SAPI scale (see
        // WinRtRenderer for the same fix) — the old `rateWpm / 200.0f`
        // formula made rate 0 (normal) evaluate to 0.0, floored to 0.5.
        float speed = Math.Clamp((float)(1.0 + rate * 0.1), 0.5f, 3.0f);
        var (wav, _) = _tts!.Call(text, "en", _style!, totalStep: 8, speed: speed);

        // Apply volume (0–100) — Supertonic has no volume control of its own.
        if (volume < 100 && volume >= 0)
        {
            float g = volume / 100f;
            for (int i = 0; i < wav.Length; i++) wav[i] *= g;
        }
        return new RenderedAudio(wav, _tts.SampleRate);
    }

    private void EnsureLoaded(string? voice)
    {
        if (_tts is null)
        {
            if (!Available)
                throw new InvalidOperationException(
                    "Supertonic models or ONNX Runtime native library not found.");
            _tts = SupertonicInference.Load(OnnxDir, _onnxThreads);
        }

        var wanted = string.IsNullOrEmpty(voice) ? "M1" : voice!.Split(' ')[0].Trim();
        if (_style is null || wanted != _styleVoice)
        {
            var path = Path.Combine(StylesDir, $"{wanted}.json");
            if (!File.Exists(path)) path = Path.Combine(StylesDir, "M1.json");
            _style      = SupertonicInference.LoadStyle(path);
            _styleVoice = wanted;
        }
    }

    private static string NormaliseCaps(string text) => _wordRe.Replace(text, m =>
    {
        var w = m.Value;
        if (w.Length <= 2) return w;
        if (w != w.ToUpperInvariant()) return w;
        return char.ToUpper(w[0]) + w[1..].ToLowerInvariant();
    });

    public void Dispose() => _tts?.Dispose();
}
