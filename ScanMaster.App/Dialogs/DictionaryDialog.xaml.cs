using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Preferences;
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
    private readonly PreferencesDb? _prefs;
    private readonly Stack<string> _history = new();
    private string? _pendingInitialWord;
    private CancellationTokenSource? _aiCts;

    public static void Show(Window owner, string? initialWord = null,
                            Action<string>? onInsert = null,
                            PreferencesDb? prefs = null)
    {
        if (_instance is null || !_instance.IsLoaded)
        {
            // Pass the initial word through the constructor so the lookup
            // fires once the window's Loaded event fires — running it before
            // the dialog is fully laid out caused the Definitions tab to
            // sometimes appear empty.
            _instance = new DictionaryDialog(initialWord, onInsert, prefs) { Owner = owner };
            _instance.Show();
        }
        else
        {
            _instance.Activate();
            if (!string.IsNullOrWhiteSpace(initialWord))
            {
                _instance.WordBox.Text = initialWord;
                _instance.PerformLookup(initialWord, addToHistory: false);
            }
        }
    }

    private DictionaryDialog(string? initialWord, Action<string>? insertCallback,
                             PreferencesDb? prefs = null)
    {
        InitializeComponent();
        _lookup = new WordNetLookup();
        _insertCallback = insertCallback;
        _prefs = prefs;
        _pendingInitialWord = string.IsNullOrWhiteSpace(initialWord) ? null : initialWord.Trim();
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

        // Run the initial lookup once the window has finished laying out — at
        // that point Definitions/Examples TextBoxes are real and assignable.
        // Focus has to be dispatched at Input priority: WPF Window.Show() does
        // not give keyboard focus to any child on its own, and calling
        // Focus() directly from Loaded sometimes loses to the window's own
        // activation pass. Dispatcher.BeginInvoke at Input priority runs
        // after activation completes, so the focus actually sticks.
        Loaded += (_, __) =>
        {
            if (!string.IsNullOrWhiteSpace(_pendingInitialWord))
            {
                WordBox.Text = _pendingInitialWord;
                PerformLookup(_pendingInitialWord!, addToHistory: false);
                _pendingInitialWord = null;
            }
            Dispatcher.BeginInvoke(new Action(() =>
            {
                WordBox.Focus();
                System.Windows.Input.Keyboard.Focus(WordBox);
                WordBox.SelectAll();
            }), System.Windows.Threading.DispatcherPriority.Input);
        };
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
        PerformLookup(prev, addToHistory: false);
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
        // Insert / Copy only apply when the current tab is one of the word
        // lists — there's no per-row "selection" on the Definitions / Examples
        // text boxes. Guard against early firings before InitializeComponent
        // has populated all named fields.
        if (InsertButton is null || CopyButton is null) return;
        var t = ResultTabs.SelectedItem as TabItem;
        bool isList = t is not null && (
            ReferenceEquals(t.Content, SynonymsList) ||
            ReferenceEquals(t.Content, AntonymsList) ||
            ReferenceEquals(t.Content, RelatedList));
        InsertButton.IsEnabled = isList && _insertCallback is not null;
        CopyButton.IsEnabled   = isList;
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

    /// <summary>Flattens embedded line breaks inside a single WordNet entry
    /// (definition / example) so they render as ONE display line in the
    /// TextBox. NVDA re-announces the previous non-empty line as context
    /// when the caret lands on a blank line, so keeping every entry to a
    /// single line eliminates the "line is read twice" perception.</summary>
    private static string NormaliseLine(string? s)
    {
        if (string.IsNullOrEmpty(s)) return string.Empty;
        var t = s.Replace("\r\n", " ").Replace('\r', ' ').Replace('\n', ' ');
        while (t.Contains("  ")) t = t.Replace("  ", " ");
        return t.Trim();
    }

    private void PerformLookup(string word, bool addToHistory)
    {
        word = (word ?? string.Empty).Trim();
        if (string.IsNullOrEmpty(word)) return;

        ClearResults();

        var entry = _lookup.Lookup(word);
        if (entry is null || entry.Senses.Count == 0)
        {
            StatusLabel.Text = $"No entry for \"{word}\".";
            DefinitionsBox.Text = $"No entry for \"{word}\".\r\nWordNet has no exact match. Try a different spelling, a singular form (\"book\" vs. \"books\"), or the dictionary stem.";
            _ = TryAiFallbackAsync(word, wordNetHadSynonyms: false, wordNetHadAntonyms: false);
            return;
        }

        if (!addToHistory) _history.Push(word);
        BackButton.IsEnabled = _history.Count > 1;
        StatusLabel.Text = $"{entry.Senses.Count} sense{(entry.Senses.Count == 1 ? "" : "s")} found.";

        PopulateDefinitions(entry);
        var wnSyns = entry.Senses
            .SelectMany(s => s.Synonyms.Where(w => !string.Equals(w, word, StringComparison.OrdinalIgnoreCase)))
            .ToList();
        var wnAnts = entry.Senses.SelectMany(s => s.Antonyms).ToList();
        PopulateList(SynonymsList, wnSyns);
        PopulateList(AntonymsList, wnAnts);
        PopulateExamples(entry);
        PopulateList(RelatedList, entry.Senses.SelectMany(s => s.Hypernyms.Concat(s.Hyponyms)));

        // Default to the Definitions tab so the lookup result is immediately
        // visible — important for users who opened the dialog with a
        // pre-selected word and expect the meaning to appear without clicks.
        ResultTabs.SelectedIndex = 0;
        ResultTabs_SelectionChanged(this, null!);

        // Fire an AI thesaurus fallback if WordNet had nothing in either bucket
        // and the user has an AI provider configured. Runs in the background;
        // populates the corresponding list once the reply arrives.
        _ = TryAiFallbackAsync(word,
            wordNetHadSynonyms: wnSyns.Count > 0,
            wordNetHadAntonyms: wnAnts.Count > 0);
    }

    /// <summary>Fires a background AI thesaurus lookup for buckets WordNet
    /// couldn't fill and merges the result into the visible lists. Silent
    /// when AI is disabled or unconfigured — never blocks the UI.</summary>
    private async Task TryAiFallbackAsync(string word,
                                          bool wordNetHadSynonyms,
                                          bool wordNetHadAntonyms)
    {
        if (_prefs is null) return;
        if (wordNetHadSynonyms && wordNetHadAntonyms) return;
        if (!_prefs.GetSettingBool("prefs.ai_enabled", false)) return;

        _aiCts?.Cancel();
        _aiCts = new CancellationTokenSource();
        var ct = _aiCts.Token;

        StatusLabel.Text = "Asking AI for extra synonyms…";
        ThesaurusResult? result;
        try { result = await AiThesaurus.LookupAsync(word, _prefs, ct).ConfigureAwait(true); }
        catch { result = null; }
        if (ct.IsCancellationRequested) return;

        if (result is null)
        {
            StatusLabel.Text = "AI thesaurus fallback returned no results.";
            return;
        }

        if (!wordNetHadSynonyms && result.Synonyms.Count > 0)
            ReplaceList(SynonymsList, result.Synonyms, "AI");
        if (!wordNetHadAntonyms && result.Antonyms.Count > 0)
            ReplaceList(AntonymsList, result.Antonyms, "AI");

        StatusLabel.Text = "AI thesaurus results added.";
    }

    private static void ReplaceList(ListBox list, IEnumerable<string> words, string source)
    {
        // Drop WordNet's "(none)" placeholder before merging so the AI result
        // sits at the top of a real list, not underneath a stale hint.
        list.Items.Clear();
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var w in words)
        {
            if (seen.Add(w)) list.Items.Add(w);
        }
        if (list.Items.Count == 0) list.Items.Add("(none)");
    }

    private void ClearResults()
    {
        DefinitionsBox.Text = string.Empty;
        ExamplesBox.Text    = string.Empty;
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
        // NVDA reads a WPF TextBox line-by-line, and users report that a
        // blank line between paragraphs (produced by "\r\n\r\n") makes the
        // previous non-empty line get announced a second time as the caret
        // walks onto the blank line. Use single line breaks throughout so
        // there is never a blank line — the numbered "1." / "2." prefixes
        // still separate the senses visually and audibly.
        var sb = new StringBuilder();
        sb.Append(entry.Word).Append("\r\n");
        sb.Append(new string('─', Math.Min(entry.Word.Length, 30))).Append("\r\n");

        int n = 1;
        foreach (var sense in entry.Senses)
        {
            var posTag = sense.Pos switch
            {
                WordNetLookup.Pos.Noun      => "noun",
                WordNetLookup.Pos.Verb      => "verb",
                WordNetLookup.Pos.Adjective => "adjective",
                WordNetLookup.Pos.Adverb    => "adverb",
                _ => "",
            };
            sb.Append(n).Append(". (").Append(posTag).Append(")  ")
              .Append(NormaliseLine(sense.Definition)).Append("\r\n");

            if (sense.Synonyms.Count > 0)
            {
                var others = sense.Synonyms
                    .Where(s => !string.Equals(s, entry.Word, StringComparison.OrdinalIgnoreCase))
                    .ToList();
                if (others.Count > 0)
                    sb.Append("    Synonyms: ").Append(string.Join(", ", others)).Append("\r\n");
            }
            n++;
        }
        DefinitionsBox.Text = sb.ToString().TrimEnd();
        DefinitionsBox.CaretIndex = 0;
        DefinitionsBox.ScrollToHome();
    }

    private void PopulateExamples(WordNetLookup.WordEntry entry)
    {
        // Single \r\n between examples so NVDA never lands on a blank line and
        // re-reads the previous example. See the comment in PopulateDefinitions.
        var sb = new StringBuilder();
        int n = 1;
        foreach (var sense in entry.Senses)
        {
            foreach (var ex in sense.Examples)
            {
                sb.Append(n).Append(". \"").Append(NormaliseLine(ex)).Append("\"\r\n");
                n++;
            }
        }
        ExamplesBox.Text = sb.Length == 0
            ? "(no example sentences available)"
            : sb.ToString().TrimEnd();
        ExamplesBox.CaretIndex = 0;
        ExamplesBox.ScrollToHome();
    }
}
