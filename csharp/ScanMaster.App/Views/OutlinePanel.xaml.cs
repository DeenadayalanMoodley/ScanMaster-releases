using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Views;

/// <summary>Single node in the outline tree.</summary>
public class OutlineItem : INotifyPropertyChanged
{
    public string Title         { get; init; } = string.Empty;
    public string AccessibleName { get; init; } = string.Empty;
    public string ToolTipText   { get; init; } = string.Empty;
    public int    PageIndex     { get; init; }
    public int    HeadingLevel  { get; init; }
    public double FontSize      { get; init; } = 13;
    public FontWeight FontWeight { get; init; } = FontWeights.Normal;
    public Thickness  Indent    { get; init; } = new Thickness(0, 0, 0, 0);
    public List<OutlineItem> Children { get; } = new();

    public event PropertyChangedEventHandler? PropertyChanged;
}

/// <summary>
/// Collapsible outline panel that shows heading blocks from the active document.
/// Activating a node navigates to that page via the attached DocumentView.
/// </summary>
public partial class OutlinePanel : UserControl
{
    private DocumentView? _docView;

    public OutlinePanel()
    {
        InitializeComponent();
    }

    // -----------------------------------------------------------------
    // Public API
    // -----------------------------------------------------------------

    public void SetDocumentView(DocumentView? view)
    {
        _docView = view;
        Refresh(view?.Model?.Dom);
    }

    public void Refresh(Document? dom)
    {
        OutlineTree.Items.Clear();
        if (dom is null || dom.Pages.Count == 0)
        {
            var empty = new TreeViewItem { Header = "(no headings)", IsEnabled = false };
            OutlineTree.Items.Add(empty);
            return;
        }

        var roots = BuildOutlineItems(dom);
        if (roots.Count == 0)
        {
            var empty = new TreeViewItem { Header = "(no headings)", IsEnabled = false };
            OutlineTree.Items.Add(empty);
            return;
        }

        foreach (var item in roots)
            OutlineTree.Items.Add(item);
    }

    // -----------------------------------------------------------------
    // Build the tree
    // -----------------------------------------------------------------

    private static List<OutlineItem> BuildOutlineItems(Document dom)
    {
        var roots   = new List<OutlineItem>();
        var stack   = new List<OutlineItem>(); // stack by level

        for (int pageIdx = 0; pageIdx < dom.Pages.Count; pageIdx++)
        {
            var page = dom.Pages[pageIdx];
            foreach (var block in page.Blocks)
            {
                if (block.BlockKind != BlockType.Heading) continue;
                int level = Math.Clamp(block.Level, 1, 6);

                var title = BlockText(block);
                if (string.IsNullOrWhiteSpace(title)) continue;

                var item = new OutlineItem
                {
                    Title         = title,
                    AccessibleName = $"Heading level {level}: {title}, page {pageIdx + 1}",
                    ToolTipText   = $"Page {pageIdx + 1}",
                    PageIndex     = pageIdx,
                    HeadingLevel  = level,
                    FontSize      = LevelFontSize(level),
                    FontWeight    = level <= 2 ? FontWeights.Bold : FontWeights.Normal,
                    Indent        = new Thickness((level - 1) * 12, 0, 0, 0),
                };

                // Maintain a stack of ancestors so we nest correctly
                while (stack.Count > 0 && stack[^1].HeadingLevel >= level)
                    stack.RemoveAt(stack.Count - 1);

                if (stack.Count == 0)
                    roots.Add(item);
                else
                    stack[^1].Children.Add(item);

                stack.Add(item);
            }
        }

        return roots;
    }

    private static string BlockText(Block b)
    {
        var sb = new System.Text.StringBuilder();
        foreach (var run in b.Runs) sb.Append(run.Text);
        return sb.ToString().Trim();
    }

    private static double LevelFontSize(int level) => level switch
    {
        1 => 14,
        2 => 13,
        _ => 12,
    };

    // -----------------------------------------------------------------
    // Event handlers
    // -----------------------------------------------------------------

    private void OutlineTree_SelectedItemChanged(object sender, RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is OutlineItem item && _docView is not null)
            _docView.NavigateToPage(item.PageIndex);
    }

    private void OutlineTree_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Return && OutlineTree.SelectedItem is OutlineItem item && _docView is not null)
        {
            _docView.NavigateToPage(item.PageIndex);
            _docView.Editor.Focus();
            e.Handled = true;
        }
    }
}
