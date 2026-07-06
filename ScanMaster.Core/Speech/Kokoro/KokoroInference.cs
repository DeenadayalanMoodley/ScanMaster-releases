// Runs the actual Kokoro ONNX model. Input/output tensor names and shapes
// were read directly off the model with Microsoft.ML.OnnxRuntime
// (InputMetadata/OutputMetadata), not assumed: tokens int64 [1,seq],
// style float32 [1,256], speed float32 [1] -> audio float32 [-1] at 24kHz.
// The [0, ...ids, 0] padding-token wrapping and voice-row indexing by
// unpadded token count are ported from kokoro-onnx's _create_audio
// (src/kokoro_onnx/__init__.py) — this project's C# reference implementation
// for the "older export" input-name convention this particular model uses.

using System;
using Microsoft.ML.OnnxRuntime;
using Microsoft.ML.OnnxRuntime.Tensors;

namespace ScanMaster.Core.Speech.Kokoro;

public sealed class KokoroInference : IDisposable
{
    public const int SampleRate = 24000;
    private const int MaxPhonemeLength = 510;

    private readonly InferenceSession _session;
    private readonly KokoroVoicePack _voices;

    private KokoroInference(InferenceSession session, KokoroVoicePack voices)
    {
        _session = session;
        _voices = voices;
    }

    public static KokoroInference Load(string modelPath, string voicesPath)
    {
        var session = new InferenceSession(modelPath);
        var voices = KokoroVoicePack.Load(voicesPath);
        return new KokoroInference(session, voices);
    }

    public System.Collections.Generic.IReadOnlyCollection<string> VoiceIds => _voices.VoiceIds;

    /// <summary>Synthesizes <paramref name="phonemes"/> (as produced by
    /// KokoroG2P.Phonemize) with the given voice and speed multiplier
    /// (1.0 = normal). Returns raw float32 PCM samples at 24kHz.</summary>
    public float[] Synthesize(string phonemes, string voiceId, float speed = 1.0f)
    {
        if (phonemes.Length > MaxPhonemeLength)
            phonemes = phonemes[..MaxPhonemeLength];

        var ids = KokoroVocab.Tokenize(phonemes);
        if (ids.Count > MaxPhonemeLength)
            ids = ids.GetRange(0, MaxPhonemeLength);

        var style = _voices.StyleFor(voiceId, ids.Count);

        var padded = new long[ids.Count + 2];
        padded[0] = 0;
        ids.CopyTo(padded, 1);
        padded[^1] = 0;

        var tokensTensor = new DenseTensor<long>(padded, new ReadOnlySpan<int>([1, padded.Length]));
        var styleTensor = new DenseTensor<float>(style, new ReadOnlySpan<int>([1, style.Length]));
        var speedTensor = new DenseTensor<float>(new float[] { speed }, new ReadOnlySpan<int>([1]));

        var inputs = new[]
        {
            NamedOnnxValue.CreateFromTensor("tokens", tokensTensor),
            NamedOnnxValue.CreateFromTensor("style", styleTensor),
            NamedOnnxValue.CreateFromTensor("speed", speedTensor),
        };

        using var results = _session.Run(inputs);
        var audio = results[0].AsTensor<float>();
        return audio.ToArray();
    }

    public void Dispose() => _session.Dispose();
}
