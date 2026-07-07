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
        if (styledBlocks.Count == 0 || styledBlocks.All(b => b.VoiceOverride is null && b.SapiRate is null))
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

        var builders = await Task.Run(() =>
        {
            var list = new List<PromptBuilder>(chunks.Count);
            foreach (var (chunkText, offset) in chunks)
            {
                // Find the styled block that contains this chunk's start offset.
                StyledTextBlock? blk = null;
                foreach (var b in sortedBlocks)
                {
                    if (offset >= b.StartOffset && offset < b.EndOffset) { blk = b; break; }
                }
                list.Add(BuildPrompt(chunkText,
                                     globalOffset: offset,
                                     voiceOverride: blk?.VoiceOverride,
                                     sapiRate:      blk?.SapiRate).builder);
            }
            return list;
        }, ct).ConfigureAwait(true);

        ct.ThrowIfCancellationRequested();
        await RunChunkPipeline(builders, fullText, ct).ConfigureAwait(false);
    }

    // ── Shared pipeline ───────────────────────────────────────────────────────

    // SpeakCompleted fires for EACH _synth.SpeakAsync call.  On each event
    // we queue the next sentence; SAPI5 plays them back-to-back, no gap.
    private Task RunChunkPipeline(List<PromptBuilder> builders, string fullText,
                                   CancellationToken ct)
    {
        int  total     = builders.Count;
        int  nextQueue = 0;
        int  doneCount = 0;
        // Snapshot the engine generation BEFORE attaching handlers. If Reset()
        // bumps the generation mid-flight, the handlers below detach themselves
        // from a stale synth (the one we attached to) and bail rather than
        // touching the new synth that's already running a different pipeline.
        int  myGen     = _generation;
        var  attachedSynth = _synth;
        var  tcs       = new TaskCompletionSource<bool>(
                             TaskCreationOptions.RunContinuationsAsynchronously);

        EventHandler<BookmarkReachedEventArgs>? bmHandler   = null;
        EventHandler<SpeakCompletedEventArgs>?  doneHandler = null;

        bmHandler = (_, e) =>
        {
            if (_generation != myGen) return;          // synth has been Reset() under us
            HandleBookmark(e.Bookmark, fullText);
        };

        // SpeakCompleted fires on the UI thread (SAPI5 _asyncWorkerUI captured
        // the UI SyncContext at construction time) — calling _synth here is safe.
        doneHandler = (_, args) =>
        {
            doneCount++;
            // If Reset() ran while this pipeline was active, the original synth
            // is already disposed. Don't touch _synth (it's the new one); just
            // signal completion and let the next pipeline take over cleanly.
            if (_generation != myGen)
            {
                try { attachedSynth.BookmarkReached -= bmHandler; } catch { }
                try { attachedSynth.SpeakCompleted  -= doneHandler; } catch { }
                tcs.TrySetCanceled();
                return;
            }
            if (args.Cancelled || ct.IsCancellationRequested)
            {
                _synth.BookmarkReached -= bmHandler;
                _synth.SpeakCompleted  -= doneHandler;
                SpeakCompleted?.Invoke();
                tcs.TrySetCanceled();
                return;
            }
            if (nextQueue < total)
                _synth.SpeakAsync(builders[nextQueue++]);
            if (doneCount >= total)
            {
                _synth.BookmarkReached -= bmHandler;
                _synth.SpeakCompleted  -= doneHandler;
                SpeakCompleted?.Invoke();
                tcs.TrySetResult(true);
            }
        };

        _synth.BookmarkReached += bmHandler;
        _synth.SpeakCompleted  += doneHandler;
        ct.Register(() => _synth.SpeakAsyncCancelAll());

        int seed = Math.Min(2, total);
        for (int i = 0; i < seed; i++)
            _synth.SpeakAsync(builders[nextQueue++]);

        return tcs.Task;
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);

        EventHandler<SpeakCompletedEventArgs>? done = null;
        done = (_, args) =>
        {
            _synth.SpeakCompleted -= done;
            SpeakCompleted?.Invoke();
            if (args.Cancelled) tcs.TrySetCanceled();
            else                tcs.TrySetResult(true);
        };
        _synth.SpeakCompleted += done;
        ct.Register(() => _synth.SpeakAsyncCancelAll());

        try { _synth.SpeakSsmlAsync(ssml); }
        catch (Exception ex) { _synth.SpeakCompleted -= done; tcs.TrySetException(ex); }

        await tcs.Task.ConfigureAwait(false);
    }

    public void Stop()   => _synth.SpeakAsyncCancelAll();
    public void Pause()  => _synth.Pause();
    public void Resume() => _synth.Resume();
    public void Dispose() => _synth.Dispose();

    public bool IsSpeaking => _synth.State == SynthesizerState.Speaking;

    public void Reset()
    {
        Interlocked.Increment(ref _generation);
        try { _synth.SpeakAsyncCancelAll(); } catch { }
        try { _synth.Dispose(); } catch { }
        _synth = new SpeechSynthesizer();
        _synth.SetOutputToDefaultAudioDevice();
        try
        {
            if (_lastVoice is not null) _synth.SelectVoice(_lastVoice);
            _synth.Rate   = _lastRate;
            _synth.Volume = _lastVolume;
        }
        catch { }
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
