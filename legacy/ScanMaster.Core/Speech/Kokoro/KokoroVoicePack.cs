// Reads Kokoro's voices-v1.0.bin — an NPZ file (a plain ZIP archive of
// .npy arrays, one per voice, each shaped (510, 1, 256) float32: 510
// possible token-length "buckets", each holding a 256-dim style vector
// selected by the input's token count). No NumPy dependency needed — NPZ
// is just a ZIP, and .npy's header is a small fixed-format text preamble
// this class parses directly.

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Text.RegularExpressions;

namespace ScanMaster.Core.Speech.Kokoro;

public sealed class KokoroVoicePack
{
    // (rows=510, cols=256) float32 per voice; row index = token count (0..509).
    private readonly Dictionary<string, float[][]> _voices = new(StringComparer.OrdinalIgnoreCase);

    public IReadOnlyCollection<string> VoiceIds => _voices.Keys;

    public static KokoroVoicePack Load(string path)
    {
        var pack = new KokoroVoicePack();
        using var zip = ZipFile.OpenRead(path);
        foreach (var entry in zip.Entries)
        {
            if (!entry.Name.EndsWith(".npy", StringComparison.OrdinalIgnoreCase)) continue;
            var voiceId = entry.Name[..^4];
            using var stream = entry.Open();
            using var ms = new MemoryStream();
            stream.CopyTo(ms);
            pack._voices[voiceId] = ParseNpy(ms.ToArray());
        }
        return pack;
    }

    /// <summary>Returns the [256] style vector for <paramref name="voiceId"/>
    /// at the given token count, clamped to the pack's available rows
    /// (kokoro-onnx does the same: <c>voice[len(tokens)]</c>, and the model
    /// is only ever exercised with sequences shorter than the pack's 510
    /// rows in practice — clamping is a defensive fallback, not the normal path).</summary>
    public float[] StyleFor(string voiceId, int tokenCount)
    {
        if (!_voices.TryGetValue(voiceId, out var rows))
            throw new KeyNotFoundException($"Unknown Kokoro voice '{voiceId}'.");
        var row = Math.Clamp(tokenCount, 0, rows.Length - 1);
        return rows[row];
    }

    private static float[][] ParseNpy(byte[] bytes)
    {
        // Magic: \x93NUMPY, then 1-byte major/minor version, then a
        // little-endian header-length field (2 bytes for v1.x, 4 for v2.x+),
        // then an ASCII Python-dict-literal header padded with spaces and a
        // trailing '\n'.
        if (bytes.Length < 10 || bytes[0] != 0x93 || Encoding.ASCII.GetString(bytes, 1, 5) != "NUMPY")
            throw new InvalidDataException("Not a valid .npy file.");
        byte major = bytes[6];
        int headerLenSize = major >= 2 ? 4 : 2;
        int headerLen = headerLenSize == 2
            ? BitConverter.ToUInt16(bytes, 8)
            : (int)BitConverter.ToUInt32(bytes, 8);
        int headerStart = 8 + headerLenSize;
        var header = Encoding.ASCII.GetString(bytes, headerStart, headerLen);
        int dataStart = headerStart + headerLen;

        var descrMatch = Regex.Match(header, "'descr':\\s*'([^']+)'");
        var shapeMatch = Regex.Match(header, "'shape':\\s*\\(([^)]*)\\)");
        if (!descrMatch.Success || !shapeMatch.Success)
            throw new InvalidDataException("Could not parse .npy header: " + header);
        if (descrMatch.Groups[1].Value != "<f4")
            throw new NotSupportedException($"Unsupported .npy dtype '{descrMatch.Groups[1].Value}' (expected float32).");

        var dims = Array.ConvertAll(
            shapeMatch.Groups[1].Value.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries),
            int.Parse);
        if (dims.Length != 3 || dims[1] != 1)
            throw new NotSupportedException($"Unexpected Kokoro voice shape ({string.Join(",", dims)}); expected (N, 1, 256).");

        int rows = dims[0], cols = dims[2];
        var result = new float[rows][];
        int offset = dataStart;
        for (int r = 0; r < rows; r++)
        {
            var row = new float[cols];
            Buffer.BlockCopy(bytes, offset, row, 0, cols * sizeof(float));
            offset += cols * sizeof(float);
            result[r] = row;
        }
        return result;
    }
}
