using System;
using System.Collections.Generic;
using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using ScanMaster.Core.Help;
using ScanMaster.Core.Updates;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Browses the project's CHANGELOG.md inside the app. Bundled copy is the
/// baseline; the Refresh button pulls the latest from GitHub for an
/// always-up-to-date view between releases.
/// </summary>
public partial class ReleaseNotesDialog : Window
{
    private static ReleaseNotesDialog? _instance;

    public static void Show(Window owner)
    {
        if (_instance is null || !_instance.IsLoaded)
        {
            _instance = new ReleaseNotesDialog { Owner = owner };
            _instance.Show();
        }
        else
        {
            _instance.Activate();
        }
    }

    private ReleaseNotesDialog()
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "release_notes");

        // Tree-focus retention pattern (same as HelpDialog) so screen-reader users
        // don't lose their place when tabbing back from the notes pane.
        VersionTree.GotFocus += (sender, e) =>
        {
            if (e.OriginalSource != VersionTree) return;
            if (VersionTree.SelectedItem is TreeViewItem tvi) tvi.Focus();
        };

        LoadFromBestAvailable();
    }

    private void LoadFromBestAvailable()
    {
        var path = ChangelogFetcher.GetBestAvailable();
        if (path is null)
        {
            SourceLabel.Text = "CHANGELOG.md not found.";
            return;
        }
        try
        {
            var entries = ChangelogParser.ParseFile(path);
            Populate(entries);
            string sourceTag = string.Equals(path, ChangelogFetcher.CachedChangelogPath,
                                              StringComparison.OrdinalIgnoreCase)
                ? $"Latest fetched ({File.GetLastWriteTime(path):yyyy-MM-dd HH:mm})"
                : $"Bundled ({File.GetLastWriteTime(path):yyyy-MM-dd})";
            SourceLabel.Text = $"{sourceTag} — {entries.Count} releases.";
        }
        catch (Exception ex)
        {
            SourceLabel.Text = "Failed to read CHANGELOG: " + ex.Message;
        }
    }

    private void Populate(IReadOnlyList<ReleaseEntry> entries)
    {
        VersionTree.Items.Clear();
        TreeViewItem? first = null;
        foreach (var r in entries)
        {
            var header = string.IsNullOrEmpty(r.Date) ? $"v{r.Version}" : $"v{r.Version} — {r.Date}";
            var tvi = new TreeViewItem { Header = header, Tag = r };
            AutomationProperties.SetName(tvi, header);
            foreach (var section in r.Sections)
            {
                var secNode = new TreeViewItem { Header = section.Heading };
                AutomationProperties.SetName(secNode, section.Heading);
                foreach (var bullet in section.Bullets)
                {
                    var label = Truncate(StripMarkdown(bullet), 80);
                    var b = new TreeViewItem { Header = label, Tag = bullet };
                    AutomationProperties.SetName(b, label);
                    secNode.Items.Add(b);
                }
                tvi.Items.Add(secNode);
            }
            VersionTree.Items.Add(tvi);
            first ??= tvi;
        }
        if (first is not null)
        {
            first.IsSelected = true;
            first.IsExpanded = true;
        }
        else
        {
            NotesBox.Document = new FlowDocument(new Paragraph(new Run("No releases found.")));
        }
    }

    private void VersionTree_SelectedItemChanged(object sender, RoutedPropertyChangedEventArgs<object> e)
    {
        // Walk up to the version-level node so any selection still shows that release.
        var node = VersionTree.SelectedItem as TreeViewItem;
        while (node is not null && node.Tag is not ReleaseEntry)
            node = ItemsControl.ItemsControlFromItemContainer(node) as TreeViewItem;
        if (node?.Tag is ReleaseEntry entry)
            RenderRelease(entry);
    }

    private void RenderRelease(ReleaseEntry entry)
    {
        var doc = new FlowDocument
        {
            FontFamily = new System.Windows.Media.FontFamily("Segoe UI"),
            FontSize   = 14,
        };
        var header = new Paragraph(new Bold(new Run(
            string.IsNullOrEmpty(entry.Date) ? $"v{entry.Version}" : $"v{entry.Version} — {entry.Date}")))
        {
            FontSize = 18, Margin = new Thickness(0, 0, 0, 6),
        };
        doc.Blocks.Add(header);

        foreach (var section in entry.Sections)
        {
            doc.Blocks.Add(new Paragraph(new Bold(new Run(section.Heading)))
            {
                FontSize = 15, Margin = new Thickness(0, 8, 0, 4),
            });
            var list = new List { MarkerStyle = TextMarkerStyle.Disc };
            foreach (var bullet in section.Bullets)
            {
                var p = new Paragraph();
                AppendMarkdown(p, bullet);
                list.ListItems.Add(new ListItem(p));
            }
            doc.Blocks.Add(list);
        }
        NotesBox.Document = doc;
        NotesBox.ScrollToHome();
    }

    private async void RefreshButton_Click(object sender, RoutedEventArgs e)
    {
        RefreshButton.IsEnabled = false;
        SourceLabel.Text = "Fetching from GitHub…";
        var path = await ChangelogFetcher.FetchAsync();
        if (path is null)
            SourceLabel.Text = "Could not reach GitHub — showing bundled copy.";
        LoadFromBestAvailable();
        RefreshButton.IsEnabled = true;
    }

    private void Close_Executed(object sender, ExecutedRoutedEventArgs e) => Close();
    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    // ── Inline markdown helpers (just enough for CHANGELOG bullets) ────────

    private static void AppendMarkdown(Paragraph p, string text)
    {
        // Bold spans (**...**)  → Bold; backticks (`...`) → monospace.
        int i = 0;
        while (i < text.Length)
        {
            if (i + 1 < text.Length && text[i] == '*' && text[i + 1] == '*')
            {
                int end = text.IndexOf("**", i + 2);
                if (end < 0) end = text.Length;
                p.Inlines.Add(new Bold(new Run(text[(i + 2)..end])));
                i = (end >= text.Length) ? text.Length : end + 2;
                continue;
            }
            if (text[i] == '`')
            {
                int end = text.IndexOf('`', i + 1);
                if (end < 0) end = text.Length;
                p.Inlines.Add(new Run(text[(i + 1)..end])
                {
                    FontFamily = new System.Windows.Media.FontFamily("Consolas, Courier New"),
                });
                i = (end >= text.Length) ? text.Length : end + 1;
                continue;
            }
            int next = text.IndexOfAny(new[] { '*', '`' }, i);
            if (next < 0)
            {
                p.Inlines.Add(new Run(text[i..]));
                break;
            }
            p.Inlines.Add(new Run(text[i..next]));
            i = next;
        }
    }

    private static string StripMarkdown(string text)
        => text.Replace("**", "").Replace("`", "");

    private static string Truncate(string s, int max)
        => s.Length <= max ? s : s[..(max - 1)] + "…";
}
