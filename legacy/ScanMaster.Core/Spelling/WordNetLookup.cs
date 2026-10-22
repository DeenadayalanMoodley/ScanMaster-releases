// Full WordNet 3.x query service for the Dictionary tool.
//
// DefinitionService.cs is a one-shot lookup ("give me the first gloss for word X")
// used by the spell-check suggestion menu. WordNetLookup is the richer view that
// the Tools > Dictionary dialog drives: every sense across all parts of speech,
// plus synonyms, antonyms, hypernyms, hyponyms, and example sentences.
//
// WordNet file format (briefly):
//   index.<pos>  line: lemma pos synset_cnt p_cnt [ptrs ...] sense_cnt tagsense_cnt off1 off2 ...
//   data.<pos>   line at byte offset off: off lex ss_type w_cnt word lex_id [word lex_id]... p_cnt [ptr ...] | gloss
//   Each ptr is: ptr_symbol synset_offset pos source/target(hex)
//
// Pointer symbols we care about:
//   "!"  antonym   — opposite meaning (same POS)
//   "@"  hypernym  — broader category (e.g. "vehicle" for "car")
//   "@i" instance hypernym
//   "~"  hyponym   — narrower term  (e.g. "sedan" for "car")
//   "~i" instance hyponym
//   "&"  similar-to (adjectives only) — used to surface near-synonyms
//
// Synonyms come from the word list inside the synset itself (multiple lemmas
// sharing one synset = they mean the same thing).

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;

namespace ScanMaster.Core.Spelling;

public sealed class WordNetLookup
{
    public enum Pos { Noun, Verb, Adjective, Adverb }

    public sealed record Sense(
        Pos Pos,
        string Definition,
        IReadOnlyList<string> Examples,
        IReadOnlyList<string> Synonyms,
        IReadOnlyList<string> Antonyms,
        IReadOnlyList<string> Hypernyms,
        IReadOnlyList<string> Hyponyms);

    public sealed record WordEntry(string Word, IReadOnlyList<Sense> Senses);

    private readonly string? _dictDir;
    private readonly object _gate = new();
    // lemma -> list of (pos, synset_offset). Multiple offsets per lemma cover
    // all distinct senses; DefinitionService only kept the first.
    private Dictionary<string, List<(Pos pos, long off)>>? _index;

    public WordNetLookup(string? dictDir = null)
    {
        if (dictDir is null)
        {
            var root = Path.Combine(AppPaths.HomeDirectory, "tools", "wordnet");
            var withDict = Path.Combine(root, "dict");
            dictDir = Directory.Exists(withDict) ? withDict : root;
        }
        _dictDir = Directory.Exists(dictDir) && File.Exists(Path.Combine(dictDir, "index.noun"))
            ? dictDir : null;
    }

    public bool Available => _dictDir is not null;

    public WordEntry? Lookup(string word)
    {
        if (_dictDir is null || string.IsNullOrWhiteSpace(word)) return null;
        try
        {
            EnsureIndex();
            var key = word.Trim().ToLowerInvariant().Replace(' ', '_');
            if (!_index!.TryGetValue(key, out var entries)) return null;

            var senses = new List<Sense>();
            foreach (var (pos, off) in entries)
            {
                try
                {
                    var s = ReadSense(pos, off);
                    if (s is not null) senses.Add(s);
                }
                catch (Exception ex)
                {
                    // One malformed synset shouldn't lose the entire entry.
                    ScanMaster.Core.Logging.AppLogger.Warn("WordNet",
                        "Failed parsing {0} synset at offset {1}: {2}", pos, off, ex.Message);
                }
            }
            return senses.Count == 0 ? null : new WordEntry(word.Trim(), senses);
        }
        catch (Exception ex)
        {
            ScanMaster.Core.Logging.AppLogger.Warn("WordNet", "Lookup({0}) threw: {1}", word, ex.Message);
            return null;
        }
    }

    private static readonly (string file, Pos pos)[] PosFiles =
    {
        ("index.noun", Pos.Noun),
        ("index.verb", Pos.Verb),
        ("index.adj",  Pos.Adjective),
        ("index.adv",  Pos.Adverb),
    };

    private void EnsureIndex()
    {
        if (_index is not null) return;
        lock (_gate)
        {
            if (_index is not null) return;
            var map = new Dictionary<string, List<(Pos, long)>>(StringComparer.Ordinal);
            foreach (var (file, pos) in PosFiles)
            {
                var path = Path.Combine(_dictDir!, file);
                if (!File.Exists(path)) continue;
                foreach (var line in File.ReadLines(path))
                {
                    if (line.Length == 0 || line[0] == ' ') continue; // skip header
                    var t = line.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
                    // lemma pos synset_cnt p_cnt [ptr_symbols] sense_cnt tagsense_cnt synset_offset...
                    if (t.Length < 5) continue;
                    if (!int.TryParse(t[2], out var synsetCnt) || synsetCnt < 1) continue;
                    // The last synsetCnt tokens are the offsets.
                    var lemma = t[0];
                    if (!map.TryGetValue(lemma, out var bucket))
                    {
                        bucket = new List<(Pos, long)>(synsetCnt);
                        map[lemma] = bucket;
                    }
                    for (int k = t.Length - synsetCnt; k < t.Length; k++)
                    {
                        if (long.TryParse(t[k], out var off)) bucket.Add((pos, off));
                    }
                }
            }
            _index = map;
        }
    }

    private Sense? ReadSense(Pos pos, long offset)
    {
        var line = ReadSenseLine(pos, offset);
        if (string.IsNullOrEmpty(line)) return null;

        // Split definition from header.
        var bar = line.IndexOf('|');
        var header = bar >= 0 ? line[..bar].Trim() : line.Trim();
        var rawGloss = bar >= 0 ? line[(bar + 1)..].Trim() : string.Empty;

        // Header tokens: synset_offset lex_filenum ss_type w_cnt word lex_id [word lex_id]... p_cnt [ptr ...]
        var t = header.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        int idx = 4; // after synset_offset, lex_filenum, ss_type, w_cnt
        if (t.Length < 4) return null;
        if (!int.TryParse(t[3], System.Globalization.NumberStyles.HexNumber,
                          System.Globalization.CultureInfo.InvariantCulture, out var wCnt)) return null;

        var synonyms = new List<string>();
        for (int i = 0; i < wCnt && idx + 1 < t.Length; i++, idx += 2)
        {
            synonyms.Add(t[idx].Replace('_', ' '));
            // skip lex_id at idx+1
        }

        if (idx >= t.Length || !int.TryParse(t[idx], out var pCnt)) pCnt = 0;
        idx++;

        var antonyms  = new List<string>();
        var hypernyms = new List<string>();
        var hyponyms  = new List<string>();

        for (int p = 0; p < pCnt && idx + 3 < t.Length; p++, idx += 4)
        {
            var sym = t[idx];
            if (!long.TryParse(t[idx + 1], out var targetOff)) continue;
            var targetPosChar = t[idx + 2];
            var targetPos = targetPosChar switch
            {
                "n" => Pos.Noun, "v" => Pos.Verb, "a" or "s" => Pos.Adjective, "r" => Pos.Adverb,
                _   => pos,
            };

            // Resolve target synset's first word as a representative label.
            var targetWord = ReadFirstWord(targetPos, targetOff);
            if (targetWord is null) continue;

            switch (sym)
            {
                case "!":            antonyms.Add(targetWord);  break;
                case "@": case "@i": hypernyms.Add(targetWord); break;
                case "~": case "~i": hyponyms.Add(targetWord);  break;
                case "&":            synonyms.Add(targetWord);  break;  // adjective "similar to"
            }
        }

        // Examples are inside the gloss after ';' splits.
        var examples = new List<string>();
        string definition = rawGloss;
        var firstSemi = rawGloss.IndexOf(';');
        if (firstSemi >= 0)
        {
            definition = rawGloss[..firstSemi].Trim();
            foreach (var part in rawGloss[(firstSemi + 1)..].Split(';', StringSplitOptions.RemoveEmptyEntries))
            {
                var s = part.Trim().Trim('"');
                if (s.Length > 0) examples.Add(s);
            }
        }

        // Dedup, preserving first-occurrence order.
        return new Sense(
            pos,
            definition,
            examples,
            Dedup(synonyms),
            Dedup(antonyms),
            Dedup(hypernyms),
            Dedup(hyponyms));
    }

    private string ReadSenseLine(Pos pos, long offset)
    {
        var dataFile = pos switch
        {
            Pos.Noun => "data.noun", Pos.Verb => "data.verb",
            Pos.Adjective => "data.adj", Pos.Adverb => "data.adv",
            _ => null,
        };
        if (dataFile is null) return string.Empty;
        var path = Path.Combine(_dictDir!, dataFile);
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        fs.Seek(offset, SeekOrigin.Begin);
        var sb = new StringBuilder();
        int b;
        while ((b = fs.ReadByte()) is >= 0 and not '\n')
            sb.Append((char)b);
        return sb.ToString();
    }

    private string? ReadFirstWord(Pos pos, long offset)
    {
        var line = ReadSenseLine(pos, offset);
        if (string.IsNullOrEmpty(line)) return null;
        var bar = line.IndexOf('|');
        var header = bar >= 0 ? line[..bar].Trim() : line.Trim();
        var t = header.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        // The first word lemma is at token index 4 (after offset, lex, ss_type, w_cnt).
        if (t.Length < 5) return null;
        return t[4].Replace('_', ' ');
    }

    private static IReadOnlyList<string> Dedup(IEnumerable<string> source)
    {
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var list = new List<string>();
        foreach (var s in source)
        {
            if (string.IsNullOrWhiteSpace(s)) continue;
            if (seen.Add(s)) list.Add(s);
        }
        return list;
    }
}
