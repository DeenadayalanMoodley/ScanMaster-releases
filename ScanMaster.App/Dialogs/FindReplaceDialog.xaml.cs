using System;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Windows;
using System.Windows.Documents;
using System.Windows.Input;

namespace ScanMaster.App.Dialogs;

public partial class FindReplaceDialog : Window, INotifyPropertyChanged
{
    private readonly System.Windows.Controls.RichTextBox _editor;
    private string _findText    = string.Empty;
    private string _replaceText = string.Empty;
    private bool   _matchCase;
    private bool   _wholeWord;

    public string FindText
    {
        get => _findText;
        set { _findText = value; OnPropertyChanged(); }
    }
    public string ReplaceText
    {
        get => _replaceText;
        set { _replaceText = value; OnPropertyChanged(); }
    }
    public bool MatchCase
    {
        get => _matchCase;
        set { _matchCase = value; OnPropertyChanged(); }
    }
    public bool WholeWord
    {
        get => _wholeWord;
        set { _wholeWord = value; OnPropertyChanged(); }
    }

    public ICommand FindNextCommand    { get; }
    public ICommand ReplaceCommand     { get; }
    public ICommand ReplaceAllCommand  { get; }
    public ICommand CloseCommand       { get; }

    private TextPointer? _lastMatchEnd;

    public FindReplaceDialog(System.Windows.Controls.RichTextBox editor)
    {
        _editor = editor;
        DataContext = this;

        FindNextCommand   = new RelayCommand(_ => FindNext());
        ReplaceCommand    = new RelayCommand(_ => Replace());
        ReplaceAllCommand = new RelayCommand(_ => ReplaceAll());
        CloseCommand      = new RelayCommand(_ => Close());

        InitializeComponent();
        HelpDialog.BindF1(this, "find_replace");
        FindBox.Focus();
    }

    // -----------------------------------------------------------------
    // Find
    // -----------------------------------------------------------------

    private bool FindNext()
    {
        if (string.IsNullOrEmpty(FindText)) return false;

        var start = _lastMatchEnd
            ?? _editor.Selection.End;

        // Wrap search: if we hit the end, restart from the beginning
        var found = FindInRange(start, _editor.Document.ContentEnd)
                 ?? FindInRange(_editor.Document.ContentStart, start);

        if (found is null)
        {
            MessageBox.Show($"'{FindText}' not found.", "Find",
                MessageBoxButton.OK, MessageBoxImage.Information, MessageBoxResult.OK,
                MessageBoxOptions.None);
            _lastMatchEnd = null;
            return false;
        }

        _editor.Selection.Select(found.Start, found.End);
        _editor.Focus();
        found.Start.Paragraph?.BringIntoView();
        _lastMatchEnd = found.End;
        return true;
    }

    private void Replace()
    {
        // If current selection matches FindText, replace it; otherwise just find
        var sel    = _editor.Selection;
        var cmp    = MatchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;
        var selText = sel.Text;
        bool matches = WholeWord
            ? selText.Equals(FindText, cmp)
            : selText.IndexOf(FindText, cmp) >= 0;

        if (matches)
        {
            sel.Text = ReplaceText;
            _lastMatchEnd = _editor.Selection.End;
        }
        FindNext();
    }

    private void ReplaceAll()
    {
        if (string.IsNullOrEmpty(FindText)) return;
        int count = 0;
        _lastMatchEnd = null;

        var cmp = MatchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;
        var doc = _editor.Document;

        // Walk all text ranges
        var pos = doc.ContentStart;
        while (pos != null && pos.CompareTo(doc.ContentEnd) < 0)
        {
            var range = FindInRange(pos, doc.ContentEnd);
            if (range is null) break;

            range.Text = ReplaceText;
            pos = range.End;
            count++;
        }

        MessageBox.Show($"Replaced {count} occurrence{(count == 1 ? "" : "s")}.",
            "Replace All", MessageBoxButton.OK, MessageBoxImage.Information,
            MessageBoxResult.OK, MessageBoxOptions.None);
        _lastMatchEnd = null;
    }

    // -----------------------------------------------------------------
    // Search helper
    // -----------------------------------------------------------------

    private TextRange? FindInRange(TextPointer start, TextPointer end)
    {
        var cmp = MatchCase ? StringComparison.Ordinal : StringComparison.OrdinalIgnoreCase;

        // Walk through text runs
        var pos = start;
        while (pos != null && pos.CompareTo(end) < 0)
        {
            // Skip screen-reader-only labels (invisible heading/style prefixes) so
            // searches never match the hidden "Heading level N." / style text.
            if (pos.Parent is System.Windows.Documents.Run lbl &&
                (lbl.Tag as string) == Editor.ScanMasterRichTextBox.ImageAltRunTag)
            {
                pos = pos.GetNextContextPosition(LogicalDirection.Forward);
                continue;
            }

            if (pos.GetPointerContext(LogicalDirection.Forward) == TextPointerContext.Text)
            {
                var run   = pos.GetTextInRun(LogicalDirection.Forward);
                int idx   = run.IndexOf(FindText, cmp);
                if (idx >= 0)
                {
                    if (WholeWord && !IsWholeWord(run, idx, FindText.Length))
                    {
                        pos = pos.GetPositionAtOffset(1) ?? end;
                        continue;
                    }
                    var matchStart = pos.GetPositionAtOffset(idx)!;
                    var matchEnd   = matchStart.GetPositionAtOffset(FindText.Length)!;
                    return new TextRange(matchStart, matchEnd);
                }
            }
            pos = pos.GetNextContextPosition(LogicalDirection.Forward);
        }
        return null;
    }

    private static bool IsWholeWord(string text, int idx, int len)
    {
        bool startOk = idx == 0 || !char.IsLetterOrDigit(text[idx - 1]);
        bool endOk   = idx + len >= text.Length || !char.IsLetterOrDigit(text[idx + len]);
        return startOk && endOk;
    }

    // -----------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------

    private void FindBox_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Return) { FindNext(); e.Handled = true; }
    }

    // -----------------------------------------------------------------
    // INotifyPropertyChanged
    // -----------------------------------------------------------------

    public event PropertyChangedEventHandler? PropertyChanged;
    private void OnPropertyChanged([CallerMemberName] string? name = null)
        => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}

// Relay command (mirrors the one in MainWindow.xaml.cs)
file class RelayCommand : ICommand
{
    private readonly Action<object?> _exec;
    public RelayCommand(Action<object?> exec) => _exec = exec;
    public bool CanExecute(object? p) => true;
    public void Execute(object? p) => _exec(p);
    public event EventHandler? CanExecuteChanged;
}
