// Spell checker using WeCantSpell.Hunspell.
// Requires Hunspell dictionary files (.aff + .dic) in tools/dictionaries/<lang>/.
// Falls back gracefully when dictionaries are not installed.
//
// Standard dictionary format: OpenOffice/LibreOffice .aff/.dic files
// Download from: https://cgit.freedesktop.org/libreoffice/dictionaries

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using WeCantSpell.Hunspell;

namespace ScanMaster.Core.Spelling;

public sealed class SpellChecker : IDisposable
{
    private WordList? _wordList;
    private readonly string _lang;

    public bool Available => _wordList is not null;
    public string Language => _lang;

    public SpellChecker(string lang = "en", string? dictDir = null)
    {
        _lang = lang;
        // Resolve relative to the portable HOME directory (parent of app\ in the
        // dist, or the build folder in dev) — NOT AppContext.BaseDirectory, which is
        // the app\ subfolder in the release layout and would miss tools\.
        dictDir ??= Path.Combine(AppPaths.HomeDirectory, "tools", "dictionaries");

        var (affPath, dicPath) = ResolveFiles(dictDir, lang);
        if (affPath is not null && dicPath is not null)
        {
            try { _wordList = WordList.CreateFromFiles(dicPath, affPath); }
            catch { /* malformed dictionary — degrade gracefully */ }
        }
    }

    /// <summary>The directory probed for dictionaries (for diagnostics/messages).</summary>
    public static string DefaultDictionaryRoot
        => Path.Combine(AppPaths.HomeDirectory, "tools", "dictionaries");

    // Finds a <folder>/<stem>.aff + .dic pair for the language tag, tolerating both
    // hyphen and underscore forms and falling back to the base subtag. Folder name and
    // file stem are assumed equal (e.g. en-US/en-US.aff, en_US/en_US.aff, en/en.aff).
    // When a base-subtag request ("en") has no bare folder, picks the first installed
    // regional variant ("en-US", "en-GB", …) so the default prefs.spell_lang="en" works.
    private static (string? aff, string? dic) ResolveFiles(string dictDir, string lang)
    {
        foreach (var name in CandidateNames(dictDir, lang))
        {
            var folder = Path.Combine(dictDir, name);
            if (!Directory.Exists(folder)) continue;
            // LibreOffice ships en-GB/en_GB.aff (folder hyphen, file underscore),
            // so try both stem forms; fall back to any .aff/.dic pair in the folder.
            foreach (var stem in new[] { name, name.Replace('-', '_'), name.Replace('_', '-') }.Distinct())
            {
                var aff = Path.Combine(folder, stem + ".aff");
                var dic = Path.Combine(folder, stem + ".dic");
                if (File.Exists(aff) && File.Exists(dic)) return (aff, dic);
            }
            var anyAff = Directory.EnumerateFiles(folder, "*.aff").FirstOrDefault();
            if (anyAff is not null)
            {
                var anyDic = Path.ChangeExtension(anyAff, ".dic");
                if (File.Exists(anyDic)) return (anyAff, anyDic);
            }
        }
        return (null, null);
    }

    private static IEnumerable<string> CandidateNames(string dictDir, string lang)
    {
        if (string.IsNullOrWhiteSpace(lang)) yield break;
        yield return lang;                                           // en-US
        if (lang.Contains('-')) yield return lang.Replace('-', '_'); // en_US
        if (lang.Contains('_')) yield return lang.Replace('_', '-'); // en-US (from en_US)
        var cut = lang.IndexOfAny(new[] { '-', '_' });
        var baseTag = cut > 0 ? lang[..cut] : lang;
        if (cut > 0) yield return baseTag;                           // en

        // Regional fallback: pick any installed <baseTag>-* / <baseTag>_* folder.
        if (Directory.Exists(dictDir))
        {
            var prefixes = new[] { baseTag + "-", baseTag + "_" };
            foreach (var dir in Directory.EnumerateDirectories(dictDir).OrderBy(p => p))
            {
                var n = Path.GetFileName(dir);
                if (prefixes.Any(p => n.StartsWith(p, StringComparison.OrdinalIgnoreCase)))
                    yield return n;
            }
        }
    }

    /// <summary>True if the word is spelled correctly.</summary>
    public bool Check(string word)
        => _wordList is null || _wordList.Check(word);

    /// <summary>Returns spelling suggestions for a misspelled word.</summary>
    public IReadOnlyList<string> Suggest(string word)
    {
        if (_wordList is null) return Array.Empty<string>();
        var suggestions = _wordList.Suggest(word);
        return suggestions.ToList();
    }

    /// <summary>Add a word to the session dictionary.</summary>
    public void AddWord(string word)
        => _wordList?.Add(word);

    public void Dispose() { /* WordList in WeCantSpell.Hunspell v7 does not implement IDisposable */ }
}
