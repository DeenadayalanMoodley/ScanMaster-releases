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

    // Known-good SHA-256 hashes, keyed by repoPath. Populate as hashes are
    // pinned; entries present here are enforced as a hard requirement. Files not
    // listed fall back to the server-advertised (LFS ETag) hash — see
    // DownloadVerifier. Generate the entries with scripts/pin-supertonic-hashes.ps1
    // (reads the authoritative LFS oid from the Hugging Face API, no full download).
    private static readonly Dictionary<string, string> ExpectedSha256 =
        new(StringComparer.OrdinalIgnoreCase)
    {
        // Pinned from Hugging Face LFS oids via scripts/pin-supertonic-hashes.ps1
        // (2026-06-13, Supertone/supertonic-3@main). The four large ONNX binaries
        // are LFS-backed; the small JSON config/voice files are plain git blobs
        // with no published content hash, so they remain on the server-advertised
        // + truncation fallback in DownloadVerifier.
        ["onnx/duration_predictor.onnx"] = "c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db",
        ["onnx/text_encoder.onnx"]       = "c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff",
        ["onnx/vector_estimator.onnx"]   = "883ac868ea0275ef0e991524dc64f16b3c0376efd7c320af6b53f5b780d7c61c",
        ["onnx/vocoder.onnx"]            = "085de76dd8e8d5836d6ca66826601f615939218f90e519f70ee8a36ed2a4c4ba",
    };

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

            ExpectedSha256.TryGetValue(repoPath, out var pinned);
            await DownloadFileAsync(http, url, localPath, pinned, $"Supertonic {fileName}",
                pct => progress?.Report(new(fileName, i + 1, total,
                    pct, (i + pct / 100.0) / total * 100)),
                ct);
        }
    }

    private static async Task DownloadFileAsync(
        HttpClient http, string url, string destPath, string? pinnedSha256, string label,
        Action<double> onFilePct, CancellationToken ct)
    {
        var response = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, ct);
        response.EnsureSuccessStatusCode();

        // Download to a temp path first so a failed integrity check never leaves a
        // partially-written or tampered file where the engine would load it.
        var tmpPath = destPath + ".tmp";
        long? totalBytes = response.Content.Headers.ContentLength;
        long written = 0;
        using (var src = await response.Content.ReadAsStreamAsync(ct))
        using (var dst = File.Create(tmpPath))
        {
            var buffer = new byte[81920];
            int read;
            while ((read = await src.ReadAsync(buffer, ct)) > 0)
            {
                await dst.WriteAsync(buffer.AsMemory(0, read), ct);
                written += read;
                if (totalBytes > 0)
                    onFilePct(written * 100.0 / totalBytes.Value);
            }
        }

        // Reject truncated downloads outright.
        if (totalBytes is > 0 && written != totalBytes.Value)
        {
            try { File.Delete(tmpPath); } catch { /* best-effort */ }
            throw new IOException(
                $"Incomplete download for {label}: expected {totalBytes} bytes, got {written}.");
        }

        var serverSha = Net.DownloadVerifier.ServerAdvertisedSha256(response.Headers);
        Net.DownloadVerifier.Verify(tmpPath, pinnedSha256, serverSha, label);

        if (File.Exists(destPath)) File.Delete(destPath);
        File.Move(tmpPath, destPath);
        onFilePct(100);
    }
}
