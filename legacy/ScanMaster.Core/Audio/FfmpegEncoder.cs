// Thin wrapper over ffmpeg.exe for encoding WAV to the requested audio format,
// embedding metadata, and (for container formats) muxing chapter markers.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Text;
using System.Threading;

namespace ScanMaster.Core.Audio;

public sealed class FfmpegEncoder
{
    private readonly string _ffmpeg;
    private readonly int?   _maxThreads;

    public FfmpegEncoder(string ffmpegPath, int? maxThreads = null)
    {
        _ffmpeg     = ffmpegPath;
        _maxThreads = maxThreads;
    }

    /// <summary>Encodes a WAV file (or an ffconcat demuxer list) to the target format.
    /// <paramref name="chaptersMetadataPath"/> (optional) is an ffmetadata file with
    /// [CHAPTER] entries to mux in for chapter-marker output. When
    /// <paramref name="inputIsConcatList"/> is true, <paramref name="input"/> is the
    /// path to an ffconcat list file (one <c>file '…'</c> entry per chapter WAV)
    /// — ffmpeg streams sample-by-sample with constant memory, so a 10-hour book
    /// never has its PCM held in RAM.</summary>
    public void Encode(string input, string outputPath, AudioFormat format,
        string bitrate, string? title, string? author, int? track,
        string? chaptersMetadataPath, CancellationToken ct,
        bool inputIsConcatList = false)
    {
        var args = new List<string> { "-y", "-hide_banner", "-loglevel", "error" };

        // Thread cap applies to BOTH decode and encode workers. Place before
        // every -i so it covers each input.
        if (_maxThreads is { } n && n > 0)
            args.AddRange(new[] { "-threads", n.ToString() });

        if (inputIsConcatList)
            args.AddRange(new[] { "-f", "concat", "-safe", "0", "-i", input });
        else
            args.AddRange(new[] { "-i", input });

        bool hasChapters = chaptersMetadataPath is not null;
        if (hasChapters)
            args.AddRange(new[] { "-i", chaptersMetadataPath!, "-map_metadata", "1", "-map_chapters", "1" });

        args.AddRange(new[] { "-map", "0:a" });

        // Codec + container selection.
        switch (format)
        {
            case AudioFormat.Mp3:
                args.AddRange(new[] { "-c:a", "libmp3lame", "-b:a", bitrate });
                break;
            case AudioFormat.M4a:
            case AudioFormat.M4b:
                // The ipod muxer writes MP4 audio (.m4a/.m4b) and supports chapters.
                args.AddRange(new[] { "-c:a", "aac", "-b:a", bitrate, "-f", "ipod" });
                break;
            case AudioFormat.Flac:
                args.AddRange(new[] { "-c:a", "flac" });
                break;
            case AudioFormat.Ogg:
                // libvorbis is unreliable in CBR (-b:a) mode; use VBR quality instead.
                args.AddRange(new[] { "-c:a", "libvorbis", "-q:a", VorbisQuality(bitrate) });
                break;
            case AudioFormat.Wav:
                args.AddRange(new[] { "-c:a", "pcm_s16le" });
                break;
        }

        if (!string.IsNullOrWhiteSpace(title))  args.AddRange(new[] { "-metadata", $"title={title}" });
        if (!string.IsNullOrWhiteSpace(author)) args.AddRange(new[] { "-metadata", $"artist={author}", "-metadata", $"album_artist={author}" });
        if (track is not null)                  args.AddRange(new[] { "-metadata", $"track={track}" });

        args.Add(outputPath);
        Run(args, ct);
    }

    /// <summary>Builds an ffmetadata file containing global tags and chapter markers.
    /// <paramref name="chapters"/> holds (title, startSeconds, endSeconds) for each chapter.</summary>
    public static string WriteChapterMetadata(string path, string? title, string? author,
        IReadOnlyList<(string Title, double Start, double End)> chapters)
    {
        var sb = new StringBuilder();
        sb.AppendLine(";FFMETADATA1");
        if (!string.IsNullOrWhiteSpace(title))  sb.AppendLine($"title={Escape(title!)}");
        if (!string.IsNullOrWhiteSpace(author)) sb.AppendLine($"artist={Escape(author!)}");

        foreach (var (chTitle, start, end) in chapters)
        {
            sb.AppendLine("[CHAPTER]");
            sb.AppendLine("TIMEBASE=1/1000");
            sb.AppendLine($"START={(long)(start * 1000)}");
            sb.AppendLine($"END={(long)(end * 1000)}");
            sb.AppendLine($"title={Escape(chTitle)}");
        }
        File.WriteAllText(path, sb.ToString(), new UTF8Encoding(false));
        return path;
    }

    private void Run(IReadOnlyList<string> args, CancellationToken ct)
    {
        var psi = new ProcessStartInfo
        {
            FileName               = _ffmpeg,
            UseShellExecute        = false,
            CreateNoWindow         = true,
            RedirectStandardError  = true,
            RedirectStandardOutput = true,
        };
        foreach (var a in args) psi.ArgumentList.Add(a);   // .NET handles quoting/escaping

        using var proc = new Process { StartInfo = psi };
        var stderr = new StringBuilder();
        proc.ErrorDataReceived += (_, e) => { if (e.Data is not null) stderr.AppendLine(e.Data); };
        proc.Start();
        proc.BeginErrorReadLine();
        proc.BeginOutputReadLine();

        while (!proc.WaitForExit(200))
        {
            if (ct.IsCancellationRequested)
            {
                try { proc.Kill(entireProcessTree: true); } catch { }
                ct.ThrowIfCancellationRequested();
            }
        }

        if (proc.ExitCode != 0)
            throw new InvalidOperationException(
                $"ffmpeg failed (exit {proc.ExitCode}): {stderr.ToString().Trim()}");
    }

    // Map an approximate CBR bitrate string to a Vorbis VBR quality (-1…10).
    private static string VorbisQuality(string bitrate) => bitrate switch
    {
        "64k"  => "1",
        "96k"  => "2",
        "128k" => "4",
        "192k" => "6",
        "256k" => "8",
        "320k" => "9",
        _      => "4",
    };

    private static string Escape(string s) => s
        .Replace("\\", "\\\\").Replace("=", "\\=").Replace(";", "\\;")
        .Replace("#", "\\#").Replace("\n", " ").Replace("\r", " ");
}
