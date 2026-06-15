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
    private static (string? aff, string? dic) ResolveFiles(string dictDir, string lang)
    {
        foreach (var name in CandidateNames(lang))
        {
            var folder = Path.Combine(dictDir, name);
            var aff    = Path.Combine(folder, name + ".aff");
            var dic    = Path.Combine(folder, name + ".dic");
            if (File.Exists(aff) && File.Exists(dic)) return (aff, dic);
        }
        return (null, null);
    }

    private static IEnumerable<string> CandidateNames(string lang)
    {
        if (string.IsNullOrWhiteSpace(lang)) yield break;
        yield return lang;                            // en-US
        if (lang.Contains('-')) yield return lang.Replace('-', '_'); // en_US
        if (lang.Contains('_')) yield return lang.Replace('_', '-'); // en-US (from en_US)
        var cut = lang.IndexOfAny(new[] { '-', '_' });
        if (cut > 0) yield return lang[..cut];        // en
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
