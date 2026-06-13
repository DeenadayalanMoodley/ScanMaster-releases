// Downloads Supertonic v3 ONNX model assets from Hugging Face.
//
// Files are written to:
//   <AppDir>\speech\supertonic\onnx\          (4 ONNX models + tts.json + unicode_indexer.json)
//   <AppDir>\speech\supertonic\voice_styles\  (M1..M5, F1..F5 voice JSON files)
//
// Total download is ~415 MB.  Progress is reported per-file via IProgress.

using System;
using System.Collections.Generic;
using System.IO;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Speech;

public sealed record SupertonicDownloadProgress(
    string  FileName,
    int     FileIndex,
    int     TotalFiles,
    double  FilePct,
    double  OverallPct);

public static class SupertonicModelDownloader
{
    private const string BaseUrl =
        "https://huggingface.co/Supertone/supertonic-3/resolve/main/";

    // Files relative to the repo root → (local subdirectory, filename)
    private static readonly (string repoPath, string localSubDir, string fileName)[] Files =
    [
        // ONNX models + config
        ("onnx/duration_predictor.onnx", "onnx", "duration_predictor.onnx"),
        ("onnx/text_encoder.onnx",       "onnx", "text_encoder.onnx"),
        ("onnx/vector_estimator.onnx",   "onnx", "vector_estimator.onnx"),
        ("onnx/vocoder.onnx",            "onnx", "vocoder.onnx"),
        ("onnx/tts.json",                "onnx", "tts.json"),
        ("onnx/unicode_indexer.json",    "onnx", "unicode_indexer.json"),
        // Voice styles
        ("voice_styles/M1.json",         "voice_styles", "M1.json"),
        ("voice_styles/M2.json",         "voice_styles", "M2.json"),
        ("voice_styles/M3.json",         "voice_styles", "M3.json"),
        ("voice_styles/M4.json",         "voice_styles", "M4.json"),
        ("voice_styles/M5.json",         "voice_styles", "M5.json"),
        ("voice_styles/F1.json",         "voice_styles", "F1.json"),
        ("voice_styles/F2.json",         "voice_styles", "F2.json"),
        ("voice_styles/F3.json",         "voice_styles", "F3.json"),
        ("voice_styles/F4.json",         "voice_styles", "F4.json"),
        ("voice_styles/F5.json",         "voice_styles", "F5.json"),
    ];

    /// <summary>Target root directory: &lt;AppDir&gt;\speech\supertonic\</summary>
    public static string TargetDir => Path.Combine(
        AppContext.BaseDirectory, "speech", "supertonic");

    public static int TotalFileCount => Files.Length;

    /// <summary>
    /// Downloads all model files to <see cref="TargetDir"/>.
    /// Already-present files are skipped.
    /// </summary>
    public static async Task DownloadAsync(
        IProgress<SupertonicDownloadProgress>? progress = null,
        CancellationToken ct = default)
    {
        using var http = new HttpClient();
        http.DefaultRequestHeaders.Add("User-Agent", "ScanMaster/2.5");

        int total = Files.Length;
        for (int i = 0; i < total; i++)
        {
            ct.ThrowIfCancellationRequested();

            var (repoPath, subDir, fileName) = Files[i];
            var localDir  = Path.Combine(TargetDir, subDir);
            var localPath = Path.Combine(localDir, fileName);

            if (File.Exists(localPath))
            {
                progress?.Report(new(fileName, i + 1, total,
                    100, (i + 1.0) / total * 100));
                continue;
            }

            Directory.CreateDirectory(localDir);

            var url = BaseUrl + repoPath;
            progress?.Report(new(fileName, i + 1, total, 0, (double)i / total * 100));

            await DownloadFileAsync(http, url, localPath,
                pct => progress?.Report(new(fileName, i + 1, total,
                    pct, (i + pct / 100.0) / total * 100)),
                ct);
        }
    }

    private static async Task DownloadFileAsync(
        HttpClient http, string url, string destPath,
        Action<double> onFilePct, CancellationToken ct)
    {
        var response = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, ct);
        response.EnsureSuccessStatusCode();

        long? totalBytes = response.Content.Headers.ContentLength;
        using var src   = await response.Content.ReadAsStreamAsync(ct);
        using var dst   = File.Create(destPath);

        var buffer  = new byte[81920];
        long written = 0;
        int  read;
        while ((read = await src.ReadAsync(buffer, ct)) > 0)
        {
            await dst.WriteAsync(buffer.AsMemory(0, read), ct);
            written += read;
            if (totalBytes > 0)
                onFilePct(written * 100.0 / totalBytes.Value);
        }
        onFilePct(100);
    }
}
