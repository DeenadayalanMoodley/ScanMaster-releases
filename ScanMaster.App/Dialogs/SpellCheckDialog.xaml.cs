using System;
using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using ScanMaster.Core.Spelling;

namespace ScanMaster.App.Dialogs;

public partial class SpellCheckDialog : Window
{
    private readonly System.Windows.Controls.RichTextBox _editor;
    private readonly SpellChecker _checker;
    private readonly HashSet<string> _ignored = new(StringComparer.OrdinalIgnoreCase);
    private readonly Dictionary<string, string> _changeAll = new(StringComparer.OrdinalIgnoreCase);

    private TextPointer? _searchFrom;
    private TextRange?   _currentMatch;

    public SpellCheckDialog(System.Windows.Controls.RichTextBox editor, SpellChecker checker)
    {
        _editor  = editor;
        _checker = checker;
        InitializeComponent();
        Loaded += (_, _) => { _searchFrom = _editor.Document.ContentStart; FindNext(); };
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
                var text = pos.GetTextInRun(LogicalDirection.Forward);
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

                        UnknownBox.Text = clean;
                        ChangeToBox.Text = clean;
                        SuggestionList.Items.Clear();
                        foreach (var s in _checker.Suggest(clean))
                            SuggestionList.Items.Add(s);
                        if (SuggestionList.Items.Count > 0)
                        {
                            SuggestionList.SelectedIndex = 0;
                            ChangeToBox.Text = (string)SuggestionList.Items[0];
                        }
                        StatusLabel.Text = $"Misspelled: '{clean}'";
                        // Move keyboard focus so a screen-reader user can act immediately:
                        // the suggestion list if there are suggestions, else the word box.
                        if (SuggestionList.Items.Count > 0) SuggestionList.Focus();
                        else UnknownBox.Focus();
                        return;
                    }
                }
            }
            var next = pos.GetNextContextPosition(LogicalDirection.Forward);
            if (next is null) break;
            pos = next;
        }

        StatusLabel.Text = "Spelling check complete.";
        UnknownBox.Text  = string.Empty;
        SuggestionList.Items.Clear();
    }

    private void ReplaceAt(TextPointer runStart, int offset, int length, string replacement)
    {
        var start = runStart.GetPositionAtOffset(offset);
        var end   = start?.GetPositionAtOffset(length);
        if (start is not null && end is not null)
            new TextRange(start, end).Text = replacement;
    }

    // -----------------------------------------------------------------
    // Button handlers
    // -----------------------------------------------------------------

    private void Ignore_Click(object sender, RoutedEventArgs e)     { FindNext(); }
    private void IgnoreAll_Click(object sender, RoutedEventArgs e)  { _ignored.Add(UnknownBox.Text); FindNext(); }
    private void Add_Click(object sender, RoutedEventArgs e)        { _checker.AddWord(UnknownBox.Text); FindNext(); }

    private void Change_Click(object sender, RoutedEventArgs e)
    {
        if (_currentMatch is not null && !string.IsNullOrEmpty(ChangeToBox.Text))
            _currentMatch.Text = ChangeToBox.Text;
        _currentMatch = null;
        FindNext();
    }

    private void ChangeAll_Click(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(UnknownBox.Text) && !string.IsNullOrEmpty(ChangeToBox.Text))
            _changeAll[UnknownBox.Text] = ChangeToBox.Text;
        Change_Click(sender, e);
    }

    private void SuggestionList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (SuggestionList.SelectedItem is string s)
            ChangeToBox.Text = s;
    }

    private void Close_Click(object sender, RoutedEventArgs e) => Close();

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
