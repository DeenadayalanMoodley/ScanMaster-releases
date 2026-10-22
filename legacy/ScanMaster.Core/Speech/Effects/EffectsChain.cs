// Real, from-scratch DSP for the 8 voice effects offered in Speech
// Settings (per default voice, and per per-style voice override): Reverb,
// Echo, Compression, Chorus, Distortion, Flanger, Gargle, and a 3-band
// Equalizer. NAudio ships no built-in equivalents to any of the
// time/dynamics/modulation effects, so those are hand-implemented as small
// ISampleProvider wrappers; the Equalizer instead wraps NAudio's own
// NAudio.Dsp.BiQuadFilter (a real, already-verified NAudio primitive --
// LowShelf/PeakingEQ/HighShelf, confirmed via reflection against the
// installed NAudio.Core 2.3.0 assembly rather than guessed). All wrappers
// chain onto AudioOutputManager's existing pan/volume providers.
//
// Every provider processes interleaved samples per-channel via a simple
// `i % channels` index, so they work unmodified for both the mono sources
// every current TTS engine produces and for stereo, should that ever change.

using System;
using System.Linq;
using NAudio.Dsp;
using NAudio.Wave;

namespace ScanMaster.Core.Speech.Effects;

/// <summary>Feedback delay-line echo: y[n] = x[n] + feedback * delayBuffer[n - delay],
/// blended with the dry signal by <see cref="_mix"/>.</summary>
public sealed class EchoSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly float[] _delayBuffer;
    private readonly int _delayFrames;
    private readonly int _channels;
    private int _writeFrame;
    private readonly float _feedback;
    private readonly float _mix;

    public EchoSampleProvider(ISampleProvider source, float delayMs, float feedback, float mix)
    {
        _source = source;
        _channels = Math.Max(1, source.WaveFormat.Channels);
        _feedback = Math.Clamp(feedback, 0f, 0.95f);
        _mix = Math.Clamp(mix, 0f, 1f);
        _delayFrames = Math.Max(1,
            (int)(source.WaveFormat.SampleRate * Math.Clamp(delayMs, 10f, 2000f) / 1000f));
        _delayBuffer = new float[_delayFrames * _channels];
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            int ch = i % _channels;
            int bufIdx = _writeFrame * _channels + ch;
            float delayed = _delayBuffer[bufIdx];
            float dry = buffer[offset + i];
            float wet = dry + delayed * _feedback;
            _delayBuffer[bufIdx] = wet;
            buffer[offset + i] = dry * (1f - _mix) + wet * _mix;
            if (ch == _channels - 1) _writeFrame = (_writeFrame + 1) % _delayFrames;
        }
        return n;
    }
}

/// <summary>One feedback comb filter with a one-pole damping filter in the
/// feedback path (approximates a real room's high-frequency absorption) --
/// the core building block of a classic Schroeder/Freeverb-style
/// reverberator.</summary>
internal sealed class CombFilter
{
    private readonly float[] _buffer;
    private int _pos;
    private readonly float _feedback;
    private readonly float _damp;
    private float _filterState;

    public CombFilter(int delaySamples, float feedback, float damp)
    {
        _buffer = new float[Math.Max(1, delaySamples)];
        _feedback = feedback;
        _damp = damp;
    }

    public float Process(float input)
    {
        float output = _buffer[_pos];
        _filterState = output * (1 - _damp) + _filterState * _damp;
        _buffer[_pos] = input + _filterState * _feedback;
        _pos = (_pos + 1) % _buffer.Length;
        return output;
    }
}

/// <summary>One allpass filter -- diffuses the comb filters' output into a
/// smoother, less "metallic" tail without changing the overall frequency
/// response.</summary>
internal sealed class AllPassFilter
{
    private readonly float[] _buffer;
    private int _pos;
    private const float Feedback = 0.5f;

    public AllPassFilter(int delaySamples)
    {
        _buffer = new float[Math.Max(1, delaySamples)];
    }

    public float Process(float input)
    {
        float bufOut = _buffer[_pos];
        float output = -input + bufOut;
        _buffer[_pos] = input + bufOut * Feedback;
        _pos = (_pos + 1) % _buffer.Length;
        return output;
    }
}

/// <summary>Classic Schroeder reverberator: 4 parallel comb filters summed,
/// then fed through 2 series allpass filters, blended with the dry signal.
/// Each channel gets its own independent filter bank (with slightly
/// offset delay lengths) so a stereo source doesn't collapse into a mono-
/// sounding reverb tail.</summary>
public sealed class SimpleReverbSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly int _channels;
    private readonly CombFilter[][] _combs;
    private readonly AllPassFilter[][] _allPasses;
    private readonly float _mix;

    private static readonly int[] CombTuningsMs = { 25, 27, 29, 31 };
    private static readonly int[] AllPassTuningsMs = { 5, 2 };

    public SimpleReverbSampleProvider(ISampleProvider source, float mix, float roomSize)
    {
        _source = source;
        _channels = Math.Max(1, source.WaveFormat.Channels);
        _mix = Math.Clamp(mix, 0f, 1f);
        float feedback = 0.70f + Math.Clamp(roomSize, 0f, 1f) * 0.28f; // 0.70..0.98
        int sr = source.WaveFormat.SampleRate;

        _combs = new CombFilter[_channels][];
        _allPasses = new AllPassFilter[_channels][];
        for (int c = 0; c < _channels; c++)
        {
            int chOffset = c * 23; // per-channel decorrelation for stereo width
            _combs[c] = CombTuningsMs
                .Select(ms => new CombFilter((int)(sr * ms / 1000.0) + chOffset, feedback, 0.25f))
                .ToArray();
            _allPasses[c] = AllPassTuningsMs
                .Select(ms => new AllPassFilter((int)(sr * ms / 1000.0) + c * 7))
                .ToArray();
        }
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            int ch = i % _channels;
            float dry = buffer[offset + i];
            float wet = 0f;
            foreach (var comb in _combs[ch]) wet += comb.Process(dry);
            wet /= _combs[ch].Length;
            foreach (var ap in _allPasses[ch]) wet = ap.Process(wet);
            buffer[offset + i] = dry * (1f - _mix) + wet * _mix;
        }
        return n;
    }
}

/// <summary>Feed-forward dynamic-range compressor with a simple one-pole
/// envelope follower (~5ms attack / ~120ms release) and hard-knee gain
/// reduction above the threshold -- enough to noticeably tame peaks and
/// even out a voice's loudness without a full mastering-grade
/// implementation (no look-ahead, no soft knee).</summary>
public sealed class CompressorSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly float _thresholdLinear;
    private readonly float _thresholdDb;
    private readonly float _ratio;
    private readonly float _attackCoeff;
    private readonly float _releaseCoeff;
    private float _envelope;

    public CompressorSampleProvider(ISampleProvider source, float thresholdDb, float ratio)
    {
        _source = source;
        _thresholdDb = Math.Clamp(thresholdDb, -60f, 0f);
        _thresholdLinear = (float)Math.Pow(10, _thresholdDb / 20.0);
        _ratio = Math.Clamp(ratio, 1f, 20f);
        int sr = source.WaveFormat.SampleRate;
        _attackCoeff  = (float)Math.Exp(-1.0 / (sr * 0.005));
        _releaseCoeff = (float)Math.Exp(-1.0 / (sr * 0.120));
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            float x = buffer[offset + i];
            float rectified = Math.Abs(x);
            _envelope = rectified > _envelope
                ? _attackCoeff * _envelope + (1 - _attackCoeff) * rectified
                : _releaseCoeff * _envelope + (1 - _releaseCoeff) * rectified;

            float gain = 1f;
            if (_envelope > _thresholdLinear && _envelope > 1e-6f)
            {
                float envDb = 20f * (float)Math.Log10(_envelope);
                float overDb = envDb - _thresholdDb;
                float reducedDb = overDb - overDb / _ratio;
                gain = (float)Math.Pow(10, -reducedDb / 20.0);
            }
            buffer[offset + i] = Math.Clamp(x * gain, -1f, 1f);
        }
        return n;
    }
}

/// <summary>A single feedback delay line whose length oscillates
/// sinusoidally (an LFO modulating read position) -- the shared core
/// algorithm behind both Chorus and Flanger, which differ only in the
/// depth/rate/feedback ranges a UI offers for each, not the underlying
/// process. Linear-interpolated fractional read avoids the zipper noise a
/// naive integer-sample delay would produce as the LFO sweeps.</summary>
internal sealed class ModulatedDelayLine
{
    private readonly float[] _buffer;
    private readonly int _bufferLen;
    private int _writePos;
    private double _lfoPhase;
    private readonly double _lfoIncrement;
    private readonly float _baseDelaySamples;
    private readonly float _depthSamples;
    private readonly float _feedback;

    public ModulatedDelayLine(int sampleRate, float baseDelayMs, float depthMs, float rateHz, float feedback)
    {
        _baseDelaySamples = sampleRate * baseDelayMs / 1000f;
        _depthSamples = sampleRate * depthMs / 1000f;
        _feedback = feedback;
        _lfoIncrement = 2 * Math.PI * Math.Max(0.01f, rateHz) / sampleRate;
        _bufferLen = (int)(_baseDelaySamples + _depthSamples) + 4;
        if (_bufferLen < 4) _bufferLen = 4;
        _buffer = new float[_bufferLen];
    }

    public float Process(float input)
    {
        double lfo = Math.Sin(_lfoPhase);
        _lfoPhase += _lfoIncrement;
        if (_lfoPhase > 2 * Math.PI) _lfoPhase -= 2 * Math.PI;

        float delaySamples = Math.Clamp(
            _baseDelaySamples + _depthSamples * (float)lfo, 0f, _bufferLen - 2);

        float readPosF = _writePos - delaySamples;
        while (readPosF < 0) readPosF += _bufferLen;
        int readPos0 = (int)readPosF;
        int readPos1 = (readPos0 + 1) % _bufferLen;
        float frac = readPosF - readPos0;
        float delayed = _buffer[readPos0] * (1 - frac) + _buffer[readPos1] * frac;

        _buffer[_writePos] = input + delayed * _feedback;
        _writePos = (_writePos + 1) % _bufferLen;
        return delayed;
    }
}

/// <summary>Chorus: a modulated delay line with a longer base delay
/// (~20ms) and gentle depth/feedback -- thickens the voice without an
/// obvious "sweeping" character.</summary>
public sealed class ChorusSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly ModulatedDelayLine[] _lines;
    private readonly int _channels;
    private readonly float _mix;

    public ChorusSampleProvider(ISampleProvider source, float mix, float depthMs, float rateHz, float feedback)
    {
        _source = source;
        _channels = Math.Max(1, source.WaveFormat.Channels);
        _mix = Math.Clamp(mix, 0f, 1f);
        int sr = source.WaveFormat.SampleRate;
        _lines = new ModulatedDelayLine[_channels];
        for (int c = 0; c < _channels; c++)
            _lines[c] = new ModulatedDelayLine(sr, baseDelayMs: 20f,
                Math.Clamp(depthMs, 0f, 15f), Math.Clamp(rateHz, 0.05f, 10f), Math.Clamp(feedback, 0f, 0.9f));
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            int ch = i % _channels;
            float dry = buffer[offset + i];
            float wet = _lines[ch].Process(dry);
            buffer[offset + i] = dry * (1 - _mix) + wet * _mix;
        }
        return n;
    }
}

/// <summary>Flanger: the same modulated delay line as Chorus, but with a
/// much shorter base delay (~1.5ms) and typically higher feedback -- the
/// short delay is what produces the characteristic "jet plane" comb-
/// filtering sweep instead of Chorus's thickening.</summary>
public sealed class FlangerSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly ModulatedDelayLine[] _lines;
    private readonly int _channels;
    private readonly float _mix;

    public FlangerSampleProvider(ISampleProvider source, float mix, float depthMs, float rateHz, float feedback)
    {
        _source = source;
        _channels = Math.Max(1, source.WaveFormat.Channels);
        _mix = Math.Clamp(mix, 0f, 1f);
        int sr = source.WaveFormat.SampleRate;
        _lines = new ModulatedDelayLine[_channels];
        for (int c = 0; c < _channels; c++)
            _lines[c] = new ModulatedDelayLine(sr, baseDelayMs: 1.5f,
                Math.Clamp(depthMs, 0f, 10f), Math.Clamp(rateHz, 0.02f, 10f), Math.Clamp(feedback, 0f, 0.95f));
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            int ch = i % _channels;
            float dry = buffer[offset + i];
            float wet = _lines[ch].Process(dry);
            buffer[offset + i] = dry * (1 - _mix) + wet * _mix;
        }
        return n;
    }
}

/// <summary>Distortion: gain-driven waveshaping, blending a soft tanh
/// clip (Edge=0) with a hard clip (Edge=100) -- Gain sets how hard the
/// signal is driven into the curve, Edge sets how abrupt the clipping
/// sounds once it's driven.</summary>
public sealed class DistortionSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly float _gainLinear;
    private readonly float _edge;

    public DistortionSampleProvider(ISampleProvider source, float gainDb, float edge)
    {
        _source = source;
        _gainLinear = (float)Math.Pow(10, Math.Clamp(gainDb, 0f, 30f) / 20.0);
        _edge = Math.Clamp(edge, 0f, 100f) / 100f;
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            float x = buffer[offset + i] * _gainLinear;
            float soft = (float)Math.Tanh(x);
            float hard = Math.Clamp(x, -1f, 1f);
            buffer[offset + i] = soft * (1 - _edge) + hard * _edge;
        }
        return n;
    }
}

/// <summary>Gargle: amplitude-modulates the signal with a low-frequency
/// oscillator (triangle or square wave), matching the classic DirectX
/// "Gargle" effect's own two parameters (rate, wave shape) -- produces the
/// characteristic warbling/robotic sound.</summary>
public sealed class GargleSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly double _phaseIncrement;
    private double _phase;
    private readonly bool _square;

    public GargleSampleProvider(ISampleProvider source, float rateHz, bool squareWave)
    {
        _source = source;
        _square = squareWave;
        _phaseIncrement = 2 * Math.PI * Math.Clamp(rateHz, 0.1f, 1000f) / source.WaveFormat.SampleRate;
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            double lfo = Math.Sin(_phase);
            float mod = _square ? (lfo >= 0 ? 1f : 0f) : (float)((lfo + 1.0) / 2.0);
            buffer[offset + i] *= mod;
            _phase += _phaseIncrement;
            if (_phase > 2 * Math.PI) _phase -= 2 * Math.PI;
        }
        return n;
    }
}

/// <summary>3-band equalizer (low-shelf / peaking-mid / high-shelf) built
/// directly on NAudio's own NAudio.Dsp.BiQuadFilter -- a real NAudio
/// primitive (verified via reflection against the installed NAudio.Core
/// 2.3.0 assembly: LowShelf/PeakingEQ/HighShelf all exist with the exact
/// signatures used below), not a hand-rolled filter. Fixed band centres
/// (200Hz / 1kHz / 4kHz) keep this a simple 3-knob tone control rather
/// than a full parametric EQ.</summary>
public sealed class EqualizerSampleProvider : ISampleProvider
{
    private readonly ISampleProvider _source;
    private readonly int _channels;
    private readonly BiQuadFilter[] _lowShelf;
    private readonly BiQuadFilter[] _midPeak;
    private readonly BiQuadFilter[] _highShelf;

    public EqualizerSampleProvider(ISampleProvider source, float bassDb, float midDb, float trebleDb)
    {
        _source = source;
        _channels = Math.Max(1, source.WaveFormat.Channels);
        float sr = source.WaveFormat.SampleRate;
        _lowShelf  = new BiQuadFilter[_channels];
        _midPeak   = new BiQuadFilter[_channels];
        _highShelf = new BiQuadFilter[_channels];
        for (int c = 0; c < _channels; c++)
        {
            _lowShelf[c]  = BiQuadFilter.LowShelf(sr, 200f, 0.707f, Math.Clamp(bassDb, -24f, 24f));
            _midPeak[c]   = BiQuadFilter.PeakingEQ(sr, 1000f, 1.0f, Math.Clamp(midDb, -24f, 24f));
            _highShelf[c] = BiQuadFilter.HighShelf(sr, 4000f, 0.707f, Math.Clamp(trebleDb, -24f, 24f));
        }
    }

    public WaveFormat WaveFormat => _source.WaveFormat;

    public int Read(float[] buffer, int offset, int count)
    {
        int n = _source.Read(buffer, offset, count);
        for (int i = 0; i < n; i++)
        {
            int ch = i % _channels;
            float x = buffer[offset + i];
            x = _lowShelf[ch].Transform(x);
            x = _midPeak[ch].Transform(x);
            x = _highShelf[ch].Transform(x);
            buffer[offset + i] = x;
        }
        return n;
    }
}

/// <summary>Chains whichever effects are enabled in <paramref name="settings"/>
/// onto <paramref name="source"/>, in a fixed pedalboard-style order:
/// Compression → Distortion → Gargle → Flanger → Chorus → Equalizer →
/// Echo → Reverb (dynamics and character effects first, tone shaping next,
/// time-based ambience last so delay/reverb tails carry the fully-shaped
/// signal rather than a raw one). Returns <paramref name="source"/>
/// unchanged when nothing is enabled -- no wrapper objects, no extra
/// Read() calls.</summary>
public static class EffectsChainBuilder
{
    public static ISampleProvider Apply(ISampleProvider source, VoiceEffectSettings? settings)
    {
        if (settings is null || settings.IsNoOp) return source;
        ISampleProvider chain = source;

        if (settings.CompressionEnabled && settings.Compression is { } comp)
            chain = new CompressorSampleProvider(chain, comp.ThresholdDb, comp.Ratio);

        if (settings.DistortionEnabled && settings.Distortion is { } dist)
            chain = new DistortionSampleProvider(chain, dist.GainDb, dist.Edge);

        if (settings.GargleEnabled && settings.Gargle is { } gargle)
            chain = new GargleSampleProvider(chain, gargle.RateHz, gargle.SquareWave);

        if (settings.FlangerEnabled && settings.Flanger is { } flanger)
            chain = new FlangerSampleProvider(chain, flanger.Mix, flanger.DepthMs, flanger.RateHz, flanger.Feedback);

        if (settings.ChorusEnabled && settings.Chorus is { } chorus)
            chain = new ChorusSampleProvider(chain, chorus.Mix, chorus.DepthMs, chorus.RateHz, chorus.Feedback);

        if (settings.EqualizerEnabled && settings.Equalizer is { } eq)
            chain = new EqualizerSampleProvider(chain, eq.BassDb, eq.MidDb, eq.TrebleDb);

        if (settings.EchoEnabled && settings.Echo is { } echo)
            chain = new EchoSampleProvider(chain, echo.DelayMs, echo.Feedback, echo.Mix);

        if (settings.ReverbEnabled && settings.Reverb is { } reverb)
            chain = new SimpleReverbSampleProvider(chain, reverb.Mix, reverb.RoomSize);

        return chain;
    }
}
