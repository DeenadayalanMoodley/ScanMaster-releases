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
/// Navigation panel showing the document's table of contents.
/// Uses an explicit <see cref="TocEntry"/> tree when the importer provides one
/// (EPUB, CHM); falls back to scanning heading blocks in all pages otherwise
/// (DOCX, HTML, plain text, etc.).
/// </summary>
public partial class OutlinePanel : UserControl
{
    // Maps each TreeViewItem to its navigation target (page index + optional
    // heading text for intra-page scroll).
    private readonly Dictionary<TreeViewItem, (int PageIndex, string? HeadingText)> _navMap = new();
    private DocumentView? _docView;

    public OutlinePanel() => InitializeComponent();

    // -----------------------------------------------------------------
    // Public API
    // -----------------------------------------------------------------

    /// <summary>The TreeView element — used by MainWindow F6 pane cycling.</summary>
    public System.Windows.Controls.TreeView NavigationTree => OutlineTree;

    public void SetDocumentView(DocumentView? view)
    {
        _docView = view;
        Refresh(view?.Model?.Dom);
    }

    public void Refresh(Document? dom)
    {
        OutlineTree.Items.Clear();
        _navMap.Clear();

        if (dom is null || dom.Pages.Count == 0)
        {
            OutlineTree.Items.Add(MakeEmpty());
            return;
        }

        // Use the importer-supplied TOC when available (EPUB, CHM).
        // Fall back to scanning heading blocks for all other formats.
        List<TreeViewItem> roots;
        if (dom.TableOfContents is { Count: > 0 })
            roots = BuildTocTree(dom.TableOfContents);
        else
            roots = BuildTree(dom);

        if (roots.Count == 0) { OutlineTree.Items.Add(MakeEmpty()); return; }

        foreach (var item in roots)
            OutlineTree.Items.Add(item);
    }

    // -----------------------------------------------------------------
    // Tree construction from an explicit TocEntry list (EPUB / CHM)
    // -----------------------------------------------------------------

    private List<TreeViewItem> BuildTocTree(IReadOnlyList<TocEntry> entries)
    {
        var result = new List<TreeViewItem>();
        foreach (var entry in entries)
        {
            var item = MakeItem(entry.Title, entry.Level, entry.PageIndex, entry.HeadingText);
            if (entry.Children is { Count: > 0 })
                foreach (var child in BuildTocTree(entry.Children))
                    item.Items.Add(child);
            result.Add(item);
        }
        return result;
    }

    // -----------------------------------------------------------------
    // Tree construction by scanning heading blocks (fallback)
    // -----------------------------------------------------------------

    private List<TreeViewItem> BuildTree(Document dom)
    {
        var roots    = new List<TreeViewItem>();
        var stack    = new List<TreeViewItem>();
        var lvlStack = new List<int>();

        for (int pi = 0; pi < dom.Pages.Count; pi++)
        {
            foreach (var block in dom.Pages[pi].Blocks)
            {
                if (block.BlockKind != BlockType.Heading) continue;
                var text = string.Concat(block.Runs.Select(r => r.Text)).Trim();
                if (string.IsNullOrEmpty(text)) continue;

                int level = Math.Clamp(block.Level, 1, 6);
                var item  = MakeItem(text, level, pi, text);

                // Pop stack until we find a parent with a strictly lower level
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

    // -----------------------------------------------------------------
    // Shared item factory
    // -----------------------------------------------------------------

    private TreeViewItem MakeItem(string text, int level, int pageIndex, string? headingText)
    {
        double fontSize   = level switch { 1 => 13, 2 => 12, _ => 11 };
        var    fontWeight = level <= 2 ? FontWeights.SemiBold : FontWeights.Normal;
        double leftPad    = (level - 1) * 10.0;

        var header = new TextBlock
        {
            Text         = text,
            FontSize     = fontSize,
            FontWeight   = fontWeight,
            Margin       = new Thickness(leftPad, 0, 0, 0),
            TextTrimming = TextTrimming.CharacterEllipsis,
            ToolTip      = $"Page {pageIndex + 1} — {text}",
        };
        AutomationProperties.SetName(header,
            $"Heading level {level}: {text}, page {pageIndex + 1}");

        var item = new TreeViewItem
        {
            Header     = header,
            IsExpanded = true,
            Padding    = new Thickness(1),
        };

        _navMap[item] = (pageIndex, headingText);
        return item;
    }

    private static TreeViewItem MakeEmpty() =>
        new() { Header = "(no navigation)", IsEnabled = false, Foreground = Brushes.Gray };

    // -----------------------------------------------------------------
    // Event handlers
    // -----------------------------------------------------------------

    private void OutlineTree_SelectedItemChanged(object sender,
        RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is TreeViewItem tvi && _navMap.TryGetValue(tvi, out var nav))
            Navigate(nav.PageIndex, nav.HeadingText, returnFocusToEditor: false);
    }

    private void OutlineTree_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Return
            && OutlineTree.SelectedItem is TreeViewItem tvi
            && _navMap.TryGetValue(tvi, out var nav))
        {
            // Enter = "go to this section and start reading" — move focus to the editor.
            Navigate(nav.PageIndex, nav.HeadingText, returnFocusToEditor: true);
            e.Handled = true;
        }
    }

    private void Navigate(int pageIndex, string? headingText, bool returnFocusToEditor = false)
    {
        if (_docView is null) return;
        // Navigate without stealing focus — the panel stays active so the user can keep
        // browsing with the arrow keys.  Only the Enter key path passes true so that
        // pressing Enter moves focus to the editor to start reading from that chapter.
        _docView.NavigateToPage(pageIndex, focusEditor: returnFocusToEditor);
        if (!string.IsNullOrWhiteSpace(headingText))
            _docView.ScrollToHeading(headingText);
    }
}
