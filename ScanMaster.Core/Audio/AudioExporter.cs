// Orchestrates document → audio export:
//   1. Plan chapters (ChapterPlanner) per the chosen split mode / heading level.
//   2. Render each block to mono PCM (IAudioRenderer), resample to a common rate,
//      concatenate with short inter-block silence — streaming each chapter to its
//      own temp WAV file and dropping the in-memory buffer as soon as that
//      chapter closes. Peak in-memory PCM is bounded by ONE chapter, not the
//      whole document (the previous "List<float[]> of every chapter, then
//      concatenate into one giant List<float>" path could need 3+ GB of RAM
//      on a 10-hour book and is what froze the machine during exports).
//   3. Encode via ffmpeg (FfmpegEncoder) — one file per chapter, or a single
//      file produced via ffmpeg's concat demuxer fed the per-chapter WAVs.
//      WAV-output single-file mode still uses the concat demuxer with a pcm
//      codec rather than rebuffering all PCM in process memory.
//
// Voice selection is supplied by the caller via a per-block resolver so this
// class stays decoupled from the preferences database.
//
// Throttling: AudioExportPriority on the options drives a PriorityTuning that
// caps ONNX threads (Supertonic), ffmpeg -threads, and adds an inter-block
// yield. Process / worker-thread priority are set by the caller wrapping the
// Export() call.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Audio;

/// <summary>Engine + voice + rate/volume used to render one block. Rate is
/// SAPI scale (−10 to +10, 0 = normal) — engines map internally.</summary>
public readonly record struct RenderVoice(string Engine, string? Voice, int Rate, int Volume);

/// <summary>The five concrete knobs derived from one AudioExportPriority.</summary>
public readonly record struct PriorityTuning(
    ProcessPriorityClass ProcClass,
    ThreadPriority       ThreadPrio,
    int                  OnnxThreads,   // 0 = ORT default
    int?                 FfmpegThreads, // null = ffmpeg default
    int                  YieldMs)       // 0 = no sleep between blocks
{
    public static PriorityTuning Resolve(AudioExportPriority p) => p switch
    {
        AudioExportPriority.VeryLow  => new(ProcessPriorityClass.Idle,        ThreadPriority.Lowest,      1,                                              1,    2),
        AudioExportPriority.Low      => new(ProcessPriorityClass.BelowNormal, ThreadPriority.BelowNormal, Math.Max(1, Environment.ProcessorCount / 2),    2,    1),
        AudioExportPriority.Normal   => new(ProcessPriorityClass.Normal,      ThreadPriority.Normal,      0,                                              null, 0),
        AudioExportPriority.High     => new(ProcessPriorityClass.AboveNormal, ThreadPriority.AboveNormal, 0,                                              null, 0),
        AudioExportPriority.VeryHigh => new(ProcessPriorityClass.High,        ThreadPriority.Highest,     0,                                              null, 0),
        _                            => new(ProcessPriorityClass.Normal,      ThreadPriority.Normal,      0,                                              null, 0),
    };
}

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
        var tuning = PriorityTuning.Resolve(opt.Priority);

        var chapters = opt.SplitMode == AudioSplitMode.SingleFile
            ? ChapterPlanner.Single(doc, FallbackTitle(doc, opt))
            : ChapterPlanner.Plan(doc, opt.HeadingLevel);

        int totalBlocks = chapters.Sum(c => c.Blocks.Count);
        int done = 0;

        var renderers = new Dictionary<string, IAudioRenderer>(StringComparer.OrdinalIgnoreCase);
        var tempFiles = new List<string>();
        try
        {
            // ── Synthesise each chapter to its own temp WAV ────────────────────
            // Old path accumulated List<float[]> of every chapter's PCM, then
            // concatenated all of them into one List<float> before writing the
            // intermediate WAV. Peak memory = 2x the whole book in float32.
            // New path: stream each chapter to disk inline, free the buffer,
            // remember only the WAV path + sample count (for chapter marks).
            var chapterWavPaths    = new List<string>(chapters.Count);
            var chapterSampleCounts = new List<long>(chapters.Count);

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
                        var renderer = GetRenderer(renderers, rv.Engine, tuning.OnnxThreads);
                        var audio = renderer.Render(text, rv.Voice, rv.Rate, rv.Volume, ct);
                        if (audio.Samples.Length > 0)
                            samples.AddRange(WavCodec.Resample(audio.Samples, audio.SampleRate, _rate));

                        double pause = block.BlockKind == BlockType.Heading ? HeadingPause : ParagraphPause;
                        samples.AddRange(WavCodec.Silence(_rate, pause));
                    }
                    done++;

                    // Inter-block yield at the lower priorities so the OS scheduler
                    // can hand time to foreground apps. Mouse stutters → smooth.
                    if (tuning.YieldMs > 0) Thread.Sleep(tuning.YieldMs);
                }

                // Spill this chapter to disk and drop the in-memory buffer before
                // moving on to the next chapter.
                string wav = NewTemp(tempFiles);
                var arr    = samples.ToArray();
                WavCodec.WriteFile(wav, arr, _rate);
                chapterWavPaths.Add(wav);
                chapterSampleCounts.Add(arr.Length);
                // Release the buffers explicitly — let GC reclaim before the next
                // chapter's allocations begin.
                samples.Clear();
                samples.TrimExcess();
            }

            // ── Encode ─────────────────────────────────────────────────────────
            if (opt.SplitMode == AudioSplitMode.SeparateFilesByHeading)
                ExportSeparateFiles(opt, chapters, chapterWavPaths, tuning, tempFiles, progress, ct);
            else
                ExportSingleFile(doc, opt, chapters, chapterWavPaths, chapterSampleCounts,
                                  tuning, tempFiles, progress, ct);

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
        List<string> chapterWavPaths, PriorityTuning tuning, List<string> tempFiles,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        var dir = opt.OutputDirectory ?? Directory.GetCurrentDirectory();
        Directory.CreateDirectory(dir);
        var encoder = opt.Format == AudioFormat.Wav ? null : MakeEncoder(tuning.FfmpegThreads);
        string ext  = AudioFormatInfo.Extension(opt.Format);

        for (int i = 0; i < chapters.Count; i++)
        {
            ct.ThrowIfCancellationRequested();
            progress?.Report(new AudioExportProgress(i, chapters.Count, $"Encoding: {chapters[i].Title}"));

            string name = $"{i + 1:D2} - {Sanitize(chapters[i].Title)}{ext}";
            string outPath = Path.Combine(dir, name);

            if (opt.Format == AudioFormat.Wav)
            {
                // The per-chapter WAV is already at _rate / 16-bit mono — just copy.
                File.Copy(chapterWavPaths[i], outPath, overwrite: true);
            }
            else
            {
                encoder!.Encode(chapterWavPaths[i], outPath, opt.Format, opt.Bitrate,
                    title: chapters[i].Title, author: opt.BaseName, track: i + 1,
                    chaptersMetadataPath: null, ct);
            }
        }
    }

    // ── Single file (optionally with chapter markers) ───────────────────────────

    private void ExportSingleFile(Document doc, AudioExportOptions opt, List<AudioChapter> chapters,
        List<string> chapterWavPaths, List<long> chapterSampleCounts, PriorityTuning tuning,
        List<string> tempFiles, IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        string outPath = opt.OutputPath
            ?? Path.Combine(opt.OutputDirectory ?? Directory.GetCurrentDirectory(),
                            opt.BaseName + AudioFormatInfo.Extension(opt.Format));

        // Cumulative chapter timestamps from the sample counts. No PCM in RAM.
        var marks = new List<(string Title, double Start, double End)>(chapters.Count);
        long running = 0;
        for (int i = 0; i < chapters.Count; i++)
        {
            double start = (double)running / _rate;
            running += chapterSampleCounts[i];
            double end = (double)running / _rate;
            marks.Add((chapters[i].Title, start, end));
        }

        progress?.Report(new AudioExportProgress(0, 1, "Encoding"));

        // ffconcat list file: one `file '…'` entry per chapter WAV. ffmpeg's
        // concat demuxer streams the data sample-by-sample, so memory stays
        // bounded by the codec's internal buffer no matter how long the book.
        string concatListPath = NewTemp(tempFiles, ".txt");
        WriteFfconcatList(concatListPath, chapterWavPaths);

        string? title  = string.IsNullOrWhiteSpace(doc.Metadata.Title) ? opt.BaseName : doc.Metadata.Title;
        string? author = string.IsNullOrWhiteSpace(doc.Metadata.Author) ? null : doc.Metadata.Author;

        bool wantChapters = opt.SplitMode == AudioSplitMode.SingleFileWithChapters
                            && AudioFormatInfo.SupportsChapters(opt.Format)
                            && marks.Count > 1;

        string? metaPath = null;
        if (wantChapters)
        {
            metaPath = NewTemp(tempFiles, ".txt");
            FfmpegEncoder.WriteChapterMetadata(metaPath, title, author, marks);
        }

        // WAV output: still go through ffmpeg with the concat demuxer + pcm
        // codec so we don't have to load all PCM into memory and re-write it.
        MakeEncoder(tuning.FfmpegThreads).Encode(concatListPath, outPath, opt.Format, opt.Bitrate,
            title: title, author: author, track: null,
            chaptersMetadataPath: metaPath, ct,
            inputIsConcatList: true);
    }

    // ── Helpers ─────────────────────────────────────────────────────────────────

    private static void WriteFfconcatList(string path, IReadOnlyList<string> wavPaths)
    {
        var sb = new StringBuilder();
        sb.AppendLine("ffconcat version 1.0");
        foreach (var p in wavPaths)
        {
            // ffmpeg concat requires forward slashes on Windows for safety with
            // path quoting; single-quote the path and escape any embedded quotes.
            var esc = p.Replace("\\", "/").Replace("'", "'\\''");
            sb.Append("file '").Append(esc).AppendLine("'");
        }
        File.WriteAllText(path, sb.ToString(), new UTF8Encoding(false));
    }

    private static IAudioRenderer GetRenderer(Dictionary<string, IAudioRenderer> cache,
        string engine, int onnxThreads)
    {
        if (!cache.TryGetValue(engine, out var r))
        {
            r = AudioRendererFactory.Create(engine, onnxThreads);
            cache[engine] = r;
        }
        return r;
    }

    private static FfmpegEncoder MakeEncoder(int? maxThreads)
    {
        var path = FfmpegLocator.Resolve()
            ?? throw new InvalidOperationException(
                "ffmpeg was not found. Bundle ffmpeg.exe under the app's ffmpeg\\ folder " +
                "or install it on the system PATH. (WAV export works without ffmpeg.)");
        return new FfmpegEncoder(path, maxThreads);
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
