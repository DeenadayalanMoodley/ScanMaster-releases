using System;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class CommentsDialog : Window
{
    private readonly CommentStore _store;

    /// <summary>Raised when the user clicks Go To — passes the comment to navigate to.</summary>
    public event Action<Comment>? GoToRequested;

    public CommentsDialog(CommentStore store)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "comments");
        _store = store;
        RefreshList();
    }

    private record CommentRow(
        string Id, string PageDisplay, string AnchorText,
        string Text, string Author, string Status);

    private void RefreshList()
    {
        var selected = (CommentListView.SelectedItem as CommentRow)?.Id;
        CommentListView.Items.Clear();

        foreach (var c in _store.All)
        {
            var row = new CommentRow(
                c.Id,
                $"{c.PageIndex + 1}",
                c.AnchorText.Length > 40 ? c.AnchorText[..37] + "..." : c.AnchorText,
                c.Text.Length > 60 ? c.Text[..57] + "..." : c.Text,
                c.Author,
                c.Resolved ? "Resolved" : "Open");
            CommentListView.Items.Add(row);
        }

        // Re-select
        if (selected is not null)
        {
            for (int i = 0; i < CommentListView.Items.Count; i++)
            {
                if ((CommentListView.Items[i] as CommentRow)?.Id == selected)
                {
                    CommentListView.SelectedIndex = i;
                    break;
                }
            }
        }
    }

    private CommentRow? SelectedRow => CommentListView.SelectedItem as CommentRow;

    private void CommentList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        var row = SelectedRow;
        bool hasSelection = row is not null;
        ResolveBtn.IsEnabled = hasSelection;
        DeleteBtn.IsEnabled  = hasSelection;
        UpdateBtn.IsEnabled  = hasSelection;
        GoToBtn.IsEnabled    = hasSelection;

        if (row is not null)
        {
            var comment = _store.FindById(row.Id);
            CommentTextBox.Text = comment?.Text ?? "";
        }
    }

    private void Resolve_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedRow is { } row)
        {
            _store.Resolve(row.Id);
            RefreshList();
        }
    }

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedRow is not { } row) return;
        if (MessageBox.Show("Delete this comment?", "Confirm",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;
        _store.Remove(row.Id);
        RefreshList();
    }

    private void Update_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedRow is { } row)
        {
            _store.Update(row.Id, CommentTextBox.Text);
            RefreshList();
        }
    }

    private void GoTo_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedRow is { } row)
        {
            var comment = _store.FindById(row.Id);
            if (comment is not null)
                GoToRequested?.Invoke(comment);
        }
    }
}
