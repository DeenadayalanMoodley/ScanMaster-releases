using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Automation;
using System.Windows.Media;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Views;

/// <summary>
/// Collapsible outline panel showing heading blocks from the active document.
/// Built from TreeViewItem objects in code-behind to avoid XAML type-resolution issues.
/// </summary>
public partial class OutlinePanel : UserControl
{
    // Associates each TreeViewItem with its DOM page index for navigation.
    private readonly Dictionary<TreeViewItem, int> _pageMap = new();
    private DocumentView? _docView;

    public OutlinePanel() => InitializeComponent();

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
        _pageMap.Clear();

        if (dom is null || dom.Pages.Count == 0)
        {
            OutlineTree.Items.Add(MakeEmpty());
            return;
        }

        var roots = BuildTree(dom);
        if (roots.Count == 0) { OutlineTree.Items.Add(MakeEmpty()); return; }

        foreach (var item in roots)
            OutlineTree.Items.Add(item);
    }

    // -----------------------------------------------------------------
    // Tree construction — each heading → one TreeViewItem
    // -----------------------------------------------------------------

    private List<TreeViewItem> BuildTree(Document dom)
    {
        var roots = new List<TreeViewItem>();
        var stack = new List<TreeViewItem>(); // ancestors by level
        var lvlStack = new List<int>();

        for (int pi = 0; pi < dom.Pages.Count; pi++)
        {
            foreach (var block in dom.Pages[pi].Blocks)
            {
                if (block.BlockKind != BlockType.Heading) continue;
                var text = string.Concat(block.Runs.Select(r => r.Text)).Trim();
                if (string.IsNullOrEmpty(text)) continue;

                int level = Math.Clamp(block.Level, 1, 6);
                var item  = MakeItem(text, level, pi);

                // Pop stack until we find a parent with a smaller level
                while (lvlStack.Count > 0 && lvlStack[^1] >= level)
                {
                    stack.RemoveAt(stack.Count - 1);
                    lvlStack.RemoveAt(lvlStack.Count - 1);
                }

                if (stack.Count == 0)
                    roots.Add(item);
                else
                    stack[^1].Items.Add(item);

                stack.Add(item);
                lvlStack.Add(level);
            }
        }

        return roots;
    }

    private TreeViewItem MakeItem(string text, int level, int pageIndex)
    {
        double fontSize   = level switch { 1 => 13, 2 => 12, _ => 11 };
        var    fontWeight = level <= 2 ? FontWeights.SemiBold : FontWeights.Normal;
        double leftPad    = (level - 1) * 10.0;

        var header = new TextBlock
        {
            Text        = text,
            FontSize    = fontSize,
            FontWeight  = fontWeight,
            Margin      = new Thickness(leftPad, 0, 0, 0),
            TextTrimming = TextTrimming.CharacterEllipsis,
            ToolTip     = $"Page {pageIndex + 1} — {text}",
        };
        AutomationProperties.SetName(header, $"Heading level {level}: {text}, page {pageIndex + 1}");

        var item = new TreeViewItem
        {
            Header      = header,
            IsExpanded  = true,
            Padding     = new Thickness(1),
        };

        _pageMap[item] = pageIndex;
        return item;
    }

    private static TreeViewItem MakeEmpty() =>
        new() { Header = "(no headings)", IsEnabled = false, Foreground = Brushes.Gray };

    // -----------------------------------------------------------------
    // Event handlers
    // -----------------------------------------------------------------

    private void OutlineTree_SelectedItemChanged(object sender,
        RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is TreeViewItem tvi && _pageMap.TryGetValue(tvi, out var pageIdx))
            _docView?.NavigateToPage(pageIdx);
    }

    private void OutlineTree_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Return
            && OutlineTree.SelectedItem is TreeViewItem tvi
            && _pageMap.TryGetValue(tvi, out var pageIdx))
        {
            _docView?.NavigateToPage(pageIdx);
            _docView?.Editor.Focus();
            e.Handled = true;
        }
    }
}
