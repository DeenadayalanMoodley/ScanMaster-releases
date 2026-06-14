// Orchestrates document → audio export:
//   1. Plan chapters (ChapterPlanner) per the chosen split mode / heading level.
//   2. Render each block to mono PCM (IAudioRenderer), resample to a common rate,
//      concatenate with short inter-block silence.
//   3. Encode via ffmpeg (FfmpegEncoder) — one file per chapter, or a single file
//      with optional embedded chapter markers.  WAV output skips ffmpeg.
//
// Voice selection is supplied by the caller via a per-block resolver so this
// class stays decoupled from the preferences database.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Audio;

/// <summary>Engine + voice + rate/volume used to render one block.</summary>
public readonly record struct RenderVoice(string Engine, string? Voice, int RateWpm, int Volume);

public sealed class AudioExporter
{
    private readonly int _rate;
    private const double HeadingPause   = 0.5;   // seconds of silence after a heading
    private const double ParagraphPause = 0.25;  // seconds of silence after a paragraph

    public AudioExporter(int commonSampleRate = 24000) => _rate = commonSampleRate;

    public void Export(Document doc, AudioExportOptions opt,
        Func<Block, RenderVoice> voiceFor,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        var chapters = opt.SplitMode == AudioSplitMode.SingleFile
            ? ChapterPlanner.Single(doc, FallbackTitle(doc, opt))
            : ChapterPlanner.Plan(doc, opt.HeadingLevel);

        int totalBlocks = chapters.Sum(c => c.Blocks.Count);
        int done = 0;

        var renderers = new Dictionary<string, IAudioRenderer>(StringComparer.OrdinalIgnoreCase);
        var tempFiles = new List<string>();
        try
        {
            // ── Synthesise every chapter to a float buffer ──────────────────────
            var chapterSamples = new List<float[]>(chapters.Count);
            foreach (var chapter in chapters)
            {
                var samples = new List<float>();
                foreach (var block in chapter.Blocks)
                {
                    ct.ThrowIfCancellationRequested();
                    progress?.Report(new AudioExportProgress(done, totalBlocks, $"Rendering: {chapter.Title}"));

                    string text = ChapterPlanner.BlockText(block);
                    if (!string.IsNullOrWhiteSpace(text))
                    {
                        var rv = voiceFor(block);
                        var renderer = GetRenderer(renderers, rv.Engine);
                        var audio = renderer.Render(text, rv.Voice, rv.RateWpm, rv.Volume, ct);
                        if (audio.Samples.Length > 0)
                            samples.AddRange(WavCodec.Resample(audio.Samples, audio.SampleRate, _rate));

                        double pause = block.BlockKind == BlockType.Heading ? HeadingPause : ParagraphPause;
                        samples.AddRange(WavCodec.Silence(_rate, pause));
                    }
                    done++;
                }
                chapterSamples.Add(samples.ToArray());
            }

            // ── Encode ──────────────────────────────────────────────────────────
            if (opt.SplitMode == AudioSplitMode.SeparateFilesByHeading)
                ExportSeparateFiles(opt, chapters, chapterSamples, tempFiles, progress, ct);
            else
                ExportSingleFile(doc, opt, chapters, chapterSamples, tempFiles, progress, ct);

            progress?.Report(new AudioExportProgress(totalBlocks, totalBlocks, "Done"));
        }
        finally
        {
            foreach (var r in renderers.Values) r.Dispose();
            foreach (var f in tempFiles) TryDelete(f);
        }
    }

    // ── Separate file per chapter ───────────────────────────────────────────────

    private void ExportSeparateFiles(AudioExportOptions opt, List<AudioChapter> chapters,
        List<float[]> chapterSamples, List<string> tempFiles,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        var dir = opt.OutputDirectory ?? Directory.GetCurrentDirectory();
        Directory.CreateDirectory(dir);
        var encoder = opt.Format == AudioFormat.Wav ? null : MakeEncoder();
        string ext  = AudioFormatInfo.Extension(opt.Format);

        for (int i = 0; i < chapters.Count; i++)
        {
            ct.ThrowIfCancellationRequested();
            progress?.Report(new AudioExportProgress(i, chapters.Count, $"Encoding: {chapters[i].Title}"));

            string name = $"{i + 1:D2} - {Sanitize(chapters[i].Title)}{ext}";
            string outPath = Path.Combine(dir, name);

            if (opt.Format == AudioFormat.Wav)
            {
                WavCodec.WriteFile(outPath, chapterSamples[i], _rate);
            }
            else
            {
                string tmp = NewTemp(tempFiles);
                WavCodec.WriteFile(tmp, chapterSamples[i], _rate);
                encoder!.Encode(tmp, outPath, opt.Format, opt.Bitrate,
                    title: chapters[i].Title, author: opt.BaseName, track: i + 1,
                    chaptersMetadataPath: null, ct);
            }
        }
    }

    // ── Single file (optionally with chapter markers) ───────────────────────────

    private void ExportSingleFile(Document doc, AudioExportOptions opt, List<AudioChapter> chapters,
        List<float[]> chapterSamples, List<string> tempFiles,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        string outPath = opt.OutputPath
            ?? Path.Combine(opt.OutputDirectory ?? Directory.GetCurrentDirectory(),
                            opt.BaseName + AudioFormatInfo.Extension(opt.Format));

        // Concatenate all chapters, recording cumulative chapter boundaries.
        var all   = new List<float>();
        var marks = new List<(string Title, double Start, double End)>();
        foreach (var (chapter, idx) in chapters.Select((c, n) => (c, n)))
        {
            double start = (double)all.Count / _rate;
            all.AddRange(chapterSamples[idx]);
            double end = (double)all.Count / _rate;
            marks.Add((chapter.Title, start, end));
        }

        progress?.Report(new AudioExportProgress(0, 1, "Encoding"));
        string tmpWav = NewTemp(tempFiles);
        WavCodec.WriteFile(tmpWav, all.ToArray(), _rate);

        string? title  = string.IsNullOrWhiteSpace(doc.Metadata.Title) ? opt.BaseName : doc.Metadata.Title;
        string? author = string.IsNullOrWhiteSpace(doc.Metadata.Author) ? null : doc.Metadata.Author;

        if (opt.Format == AudioFormat.Wav)
        {
            // WAV cannot carry chapter markers; just write the concatenated audio.
            File.Copy(tmpWav, outPath, overwrite: true);
            return;
        }

        bool wantChapters = opt.SplitMode == AudioSplitMode.SingleFileWithChapters
                            && AudioFormatInfo.SupportsChapters(opt.Format)
                            && marks.Count > 1;

        string? metaPath = null;
        if (wantChapters)
        {
            metaPath = NewTemp(tempFiles, ".txt");
            FfmpegEncoder.WriteChapterMetadata(metaPath, title, author, marks);
        }

        MakeEncoder().Encode(tmpWav, outPath, opt.Format, opt.Bitrate,
            title: title, author: author, track: null,
            chaptersMetadataPath: metaPath, ct);
    }

    // ── Helpers ─────────────────────────────────────────────────────────────────

    private static IAudioRenderer GetRenderer(Dictionary<string, IAudioRenderer> cache, string engine)
    {
        if (!cache.TryGetValue(engine, out var r))
        {
            r = AudioRendererFactory.Create(engine);
            cache[engine] = r;
        }
        return r;
    }

    private static FfmpegEncoder MakeEncoder()
    {
        var path = FfmpegLocator.Resolve()
            ?? throw new InvalidOperationException(
                "ffmpeg was not found. Bundle ffmpeg.exe under the app's ffmpeg\\ folder " +
                "or install it on the system PATH. (WAV export works without ffmpeg.)");
        return new FfmpegEncoder(path);
    }

    private static string FallbackTitle(Document doc, AudioExportOptions opt)
        => string.IsNullOrWhiteSpace(doc.Metadata.Title) ? opt.BaseName : doc.Metadata.Title;

    private static string NewTemp(List<string> tracker, string ext = ".wav")
    {
        string p = Path.Combine(Path.GetTempPath(), $"smaudio_{Guid.NewGuid():N}{ext}");
        tracker.Add(p);
        return p;
    }

    private static void TryDelete(string p) { try { if (File.Exists(p)) File.Delete(p); } catch { } }

    private static string Sanitize(string name)
    {
        var invalid = Path.GetInvalidFileNameChars();
        var clean = new string(name.Select(c => invalid.Contains(c) ? '_' : c).ToArray()).Trim();
        if (clean.Length > 80) clean = clean[..80].Trim();
        return string.IsNullOrWhiteSpace(clean) ? "chapter" : clean;
    }
}
