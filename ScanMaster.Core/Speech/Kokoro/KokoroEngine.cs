// Kokoro on-device neural TTS engine. Structure (chunked pipeline, WinRT
// MediaPlayer playback, word-boundary timing from actual synthesis
// duration) mirrors SupertonicEngine.cs — the same pattern already proven
// out in this codebase — swapping in Kokoro's G2P + ONNX call in place of
// Supertonic's own tokenizer/inference.

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Speech;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Storage.Streams;

namespace ScanMaster.Core.Speech.Kokoro;

public sealed class KokoroEngine : ISpeechEngine, IDisposable
{
    public static string ModelsRoot => Path.Combine(AppContext.BaseDirectory, "speech", "kokoro");
    private static string ModelPath  => Path.Combine(ModelsRoot, "kokoro-v1.0.onnx");
    private static string VoicesPath => Path.Combine(ModelsRoot, "voices-v1.0.bin");

    public static bool ModelsPresent() => File.Exists(ModelPath) && File.Exists(VoicesPath);

    private KokoroInference? _inference;
    private KokoroG2P? _g2p;
    private string _voiceName = "af_heart";
    private float _speed = 1.0f;
    private double _volume = 1.0;

    private readonly MediaPlayer _player = new();
    private SynchronizationContext? _uiContext;
    private volatile bool _speaking;
    private CancellationTokenSource? _pipelineCts;
    private readonly SemaphoreSlim _synthLock = new(1, 1);

    private Timer? _pollTimer;
    private List<(TimeSpan time, int offset, int len, string word)> _wordTimings = [];
    private int _lastWordIdx;
    private readonly List<ChunkTimingInfo> _chunkTimings = [];
    private TimeSpan _cumulativePlaybackTime;

    private static readonly Regex WordRe = new(@"\b\w[\w'']*\b", RegexOptions.Compiled | RegexOptions.CultureInvariant);
    private static readonly Regex SentenceEndRe = new(@"(?<=[.!?])\s+|(?<=[.!?])$", RegexOptions.Compiled);

    public string Name => "Kokoro";

    /// <summary>True when the ONNX model + voice pack (downloaded via the
    /// Plugin Manager, see AddonCatalog's "kokoro" entry) are present.</summary>
    public bool Available => ModelsPresent();

    public SpeechChunkGranularity ChunkGranularity { get; set; } = SpeechChunkGranularity.Sentence;

    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>? SentenceBoundary;
    public event Action<string>? BookmarkReached;
    public event Action? SpeakCompleted;

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        if (!ModelsPresent()) return Array.Empty<VoiceInfo>();
        try
        {
            EnsureLoaded();
            return _inference!.VoiceIds.OrderBy(v => v).Select(id =>
            {
                // Kokoro voice ids: af_/bf_ = adult female (US/GB), am_/bm_ = adult male.
                var gender = id.Length > 1 && id[1] == 'm' ? "Male" : "Female";
                var lang = id.StartsWith('b') ? "en-GB" : "en-US";
                return new VoiceInfo(id, lang, gender, "Kokoro");
            }).ToList().AsReadOnly();
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Kokoro", ex, "Failed to enumerate voices");
            return Array.Empty<VoiceInfo>();
        }
    }

    public void SetVoice(string name)
    {
        if (string.IsNullOrEmpty(name)) return;
        _voiceName = name.Split(' ')[0].Trim();
    }

    public void SetRate(int sapiRate)
    {
        // Same anchored piecewise scale as SupertonicEngine.SetRate.
        var clamped = Math.Clamp(sapiRate, -10, 10);
        _speed = (float)(clamped < 0 ? 1.0 + clamped * 0.05 : 1.0 + clamped * 0.10);
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _player.Volume = _volume;
    }

    public Task PreloadAsync()
    {
        if (_inference is not null) return Task.CompletedTask;
        return Task.Run(EnsureLoaded);
    }

    private void EnsureLoaded()
    {
        if (_inference is not null) return;
        if (!ModelsPresent())
            throw new InvalidOperationException(
                "Kokoro model files not found. Download them via Tools > Plugin Manager.");
        _inference = KokoroInference.Load(ModelPath, VoicesPath);
        _g2p = new KokoroG2P(new KokoroLexicon(KokoroLexiconData.LoadGold(), KokoroLexiconData.LoadSilver()));
    }

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();
        _uiContext = SynchronizationContext.Current;

        if (SpeechTagHelper.ContainsSapiTags(text))
            text = Regex.Replace(text, @"<[^>]+>", " ");
        text = text.Trim();
        if (string.IsNullOrWhiteSpace(text)) return;

        _cumulativePlaybackTime = TimeSpan.Zero;
        AppLogger.Debug("Kokoro", "SpeakAsync speed={0:F2} voice={1} textLen={2}", _speed, _voiceName, text.Length);

        var textChunks = SplitForPipeline(text);
        if (textChunks.Count == 0) return;

        _pipelineCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var pct = _pipelineCts.Token;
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
            int totalChunks = textChunks.Count;

            producerTask = Task.Run(() =>
            {
                EnsureLoaded();
                for (int i = 0; i < totalChunks; i++)
                {
                    pct.ThrowIfCancellationRequested();
                    var phonemes = _g2p!.Phonemize(textChunks[i].text);
                    var samples = _inference!.Synthesize(phonemes, _voiceName, _speed);
                    float dur = samples.Length / (float)KokoroInference.SampleRate;
                    UpdateChunkTimings(i, dur, textChunks);
                    wavQueue.Enqueue((samples, KokoroInference.SampleRate, i));
                }
            }, pct);

            _lastWordIdx = 0;
            int playedChunks = 0;
            while (playedChunks < totalChunks)
            {
                pct.ThrowIfCancellationRequested();
                (float[] wav, int sampleRate, int chunkIdx) item;
                while (!wavQueue.TryDequeue(out item))
                {
                    pct.ThrowIfCancellationRequested();
                    await Task.Delay(10, pct);
                }
                await PlayWavChunkAsync(item.wav, item.sampleRate, pct);
                if (item.chunkIdx < _chunkTimings.Count)
                    _cumulativePlaybackTime += TimeSpan.FromSeconds(_chunkTimings[item.chunkIdx].ActualDuration);
                playedChunks++;
            }
            await producerTask;
        }
        catch (OperationCanceledException) { }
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

    public async Task SpeakStyledAsync(string fullText, IReadOnlyList<StyledTextBlock> blocks, CancellationToken ct = default)
    {
        if (string.IsNullOrEmpty(fullText)) return;
        if (blocks.Count == 0 || blocks.All(b => b.VoiceOverride is null && b.SapiRate is null))
        {
            await SpeakAsync(fullText, ct).ConfigureAwait(false);
            return;
        }

        var defaultVoice = _voiceName;
        var defaultSpeed = _speed;
        var sorted = blocks.OrderBy(b => b.StartOffset).ToList();
        var segments = new List<(string text, string? voice, int? rate)>();
        int cursor = 0;
        foreach (var b in sorted)
        {
            int start = Math.Clamp(b.StartOffset, 0, fullText.Length);
            int end = Math.Clamp(b.EndOffset, 0, fullText.Length);
            if (start > cursor) segments.Add((fullText[cursor..start], null, null));
            if (end > start) segments.Add((fullText[start..end], b.VoiceOverride, b.SapiRate));
            cursor = Math.Max(cursor, end);
        }
        if (cursor < fullText.Length) segments.Add((fullText[cursor..], null, null));

        try
        {
            foreach (var seg in segments)
            {
                ct.ThrowIfCancellationRequested();
                if (seg.voice is not null) SetVoice(seg.voice);
                else if (_voiceName != defaultVoice) _voiceName = defaultVoice;
                SetRate(seg.rate ?? 0);
                await SpeakAsync(seg.text, ct).ConfigureAwait(false);
            }
        }
        finally
        {
            _voiceName = defaultVoice;
            _speed = defaultSpeed;
        }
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

    public void Pause() => _player.Pause();
    public void Resume() => _player.Play();

    public bool IsSpeaking => _speaking || _player.PlaybackSession?.PlaybackState == MediaPlaybackState.Playing;

    public void Reset()
    {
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
        _inference?.Dispose();
    }

    private List<(string text, int offset)> SplitForPipeline(string text)
    {
        var result = new List<(string, int)>();
        var breaks = new SortedSet<int> { 0 };
        for (int i = 0; i < text.Length; i++)
            if (text[i] == '\n') breaks.Add(i + 1);
        foreach (Match m in SentenceEndRe.Matches(text)) breaks.Add(m.Index + m.Length);
        breaks.Add(text.Length);

        var pts = breaks.ToList();
        const int maxLen = 400; // MAX_PHONEME_LENGTH (510) leaves headroom for phoneme expansion vs char count
        for (int i = 0; i < pts.Count - 1; i++)
        {
            int start = pts[i], end = pts[i + 1];
            var chunk = text[start..end].Trim();
            if (string.IsNullOrWhiteSpace(chunk)) continue;
            if (chunk.Length > maxLen)
            {
                // Simple word-boundary split for over-long chunks (Kokoro has
                // no equivalent to Supertonic's internal chunker).
                int subStart = 0;
                while (subStart < chunk.Length)
                {
                    int len = Math.Min(maxLen, chunk.Length - subStart);
                    if (subStart + len < chunk.Length)
                    {
                        int lastSpace = chunk.LastIndexOf(' ', subStart + len - 1, len);
                        if (lastSpace > subStart) len = lastSpace - subStart;
                    }
                    result.Add((chunk[subStart..(subStart + len)], start + subStart));
                    subStart += len;
                }
            }
            else result.Add((chunk, start));
        }
        return result;
    }

    private sealed class ChunkTimingInfo
    {
        public int GlobalOffset;
        public float ActualDuration;
        public List<(int relOffset, int len, string word)> Words = [];
    }

    private void BuildWordTimingsFromChunks(string fullText, List<(string text, int offset)> chunks)
    {
        _wordTimings = [];
        _chunkTimings.Clear();
        _cumulativePlaybackTime = TimeSpan.Zero;
        foreach (var (text, offset) in chunks)
        {
            var info = new ChunkTimingInfo { GlobalOffset = offset };
            foreach (Match m in WordRe.Matches(text)) info.Words.Add((m.Index, m.Length, m.Value));
            _chunkTimings.Add(info);
        }
    }

    private void UpdateChunkTimings(int chunkIdx, float actualDuration, List<(string text, int offset)> chunks)
    {
        if (chunkIdx >= _chunkTimings.Count) return;
        var info = _chunkTimings[chunkIdx];
        info.ActualDuration = actualDuration;
        TimeSpan chunkStart = TimeSpan.Zero;
        for (int i = 0; i < chunkIdx; i++) chunkStart += TimeSpan.FromSeconds(_chunkTimings[i].ActualDuration);
        int totalChars = Math.Max(1, info.Words.Sum(w => w.len));
        double charsProcessed = 0;
        foreach (var (relOff, len, word) in info.Words)
        {
            var wordTime = chunkStart + TimeSpan.FromSeconds(info.ActualDuration * (charsProcessed / totalChars));
            lock (_wordTimings) _wordTimings.Add((wordTime, info.GlobalOffset + relOff, len, word));
            charsProcessed += len;
        }
        lock (_wordTimings) _wordTimings.Sort((a, b) => a.time.CompareTo(b.time));
    }

    private async Task PlayWavChunkAsync(float[] wav, int sampleRate, CancellationToken ct)
    {
        using var mem = new MemoryStream();
        SupertonicHelper.WriteWav(mem, wav, sampleRate);
        mem.Position = 0;

        var iras = new InMemoryRandomAccessStream();
        await mem.CopyToAsync(iras.AsStreamForWrite(), ct);
        iras.Seek(0);

        try { _player.Pause(); } catch { }
        try { _player.Source = null; } catch { }
        try { _player.PlaybackSession.Position = TimeSpan.Zero; } catch { }

        var tcs = new TaskCompletionSource<bool>();
        void OnEnded(MediaPlayer s, object a) => tcs.TrySetResult(true);
        void OnFailed(MediaPlayer s, MediaPlayerFailedEventArgs a) =>
            tcs.TrySetException(new InvalidOperationException($"MediaPlayer failed: {a.Error} {a.ErrorMessage}"));
        _player.MediaEnded += OnEnded;
        _player.MediaFailed += OnFailed;

        _player.Volume = _volume;
        _player.Source = MediaSource.CreateFromStream(iras, "audio/wav");

        using var reg = ct.Register(() => { _player.Pause(); tcs.TrySetCanceled(); });
        StartTimer();
        _player.Play();
        try { await tcs.Task; }
        finally
        {
            _player.MediaEnded -= OnEnded;
            _player.MediaFailed -= OnFailed;
            StopTimer();
        }
    }

    private void StartTimer() => _pollTimer = new Timer(PollTick, null, TimeSpan.FromMilliseconds(50), TimeSpan.FromMilliseconds(50));
    private void StopTimer() { _pollTimer?.Dispose(); _pollTimer = null; }

    private void PollTick(object? _)
    {
        if (!_speaking) return;
        try
        {
            var pos = _cumulativePlaybackTime + _player.PlaybackSession.Position;
            lock (_wordTimings)
            {
                while (_lastWordIdx < _wordTimings.Count && _wordTimings[_lastWordIdx].time <= pos)
                {
                    var (_, off, len, word) = _wordTimings[_lastWordIdx];
                    int o = off, l = len; string w = word;
                    FireOnUiThread(() => WordBoundary?.Invoke(o, l, w));
                    _lastWordIdx++;
                }
            }
        }
        catch { }
    }

    private void FireOnUiThread(Action action)
    {
        var ctx = _uiContext;
        if (ctx is null) { action(); return; }
        ctx.Post(_ => action(), null);
    }
}
