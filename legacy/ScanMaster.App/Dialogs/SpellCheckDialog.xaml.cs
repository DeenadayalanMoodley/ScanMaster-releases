using System;
using System.Collections.Generic;
using System.Text;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Speech;
using ScanMaster.Core.Spelling;
using ScanMaster.Core.Preferences;
using System.IO;
using System.Linq;

namespace ScanMaster.App.Dialogs;

/// <summary>Phase 6 (Tier 2): rewritten against the native RichEdit editor's
/// own character-offset API (GetTextRange/ReplaceRange/Select) instead of
/// WPF TextPointer/TextRange -- the old version took the raw WPF RichTextBox
/// and manipulated it directly (selection, TextRange walks), which stopped
/// reflecting real content once both view modes migrated to the native
/// editor. The core algorithm (scan words, check each against Hunspell,
/// surface the first miss, offer suggestions/Ignore/Change/ChangeAll/Undo)
/// is unchanged -- only the editor-access layer changed, from TextPointer
/// walks to a single GetTextRange(0,-1) scan plus offset-based replace.</summary>
public partial class SpellCheckDialog : Window
{
    private readonly Editor.RichEdit.ScanMasterRichEditBox _editor;
    private SpellChecker  _checker;
    private readonly SpeechManager? _speech;
    private readonly PreferencesDb? _prefs;
    private bool _initialPopulating;
    // Session-scoped ignore list — cleared when the dialog closes so the next
    // F7 run re-flags previously-ignored words. Permanent additions go through
    // Add-to-dictionary (Hunspell personal dictionary), not this set.
    private readonly HashSet<string>            _ignored   = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, string> _changeAll = new(StringComparer.OrdinalIgnoreCase);

    // Undo stack for Change / Change All operations. Plain character offsets
    // instead of the old WPF version's TextPointer/TextRange -- unlike WPF
    // TextPointers (which stay valid across further document edits), an int
    // offset can drift if EARLIER text changes length. Not a real problem
    // here: only the top-of-stack (most recent) entry is ever used (Undo
    // deliberately doesn't do full rollback, matching the old code's own
    // documented choice), and _searchFrom always advances forward past the
    // current match before another Change happens, so the top entry's
    // offsets are never invalidated by a later one.
    private readonly Stack<UndoEntry> _undo = new();
    private sealed record UndoEntry(int Start, int ReplacedLength, string OriginalText, string? ChangeAllKey);

    private int  _searchFrom;
    private (int Start, int End)? _currentMatch;
    private CancellationTokenSource? _speakCts;

    public SpellCheckDialog(Editor.RichEdit.ScanMasterRichEditBox editor, SpellChecker checker,
        SpeechManager? speech = null, PreferencesDb? prefs = null)
    {
        _editor  = editor;
        _checker = checker;
        _speech  = speech;
        _prefs   = prefs;
        InitializeComponent();
        HelpDialog.BindF1(this, "spell_check");
        Loaded += (_, _) =>
        {
            PopulateLanguages(checker.Language);
            _searchFrom = 0;
            FindNext();
        };
    }

    // Enumerate every installed dictionary under tools/dictionaries/ and add it
    // to the LangCombo. Selecting a row rebuilds the SpellChecker with that lang
    // and re-runs FindNext so the new dialect immediately drives the next check.
    private sealed record LangChoice(string Tag, string Display);

    private void PopulateLanguages(string currentTag)
    {
        _initialPopulating = true;
        try
        {
            var root = SpellChecker.DefaultDictionaryRoot;
            var choices = new List<LangChoice>();
            if (Directory.Exists(root))
            {
                foreach (var dir in Directory.EnumerateDirectories(root).OrderBy(d => d))
                {
                    var name = Path.GetFileName(dir);
                    if (string.IsNullOrEmpty(name)) continue;
                    // Only list folders that actually have a .aff + .dic pair.
                    if (!Directory.EnumerateFiles(dir, "*.aff").Any()) continue;
                    choices.Add(new LangChoice(name, FriendlyName(name)));
                }
            }
            if (choices.Count == 0)
                choices.Add(new LangChoice(currentTag, FriendlyName(currentTag)));
            LangCombo.ItemsSource = choices;
            var match = choices.FirstOrDefault(c => string.Equals(c.Tag, currentTag, StringComparison.OrdinalIgnoreCase))
                     ?? choices.FirstOrDefault(c => c.Tag.StartsWith(currentTag.Split(new[]{'-','_'})[0], StringComparison.OrdinalIgnoreCase))
                     ?? choices[0];
            LangCombo.SelectedValue = match.Tag;
        }
        finally { _initialPopulating = false; }
    }

    private static string FriendlyName(string tag)
    {
        // Best-effort: ask .NET for the culture display name. If the tag is unknown
        // (e.g. weird Hunspell folder name), fall back to the raw tag.
        try
        {
            var c = System.Globalization.CultureInfo.GetCultureInfo(tag.Replace('_','-'));
            return c.DisplayName + "  (" + tag + ")";
        }
        catch { return tag; }
    }

    private void LangCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_initialPopulating) return;
        if (LangCombo.SelectedValue is not string tag) return;
        if (string.Equals(tag, _checker.Language, StringComparison.OrdinalIgnoreCase)) return;
        // Swap the checker and persist the choice in preferences (so next launch
        // remembers the dialect the user picked here).
        _checker = new SpellChecker(tag);
        _prefs?.SetSetting("prefs.spell_lang", tag);
        // Restart the scan from the beginning of the document under the new dictionary.
        _ignored.Clear();
        _changeAll.Clear();
        _searchFrom = 0;
        _currentMatch = null;
        StatusLabel.Text = "Language changed to " + tag + ". Restarting check...";
        FindNext();
    }

    // -----------------------------------------------------------------
    // Core logic
    // -----------------------------------------------------------------

    private void FindNext()
    {
        if (!_checker.Available)
        {
            StatusLabel.Text = $"Spell-check dictionary for '{_checker.Language}' is not installed.";
            SuggestionList.Items.Clear();
            return;
        }

        // Re-fetch text and re-split on every pass of the outer loop --
        // NOT the old WPF code's structure (that version iterated a single
        // pre-split word list start to finish, relying on TextPointer's own
        // auto-adjust-across-edits behavior when a ChangeAll auto-replace
        // fired mid-scan). Plain int offsets have no such auto-adjust: once
        // one auto-replace changes the text length, every LATER offset in a
        // stale pre-computed word list would point at the wrong place in
        // the live document -- a real corruption risk, not just a style
        // difference. Restarting the scan from the (now-advanced)
        // _searchFrom after each auto-replace keeps every offset fresh.
        while (true)
        {
            string fullText = _editor.GetTextRange(0, -1);
            var words = SplitWords(fullText);
            bool autoReplacedThisPass = false;

            foreach (var (word, offset) in words)
            {
                if (offset < _searchFrom) continue;
                if (string.IsNullOrWhiteSpace(word)) continue;
                var clean = word.Trim('\'', '-', ',', '.', '!', '?');
                if (clean.Length < 2) continue;

                if (_ignored.Contains(clean)) continue;

                if (_changeAll.TryGetValue(clean, out var auto))
                {
                    _editor.ReplaceRange(offset, offset + word.Length, auto);
                    _searchFrom = offset + auto.Length;
                    autoReplacedThisPass = true;
                    break; // restart the outer scan with fresh offsets
                }

                if (!_checker.Check(clean))
                {
                    int matchStart = offset;
                    int matchEnd   = offset + word.Length;
                    _currentMatch  = (matchStart, matchEnd);
                    _editor.Select(matchStart, matchEnd);
                    _searchFrom    = matchEnd;

                    UnknownBox.Text  = clean;
                    ChangeToBox.Text = clean;
                    ContextBox.Text  = ExtractParagraphText(fullText, matchStart);

                    SuggestionList.Items.Clear();
                    foreach (var s in _checker.Suggest(clean))
                        SuggestionList.Items.Add(s);
                    if (SuggestionList.Items.Count > 0)
                    {
                        SuggestionList.SelectedIndex = 0;
                        ChangeToBox.Text = (string)SuggestionList.Items[0];
                    }
                    StatusLabel.Text = $"Misspelled: '{clean}'";

                    // Focus the unknown word so the user can arrow-read it
                    // character by character before moving on.
                    UnknownBox.Focus();
                    UnknownBox.SelectAll();
                    return;
                }
            }

            if (!autoReplacedThisPass) break;
        }

        StatusLabel.Text  = "Spelling check complete.";
        UnknownBox.Text   = string.Empty;
        ContextBox.Text   = string.Empty;
        SuggestionList.Items.Clear();
    }

    /// <summary>Returns the text of the paragraph ('\r'-delimited) containing
    /// character offset <paramref name="pos"/>, for the Context box (and the
    /// "Speak context" button).</summary>
    private static string ExtractParagraphText(string fullText, int pos)
    {
        int start = fullText.LastIndexOf('\r', Math.Max(0, Math.Min(pos, fullText.Length) - 1)) + 1;
        int end   = fullText.IndexOf('\r', Math.Min(pos, fullText.Length));
        if (end < 0) end = fullText.Length;
        return start < end ? fullText[start..end].Trim() : "";
    }

    // -----------------------------------------------------------------
    // Speech buttons — use the configured engine; screen reader keeps
    // working in parallel (the buttons are an addition, not a replacement).
    // -----------------------------------------------------------------

    private void Pronounce_Click(object sender, RoutedEventArgs e)
        => Speak(UnknownBox.Text);

    private void SpellOut_Click(object sender, RoutedEventArgs e)
    {
        var word = UnknownBox.Text;
        if (string.IsNullOrEmpty(word)) return;
        var sb = new StringBuilder(word.Length * 2);
        foreach (var ch in word)
        {
            if (char.IsLetter(ch))
                sb.Append(char.ToUpperInvariant(ch)).Append(", ");
            else if (!char.IsWhiteSpace(ch))
                sb.Append(ch).Append(", ");
        }
        Speak(sb.ToString().TrimEnd(',', ' '));
    }

    private void SpeakContext_Click(object sender, RoutedEventArgs e)
        => Speak(ContextBox.Text);

    private void Speak(string text)
    {
        if (_speech is null || string.IsNullOrWhiteSpace(text)) return;
        _speakCts?.Cancel();
        _speech.Stop();
        _speakCts = new CancellationTokenSource();
        var ct = _speakCts.Token;
        _ = _speech.SpeakAsync(text, ct);
    }

    // -----------------------------------------------------------------
    // Button handlers
    // -----------------------------------------------------------------

    // Session-scoped ignore: "Ignore" now suppresses the CURRENT word for the
    // rest of the F7 session (matches Word). Previously it only skipped past
    // this occurrence, so a repeated typo re-prompted every hit. Persistent
    // additions still go through "Add to dictionary".
    private void Ignore_Click(object sender, RoutedEventArgs e)     { _ignored.Add(UnknownBox.Text); FindNext(); }
    private void IgnoreAll_Click(object sender, RoutedEventArgs e)  { _ignored.Add(UnknownBox.Text); FindNext(); }
    private void Add_Click(object sender, RoutedEventArgs e)        { _checker.AddWord(UnknownBox.Text); FindNext(); }

    private void Change_Click(object sender, RoutedEventArgs e)
    {
        if (_currentMatch is { } m && !string.IsNullOrEmpty(ChangeToBox.Text))
        {
            var original = _editor.GetTextRange(m.Start, m.End);
            var replacement = ChangeToBox.Text;
            _editor.ReplaceRange(m.Start, m.End, replacement);
            _undo.Push(new UndoEntry(m.Start, replacement.Length, original, ChangeAllKey: null));
            UndoBtn.IsEnabled = true;
            // The replacement may be a different length than the original --
            // re-anchor _searchFrom to just after the new text.
            _searchFrom = m.Start + replacement.Length;
        }
        _currentMatch = null;
        FindNext();
    }

    private void ChangeAll_Click(object sender, RoutedEventArgs e)
    {
        string? key = null;
        if (!string.IsNullOrEmpty(UnknownBox.Text) && !string.IsNullOrEmpty(ChangeToBox.Text))
        {
            key = UnknownBox.Text;
            _changeAll[key] = ChangeToBox.Text;
        }

        if (_currentMatch is { } m && !string.IsNullOrEmpty(ChangeToBox.Text))
        {
            var original = _editor.GetTextRange(m.Start, m.End);
            var replacement = ChangeToBox.Text;
            _editor.ReplaceRange(m.Start, m.End, replacement);
            _undo.Push(new UndoEntry(m.Start, replacement.Length, original, ChangeAllKey: key));
            UndoBtn.IsEnabled = true;
            _searchFrom = m.Start + replacement.Length;
        }
        _currentMatch = null;
        FindNext();
    }

    /// <summary>Reverts the most recent Change / Change All. For ChangeAll we
    /// also drop the auto-replace rule so subsequent occurrences of the same
    /// word are surfaced to the user rather than silently rewritten. Later
    /// occurrences that were already auto-applied by ChangeAll are NOT rolled
    /// back — undoing only the most recent visible edit is the least
    /// surprising behaviour and matches the user's mental model of Ctrl+Z.</summary>
    private void Undo_Click(object sender, RoutedEventArgs e)
    {
        if (_undo.Count == 0) return;
        var entry = _undo.Pop();
        try { _editor.ReplaceRange(entry.Start, entry.Start + entry.ReplacedLength, entry.OriginalText); }
        catch { /* offsets invalidated by a later edit -- best-effort revert */ }
        if (entry.ChangeAllKey is not null)
            _changeAll.Remove(entry.ChangeAllKey);

        UndoBtn.IsEnabled = _undo.Count > 0;
        StatusLabel.Text  = $"Reverted change back to '{entry.OriginalText}'.";

        // Rewind the search so the just-reverted misspelling is re-surfaced.
        _searchFrom   = entry.Start;
        _currentMatch = null;
        FindNext();
    }

    private void SuggestionList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (SuggestionList.SelectedItem is string s)
            ChangeToBox.Text = s;
    }

    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    protected override void OnClosed(EventArgs e)
    {
        _speakCts?.Cancel();
        _speech?.Stop();
        base.OnClosed(e);
    }

    // -----------------------------------------------------------------
    // Word splitter
    // -----------------------------------------------------------------

    private static List<(string word, int offset)> SplitWords(string text)
    {
        var result = new List<(string, int)>();
        int i = 0;
        while (i < text.Length)
        {
            if (char.IsLetter(text[i]))
            {
                int start = i;
                while (i < text.Length && (char.IsLetter(text[i]) || text[i] == '\''))
                    i++;
                result.Add((text[start..i], start));
            }
            else i++;
        }
        return result;
    }
}
