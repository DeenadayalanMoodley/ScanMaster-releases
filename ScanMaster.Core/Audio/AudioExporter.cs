// Orchestrates document → audio export:
//   1. Plan chapters (ChapterPlanner) per the chosen split mode / heading level.
//   2. Render each block to mono PCM (IAudioRenderer), resample to a common rate,
//      concatenate with short inter-block silence — streaming to a temp WAV
//      "segment" file and dropping the in-memory buffer once that segment
//      reaches SegmentFlushSamples, not just at chapter boundaries. A book
//      with no heading structure (very common for OCR'd scans) or exported
//      with AudioSplitMode.SingleFile collapses into ONE ChapterPlanner
//      chapter covering every block — flushing only at chapter end meant
//      that case still accumulated the WHOLE book's PCM in one List<float>
//      before writing anything, which is what pinned RAM at ~100% on a
//      16 GB machine and eventually threw an OverflowException out of
//      WavCodec (array-size-from-long conversions are checked by the C#
//      spec regardless of context). Flushing on a time budget instead of
//      only at chapter ends bounds peak PCM in memory to a few tens of MB
//      no matter how the document is structured.
//   3. Encode via ffmpeg (FfmpegEncoder) — one file per chapter (concatenating
//      that chapter's segments first if it needed more than one), or a single
//      file produced via ffmpeg's concat demuxer fed every segment WAV in
//      order. WAV-output stays File.Copy-and-done (no ffmpeg dependency) in
//      the common case where a chapter fit in a single segment; ffmpeg is
//      only required once a single chapter needed multiple segments.
//
// Voice selection is supplied by the caller via a per-block resolver so this
// class stays decoupled from the preferences database. Every block's voice
// is resolved up front, single-threaded, before any rendering starts — the
// resolver may query PreferencesDb (per-style speech profiles), which holds
// one shared SQLite connection; calling it from the parallel workers below
// corrupted that connection under concurrent access.
//
// Throttling: AudioExportPriority on the options drives a PriorityTuning that
// caps ONNX threads (Supertonic), ffmpeg -threads, and adds an inter-block
// yield. Process / worker-thread priority are set by the caller wrapping the
// Export() call. Supertonic gets exactly ONE shared renderer instance for
// the whole export regardless of parallelism degree — see the field comment
// on _sharedSupertonic for why (one instance per worker thread multiplied
// its multi-GB model footprint and crashed a 16 GB machine outright).

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Audio;

/// <summary>Engine + voice + rate/volume used to render one block. Rate is
/// SAPI scale (−10 to +10, 0 = normal) — engines map internally.</summary>
public readonly record struct RenderVoice(string Engine, string? Voice, int Rate, int Volume);

/// <summary>The six concrete knobs derived from one AudioExportPriority.</summary>
public readonly record struct PriorityTuning(
    ProcessPriorityClass ProcClass,
    ThreadPriority       ThreadPrio,
    int                  OnnxThreads,   // 0 = ORT default
    int?                 FfmpegThreads, // null = ffmpeg default
    int                  YieldMs,       // 0 = no sleep between blocks
    int                  Degree)        // max concurrent block-render workers; 1 = sequential
{
    public static PriorityTuning Resolve(AudioExportPriority p)
    {
        int cpu = Environment.ProcessorCount;
        return p switch
        {
            // VeryLow/Low stay fully sequential — these tiers exist to keep
            // the machine responsive, not to go fast, and the inter-block
            // Thread.Sleep(YieldMs) throttle only makes sense between
            // sequential iterations.
            AudioExportPriority.VeryLow  => new(ProcessPriorityClass.Idle,        ThreadPriority.Lowest,      1,                    1,    2, 1),
            AudioExportPriority.Low      => new(ProcessPriorityClass.BelowNormal, ThreadPriority.BelowNormal, Math.Max(1, cpu / 2), 2,    1, 1),
            AudioExportPriority.Normal   => new(ProcessPriorityClass.Normal,      ThreadPriority.Normal,      0,                    null, 0, Math.Max(1, cpu / 2)),
            AudioExportPriority.High     => new(ProcessPriorityClass.AboveNormal, ThreadPriority.AboveNormal, 0,                    null, 0, cpu),
            AudioExportPriority.VeryHigh => new(ProcessPriorityClass.High,        ThreadPriority.Highest,     0,                    null, 0, cpu),
            _                            => new(ProcessPriorityClass.Normal,      ThreadPriority.Normal,      0,                    null, 0, 1),
        };
    }
}

/// <summary>One chapter's rendered audio, possibly split across multiple
/// segment WAV files if the chapter's content exceeded the flush budget.</summary>
internal sealed record ChapterOutput(string Title, List<string> SegmentPaths, long SampleCount);

/// <summary>One block's render result within a parallel batch — captured by
/// absolute block index so the batch can be merged back into chapter order
/// regardless of which worker finished first.</summary>
internal readonly record struct BlockRenderResult(float[]? Samples, bool IsHeading);

public sealed class AudioExporter
{
    private readonly int _rate;
    private const double HeadingPause   = 0.5;   // seconds of silence after a heading
    private const double ParagraphPause = 0.25;  // seconds of silence after a paragraph

    // Supertonic loads several ONNX models per instance (hundreds of MB to a
    // few GB). The parallel path below gives every other engine one instance
    // per worker (cheap COM objects for SAPI5/WinRT) — doing the same for
    // Supertonic multiplies that model footprint by Degree simultaneously,
    // which crashed a 16 GB / 4-core machine outright (native OOM inside the
    // ONNX allocator, hard enough to skip .NET's own exception handlers —
    // confirmed by a log that ends mid-startup with no error ever recorded).
    // So Supertonic gets exactly ONE shared instance for the whole export,
    // regardless of Degree, serialized by _supertonicLock — its own render
    // call is not safe to run concurrently anyway (EnsureLoaded mutates
    // _tts/_style/_styleVoice with no synchronization of its own).
    private IAudioRenderer? _sharedSupertonic;
    private readonly object _supertonicLock = new();

    // Same reasoning as _sharedSupertonic above — Kokoro's ONNX model is a
    // similar ~325 MB single graph, so one instance per parallel worker
    // would multiply that footprint by Degree and risk the same native OOM.
    private IAudioRenderer? _sharedKokoro;
    private readonly object _kokoroLock = new();

    // Same reasoning again for Piper: its ONNX voice model plus the
    // espeak-ng phonemizer state are per-instance resources with the same
    // OOM risk under parallel workers.
    private IAudioRenderer? _sharedPiper;
    private readonly object _piperLock = new();

    // Flush the in-memory PCM buffer to its own temp WAV segment once it
    // reaches this many samples, regardless of chapter boundaries. At the
    // default 24 kHz this is 10 minutes of audio (~57 MB of float samples) —
    // small enough that even a book with a single giant "chapter" (no
    // headings, or SingleFile split mode) never holds more than a few tens
    // of MB of PCM at once.
    private const int SegmentFlushSeconds = 600;
    private int SegmentFlushSamples => _rate * SegmentFlushSeconds;

    public AudioExporter(int commonSampleRate = 24000) => _rate = commonSampleRate;

    public void Export(Document doc, AudioExportOptions opt,
        Func<Block, RenderVoice> voiceFor,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        var tuning = PriorityTuning.Resolve(opt.Priority);

        var chapters = opt.SplitMode switch
        {
            AudioSplitMode.SingleFile               => ChapterPlanner.Single(doc, FallbackTitle(doc, opt)),
            AudioSplitMode.SeparateFilesByPageCount => ChapterPlanner.PlanByPageCount(doc, opt.PagesPerFile),
            _                                        => ChapterPlanner.Plan(doc, opt.HeadingLevel),
        };

        int totalBlocks = chapters.Sum(c => c.Blocks.Count);
        int done = 0;

        var renderers = new Dictionary<string, IAudioRenderer>(StringComparer.OrdinalIgnoreCase);
        var tempFiles = new List<string>();
        try
        {
            // ── Synthesise each chapter, flushing on a memory budget ───────────
            // A chapter can be arbitrarily long (a book with no headings, or
            // AudioSplitMode.SingleFile, collapses the whole document into ONE
            // chapter) so flushing only at chapter end doesn't bound memory by
            // itself. Flush whenever the buffer reaches SegmentFlushSamples,
            // producing multiple segment WAVs for that chapter if needed.
            var chapterOutputs = new List<ChapterOutput>(chapters.Count);

            foreach (var chapter in chapters)
            {
                using var _chapterTiming = AppLogger.TimeScope("Audio",
                    $"Chapter '{chapter.Title}' ({chapter.Blocks.Count} blocks)", AppLogger.Level.Debug);

                var segmentPaths   = new List<string>();
                long chapterSamples = 0;
                var samples = new List<float>();

                // Resolve every block's voice up front, single-threaded. voiceFor
                // (AudioExportSupport.BuildResolver, per-style-profile mode) queries
                // PreferencesDb, which holds one shared SqliteConnection — calling it
                // concurrently from the parallel batches below corrupted that
                // connection's internal state under load, surfacing as sporadic,
                // non-reproducible exceptions (including bare NullReferenceException)
                // on large books. Precomputing removes all concurrent DB access and
                // is a small speedup on top, since the lookup leaves the hot loop.
                var voices = chapter.Blocks.Select(voiceFor).ToArray();

                if (tuning.Degree <= 1)
                {
                    // Sequential path — unchanged from pre-v2.15.44 behaviour.
                    // Kept byte-for-byte separate from the parallel path below
                    // rather than "batched with Degree=1" so VeryLow/Low (the
                    // throttled tiers) carry zero risk of behaviour drift.
                    for (int bi = 0; bi < chapter.Blocks.Count; bi++)
                    {
                        var block = chapter.Blocks[bi];
                        ct.ThrowIfCancellationRequested();
                        progress?.Report(new AudioExportProgress(done, totalBlocks, $"Rendering: {chapter.Title}"));

                        string text = ChapterPlanner.BlockText(block);
                        if (!string.IsNullOrWhiteSpace(text))
                        {
                            var rv = voices[bi];
                            try
                            {
                                RenderedAudio audio;
                                using (AppLogger.TimeScope("Audio",
                                    $"Block {done} render ({rv.Engine}, {text.Length} chars)"))
                                {
                                    audio = RenderBlock(renderers, rv.Engine, rv.Voice, rv.Rate, rv.Volume,
                                        text, tuning.OnnxThreads, ct);
                                }
                                if (audio.Samples.Length > 0)
                                    samples.AddRange(WavCodec.Resample(audio.Samples, audio.SampleRate, _rate));
                            }
                            catch (Exception ex) when (ex is not OperationCanceledException)
                            {
                                // Block index + engine context — without this, a
                                // renderer failure partway through a huge document
                                // (thousands of blocks) surfaces only as "Audio
                                // export failed: <message>" with no indication of
                                // which block or engine, making it unreproducible.
                                AppLogger.Error("Audio", ex,
                                    "Render failed at block {0}/{1} (chapter '{2}', engine '{3}'): {4}",
                                    done, totalBlocks, chapter.Title, rv.Engine, ex.Message);
                                throw;
                            }

                            double pause = block.BlockKind == BlockType.Heading ? HeadingPause : ParagraphPause;
                            samples.AddRange(WavCodec.Silence(_rate, pause));
                        }
                        done++;

                        // Heartbeat every 50 blocks — if export ever appears to
                        // stall on a huge document, this log line is the only way
                        // to tell whether it's still making progress (just slow)
                        // or genuinely stuck (no new heartbeat for a long time).
                        if (done % 50 == 0)
                            AppLogger.Info("Audio", "Progress {0}/{1} (chapter '{2}')", done, totalBlocks, chapter.Title);

                        if (samples.Count >= SegmentFlushSamples)
                            chapterSamples += FlushSegment(samples, segmentPaths, tempFiles);

                        // Inter-block yield at the lower priorities so the OS scheduler
                        // can hand time to foreground apps. Mouse stutters → smooth.
                        if (tuning.YieldMs > 0) Thread.Sleep(tuning.YieldMs);
                    }
                }
                else
                {
                    // Parallel path (Normal/High/VeryHigh) — blocks are rendered
                    // Degree-wide in fixed-size batches, independent of chapter
                    // length, so peak transient memory never scales with book
                    // size (the same property that fixed the v2.15.42 blowup).
                    // Output order is reconstructed by absolute block index
                    // during a sequential merge step after each batch.
                    var blocks = chapter.Blocks;
                    int n = blocks.Count;
                    int batchSize = Math.Clamp(tuning.Degree * 4, 32, 256);

                    for (int batchStart = 0; batchStart < n; batchStart += batchSize)
                    {
                        ct.ThrowIfCancellationRequested();
                        int batchEnd = Math.Min(batchStart + batchSize, n);
                        var results = new BlockRenderResult?[batchEnd - batchStart];

                        progress?.Report(new AudioExportProgress(done, totalBlocks, $"Rendering: {chapter.Title}"));

                        try
                        {
                            Parallel.ForEach(
                                Partitioner.Create(batchStart, batchEnd),
                                new ParallelOptions { MaxDegreeOfParallelism = tuning.Degree, CancellationToken = ct },
                                () => new Dictionary<string, IAudioRenderer>(StringComparer.OrdinalIgnoreCase),
                                (range, loopState, localRenderers) =>
                                {
                                    for (int i = range.Item1; i < range.Item2; i++)
                                    {
                                        ct.ThrowIfCancellationRequested();
                                        var block = blocks[i];
                                        string text = ChapterPlanner.BlockText(block);
                                        if (string.IsNullOrWhiteSpace(text))
                                        {
                                            results[i - batchStart] = new BlockRenderResult(null, false);
                                            continue;
                                        }

                                        var rv = voices[i];
                                        try
                                        {
                                            RenderedAudio audio;
                                            using (AppLogger.TimeScope("Audio",
                                                $"Block {i} render ({rv.Engine}, {text.Length} chars)"))
                                            {
                                                audio = RenderBlock(localRenderers, rv.Engine, rv.Voice, rv.Rate, rv.Volume,
                                                    text, tuning.OnnxThreads, ct);
                                            }
                                            float[] resampled = audio.Samples.Length > 0
                                                ? WavCodec.Resample(audio.Samples, audio.SampleRate, _rate)
                                                : Array.Empty<float>();
                                            results[i - batchStart] = new BlockRenderResult(
                                                resampled, block.BlockKind == BlockType.Heading);
                                        }
                                        catch (Exception ex) when (ex is not OperationCanceledException)
                                        {
                                            AppLogger.Error("Audio", ex,
                                                "Render failed at block {0}/{1} (chapter '{2}', engine '{3}'): {4}",
                                                i, totalBlocks, chapter.Title, rv.Engine, ex.Message);
                                            loopState.Stop();
                                            throw;
                                        }
                                    }
                                    return localRenderers;
                                },
                                localRenderers =>
                                {
                                    foreach (var r in localRenderers.Values) r.Dispose();
                                });
                        }
                        catch (AggregateException agg)
                        {
                            // Unwrap so the UI-level catch (MainWindow.RunAudioExport,
                            // BatchAudioDialog) shows the real renderer error instead
                            // of AggregateException's generic message.
                            var inner = agg.Flatten().InnerExceptions
                                .FirstOrDefault(e => e is not OperationCanceledException) ?? agg.InnerException ?? agg;
                            if (inner is OperationCanceledException)
                                throw new OperationCanceledException(ct);
                            System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(inner).Throw();
                            throw; // unreachable
                        }

                        // ── Sequential merge: guarantees exact block-order output ──
                        for (int i = batchStart; i < batchEnd; i++)
                        {
                            var r = results[i - batchStart]!.Value;
                            if (r.Samples is { Length: > 0 })
                            {
                                samples.AddRange(r.Samples);
                                double pause = r.IsHeading ? HeadingPause : ParagraphPause;
                                samples.AddRange(WavCodec.Silence(_rate, pause));
                            }
                            done++;
                            if (done % 50 == 0)
                                AppLogger.Info("Audio", "Progress {0}/{1} (chapter '{2}')", done, totalBlocks, chapter.Title);
                        }

                        if (samples.Count >= SegmentFlushSamples)
                            chapterSamples += FlushSegment(samples, segmentPaths, tempFiles);
                    }
                }

                // Final (possibly partial) segment for this chapter.
                chapterSamples += FlushSegment(samples, segmentPaths, tempFiles);
                if (segmentPaths.Count == 0)
                    segmentPaths.Add(WriteEmptySegment(tempFiles));

                chapterOutputs.Add(new ChapterOutput(chapter.Title, segmentPaths, chapterSamples));
            }

            // ── Encode ─────────────────────────────────────────────────────────
            if (opt.SplitMode is AudioSplitMode.SeparateFilesByHeading or AudioSplitMode.SeparateFilesByPageCount)
                ExportSeparateFiles(opt, chapterOutputs, tuning, tempFiles, progress, ct);
            else
                ExportSingleFile(doc, opt, chapterOutputs, tuning, tempFiles, progress, ct);

            progress?.Report(new AudioExportProgress(totalBlocks, totalBlocks, "Done"));
        }
        finally
        {
            foreach (var r in renderers.Values) r.Dispose();
            _sharedSupertonic?.Dispose();
            _sharedSupertonic = null;
            _sharedKokoro?.Dispose();
            _sharedKokoro = null;
            _sharedPiper?.Dispose();
            _sharedPiper = null;
            foreach (var f in tempFiles) TryDelete(f);
        }
    }

    // ── Separate file per chapter ───────────────────────────────────────────────

    private void ExportSeparateFiles(AudioExportOptions opt, List<ChapterOutput> chapters,
        PriorityTuning tuning, List<string> tempFiles,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        var dir = opt.OutputDirectory ?? Directory.GetCurrentDirectory();
        Directory.CreateDirectory(dir);
        // Lazily created: only needed for non-WAV formats, or for a chapter
        // that needed more than one flush segment (rare — a very long single
        // chapter, or a book with no heading structure at all).
        FfmpegEncoder? encoder = opt.Format == AudioFormat.Wav ? null : MakeEncoder(tuning.FfmpegThreads);
        string ext = AudioFormatInfo.Extension(opt.Format);

        for (int i = 0; i < chapters.Count; i++)
        {
            ct.ThrowIfCancellationRequested();
            progress?.Report(new AudioExportProgress(i, chapters.Count, $"Encoding: {chapters[i].Title}"));

            string name = $"{i + 1:D2} - {Sanitize(chapters[i].Title)}{ext}";
            string outPath = Path.Combine(dir, name);
            var segments = chapters[i].SegmentPaths;

            if (opt.Format == AudioFormat.Wav && segments.Count == 1)
            {
                // The single segment WAV is already at _rate / 16-bit mono — just copy.
                File.Copy(segments[0], outPath, overwrite: true);
                continue;
            }

            encoder ??= MakeEncoder(tuning.FfmpegThreads);
            if (segments.Count == 1)
            {
                encoder.Encode(segments[0], outPath, opt.Format, opt.Bitrate,
                    title: chapters[i].Title, author: opt.BaseName, track: i + 1,
                    chaptersMetadataPath: null, ct);
            }
            else
            {
                // Multiple flush segments for this one chapter — concat them
                // via ffmpeg's demuxer rather than re-buffering PCM in memory.
                string listPath = NewTemp(tempFiles, ".txt");
                WriteFfconcatList(listPath, segments);
                encoder.Encode(listPath, outPath, opt.Format, opt.Bitrate,
                    title: chapters[i].Title, author: opt.BaseName, track: i + 1,
                    chaptersMetadataPath: null, ct, inputIsConcatList: true);
            }
        }
    }

    // ── Single file (optionally with chapter markers) ───────────────────────────

    private void ExportSingleFile(Document doc, AudioExportOptions opt, List<ChapterOutput> chapters,
        PriorityTuning tuning, List<string> tempFiles,
        IProgress<AudioExportProgress>? progress, CancellationToken ct)
    {
        string outPath = opt.OutputPath
            ?? Path.Combine(opt.OutputDirectory ?? Directory.GetCurrentDirectory(),
                            opt.BaseName + AudioFormatInfo.Extension(opt.Format));

        // Cumulative chapter timestamps from the sample counts. No PCM in RAM.
        var marks = new List<(string Title, double Start, double End)>(chapters.Count);
        long running = 0;
        foreach (var chapter in chapters)
        {
            double start = (double)running / _rate;
            running += chapter.SampleCount;
            double end = (double)running / _rate;
            marks.Add((chapter.Title, start, end));
        }

        progress?.Report(new AudioExportProgress(0, 1, "Encoding"));

        // ffconcat list file: one `file '…'` entry per segment WAV, in order,
        // across every chapter. ffmpeg's concat demuxer streams the data
        // sample-by-sample, so memory stays bounded by the codec's internal
        // buffer no matter how long the book or how many segments it took.
        string concatListPath = NewTemp(tempFiles, ".txt");
        WriteFfconcatList(concatListPath, chapters.SelectMany(c => c.SegmentPaths).ToList());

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

    /// <summary>Writes the buffered samples to a new temp WAV segment and clears
    /// the buffer so its memory can be reclaimed before the next block renders.
    /// Returns the number of samples flushed (0 if the buffer was empty — the
    /// per-block trigger and the final per-chapter call can both land here with
    /// nothing pending).</summary>
    private long FlushSegment(List<float> samples, List<string> segmentPaths, List<string> tempFiles)
    {
        if (samples.Count == 0) return 0;
        string wav = NewTemp(tempFiles);
        var arr    = samples.ToArray();
        using (AppLogger.TimeScope("Audio", $"Flush segment ({arr.Length:N0} samples) to {wav}"))
            WavCodec.WriteFile(wav, arr, _rate);
        segmentPaths.Add(wav);
        samples.Clear();
        samples.TrimExcess();
        return arr.Length;
    }

    /// <summary>A chapter with no renderable text (e.g. an image-only page with
    /// no alt text) still needs one segment so downstream concat/copy logic
    /// always has at least one file per chapter.</summary>
    private string WriteEmptySegment(List<string> tempFiles)
    {
        string wav = NewTemp(tempFiles);
        WavCodec.WriteFile(wav, Array.Empty<float>(), _rate);
        return wav;
    }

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

    /// <summary>Renders one block, routing Supertonic through the single
    /// shared/locked instance (see the field comment on <see cref="_sharedSupertonic"/>)
    /// and every other engine through the caller's renderer cache as before.
    /// <paramref name="onnxThreads"/> is only used the first time Supertonic
    /// is requested — pass the full (undivided) budget, since only one
    /// instance ever exists regardless of how many workers call this.</summary>
    private RenderedAudio RenderBlock(Dictionary<string, IAudioRenderer> cache,
        string engine, string? voice, int rate, int volume, string text, int onnxThreads, CancellationToken ct)
    {
        if (string.Equals(engine, "supertonic", StringComparison.OrdinalIgnoreCase))
        {
            lock (_supertonicLock)
            {
                _sharedSupertonic ??= AudioRendererFactory.Create(engine, onnxThreads);
                return _sharedSupertonic.Render(text, voice, rate, volume, ct);
            }
        }
        if (string.Equals(engine, "kokoro", StringComparison.OrdinalIgnoreCase))
        {
            lock (_kokoroLock)
            {
                _sharedKokoro ??= AudioRendererFactory.Create(engine, onnxThreads);
                return _sharedKokoro.Render(text, voice, rate, volume, ct);
            }
        }
        if (string.Equals(engine, "piper", StringComparison.OrdinalIgnoreCase))
        {
            lock (_piperLock)
            {
                _sharedPiper ??= AudioRendererFactory.Create(engine, onnxThreads);
                return _sharedPiper.Render(text, voice, rate, volume, ct);
            }
        }
        var renderer = GetRenderer(cache, engine, onnxThreads);
        return renderer.Render(text, voice, rate, volume, ct);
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
