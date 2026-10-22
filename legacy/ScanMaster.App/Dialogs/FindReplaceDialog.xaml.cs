using System;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Documents;
using System.Windows.Input;

namespace ScanMaster.App.Dialogs;

public partial class FindReplaceDialog : Window, INotifyPropertyChanged
{
    // Phase 6: this dialog operates on the native RichEdit editor's own
    // FindNext/ReplaceAll/ReplaceSelectionIfMatches (character-offset-based,
    // built in Phase 2) -- both view modes edit through it as of the
    // continuous-view migration, so there's no longer an old-editor code
    // path to fall back to.
    private readonly Views.DocumentView _view;
    private int? _lastMatchEndNative;
    private string _findText    = string.Empty;
    private string _replaceText = string.Empty;
    private bool   _matchCase;
    private bool   _wholeWord;
    private bool   _useRegex;
    private bool   _isReplaceMode;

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
    public bool UseRegex
    {
        get => _useRegex;
        set { _useRegex = value; OnPropertyChanged(); }
    }
    public bool IsReplaceMode
    {
        get => _isReplaceMode;
        set { _isReplaceMode = value; OnPropertyChanged(); }
    }
    private string _navValueText = string.Empty;
    public string NavValueText { get => _navValueText; set { _navValueText = value; OnPropertyChanged(); } }

    // Navigation target type selected on the Go To tab. The dialog reports it to
    // MainWindow via callbacks so Ctrl+PgDn / Ctrl+PgUp move by the chosen type.
    public string NavType { get; set; } = "Page";
    public Action<string>?         NavTypeChanged { get; set; }
    public Action<string, string>? GoToTarget     { get; set; }
    public Action<string>?         GoToNext       { get; set; }
    public Action<string>?         GoToPrev       { get; set; }

    public ICommand FindNextCommand    { get; }
    public ICommand ReplaceCommand     { get; }
    public ICommand ReplaceAllCommand  { get; }
    public ICommand CloseCommand       { get; }
    public ICommand GoToCommand        { get; }
    public ICommand GoToNextCommand    { get; }
    public ICommand GoToPrevCommand    { get; }

    public FindReplaceDialog(Views.DocumentView view, bool replaceMode = false)
    {
        _view          = view;
        _isReplaceMode = replaceMode;
        DataContext = this;

        FindNextCommand   = new RelayCommand(_ => FindNext());
        ReplaceCommand    = new RelayCommand(_ => Replace());
        ReplaceAllCommand = new RelayCommand(_ => ReplaceAll());
        CloseCommand      = new RelayCommand(_ => Close());
        GoToCommand       = new RelayCommand(_ => GoToTarget?.Invoke(NavType, NavValueText));
        GoToNextCommand   = new RelayCommand(_ => GoToNext?.Invoke(NavType));
        GoToPrevCommand   = new RelayCommand(_ => GoToPrev?.Invoke(NavType));

        InitializeComponent();
        // Set initial tab to match the replaceMode flag.
        if (MainTabs != null)
            MainTabs.SelectedIndex = replaceMode ? (int)DialogTab.Replace : (int)DialogTab.Find;
        Title = replaceMode ? "Find and Replace" : "Find";
        AutomationProperties.SetName(this, Title + " dialog");
        HelpDialog.BindF1(this, "find_replace");
        FindBox.Focus();
        if (NavTypeList != null && NavTypeList.Items.Count > 0)
            NavTypeList.SelectedIndex = 0;
    }

    public void SetReplaceMode(bool replace)
    {
        IsReplaceMode = replace;
        Title = replace ? "Find and Replace" : "Find";
        AutomationProperties.SetName(this, Title + " dialog");
    }

    // -----------------------------------------------------------------
    // Find
    // -----------------------------------------------------------------

    private bool FindNext()
    {
        if (string.IsNullOrEmpty(FindText)) return false;
        if (UseRegex && TryBuildRegex() is null) return false;

        var native = _view.NativeEditor;
        int fromPosition = _lastMatchEndNative ?? native.DebugGetSelection().End;
        var found = native.FindNext(FindText, MatchCase, WholeWord, UseRegex, fromPosition);

        if (found is null)
        {
            MessageBox.Show(FindText + " not found.", "Find",
                MessageBoxButton.OK, MessageBoxImage.Information);
            _lastMatchEndNative = null;
            return false;
        }

        native.Focus();
        _lastMatchEndNative = found.Value.End;
        return true;
    }

    private void Replace()
    {
        if (!IsReplaceMode) return;
        if (string.IsNullOrEmpty(FindText)) return;
        var native = _view.NativeEditor;
        if (native.ReplaceSelectionIfMatches(FindText, ReplaceText, MatchCase, WholeWord, UseRegex))
            _lastMatchEndNative = native.DebugGetSelection().End;
        FindNext();
    }

    private void ReplaceAll()
    {
        if (!IsReplaceMode) return;
        if (string.IsNullOrEmpty(FindText)) return;
        if (UseRegex && TryBuildRegex() is null) return;

        int count = _view.NativeEditor.ReplaceAll(FindText, ReplaceText, MatchCase, WholeWord, UseRegex);
        _lastMatchEndNative = null;
        MessageBox.Show($"Replaced {count} occurrence{(count == 1 ? "" : "s")}.",
            "Replace All", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    private Regex? TryBuildRegex()
    {
        if (!UseRegex) return null;
        try
        {
            var opts = RegexOptions.CultureInvariant;
            if (!MatchCase) opts |= RegexOptions.IgnoreCase;
            return new Regex(FindText, opts);
        }
        catch (ArgumentException ex)
        {
            MessageBox.Show("Invalid regular expression: " + ex.Message, "Find",
                MessageBoxButton.OK, MessageBoxImage.Error);
            return null;
        }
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

    public enum DialogTab { Find = 0, Replace = 1, GoTo = 2 }

    public void SelectTab(DialogTab tab)
    {
        if (MainTabs != null) MainTabs.SelectedIndex = (int)tab;
        IsReplaceMode = (tab == DialogTab.Replace);
        Title = tab switch { DialogTab.Replace => "Find and Replace", DialogTab.GoTo => "Go To", _ => "Find" };
        AutomationProperties.SetName(this, Title + " dialog");
    }

    private void MainTabs_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        if (e.Source != MainTabs) return;
        SelectTab((DialogTab)MainTabs.SelectedIndex);
    }

    private void NavTypeList_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        if (NavTypeList.SelectedItem is System.Windows.Controls.ListBoxItem item && item.Content is string s)
        {
            NavType = s;
            NavTypeChanged?.Invoke(s);
        }
    }

    private void NavValueBox_KeyDown(object sender, System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key == System.Windows.Input.Key.Return)
        {
            GoToTarget?.Invoke(NavType, NavValueText);
            e.Handled = true;
        }
    }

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
