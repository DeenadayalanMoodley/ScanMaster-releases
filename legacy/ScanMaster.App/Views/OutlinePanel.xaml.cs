using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Automation;
using System.Windows.Media;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Logging;

namespace ScanMaster.App.Views;

/// <summary>
/// Navigation panel showing the document's table of contents.
/// Uses an explicit <see cref="TocEntry"/> tree when the importer provides one
/// (EPUB, CHM); falls back to scanning heading blocks in all pages otherwise
/// (DOCX, HTML, plain text, etc.). The scan + nesting runs on a background
/// thread so opening a huge document never freezes the UI — the tree fills in
/// when the scan finishes.
/// </summary>
public partial class OutlinePanel : UserControl
{
    // Maps each TreeViewItem to its navigation target (page index + optional
    // heading text for intra-page scroll).
    private readonly Dictionary<TreeViewItem, (int PageIndex, string? HeadingText)> _navMap = new();
    private DocumentView? _docView;

    // Cancels any in-flight background scan when the user switches documents
    // or the panel is refreshed for another reason.
    private CancellationTokenSource? _refreshCts;

    public OutlinePanel() => InitializeComponent();

    /// <summary>The TreeView element — used by MainWindow F6 pane cycling.</summary>
    public System.Windows.Controls.TreeView NavigationTree => OutlineTree;

    /// <summary>Fired after a navigation completes (arrow-key preview OR Enter
    /// commit) so MainWindow can refresh the status bar, save marker, etc.
    /// Without this signal StatusPage stayed on whatever page the caret was on
    /// before the outline was used, even though the editor had jumped
    /// hundreds of pages away.</summary>
    public event Action<int>? PageNavigated;

    public void SetDocumentView(DocumentView? view)
    {
        _docView = view;
        Refresh(view?.Model?.Dom);
    }

    public void Refresh(Document? dom)
    {
        // Cancel any prior in-flight scan — its results would target the wrong doc.
        _refreshCts?.Cancel();
        OutlineTree.Items.Clear();
        _navMap.Clear();

        if (dom is null || dom.Pages.Count == 0)
        {
            OutlineTree.Items.Add(MakeEmpty());
            return;
        }

        // Show a placeholder immediately so the user sees the panel is alive.
        OutlineTree.Items.Add(new TreeViewItem
        {
            Header     = "Calculating…",
            IsEnabled  = false,
            Foreground = Brushes.Gray,
        });

        _refreshCts = new CancellationTokenSource();
        var ct      = _refreshCts.Token;
        var snap    = dom;
        var sw      = System.Diagnostics.Stopwatch.StartNew();

        Task.Run(() => CollectHeadings(snap, ct), ct)
            .ContinueWith(t =>
            {
                if (ct.IsCancellationRequested) return;
                if (t.IsFaulted)
                {
                    AppLogger.Warn("Outline", t.Exception!, "Background scan failed");
                    OutlineTree.Items.Clear();
                    OutlineTree.Items.Add(MakeEmpty());
                    return;
                }
                var roots = t.Result;
                AppLogger.Info("Outline", "Scan complete in {0}ms ({1} root{2})",
                    sw.ElapsedMilliseconds, roots.Count, roots.Count == 1 ? "" : "s");
                OutlineTree.Items.Clear();
                if (roots.Count == 0) { OutlineTree.Items.Add(MakeEmpty()); return; }
                foreach (var root in roots)
                    OutlineTree.Items.Add(BuildTreeViewItem(root));
            },
            CancellationToken.None,
            TaskContinuationOptions.OnlyOnRanToCompletion,
            TaskScheduler.FromCurrentSynchronizationContext());
    }

    // -----------------------------------------------------------------
    // Background scan (pure data — no UI objects touched)
    // -----------------------------------------------------------------

    // Plain-data record used by the background scan. UI objects (TreeViewItem)
    // can only be created on the dispatcher thread, so the scan produces this
    // intermediate tree and the UI continuation converts it.
    private sealed class HeadingNode
    {
        public string  Title       = "";
        public int     Level;
        public int     PageIndex;
        public string? HeadingText;
        public List<HeadingNode>? Children;
    }

    private static List<HeadingNode> CollectHeadings(Document dom, CancellationToken ct)
    {
        if (dom.TableOfContents is { Count: > 0 })
            return TocToNodes(dom.TableOfContents, ct);
        return ScanHeadings(dom, ct);
    }

    private static List<HeadingNode> TocToNodes(IReadOnlyList<TocEntry> entries, CancellationToken ct)
    {
        var result = new List<HeadingNode>(entries.Count);
        foreach (var e in entries)
        {
            ct.ThrowIfCancellationRequested();
            result.Add(new HeadingNode
            {
                Title       = e.Title,
                Level       = e.Level,
                PageIndex   = e.PageIndex,
                HeadingText = e.HeadingText,
                Children    = e.Children is { Count: > 0 } ? TocToNodes(e.Children, ct) : null,
            });
        }
        return result;
    }

    private static List<HeadingNode> ScanHeadings(Document dom, CancellationToken ct)
    {
        var roots    = new List<HeadingNode>();
        var stack    = new List<HeadingNode>();
        var lvlStack = new List<int>();

        for (int pi = 0; pi < dom.Pages.Count; pi++)
        {
            // Cheap cancellation check every 32 pages — keeps the doc-switch
            // latency low without bloating the inner loop.
            if ((pi & 0x1F) == 0) ct.ThrowIfCancellationRequested();
            foreach (var block in dom.Pages[pi].Blocks)
            {
                if (block.BlockKind != BlockType.Heading) continue;
                var text = string.Concat(block.Runs.Select(r => r.Text)).Trim();
                if (string.IsNullOrEmpty(text)) continue;

                int level = Math.Clamp(block.Level, 1, 6);
                var node  = new HeadingNode
                {
                    Title       = text,
                    Level       = level,
                    PageIndex   = pi,
                    HeadingText = text,
                };

                while (lvlStack.Count > 0 && lvlStack[^1] >= level)
                {
                    stack.RemoveAt(stack.Count - 1);
                    lvlStack.RemoveAt(lvlStack.Count - 1);
                }

                if (stack.Count == 0)
                    roots.Add(node);
                else
                    (stack[^1].Children ??= new()).Add(node);

                stack.Add(node);
                lvlStack.Add(level);
            }
        }
        return roots;
    }

    // -----------------------------------------------------------------
    // UI-thread: build TreeViewItems from the scanned data
    // -----------------------------------------------------------------

    private TreeViewItem BuildTreeViewItem(HeadingNode node)
    {
        var item = MakeItem(node.Title, node.Level, node.PageIndex, node.HeadingText);
        if (node.Children is { Count: > 0 })
            foreach (var c in node.Children)
                item.Items.Add(BuildTreeViewItem(c));
        return item;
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
            // moveCaret mirrors focusEditor — without that, arrow-key browsing
            // in the outline still steals focus because CaretPosition assignment
            // forces editor focus.
            _docView.ScrollToHeading(headingText, moveCaret: returnFocusToEditor);

        // Notify MainWindow so the status bar / slider / any listeners stay
        // in sync with the outline-driven jump. Firing on both preview and
        // commit means arrow-key browsing also updates "Page N of M", which
        // matches the user's mental model of "the outline drives the view".
        PageNavigated?.Invoke(pageIndex);
    }
}
