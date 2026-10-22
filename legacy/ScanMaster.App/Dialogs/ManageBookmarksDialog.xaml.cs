using System.Collections.Generic;
using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class ManageBookmarksDialog : Window
{
    private readonly List<(string Name, int Page)> _bookmarks;
    public IReadOnlyList<(string Name, int Page)> Bookmarks => _bookmarks;

    public ManageBookmarksDialog(IEnumerable<(string Name, int Page)> bookmarks)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "bookmarks");
        _bookmarks = new List<(string Name, int Page)>(bookmarks);
        Rebuild();
    }

    private void Rebuild()
    {
        BookmarkList.Items.Clear();
        foreach (var (name, page) in _bookmarks)
            BookmarkList.Items.Add($"{name}  —  Page {page + 1}");
    }

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        int idx = BookmarkList.SelectedIndex;
        if (idx < 0) return;
        _bookmarks.RemoveAt(idx);
        Rebuild();
        if (BookmarkList.Items.Count > 0)
            BookmarkList.SelectedIndex = System.Math.Min(idx, BookmarkList.Items.Count - 1);
    }

    private void DeleteAll_Click(object sender, RoutedEventArgs e)
    {
        var r = MessageBox.Show("Delete all bookmarks?", "Manage Bookmarks",
            MessageBoxButton.YesNo, MessageBoxImage.Question);
        if (r != MessageBoxResult.Yes) return;
        _bookmarks.Clear();
        Rebuild();
    }

    private void Ok_Click(object sender, RoutedEventArgs e) => DialogResult = true;
}
