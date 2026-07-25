// SAPI5 and WinRT speech engine implementations.
//
// Sapi5Engine — low-latency chunked pipeline:
//   Neural / OneCore voices (Microsoft Andrew, etc.) have a startup latency
//   proportional to input length: feeding a full page at once means several
//   seconds before audio starts.  The fix: split text into sentence-sized
//   chunks, build all PromptBuilders upfront (pure CPU, ~1 ms/page total),
//   then pipeline them through SAPI5's internal queue:
//
//     1. Build ALL PromptBuilders on a background thread.
//        Each builder's bookmarks carry GLOBAL character offsets (chunk offset
//        + local position) so word-highlight callbacks work against the full text.
//     2. Resume on the UI/STA thread (ConfigureAwait(true)).
//     3. Seed SAPI5's queue with 2 chunks — sentence 0 starts in ~100 ms;
//        sentence 1 is pre-synthesised while 0 plays.
//     4. On each SpeakCompleted (fired on the UI thread), queue the next chunk.
//        SAPI5 plays them back-to-back with no audible gap.
//
//   SpeechSynthesizer wraps a COM STA object; it must be created AND called
//   from the same STA thread (the WPF UI thread).  Calling _synth.SpeakAsync
//   from a Task.Run MTA thread causes COM proxy deadlock.
//
// WinRtEngine -> WinRtEngine.cs

using System;
using System.Collections.Generic;
using System.Linq;
using System.Speech.Synthesis;
using System.Text.RegularExpressions;
using PiperEngineType = ScanMaster.Core.Speech.Piper.PiperEngine;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Speech.Kokoro;
namespace ScanMaster.Core.Speech;

// -------------------------------------------------------------------------
// SAPI5 (System.Speech.Synthesis)
// -------------------------------------------------------------------------
public class Sapi5Engine : ISpeechEngine, IDisposable
{
    // Must be created on the WPF UI thread (STA).
    // Not readonly: Reset() disposes and recreates the synth when a stuck
    // SAPI prompt refuses to honor SpeakAsyncCancelAll.
    private SpeechSynthesizer _synth = new();
    internal SpeechSynthesizer Synth => _synth;
    private string? _lastVoice;
    private int     _lastRate   = 0;
    private int     _lastVolume = 100;
    // Generation counter bumped by every Reset() so an in-flight
    // RunChunkPipeline can detect that the synth it attached handlers to has
    // been disposed/recreated under it and bail out cleanly instead of
    // trying to detach from the new synth (a no-op at best, a leak at worst).
    private int     _generation;
    public  int     Generation => _generation;

    // ── NVDA-style playback redirect (see AudioOutputManager's own doc
    // comment for why): SAPI5's .NET API has no output-device-selection
    // API at all, so instead of letting _synth talk to hardware directly,
    // every chunk is synthesized into a captured WAV buffer (via
    // SetOutputToWaveStream, the same technique this codebase's own
    // Sapi5Renderer already uses for offline audio export), and THIS
    // engine plays that buffer itself through AudioOutputManager, which
    // does support real per-device selection. Because synthesis is no
    // longer gated by real hardware playback pacing, word/sentence
    // bookmark events -- captured as (byte offset within the chunk's WAV,
    // mark) pairs during synthesis -- are converted to real playback-time
    // timestamps (via the WAV's own byte rate) and re-fired from a poll
    // timer against AudioOutputManager's actual playback position, the
    // same pattern already proven in Supertonic/Kokoro/PiperEngine.
    private readonly AudioOutputManager _audioOut = new();
    private CancellationTokenSource? _pipelineCts;
    private volatile bool _speaking;
    private readonly SemaphoreSlim _synthLock = new(1, 1);
    private SynchronizationContext? _uiContext;
    private System.Threading.Timer? _pollTimer;
    private readonly List<(TimeSpan time, string mark)> _pendingBookmarks = new();
    private int _lastBookmarkIdx;
    private TimeSpan _cumulativePlaybackTime;
    private string? _currentFullText;
    // The profile-level "default" pan/effects, remembered so a per-block
    // StyledTextBlock override (see RunChunkPipeline) can be reverted once
    // that block finishes speaking, same as _lastVoice/_lastRate already are.
    private float _pan;
    private VoiceEffectSettings? _effects;

    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>?         SentenceBoundary;
    public event Action<string>?           BookmarkReached;
    public event Action?                   SpeakCompleted;

    private static readonly Regex _wordRe = new(@"\b\w[\w'’]*\b",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);

    // Matches the whitespace that follows a sentence-ending punctuation mark,
    // or the end of string when the text ends with punctuation.
    private static readonly Regex _sentenceEndRe = new(@"(?<=[.!?])\s+|(?<=[.!?])$",
        RegexOptions.Compiled);

    // Matches a blank line (paragraph separator).
    private static readonly Regex _paraRe = new(@"\r?\n[ \t]*\r?\n",
        RegexOptions.Compiled);

    public string Name      => "SAPI5";
    public bool   Available => true;

    /// <summary>
    /// Controls how text is split into synthesis chunks for the low-latency
    /// pipeline.  Larger values reduce inter-chunk pauses; smaller values give
    /// faster response at the cost of more (shorter) gaps.
    /// </summary>
    public SpeechChunkGranularity ChunkGranularity { get; set; } = SpeechChunkGranularity.Sentence;

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        var list = new List<VoiceInfo>();
        foreach (var v in _synth.GetInstalledVoices())
        {
            if (!v.Enabled) continue;
            var i = v.VoiceInfo;
            list.Add(new VoiceInfo(i.Name, i.Culture.Name,
                i.Gender.ToString(), "SAPI5"));
        }
        return list.AsReadOnly();
    }

    public void SetVoice(string name)
    {
        try { _synth.SelectVoice(name); _lastVoice = name; }
        catch { }
    }

    public void SetRate(int sapiRate)
    {
        var rate = Math.Clamp(sapiRate, -10, 10);
        _synth.Rate = rate;
        _lastRate = rate;
    }

    public void SetVolume(int percent)
    {
        var v = Math.Clamp(percent, 0, 100);
        _synth.Volume = v;
        _lastVolume = v;
    }

    // ── Speak ─────────────────────────────────────────────────────────────────

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();

        // If the text contains SAPI 5 XML tags (inserted via Insert > SAPI menu),
        // route through SpeakSsmlAsync so SAPI5 can honour the prosody/voice tags.
        // Chunking is skipped in this path — splitting mid-tag would break the XML.
        if (SpeechTagHelper.ContainsSapiTags(text))
        {
            await SpeakSsmlAsync(SpeechTagHelper.ToSsml(text), ct).ConfigureAwait(false);
            return;
        }

        var chunks = SplitIntoChunks(text, ChunkGranularity);
        if (chunks.Count == 0) return;

        // Build all PromptBuilders on a background thread (pure CPU, ~1 ms/page).
        // Bookmark offsets include each chunk's global position in the full text
        // so HandleBookmark can extract words from the original string.
        var builders = await Task.Run(() =>
        {
            var list = new List<PromptBuilder>(chunks.Count);
            foreach (var (chunkText, offset) in chunks)
                list.Add(BuildPrompt(chunkText, globalOffset: offset).builder);
            return list;
        }, ct).ConfigureAwait(true);

        ct.ThrowIfCancellationRequested();
        _currentFullText = text;
        await RunChunkPipeline(builders, text, ct).ConfigureAwait(false);
    }

    public async Task SpeakStyledAsync(string fullText,
                                        IReadOnlyList<StyledTextBlock> styledBlocks,
                                        CancellationToken ct = default)
    {
        Stop();
        if (string.IsNullOrEmpty(fullText)) return;

        // If no blocks carry any override, fall back to plain SpeakAsync —
        // zero overhead for documents without configured element styles.
        if (styledBlocks.Count == 0 || styledBlocks.All(b => b.VoiceOverride is null && b.SapiRate is null && b.PanOverride is null && b.EffectsOverride is null))
        {
            await SpeakAsync(fullText, ct).ConfigureAwait(false);
            return;
        }

        // Split at every block boundary so each chunk lies within one styled block.
        var extraBreaks = styledBlocks.Select(b => b.StartOffset)
                                      .Concat(styledBlocks.Select(b => b.EndOffset));
        var chunks = SplitIntoChunks(fullText, ChunkGranularity, extraBreaks);
        if (chunks.Count == 0) return;

        // Pre-sort blocks once for efficient range lookup.
        var sortedBlocks = styledBlocks.OrderBy(b => b.StartOffset).ToList();

        var builders = new List<PromptBuilder>(chunks.Count);
        var blockAudio = new List<(float? pan, VoiceEffectSettings? effects)>(chunks.Count);
        await Task.Run(() =>
        {
            foreach (var (chunkText, offset) in chunks)
            {
                // Find the styled block that contains this chunk's start offset.
                StyledTextBlock? blk = null;
                foreach (var b in sortedBlocks)
                {
                    if (offset >= b.StartOffset && offset < b.EndOffset) { blk = b; break; }
                }
                builders.Add(BuildPrompt(chunkText,
                                     globalOffset: offset,
                                     voiceOverride: blk?.VoiceOverride,
                                     sapiRate:      blk?.SapiRate).builder);
                blockAudio.Add((blk?.PanOverride, blk?.EffectsOverride));
            }
        }, ct).ConfigureAwait(true);

        ct.ThrowIfCancellationRequested();
        _currentFullText = fullText;
        await RunChunkPipeline(builders, fullText, ct, blockAudio).ConfigureAwait(false);
    }

    // ── Shared pipeline ───────────────────────────────────────────────────────

    // A chunk's WAV header is always the standard 44-byte PCM RIFF header
    // System.Speech.Synthesis produces (confirmed against this codebase's
    // own Sapi5Renderer, which trusts the same assumption for offline
    // export) -- byte rate lives at a fixed offset, letting bookmark byte
    // positions convert to real playback-time timestamps without a full
    // WAV parser.
    private const int WavHeaderBytes = 44;

    /// <summary>Synthesizes one chunk into its own WAV buffer via
    /// SetOutputToWaveStream (same technique Sapi5Renderer already uses
    /// for offline export) instead of playing it directly, capturing each
    /// bookmark's byte position in the stream as it fires. Must be called
    /// from this engine's own STA thread -- SpeechSynthesizer is COM-STA-
    /// bound (see this file's own top-of-file doc comment) -- but does
    /// NOT block that thread: SpeakAsync itself is non-blocking, so the
    /// caller can overlap this with awaiting a PREVIOUS chunk's real
    /// playback via AudioOutputManager.</summary>
    private Task<(MemoryStream wav, List<(long bytePos, string mark)> marks)> SynthesizeChunkAsync(
        PromptBuilder builder, CancellationToken ct)
    {
        var wav = new MemoryStream();
        var marks = new List<(long, string)>();
        var tcs = new TaskCompletionSource<(MemoryStream, List<(long, string)>)>(
            TaskCreationOptions.RunContinuationsAsynchronously);

        EventHandler<BookmarkReachedEventArgs>? bm = null;
        EventHandler<SpeakCompletedEventArgs>?  done = null;

        bm = (_, e) => marks.Add((wav.Position, e.Bookmark));
        done = (_, args) =>
        {
            _synth.BookmarkReached -= bm;
            _synth.SpeakCompleted  -= done;
            try { _synth.SetOutputToNull(); } catch { } // finalizes the WAV header
            if (args.Cancelled || ct.IsCancellationRequested) tcs.TrySetCanceled();
            else tcs.TrySetResult((wav, marks));
        };

        _synth.BookmarkReached += bm;
        _synth.SpeakCompleted  += done;
        try
        {
            _synth.SetOutputToWaveStream(wav);
            _synth.SpeakAsync(builder);
        }
        catch (Exception ex)
        {
            _synth.BookmarkReached -= bm;
            _synth.SpeakCompleted  -= done;
            tcs.TrySetException(ex);
        }
        return tcs.Task;
    }

    /// <summary>Converts one chunk's captured (byte offset, mark) pairs
    /// into real playback-time timestamps (offset from this chunk's start)
    /// using the WAV's own byte rate, and queues them for the poll timer.
    /// Returns the chunk's total audio duration so the caller can advance
    /// <see cref="_cumulativePlaybackTime"/> for the next chunk.</summary>
    private TimeSpan EnqueueBookmarkTimings(byte[] wavBytes, List<(long bytePos, string mark)> marks,
                                             TimeSpan chunkStartTime)
    {
        if (wavBytes.Length < WavHeaderBytes) return TimeSpan.Zero;
        int byteRate = BitConverter.ToInt32(wavBytes, 28);
        if (byteRate <= 0) return TimeSpan.Zero;

        foreach (var (bytePos, mark) in marks)
        {
            long audioBytes = Math.Max(0, bytePos - WavHeaderBytes);
            var t = chunkStartTime + TimeSpan.FromSeconds(audioBytes / (double)byteRate);
            _pendingBookmarks.Add((t, mark));
        }
        _pendingBookmarks.Sort((a, b) => a.time.CompareTo(b.time));

        long dataBytes = Math.Max(0, wavBytes.Length - WavHeaderBytes);
        return TimeSpan.FromSeconds(dataBytes / (double)byteRate);
    }

    /// <summary>Runs the chunk pipeline: synthesizes each chunk into its own
    /// WAV buffer, then plays it through AudioOutputManager, overlapping
    /// the NEXT chunk's synthesis with the CURRENT chunk's playback (the
    /// same low-latency intent the original device-direct pipeline had) --
    /// achieved here purely via sequential async/await on this single STA
    /// thread rather than a background producer thread, since
    /// SpeechSynthesizer cannot be called off its owning STA thread.</summary>
    private async Task RunChunkPipeline(List<PromptBuilder> builders, string fullText,
                                         CancellationToken ct,
                                         IReadOnlyList<(float? pan, VoiceEffectSettings? effects)>? blockAudio = null)
    {
        int total = builders.Count;
        if (total == 0) return;

        _uiContext = SynchronizationContext.Current;
        _pipelineCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var pct = _pipelineCts.Token;
        using var reg = pct.Register(() =>
        {
            try { _synth.SpeakAsyncCancelAll(); } catch { }
            try { _audioOut.Stop(); } catch { }
        });

        try { await _synthLock.WaitAsync(pct).ConfigureAwait(true); }
        catch (OperationCanceledException) { return; }

        // Declared outside the try so the finally block below can see
        // whatever chunk synthesis was still in flight (kicked off ahead
        // to overlap with the previous chunk's playback) when a Stop()
        // interrupted the loop.
        Task<(MemoryStream wav, List<(long bytePos, string mark)> marks)>? nextSynthTask = null;
        try
        {
            _speaking = true;
            _cumulativePlaybackTime = TimeSpan.Zero;
            lock (_pendingBookmarks) { _pendingBookmarks.Clear(); }
            _lastBookmarkIdx = 0;

            nextSynthTask = SynthesizeChunkAsync(builders[0], pct);

            for (int i = 0; i < total; i++)
            {
                pct.ThrowIfCancellationRequested();
                var (wav, marks) = await nextSynthTask.ConfigureAwait(true);

                // Start synthesizing the NEXT chunk now, before awaiting
                // THIS chunk's playback below -- SpeakAsync doesn't block,
                // so this genuinely overlaps synthesis with playback.
                nextSynthTask = (i + 1 < total)
                    ? SynthesizeChunkAsync(builders[i + 1], pct)
                    : null;

                var wavBytes = wav.ToArray();
                var chunkDuration = EnqueueBookmarkTimings(wavBytes, marks, _cumulativePlaybackTime);

                // Per-block pan/effects override (element speech styles) --
                // applied right before this chunk plays, reverted to the
                // profile default once the loop/finally below finishes.
                if (blockAudio is not null && i < blockAudio.Count)
                {
                    _audioOut.SetPan(blockAudio[i].pan ?? _pan);
                    _audioOut.SetEffects(blockAudio[i].effects ?? _effects);
                }

                wav.Position = 0;
                StartTimer();
                try { await _audioOut.PlayWavAsync(wav, pct).ConfigureAwait(true); }
                finally { StopTimer(); wav.Dispose(); }

                _cumulativePlaybackTime += chunkDuration;
            }
        }
        catch (OperationCanceledException) { /* stopped by user */ }
        finally
        {
            if (blockAudio is not null) { _audioOut.SetPan(_pan); _audioOut.SetEffects(_effects); }
            // Real bug fixed here (found via a second real repro: Stop then
            // Play reliably spoke exactly one word until pressed again).
            // If the loop above exits via cancellation, whatever chunk was
            // synthesizing ahead of time (nextSynthTask) is left orphaned
            // but still ACTIVE -- its BookmarkReached/SpeakCompleted
            // handlers are still attached to the shared _synth object, and
            // its eventual (possibly delayed) completion calls
            // _synth.SetOutputToNull(), which finalizes whatever output
            // stream _synth currently has -- including a BRAND NEW
            // pipeline's first chunk, if that new pipeline managed to
            // start (acquire _synthLock) before this orphaned task's
            // handlers ever fired. That race is exactly what cut the new
            // pipeline's first chunk short at one word. Awaiting the
            // orphan here, before releasing the lock, guarantees its
            // handlers have fully detached from _synth first -- the same
            // fix Supertonic/Kokoro/PiperEngine already apply to the
            // identical class of race in their own producer/consumer
            // pipelines.
            if (nextSynthTask is not null)
            {
                try
                {
                    var (orphanWav, _) = await nextSynthTask.ConfigureAwait(true);
                    orphanWav.Dispose();
                }
                catch { /* already handled/expected: cancellation or a failure that already surfaced */ }
            }
            _synthLock.Release();
            _speaking = false;
            SpeakCompleted?.Invoke();
        }
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        _pipelineCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var pct = _pipelineCts.Token;
        using var reg = pct.Register(() =>
        {
            try { _synth.SpeakAsyncCancelAll(); } catch { }
            try { _audioOut.Stop(); } catch { }
        });

        try { await _synthLock.WaitAsync(pct).ConfigureAwait(true); }
        catch (OperationCanceledException) { return; }

        try
        {
            _speaking = true;
            var wav = new MemoryStream();
            var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);

            EventHandler<SpeakCompletedEventArgs>? done = null;
            done = (_, args) =>
            {
                _synth.SpeakCompleted -= done;
                try { _synth.SetOutputToNull(); } catch { }
                if (args.Cancelled || pct.IsCancellationRequested) tcs.TrySetCanceled();
                else tcs.TrySetResult(true);
            };
            _synth.SpeakCompleted += done;
            try
            {
                _synth.SetOutputToWaveStream(wav);
                _synth.SpeakSsmlAsync(ssml);
            }
            catch (Exception ex) { _synth.SpeakCompleted -= done; tcs.TrySetException(ex); }

            await tcs.Task.ConfigureAwait(true);
            wav.Position = 0;
            await _audioOut.PlayWavAsync(wav, pct).ConfigureAwait(true);
        }
        catch (OperationCanceledException) { /* stopped by user */ }
        finally
        {
            _synthLock.Release();
            _speaking = false;
            SpeakCompleted?.Invoke();
        }
    }

    public void Stop()
    {
        try { _pipelineCts?.Cancel(); } catch { }
        try { _synth.SpeakAsyncCancelAll(); } catch { }
        try { _audioOut.Stop(); } catch { }
        StopTimer();
        _speaking = false;
    }

    public void Pause()  => _audioOut.Pause();
    public void Resume() => _audioOut.Resume();

    public void SetOutputDevice(string? deviceId) => _audioOut.SetOutputDevice(deviceId);
    public void SetPan(float pan) { _pan = pan; _audioOut.SetPan(pan); }
    public void SetEffects(VoiceEffectSettings? effects) { _effects = effects; _audioOut.SetEffects(effects); }

    public void Dispose()
    {
        Stop();
        _synthLock.Dispose();
        _audioOut.Dispose();
        _synth.Dispose();
    }

    /// <summary>Real, previously-confirmed bug (now superseded by this
    /// engine no longer letting _synth talk to hardware directly at all --
    /// see this class's own architecture comment): audible playback state
    /// now lives entirely in AudioOutputManager, not on _synth, so there is
    /// no more SAPI Paused-state/stale-generation ambiguity for
    /// RobustSpeechStopper to trip over.</summary>
    public bool IsSpeaking => _speaking || _audioOut.IsPlaying;

    public void Reset()
    {
        Interlocked.Increment(ref _generation);
        try { _pipelineCts?.Cancel(); } catch { }
        try { _synth.SpeakAsyncCancelAll(); } catch { }
        try { _synth.Dispose(); } catch { }
        _synth = new SpeechSynthesizer();
        try
        {
            if (_lastVoice is not null) _synth.SelectVoice(_lastVoice);
            _synth.Rate   = _lastRate;
            _synth.Volume = _lastVolume;
        }
        catch { }
        try { _audioOut.Stop(); } catch { }
        StopTimer();
        _speaking = false;
    }

    // ── Word-boundary poll timer (bookmarks were captured during synthesis
    // at real WAV byte offsets, now re-fired at the corresponding real
    // playback-time timestamp — same pattern as Supertonic/Kokoro/Piper's
    // own poll timers, just driven by exact SAPI bookmark data instead of
    // estimated char-rate timing). ─────────────────────────────────────────

    private void StartTimer()
        => _pollTimer = new System.Threading.Timer(PollTick, null,
            TimeSpan.FromMilliseconds(50), TimeSpan.FromMilliseconds(50));

    private void StopTimer() { _pollTimer?.Dispose(); _pollTimer = null; }

    private void PollTick(object? _)
    {
        if (!_speaking) return;
        try
        {
            var pos = _cumulativePlaybackTime + TimeSpan.FromSeconds(_audioOut.CurrentPlaybackPositionSeconds);
            var text = _currentFullText;
            lock (_pendingBookmarks)
            {
                while (_lastBookmarkIdx < _pendingBookmarks.Count
                       && _pendingBookmarks[_lastBookmarkIdx].time <= pos)
                {
                    var mark = _pendingBookmarks[_lastBookmarkIdx].mark;
                    FireOnUiThread(() => HandleBookmark(mark, text ?? string.Empty));
                    _lastBookmarkIdx++;
                }
            }
        }
        catch { /* playback can be invalid during stop */ }
    }

    private void FireOnUiThread(Action action)
    {
        var ctx = _uiContext;
        if (ctx is null) { action(); return; }
        ctx.Post(_ => action(), null);
    }

    // ── Text chunking ─────────────────────────────────────────────────────────

    // Split text into chunks for low-latency streaming.
    // granularity controls which natural break points are used as chunk boundaries.
    // extraBreaks adds mandatory split positions (e.g. block boundaries for styled
    // speech) so each chunk stays within one styled region.
    // Returns (chunkText, globalOffset) — offset is the char position within the
    // original string so word-highlight bookmarks resolve correctly.
    private static List<(string Text, int Offset)> SplitIntoChunks(
        string text,
        SpeechChunkGranularity granularity = SpeechChunkGranularity.Sentence,
        IEnumerable<int>? extraBreaks = null)
    {
        var result = new List<(string, int)>();
        if (string.IsNullOrEmpty(text)) return result;

        // ── Fine-grained fast paths ───────────────────────────────────────────

        if (granularity == SpeechChunkGranularity.Character)
        {
            for (int ci = 0; ci < text.Length; ci++)
                if (!char.IsWhiteSpace(text[ci]))
                    result.Add((text[ci].ToString(), ci));
            return result;
        }

        if (granularity == SpeechChunkGranularity.Word)
        {
            foreach (Match m in _wordRe.Matches(text))
                result.Add((m.Value, m.Index));
            return result;
        }

        // ── Break-point collection ────────────────────────────────────────────

        var breaks = new SortedSet<int> { 0 };

        if (granularity == SpeechChunkGranularity.Line)
        {
            for (int ci = 0; ci < text.Length; ci++)
                if (text[ci] == '\n') breaks.Add(ci + 1);
        }
        else if (granularity <= SpeechChunkGranularity.Sentence)
        {
            // Sentence and below: split at sentence endings.
            foreach (Match m in _sentenceEndRe.Matches(text))
                breaks.Add(m.Index + m.Length);
        }

        // Paragraph breaks always apply at Sentence granularity and coarser.
        if (granularity >= SpeechChunkGranularity.Sentence)
        {
            foreach (Match m in _paraRe.Matches(text))
                breaks.Add(m.Index + m.Length);
        }

        // Page / Section: also split at form-feed page breaks (\f).
        if (granularity >= SpeechChunkGranularity.Page)
        {
            for (int ci = 0; ci < text.Length; ci++)
                if (text[ci] == '\f') breaks.Add(ci + 1);
        }

        if (extraBreaks is not null)
            foreach (var b in extraBreaks)
                if (b > 0 && b < text.Length) breaks.Add(b);
        breaks.Add(text.Length);

        // ── Chunk cap (scales with granularity to limit neural-voice latency) ──

        int maxLen = granularity switch
        {
            SpeechChunkGranularity.Line      => 300,
            SpeechChunkGranularity.Sentence  => 400,
            SpeechChunkGranularity.Paragraph => 1500,
            SpeechChunkGranularity.Page      => 8000,
            SpeechChunkGranularity.Section   => 8000,
            _                                => 400,
        };

        var pts = breaks.ToList();
        for (int i = 0; i < pts.Count - 1; i++)
        {
            int start = pts[i];
            int end   = pts[i + 1];
            string raw = text[start..end].TrimEnd();
            if (string.IsNullOrWhiteSpace(raw)) continue;

            if (raw.Length <= maxLen)
            {
                result.Add((raw, start));
            }
            else
            {
                // Oversized segment: split at last comma / semicolon / space before cap.
                int sub = 0;
                while (sub < raw.Length)
                {
                    int take = Math.Min(maxLen, raw.Length - sub);
                    if (sub + take < raw.Length)
                    {
                        int split = raw.LastIndexOfAny(new[] { ',', ';', ' ' },
                                                        sub + take - 1, take);
                        if (split > sub) take = split - sub + 1;
                    }
                    string piece = raw.Substring(sub, take).Trim();
                    if (!string.IsNullOrWhiteSpace(piece))
                        result.Add((piece, start + sub));
                    sub += take;
                }
            }
        }

        return result;
    }

    // ── PromptBuilder construction ────────────────────────────────────────────

    // Build a PromptBuilder that injects word and sentence boundary bookmarks.
    // globalOffset shifts all bookmark positions to match the chunk's position
    // in the original full text, so HandleBookmark can extract the correct word.
    //
    // voiceOverride: if non-null, wrap entire chunk in StartVoice/EndVoice.
    // sapiRate:      if non-null, wrap entire chunk in StartStyle/EndStyle with
    //                the nearest SpokenRate value.
    private static (PromptBuilder builder,
                    List<(int offset, int len, string word)> words,
                    List<(int offset, int len)> sentences)
        BuildPrompt(string text, int globalOffset = 0,
                    string? voiceOverride = null, int? sapiRate = null)
    {
        var builder = new PromptBuilder();

        // Open voice / rate scope BEFORE any bookmarks or text.
        bool hasVoice = !string.IsNullOrEmpty(voiceOverride);
        bool hasStyle = sapiRate.HasValue;
        if (hasVoice)
        {
            try { builder.StartVoice(voiceOverride!); }
            catch { hasVoice = false; }   // ignore invalid voice names gracefully
        }
        if (hasStyle)
        {
            var promptRate = sapiRate!.Value switch
            {
                >= 5  => PromptRate.ExtraFast,
                >= 2  => PromptRate.Fast,
                <= -5 => PromptRate.ExtraSlow,
                <= -2 => PromptRate.Slow,
                _     => PromptRate.Medium,
            };
            builder.StartStyle(new PromptStyle(promptRate));
        }

        // Identify sentence ranges within this chunk.
        var sentenceStarts = new List<int> { 0 };
        foreach (Match m in _sentenceEndRe.Matches(text))
            sentenceStarts.Add(m.Index + m.Length);

        var sentenceRanges = new List<(int start, int len)>();
        for (int si = 0; si < sentenceStarts.Count; si++)
        {
            int start = sentenceStarts[si];
            int end   = si + 1 < sentenceStarts.Count ? sentenceStarts[si + 1] : text.Length;
            if (start < end)
                sentenceRanges.Add((start, end - start));
        }

        // Flatten sentence-boundary and word events, sorted by text position.
        var events = new List<(int pos, bool isWord, int sentIdx, Match? match)>();
        for (int si = 0; si < sentenceRanges.Count; si++)
            events.Add((sentenceRanges[si].start, false, si, null));
        foreach (Match m in _wordRe.Matches(text))
            events.Add((m.Index, true, -1, m));
        events.Sort((a, b) => a.pos == b.pos
            ? (a.isWord ? 1 : -1)   // sentence bookmark before word at same position
            : a.pos.CompareTo(b.pos));

        var wordList = new List<(int offset, int len, string word)>();
        int textPos  = 0;

        foreach (var ev in events)
        {
            if (!ev.isWord)
            {
                if (ev.pos > textPos)
                {
                    builder.AppendText(text[textPos..ev.pos]);
                    textPos = ev.pos;
                }
                var sr = sentenceRanges[ev.sentIdx];
                // Bookmark offsets are global (chunk-local position + globalOffset).
                builder.AppendBookmark(
                    $"sb_{sr.start + globalOffset}_{ev.sentIdx}_{sr.len}");
            }
            else
            {
                var m = ev.match!;
                if (m.Index > textPos)
                {
                    builder.AppendText(text[textPos..m.Index]);
                    textPos = m.Index;
                }
                builder.AppendBookmark($"wb_{m.Index + globalOffset}_{m.Length}");
                builder.AppendText(m.Value);
                wordList.Add((m.Index + globalOffset, m.Length, m.Value));
                textPos = m.Index + m.Length;
            }
        }

        if (textPos < text.Length)
            builder.AppendText(text[textPos..]);

        // Close voice / rate scopes opened at the top.
        // EndStyle/EndVoice must be called in reverse order.
        if (hasStyle) builder.EndStyle();
        if (hasVoice) builder.EndVoice();

        return (builder, wordList, sentenceRanges);
    }

    // ── Bookmark dispatch ─────────────────────────────────────────────────────

    private void HandleBookmark(string mark, string text)
    {
        if (mark.StartsWith("wb_", StringComparison.Ordinal))
        {
            var p = mark.Split('_');
            if (p.Length == 3
                && int.TryParse(p[1], out var offset)
                && int.TryParse(p[2], out var len))
            {
                var word = offset >= 0 && offset + len <= text.Length
                    ? text.Substring(offset, len) : string.Empty;
                WordBoundary?.Invoke(offset, len, word);
            }
        }
        else if (mark.StartsWith("sb_", StringComparison.Ordinal))
        {
            var p = mark.Split('_');
            if (p.Length == 4
                && int.TryParse(p[1], out var offset)
                && int.TryParse(p[2], out int _sentIdx)
                && int.TryParse(p[3], out var len))
                SentenceBoundary?.Invoke(offset, len);
        }
        else
        {
            BookmarkReached?.Invoke(mark);
        }
    }
}

// WinRtEngine -> WinRtEngine.cs (real implementation using Windows.Media.SpeechSynthesis)

// -------------------------------------------------------------------------
// Speech manager — selects engine and provides a unified interface
// -------------------------------------------------------------------------
public sealed class SpeechManager : IDisposable
{
    private ISpeechEngine _active;
    private readonly Sapi5Engine _sapi5 = new();

    // WinRtEngine creates a MediaPlayer + WinRT SpeechSynthesizer which require
    // ASTA context.  Instantiate lazily so a failure here never crashes the app.
    private WinRtEngine? _winrt;
    private bool         _winrtTried;

    // SupertonicEngine loads heavy ONNX models; lazy-init so startup is fast.
    private SupertonicEngine? _supertonic;
    private bool              _supersonicTried;
    private KokoroEngine?     _kokoro;
    private bool              _kokoroTried;
    private PiperEngineType? _piper;
    private bool               _piperTried;

    private WinRtEngine? WinRt
    {
        get
        {
            if (_winrtTried) return _winrt;
            _winrtTried = true;
            try { _winrt = new WinRtEngine(); }
            catch (Exception ex)
            {
                // Previously swallowed with no logging at all — a user report
                // of "didn't start speaking, worked after restart" left no
                // trace of why WinRT init failed on that first attempt (most
                // likely a timing/ASTA-context race during app startup). Now
                // at least the real exception lands in the log for next time.
                _winrt = null;
                AppLogger.Warn("Speech", ex,
                    "WinRT engine initialization failed — falling back to SAPI5 for this " +
                    "session: {0}", ex.Message);
            }
            return _winrt;
        }
    }

    private SupertonicEngine? Supertonic
    {
        get
        {
            if (_supersonicTried) return _supertonic;
            _supersonicTried = true;
            try { _supertonic = new SupertonicEngine(); }
            catch { _supertonic = null; }
            return _supertonic;
        }
    }

    private KokoroEngine? Kokoro
    {
        get
        {
            if (_kokoroTried) return _kokoro;
            _kokoroTried = true;
            try { _kokoro = new KokoroEngine(); }
            catch { _kokoro = null; }
            return _kokoro;
        }
    }

    private PiperEngineType? Piper
    {
        get
        {
            if (_piperTried) return _piper;
            _piperTried = true;
            try { _piper = new PiperEngineType(); }
            catch { _piper = null; }
            return _piper;
        }
    }

    public SpeechManager() => _active = _sapi5;

    // ── Engine events forwarded from whichever engine is active ──────────────

    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>?         SentenceBoundary;
    public event Action<string>?           BookmarkReached;
    public event Action?                   SpeakCompleted;

    public void UseEngine(string name)
    {
        DetachEvents(_active);

        _active = name.ToLowerInvariant() switch
        {
            "winrt"      when WinRt?.Available      == true => WinRt,
            "supertonic" when Supertonic?.Available  == true => Supertonic,
            "kokoro"     when Kokoro?.Available      == true => Kokoro,
            "piper"      when Piper?.Available       == true => Piper,
            _                                                 => _sapi5,
        };

        AttachEvents(_active);

        // Eagerly load Supertonic/Kokoro/Piper's ONNX models on a background
        // thread so the first F5 / Read All doesn't stall for several seconds.
        if (_active is SupertonicEngine st)
            _ = st.PreloadAsync();
        if (_active is KokoroEngine ko)
            _ = ko.PreloadAsync();
        if (_active is PiperEngineType pi)
            _ = pi.PreloadAsync();
    }

    private void AttachEvents(ISpeechEngine eng)
    {
        eng.WordBoundary     += OnWordBoundary;
        eng.SentenceBoundary += OnSentenceBoundary;
        eng.BookmarkReached  += OnBookmarkReached;
        eng.SpeakCompleted   += OnSpeakCompleted;
    }

    private void DetachEvents(ISpeechEngine eng)
    {
        eng.WordBoundary     -= OnWordBoundary;
        eng.SentenceBoundary -= OnSentenceBoundary;
        eng.BookmarkReached  -= OnBookmarkReached;
        eng.SpeakCompleted   -= OnSpeakCompleted;
    }

    private void OnWordBoundary(int o, int l, string w) => WordBoundary?.Invoke(o, l, w);
    private void OnSentenceBoundary(int o, int l)       => SentenceBoundary?.Invoke(o, l);
    private void OnBookmarkReached(string m)             => BookmarkReached?.Invoke(m);
    private void OnSpeakCompleted()                      => SpeakCompleted?.Invoke();

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        var all = new List<VoiceInfo>();
        try { all.AddRange(_sapi5.GetVoices()); }
        catch { }
        try { if (WinRt?.Available       == true) all.AddRange(WinRt.GetVoices()); }
        catch { }
        try { if (Supertonic?.Available == true) all.AddRange(Supertonic.GetVoices()); }
        catch { }
        try { if (Kokoro?.Available == true) all.AddRange(Kokoro.GetVoices()); }
        catch { }
        try { if (Piper?.Available == true) all.AddRange(Piper.GetVoices()); }
        catch { }
        return all.AsReadOnly();
    }

    /// <summary>
    /// Gets or sets the chunk granularity used by the SAPI 5 engine pipeline.
    /// Setting this also propagates to the WinRT engine (advisory — WinRT
    /// currently synthesizes the full text as one stream).
    /// </summary>
    public SpeechChunkGranularity ChunkGranularity
    {
        get => _sapi5.ChunkGranularity;
        set
        {
            _sapi5.ChunkGranularity = value;
            if (_winrt       is not null) _winrt.ChunkGranularity       = value;
            if (_supertonic  is not null) _supertonic.ChunkGranularity  = value;
            if (_kokoro      is not null) _kokoro.ChunkGranularity      = value;
            if (_piper       is not null) _piper.ChunkGranularity       = value;
        }
    }

    public void SetVoice(string name)  => _active.SetVoice(name);

    /// <summary>Selects the audio output device for the active engine. See
    /// <see cref="AudioOutputManager"/> for the real, per-engine device-
    /// selection mechanism (SAPI5 included, via captured-audio redirect).
    /// Like SetVoice/SetRate/SetVolume, this only applies to the currently
    /// active engine -- callers that switch engines (UseEngine) must
    /// re-apply it afterward, same as the existing voice/rate/volume
    /// pattern.</summary>
    public void SetOutputDevice(string? deviceId) => _active.SetOutputDevice(deviceId);

    /// <summary>Sets stereo pan (-1..0..+1) for the active engine.</summary>
    public void SetPan(float pan) => _active.SetPan(pan);

    /// <summary>Sets the default-voice reverb/echo/compression chain for the
    /// active engine. Null (or an all-disabled instance) means no effects.</summary>
    public void SetEffects(VoiceEffectSettings? effects) => _active.SetEffects(effects);

    /// <summary>Enumerates available audio output devices for the Output
    /// Device picker in Speech Settings / Preferences. Device enumeration
    /// itself doesn't depend on which engine is active -- all engines share
    /// the same underlying AudioOutputManager device list.</summary>
    public IReadOnlyList<AudioDeviceInfo> EnumerateOutputDevices()
        => new AudioOutputManager().EnumerateDevices();

    /// <summary>Sets speaking rate on the SAPI scale (−10 to +10, 0 = normal).
    /// Underlying engines map this to their native ranges (Sapi5 uses it
    /// directly; WinRT → 0.5–4.0 SpeakingRate; Supertonic → 0.5–3.0 speed).</summary>
    public void SetRate(int sapiRate) => _active.SetRate(sapiRate);
    public void SetVolume(int pct)    => _active.SetVolume(pct);

    /// <summary>Legacy alias for <see cref="SetRate(int)"/> — both now take
    /// SAPI scale (−10 to +10). Retained for source compatibility with code
    /// that called SetSapiRate when SetRate used to take WPM.</summary>
    public void SetSapiRate(int rate) => _active.SetRate(rate);

    public Task SpeakAsync(string text,     CancellationToken ct = default) => _active.SpeakAsync(text, ct);
    public Task SpeakStyledAsync(string fullText, IReadOnlyList<StyledTextBlock> blocks,
                                  CancellationToken ct = default)
        => _active.SpeakStyledAsync(fullText, blocks, ct);
    public Task SpeakSsmlAsync(string ssml,  CancellationToken ct = default) => _active.SpeakSsmlAsync(ssml, ct);
    public void Stop()   => _active.Stop();
    public void Pause()  => _active.Pause();
    public void Resume() => _active.Resume();

    public bool IsSpeaking => _active.IsSpeaking;
    public void Reset()    => _active.Reset();
    public ISpeechEngine ActiveEngine => _active;

    public void Dispose()
    {
        DetachEvents(_active);
        _sapi5.Dispose();
        _winrt?.Dispose();
        _supertonic?.Dispose();
        _kokoro?.Dispose();
        _piper?.Dispose();
    }
}
