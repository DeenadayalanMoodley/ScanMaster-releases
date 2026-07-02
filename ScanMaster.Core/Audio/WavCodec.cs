// Minimal WAV (RIFF/PCM) reader + writer and a linear resampler, used by the
// audio-export pipeline to normalise the differently-formatted output of the
// three speech engines (SAPI5, WinRT, Supertonic) into a single mono float
// stream that ffmpeg then encodes.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace ScanMaster.Core.Audio;

/// <summary>Mono PCM audio as normalised float samples in [-1, 1].</summary>
public sealed record RenderedAudio(float[] Samples, int SampleRate)
{
    public double Duration => SampleRate > 0 ? (double)Samples.Length / SampleRate : 0;

    public static RenderedAudio Empty(int sampleRate) => new(Array.Empty<float>(), sampleRate);
}

public static class WavCodec
{
    /// <summary>Parses a RIFF/WAVE byte buffer into mono float samples.
    /// Supports 8/16/24/32-bit PCM and 32-bit IEEE float; stereo is down-mixed.</summary>
    public static RenderedAudio Read(byte[] wav)
    {
        using var ms = new MemoryStream(wav);
        using var r  = new BinaryReader(ms, Encoding.ASCII);

        if (new string(r.ReadChars(4)) != "RIFF") throw new InvalidDataException("Not a RIFF file");
        r.ReadInt32();                                   // file size
        if (new string(r.ReadChars(4)) != "WAVE") throw new InvalidDataException("Not a WAVE file");

        int    channels = 1, sampleRate = 24000, bits = 16, audioFormat = 1;
        byte[] data = Array.Empty<byte>();

        while (ms.Position + 8 <= ms.Length)
        {
            string id   = new string(r.ReadChars(4));
            int    size = r.ReadInt32();
            long   next = ms.Position + size + (size & 1);   // chunks are word-aligned

            if (id == "fmt ")
            {
                audioFormat = r.ReadInt16();
                channels    = r.ReadInt16();
                sampleRate  = r.ReadInt32();
                r.ReadInt32();                               // byte rate
                r.ReadInt16();                               // block align
                bits        = r.ReadInt16();
            }
            else if (id == "data")
            {
                data = r.ReadBytes(size);
            }

            if (next <= ms.Position) break;
            ms.Position = Math.Min(next, ms.Length);
        }

        if (channels < 1) channels = 1;
        var interleaved = DecodeSamples(data, bits, audioFormat);
        var mono        = Downmix(interleaved, channels);
        return new RenderedAudio(mono, sampleRate);
    }

    private static float[] DecodeSamples(byte[] data, int bits, int audioFormat)
    {
        switch (bits)
        {
            case 8:   // unsigned PCM
            {
                var s = new float[data.Length];
                for (int i = 0; i < data.Length; i++) s[i] = (data[i] - 128) / 128f;
                return s;
            }
            case 16:
            {
                int n = data.Length / 2;
                var s = new float[n];
                for (int i = 0; i < n; i++)
                    s[i] = (short)(data[i * 2] | (data[i * 2 + 1] << 8)) / 32768f;
                return s;
            }
            case 24:
            {
                int n = data.Length / 3;
                var s = new float[n];
                for (int i = 0; i < n; i++)
                {
                    int v = data[i * 3] | (data[i * 3 + 1] << 8) | (data[i * 3 + 2] << 16);
                    if ((v & 0x800000) != 0) v |= unchecked((int)0xFF000000);   // sign-extend
                    s[i] = v / 8388608f;
                }
                return s;
            }
            case 32:
            {
                int n = data.Length / 4;
                var s = new float[n];
                for (int i = 0; i < n; i++)
                {
                    int v = data[i * 4] | (data[i * 4 + 1] << 8) | (data[i * 4 + 2] << 16) | (data[i * 4 + 3] << 24);
                    s[i] = audioFormat == 3 ? BitConverter.Int32BitsToSingle(v) : v / 2147483648f;
                }
                return s;
            }
            default:
                throw new NotSupportedException($"Unsupported WAV bit depth: {bits}");
        }
    }

    private static float[] Downmix(float[] interleaved, int channels)
    {
        if (channels <= 1) return interleaved;
        int frames = interleaved.Length / channels;
        var mono   = new float[frames];
        for (int f = 0; f < frames; f++)
        {
            float sum = 0;
            for (int c = 0; c < channels; c++) sum += interleaved[f * channels + c];
            mono[f] = sum / channels;
        }
        return mono;
    }

    /// <summary>Linear-interpolation resample of mono float samples.</summary>
    public static float[] Resample(float[] src, int srcRate, int dstRate)
    {
        if (srcRate == dstRate || src.Length == 0) return src;
        long outLen = (long)src.Length * dstRate / srcRate;
        // Array-size conversions from a non-int type are checked by the C#
        // spec regardless of context, so this would otherwise surface as a
        // bare "Arithmetic operation resulted in an overflow" with no
        // indication of which buffer or how big. Callers are expected to
        // render/resample in bounded chunks (see AudioExporter's segment
        // flush) — if this still trips, something upstream fed one enormous
        // buffer through in a single call.
        if (outLen > int.MaxValue)
            throw new InvalidOperationException(
                $"Audio buffer too large to resample in one call ({outLen:N0} samples, " +
                $"{srcRate}→{dstRate} Hz). Render or resample in smaller chunks.");
        var outBuf = new float[outLen];
        double ratio = (double)srcRate / dstRate;
        for (long i = 0; i < outLen; i++)
        {
            double pos = i * ratio;
            int    i0  = (int)pos;
            int    i1  = Math.Min(i0 + 1, src.Length - 1);
            float  frac = (float)(pos - i0);
            outBuf[i] = src[i0] + (src[i1] - src[i0]) * frac;
        }
        return outBuf;
    }

    /// <summary>Writes 16-bit mono PCM WAV to a file.</summary>
    public static void WriteFile(string path, float[] samples, int sampleRate)
    {
        using var fs = new FileStream(path, FileMode.Create, FileAccess.Write);
        Write(fs, samples, sampleRate);
    }

    /// <summary>Writes a 16-bit mono PCM WAV (RIFF) to <paramref name="stream"/>.</summary>
    public static void Write(Stream stream, float[] samples, int sampleRate)
    {
        const int channels = 1, bitsPerSample = 16;
        int byteRate = sampleRate * channels * bitsPerSample / 8;
        // Compute in long first — `samples.Length * bitsPerSample` as plain
        // int arithmetic silently wraps to a bogus (often negative) header
        // value for a long WAV instead of failing loudly. Segment flushing
        // upstream (AudioExporter) keeps this well under the WAV format's
        // own ~4 GB data-size ceiling in practice, but fail clearly if it
        // ever isn't.
        long dataSizeLong = (long)samples.Length * bitsPerSample / 8;
        if (dataSizeLong > int.MaxValue)
            throw new InvalidOperationException(
                $"WAV segment too large to write ({samples.Length:N0} samples, " +
                $"{dataSizeLong:N0} bytes). Render in smaller chunks.");
        int dataSize = (int)dataSizeLong;
        using var w  = new BinaryWriter(stream, Encoding.ASCII, leaveOpen: true);

        w.Write(Encoding.ASCII.GetBytes("RIFF"));
        w.Write(36 + dataSize);
        w.Write(Encoding.ASCII.GetBytes("WAVE"));
        w.Write(Encoding.ASCII.GetBytes("fmt "));
        w.Write(16);
        w.Write((short)1);
        w.Write((short)channels);
        w.Write(sampleRate);
        w.Write(byteRate);
        w.Write((short)(channels * bitsPerSample / 8));
        w.Write((short)bitsPerSample);
        w.Write(Encoding.ASCII.GetBytes("data"));
        w.Write(dataSize);
        foreach (var s in samples)
        {
            float c = Math.Max(-1f, Math.Min(1f, s));
            w.Write((short)(c * 32767));
        }
    }

    /// <summary>Returns a buffer of silence at the given sample rate.</summary>
    public static float[] Silence(int sampleRate, double seconds)
        => new float[Math.Max(0, (int)(sampleRate * seconds))];
}
