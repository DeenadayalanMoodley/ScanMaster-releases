using System;
using System.IO;
using System.Windows;
using System.Windows.Documents;
using System.Windows.Input;
using ScanMaster.Core.Updates;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Renders the bundled CHANGELOG.md as a scrollable markdown view inside the
/// app. The Refresh button pulls the latest CHANGELOG from main on GitHub and
/// re-renders. v2.15.0 shipped a TreeView version which was hard to populate
/// reliably across portable / installed / dev paths; v2.15.1 simplifies to a
/// straight markdown render of the full document.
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
        LoadFromBestAvailable();

        // Land keyboard focus inside the notes pane so the user can immediately
        // read the changelog with arrow keys / Page Down / NVDA Say-All. Without
        // this WPF Window.Show() leaves logical focus on the window itself and
        // the user has to Tab around before anything reads. Dispatching at Input
        // priority runs after window activation completes, so the focus sticks
        // rather than losing to WPF's own activation pass.
        Loaded += (_, __) =>
        {
            Dispatcher.BeginInvoke(new Action(() =>
            {
                NotesBox.Focus();
                System.Windows.Input.Keyboard.Focus(NotesBox);
                NotesBox.CaretPosition = NotesBox.Document.ContentStart;
            }), System.Windows.Threading.DispatcherPriority.Input);
        };
    }

    private void LoadFromBestAvailable()
    {
        var path = ChangelogFetcher.GetBestAvailable();
        if (path is null)
        {
            SourceLabel.Text = "CHANGELOG.md not found.";
            NotesBox.Document = new FlowDocument(new Paragraph(new Run(
                "The bundled CHANGELOG.md could not be located. Click \"Refresh from GitHub\" "
              + "to download the latest copy.")));
            return;
        }
        try
        {
            var md = File.ReadAllText(path);
            NotesBox.Document = RenderMarkdown(md);
            NotesBox.ScrollToHome();
            string sourceTag = string.Equals(path, ChangelogFetcher.CachedChangelogPath,
                                              StringComparison.OrdinalIgnoreCase)
                ? $"Latest fetched ({File.GetLastWriteTime(path):yyyy-MM-dd HH:mm})"
                : $"Bundled ({File.GetLastWriteTime(path):yyyy-MM-dd})";
            SourceLabel.Text = sourceTag;
        }
        catch (Exception ex)
        {
            SourceLabel.Text = "Failed to read CHANGELOG: " + ex.Message;
        }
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

    // ── Lightweight markdown renderer ──────────────────────────────────────
    //
    // Handles the slice of Markdown that the project's CHANGELOG actually uses:
    //   - ATX headings  (#, ##, ###)
    //   - Bullet lists  (`-`, `*` at start of line, with continuation indent)
    //   - Horizontal rules (`---`)
    //   - Inline **bold** and `code` runs
    //   - Blank lines as paragraph separators

    private static FlowDocument RenderMarkdown(string md)
    {
        var doc = new FlowDocument
        {
            FontFamily   = new System.Windows.Media.FontFamily("Segoe UI"),
            FontSize     = 14,
            PagePadding  = new Thickness(8),
        };
        if (string.IsNullOrWhiteSpace(md)) return doc;

        var lines = md.Replace("\r\n", "\n").Split('\n');
        System.Windows.Documents.List? currentList = null;
        var bulletBuffer = new System.Text.StringBuilder();
        Paragraph? currentParagraph = null;

        void FlushBullet()
        {
            if (currentList is null || bulletBuffer.Length == 0) return;
            var p = new Paragraph();
            AppendInline(p, bulletBuffer.ToString().Trim());
            currentList.ListItems.Add(new ListItem(p));
            bulletBuffer.Clear();
        }

        void EndList()
        {
            FlushBullet();
            if (currentList is not null && currentList.ListItems.Count > 0)
                doc.Blocks.Add(currentList);
            currentList = null;
        }

        void EndParagraph()
        {
            if (currentParagraph is not null && currentParagraph.Inlines.Count > 0)
                doc.Blocks.Add(currentParagraph);
            currentParagraph = null;
        }

        foreach (var rawLine in lines)
        {
            var line = rawLine.TrimEnd();

            // Horizontal rule.
            if (line.Trim() == "---")
            {
                EndList(); EndParagraph();
                doc.Blocks.Add(new Paragraph(new Run(new string('─', 60)))
                {
                    Foreground = System.Windows.Media.Brushes.Gray,
                    Margin     = new Thickness(0, 6, 0, 6),
                });
                continue;
            }

            // ATX headings.
            int hashes = 0;
            while (hashes < 6 && hashes < line.Length && line[hashes] == '#') hashes++;
            if (hashes > 0 && hashes < line.Length && line[hashes] == ' ')
            {
                EndList(); EndParagraph();
                var heading = new Paragraph(new Bold(new Run(line[(hashes + 1)..])))
                {
                    FontSize = hashes switch { 1 => 22, 2 => 18, 3 => 15, _ => 14 },
                    Margin   = new Thickness(0, hashes <= 2 ? 12 : 6, 0, 4),
                };
                doc.Blocks.Add(heading);
                continue;
            }

            // Bulleted lists.
            if (line.Length > 1 && (line[0] == '-' || line[0] == '*') && line[1] == ' ')
            {
                EndParagraph();
                FlushBullet();
                currentList ??= new System.Windows.Documents.List
                {
                    MarkerStyle = TextMarkerStyle.Disc,
                    Margin      = new Thickness(0, 4, 0, 4),
                };
                bulletBuffer.Append(line[2..]);
                continue;
            }

            // Continuation line for the current bullet (indented).
            if (currentList is not null && line.Length > 0 && char.IsWhiteSpace(line[0]))
            {
                if (bulletBuffer.Length > 0) bulletBuffer.Append(' ');
                bulletBuffer.Append(line.Trim());
                continue;
            }

            // Blank line — close any open block.
            if (line.Length == 0)
            {
                EndList(); EndParagraph();
                continue;
            }

            // Plain paragraph text.
            currentParagraph ??= new Paragraph { Margin = new Thickness(0, 2, 0, 2) };
            if (currentParagraph.Inlines.Count > 0) currentParagraph.Inlines.Add(new LineBreak());
            AppendInline(currentParagraph, line);
        }
        EndList();
        EndParagraph();
        return doc;
    }

    private static void AppendInline(Paragraph p, string text)
    {
        // Walk the string token-by-token. The two "rich" tokens are **bold**
        // and `code`; everything else flows through as a plain Run. Critical
        // invariant: every branch must advance `i` strictly, otherwise a
        // standalone '*' (single asterisk, no closing pair) deadlocks the
        // dialog — v2.15.1 shipped with that bug and froze on Help > Release
        // Notes the moment the CHANGELOG contained a stray '*'.
        int i = 0;
        while (i < text.Length)
        {
            // **bold**
            if (i + 1 < text.Length && text[i] == '*' && text[i + 1] == '*')
            {
                int end = text.IndexOf("**", i + 2, StringComparison.Ordinal);
                if (end < 0)
                {
                    // No closing pair — emit the rest verbatim so we don't
                    // chew the buffer with another asterisk later.
                    p.Inlines.Add(new Run(text[i..]));
                    return;
                }
                p.Inlines.Add(new Bold(new Run(text[(i + 2)..end])));
                i = end + 2;
                continue;
            }
            // `code`
            if (text[i] == '`')
            {
                int end = text.IndexOf('`', i + 1);
                if (end < 0)
                {
                    p.Inlines.Add(new Run(text[i..]));
                    return;
                }
                p.Inlines.Add(new Run(text[(i + 1)..end])
                {
                    FontFamily = new System.Windows.Media.FontFamily("Consolas, Courier New"),
                });
                i = end + 1;
                continue;
            }
            // Plain text up to the next * or ` (or end of string). When `next`
            // equals `i` the current char is a stray special — emit it as a
            // single-character literal Run and advance to break the cycle.
            int next = text.IndexOfAny(new[] { '*', '`' }, i + 1);
            if (next < 0)
            {
                p.Inlines.Add(new Run(text[i..]));
                return;
            }
            p.Inlines.Add(new Run(text[i..next]));
            i = next;
        }
    }
}
