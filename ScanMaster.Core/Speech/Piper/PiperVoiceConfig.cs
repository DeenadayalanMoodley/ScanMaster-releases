// Parses a Piper voice's <voice>.onnx.json sidecar file. Field names and
// shapes transcribed directly from piper1-gpl's config.py (PiperConfig,
// SynthesisConfig) and real voice JSON files (e.g. en_US-lessac-high.onnx.json),
// not guessed.

using System.Collections.Generic;
using System.IO;
using System.Text.Json;

namespace ScanMaster.Core.Speech.Piper;

public sealed class PiperVoiceConfig
{
    public required int SampleRate { get; init; }
    public required string EspeakVoice { get; init; }
    public required float NoiseScale { get; init; }
    public required float LengthScale { get; init; }
    public required float NoiseWScale { get; init; }
    public required int NumSpeakers { get; init; }
    public required IReadOnlyDictionary<string, int[]> PhonemeIdMap { get; init; }

    public static PiperVoiceConfig Load(string path)
    {
        using var doc = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = doc.RootElement;

        var audio = root.GetProperty("audio");
        var sampleRate = audio.GetProperty("sample_rate").GetInt32();

        var espeakVoice = root.GetProperty("espeak").GetProperty("voice").GetString() ?? "en-us";

        float noiseScale = 0.667f, lengthScale = 1f, noiseWScale = 0.8f;
        if (root.TryGetProperty("inference", out var inference))
        {
            if (inference.TryGetProperty("noise_scale", out var ns)) noiseScale = ns.GetSingle();
            if (inference.TryGetProperty("length_scale", out var ls)) lengthScale = ls.GetSingle();
            if (inference.TryGetProperty("noise_w", out var nw)) noiseWScale = nw.GetSingle();
        }

        var numSpeakers = root.TryGetProperty("num_speakers", out var ns2) ? ns2.GetInt32() : 1;

        var idMap = new Dictionary<string, int[]>();
        foreach (var prop in root.GetProperty("phoneme_id_map").EnumerateObject())
        {
            var ids = new List<int>();
            foreach (var v in prop.Value.EnumerateArray()) ids.Add(v.GetInt32());
            idMap[prop.Name] = ids.ToArray();
        }

        return new PiperVoiceConfig
        {
            SampleRate = sampleRate,
            EspeakVoice = espeakVoice,
            NoiseScale = noiseScale,
            LengthScale = lengthScale,
            NoiseWScale = noiseWScale,
            NumSpeakers = numSpeakers,
            PhonemeIdMap = idMap,
        };
    }
}
