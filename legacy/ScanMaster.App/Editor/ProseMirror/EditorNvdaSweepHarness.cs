// Phase 16 of the WebView2/ProseMirror editor migration (plan "cozy-sniffing-zephyr.md").
// Unlike EditorApiHarness (Phase 14, headless pass/fail, closes itself in seconds), this opens
// a real, PERSISTENT window hosting the production ScanMasterProseMirrorEditor loaded with a
// document covering every behavior Phase 16 must re-verify with real NVDA: heading levels,
// lists, a table, a native-element-backed named style (Quote -> blockquote, per the corrected
// Phase 12.4 finding), a footnote (doc-noteref marker), a regular image, the EXACT 900x2400
// portrait test image from scratch_regression/img_tall.png (the same image that started the
// whole v2.21.3-2.21.5 RichEdit investigation -- Phase 11/12 tested it via generic HTML/a
// throwaway schema; this is the first time it's tested against the PRODUCTION schema), and
// header/footer content (Phase 12.3's chosen Design B). A toolbar button drives a Say-All
// Approach A simulation (real selection movement per paragraph, matching Phase 12.2's winning
// design) with real SAPI speech via System.Speech so playback/interruption behavior is genuine.
//
// Launched via `ScanMaster.exe --editor-nvda-sweep`, stays open until the user closes it --
// deliberately NOT auto-closed like EditorApiHarness, since a human with NVDA needs to actually
// read through it. Results are recorded by the user, not by this harness (there is no
// automated way to observe screen-reader output).

using System;
using System.Collections.Generic;
using System.Speech.Synthesis;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor.ProseMirror;

public static class EditorNvdaSweepHarness
{
    public static async void ShowAsync()
    {
        var editor = new ScanMasterProseMirrorEditor();
        var statusText = new TextBlock { Margin = new Thickness(8), TextWrapping = TextWrapping.Wrap };
        var sayAllButton = new Button { Content = "_Simulate Say-All (Approach A: real selection)", Margin = new Thickness(8, 8, 8, 0), Padding = new Thickness(8, 4, 8, 4) };
        var stopButton = new Button { Content = "_Stop", Margin = new Thickness(0, 8, 8, 0), Padding = new Thickness(8, 4, 8, 4) };
        var toolbar = new StackPanel { Orientation = Orientation.Horizontal };
        toolbar.Children.Add(sayAllButton);
        toolbar.Children.Add(stopButton);

        var instructions = new TextBlock
        {
            Margin = new Thickness(8, 0, 8, 8),
            TextWrapping = TextWrapping.Wrap,
            Text = "Phase 16 NVDA sweep -- production schema (not the Phase 11/12 spike). With NVDA " +
                   "running, read through the document below (arrow keys and/or the H/L/T quick-nav " +
                   "keys if browse mode engages) and confirm: heading levels 1-2 announce correctly; " +
                   "the bullet and numbered list items announce as list items; the table is navigable " +
                   "with row/column info; the Quote paragraph announces as \"block quote\"; the " +
                   "footnote marker \"1\" is distinguishable from plain text; the regular image announces " +
                   "with its alt text; the PORTRAIT image (the tall one, same shape as the original " +
                   "v2.21.3-2.21.5 regression) can be reached AND you can arrow PAST it to the text " +
                   "after it, not just onto it; and the header/footer text is reachable and its region " +
                   "is perceivable in some form. Click \"Simulate Say-All\" to drive real selection " +
                   "movement paragraph-by-paragraph with real speech, and confirm NVDA follows it " +
                   "without double-announcing.",
        };

        var root = new DockPanel();
        DockPanel.SetDock(instructions, Dock.Top);
        root.Children.Add(instructions);
        DockPanel.SetDock(toolbar, Dock.Top);
        root.Children.Add(toolbar);
        DockPanel.SetDock(statusText, Dock.Top);
        root.Children.Add(statusText);
        root.Children.Add(editor);

        var window = new Window
        {
            Title = "Phase 16 -- Production editor NVDA sweep",
            Width = 1000,
            Height = 800,
            Content = root,
        };

        List<(int Start, int End)>? paragraphRanges = null;
        bool stopRequested = false;
        SpeechSynthesizer? synth = null;

        sayAllButton.Click += async (_, _) =>
        {
            stopRequested = false;
            synth ??= new SpeechSynthesizer();
            if (paragraphRanges is null)
            {
                statusText.Text = "Not ready yet -- document still loading.";
                return;
            }
            foreach (var (start, end) in paragraphRanges)
            {
                if (stopRequested) break;
                await editor.SelectAsync(start, end);
                var text = await editor.GetTextRangeAsync(start, end);
                statusText.Text = $"Say-All: \"{Trunc(text)}\"";
                var tcs = new TaskCompletionSource<bool>();
                synth.SpeakCompleted += Handler;
                synth.SpeakAsync(text);
                await tcs.Task;
                void Handler(object? s, SpeakCompletedEventArgs e)
                {
                    synth.SpeakCompleted -= Handler;
                    tcs.TrySetResult(true);
                }
            }
            statusText.Text = stopRequested ? "Say-All stopped." : "Say-All finished.";
        };
        stopButton.Click += (_, _) =>
        {
            stopRequested = true;
            synth?.SpeakAsyncCancelAll();
        };

        window.Show();

        try
        {
            statusText.Text = "Initializing WebView2...";
            await editor.InitializeAsync();
            statusText.Text = "Loading sweep document...";
            var doc = BuildSweepDocument();
            await editor.LoadDocumentAsync(doc);
            paragraphRanges = await ComputeParagraphRanges(editor);
            statusText.Text = $"Ready. {paragraphRanges.Count} paragraphs loaded for Say-All simulation. " +
                               "Read through with NVDA now.";
        }
        catch (Exception ex)
        {
            statusText.Text = $"FAILED to initialize/load: {ex.Message}";
        }
    }

    private static async Task<List<(int Start, int End)>> ComputeParagraphRanges(ScanMasterProseMirrorEditor editor)
    {
        // Reuses the same primitive Say-All would actually use in production
        // (Phase 18): GetParagraphStyleRangesAsync already returns per-paragraph
        // (start, end, styleName) ranges via the production schema.
        var styleRanges = await editor.GetParagraphStyleRangesAsync();
        var result = new List<(int, int)>();
        foreach (var (start, end, _) in styleRanges) result.Add((start, end));
        return result;
    }

    private static string Trunc(string s) => s.Length <= 50 ? s : s[..50] + "...";

    private static Document BuildSweepDocument()
    {
        Run R(string t) => new() { Text = t };
        Block P(string t) => new() { BlockKind = BlockType.Paragraph, Runs = new() { R(t) } };
        Block H(int level, string t) => new() { BlockKind = BlockType.Heading, Level = level, Style = $"Heading {level}", Runs = new() { R(t) } };

        var cellA1 = new List<Block> { P("Row 1, Cell A") };
        var cellB1 = new List<Block> { P("Row 1, Cell B") };
        var cellA2 = new List<Block> { P("Row 2, Cell A") };
        var cellB2 = new List<Block> { P("Row 2, Cell B") };

        var portraitImageBase64 = TallImageAssets.PortraitTestImageBase64;

        var blocks = new List<Block>
        {
            H(1, "Phase 16 NVDA Sweep Document"),
            P("SENTINEL_START This paragraph precedes everything else, for confirming Say-All order."),
            H(2, "Heading level 2"),
            P("A normal paragraph with plain text, to check basic paragraph reading."),
            new Block { BlockKind = BlockType.Quote, Style = "Quote", Runs = new() { R("A blockquote paragraph, mapped to a real <blockquote> element per the corrected Phase 12.4 finding.") } },
            H(2, "Lists"),
            new Block { BlockKind = BlockType.List, IsOrdered = false, ListStyle = "bullet", Runs = new() { R("First bullet item") } },
            new Block { BlockKind = BlockType.List, IsOrdered = false, ListStyle = "bullet", Runs = new() { R("Second bullet item") } },
            new Block { BlockKind = BlockType.List, IsOrdered = true, ListStyle = "arabic", Runs = new() { R("First numbered item") } },
            new Block { BlockKind = BlockType.List, IsOrdered = true, ListStyle = "arabic", Runs = new() { R("Second numbered item") } },
            H(2, "Table"),
            new Block { BlockKind = BlockType.Table, TableRows = new() { new() { cellA1, cellB1 }, new() { cellA2, cellB2 } } },
            H(2, "Footnote"),
            new Block
            {
                BlockKind = BlockType.Paragraph,
                Runs = new() { R("Body text with a footnote marker"), new Run { Text = "1", NoteRef = "fn1" }, R(" right after this word.") },
            },
            H(2, "Regular image"),
            new Block { BlockKind = BlockType.Image, ImageAlt = "An 8 by 8 solid red square test image", ImageWidth = 8, ImageHeight = 8 },
            H(2, "Portrait image (the v2.21.3-2.21.5 regression case, now on the production schema)"),
            P("BEFORE_IMAGE Text immediately before the portrait image below."),
            new Block { BlockKind = BlockType.Image, ImagePath = "data:image/png;base64," + portraitImageBase64, ImageAlt = "Portrait test image, 900 by 2400 pixels", ImageWidth = 900, ImageHeight = 2400 },
            P("AFTER_IMAGE Text immediately after the image -- reachable only if the caret can actually move past it."),
            H(2, "End of document"),
            P("SENTINEL_END This is the last paragraph."),
        };

        return new Document
        {
            Notes = new() { new Note { Id = "fn1", Kind = "footnote", Runs = new() { R("This is the footnote body text for marker 1.") } } },
            Pages = new()
            {
                new ScanMaster.Core.Dom.Page
                {
                    Number = 1,
                    Header = new() { P("Sweep Document -- Chapter 1") },
                    Footer = new() { P("Page 1") },
                    Blocks = blocks,
                },
            },
        };
    }
}
