// Runs a Piper voice's ONNX (VITS) model. Input/output names and shapes
// ported directly from piper1-gpl's voice.py (phoneme_ids_to_audio): inputs
// "input" int64 [1,seq], "input_lengths" int64 [1], "scales" float32 [3]
// = [noise_scale, length_scale, noise_w_scale], optional "sid" int64 [1]
// for multi-speaker models -> output[0] audio float32 (squeezed).

using System;
using Microsoft.ML.OnnxRuntime;
using Microsoft.ML.OnnxRuntime.Tensors;

namespace ScanMaster.Core.Speech.Piper;

public sealed class PiperInference : IDisposable
{
    private readonly InferenceSession _session;
    public PiperVoiceConfig Config { get; }
    public int SampleRate => Config.SampleRate;

    private PiperInference(InferenceSession session, PiperVoiceConfig config)
    {
        _session = session;
        Config = config;
    }

    public static PiperInference Load(string onnxPath, string jsonPath)
    {
        var config = PiperVoiceConfig.Load(jsonPath);
        var session = new InferenceSession(onnxPath);
        return new PiperInference(session, config);
    }

    /// <summary>Synthesizes already-phonemized text (one sentence's worth
    /// of phonemes) into raw float32 PCM at <see cref="SampleRate"/>.</summary>
    public float[] Synthesize(string[] phonemes, int? speakerId, float? lengthScaleOverride = null)
    {
        var ids = PiperTokenizer.PhonemesToIds(phonemes, Config.PhonemeIdMap);
        if (ids.Length == 0) return [];

        var inputTensor = new DenseTensor<long>(ids, new ReadOnlySpan<int>([1, ids.Length]));
        var lengthsTensor = new DenseTensor<long>(new long[] { ids.Length }, new ReadOnlySpan<int>([1]));
        var scales = new[] { Config.NoiseScale, lengthScaleOverride ?? Config.LengthScale, Config.NoiseWScale };
        var scalesTensor = new DenseTensor<float>(scales, new ReadOnlySpan<int>([3]));

        var inputs = new System.Collections.Generic.List<NamedOnnxValue>
        {
            NamedOnnxValue.CreateFromTensor("input", inputTensor),
            NamedOnnxValue.CreateFromTensor("input_lengths", lengthsTensor),
            NamedOnnxValue.CreateFromTensor("scales", scalesTensor),
        };

        if (Config.NumSpeakers > 1)
        {
            var sidTensor = new DenseTensor<long>(new long[] { speakerId ?? 0 }, new ReadOnlySpan<int>([1]));
            inputs.Add(NamedOnnxValue.CreateFromTensor("sid", sidTensor));
        }

        using var results = _session.Run(inputs);
        var audio = results[0].AsTensor<float>();
        return audio.ToArray();
    }

    public void Dispose() => _session.Dispose();
}
