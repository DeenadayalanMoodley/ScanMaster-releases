using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using ScanMaster.Core.Spelling;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Offline dictionary tool backed by the bundled WordNet 3.x database.
/// Shows definitions, synonyms, antonyms, examples, and related (broader /
/// narrower) terms for any English word. Reads from the same tools\wordnet\dict\
/// folder DefinitionService uses for the quick "meaning" hint in the spell-check
/// suggestion menu.
/// </summary>
public partial class DictionaryDialog : Window
{
    private static DictionaryDialog? _instance;
    private readonly WordNetLookup _lookup;
    private readonly Action<string>? _insertCallback;
    private readonly Stack<string> _history = new();

    public static void Show(Window owner, string? initialWord = null,
                            Action<string>? onInsert = null)
    {
        if (_instance is null || !_instance.IsLoaded)
        {
            _instance = new DictionaryDialog(onInsert) { Owner = owner };
            _instance.Show();
        }
        else
        {
            _instance.Activate();
        }
        if (!string.IsNullOrWhiteSpace(initialWord))
        {
            _instance.WordBox.Text = initialWord;
            _instance.PerformLookup(initialWord, addToHistory: false);
        }
    }

    private DictionaryDialog(Action<string>? insertCallback)
    {
        InitializeComponent();
        _lookup = new WordNetLookup();
        _insertCallback = insertCallback;
        HelpDialog.BindF1(this, "dictionary");

        if (!_lookup.Available)
        {
            StatusLabel.Text = "WordNet not installed.";
            LookupButton.IsEnabled = false;
        }
        else
        {
            StatusLabel.Text = "Type a word and press Enter.";
        }
        WordBox.Focus();
    }

    // ── Event handlers ─────────────────────────────────────────────────────

    private void WordBox_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            PerformLookup(WordBox.Text, addToHistory: false);
            e.Handled = true;
        }
    }

    private void LookupButton_Click(object sender, RoutedEventArgs e)
        => PerformLookup(WordBox.Text, addToHistory: false);

    private void BackButton_Click(object sender, RoutedEventArgs e)
    {
        if (_history.Count < 2) return;
        _history.Pop(); // current
        var prev = _history.Pop();
        WordBox.Text = prev;
        PerformLookup(prev, addToHistory: true);
    }

    private void WordList_DoubleClick(object sender, MouseButtonEventArgs e)
        => FollowSelection(sender);

    private void WordList_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter) { FollowSelection(sender); e.Handled = true; }
    }

    private void FollowSelection(object sender)
    {
        if (sender is ListBox lb && lb.SelectedItem is string s && !string.IsNullOrWhiteSpace(s))
        {
            WordBox.Text = s;
            PerformLookup(s, addToHistory: false);
        }
    }

    private void ResultTabs_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        // Keep Insert disabled on the Definitions / Examples tabs since they
        // don't have a focused "selection" we can insert. Enable on word lists.
        var t = ResultTabs.SelectedItem as TabItem;
        bool isList = t is not null && (
            ReferenceEquals(t.Content, SynonymsList) ||
            ReferenceEquals(t.Content, AntonymsList) ||
            ReferenceEquals(t.Content, RelatedList));
        InsertButton.IsEnabled = isList && _insertCallback is not null;
        CopyButton.IsEnabled = isList;
    }

    private void InsertButton_Click(object sender, RoutedEventArgs e)
    {
        var word = GetSelectedListWord();
        if (word is null || _insertCallback is null) return;
        _insertCallback(word);
    }

    private void CopyButton_Click(object sender, RoutedEventArgs e)
    {
        var word = GetSelectedListWord();
        if (word is null) return;
        try { Clipboard.SetText(word); } catch { /* clipboard may be locked */ }
    }

    private string? GetSelectedListWord()
    {
        var tab = ResultTabs.SelectedItem as TabItem;
        var list = tab?.Content as ListBox;
        return list?.SelectedItem as string;
    }

    private void Close_Executed(object sender, ExecutedRoutedEventArgs e) => Close();
    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    // ── Lookup ─────────────────────────────────────────────────────────────

    private void PerformLookup(string word, bool addToHistory)
    {
        word = (word ?? string.Empty).Trim();
        if (string.IsNullOrEmpty(word)) return;

        ClearResults();

        var entry = _lookup.Lookup(word);
        if (entry is null || entry.Senses.Count == 0)
        {
            StatusLabel.Text = $"No entry for \"{word}\".";
            return;
        }

        if (!addToHistory) _history.Push(word);
        BackButton.IsEnabled = _history.Count > 1;
        StatusLabel.Text = $"{entry.Senses.Count} sense{(entry.Senses.Count == 1 ? "" : "s")} found.";

        PopulateDefinitions(entry);
        PopulateList(SynonymsList, entry.Senses.SelectMany(s => s.Synonyms.Where(w => !string.Equals(w, word, StringComparison.OrdinalIgnoreCase))));
        PopulateList(AntonymsList, entry.Senses.SelectMany(s => s.Antonyms));
        PopulateExamples(entry);
        PopulateList(RelatedList, entry.Senses.SelectMany(s => s.Hypernyms.Concat(s.Hyponyms)));

        ResultTabs_SelectionChanged(this, null!);
    }

    private void ClearResults()
    {
        DefinitionsBox.Document = new FlowDocument();
        ExamplesBox.Document = new FlowDocument();
        SynonymsList.Items.Clear();
        AntonymsList.Items.Clear();
        RelatedList.Items.Clear();
    }

    private static void PopulateList(ListBox list, IEnumerable<string> words)
    {
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var w in words)
        {
            if (seen.Add(w)) list.Items.Add(w);
        }
        if (list.Items.Count == 0) list.Items.Add("(none)");
    }

    private void PopulateDefinitions(WordNetLookup.WordEntry entry)
    {
        var doc = new FlowDocument { FontFamily = new System.Windows.Media.FontFamily("Segoe UI"), FontSize = 14 };
        int n = 1;
        foreach (var sense in entry.Senses)
        {
            var p = new Paragraph();
            var posTag = sense.Pos switch
            {
                WordNetLookup.Pos.Noun => "noun",
                WordNetLookup.Pos.Verb => "verb",
                WordNetLookup.Pos.Adjective => "adjective",
                WordNetLookup.Pos.Adverb => "adverb",
                _ => "",
            };
            p.Inlines.Add(new Bold(new Run($"{n}. ({posTag}) ")));
            p.Inlines.Add(new Run(sense.Definition));
            doc.Blocks.Add(p);
            n++;
        }
        DefinitionsBox.Document = doc;
    }

    private void PopulateExamples(WordNetLookup.WordEntry entry)
    {
        var doc = new FlowDocument { FontFamily = new System.Windows.Media.FontFamily("Segoe UI"), FontSize = 14 };
        bool any = false;
        int n = 1;
        foreach (var sense in entry.Senses)
        {
            foreach (var ex in sense.Examples)
            {
                var p = new Paragraph();
                p.Inlines.Add(new Bold(new Run($"{n}. ")));
                p.Inlines.Add(new Italic(new Run(ex)));
                doc.Blocks.Add(p);
                n++;
                any = true;
            }
        }
        if (!any)
            doc.Blocks.Add(new Paragraph(new Run("(no example sentences available)")));
        ExamplesBox.Document = doc;
    }
}
