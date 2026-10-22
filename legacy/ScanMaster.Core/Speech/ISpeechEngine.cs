// Speech engine abstraction.
// Mirrors scan_master/speech_engine.py's SAPIEngine and WindowsTTSEngine.
//
// Two concrete engines:
//   Sapi5Engine   — System.Speech.Synthesis (.NET built-in, SAPI5 voices)
//   WinRtEngine   — Windows.Media.SpeechSynthesis WinRT (neural voices: Aria, Jenny, Guy)

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Speech;

public record VoiceInfo(string Name, string Language, string Gender, string Engine);

/// <summary>
/// Controls how continuous text is split into synthesis chunks.
/// Larger granularities reduce inter-chunk pauses at the cost of higher
/// per-chunk start-up latency; smaller granularities give near-instant
/// response but may produce more frequent micro-pauses.
/// </summary>
public enum SpeechChunkGranularity
{
    Character = 1,
    Word      = 2,
    Line      = 3,
    Sentence  = 4,   // default
    Paragraph = 5,
    Page      = 6,
    Section   = 7,
}

/// <summary>
/// A contiguous run of document text that carries an optional voice / rate override.
/// Offsets are character positions within the full <c>fullText</c> string passed to
/// <see cref="ISpeechEngine.SpeakStyledAsync"/>.
/// </summary>
/// <param name="StartOffset">First character of this block in <c>fullText</c>.</param>
/// <param name="EndOffset">One past the last character of this block.</param>
/// <param name="VoiceOverride">SAPI voice name, or null to keep the current default voice.</param>
/// <param name="SapiRate">Rate in SAPI −10 … +10 scale, or null to keep the current rate.</param>
/// <param name="PanOverride">-1 (left) .. +1 (right), or null to keep the profile's default pan.</param>
/// <param name="EffectsOverride">Reverb/echo/compression for this block's voice, or null to
/// keep the profile's default effects (which may themselves be disabled).</param>
public record StyledTextBlock(int StartOffset, int EndOffset,
                               string? VoiceOverride, int? SapiRate,
                               float? PanOverride = null, VoiceEffectSettings? EffectsOverride = null);

public interface ISpeechEngine
{
    string Name      { get; }
    bool   Available { get; }

    IReadOnlyList<VoiceInfo> GetVoices();
    void SetVoice(string name);

    /// <summary>Sets the speaking rate on the SAPI scale: −10 (slowest) to
    /// +10 (fastest), 0 = normal. WinRT and Supertonic engines internally
    /// map this to their native ranges (0.5–4.0 and 0.5–3.0 respectively);
    /// SAPI5 uses it directly. Values outside the range are clamped.</summary>
    void SetRate(int sapiRate);

    void SetVolume(int percent);

    /// <summary>Selects which audio output device (soundcard) this engine's
    /// speech is played through. Null/empty means "system default". If the
    /// given device is not currently present (unplugged, disabled), the
    /// engine falls back to the system default rather than throwing.
    /// Device IDs are the same stable strings NAudio's MMDeviceEnumerator
    /// returns (<see cref="AudioOutputManager.EnumerateDevices"/>).</summary>
    void SetOutputDevice(string? deviceId);

    /// <summary>Sets stereo pan for this engine's speech: -1 (full left)
    /// .. 0 (center) .. +1 (full right). Only has an audible effect for
    /// mono-source engines (all current engines synthesize mono).</summary>
    void SetPan(float pan);

    /// <summary>Sets the reverb/echo/compression chain applied to this
    /// engine's speech. Null (or an all-disabled instance) means no
    /// effects. This is the "default voice" setting -- per-block overrides
    /// via <see cref="StyledTextBlock.EffectsOverride"/> in
    /// <see cref="SpeakStyledAsync"/> take precedence for the duration of
    /// that block only, then revert to whatever was last set here.</summary>
    void SetEffects(VoiceEffectSettings? effects);

    Task SpeakAsync(string text, CancellationToken ct = default);

    /// <summary>
    /// Speaks <paramref name="fullText"/> applying per-block voice and rate overrides
    /// described by <paramref name="styledBlocks"/>.  Blocks that have no override are
    /// spoken with the current default voice and rate.  Word / sentence boundary events
    /// still fire; offsets are in terms of <paramref name="fullText"/>.
    /// </summary>
    Task SpeakStyledAsync(string fullText, IReadOnlyList<StyledTextBlock> styledBlocks,
                           CancellationToken ct = default);

    Task SpeakSsmlAsync(string ssml, CancellationToken ct = default);
    void Stop();
    void Pause();
    void Resume();

    /// <summary>True while the engine is actively rendering or playing audio.
    /// Used by <see cref="RobustSpeechStopper"/> to decide whether a Stop()
    /// call actually silenced output, since some engines (SAPI, WinRT MediaPlayer)
    /// ignore Stop while mid-prompt.</summary>
    bool IsSpeaking { get; }

    /// <summary>Tears down all native resources and discards any queued audio.
    /// Used as the last-resort stop when Stop() does not actually halt playback
    /// within a reasonable time window. After Reset the engine is reinitialised
    /// lazily on the next Speak call; voice / rate / volume must be reapplied.</summary>
    void Reset();

    // ── Word / sentence boundary events ──────────────────────────────────────
    // All events are raised on the UI / calling thread (marshalled via
    // Application.Current.Dispatcher where needed).

    /// <summary>Raised for each spoken word.
    /// Args: originalTextOffset, wordLength, wordText.</summary>
    event Action<int, int, string>? WordBoundary;

    /// <summary>Raised when a sentence boundary is reached.
    /// Args: originalTextOffset, sentenceLength.</summary>
    event Action<int, int>? SentenceBoundary;

    /// <summary>Raised when a user-inserted SAPI bookmark is reached.
    /// Arg: bookmark mark name.</summary>
    event Action<string>? BookmarkReached;

    /// <summary>Raised when speech finishes (naturally or stopped).</summary>
    event Action? SpeakCompleted;
}
