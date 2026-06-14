// Locates the ffmpeg executable used for audio encoding.
// Uses the project's standard tool layout (tools\ffmpeg\ffmpeg.exe via
// AppPaths.FindTool), then falls back to ffmpeg on the system PATH.

using System;
using System.IO;

namespace ScanMaster.Core.Audio;

public static class FfmpegLocator
{
    /// <summary>Returns the ffmpeg path to use, or null if none is available.</summary>
    public static string? Resolve()
    {
        // 1. Bundled tool: tools\ffmpeg\ffmpeg.exe (or tools\ffmpeg.exe).
        var tool = AppPaths.FindTool("ffmpeg");
        if (File.Exists(tool)) return tool;

        // 2. System PATH.
        var paths = Environment.GetEnvironmentVariable("PATH")?.Split(Path.PathSeparator)
                    ?? Array.Empty<string>();
        foreach (var dir in paths)
        {
            try
            {
                var candidate = Path.Combine(dir.Trim(), "ffmpeg.exe");
                if (File.Exists(candidate)) return candidate;
            }
            catch { /* ignore malformed PATH entries */ }
        }
        return null;
    }

    public static bool IsAvailable => Resolve() is not null;
}
