// Configuration for exporting a document to audio.

using System.Collections.Generic;

namespace ScanMaster.Core.Audio;

public enum AudioFormat { Mp3, M4a, M4b, Flac, Wav, Ogg }

public enum AudioSplitMode
{
    /// <summary>One audio file per chapter (split at the chosen heading level).</summary>
    SeparateFilesByHeading,
    /// <summary>A single file with embedded chapter markers at each heading.</summary>
    SingleFileWithChapters,
    /// <summary>A single continuous file, no chapter markers.</summary>
    SingleFile,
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

    /// <summary>When true, voices come from the active per-style speech profile;
    /// otherwise the single Engine/Voice/Rate below are used for everything.</summary>
    public bool UsePerStyleProfile { get; init; }

    // Single-voice settings (used when UsePerStyleProfile is false).
    public string Engine  { get; init; } = "sapi5";
    public string? Voice  { get; init; }
    public int    RateWpm { get; init; } = 200;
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
}

/// <summary>A contiguous span of the document rendered as one audio unit.</summary>
public sealed record AudioChapter(string Title, IReadOnlyList<ScanMaster.Core.Dom.Block> Blocks);

public sealed record AudioExportProgress(int Current, int Total, string Stage);
