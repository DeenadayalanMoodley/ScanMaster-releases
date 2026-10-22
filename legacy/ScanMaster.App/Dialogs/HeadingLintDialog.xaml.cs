// HeadingLintDialog — shows the results of HeadingStructureLinter for the
// active document. Rows are surfaced via a native Win32 ListView (same HWND
// class File Explorer uses) for screen-reader accessibility — see
// docs/plan-v2.15.24-sidebar-and-quill-backlog.md, Phase 3.

using System;
using System.Collections.ObjectModel;
using System.Collections.Generic;
using System.Windows;
using ScanMaster.App.Controls;
using ScanMaster.Core.Accessibility;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class HeadingLintDialog : Window
{
    /// <summary>Raised when the user activates a row (Enter / double-click) or
    /// clicks "Go to". MainWindow wires this to <c>GoToPage</c>.</summary>
    public event Action<HeadingIssue>? GoToRequested;

    private readonly ObservableCollection<HeadingIssue> _issues = new();
    private NativeListView<HeadingIssue> _list = null!;

    public HeadingLintDialog(Document dom)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "review");

        _list = new NativeListView<HeadingIssue>(
            host: IssueListHost,
            source: _issues,
            columns: new (string, int)[]
            {
                ("Page",  60),
                ("Level", 50),
                ("Issue", 180),
                ("Title", 360),
            },
            rowText: it => new[]
            {
                (it.PageIndex + 1).ToString(),
                "H" + it.Level,
                Describe(it.Kind),
                it.Title,
            },
            accessibleName: "Heading issues");

        _list.ItemActivated  += RaiseGoTo;
        _list.SelectionChanged += UpdateSelectionUi;

        var found = HeadingStructureLinter.Lint(dom);
        foreach (var i in found) _issues.Add(i);

        SummaryText.Text = found.Count == 0
            ? "Heading structure is well-formed — no skipped levels, no empty headings, "
              + "and the document starts at level 1."
            : $"Found {found.Count} heading issue(s). "
              + "Select a row for details. Enter or double-click to jump to the heading.";

        if (_issues.Count > 0)
            _list.SelectedIndex = 0;

        // Focus the list when the dialog opens so keyboard users land on the
        // data, not the close button.
        Loaded += (_, _) =>
            Dispatcher.BeginInvoke(new Action(() =>
            {
                IssueListHost.Focus();
                _list.Native.Focus();
            }), System.Windows.Threading.DispatcherPriority.Input);
    }

    private void UpdateSelectionUi(HeadingIssue? item)
    {
        GoToButton.IsEnabled = item is not null;
        DetailText.Text = item?.Description ?? string.Empty;
    }

    private void GoTo_Click(object sender, RoutedEventArgs e)
    {
        var sel = _list.GetSelected();
        if (sel.Count > 0) RaiseGoTo(sel[0]);
    }

    private void RaiseGoTo(HeadingIssue issue)
    {
        GoToRequested?.Invoke(issue);
        // Keep the dialog open so the user can walk through every issue
        // without re-opening it. Close-on-Go-to felt wrong in testing.
    }

    private static string Describe(HeadingIssueKind kind) => kind switch
    {
        HeadingIssueKind.LevelSkipped   => "Level skipped",
        HeadingIssueKind.StartsAboveOne => "Starts above level 1",
        HeadingIssueKind.EmptyHeading   => "Empty heading",
        _                                => kind.ToString(),
    };
}
