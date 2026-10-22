// Generic install/remove/status logic for any AddonDescriptor. Mirrors the
// battle-tested pattern from SupertonicModelDownloader (download-to-.tmp,
// verify, atomic move) but works off the declarative file list in
// AddonCatalog instead of a hardcoded array, so future addons (Kokoro,
// Piper, or non-speech categories) only need a new catalog entry.

using System;
using System.IO;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Net;

namespace ScanMaster.Core.Addons;

public sealed record AddonDownloadProgress(
    string FileName, int FileIndex, int TotalFiles, double FilePct, double OverallPct);

public static class AddonManager
{
    private static readonly HttpClient Http = new()
    {
        DefaultRequestHeaders = { { "User-Agent", "ScanMaster/2.16" } },
    };

    public static string RootDir(AddonDescriptor addon) =>
        Path.Combine(AppContext.BaseDirectory, addon.RootDir);

    /// <summary>Checks disk for every file the addon needs. An addon with
    /// zero files (e.g. Kokoro/Piper placeholders) is always NotAvailable.</summary>
    public static AddonStatus GetStatus(AddonDescriptor addon)
    {
        if (addon.Files.Count == 0) return AddonStatus.NotAvailable;
        var root = RootDir(addon);
        foreach (var f in addon.Files)
            if (!File.Exists(Path.Combine(root, f.RelativePath)))
                return AddonStatus.Available;
        return AddonStatus.Installed;
    }

    /// <summary>Downloads every missing file for the addon. Already-present
    /// files are skipped, matching SupertonicModelDownloader's behaviour so
    /// an interrupted install can simply be retried.</summary>
    public static async Task InstallAsync(
        AddonDescriptor addon,
        IProgress<AddonDownloadProgress>? progress = null,
        CancellationToken ct = default)
    {
        var root  = RootDir(addon);
        var total = addon.Files.Count;
        for (int i = 0; i < total; i++)
        {
            ct.ThrowIfCancellationRequested();
            var file      = addon.Files[i];
            var localPath = Path.Combine(root, file.RelativePath.Replace('/', Path.DirectorySeparatorChar));

            if (File.Exists(localPath))
            {
                progress?.Report(new(file.RelativePath, i + 1, total, 100, (i + 1.0) / total * 100));
                continue;
            }

            Directory.CreateDirectory(Path.GetDirectoryName(localPath)!);
            progress?.Report(new(file.RelativePath, i + 1, total, 0, (double)i / total * 100));

            var reportPct = (double pct) =>
                progress?.Report(new(file.RelativePath, i + 1, total, pct, (i + pct / 100.0) / total * 100));

            if (file.ExtractZipTo is not null)
            {
                var extractDir = Path.Combine(root, file.ExtractZipTo.Replace('/', Path.DirectorySeparatorChar));
                var zipPath = Path.Combine(root, Path.GetFileName(new Uri(file.Url).LocalPath));
                await DownloadFileAsync(file, zipPath, reportPct, ct);
                Directory.CreateDirectory(extractDir);
                System.IO.Compression.ZipFile.ExtractToDirectory(zipPath, extractDir, overwriteFiles: true);
                File.Delete(zipPath);
            }
            else
            {
                await DownloadFileAsync(file, localPath, reportPct, ct);
            }
        }
    }

    /// <summary>Deletes the addon's entire root directory.</summary>
    public static void Remove(AddonDescriptor addon)
    {
        var root = RootDir(addon);
        if (Directory.Exists(root)) Directory.Delete(root, recursive: true);
    }

    private static async Task DownloadFileAsync(
        AddonFile file, string destPath, Action<double> onFilePct, CancellationToken ct)
    {
        var response = await Http.GetAsync(file.Url, HttpCompletionOption.ResponseHeadersRead, ct);
        response.EnsureSuccessStatusCode();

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
                if (totalBytes > 0) onFilePct(written * 100.0 / totalBytes.Value);
            }
        }

        if (totalBytes is > 0 && written != totalBytes.Value)
        {
            try { File.Delete(tmpPath); } catch { /* best-effort */ }
            throw new IOException(
                $"Incomplete download for {file.RelativePath}: expected {totalBytes} bytes, got {written}.");
        }

        var serverSha = DownloadVerifier.ServerAdvertisedSha256(response.Headers);
        DownloadVerifier.Verify(tmpPath, file.Sha256Hex, serverSha, file.RelativePath);

        if (File.Exists(destPath)) File.Delete(destPath);
        File.Move(tmpPath, destPath);
        onFilePct(100);
    }
}
