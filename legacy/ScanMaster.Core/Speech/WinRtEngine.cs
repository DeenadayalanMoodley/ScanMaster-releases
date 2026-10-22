// WinRT SpeechSynthesis engine — Microsoft neural voices (Aria, Jenny, Guy, etc.)
// Uses Windows.Media.SpeechSynthesis WinRT API, available on Windows 10+.
// Playback via AudioOutputManager (NAudio/WASAPI) instead of
// Windows.Media.Playback.MediaPlayer, for real per-device output selection
// (see AudioOutputManager's own doc comment for why -- MediaPlayer has no
// clean device-selection API either).
//
// Word-boundary events are approximate: there is no per-word synthesis
// callback, so we pre-compute word timings based on average speaking rate
// and poll AudioOutputManager's real playback position on a 100 ms timer.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using Windows.Media.SpeechSynthesis;

namespace ScanMaster.Core.Speech;

public sealed class WinRtEngine : ISpeechEngine, IDisposable
{
    private readonly SpeechSynthesizer   _synth    = new();
    private readonly AudioOutputManager  _audioOut = new();
    private double _rate   = 1.0;   // 0.5–4.0 (normal = 1.0)
    private double _volume = 1.0;
    private float  _pan;
    private VoiceEffectSettings? _effects;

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

    public void SetRate(int sapiRate)
    {
        // Map SAPI -10..+10 to WinRT SpeakingRate **anchored at 1.0 when
        // sapiRate == 0** — the documented neutral SpeakingRate. The
        // previous formula `0.5 + (rate+10)/20 * 3.5` gave 2.25 at rate 0
        // (more than double speed). Piecewise:
        //
        //   rate < 0  →  1.0 + rate * 0.05   (rate -10 → 0.5)
        //   rate >= 0 →  1.0 + rate * 0.20   (rate +10 → 3.0)
        var clamped = Math.Clamp(sapiRate, -10, 10);
        _rate = clamped < 0 ? 1.0 + clamped * 0.05
                            : 1.0 + clamped * 0.20;
        _synth.Options.SpeakingRate = _rate;
    }

    public void SetVolume(int percent)
    {
        _volume = Math.Clamp(percent / 100.0, 0.0, 1.0);
        _audioOut.SetVolume(percent);
    }

    public void SetOutputDevice(string? deviceId) => _audioOut.SetOutputDevice(deviceId);
    public void SetPan(float pan) { _pan = pan; _audioOut.SetPan(pan); }
    public void SetEffects(VoiceEffectSettings? effects) { _effects = effects; _audioOut.SetEffects(effects); }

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

        await SpeakSegmentAsync(text, globalOffset: 0, ct).ConfigureAwait(false);
    }

    /// <summary>Synthesizes and plays a single text segment without an entry Stop(),
    /// emitting WordBoundary events offset by <paramref name="globalOffset"/> so
    /// highlights track correctly across segments.</summary>
    private async Task SpeakSegmentAsync(string text, int globalOffset, CancellationToken ct)
    {
        if (string.IsNullOrEmpty(text)) return;
        BuildWordTimings(text, globalOffset);
        var stream = await _synth.SynthesizeTextToStreamAsync(text).AsTask(ct);
        await PlayWithTimerAsync(stream.AsStreamForRead(), ct).ConfigureAwait(false);
    }

    /// <summary>Per-block playback: splits fullText at every StyledTextBlock
    /// boundary and applies the block's VoiceOverride / SapiRate to that segment.
    /// SAPI tags in fullText still take the SSML path (tags would break splitting).</summary>
    public async Task SpeakStyledAsync(string fullText, IReadOnlyList<StyledTextBlock> blocks,
                                        CancellationToken ct = default)
    {
        Stop();
        if (string.IsNullOrEmpty(fullText)) return;

        if (SpeechTagHelper.ContainsSapiTags(fullText))
        {
            string lang = _synth.Voice?.Language ?? "en-US";
            await SpeakSsmlAsync(SpeechTagHelper.ToSsml(fullText, lang), ct).ConfigureAwait(false);
            return;
        }

        // Fast path: no overrides → plain SpeakAsync.
        if (blocks.Count == 0 || blocks.All(b => b.VoiceOverride is null && b.SapiRate is null && b.PanOverride is null && b.EffectsOverride is null))
        {
            await SpeakAsync(fullText, ct).ConfigureAwait(false);
            return;
        }

        _uiContext = SynchronizationContext.Current;

        // Remember the default voice/rate/pan/effects so per-segment overrides
        // can be restored.
        var defaultVoice = _synth.Voice;
        var defaultRate  = _rate;

        // Build segments at every block boundary; gaps fall back to the defaults.
        var segments = BuildSegments(fullText, blocks);

        try
        {
            foreach (var seg in segments)
            {
                ct.ThrowIfCancellationRequested();
                if (seg.VoiceOverride is not null) SetVoice(seg.VoiceOverride);
                else                                _synth.Voice = defaultVoice;
                if (seg.SapiRate is not null)
                    SetRate(seg.SapiRate.Value);
                else
                {
                    _rate = defaultRate;
                    _synth.Options.SpeakingRate = _rate;
                }
                _audioOut.SetPan(seg.PanOverride ?? _pan);
                _audioOut.SetEffects(seg.EffectsOverride ?? _effects);
                await SpeakSegmentAsync(seg.Text, seg.GlobalOffset, ct).ConfigureAwait(false);
            }
        }
        finally
        {
            _synth.Voice = defaultVoice;
            _rate = defaultRate;
            _synth.Options.SpeakingRate = _rate;
            _audioOut.SetPan(_pan);
            _audioOut.SetEffects(_effects);
        }
    }

    private readonly record struct StyledSegment(string Text, int GlobalOffset,
                                                  string? VoiceOverride, int? SapiRate,
                                                  float? PanOverride, VoiceEffectSettings? EffectsOverride);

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
                result.Add(new StyledSegment(fullText[cursor..start], cursor, null, null, null, null));
            if (end > start)
                result.Add(new StyledSegment(fullText[start..end], start,
                    b.VoiceOverride, b.SapiRate, b.PanOverride, b.EffectsOverride));
            cursor = Math.Max(cursor, end);
        }
        if (cursor < fullText.Length)
            result.Add(new StyledSegment(fullText[cursor..], cursor, null, null, null, null));
        return result;
    }

    public async Task SpeakSsmlAsync(string ssml, CancellationToken ct = default)
    {
        Stop();
        var stream = await _synth.SynthesizeSsmlToStreamAsync(ssml).AsTask(ct);
        await PlayWithTimerAsync(stream.AsStreamForRead(), ct);
    }

    public void Stop()
    {
        StopTimer();
        try { _audioOut.Stop(); } catch { }
        _speaking = false;
    }

    public void Pause()  => _audioOut.Pause();
    public void Resume() => _audioOut.Resume();

    public bool IsSpeaking => _speaking || _audioOut.IsPlaying;

    public void Reset()
    {
        StopTimer();
        try { _audioOut.Stop(); } catch { }
        _speaking = false;
    }

    public void Dispose()
    {
        StopTimer();
        _audioOut.Dispose();
        _synth.Dispose();
    }

    // ── Timing estimation ─────────────────────────────────────────────────────

    private void BuildWordTimings(string text, int globalOffset = 0)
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
            _wordTimings.Add((span, m.Index + globalOffset, m.Length, m.Value));
            elapsed += m.Length / charsPerSec;
        }
    }

    private async Task PlayWithTimerAsync(System.IO.Stream wavStream, CancellationToken ct)
    {
        _lastWordIdx = 0;
        _speaking    = true;
        StartTimer();

        try
        {
            await _audioOut.PlayWavAsync(wavStream, ct).ConfigureAwait(false);
        }
        finally
        {
            wavStream.Dispose();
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
            var pos = TimeSpan.FromSeconds(_audioOut.CurrentPlaybackPositionSeconds);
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
