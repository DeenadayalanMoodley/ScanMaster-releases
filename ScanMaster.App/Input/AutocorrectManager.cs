// Autocorrect engine — mirrors scan_master/autocorrect.py.
// Applies trigger → replacement rules at word-boundary keystrokes
// (Space, Return, Tab).  Rules stored in SQLite.

using System;
using System.Collections.Generic;
using System.Windows.Documents;
using System.Windows.Input;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Input;

public class AutocorrectManager
{
    // trigger.ToLower() → replacement
    private Dictionary<string, string> _rules = new(StringComparer.OrdinalIgnoreCase);

    private static readonly HashSet<Key> _wordBoundaryKeys = new()
    {
        Key.Space, Key.Return, Key.Tab,
    };

    public AutocorrectManager(PreferencesDb? db = null)
    {
        if (db is not null) ReloadRules(db);
    }

    // -----------------------------------------------------------------
    // Rule management
    // -----------------------------------------------------------------

    public void ReloadRules(PreferencesDb db)
    {
        _rules.Clear();
        try
        {
            foreach (var (trigger, replacement) in db.GetAutocorrectRules())
                if (!string.IsNullOrEmpty(trigger))
                    _rules[trigger] = replacement;
        }
        catch { }
    }

    public void AddRule(string trigger, string replacement)
        => _rules[trigger.ToLowerInvariant()] = replacement;

    public void RemoveRule(string trigger)
        => _rules.Remove(trigger.ToLowerInvariant());

    public IReadOnlyDictionary<string, string> Rules => _rules;

    // -----------------------------------------------------------------
    // Apply at keypress
    // -----------------------------------------------------------------

    /// <summary>
    /// Call this on KeyDown in the editor.
    /// Returns true if a replacement was made (the caller should still
    /// let the boundary key through).
    /// </summary>
    public bool CheckAndApply(System.Windows.Controls.RichTextBox editor, KeyEventArgs e)
    {
        if (!_wordBoundaryKeys.Contains(e.Key)) return false;
        if (_rules.Count == 0) return false;

        var caret = editor.CaretPosition;
        if (caret is null) return false;

        // Read the word just before the caret
        var wordStart = caret.GetPositionAtOffset(-50, LogicalDirection.Backward)
                     ?? editor.Document.ContentStart;
        var preceding = new TextRange(wordStart, caret).Text;

        // Extract last word (split by whitespace)
        var parts = preceding.TrimEnd().Split(new[] { ' ', '\t', '\n', '\r' },
            StringSplitOptions.RemoveEmptyEntries);
        if (parts.Length == 0) return false;

        var lastWord = parts[^1];
        if (!_rules.TryGetValue(lastWord, out var replacement)) return false;

        // Replace the word in the document
        var wordEnd   = caret;
        var wordBegin = wordEnd.GetPositionAtOffset(-lastWord.Length);
        if (wordBegin is null) return false;

        var range = new TextRange(wordBegin, wordEnd);
        if (range.Text != lastWord) return false;  // safety check

        range.Text = replacement;
        // Move caret after replacement
        editor.CaretPosition = new TextRange(
            range.Start.GetPositionAtOffset(replacement.Length) ?? range.End,
            range.Start.GetPositionAtOffset(replacement.Length) ?? range.End).Start;

        return true;
    }
}
