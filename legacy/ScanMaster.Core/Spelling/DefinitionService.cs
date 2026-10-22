// Offline word definitions from a bundled WordNet 3.x database (tools/wordnet/dict/).
// Used to show a short meaning next to each spelling suggestion in the editor context
// menu. English only (WordNet is English). Degrades gracefully when not installed.
//
// WordNet data files (public domain–style WordNet license):
//   index.<pos>  : "lemma pos synset_cnt p_cnt [ptrs] sense_cnt tagsense_cnt off1 off2 …"
//   data.<pos>   : at byte offset offN: "off lex ss_type w_cnt … | gloss"
// The first synset's gloss (definition part, before any ';' examples) is the meaning.

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace ScanMaster.Core.Spelling;

public sealed class DefinitionService
{
    private static readonly (string file, char pos)[] PosFiles =
    {
        ("index.noun", 'n'), ("index.verb", 'v'), ("index.adj", 'a'), ("index.adv", 'r'),
    };

    private readonly string? _dictDir;
    private readonly ConcurrentDictionary<string, string?> _cache = new(StringComparer.OrdinalIgnoreCase);
    private Dictionary<string, (char pos, long off)>? _index;
    private readonly object _gate = new();

    public DefinitionService(string? dictDir = null)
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

    /// <summary>Returns a short one-line definition for the word, or null if unknown
    /// or WordNet is not installed. Thread-safe; results are cached.</summary>
    public string? ShortMeaning(string word)
    {
        if (_dictDir is null || string.IsNullOrWhiteSpace(word)) return null;
        return _cache.GetOrAdd(word.Trim(), Lookup);
    }

    private string? Lookup(string word)
    {
        try
        {
            EnsureIndex();
            var key = word.ToLowerInvariant().Replace(' ', '_');
            if (_index!.TryGetValue(key, out var e))
                return Shorten(ReadGloss(e.pos, e.off));
        }
        catch { /* corrupt/missing data — no meaning */ }
        return null;
    }

    private void EnsureIndex()
    {
        if (_index is not null) return;
        lock (_gate)
        {
            if (_index is not null) return;
            var map = new Dictionary<string, (char, long)>(StringComparer.Ordinal);
            foreach (var (file, pos) in PosFiles)
            {
                var path = Path.Combine(_dictDir!, file);
                if (!File.Exists(path)) continue;
                foreach (var line in File.ReadLines(path))
                {
                    if (line.Length == 0 || line[0] == ' ') continue; // skip header
                    var t = line.Split(' ');
                    if (t.Length < 5) continue;
                    // synset_cnt is t[2]; the last synset_cnt tokens are offsets.
                    if (!int.TryParse(t[2], out var cnt) || cnt < 1) continue;
                    var lemma = t[0];
                    if (map.ContainsKey(lemma)) continue;     // keep first (noun preferred by order)
                    if (!long.TryParse(t[^cnt], out var off)) continue;
                    map[lemma] = (pos, off);
                }
            }
            _index = map;
        }
    }

    private string ReadGloss(char pos, long offset)
    {
        var dataFile = pos switch
        {
            'n' => "data.noun", 'v' => "data.verb", 'a' => "data.adj", 'r' => "data.adv", _ => null
        };
        if (dataFile is null) return string.Empty;
        var path = Path.Combine(_dictDir!, dataFile);
        using var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        fs.Seek(offset, SeekOrigin.Begin);
        var sb = new StringBuilder();
        int b;
        while ((b = fs.ReadByte()) is >= 0 and not '\n')
            sb.Append((char)b);
        var line = sb.ToString();
        var bar = line.IndexOf('|');
        return bar >= 0 ? line[(bar + 1)..].Trim() : string.Empty;
    }

    private static string Shorten(string gloss)
    {
        if (string.IsNullOrWhiteSpace(gloss)) return string.Empty;
        // Drop usage examples (after the first ';') and cap length.
        var semi = gloss.IndexOf(';');
        var def  = (semi >= 0 ? gloss[..semi] : gloss).Trim();
        return def.Length > 80 ? def[..77].TrimEnd() + "…" : def;
    }
}
