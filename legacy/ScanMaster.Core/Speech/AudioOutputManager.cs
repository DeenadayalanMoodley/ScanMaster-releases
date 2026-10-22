// Shared, device-selectable audio playback for all speech engines.
//
// Real, NVDA-validated architecture (confirmed against NVDA's own sapi5.py
// synth driver this session): rather than relying on each synthesis API's
// own (often nonexistent -- see Sapi5Engine) device-selection support,
// every engine hands this class raw PCM/WAV audio, and THIS class alone
// owns actual hardware playback via NAudio's WASAPI output, with real
// per-device selection (falling back to the system default device if the
// user's chosen device isn't present, e.g. unplugged) and a per-play pan
// control, plus an optional reverb/echo/compression chain (see
// ScanMaster.Core.Speech.Effects.EffectsChainBuilder -- NAudio ships no
// built-in equivalents to any of the three, so they're hand-implemented
// ISampleProvider wrappers chained in ahead of the pan/volume providers).

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using NAudio.CoreAudioApi;
using NAudio.Wave;
using NAudio.Wave.SampleProviders;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Speech.Effects;

namespace ScanMaster.Core.Speech;

public sealed record AudioDeviceInfo(string Id, string Name);

public sealed class AudioOutputManager : IDisposable
{
    private readonly object _lock = new();
    private string? _requestedDeviceId;
    private float _pan;      // -1 (left) .. 0 (center) .. +1 (right)
    private float _volume = 1f; // 0..1
    private VoiceEffectSettings? _effects;

    private WasapiOut? _out;
    private TaskCompletionSource<bool>? _playTcs;

    /// <summary>Lists active render (output) devices, e.g. for a Settings
    /// combo box. The system default is not included as a separate entry --
    /// callers should offer a "System Default" option that maps to a null
    /// device ID.</summary>
    public IReadOnlyList<AudioDeviceInfo> EnumerateDevices()
    {
        try
        {
            using var enumerator = new MMDeviceEnumerator();
            return enumerator
                .EnumerateAudioEndPoints(DataFlow.Render, DeviceState.Active)
                .Select(d => new AudioDeviceInfo(d.ID, d.FriendlyName))
                .ToList();
        }
        catch (Exception ex)
        {
            AppLogger.Warn("AudioOutput", "EnumerateDevices failed: {0}", ex.Message);
            return Array.Empty<AudioDeviceInfo>();
        }
    }

    /// <summary>Sets which device future PlayAsync calls target. Null or
    /// empty means "system default". If the given device ID no longer
    /// exists (unplugged, disabled), silently falls back to the system
    /// default rather than throwing -- matches the user's own stated
    /// requirement.</summary>
    public void SetOutputDevice(string? deviceId)
    {
        lock (_lock) { _requestedDeviceId = string.IsNullOrEmpty(deviceId) ? null : deviceId; }
    }

    public void SetPan(float pan) { lock (_lock) { _pan = Math.Clamp(pan, -1f, 1f); } }

    public void SetVolume(int percent) { lock (_lock) { _volume = Math.Clamp(percent / 100f, 0f, 1f); } }

    /// <summary>Sets the reverb/echo/compression chain applied to future
    /// playback. Null (or an all-disabled instance) means "no effects" --
    /// the sample chain built in <see cref="PlayCoreAsync"/> skips building
    /// any DSP wrapper at all in that case.</summary>
    public void SetEffects(VoiceEffectSettings? effects) { lock (_lock) { _effects = effects; } }

    private MMDevice ResolveDevice()
    {
        using var enumerator = new MMDeviceEnumerator();
        string? requested;
        lock (_lock) { requested = _requestedDeviceId; }

        if (requested is not null)
        {
            try
            {
                var device = enumerator.GetDevice(requested);
                if (device is { State: DeviceState.Active }) return device;
                AppLogger.Info("AudioOutput",
                    "Configured output device {0} is not active -- falling back to system default.", requested);
            }
            catch (Exception ex)
            {
                AppLogger.Info("AudioOutput",
                    "Configured output device {0} not found ({1}) -- falling back to system default.",
                    requested, ex.Message);
            }
        }
        return enumerator.GetDefaultAudioEndpoint(DataFlow.Render, Role.Multimedia);
    }

    /// <summary>Plays a complete, already-synthesized WAV stream (RIFF
    /// header + PCM data) on the configured output device, applying the
    /// current pan/volume. Awaits actual playback completion (not just
    /// buffering) -- callers that need to pace chunked speech off real
    /// playback timing (see Sapi5Engine) should await this directly rather
    /// than trusting a synthesis-side completion event.</summary>
    public async Task PlayWavAsync(Stream wavStream, CancellationToken ct = default)
    {
        using var reader = new WaveFileReader(wavStream);
        await PlayCoreAsync(reader, ct).ConfigureAwait(false);
    }

    /// <summary>Same as <see cref="PlayWavAsync"/> but for a raw headerless
    /// PCM buffer plus its format, avoiding a WAV-header round-trip for
    /// engines that already produce raw samples.</summary>
    public async Task PlayPcmAsync(byte[] pcm, WaveFormat format, CancellationToken ct = default)
    {
        using var ms = new MemoryStream(pcm, writable: false);
        using var raw = new RawSourceWaveStream(ms, format);
        await PlayCoreAsync(raw, ct).ConfigureAwait(false);
    }

    private async Task PlayCoreAsync(WaveStream source, CancellationToken ct)
    {
        ISampleProvider sampleProvider = source.ToSampleProvider();

        // PanningSampleProvider requires mono input and produces stereo
        // output; only apply it when there's actually a pan to apply and
        // the source is mono -- a stereo source is passed straight to
        // WasapiOut unmodified (panning a pre-mixed stereo source isn't a
        // meaningful operation without a dedicated stereo-pan algorithm,
        // out of scope here).
        float pan; float volume; VoiceEffectSettings? effects;
        lock (_lock) { pan = _pan; volume = _volume; effects = _effects; }

        // Effects run on the dry (pre-pan) signal -- reverb/echo/compression
        // are defined per-voice, not per-speaker-position, so they should
        // sound identical regardless of where the voice is panned.
        sampleProvider = EffectsChainBuilder.Apply(sampleProvider, effects);

        if (pan != 0f && source.WaveFormat.Channels == 1)
            sampleProvider = new PanningSampleProvider(sampleProvider) { Pan = pan };
        if (volume != 1f)
            sampleProvider = new VolumeSampleProvider(sampleProvider) { Volume = volume };

        var device = ResolveDevice();
        var wasapiOut = new WasapiOut(device, AudioClientShareMode.Shared, true, 100);
        var tcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);

        lock (_lock)
        {
            _out?.Dispose();
            _out = wasapiOut;
            _playTcs = tcs;
        }

        void OnStopped(object? s, StoppedEventArgs e)
        {
            wasapiOut.PlaybackStopped -= OnStopped;
            if (e.Exception is not null)
                AppLogger.Warn("AudioOutput", "Playback stopped with error: {0}", e.Exception.Message);
            tcs.TrySetResult(true);
        }
        wasapiOut.PlaybackStopped += OnStopped;

        using var ctReg = ct.Register(() => { try { wasapiOut.Stop(); } catch { } });

        try
        {
            wasapiOut.Init(sampleProvider);
            wasapiOut.Play();
            await tcs.Task.ConfigureAwait(false);
        }
        finally
        {
            lock (_lock)
            {
                if (ReferenceEquals(_out, wasapiOut)) { _out = null; _playTcs = null; }
            }
            wasapiOut.Dispose();
        }
    }

    /// <summary>Best-effort playback position within the current buffer, in
    /// seconds. Used to re-derive word/bookmark timing for engines (SAPI5)
    /// whose own boundary events are no longer paced by real playback once
    /// their audio is captured into a buffer instead of played directly.
    /// Returns 0 if nothing is currently playing.</summary>
    public double CurrentPlaybackPositionSeconds
    {
        get
        {
            lock (_lock)
            {
                if (_out is null) return 0;
                try { return _out.GetPosition() / (double)_out.OutputWaveFormat.AverageBytesPerSecond; }
                catch { return 0; }
            }
        }
    }

    public void Stop() { lock (_lock) { try { _out?.Stop(); } catch { } } }

    public void Pause()  { lock (_lock) { try { _out?.Pause(); } catch { } } }
    public void Resume() { lock (_lock) { try { _out?.Play();  } catch { } } }

    public bool IsPlaying
    {
        get { lock (_lock) { return _out?.PlaybackState == PlaybackState.Playing; } }
    }

    public void Dispose()
    {
        lock (_lock)
        {
            try { _out?.Stop(); } catch { }
            _out?.Dispose();
            _out = null;
        }
    }
}
