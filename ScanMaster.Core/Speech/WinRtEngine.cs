// WinRT SpeechSynthesis engine — Microsoft neural voices (Aria, Jenny, Guy, etc.)
// Uses Windows.Media.SpeechSynthesis WinRT API, available on Windows 10+.
// Playback via Windows.Media.Playback.MediaPlayer.
//
// Word-boundary events are approximate: WinRT MediaPlayer has no per-word
// callback, so we pre-compute word timings based on average speaking rate and
// poll PlaybackSession.Position on a 100 ms timer.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Media.SpeechSynthesis;

namespace ScanMaster.Core.Speech;

public sealed class WinRtEngine : ISpeechEngine, IDisposable
{
    private readonly SpeechSynthesizer _synth  = new();
    private readonly MediaPlayer       _player = new();
    private double _rate   = 1.0;   // 0.5–4.0 (normal = 1.0)
    private double _volume = 1.0;

    // Word-boundary events (approximate via timer)
    public event Action<int, int, string>? WordBoundary;
    public event Action<int, int>?         SentenceBoundary;
    public event Action<string>?           BookmarkReached;
    public event Action?                   SpeakCompleted;

    private Timer?   _pollTimer;
    private SynchronizationContext? _uiContext;
    private List<(TimeSpan time, int offset, int len, string word)> _wordTimings = new();
    private int  _lastWordIdx;
    private bool _speaking;

    private static readonly Regex _wordRe = new(@"\b\w[\w'']*\b",
        RegexOptions.Compiled | RegexOptions.CultureInvariant);

    public string Name      => "WinRT";
    public bool   Available => OperatingSystem.IsWindowsVersionAtLeast(10, 0, 19041);

    /// <summary>
    /// Chunk granularity — stored for API symmetry with Sapi5Engine.
    /// WinRT synthesizes the full text in one stream so this only affects
    /// future chunked-WinRT playback if that path is ever added.
    /// </summary>
    public SpeechChunkGranularity ChunkGranularity { get; set; } = SpeechChunkGranularity.Sentence;

    public IReadOnlyList<VoiceInfo> GetVoices()
        => SpeechSynthesizer.AllVoices
            .Select(v => new VoiceInfo(v.DisplayName, v.Language,
                v.Gender == VoiceGender.Male ? "Male" : "Female", "WinRT"))
            .ToList().AsReadOnly();

    public void SetVoice(string name)
    {
        var voice = SpeechSynthesizer.AllVoices
            .FirstOrDefault(v => v.DisplayName == name || v.Id == name);
        if (voice is not null) _synth.Voice = voice;
    }

    public void SetRate(int wpm)
    {
        _rate = Math.Clamp(wpm / 200.0, 0.5, 4.0);
        _synth.Options.SpeakingRate = _rate;
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _player.Volume = _volume;
    }

    public async Task SpeakAsync(string text, CancellationToken ct = default)
    {
        Stop();
        _uiContext = SynchronizationContext.Current;

        // If the text contains SAPI 5 XML tags (inserted via Insert > SAPI menu),
        // convert them to W3C SSML so the neural voice honours the prosody/voice.
        if (SpeechTagHelper.ContainsSapiTags(text))
        {
            string lang = _synth.Voice?.Language ?? "en-US";
            await SpeakSsmlAsync(SpeechTagHelper.ToSsml(text, lang), ct).ConfigureAwait(false);
            return;
        }

        BuildWordTimings(text);
        var stream = await _synth.SynthesizeTextToStreamAsync(text).AsTask(ct);
        _player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);
        await PlayWithTimerAsync(ct);
    }

    // WinRT does not support per-block voice switching via PromptBuilder.
    // If the text contains SAPI tags convert to SSML; otherwise plain text.
    public Task SpeakStyledAsync(string fullText, IReadOnlyList<StyledTextBlock> _blocks,
                                  CancellationToken ct = default)
    {
        if (SpeechTagHelper.ContainsSapiTags(fullText))
        {
            string lang = _synth.Voice?.Language ?? "en-US";
            return SpeakSsmlAsync(SpeechTagHelper.ToSsml(fullText, lang), ct);
        }
        return SpeakAsync(fullText, ct);
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        var stream = await _synth.SynthesizeSsmlToStreamAsync(ssml).AsTask(ct);
        _player.Source = MediaSource.CreateFromStream(stream, stream.ContentType);
        await PlayWithTimerAsync(ct);
    }

    public void Stop()
    {
        StopTimer();
        _player.Pause();
        _speaking = false;
    }

    public void Pause()  => _player.Pause();
    public void Resume() => _player.Play();

    public void Dispose()
    {
        StopTimer();
        _player.Dispose();
        _synth.Dispose();
    }

    // ── Timing estimation ─────────────────────────────────────────────────────

    private void BuildWordTimings(string text)
    {
        _wordTimings = new List<(TimeSpan, int, int, string)>();
        // Estimate ~3 chars / word at average 150 wpm base → chars/sec
        // Actual: (200 wpm * rate) words/min → words/sec → chars per word ≈ 5
        double wordsPerSec = 200.0 * _rate / 60.0;
        double charsPerSec = wordsPerSec * 5.0;
        double elapsed = 0.1; // 100 ms lead-in
        foreach (Match m in _wordRe.Matches(text))
        {
            var span = TimeSpan.FromSeconds(elapsed);
            _wordTimings.Add((span, m.Index, m.Length, m.Value));
            elapsed += m.Length / charsPerSec;
        }
    }

    private async Task PlayWithTimerAsync(CancellationToken ct)
    {
        var tcs = new TaskCompletionSource<bool>();

        void OnEnded(MediaPlayer s, object a) { tcs.TrySetResult(true); }
        _player.MediaEnded += OnEnded;

        using var reg = ct.Register(() => { Stop(); tcs.TrySetCanceled(); });

        _lastWordIdx = 0;
        _speaking    = true;
        _player.Play();
        StartTimer();

        try
        {
            await tcs.Task;
        }
        finally
        {
            _player.MediaEnded -= OnEnded;
            StopTimer();
            _speaking = false;
            FireOnUiThread(() => SpeakCompleted?.Invoke());
        }
    }

    // ── Poll timer ────────────────────────────────────────────────────────────

    private void StartTimer()
    {
        _pollTimer = new Timer(PollTick, null,
            TimeSpan.FromMilliseconds(100),
            TimeSpan.FromMilliseconds(100));
    }

    private void StopTimer()
    {
        _pollTimer?.Dispose();
        _pollTimer = null;
    }

    private void PollTick(object? state)
    {
        if (!_speaking) return;
        try
        {
            var pos = _player.PlaybackSession.Position;
            while (_lastWordIdx < _wordTimings.Count
                   && _wordTimings[_lastWordIdx].time <= pos)
            {
                var (_, offset, len, word) = _wordTimings[_lastWordIdx];
                var o = offset; var l = len; var w = word;
                FireOnUiThread(() => WordBoundary?.Invoke(o, l, w));
                _lastWordIdx++;
            }
        }
        catch { /* playback state can be invalid during stop */ }
    }

    // ── Helper ────────────────────────────────────────────────────────────────

    private void FireOnUiThread(Action action)
    {
        var ctx = _uiContext;
        if (ctx is null) { action(); return; }
        ctx.Post(_ => action(), null);
    }
}
