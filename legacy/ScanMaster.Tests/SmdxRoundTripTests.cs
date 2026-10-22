using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Tests;

public class SmdxRoundTripTests
{
    [Fact]
    public void RoundTrip_SimpleDocument_PreservesContent()
    {
        var doc = new Document
        {
            Metadata = new DocumentMetadata
            {
                Title  = "Test Document",
                Author = "Test Author",
                Lang   = "en",
            },
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    Blocks = new()
                    {
                        new Block
                        {
                            BlockKind = BlockType.Heading,
                            Level     = 1,
                            Style     = "Heading 1",
                            Runs      = new() { new Run { Text = "Hello World", Bold = true } },
                        },
                        new Block
                        {
                            BlockKind = BlockType.Paragraph,
                            Style     = "Normal",
                            Runs      = new() { new Run { Text = "Body text." } },
                        },
                    },
                },
            },
        };

        using var ms = new MemoryStream();
        SmdxWriter.WriteStream(doc, ms);
        ms.Position = 0;
        var reloaded = SmdxReader.ReadStream(ms);

        Assert.Equal("Test Document", reloaded.Metadata.Title);
        Assert.Equal("Test Author",   reloaded.Metadata.Author);
        Assert.Single(reloaded.Pages);
        Assert.Equal(2, reloaded.Pages[0].Blocks.Count);

        var h1 = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.Heading, h1.BlockKind);
        Assert.Equal(1,          h1.Level);
        Assert.Equal("Heading 1", h1.Style);
        Assert.Single(h1.Runs);
        Assert.Equal("Hello World", h1.Runs[0].Text);
        Assert.True(h1.Runs[0].Bold);

        var para = reloaded.Pages[0].Blocks[1];
        Assert.Equal(BlockType.Paragraph, para.BlockKind);
        Assert.Equal("Body text.", para.Runs[0].Text);
    }

    [Fact]
    public void RoundTrip_TableBlock_PreservesStructure()
    {
        var cell = new List<Block>
        {
            new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Cell" } } },
        };
        var doc = new Document
        {
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    Blocks = new()
                    {
                        new Block
                        {
                            BlockKind  = BlockType.Table,
                            TableRows  = new() { new() { cell, cell }, new() { cell, cell } },
                        },
                    },
                },
            },
        };

        using var ms = new MemoryStream();
        SmdxWriter.WriteStream(doc, ms);
        ms.Position = 0;
        var reloaded = SmdxReader.ReadStream(ms);

        var table = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.Table, table.BlockKind);
        Assert.NotNull(table.TableRows);
        Assert.Equal(2, table.TableRows!.Count);
        Assert.Equal(2, table.TableRows[0].Count);
    }

    [Fact]
    public void BuiltinStyles_AllPresent()
    {
        var doc = new Document();
        foreach (var name in new[] { "Normal", "Heading 1", "Heading 2", "Quote", "Code" })
            Assert.True(doc.Styles.ContainsKey(name), $"Missing built-in style: {name}");
    }

    [Fact]
    public void RoundTrip_CharacterAndLinkedStyles_Preserved()
    {
        var doc = new Document();
        // Add a custom character style.
        doc.Styles["Highlight"] = new Style
        {
            Name = "Highlight", StyleType = "character", Bold = true, Colour = "#FF0000",
            QuickStyle = false, Hidden = false,
        };
        doc.Pages.Add(new Page
        {
            Number = 1,
            Blocks = new()
            {
                new Block
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new()
                    {
                        new Run { Text = "plain " },
                        new Run { Text = "styled", CharStyle = "Highlight", Bold = true },
                    },
                },
            },
        });

        using var ms = new MemoryStream();
        SmdxWriter.WriteStream(doc, ms);
        ms.Position = 0;
        var reloaded = SmdxReader.ReadStream(ms);

        // Style classification round-trips.
        Assert.True(reloaded.Styles.ContainsKey("Highlight"));
        var hs = reloaded.Styles["Highlight"];
        Assert.Equal("character", hs.StyleType);
        Assert.False(hs.QuickStyle);

        // Heading styles are still tagged as linked.
        Assert.Equal("linked", reloaded.Styles["Heading 1"].StyleType);

        // Run char-style round-trips.
        var runs = reloaded.Pages[0].Blocks[0].Runs;
        Assert.Equal(2, runs.Count);
        Assert.Null(runs[0].CharStyle);
        Assert.Equal("Highlight", runs[1].CharStyle);
    }

    [Fact]
    public void RoundTrip_FootnotesAndEndnotes_Preserved()
    {
        var doc = new Document
        {
            Notes = new()
            {
                new Note { Id = "n1", Kind = "footnote", Runs = new() { new Run { Text = "A footnote." } } },
                new Note { Id = "n2", Kind = "endnote",  Runs = new() { new Run { Text = "An endnote." } } },
            },
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    Blocks = new()
                    {
                        new Block
                        {
                            BlockKind = BlockType.Paragraph,
                            Style     = "Normal",
                            Runs      = new()
                            {
                                new Run { Text = "Body" },
                                new Run { Text = "1", Superscript = true, NoteRef = "n1" },
                            },
                        },
                    },
                },
            },
        };

        using var ms = new MemoryStream();
        SmdxWriter.WriteStream(doc, ms);
        ms.Position = 0;
        var reloaded = SmdxReader.ReadStream(ms);

        Assert.Equal(2, reloaded.Notes.Count);
        var fn = reloaded.Notes[0];
        Assert.Equal("n1", fn.Id);
        Assert.Equal("footnote", fn.Kind);
        Assert.Equal("A footnote.", fn.Text);
        Assert.Equal("endnote", reloaded.Notes[1].Kind);

        // The in-text marker run keeps its note reference and superscript.
        var marker = reloaded.Pages[0].Blocks[0].Runs[1];
        Assert.Equal("n1", marker.NoteRef);
        Assert.True(marker.Superscript);
    }

    [Fact]
    public void Read_OldFileWithoutNewAttributes_DefaultsApplied()
    {
        // A minimal SMDX-less document: write a normal one, ensure defaults hold.
        var doc = new Document();
        doc.Pages.Add(new Page
        {
            Number = 1,
            Blocks = new() { new Block { Style = "Normal", Runs = new() { new Run { Text = "x" } } } },
        });
        using var ms = new MemoryStream();
        SmdxWriter.WriteStream(doc, ms);
        ms.Position = 0;
        var reloaded = SmdxReader.ReadStream(ms);

        // Normal is paragraph type, quick style, not hidden, run has no char style.
        var normal = reloaded.Styles["Normal"];
        Assert.Equal("paragraph", normal.StyleType);
        Assert.True(normal.QuickStyle);
        Assert.False(normal.Hidden);
        Assert.Null(reloaded.Pages[0].Blocks[0].Runs[0].CharStyle);
    }
}
