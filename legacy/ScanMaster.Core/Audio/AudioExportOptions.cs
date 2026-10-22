// Configuration for exporting a document to audio.

using System.Collections.Generic;

namespace ScanMaster.Core.Audio;

public enum AudioFormat { Mp3, M4a, M4b, Flac, Wav, Ogg }

/// <summary>How aggressively audio export should consume CPU and memory.
/// Drives process priority, worker-thread priority, the ONNX session
/// thread count (Supertonic), the ffmpeg <c>-threads</c> cap, and an
/// inter-block yield. Default <see cref="Normal"/> preserves pre-v2.15.7
/// behaviour.</summary>
public enum AudioExportPriority
{
    VeryLow,
    Low,
    Normal,
    High,
    VeryHigh,
}

public enum AudioSplitMode
{
    /// <summary>One audio file per chapter (split at the chosen heading level).</summary>
    SeparateFilesByHeading,
    /// <summary>A single file with embedded chapter markers at each heading.</summary>
    SingleFileWithChapters,
    /// <summary>A single continuous file, no chapter markers.</summary>
    SingleFile,
    /// <summary>One audio file per fixed-size block of pages (see
    /// <see cref="AudioExportOptions.PagesPerFile"/>) — independent of
    /// heading structure. Useful for documents with no (or unreliable)
    /// heading markup, where the heading-based modes collapse into one
    /// giant chapter.</summary>
    SeparateFilesByPageCount,
}

public static class AudioFormatInfo
{
    public static string Extension(AudioFormat f) => f switch
    {
        AudioFormat.Mp3  => ".mp3",
        AudioFormat.M4a  => ".m4a",
        AudioFormat.M4b  => ".m4b",
        AudioFormat.Flac => ".flac",
        AudioFormat.Wav  => ".wav",
        AudioFormat.Ogg  => ".ogg",
        _                => ".mp3",
    };

    /// <summary>True for container formats that carry embedded chapter markers well.</summary>
    public static bool SupportsChapters(AudioFormat f) =>
        f is AudioFormat.M4a or AudioFormat.M4b or AudioFormat.Mp3;

    /// <summary>WAV needs no encoder; every other format is produced via ffmpeg.</summary>
    public static bool NeedsFfmpeg(AudioFormat f) => f != AudioFormat.Wav;
}

public sealed record AudioExportOptions
{
    public AudioFormat    Format    { get; init; } = AudioFormat.Mp3;
    public AudioSplitMode SplitMode { get; init; } = AudioSplitMode.SingleFileWithChapters;

    /// <summary>Heading level (1–6) at which chapters are split / marked.</summary>
    public int HeadingLevel { get; init; } = 1;

    /// <summary>Pages per output file when <see cref="SplitMode"/> is
    /// <see cref="AudioSplitMode.SeparateFilesByPageCount"/>.</summary>
    public int PagesPerFile { get; init; } = 20;

    /// <summary>When true, voices come from the active per-style speech profile;
    /// otherwise the single Engine/Voice/Rate below are used for everything.</summary>
    public bool UsePerStyleProfile { get; init; }

    // Single-voice settings (used when UsePerStyleProfile is false).
    public string Engine  { get; init; } = "sapi5";
    public string? Voice  { get; init; }
    /// <summary>Speaking rate on the SAPI scale: −10 (slowest) to +10
    /// (fastest), 0 = normal. Renamed from <c>RateWpm</c> in v2.15.11 —
    /// the whole rate plumbing now speaks SAPI scale end-to-end.</summary>
    public int    Rate    { get; init; }
    public int    Volume  { get; init; } = 100;

    /// <summary>Encoder bitrate for lossy formats, e.g. "128k".</summary>
    public string Bitrate { get; init; } = "128k";

    /// <summary>For single-file modes: the full output file path.
    /// For separate-files mode: ignored (OutputDirectory + chapter names used).</summary>
    public string? OutputPath { get; init; }

    /// <summary>For separate-files mode: directory that receives the chapter files.</summary>
    public string? OutputDirectory { get; init; }

    /// <summary>Base name used for separate chapter files and as metadata title.</summary>
    public string BaseName { get; init; } = "audiobook";

    /// <summary>How aggressively the export should use CPU and memory.
    /// Default <see cref="AudioExportPriority.Normal"/> matches pre-v2.15.7
    /// behaviour — the export uses all available cores and competes equally
    /// with the foreground UI. Lower settings throttle ONNX/ffmpeg threads,
    /// reduce process and thread priority, and yield between blocks so the
    /// system stays responsive at the cost of export speed.</summary>
    public AudioExportPriority Priority { get; init; } = AudioExportPriority.Normal;
}

/// <summary>A contiguous span of the document rendered as one audio unit.</summary>
public sealed record AudioChapter(string Title, IReadOnlyList<ScanMaster.Core.Dom.Block> Blocks);

public sealed record AudioExportProgress(int Current, int Total, string Stage);
