// Piper on-device neural TTS engine (VITS models via ONNX Runtime,
// phonemization via libespeak-ng.dll). Structurally mirrors
// SupertonicEngine.cs's chunked-pipeline / WinRT MediaPlayer pattern --
// same rationale as Kokoro (see KokoroEngine.cs): since libespeak-ng
// handles phonemization internally (like Supertonic's own tokenizer,
// unlike Kokoro's from-scratch G2P step), a Piper chunk synthesizes in a
// single call, so Supertonic's pattern is the closer template.
//
// Piper voices are downloaded independently of the engine itself (the
// AddonCategory.SpeechVoice addons in AddonCatalog) -- GetVoices() and
// EnsureLoaded() both discover whatever .onnx/.onnx.json pairs exist on
// disk under speech\piper\voices, rather than a fixed list.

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

namespace ScanMaster.Core.Speech.Piper;

public sealed class PiperEngine : ISpeechEngine, IDisposable
{
    public static string ModelsRoot => Path.Combine(AppContext.BaseDirectory, "speech", "piper");
    public static string VoicesDir  => Path.Combine(ModelsRoot, "voices");

    private PiperInference? _inference;
    private string? _loadedVoiceId;
    private string  _voiceId = "en_US-lessac-high";
    private float   _lengthScale = 1.0f;
    private double  _volume = 1.0;

    private readonly MediaPlayer _player = new();
    private SynchronizationContext? _uiContext;
    private volatile bool _speaking;
    private CancellationTokenSource? _pipelineCts;

    private Timer? _pollTimer;
    private List<(TimeSpan time, int offset, int len, string word)> _wordTimings = [];
    private int _lastWordIdx;

    private static readonly Regex _wordRe = new(@"\b\w[\w'']*\b",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);
    private static readonly Regex _sentenceEndRe = new(@"(?<=[.!?])\s+|(?<=[.!?])$",
        RegexOptions.Compiled);

    private readonly SemaphoreSlim _synthLock = new(1, 1);

    public string Name => "Piper";

    public bool Available => PiperPhonemizer.NativeAvailable && VoicesPresent();

    public static bool VoicesPresent() =>
        Directory.Exists(VoicesDir) && Directory.EnumerateFiles(VoicesDir, "*.onnx").Any();

    public SpeechChunkGranularity ChunkGranularity { get; set; } = SpeechChunkGranularity.Sentence;

    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>?         SentenceBoundary;
    public event Action<string>?           BookmarkReached;
    public event Action?                   SpeakCompleted;

    public IReadOnlyList<VoiceInfo> GetVoices()
    {
        if (!Directory.Exists(VoicesDir)) return Array.Empty<VoiceInfo>();
        return Directory.EnumerateFiles(VoicesDir, "*.onnx")
            .OrderBy(p => p)
            .Select(p =>
            {
                var id = Path.GetFileNameWithoutExtension(p);
                var lang = id.Contains('-') ? id[..id.IndexOf('-')].Replace('_', '-') : "en-US";
                return new VoiceInfo(id, lang, "Unknown", "Piper");
            })
            .ToList()
            .AsReadOnly();
    }

    public void SetVoice(string name)
    {
        if (string.IsNullOrEmpty(name)) return;
        _voiceId = name.Split(' ')[0].Trim();
    }

    public void SetRate(int sapiRate)
    {
        // Same anchored piecewise mapping as Supertonic/Kokoro's SetRate, but
        // inverted: Piper's "length_scale" is a duration multiplier (higher =
        // slower), the opposite sense of Supertonic's "speed" parameter.
        var clamped = Math.Clamp(sapiRate, -10, 10);
        var speedMultiplier = (float)(clamped < 0 ? 1.0 + clamped * 0.05 : 1.0 + clamped * 0.10);
        _lengthScale = 1.0f / speedMultiplier;
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _player.Volume = _volume;
    }

    public Task PreloadAsync()
    {
        if (_inference is not null && _loadedVoiceId == _voiceId) return Task.CompletedTask;
        return Task.Run(() => EnsureLoaded());
    }

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();
        _uiContext = SynchronizationContext.Current;

        if (SpeechTagHelper.ContainsSapiTags(text))
            text = Regex.Replace(text, @"<[^>]+>", " ");
        text = text.Trim();
        if (string.IsNullOrWhiteSpace(text)) return;

        text = NormaliseCaps(text);
        _cumulativePlaybackTime = TimeSpan.Zero;

        AppLogger.Debug("Piper", "SpeakAsync lengthScale={0:F2} voice={1} textLen={2}",
            _lengthScale, _voiceId, text.Length);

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
            // this propagate uncaught) matters because arrow-key handlers are
            // WPF KeyDown callbacks, which must be async void; an unhandled
            // exception there crashes the whole process, not just this call.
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
                    var wav = SynthesizeChunk(textChunks[i].text);
                    var duration = _inference!.SampleRate > 0 ? (float)wav.Length / _inference.SampleRate : 0f;
                    UpdateChunkTimings(i, duration, textChunks);
                    wavQueue.Enqueue((wav, _inference.SampleRate, i));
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
        catch (OperationCanceledException) { /* stopped by user */ }
        finally
        {
            // Wait for the producer task to actually finish before releasing
            // the lock, even when we got here via cancellation (the loop
            // above can throw and skip the `await producerTask;` line at the
            // end of the try block entirely). Without this, a cancelled call
            // can leave its producer still running SynthesizeChunk on a
            // background thread -- still holding/using _inference -- for a
            // moment after _synthLock is released. Unlike Supertonic/Kokoro
            // (which load their ONNX session once and never dispose it mid-
            // session, only ever swapping a lightweight style vector on
            // voice change), Piper's EnsureLoaded() disposes and reloads the
            // *entire* InferenceSession whenever the voice changes, since
            // each Piper voice is its own model file. A brand-new SpeakAsync
            // call that acquires the freed lock immediately afterward and
            // happens to need a different voice would then dispose
            // _inference while the orphaned producer is still calling
            // _inference.Synthesize() on it -- a native use-after-free.
            // Found while investigating a reported crash from rapid arrow-
            // key presses while Piper is reading; this closes the race
            // regardless of whether it turns out to be the exact trigger.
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

    /// <summary>Phonemizes and synthesizes one pipeline chunk, concatenating
    /// audio for every sentence-level clause espeak-ng finds within it (a
    /// chunk here is usually already a single sentence, but long or
    /// multi-clause lines can still produce more than one).</summary>
    private float[] SynthesizeChunk(string text)
    {
        var sentences = PiperPhonemizer.Phonemize(_inference!.Config.EspeakVoice, text);
        if (sentences.Count == 0) return [];
        if (sentences.Count == 1)
            return _inference.Synthesize(sentences[0].ToArray(), null, _lengthScale);

        var buffers = sentences
            .Where(s => s.Count > 0)
            .Select(s => _inference.Synthesize(s.ToArray(), null, _lengthScale))
            .ToList();
        var total = buffers.Sum(b => b.Length);
        var combined = new float[total];
        int pos = 0;
        foreach (var b in buffers) { b.CopyTo(combined, pos); pos += b.Length; }
        return combined;
    }

    public async Task SpeakStyledAsync(string fullText,
                                  IReadOnlyList<StyledTextBlock> blocks,
                                  CancellationToken ct = default)
    {
        if (string.IsNullOrEmpty(fullText)) return;

        if (blocks.Count == 0 || blocks.All(b => b.VoiceOverride is null && b.SapiRate is null))
        {
            await SpeakAsync(fullText, ct).ConfigureAwait(false);
            return;
        }

        var defaultVoice = _voiceId;
        var defaultLengthScale = _lengthScale;
        var segments = BuildSegments(fullText, blocks);
        try
        {
            foreach (var seg in segments)
            {
                ct.ThrowIfCancellationRequested();
                if (seg.VoiceOverride is not null) SetVoice(seg.VoiceOverride);
                else if (_voiceId != defaultVoice) _voiceId = defaultVoice;

                _lengthScale = seg.SapiRate is not null
                    ? 1.0f / (float)(0.5 + (Math.Clamp(seg.SapiRate.Value, -10, 10) + 10) / 20.0 * 2.5)
                    : defaultLengthScale;
                await SpeakAsync(seg.Text, ct).ConfigureAwait(false);
            }
        }
        finally
        {
            _voiceId = defaultVoice;
            _lengthScale = defaultLengthScale;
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

        foreach (Match m in _sentenceEndRe.Matches(text))
            breaks.Add(m.Index + m.Length);

        breaks.Add(text.Length);

        var pts = breaks.ToList();
        const int maxLen = 300;

        for (int i = 0; i < pts.Count - 1; i++)
        {
            int start = pts[i];
            int end   = pts[i + 1];
            var chunk = text[start..end].Trim();
            if (string.IsNullOrWhiteSpace(chunk)) continue;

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

    private void EnsureLoaded()
    {
        if (!PiperPhonemizer.NativeAvailable)
            throw new InvalidOperationException(
                "espeak-ng runtime not found. Download the Piper addon via Tools > Plugin Manager.");

        if (_inference is not null && _loadedVoiceId == _voiceId) return;

        var onnxPath = Path.Combine(VoicesDir, _voiceId + ".onnx");
        if (!File.Exists(onnxPath))
        {
            var fallback = Directory.Exists(VoicesDir)
                ? Directory.EnumerateFiles(VoicesDir, "*.onnx").FirstOrDefault()
                : null;
            if (fallback is null)
                throw new InvalidOperationException(
                    "No Piper voices installed. Download one via Tools > Plugin Manager.");
            onnxPath = fallback;
        }
        var jsonPath = onnxPath + ".json";

        _inference?.Dispose();
        _inference = PiperInference.Load(onnxPath, jsonPath);
        _loadedVoiceId = Path.GetFileNameWithoutExtension(onnxPath);
    }

    private async Task PlayWavChunkAsync(float[] wav, int sampleRate, CancellationToken ct)
    {
        using var mem = new MemoryStream();
        SupertonicHelper.WriteWav(mem, wav, sampleRate);
        mem.Position = 0;

        var iras = new InMemoryRandomAccessStream();
        await mem.CopyToAsync(iras.AsStreamForWrite(), ct);
        iras.Seek(0);

        try { _player.Pause();                 } catch { }
        try { _player.Source = null;           } catch { }
        try { _player.PlaybackSession.Position = TimeSpan.Zero; } catch { }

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

    private readonly List<ChunkTimingInfo> _chunkTimings = [];
    private TimeSpan _cumulativePlaybackTime;

    private sealed class ChunkTimingInfo
    {
        public int GlobalOffset;
        public int TextLength;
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
            var info = new ChunkTimingInfo { GlobalOffset = offset, TextLength = text.Length, ActualDuration = 0 };
            foreach (Match m in _wordRe.Matches(text))
                info.Words.Add((m.Index, m.Length, m.Value));
            _chunkTimings.Add(info);
        }
    }

    private void UpdateChunkTimings(int chunkIdx, float actualDuration,
                                     List<(string text, int offset)> chunks)
    {
        if (chunkIdx >= _chunkTimings.Count) return;
        var info = _chunkTimings[chunkIdx];
        info.ActualDuration = actualDuration;

        TimeSpan chunkStart = TimeSpan.Zero;
        for (int i = 0; i < chunkIdx; i++)
            chunkStart += TimeSpan.FromSeconds(_chunkTimings[i].ActualDuration);

        int totalChars = Math.Max(1, info.Words.Sum(w => w.len));
        double charsProcessed = 0;

        foreach (var (relOff, len, word) in info.Words)
        {
            var wordTime = chunkStart + TimeSpan.FromSeconds(info.ActualDuration * (charsProcessed / totalChars));
            lock (_wordTimings)
            {
                _wordTimings.Add((wordTime, info.GlobalOffset + relOff, len, word));
            }
            charsProcessed += len;
        }

        lock (_wordTimings)
        {
            _wordTimings.Sort((a, b) => a.time.CompareTo(b.time));
        }
    }

    private void StartTimer()
        => _pollTimer = new Timer(PollTick, null, TimeSpan.FromMilliseconds(50), TimeSpan.FromMilliseconds(50));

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
        catch { /* playback session can be invalid during stop */ }
    }

    private static string NormaliseCaps(string text)
    {
        return _wordRe.Replace(text, m =>
        {
            var w = m.Value;
            if (w.Length <= 2) return w;
            if (w != w.ToUpperInvariant()) return w;
            return char.ToUpper(w[0]) + w[1..].ToLowerInvariant();
        });
    }

    private void FireOnUiThread(Action action)
    {
        var ctx = _uiContext;
        if (ctx is null) { action(); return; }
        ctx.Post(_ => action(), null);
    }
}
