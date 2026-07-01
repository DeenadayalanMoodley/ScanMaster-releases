using System;
using System.Collections.Generic;
using System.Text;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using ScanMaster.Core.Speech;
using ScanMaster.Core.Spelling;
using ScanMaster.Core.Preferences;
using System.IO;
using System.Linq;

namespace ScanMaster.App.Dialogs;

public partial class SpellCheckDialog : Window
{
    private readonly System.Windows.Controls.RichTextBox _editor;
    private SpellChecker  _checker;
    private readonly SpeechManager? _speech;
    private readonly PreferencesDb? _prefs;
    private bool _initialPopulating;
    // Session-scoped ignore list — cleared when the dialog closes so the next
    // F7 run re-flags previously-ignored words. Permanent additions go through
    // Add-to-dictionary (Hunspell personal dictionary), not this set.
    private readonly HashSet<string>            _ignored   = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, string> _changeAll = new(StringComparer.OrdinalIgnoreCase);

    // Undo stack for Change / Change All operations. Each entry captures a
    // TextRange (WPF's TextPointers survive further edits as long as the
    // document isn't destructively rebuilt) plus the original text; ChangeAll
    // entries also remember the key so the auto-replace rule is undone
    // alongside the visible edit. LIFO — most recent Change first.
    private readonly Stack<UndoEntry> _undo = new();
    private sealed record UndoEntry(TextRange Range, string OriginalText,
                                    string? ChangeAllKey);

    private TextPointer? _searchFrom;
    private TextRange?   _currentMatch;
    private CancellationTokenSource? _speakCts;

    public SpellCheckDialog(System.Windows.Controls.RichTextBox editor, SpellChecker checker,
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
            _searchFrom = _editor.Document.ContentStart;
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
        _searchFrom = _editor.Document.ContentStart;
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

        var pos = _searchFrom ?? _editor.Document.ContentStart;

        while (pos.CompareTo(_editor.Document.ContentEnd) < 0)
        {
            if (pos.GetPointerContext(LogicalDirection.Forward) == TextPointerContext.Text)
            {
                var text  = pos.GetTextInRun(LogicalDirection.Forward);
                var words = SplitWords(text);

                foreach (var (word, offset) in words)
                {
                    if (string.IsNullOrWhiteSpace(word)) continue;
                    var clean = word.Trim('\'', '-', ',', '.', '!', '?');
                    if (clean.Length < 2) continue;

                    if (_ignored.Contains(clean)) continue;

                    if (_changeAll.TryGetValue(clean, out var auto))
                    {
                        ReplaceAt(pos, offset, word.Length, auto);
                        continue;
                    }

                    if (!_checker.Check(clean))
                    {
                        var matchStart = pos.GetPositionAtOffset(offset)!;
                        var matchEnd   = matchStart.GetPositionAtOffset(word.Length)!;
                        _currentMatch  = new TextRange(matchStart, matchEnd);
                        _editor.Selection.Select(matchStart, matchEnd);
                        matchStart.Paragraph?.BringIntoView();
                        _searchFrom    = matchEnd;

                        UnknownBox.Text  = clean;
                        ChangeToBox.Text = clean;
                        ContextBox.Text  = ExtractParagraphText(matchStart);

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
            }
            var next = pos.GetNextContextPosition(LogicalDirection.Forward);
            if (next is null) break;
            pos = next;
        }

        StatusLabel.Text  = "Spelling check complete.";
        UnknownBox.Text   = string.Empty;
        ContextBox.Text   = string.Empty;
        SuggestionList.Items.Clear();
    }

    /// <summary>Returns the full text of the paragraph containing <paramref name="pos"/>,
    /// for the Context box (and the "Speak context" button). Falls back to a wider
    /// window around <paramref name="pos"/> when there is no enclosing paragraph.</summary>
    private static string ExtractParagraphText(TextPointer pos)
    {
        if (pos.Paragraph is Paragraph p)
            return new TextRange(p.ContentStart, p.ContentEnd).Text.Trim();

        var start = pos.GetPositionAtOffset(-200, LogicalDirection.Backward) ?? pos.DocumentStart;
        var end   = pos.GetPositionAtOffset( 200, LogicalDirection.Forward)  ?? pos.DocumentEnd;
        return new TextRange(start, end).Text.Trim();
    }

    private void ReplaceAt(TextPointer runStart, int offset, int length, string replacement)
    {
        var start = runStart.GetPositionAtOffset(offset);
        var end   = start?.GetPositionAtOffset(length);
        if (start is not null && end is not null)
            new TextRange(start, end).Text = replacement;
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
        if (_currentMatch is not null && !string.IsNullOrEmpty(ChangeToBox.Text))
        {
            var original = _currentMatch.Text;
            _currentMatch.Text = ChangeToBox.Text;
            _undo.Push(new UndoEntry(_currentMatch, original, ChangeAllKey: null));
            UndoBtn.IsEnabled = true;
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

        if (_currentMatch is not null && !string.IsNullOrEmpty(ChangeToBox.Text))
        {
            var original = _currentMatch.Text;
            _currentMatch.Text = ChangeToBox.Text;
            _undo.Push(new UndoEntry(_currentMatch, original, ChangeAllKey: key));
            UndoBtn.IsEnabled = true;
        }
        _currentMatch = null;
        FindNext();
    }

    /// <summary>Reverts the most recent Change / Change All. For ChangeAll we
    /// also drop the auto-replace rule so subsequent occurrences of the same
    /// word are surfaced to the user rather than silently rewritten. Later
    /// occurrences that were already auto-applied by ChangeAll are NOT rolled
    /// back — undoing only the most recent visible edit is the least
    /// surprising behaviour and matches the user's mental model of Ctrl+Z.
    /// (Extending to a full change-log rollback is doable but noisier for
    /// screen-reader users to reason about.)</summary>
    private void Undo_Click(object sender, RoutedEventArgs e)
    {
        if (_undo.Count == 0) return;
        var entry = _undo.Pop();
        try { entry.Range.Text = entry.OriginalText; } catch { /* range invalidated */ }
        if (entry.ChangeAllKey is not null)
            _changeAll.Remove(entry.ChangeAllKey);

        UndoBtn.IsEnabled = _undo.Count > 0;
        StatusLabel.Text  = $"Reverted change back to '{entry.OriginalText}'.";

        // Rewind the search so the just-reverted misspelling is re-surfaced.
        _searchFrom   = entry.Range.Start;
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
