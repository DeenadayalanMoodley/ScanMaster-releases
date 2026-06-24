// Supertonic ONNX inference — ported from
//   https://github.com/supertone-inc/supertonic/tree/main/csharp
//
// Original code released under the MIT License by Supertone Inc. (© 2026).
// Adapted for ScanMaster: renamed namespace, made classes internal,
// removed Console.Write calls, extracted static Load/LoadStyle helpers.
//
// Model licence: OpenRAIL-M (permissive for accessibility use).

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.ML.OnnxRuntime;
using Microsoft.ML.OnnxRuntime.Tensors;

namespace ScanMaster.Core.Speech;

// ── Available languages ───────────────────────────────────────────────────────

internal static class SupertonicLanguages
{
    public static readonly string[] Available =
    {
        "en","ko","ja","ar","bg","cs","da","de","el","es","et",
        "fi","fr","hi","hr","hu","id","it","lt","lv","nl","pl",
        "pt","ro","ru","sk","sl","sv","tr","uk","vi","na",
    };
}

// ── Configuration ─────────────────────────────────────────────────────────────

internal sealed class SupertonicConfig
{
    public AECfg  AE  { get; init; } = null!;
    public TTLCfg TTL { get; init; } = null!;

    internal sealed class AECfg
    {
        public int SampleRate     { get; init; }
        public int BaseChunkSize  { get; init; }
    }
    internal sealed class TTLCfg
    {
        public int ChunkCompressFactor { get; init; }
        public int LatentDim           { get; init; }
    }
}

// ── Voice style ───────────────────────────────────────────────────────────────

internal sealed class SupertonicStyle
{
    public float[] Ttl      { get; }
    public long[]  TtlShape { get; }
    public float[] Dp       { get; }
    public long[]  DpShape  { get; }

    public SupertonicStyle(float[] ttl, long[] ttlShape, float[] dp, long[] dpShape)
    {
        Ttl = ttl; TtlShape = ttlShape; Dp = dp; DpShape = dpShape;
    }
}

// ── Unicode text processor ────────────────────────────────────────────────────

internal sealed class SupertonicUnicodeProcessor
{
    private readonly Dictionary<int, long> _indexer;

    public SupertonicUnicodeProcessor(string unicodeIndexerPath)
    {
        var json = File.ReadAllText(unicodeIndexerPath);
        var arr  = JsonSerializer.Deserialize<long[]>(json)
                   ?? throw new InvalidOperationException("Failed to load unicode indexer");
        _indexer = new Dictionary<int, long>(arr.Length);
        for (int i = 0; i < arr.Length; i++)
            _indexer[i] = arr[i];
    }

    private static string RemoveEmojis(string text)
    {
        var sb = new StringBuilder(text.Length);
        for (int i = 0; i < text.Length; i++)
        {
            int cp;
            if (char.IsHighSurrogate(text[i]) && i + 1 < text.Length && char.IsLowSurrogate(text[i + 1]))
            {
                cp = char.ConvertToUtf32(text[i], text[i + 1]);
                i++;
            }
            else cp = text[i];

            bool isEmoji =
                (cp >= 0x1F600 && cp <= 0x1F64F) || (cp >= 0x1F300 && cp <= 0x1F5FF) ||
                (cp >= 0x1F680 && cp <= 0x1F6FF) || (cp >= 0x1F700 && cp <= 0x1F77F) ||
                (cp >= 0x1F780 && cp <= 0x1F7FF) || (cp >= 0x1F800 && cp <= 0x1F8FF) ||
                (cp >= 0x1F900 && cp <= 0x1F9FF) || (cp >= 0x1FA00 && cp <= 0x1FA6F) ||
                (cp >= 0x1FA70 && cp <= 0x1FAFF) || (cp >= 0x2600  && cp <= 0x26FF)  ||
                (cp >= 0x2700  && cp <= 0x27BF)  || (cp >= 0x1F1E6 && cp <= 0x1F1FF);

            if (!isEmoji)
                sb.Append(cp > 0xFFFF ? char.ConvertFromUtf32(cp) : ((char)cp).ToString());
        }
        return sb.ToString();
    }

    private static readonly Regex _spacingRe    = new(@" ([,\.!?;:'])",  RegexOptions.Compiled);
    private static readonly Regex _extraSpaceRe = new(@"\s+",             RegexOptions.Compiled);
    // Matches closing punctuation / quotes (ASCII + Unicode) at end of string.
    // Uses a non-verbatim string so \u escapes are resolved.
    private static readonly Regex _endPunctRe   = new(
        "[.!?;:,'\\u0022\\u201C\\u201D\\u2018\\u2019)\\]}" +
        "\\u2026\\u3002\\u300D\\u300F\\u3011\\u3009\\u300B\\u203A\\u00BB]$",
        RegexOptions.Compiled);
    private static readonly Regex _specialSymRe = new(
        "[\\u2665\\u2606\\u2661\\u00A9\\\\]", RegexOptions.Compiled);

    private string Preprocess(string text, string lang)
    {
        text = text.Normalize(NormalizationForm.FormKD);
        text = RemoveEmojis(text);

        foreach (var (from, to) in new[]
        {
            ("–","-"),("‑","-"),("—","-"),("_"," "),
            (""","\""),(""","\""),("'","'"),("'","'"),
            ("´","'"),  ("`","'"),  ("["," "),("]"," "),("|"," "),("/"," "),
            ("#"," "),  ("→"," "),  ("←"," "),
        })
            text = text.Replace(from, to);

        text = _specialSymRe.Replace(text, "");

        text = text.Replace("@", " at ");
        text = text.Replace("e.g.,", "for example, ");
        text = text.Replace("i.e.,", "that is, ");

        text = _spacingRe.Replace(text, "$1");

        while (text.Contains("\"\"")) text = text.Replace("\"\"", "\"");
        while (text.Contains("''"))  text = text.Replace("''", "'");

        text = _extraSpaceRe.Replace(text, " ").Trim();

        if (!_endPunctRe.IsMatch(text)) text += ".";

        if (!SupertonicLanguages.Available.Contains(lang))
            throw new ArgumentException($"Invalid language: {lang}");

        return $"<{lang}>{text}</{lang}>";
    }

    public (long[][] textIds, float[][][] textMask) Call(IReadOnlyList<string> textList, IReadOnlyList<string> langList)
    {
        var processed = textList.Select((t, i) => Preprocess(t, langList[i])).ToList();
        var lengths   = processed.Select(t => (long)t.Length).ToArray();
        long maxLen   = lengths.Max();

        var textIds = new long[textList.Count][];
        for (int i = 0; i < processed.Count; i++)
        {
            textIds[i] = new long[maxLen];
            foreach (var (ch, j) in processed[i].Select((c, j) => (c, j)))
                if (_indexer.TryGetValue(ch, out long v)) textIds[i][j] = v;
        }

        var textMask = SupertonicHelper.LengthToMask(lengths);
        return (textIds, textMask);
    }
}

// ── Main inference engine ─────────────────────────────────────────────────────

internal sealed class SupertonicTextToSpeech : IDisposable
{
    private readonly SupertonicConfig          _cfg;
    private readonly SupertonicUnicodeProcessor _proc;
    private readonly InferenceSession          _dp;
    private readonly InferenceSession          _textEnc;
    private readonly InferenceSession          _vecEst;
    private readonly InferenceSession          _vocoder;

    public int SampleRate        { get; }
    private int BaseChunkSize    { get; }
    private int ChunkCompress    { get; }
    private int LatentDim        { get; }

    internal SupertonicTextToSpeech(
        SupertonicConfig cfg, SupertonicUnicodeProcessor proc,
        InferenceSession dp, InferenceSession textEnc,
        InferenceSession vecEst, InferenceSession vocoder)
    {
        _cfg = cfg; _proc = proc;
        _dp = dp; _textEnc = textEnc; _vecEst = vecEst; _vocoder = vocoder;
        SampleRate     = cfg.AE.SampleRate;
        BaseChunkSize  = cfg.AE.BaseChunkSize;
        ChunkCompress  = cfg.TTL.ChunkCompressFactor;
        LatentDim      = cfg.TTL.LatentDim;
    }

    // ── Single-speaker sequential synthesis (handles chunking internally) ─────

    public (float[] wav, float duration) Call(
        string text, string lang, SupertonicStyle style,
        int totalStep = 8, float speed = 1.05f, float silenceDuration = 0.3f)
    {
        if (style.TtlShape[0] != 1)
            throw new ArgumentException("Single-speaker TTS requires batch-size 1 style");

        int maxLen  = (lang == "ko" || lang == "ja") ? 120 : 300;
        var chunks  = SupertonicHelper.ChunkText(text, maxLen);
        var wavOut  = new List<float>();
        float durTotal = 0f;

        foreach (var chunk in chunks)
        {
            var (w, d) = Infer([chunk], [lang], style, totalStep, speed);
            if (wavOut.Count == 0)
            {
                wavOut.AddRange(w);
                durTotal = d[0];
            }
            else
            {
                wavOut.AddRange(new float[(int)(silenceDuration * SampleRate)]);
                wavOut.AddRange(w);
                durTotal += d[0] + silenceDuration;
            }
        }
        return (wavOut.ToArray(), durTotal);
    }

    /// <summary>
    /// Synthesize a single short text chunk. Returns the raw float[] PCM and its
    /// duration in seconds. Used by the chunked pipeline in SupertonicEngine to
    /// synthesize and play chunks incrementally.
    /// </summary>
    public (float[] wav, float duration) CallChunk(
        string chunkText, string lang, SupertonicStyle style,
        int totalStep = 8, float speed = 1.05f)
    {
        if (style.TtlShape[0] != 1)
            throw new ArgumentException("Single-speaker TTS requires batch-size 1 style");

        var (w, d) = Infer([chunkText], [lang], style, totalStep, speed);
        return (w, d[0]);
    }

    /// <summary>
    /// Split text into synthesis-friendly chunks using the internal chunker.
    /// Exposed for use by the pipelined engine.
    /// </summary>
    public static List<string> GetChunks(string text, string lang)
    {
        int maxLen = (lang == "ko" || lang == "ja") ? 120 : 300;
        return SupertonicHelper.ChunkText(text, maxLen);
    }

    // ── Core inference ────────────────────────────────────────────────────────

    private (float[] wav, float[] duration) Infer(
        IReadOnlyList<string> textList, IReadOnlyList<string> langList,
        SupertonicStyle style, int totalStep, float speed)
    {
        int bsz = textList.Count;
        if (bsz != style.TtlShape[0])
            throw new ArgumentException("Text count must match style batch size");

        var (textIds, textMask) = _proc.Call(textList, langList);
        long seqLen = textIds[0].Length;

        var textIdsTensor  = SupertonicHelper.LongArrayToTensor(textIds,  [bsz, seqLen]);
        var textMaskTensor = SupertonicHelper.FloatArrayToTensor(textMask, [bsz, 1, textMask[0][0].Length]);
        var styleTtlTensor = new DenseTensor<float>(style.Ttl, style.TtlShape.Select(x => (int)x).ToArray());
        var styleDpTensor  = new DenseTensor<float>(style.Dp,  style.DpShape.Select(x => (int)x).ToArray());

        // 1. Duration predictor
        using var dpOut = _dp.Run(
        [
            NamedOnnxValue.CreateFromTensor("text_ids",  textIdsTensor),
            NamedOnnxValue.CreateFromTensor("style_dp",  styleDpTensor),
            NamedOnnxValue.CreateFromTensor("text_mask", textMaskTensor),
        ]);
        var dur = dpOut.First(o => o.Name == "duration").AsTensor<float>().ToArray();
        for (int i = 0; i < dur.Length; i++) dur[i] /= speed;

        // 2. Text encoder
        using var encOut = _textEnc.Run(
        [
            NamedOnnxValue.CreateFromTensor("text_ids",  textIdsTensor),
            NamedOnnxValue.CreateFromTensor("style_ttl", styleTtlTensor),
            NamedOnnxValue.CreateFromTensor("text_mask", textMaskTensor),
        ]);
        var textEmbTensor = encOut.First(o => o.Name == "text_emb").AsTensor<float>();

        // 3. Sample noisy latent
        var (xt, latMask) = SampleNoisyLatent(dur);
        long latLen  = xt[0][0].Length;
        long latDim  = xt[0].Length;

        // 4. Iterative denoising
        for (int step = 0; step < totalStep; step++)
        {
            using var veOut = _vecEst.Run(
            [
                NamedOnnxValue.CreateFromTensor("noisy_latent",  SupertonicHelper.FloatArrayToTensor(xt,     [bsz, latDim, latLen])),
                NamedOnnxValue.CreateFromTensor("text_emb",      textEmbTensor),
                NamedOnnxValue.CreateFromTensor("style_ttl",     styleTtlTensor),
                NamedOnnxValue.CreateFromTensor("text_mask",     textMaskTensor),
                NamedOnnxValue.CreateFromTensor("latent_mask",   SupertonicHelper.FloatArrayToTensor(latMask,[bsz, 1, latMask[0][0].Length])),
                NamedOnnxValue.CreateFromTensor("total_step",    new DenseTensor<float>(Enumerable.Repeat((float)totalStep, bsz).ToArray(), [bsz])),
                NamedOnnxValue.CreateFromTensor("current_step",  new DenseTensor<float>(Enumerable.Repeat((float)step, bsz).ToArray(),      [bsz])),
            ]);
            var denoised = veOut.First(o => o.Name == "denoised_latent").AsTensor<float>();
            int idx = 0;
            for (int b = 0; b < bsz; b++)
                for (int d = 0; d < xt[b].Length; d++)
                    for (int t = 0; t < xt[b][d].Length; t++)
                        xt[b][d][t] = denoised.GetValue(idx++);
        }

        // 5. Vocoder
        using var vocOut = _vocoder.Run(
        [
            NamedOnnxValue.CreateFromTensor("latent", SupertonicHelper.FloatArrayToTensor(xt, [bsz, latDim, latLen])),
        ]);
        return (vocOut.First(o => o.Name == "wav_tts").AsTensor<float>().ToArray(), dur);
    }

    private (float[][][] xt, float[][][] latMask) SampleNoisyLatent(float[] duration)
    {
        int bsz         = duration.Length;
        float maxWavLen = duration.Max() * SampleRate;
        var wavLens     = duration.Select(d => (long)(d * SampleRate)).ToArray();
        int chunkSize   = BaseChunkSize * ChunkCompress;
        int latLen      = (int)((maxWavLen + chunkSize - 1) / chunkSize);
        int latDim      = LatentDim * ChunkCompress;

        var rng     = new Random();
        var xt      = new float[bsz][][];
        for (int b = 0; b < bsz; b++)
        {
            xt[b] = new float[latDim][];
            for (int d = 0; d < latDim; d++)
            {
                xt[b][d] = new float[latLen];
                for (int t = 0; t < latLen; t++)
                {
                    double u1 = 1.0 - rng.NextDouble();
                    double u2 = 1.0 - rng.NextDouble();
                    xt[b][d][t] = (float)(Math.Sqrt(-2.0 * Math.Log(u1)) * Math.Cos(2.0 * Math.PI * u2));
                }
            }
        }

        var latMask = SupertonicHelper.GetLatentMask(wavLens, BaseChunkSize, ChunkCompress);

        for (int b = 0; b < bsz; b++)
            for (int d = 0; d < latDim; d++)
                for (int t = 0; t < latLen; t++)
                    xt[b][d][t] *= latMask[b][0][t];

        return (xt, latMask);
    }

    public void Dispose()
    {
        _dp.Dispose(); _textEnc.Dispose(); _vecEst.Dispose(); _vocoder.Dispose();
    }
}

// ── Static loader & utilities ─────────────────────────────────────────────────

internal static class SupertonicInference
{
    // ── Isolated ORT DLL loading ───────────────────────────────────────────────
    //
    // Sdcb.PaddleInference (a PaddleOCR dependency) ships its own onnxruntime.dll
    // (v1.11, circa 2022) in the app root.  Our Microsoft.ML.OnnxRuntime managed
    // wrapper is v1.20.1 — completely different native API — so the default DLL
    // search would pick up the wrong file and crash in NativeMethods..cctor.
    //
    // Fix: register a NativeLibrary resolver that points "onnxruntime" at a
    // private copy of the 1.20.1 DLL stored in speech\supertonic\native\.
    // The build pipeline (CopyOrtNativeForSupertonic target in .csproj) copies
    // those files there from the NuGet cache at publish time.

    private static int _resolverRegistered;

    /// <summary>
    /// Must be called before the first ONNX Runtime object is created (i.e. before
    /// any <see cref="SessionOptions"/> / <see cref="InferenceSession"/> constructor).
    /// Safe to call multiple times — registration happens only once.
    /// </summary>
    internal static void RegisterOrtResolver()
    {
        if (Interlocked.Exchange(ref _resolverRegistered, 1) != 0) return;
        try
        {
            NativeLibrary.SetDllImportResolver(
                typeof(InferenceSession).Assembly,
                static (name, _, _) =>
                {
                    if (!string.Equals(name, "onnxruntime", StringComparison.OrdinalIgnoreCase))
                        return IntPtr.Zero;

                    var nativeDir = Path.Combine(AppContext.BaseDirectory,
                        "speech", "supertonic", "native");
                    var dllPath = Path.Combine(nativeDir, "onnxruntime.dll");
                    if (File.Exists(dllPath) && NativeLibrary.TryLoad(dllPath, out var h))
                        return h;

                    // Fallback: let the runtime use its default search (will find
                    // the PaddleOCR copy in the app root — likely to fail, but at
                    // least it won't be a silent wrong-version load).
                    return IntPtr.Zero;
                });
        }
        catch
        {
            // SetDllImportResolver can throw if called after the assembly's native
            // library has already been resolved.  Ignore — the load will succeed or
            // fail on its own; EnsureTtsLoaded() wraps the failure.
        }
    }

    // ── Model loader ──────────────────────────────────────────────────────────

    /// <summary>Loads the four ONNX models and text processor from <paramref name="onnxDir"/>.</summary>
    public static SupertonicTextToSpeech Load(string onnxDir) => Load(onnxDir, onnxThreads: 0);

    /// <summary>Loads the models with an explicit cap on ONNX intra-op thread count.
    /// <paramref name="onnxThreads"/> of 0 means "use ORT's default" (one worker per
    /// logical core). Non-zero is used by the audio-export pipeline at the low
    /// priority levels to stop ONNX inference from monopolising every core during
    /// long exports. Inter-op is also pinned to 1 and execution forced sequential
    /// in that path because Supertonic chains four sessions in series anyway.</summary>
    public static SupertonicTextToSpeech Load(string onnxDir, int onnxThreads)
    {
        // Redirect native DLL loading before the first ORT type is instantiated.
        RegisterOrtResolver();

        var opts = new SessionOptions();   // CPU mode only
        if (onnxThreads > 0)
        {
            opts.IntraOpNumThreads = onnxThreads;
            opts.InterOpNumThreads = 1;
            opts.ExecutionMode     = ExecutionMode.ORT_SEQUENTIAL;
        }
        var cfg  = LoadConfig(onnxDir);
        var (dp, enc, vec, voc) = LoadModels(onnxDir, opts);
        var proc = new SupertonicUnicodeProcessor(Path.Combine(onnxDir, "unicode_indexer.json"));
        return new SupertonicTextToSpeech(cfg, proc, dp, enc, vec, voc);
    }

    /// <summary>Loads a single voice style JSON file as a batch-size 1 style.</summary>
    public static SupertonicStyle LoadStyle(string jsonPath)
        => SupertonicHelper.LoadVoiceStyle([jsonPath]);

    // ── Internal helpers ──────────────────────────────────────────────────────

    private static SupertonicConfig LoadConfig(string onnxDir)
    {
        using var doc  = JsonDocument.Parse(File.ReadAllText(Path.Combine(onnxDir, "tts.json")));
        var root = doc.RootElement;
        return new SupertonicConfig
        {
            AE  = new() { SampleRate = root.GetProperty("ae").GetProperty("sample_rate").GetInt32(),
                          BaseChunkSize = root.GetProperty("ae").GetProperty("base_chunk_size").GetInt32() },
            TTL = new() { ChunkCompressFactor = root.GetProperty("ttl").GetProperty("chunk_compress_factor").GetInt32(),
                          LatentDim = root.GetProperty("ttl").GetProperty("latent_dim").GetInt32() },
        };
    }

    private static (InferenceSession dp, InferenceSession enc,
                    InferenceSession vec, InferenceSession voc)
        LoadModels(string dir, SessionOptions opts) => (
            new InferenceSession(Path.Combine(dir, "duration_predictor.onnx"), opts),
            new InferenceSession(Path.Combine(dir, "text_encoder.onnx"),        opts),
            new InferenceSession(Path.Combine(dir, "vector_estimator.onnx"),    opts),
            new InferenceSession(Path.Combine(dir, "vocoder.onnx"),             opts));
}

internal static class SupertonicHelper
{
    public static float[][][] LengthToMask(long[] lengths, long maxLen = -1)
    {
        if (maxLen < 0) maxLen = lengths.Max();
        var mask = new float[lengths.Length][][];
        for (int i = 0; i < lengths.Length; i++)
        {
            mask[i] = new float[1][];
            mask[i][0] = new float[maxLen];
            for (long j = 0; j < maxLen; j++)
                mask[i][0][j] = j < lengths[i] ? 1f : 0f;
        }
        return mask;
    }

    public static float[][][] GetLatentMask(long[] wavLengths, int baseChunk, int compress)
    {
        int size = baseChunk * compress;
        var latLens = wavLengths.Select(l => (l + size - 1) / size).ToArray();
        return LengthToMask(latLens);
    }

    public static DenseTensor<float> FloatArrayToTensor(float[][][] arr, long[] shape)
    {
        var flat = new List<float>();
        foreach (var b in arr) foreach (var r in b) flat.AddRange(r);
        return new DenseTensor<float>(flat.ToArray(), shape.Select(x => (int)x).ToArray());
    }

    public static DenseTensor<long> LongArrayToTensor(long[][] arr, long[] shape)
    {
        var flat = new List<long>();
        foreach (var r in arr) flat.AddRange(r);
        return new DenseTensor<long>(flat.ToArray(), shape.Select(x => (int)x).ToArray());
    }

    public static SupertonicStyle LoadVoiceStyle(IReadOnlyList<string> paths)
    {
        int bsz = paths.Count;
        using var firstDoc = JsonDocument.Parse(File.ReadAllText(paths[0]));
        var firstRoot = firstDoc.RootElement;
        var ttlDims = ParseLongArray(firstRoot.GetProperty("style_ttl").GetProperty("dims"));
        var dpDims  = ParseLongArray(firstRoot.GetProperty("style_dp").GetProperty("dims"));
        long ttlD1 = ttlDims[1], ttlD2 = ttlDims[2];
        long dpD1  = dpDims[1],  dpD2  = dpDims[2];

        var ttlFlat = new float[bsz * (int)ttlD1 * (int)ttlD2];
        var dpFlat  = new float[bsz * (int)dpD1  * (int)dpD2];

        for (int i = 0; i < bsz; i++)
        {
            using var doc = JsonDocument.Parse(File.ReadAllText(paths[i]));
            var r = doc.RootElement;
            Flatten3D(r.GetProperty("style_ttl").GetProperty("data")).CopyTo(ttlFlat, i * (int)(ttlD1 * ttlD2));
            Flatten3D(r.GetProperty("style_dp").GetProperty("data")).CopyTo(dpFlat,  i * (int)(dpD1  * dpD2));
        }

        return new SupertonicStyle(
            ttlFlat, [bsz, ttlD1, ttlD2],
            dpFlat,  [bsz, dpD1,  dpD2]);
    }

    private static float[] Flatten3D(JsonElement el)
    {
        var list = new List<float>();
        foreach (var batch in el.EnumerateArray())
            foreach (var row in batch.EnumerateArray())
                foreach (var val in row.EnumerateArray())
                    list.Add(val.GetSingle());
        return list.ToArray();
    }

    private static long[] ParseLongArray(JsonElement el)
    {
        var list = new List<long>();
        foreach (var v in el.EnumerateArray()) list.Add(v.GetInt64());
        return list.ToArray();
    }

    private static readonly Regex _sentRe = new(
        @"(?<!Mr\.|Mrs\.|Ms\.|Dr\.|Prof\.|Sr\.|Jr\.|Ph\.D\.|etc\.|e\.g\.|i\.e\.|vs\.)(?<!\b[A-Z]\.)(?<=[.!?])\s+",
        RegexOptions.Compiled);
    private static readonly Regex _paraRe = new(@"\n\s*\n+", RegexOptions.Compiled);

    public static List<string> ChunkText(string text, int maxLen = 300)
    {
        var chunks = new List<string>();
        var paras  = _paraRe.Split(text.Trim())
                            .Select(p => p.Trim())
                            .Where(p => !string.IsNullOrEmpty(p));

        foreach (var para in paras)
        {
            var sents = _sentRe.Split(para);
            var cur   = new StringBuilder();
            foreach (var sent in sents)
            {
                if (string.IsNullOrEmpty(sent)) continue;
                if (cur.Length + sent.Length + 1 <= maxLen)
                {
                    if (cur.Length > 0) cur.Append(' ');
                    cur.Append(sent);
                }
                else
                {
                    if (cur.Length > 0) chunks.Add(cur.ToString().Trim());
                    cur.Clear().Append(sent);
                }
            }
            if (cur.Length > 0) chunks.Add(cur.ToString().Trim());
        }

        if (chunks.Count == 0 && !string.IsNullOrWhiteSpace(text))
            chunks.Add(text.Trim());

        return chunks;
    }

    /// <summary>Writes a 16-bit mono PCM WAV to <paramref name="stream"/>.</summary>
    public static void WriteWav(Stream stream, float[] samples, int sampleRate)
    {
        const int channels     = 1;
        const int bitsPerSample = 16;
        int byteRate   = sampleRate * channels * bitsPerSample / 8;
        int dataSize   = samples.Length * bitsPerSample / 8;
        using var w    = new BinaryWriter(stream, Encoding.ASCII, leaveOpen: true);

        w.Write(Encoding.ASCII.GetBytes("RIFF"));
        w.Write(36 + dataSize);
        w.Write(Encoding.ASCII.GetBytes("WAVE"));
        w.Write(Encoding.ASCII.GetBytes("fmt "));
        w.Write(16);
        w.Write((short)1);
        w.Write((short)channels);
        w.Write(sampleRate);
        w.Write(byteRate);
        w.Write((short)(channels * bitsPerSample / 8));
        w.Write((short)bitsPerSample);
        w.Write(Encoding.ASCII.GetBytes("data"));
        w.Write(dataSize);
        foreach (var s in samples)
        {
            float c = Math.Max(-1f, Math.Min(1f, s));
            w.Write((short)(c * 32767));
        }
    }
}
