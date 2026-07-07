// Phonemes -> ONNX input ids. Ported near-verbatim from piper1-gpl's
// phoneme_ids.py: BOS ("^") + PAD ("_"), then each phoneme id followed by
// a PAD id, then EOS ("$"). Unknown phonemes are skipped (matches the
// Python implementation's behaviour, which logs a warning and continues).

using System.Collections.Generic;

namespace ScanMaster.Core.Speech.Piper;

public static class PiperTokenizer
{
    private const string Bos = "^";
    private const string Eos = "$";
    private const string Pad = "_";

    public static long[] PhonemesToIds(IReadOnlyList<string> phonemes, IReadOnlyDictionary<string, int[]> idMap)
    {
        var ids = new List<long>();

        void AddSymbol(string symbol)
        {
            if (idMap.TryGetValue(symbol, out var mapped))
                foreach (var id in mapped) ids.Add(id);
        }

        AddSymbol(Bos);
        AddSymbol(Pad);

        foreach (var phoneme in phonemes)
        {
            if (!idMap.ContainsKey(phoneme)) continue;
            AddSymbol(phoneme);
            AddSymbol(Pad);
        }

        AddSymbol(Eos);

        return ids.ToArray();
    }
}
