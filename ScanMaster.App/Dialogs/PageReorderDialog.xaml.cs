using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using DomPage = ScanMaster.Core.Dom.Page;

namespace ScanMaster.App.Dialogs;

public partial class PageReorderDialog : Window
{
    private readonly List<int> _order; // original page indices in current display order

    public IReadOnlyList<int> NewOrder => _order;

    public PageReorderDialog(IReadOnlyList<DomPage> pages)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "page_management");
        _order = Enumerable.Range(0, pages.Count).ToList();
        RefreshList(pages);
    }

    private readonly List<string> _labels = new();

    private void RefreshList(IReadOnlyList<DomPage> pages)
    {
        _labels.Clear();
        for (int i = 0; i < pages.Count; i++)
        {
            var page = pages[i];
            var firstLine = page.Blocks
                .SelectMany(b => b.Runs)
                .Select(r => r.Text.Trim())
                .FirstOrDefault(t => t.Length > 0) ?? "(empty)";
            _labels.Add($"Page {i + 1} — {Truncate(firstLine, 40)}");
        }
        RebuildListBox();
    }

    private void RebuildListBox()
    {
        int sel = PageList.SelectedIndex;
        PageList.Items.Clear();
        for (int i = 0; i < _order.Count; i++)
            PageList.Items.Add($"{i + 1}. {_labels[_order[i]]}");
        if (sel >= 0 && sel < PageList.Items.Count)
            PageList.SelectedIndex = sel;
        else if (PageList.Items.Count > 0)
            PageList.SelectedIndex = 0;
    }

    private void MoveUp_Click(object sender, RoutedEventArgs e)
    {
        int idx = PageList.SelectedIndex;
        if (idx <= 0) return;
        (_order[idx - 1], _order[idx]) = (_order[idx], _order[idx - 1]);
        RebuildListBox();
        PageList.SelectedIndex = idx - 1;
    }

    private void MoveDown_Click(object sender, RoutedEventArgs e)
    {
        int idx = PageList.SelectedIndex;
        if (idx < 0 || idx >= _order.Count - 1) return;
        (_order[idx], _order[idx + 1]) = (_order[idx + 1], _order[idx]);
        RebuildListBox();
        PageList.SelectedIndex = idx + 1;
    }

    private void Ok_Click(object sender, RoutedEventArgs e) => DialogResult = true;

    private static string Truncate(string s, int max)
        => s.Length <= max ? s : s[..max] + "…";
}
