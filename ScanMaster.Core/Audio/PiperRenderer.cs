using System;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using ScanMaster.Core.Speech.Piper;

namespace ScanMaster.Core.Audio;

public sealed class PiperRenderer : IAudioRenderer
{
    public static bool Available => PiperPhonemizer.NativeAvailable && PiperEngine.VoicesPresent();

    private PiperInference? _inference;
    private string? _loadedVoiceId;

    public string Engine => "piper";

    public RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(_inference?.SampleRate ?? 22050);
        ct.ThrowIfCancellationRequested();
        EnsureLoaded(voice);

        text = Regex.Replace(text, @"<[^>]+>", " ").Trim();
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(_inference!.SampleRate);

        var clamped = Math.Clamp(rate, -10, 10);
        var speedMultiplier = (float)(clamped < 0 ? 1.0 + clamped * 0.05 : 1.0 + clamped * 0.10);
        var lengthScale = 1.0f / speedMultiplier;

        var sentences = PiperPhonemizer.Phonemize(_inference!.Config.EspeakVoice, text);
        var buffers = sentences
            .Where(s => s.Count > 0)
            .Select(s => _inference.Synthesize(s.ToArray(), null, lengthScale))
            .ToList();
        var total = buffers.Sum(b => b.Length);
        var wav = new float[total];
        int pos = 0;
        foreach (var b in buffers) { b.CopyTo(wav, pos); pos += b.Length; }

        if (volume < 100 && volume >= 0) { float g = volume / 100f; for (int i = 0; i < wav.Length; i++) wav[i] *= g; }
        return new RenderedAudio(wav, _inference.SampleRate);
    }

    private void EnsureLoaded(string? voice)
    {
        var wanted = string.IsNullOrEmpty(voice) ? "en_US-lessac-high" : voice!.Split(' ')[0].Trim();
        if (_inference is not null && _loadedVoiceId == wanted) return;

        if (!Available) throw new InvalidOperationException("Piper (espeak-ng runtime or voice models) not found.");

        var onnxPath = Path.Combine(PiperEngine.VoicesDir, wanted + ".onnx");
        if (!File.Exists(onnxPath))
        {
            var fallback = Directory.EnumerateFiles(PiperEngine.VoicesDir, "*.onnx").FirstOrDefault();
            if (fallback is null) throw new InvalidOperationException("No Piper voices installed.");
            onnxPath = fallback;
        }
        var jsonPath = onnxPath + ".json";

        _inference?.Dispose();
        _inference = PiperInference.Load(onnxPath, jsonPath);
        _loadedVoiceId = Path.GetFileNameWithoutExtension(onnxPath);
    }

    public void Dispose() => _inference?.Dispose();
}
