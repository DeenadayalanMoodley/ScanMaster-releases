// Supertonic on-device neural TTS engine.
//
// Design — chunked pipeline for low-latency playback:
//   1. Text is split into sentence-sized chunks (reusing SAPI5's text splitter
//      and Supertonic's internal chunker for long sentences).
//   2. Chunk 0 is synthesized on a background thread.
//   3. As soon as chunk 0's WAV is ready, playback starts immediately.
//   4. While chunk 0 plays, chunk 1 is pre-synthesized in the background.
//   5. When chunk 0 finishes, chunk 1's WAV is already waiting — it plays
//      with no gap.  Chunk 2 starts synthesizing, and so on.
//
//   This gives sub-second time-to-first-audio for short opening sentences,
//   and eliminates the old "synthesize everything, then play" bottleneck.
//
//   Word-boundary events use ACTUAL audio duration from each chunk's synthesis
//   result rather than estimated character rate, so highlights track correctly.

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Storage.Streams;

namespace ScanMaster.Core.Speech;

public sealed class SupertonicEngine : ISpeechEngine, IDisposable
{
    // ── Model paths ───────────────────────────────────────────────────────────

    /// <summary>Root directory for Supertonic assets: &lt;AppDir&gt;\speech\supertonic\</summary>
    public static string ModelsRoot =>
        Path.Combine(AppContext.BaseDirectory, "speech", "supertonic");

    private static string OnnxDir   => Path.Combine(ModelsRoot, "onnx");
    private static string StylesDir => Path.Combine(ModelsRoot, "voice_styles");

    // ── State ─────────────────────────────────────────────────────────────────

    private SupertonicTextToSpeech? _tts;
    private SupertonicStyle?        _style;
    private string  _voiceName = "M1";
    private float   _speed     = 1.05f;
    private double  _volume    = 1.0;

    /// <summary>BCP-47 language code passed to Supertonic (default "en").</summary>
    public string Language { get; set; } = "en";

    // ── Playback (WinRT MediaPlayer — same pattern as WinRtEngine) ────────────

    private readonly MediaPlayer _player = new();
    private SynchronizationContext? _uiContext;
    private volatile bool _speaking;
    private CancellationTokenSource? _pipelineCts;

    // ── Word-boundary tracking ───────────────────────────────────────────────

    private Timer? _pollTimer;
    private List<(TimeSpan time, int offset, int len, string word)> _wordTimings = [];
    private int _lastWordIdx;

    private static readonly Regex _wordRe = new(@"\b\w[\w'']*\b",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);

    private static readonly Regex _sentenceEndRe = new(@"(?<=[.!?])\s+|(?<=[.!?])$",
        RegexOptions.Compiled);

    // ── Serialise concurrent synthesis calls ──────────────────────────────────

    private readonly SemaphoreSlim _synthLock = new(1, 1);

    // ── ISpeechEngine ─────────────────────────────────────────────────────────

    public string Name      => "Supertonic";

    /// <summary>
    /// True when both the ONNX model files and the isolated ORT 1.20.1 native DLL
    /// are present.
    /// </summary>
    public bool Available => ModelsPresent() && OrtNativeDllPresent();

    private static string NativeDir =>
        Path.Combine(AppContext.BaseDirectory, "speech", "supertonic", "native");

    private static bool OrtNativeDllPresent() =>
        File.Exists(Path.Combine(NativeDir, "onnxruntime.dll"));

    public SpeechChunkGranularity ChunkGranularity { get; set; } = SpeechChunkGranularity.Sentence;

    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>?         SentenceBoundary;
    public event Action<string>?           BookmarkReached;
    public event Action?                   SpeakCompleted;

    // ── Availability check ────────────────────────────────────────────────────

    public static bool ModelsPresent() =>
        File.Exists(Path.Combine(OnnxDir, "duration_predictor.onnx")) &&
        File.Exists(Path.Combine(OnnxDir, "text_encoder.onnx"))        &&
        File.Exists(Path.Combine(OnnxDir, "vector_estimator.onnx"))    &&
        File.Exists(Path.Combine(OnnxDir, "vocoder.onnx"))             &&
        File.Exists(Path.Combine(OnnxDir, "tts.json"))                 &&
        File.Exists(Path.Combine(OnnxDir, "unicode_indexer.json"));

    // ── Voice management ──────────────────────────────────────────────────────

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        if (!Directory.Exists(StylesDir)) return Array.Empty<VoiceInfo>();
        return Directory.EnumerateFiles(StylesDir, "*.json")
            .OrderBy(p => p)
            .Select(p =>
            {
                var n = Path.GetFileNameWithoutExtension(p);
                var g = n.StartsWith("F", StringComparison.OrdinalIgnoreCase) ? "Female" : "Male";
                return new VoiceInfo(n, Language, g, "Supertonic");
            })
            .ToList()
            .AsReadOnly();
    }

    public void SetVoice(string name)
    {
        if (string.IsNullOrEmpty(name)) return;
        name = name.Split(' ')[0].Trim();
        _voiceName = name;
        _style     = null;   // reload on next synthesis
    }

    public void SetRate(int sapiRate)
    {
        // Map SAPI -10..+10 to Supertonic speed using a piecewise scale that
        // is **anchored at 1.0 when sapiRate == 0**.
        //
        //   rate < 0  →  1.0 + rate * 0.05    (rate -10 → 0.5)
        //   rate >= 0 →  1.0 + rate * 0.10    (rate +10 → 2.0)
        //
        // The previous formula `0.5 + (rate+10)/20 * 2.5` gave **1.75** at
        // rate 0 — the neural model was rendering audio nearly twice as fast
        // as the user expected, which is why words at the chunk boundary
        // appeared to drop: the synthesised chunks were so short that the
        // shared MediaPlayer's state-machine couldn't catch every chunk.
        var clamped = Math.Clamp(sapiRate, -10, 10);
        _speed = (float)(clamped < 0 ? 1.0 + clamped * 0.05
                                     : 1.0 + clamped * 0.10);
    }

    /// <summary>
    /// Loads the ONNX models and voice style on a background thread so the
    /// first <see cref="SpeakAsync"/> call doesn't block.  Safe to call
    /// multiple times — subsequent calls are no-ops.
    /// </summary>
    public Task PreloadAsync()
    {
        if (_tts is not null && _style is not null) return Task.CompletedTask;
        return Task.Run(() => EnsureTtsLoaded());
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _player.Volume = _volume;
    }

    // ── Speech — chunked pipeline ────────────────────────────────────────────

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();
        _uiContext = SynchronizationContext.Current;

        // Strip SAPI / SSML tags — Supertonic doesn't understand them
        if (SpeechTagHelper.ContainsSapiTags(text))
            text = Regex.Replace(text, @"<[^>]+>", " ");
        text = text.Trim();
        if (string.IsNullOrWhiteSpace(text)) return;

        // Neural TTS models produce garbled prosody with ALL CAPS text.
        // Normalise to sentence case while preserving the original offsets
        // (word boundary events use the original text's offsets via the
        // highlighter's pointer map, so we only normalise for synthesis).
        text = NormaliseCaps(text);

        _cumulativePlaybackTime = TimeSpan.Zero;

        AppLogger.Debug("Supertonic", "SpeakAsync lang={0} speed={1:F2} voice={2} textLen={3}",
            Language, _speed, _voiceName, text.Length);
        AppLogger.Debug("Supertonic", "Input preview suppressed for privacy (len={0})", text.Length);

        // Split into sentence-level chunks for the pipeline.
        var textChunks = SplitForPipeline(text);
        if (textChunks.Count == 0) return;

        AppLogger.Debug("Supertonic", "Split into {0} chunks", textChunks.Count);

        _pipelineCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var pct = _pipelineCts.Token;

        // Build word timings for all chunks — offsets are global within the
        // full text.  Actual timing will be set per-chunk as synthesis completes.
        BuildWordTimingsFromChunks(text, textChunks);

        try
        {
            await _synthLock.WaitAsync(pct);
        }
        catch (OperationCanceledException)
        {
            // A later SpeakAsync/Stop() call cancelled us while we were still
            // queued for the semaphore -- we never acquired it, so there's
            // nothing to release. Returning quietly here (instead of letting
            // this propagate uncaught) matters because interrupt-on-navigate
            // callers are often WPF KeyDown handlers, which must be async
            // void; an unhandled exception there crashes the whole process,
            // not just this call. (Found via a Piper crash report — this
            // engine has the identical latent bug, just not yet reported.)
            return;
        }

        Task? producerTask = null;
        try
        {
            _speaking = true;

            var wavQueue = new ConcurrentQueue<(float[] wav, int sampleRate, int chunkIdx)>();

            // Producer: load models (if needed) + synthesize chunks on background thread.
            int totalChunks = textChunks.Count;
            producerTask = Task.Run(() =>
            {
                EnsureTtsLoaded();
                for (int i = 0; i < totalChunks; i++)
                {
                    pct.ThrowIfCancellationRequested();
                    var (w, dur) = _tts!.CallChunk(textChunks[i].text, Language, _style!, 8, _speed);
                    // Update word timings for this chunk with actual duration
                    UpdateChunkTimings(i, dur, textChunks);
                    wavQueue.Enqueue((w, _tts.SampleRate, i));
                }
            }, pct);

            // Consumer: play chunks sequentially as they become available.
            _lastWordIdx = 0;
            int playedChunks = 0;

            while (playedChunks < totalChunks)
            {
                pct.ThrowIfCancellationRequested();

                // Wait for the next chunk to be synthesized.
                (float[] wav, int sampleRate, int chunkIdx) item;
                while (!wavQueue.TryDequeue(out item))
                {
                    pct.ThrowIfCancellationRequested();
                    await Task.Delay(10, pct);
                }

                // Play this chunk and wait for it to finish.
                await PlayWavChunkAsync(item.wav, item.sampleRate, pct);
                // Advance the cumulative time so the next chunk's word
                // timings align with the poll timer's position calculation.
                if (item.chunkIdx < _chunkTimings.Count)
                    _cumulativePlaybackTime += TimeSpan.FromSeconds(
                        _chunkTimings[item.chunkIdx].ActualDuration);
                playedChunks++;
            }

            // Make sure producer completed cleanly
            await producerTask;
        }
        catch (OperationCanceledException) { /* stopped by user */ }
        finally
        {
            // Wait for the producer task to actually finish before releasing
            // the lock, even when we got here via cancellation (the loop
            // above can throw and skip `await producerTask;` entirely).
            // Otherwise a cancelled call can leave its producer still
            // running on a background thread for a moment after the lock is
            // released. Found while investigating the identical, more
            // clearly reachable version of this race in PiperEngine (which
            // disposes its ONNX session on voice change, unlike this
            // engine) — closing it here too for consistency, since an
            // orphaned producer thread touching shared instance state after
            // the lock is "free" is a real race regardless of what it
            // touches.
            if (producerTask is not null)
            {
                try { await producerTask.ConfigureAwait(false); }
                catch { /* already handled/expected: cancellation or a failure that already surfaced */ }
            }
            _synthLock.Release();
            StopTimer();
            _speaking = false;
            FireOnUiThread(() => SpeakCompleted?.Invoke());
        }
    }

    /// <summary>Per-block playback: splits fullText at every block boundary and
    /// applies the block's VoiceOverride / SapiRate to that segment. Each segment
    /// re-enters the chunked pipeline via SpeakAsync; word-boundary offsets within
    /// a segment are local to the segment.</summary>
    public async Task SpeakStyledAsync(string fullText,
                                  IReadOnlyList<StyledTextBlock> blocks,
                                  CancellationToken ct = default)
    {
        if (string.IsNullOrEmpty(fullText)) return;

        // Fast path: no overrides → plain SpeakAsync (preserves global word timings).
        if (blocks.Count == 0 || blocks.All(b => b.VoiceOverride is null && b.SapiRate is null))
        {
            await SpeakAsync(fullText, ct).ConfigureAwait(false);
            return;
        }

        var defaultVoice = _voiceName;
        var defaultSpeed = _speed;
        var segments = BuildSegments(fullText, blocks);
        try
        {
            foreach (var seg in segments)
            {
                ct.ThrowIfCancellationRequested();
                if (seg.VoiceOverride is not null) SetVoice(seg.VoiceOverride);
                else if (_voiceName != defaultVoice)
                {
                    _voiceName = defaultVoice;
                    _style     = null;
                }
                _speed = seg.SapiRate is not null
                    ? (float)(0.5 + (Math.Clamp(seg.SapiRate.Value, -10, 10) + 10) / 20.0 * 2.5)
                    : defaultSpeed;
                await SpeakAsync(seg.Text, ct).ConfigureAwait(false);
            }
        }
        finally
        {
            if (_voiceName != defaultVoice)
            {
                _voiceName = defaultVoice;
                _style     = null;
            }
            _speed = defaultSpeed;
        }
    }

    private readonly record struct StyledSegment(string Text, int GlobalOffset,
                                                  string? VoiceOverride, int? SapiRate);

    private static List<StyledSegment> BuildSegments(string fullText,
        IReadOnlyList<StyledTextBlock> blocks)
    {
        var sorted = blocks.OrderBy(b => b.StartOffset).ToList();
        var result = new List<StyledSegment>();
        int cursor = 0;
        foreach (var b in sorted)
        {
            int start = Math.Clamp(b.StartOffset, 0, fullText.Length);
            int end   = Math.Clamp(b.EndOffset,   0, fullText.Length);
            if (start > cursor)
                result.Add(new StyledSegment(fullText[cursor..start], cursor, null, null));
            if (end > start)
                result.Add(new StyledSegment(fullText[start..end], start,
                    b.VoiceOverride, b.SapiRate));
            cursor = Math.Max(cursor, end);
        }
        if (cursor < fullText.Length)
            result.Add(new StyledSegment(fullText[cursor..], cursor, null, null));
        return result;
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        var plain = Regex.Replace(ssml, @"<[^>]+>", " ").Trim();
        await SpeakAsync(plain, ct);
    }

    public void Stop()
    {
        _pipelineCts?.Cancel();
        StopTimer();
        try { _player.Pause(); } catch { }
        try { _player.Source = null; } catch { }
        _speaking = false;
    }

    public void Pause()  => _player.Pause();
    public void Resume() => _player.Play();

    public bool IsSpeaking => _speaking
        || _player.PlaybackSession?.PlaybackState == MediaPlaybackState.Playing;

    public void Reset()
    {
        // Hardest stop available: cancel the synth pipeline, dispose the player
        // (Supertonic's ONNX inference can be holding a buffer the player is
        // about to start playing), and force-clear the speaking flag. The
        // player is reconstructed lazily on the next SpeakAsync call.
        try { _pipelineCts?.Cancel(); } catch { }
        StopTimer();
        try { _player.Pause(); } catch { }
        try { _player.Source = null; } catch { }
        try { _player.PlaybackSession.Position = TimeSpan.Zero; } catch { }
        _speaking = false;
    }

    public void Dispose()
    {
        Stop();
        _synthLock.Dispose();
        _player.Dispose();
        _tts?.Dispose();
    }

    // ── Text splitting for pipeline ──────────────────────────────────────────

    /// <summary>
    /// Splits the full text into pipeline-friendly chunks at line breaks AND
    /// sentence boundaries, then further splits any chunk that exceeds
    /// Supertonic's internal max length.  Returns (text, globalOffset) pairs.
    ///
    /// Splitting on newlines is critical for content like tables of contents
    /// where each line is a separate item with no sentence-ending punctuation.
    /// Without this, the entire block is fed as one chunk — the model produces
    /// garbled prosody and the user waits for the full synthesis before hearing
    /// anything.
    /// </summary>
    private List<(string text, int offset)> SplitForPipeline(string text)
    {
        var result = new List<(string, int)>();

        // Collect ALL break positions: newlines, sentence endings, paragraph breaks.
        var breaks = new SortedSet<int> { 0 };

        // Split on every newline — each line becomes at most one chunk.
        for (int i = 0; i < text.Length; i++)
            if (text[i] == '\n') breaks.Add(i + 1);

        // Also split at sentence-ending punctuation followed by whitespace.
        foreach (Match m in _sentenceEndRe.Matches(text))
            breaks.Add(m.Index + m.Length);

        breaks.Add(text.Length);

        var pts = breaks.ToList();
        int maxLen = (Language == "ko" || Language == "ja") ? 120 : 300;

        for (int i = 0; i < pts.Count - 1; i++)
        {
            int start = pts[i];
            int end   = pts[i + 1];
            var chunk = text[start..end].Trim();
            if (string.IsNullOrWhiteSpace(chunk)) continue;

            // If still too long for Supertonic, let the internal chunker
            // split it further.
            if (chunk.Length > maxLen)
            {
                var subChunks = SupertonicHelper.ChunkText(chunk, maxLen);
                int subOff = 0;
                foreach (var sc in subChunks)
                {
                    int idx = chunk.IndexOf(sc, subOff, StringComparison.Ordinal);
                    if (idx < 0) idx = subOff;
                    result.Add((sc, start + idx));
                    subOff = idx + sc.Length;
                }
            }
            else
            {
                result.Add((chunk, start));
            }
        }

        return result;
    }

    // ── Lazy model loading ────────────────────────────────────────────────────

    private void EnsureTtsLoaded()
    {
        if (_tts is null)
        {
            if (!ModelsPresent())
                throw new InvalidOperationException(
                    "Supertonic models not found. Download them via Preferences > Speech.");

            if (!OrtNativeDllPresent())
                throw new InvalidOperationException(
                    $"ONNX Runtime 1.20.1 native DLL not found in {NativeDir}. " +
                    "Re-run the build to restore it.");

            try
            {
                _tts = SupertonicInference.Load(OnnxDir);
            }
            catch (TypeInitializationException ex)
            {
                var inner = ex.InnerException ?? ex;
                throw new InvalidOperationException(
                    $"ONNX Runtime failed to initialise: {inner.Message}", ex);
            }
        }

        if (_style is null)
        {
            var stylePath = Path.Combine(StylesDir, $"{_voiceName}.json");
            if (!File.Exists(stylePath))
                stylePath = Path.Combine(StylesDir, "M1.json");
            _style = SupertonicInference.LoadStyle(stylePath);
        }
    }

    // ── Audio playback — plays a single chunk's WAV ──────────────────────────

    private async Task PlayWavChunkAsync(float[] wav, int sampleRate, CancellationToken ct)
    {
        using var mem = new MemoryStream();
        SupertonicHelper.WriteWav(mem, wav, sampleRate);
        mem.Position = 0;

        var iras = new InMemoryRandomAccessStream();
        await mem.CopyToAsync(iras.AsStreamForWrite(), ct);
        iras.Seek(0);

        // Aggressively reset the shared MediaPlayer between chunks. The
        // previous bug was that after MediaEnded fired the player stayed
        // in the "Ended" state; the next chunk's `Source` reassignment
        // could then have MediaEnded re-raised immediately for the new
        // buffer, truncating playback. Setting Source = null first forces
        // WinRT back to "None" and rebuilds the state machine cleanly.
        try { _player.Pause();                 } catch { }
        try { _player.Source = null;           } catch { }
        try { _player.PlaybackSession.Position = TimeSpan.Zero; } catch { }

        // Hook MediaEnded *before* assigning Source so we never miss the
        // event for very short chunks (the test phrase's second sentence
        // is under half a second).
        var tcs = new TaskCompletionSource<bool>();
        void OnEnded (MediaPlayer s, object a) => tcs.TrySetResult(true);
        void OnFailed(MediaPlayer s, MediaPlayerFailedEventArgs a) =>
            tcs.TrySetException(new InvalidOperationException(
                $"MediaPlayer failed: {a.Error} {a.ErrorMessage}"));
        _player.MediaEnded  += OnEnded;
        _player.MediaFailed += OnFailed;

        _player.Volume = _volume;
        _player.Source = MediaSource.CreateFromStream(iras, "audio/wav");

        using var reg = ct.Register(() => { _player.Pause(); tcs.TrySetCanceled(); });

        StartTimer();
        _player.Play();

        try   { await tcs.Task; }
        finally
        {
            _player.MediaEnded  -= OnEnded;
            _player.MediaFailed -= OnFailed;
            StopTimer();
        }
    }

    // ── Word-boundary tracking with actual synthesis duration ─────────────────

    // Store per-chunk metadata for timing calculation.
    private readonly List<ChunkTimingInfo> _chunkTimings = [];
    private TimeSpan _cumulativePlaybackTime;

    private sealed class ChunkTimingInfo
    {
        public int GlobalOffset;   // char offset in full text
        public int TextLength;
        public float ActualDuration; // seconds, from synthesis
        public List<(int relOffset, int len, string word)> Words = [];
    }

    private void BuildWordTimingsFromChunks(string fullText, List<(string text, int offset)> chunks)
    {
        _wordTimings = [];
        _chunkTimings.Clear();
        _cumulativePlaybackTime = TimeSpan.Zero;

        foreach (var (text, offset) in chunks)
        {
            var info = new ChunkTimingInfo
            {
                GlobalOffset = offset,
                TextLength   = text.Length,
                ActualDuration = 0, // will be set when synthesis completes
            };
            foreach (Match m in _wordRe.Matches(text))
                info.Words.Add((m.Index, m.Length, m.Value));
            _chunkTimings.Add(info);
        }
    }

    /// <summary>
    /// Called from the producer thread after each chunk is synthesized.
    /// Updates the word timings with actual duration data so the poll timer
    /// fires events at the correct times.
    /// </summary>
    private void UpdateChunkTimings(int chunkIdx, float actualDuration,
                                     List<(string text, int offset)> chunks)
    {
        if (chunkIdx >= _chunkTimings.Count) return;
        var info = _chunkTimings[chunkIdx];
        info.ActualDuration = actualDuration;

        // Compute cumulative start time for this chunk.
        TimeSpan chunkStart = TimeSpan.Zero;
        for (int i = 0; i < chunkIdx; i++)
            chunkStart += TimeSpan.FromSeconds(_chunkTimings[i].ActualDuration);

        // Distribute word timings linearly across the chunk's actual duration.
        int totalChars = Math.Max(1, info.Words.Sum(w => w.len));
        double charsProcessed = 0;

        foreach (var (relOff, len, word) in info.Words)
        {
            var wordTime = chunkStart + TimeSpan.FromSeconds(
                info.ActualDuration * (charsProcessed / totalChars));
            lock (_wordTimings)
            {
                _wordTimings.Add((wordTime, info.GlobalOffset + relOff, len, word));
            }
            charsProcessed += len;
        }

        // Sort to handle out-of-order additions (shouldn't happen in practice
        // since producer is sequential, but defensive).
        lock (_wordTimings)
        {
            _wordTimings.Sort((a, b) => a.time.CompareTo(b.time));
        }
    }

    private void StartTimer()
        => _pollTimer = new Timer(PollTick, null,
            TimeSpan.FromMilliseconds(50),
            TimeSpan.FromMilliseconds(50));

    private void StopTimer() { _pollTimer?.Dispose(); _pollTimer = null; }

    private void PollTick(object? _)
    {
        if (!_speaking) return;
        try
        {
            var pos = _cumulativePlaybackTime + _player.PlaybackSession.Position;
            lock (_wordTimings)
            {
                while (_lastWordIdx < _wordTimings.Count &&
                       _wordTimings[_lastWordIdx].time <= pos)
                {
                    var (_, off, len, word) = _wordTimings[_lastWordIdx];
                    int o = off, l = len; string w = word;
                    FireOnUiThread(() => WordBoundary?.Invoke(o, l, w));
                    _lastWordIdx++;
                }
            }
        }
        catch { /* playback session can be invalid during stop */ }
    }

    // ── Text normalisation ──────────────────────────────────────────────────

    /// <summary>
    /// Converts ALL-CAPS words to title case so the neural TTS model produces
    /// natural English prosody instead of garbled output.  Short words (≤2 chars)
    /// like "AI", "IT", "US" are left uppercase — they're likely acronyms.
    /// Mixed-case words ("iPhone", "McCoy") are left untouched.
    /// </summary>
    private static string NormaliseCaps(string text)
    {
        return _wordRe.Replace(text, m =>
        {
            var w = m.Value;
            // Skip short words (likely acronyms) and already mixed-case words
            if (w.Length <= 2) return w;
            if (w != w.ToUpperInvariant()) return w; // already mixed case
            // Convert "MACHINE" → "Machine"
            return char.ToUpper(w[0]) + w[1..].ToLowerInvariant();
        });
    }

    // ── Helper ────────────────────────────────────────────────────────────────

    private void FireOnUiThread(Action action)
    {
        var ctx = _uiContext;
        if (ctx is null) { action(); return; }
        ctx.Post(_ => action(), null);
    }
}
