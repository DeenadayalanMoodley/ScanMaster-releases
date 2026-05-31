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
}
