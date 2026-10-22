// Loads misaki's US-English pronunciation dictionaries (us_gold.json /
// us_silver.json, Apache-2.0, https://pypi.org/project/misaki/) — ported
// from misaki/en.py's Lexicon class. Entries are either a plain IPA string
// or a tag-keyed dictionary (a word whose pronunciation depends on its
// part of speech, e.g. "read" as NOUN vs VERB), always with a "DEFAULT"
// fallback.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;

namespace ScanMaster.Core.Speech.Kokoro;

/// <summary>One dictionary entry: either a single pronunciation, or a
/// tag-dependent set of pronunciations (misaki's dict-valued entries).</summary>
public sealed class KokoroLexiconEntry
{
    public string? Simple;
    public Dictionary<string, string?>? Tagged;

    public static KokoroLexiconEntry FromJson(JsonElement el)
    {
        if (el.ValueKind == JsonValueKind.String)
            return new KokoroLexiconEntry { Simple = el.GetString() };

        var tagged = new Dictionary<string, string?>();
        foreach (var prop in el.EnumerateObject())
            tagged[prop.Name] = prop.Value.ValueKind == JsonValueKind.Null ? null : prop.Value.GetString();
        return new KokoroLexiconEntry { Tagged = tagged };
    }
}

public static class KokoroLexiconData
{
    /// <summary>Directory containing us_gold.json / us_silver.json, resolved
    /// relative to the running app (mirrors the WordNet/Hunspell dictionary
    /// bundling convention already used elsewhere in ScanMaster).</summary>
    public static string DataDir => Path.Combine(AppContext.BaseDirectory, "data", "kokoro");

    public static Dictionary<string, KokoroLexiconEntry> LoadGold() => Load("us_gold.json");
    public static Dictionary<string, KokoroLexiconEntry> LoadSilver() => Load("us_silver.json");

    private static Dictionary<string, KokoroLexiconEntry> Load(string fileName)
    {
        var path = Path.Combine(DataDir, fileName);
        var result = new Dictionary<string, KokoroLexiconEntry>();
        if (!File.Exists(path)) return result;

        using var doc = JsonDocument.Parse(File.ReadAllText(path));
        foreach (var prop in doc.RootElement.EnumerateObject())
            result[prop.Name] = KokoroLexiconEntry.FromJson(prop.Value);
        return result;
    }
}
