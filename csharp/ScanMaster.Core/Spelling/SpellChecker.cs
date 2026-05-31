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

    public SpellChecker(string lang = "en_US", string? dictDir = null)
    {
        _lang   = lang;
        dictDir ??= Path.Combine(AppContext.BaseDirectory, "tools", "dictionaries");
        var affPath = Path.Combine(dictDir, lang, $"{lang}.aff");
        var dicPath = Path.Combine(dictDir, lang, $"{lang}.dic");

        if (File.Exists(affPath) && File.Exists(dicPath))
        {
            try { _wordList = WordList.CreateFromFiles(dicPath, affPath); }
            catch { /* malformed dictionary — degrade gracefully */ }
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
