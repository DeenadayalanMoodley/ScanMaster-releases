using System;
using System.Collections.Generic;
using System.Windows;
using Dom = ScanMaster.Core.Dom;

namespace ScanMaster.RichEditSpike;

public partial class App : Application
{
    /// <summary>Phase 4 tooling: set SCANMASTER_GEN_TESTDOC=&lt;path&gt; to
    /// write a single .smdx document exercising every NVDA-relevant editor
    /// feature (heading levels, named styles, character formatting, lists,
    /// a table, an image with alt text, a footnote) instead of showing the
    /// spike UI -- lets a human open the result directly in ScanMaster for
    /// a real NVDA regression sweep, without needing to build it by hand in
    /// the editor first. Pure Dom + SmdxWriter, no RichEdit control touched.</summary>
    protected override void OnStartup(StartupEventArgs e)
    {
        var outPath = Environment.GetEnvironmentVariable("SCANMASTER_GEN_TESTDOC");
        if (!string.IsNullOrEmpty(outPath))
        {
            ScanMaster.Core.Format.SmdxWriter.WriteFile(BuildNvdaTestDocument(), outPath);
            Console.WriteLine($"Wrote NVDA test document to {outPath}");

            // Verify it round-trips through the SAME reader the real app uses
            // for File > Open, rather than trusting the writer blindly.
            var readBack = ScanMaster.Core.Format.SmdxReader.ReadFile(outPath);
            Console.WriteLine($"Read-back check: {readBack.Pages.Count} page(s), " +
                $"{readBack.Pages[0].Blocks.Count} block(s), {readBack.Notes.Count} note(s), " +
                $"{readBack.ImageData.Count} image(s).");
            Shutdown();
            return;
        }
        base.OnStartup(e);
    }

    private static Dom.Document BuildNvdaTestDocument()
    {
        Dom.Block P(string text, bool bold = false, bool italic = false) => new()
        {
            BlockKind = Dom.BlockType.Paragraph,
            Runs = new List<Dom.Run> { new() { Text = text, Bold = bold, Italic = italic } },
        };

        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new List<Dom.Block>
            {
                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 1,
                    Runs = new List<Dom.Run> { new() { Text = "NVDA Regression Sweep Test Document" } },
                },
                P("This document exercises every editor feature with NVDA-relevant behavior. " +
                  "Read it start to finish with NVDA's Say-All (Insert+Down), then again with " +
                  "the caret one character/word at a time, per the checklist provided separately."),

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Heading levels" } },
                },
                P("The heading above should announce as \"Heading level 2\". The next three headings are levels 3 through 5."),
                new() { BlockKind = Dom.BlockType.Heading, Level = 3, Runs = new List<Dom.Run> { new() { Text = "A level 3 heading" } } },
                new() { BlockKind = Dom.BlockType.Heading, Level = 4, Runs = new List<Dom.Run> { new() { Text = "A level 4 heading" } } },
                new() { BlockKind = Dom.BlockType.Heading, Level = 5, Runs = new List<Dom.Run> { new() { Text = "A level 5 heading" } } },

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Named paragraph styles" } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Quote, Style = "Quote",
                    Runs = new List<Dom.Run> { new() { Text = "This paragraph uses the Quote style. With NVDA's \"Report style\" setting ON, moving the caret into it should announce \"Quote\"." } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Code, Style = "Code",
                    Runs = new List<Dom.Run> { new() { Text = "This paragraph uses the Code style." } },
                },
                P("This is a plain Normal paragraph, for contrast with the two styled ones above."),

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Character formatting" } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Runs = new List<Dom.Run>
                    {
                        new() { Text = "Plain text, then " },
                        new() { Text = "bold", Bold = true },
                        new() { Text = ", then " },
                        new() { Text = "italic", Italic = true },
                        new() { Text = ", then " },
                        new() { Text = "underlined", Underline = true },
                        new() { Text = ", then " },
                        new() { Text = "struck through", Strikethrough = true },
                        new() { Text = ", then " },
                        new() { Text = "colored red", Colour = "#FF0000" },
                        new() { Text = ", then " },
                        new() { Text = "highlighted yellow", Highlight = "#FFFF00" },
                        new() { Text = ", then plain again. With NVDA's \"Report font attributes\" settings on, arrowing through this line character-by-character should announce each formatting change." },
                    },
                },

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Lists" } },
                },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = false, Runs = new List<Dom.Run> { new() { Text = "First bullet item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = false, Runs = new List<Dom.Run> { new() { Text = "Second bullet item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = true, ListStyle = "arabic", Runs = new List<Dom.Run> { new() { Text = "First numbered item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = true, ListStyle = "arabic", Runs = new List<Dom.Run> { new() { Text = "Second numbered item" } } },

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Footnote" } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Runs = new List<Dom.Run>
                    {
                        new() { Text = "This sentence has a footnote marker" },
                        new() { Text = "1", NoteRef = "fn1", Superscript = true },
                        new() { Text = " right after it." },
                    },
                },

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Table" } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Table,
                    TableRows = new List<List<List<Dom.Block>>>
                    {
                        new() { new() { P("Header A") }, new() { P("Header B") } },
                        new() { new() { P("Row 1, Cell A") }, new() { P("Row 1, Cell B") } },
                        new() { new() { P("Row 2, Cell A") }, new() { P("Row 2, Cell B") } },
                    },
                },

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Image with alt text" } },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Image,
                    ImagePath = "images/test-image.png",
                    ImageAlt  = "A small solid red square, used to test image alt-text announcement",
                    ImageWidth = 8, ImageHeight = 8,
                },
                P("Paragraph after the small image, to confirm reading continues correctly past it."),

                // A realistically large PORTRAIT image -- the shape of a real
                // book illustration. This is deliberately here because the
                // 8x8 square above is far too small to exercise the bug that
                // actually broke image announcement in practice: an image
                // embedded taller than the viewport breaks RichEdit's
                // vertical arrow-key hit-testing, so the caret can never land
                // on it and NVDA never announces it. Arrow DOWN through this
                // one specifically -- the caret must stop on it, not skip it
                // or get stuck on the paragraph above.
                P("The next image is a large portrait image. Arrow down onto it: NVDA should announce it, and you should be able to keep arrowing past it to the paragraph below."),
                new()
                {
                    BlockKind = Dom.BlockType.Image,
                    ImagePath = "images/tall-image.png",
                    ImageAlt  = "A large portrait test image, 900 by 2400 pixels",
                    ImageWidth = 900, ImageHeight = 2400,
                },
                P("Paragraph after the large portrait image. If you reached this line by arrowing down, the oversized-image navigation dead zone is gone."),

                P("The next image is very wide and short."),
                new()
                {
                    BlockKind = Dom.BlockType.Image,
                    ImagePath = "images/wide-image.png",
                    ImageAlt  = "A very wide test image, 3000 by 400 pixels",
                    ImageWidth = 3000, ImageHeight = 400,
                },
                P("Paragraph after the wide image."),

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "Page break" } },
                },
                P("The next block is an in-page page break; text should continue flowing after it with no phantom blank line announced."),
                new() { BlockKind = Dom.BlockType.Break, BreakType = "page" },
                P("This paragraph is after the in-page page break."),

                new()
                {
                    BlockKind = Dom.BlockType.Heading, Level = 2,
                    Runs = new List<Dom.Run> { new() { Text = "End of document" } },
                },
                P("This is the last paragraph. If Say-All reached here without NVDA silently stopping early or skipping content, the virtual-buffer ordering check passes."),
            },
        };

        var doc = new Dom.Document
        {
            Metadata = new Dom.DocumentMetadata { Title = "NVDA Regression Sweep Test Document" },
            Pages = new List<Dom.Page> { page },
            Notes = new List<Dom.Note>
            {
                new() { Id = "fn1", Kind = "footnote", Runs = new List<Dom.Run> { new() { Text = "This is the footnote body text." } } },
            },
            ImageData = new Dictionary<string, byte[]>
            {
                ["images/test-image.png"] = MakeRedSquarePng(),
                ["images/tall-image.png"] = MakeSolidPng(900, 2400, System.Drawing.Color.SteelBlue),
                ["images/wide-image.png"] = MakeSolidPng(3000, 400, System.Drawing.Color.SeaGreen),
            },
        };
        return doc;
    }

    /// <summary>A solid PNG at the given pixel size -- used for the large
    /// portrait/wide cases, which exist so a human NVDA sweep actually
    /// exercises oversized-image caret navigation rather than only the
    /// harmless 8x8 square.</summary>
    private static byte[] MakeSolidPng(int width, int height, System.Drawing.Color color)
    {
        using var bitmap = new System.Drawing.Bitmap(width, height);
        using (var g = System.Drawing.Graphics.FromImage(bitmap))
            g.Clear(color);
        using var ms = new System.IO.MemoryStream();
        bitmap.Save(ms, System.Drawing.Imaging.ImageFormat.Png);
        return ms.ToArray();
    }

    private static byte[] MakeRedSquarePng()
    {
        using var bitmap = new System.Drawing.Bitmap(8, 8);
        using (var g = System.Drawing.Graphics.FromImage(bitmap))
            g.Clear(System.Drawing.Color.Red);
        using var ms = new System.IO.MemoryStream();
        bitmap.Save(ms, System.Drawing.Imaging.ImageFormat.Png);
        return ms.ToArray();
    }
}
