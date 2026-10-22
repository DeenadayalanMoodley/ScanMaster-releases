// Kokoro offline renderer — same pattern as SupertonicRenderer.cs: loads its
// own model instance (independent of the live KokoroEngine) and synthesises
// whole blocks synchronously for audio export.

using System;
using System.Text.RegularExpressions;
using System.Threading;
using ScanMaster.Core.Speech.Kokoro;

namespace ScanMaster.Core.Audio;

public sealed class KokoroRenderer : IAudioRenderer
{
    public static bool Available => KokoroEngine.ModelsPresent();

    private KokoroInference? _inference;
    private KokoroG2P? _g2p;

    public string Engine => "kokoro";

    public RenderedAudio Render(string text, string? voice, int rate, int volume, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(KokoroInference.SampleRate);
        ct.ThrowIfCancellationRequested();

        EnsureLoaded();

        text = Regex.Replace(text, @"<[^>]+>", " ").Trim();
        if (string.IsNullOrWhiteSpace(text)) return RenderedAudio.Empty(KokoroInference.SampleRate);

        float speed = Math.Clamp((float)(1.0 + rate * 0.1), 0.5f, 2.0f);
        var voiceId = string.IsNullOrEmpty(voice) ? "af_heart" : voice!.Split(' ')[0].Trim();
        var phonemes = _g2p!.Phonemize(text);
        var wav = _inference!.Synthesize(phonemes, voiceId, speed);

        if (volume < 100 && volume >= 0)
        {
            float g = volume / 100f;
            for (int i = 0; i < wav.Length; i++) wav[i] *= g;
        }
        return new RenderedAudio(wav, KokoroInference.SampleRate);
    }

    private void EnsureLoaded()
    {
        if (_inference is not null) return;
        if (!Available)
            throw new InvalidOperationException("Kokoro model files not found. Download them via Tools > Plugin Manager.");
        _inference = KokoroInference.Load(
            System.IO.Path.Combine(KokoroEngine.ModelsRoot, "kokoro-v1.0.onnx"),
            System.IO.Path.Combine(KokoroEngine.ModelsRoot, "voices-v1.0.bin"));
        _g2p = new KokoroG2P(new KokoroLexicon(KokoroLexiconData.LoadGold(), KokoroLexiconData.LoadSilver()));
    }

    public void Dispose() => _inference?.Dispose();
}
