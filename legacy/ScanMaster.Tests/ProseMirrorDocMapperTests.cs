using System.Collections.Generic;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Interop;

namespace ScanMaster.Tests;

public class ProseMirrorDocMapperTests
{
    [Fact]
    public void RoundTrip_HeadingsAndAllRunFormatting_Preserved()
    {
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
                            BlockKind = BlockType.Heading,
                            Level = 2,
                            Style = "Heading 2",
                            Alignment = "center",
                            Runs = new() { new Run { Text = "Section Title", Bold = true } },
                        },
                        new Block
                        {
                            BlockKind = BlockType.Paragraph,
                            Runs = new()
                            {
                                new Run
                                {
                                    Text = "Fancy",
                                    Bold = true,
                                    Italic = true,
                                    Underline = true,
                                    Strikethrough = true,
                                    Superscript = true,
                                    FontFace = "Calibri",
                                    FontSize = 24,
                                    Colour = "#FF0000",
                                    Highlight = "#FFFF00",
                                    Lang = "en-GB",
                                    Direction = "ltr",
                                },
                                new Run { Text = " plain" },
                            },
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        var heading = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.Heading, heading.BlockKind);
        Assert.Equal(2, heading.Level);
        Assert.Equal("Heading 2", heading.Style);
        Assert.Equal("center", heading.Alignment);
        Assert.Equal("Section Title", heading.Runs[0].Text);
        Assert.True(heading.Runs[0].Bold);

        var run = reloaded.Pages[0].Blocks[1].Runs[0];
        Assert.Equal("Fancy", run.Text);
        Assert.True(run.Bold);
        Assert.True(run.Italic);
        Assert.True(run.Underline);
        Assert.True(run.Strikethrough);
        Assert.True(run.Superscript);
        Assert.False(run.Subscript);
        Assert.Equal("Calibri", run.FontFace);
        Assert.Equal(24, run.FontSize);
        Assert.Equal("#FF0000", run.Colour);
        Assert.Equal("#FFFF00", run.Highlight);
        Assert.Equal("en-GB", run.Lang);
        Assert.Equal("ltr", run.Direction);
        Assert.Equal(" plain", reloaded.Pages[0].Blocks[1].Runs[1].Text);
    }

    [Fact]
    public void RoundTrip_NestedLists_Preserved()
    {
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
                            BlockKind = BlockType.List, Level = 1, IsOrdered = false, ListStyle = "bullet",
                            Runs = new() { new Run { Text = "Top item" } },
                        },
                        new Block
                        {
                            BlockKind = BlockType.List, Level = 2, IsOrdered = true, ListStyle = "arabic", ListStart = 3,
                            Runs = new() { new Run { Text = "Nested item" } },
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        var top = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.List, top.BlockKind);
        Assert.Equal(1, top.Level);
        Assert.False(top.IsOrdered);
        Assert.Equal("bullet", top.ListStyle);

        var nested = reloaded.Pages[0].Blocks[1];
        Assert.Equal(2, nested.Level);
        Assert.True(nested.IsOrdered);
        Assert.Equal("arabic", nested.ListStyle);
        Assert.Equal(3, nested.ListStart);
        Assert.Equal("Nested item", nested.Runs[0].Text);
    }

    [Fact]
    public void RoundTrip_MultiBlockTableCell_Preserved()
    {
        var cellWithTwoParagraphs = new List<Block>
        {
            new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Cell paragraph one." } } },
            new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Cell paragraph two." } } },
        };
        var plainCell = new List<Block>
        {
            new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Plain cell." } } },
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
                            BlockKind = BlockType.Table,
                            TableRows = new() { new() { cellWithTwoParagraphs, plainCell } },
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        var table = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.Table, table.BlockKind);
        var firstCell = table.TableRows![0][0];
        Assert.Equal(2, firstCell.Count);
        Assert.Equal("Cell paragraph one.", firstCell[0].Runs[0].Text);
        Assert.Equal("Cell paragraph two.", firstCell[1].Runs[0].Text);
        Assert.Equal("Plain cell.", table.TableRows[0][1][0].Runs[0].Text);
    }

    [Fact]
    public void RoundTrip_Image_Preserved()
    {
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
                            BlockKind = BlockType.Image,
                            ImagePath = "images/fig1.png",
                            ImageAlt = "Portrait test image, 900 by 2400 pixels",
                            ImageWidth = 900,
                            ImageHeight = 2400,
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        var img = reloaded.Pages[0].Blocks[0];
        Assert.Equal(BlockType.Image, img.BlockKind);
        Assert.Equal("images/fig1.png", img.ImagePath);
        Assert.Equal("Portrait test image, 900 by 2400 pixels", img.ImageAlt);
        Assert.Equal(900, img.ImageWidth);
        Assert.Equal(2400, img.ImageHeight);
    }

    [Fact]
    public void RoundTrip_FootnoteWithNoteRef_Preserved()
    {
        var doc = new Document
        {
            Notes = new()
            {
                new Note { Id = "n1", Kind = "footnote", Runs = new() { new Run { Text = "A footnote body." } } },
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
                            Runs = new()
                            {
                                new Run { Text = "Body" },
                                new Run { Text = "1", Superscript = true, NoteRef = "n1" },
                            },
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        Assert.Single(reloaded.Notes);
        Assert.Equal("n1", reloaded.Notes[0].Id);
        Assert.Equal("footnote", reloaded.Notes[0].Kind);
        Assert.Equal("A footnote body.", reloaded.Notes[0].Text);

        var marker = reloaded.Pages[0].Blocks[0].Runs[1];
        Assert.Equal("n1", marker.NoteRef);
        Assert.True(marker.Superscript);
    }

    [Fact]
    public void RoundTrip_SsmlTaggedRun_Preserved()
    {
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
                            BlockKind = BlockType.Paragraph,
                            Runs = new()
                            {
                                new Run
                                {
                                    Text = "slow down",
                                    SsmlTag = "rate",
                                    SsmlAttrs = new Dictionary<string, string> { ["speed"] = "-2" },
                                },
                            },
                        },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        var run = reloaded.Pages[0].Blocks[0].Runs[0];
        Assert.Equal("rate", run.SsmlTag);
        Assert.NotNull(run.SsmlAttrs);
        Assert.Equal("-2", run.SsmlAttrs!["speed"]);
    }

    [Fact]
    public void RoundTrip_MultiPageWithDistinctHeadersAndFooters_Preserved()
    {
        var doc = new Document
        {
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    Header = new() { new Block { Runs = new() { new Run { Text = "Page 1 header" } } } },
                    Footer = new() { new Block { Runs = new() { new Run { Text = "Page 1 footer" } } } },
                    Blocks = new() { new Block { Runs = new() { new Run { Text = "Page 1 body" } } } },
                },
                new Page
                {
                    Number = 2,
                    Header = new() { new Block { Runs = new() { new Run { Text = "Page 2 header" } } } },
                    Footer = new() { new Block { Runs = new() { new Run { Text = "Page 2 footer" } } } },
                    Blocks = new() { new Block { Runs = new() { new Run { Text = "Page 2 body" } } } },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        Assert.Equal(2, reloaded.Pages.Count);
        Assert.Equal("Page 1 header", reloaded.Pages[0].Header[0].Runs[0].Text);
        Assert.Equal("Page 1 footer", reloaded.Pages[0].Footer[0].Runs[0].Text);
        Assert.Equal("Page 1 body", reloaded.Pages[0].Blocks[0].Runs[0].Text);
        Assert.Equal("Page 2 header", reloaded.Pages[1].Header[0].Runs[0].Text);
        Assert.Equal("Page 2 footer", reloaded.Pages[1].Footer[0].Runs[0].Text);
        Assert.Equal("Page 2 body", reloaded.Pages[1].Blocks[0].Runs[0].Text);
        // Distinct per page, not accidentally shared/aliased.
        Assert.NotEqual(reloaded.Pages[0].Header[0].Runs[0].Text, reloaded.Pages[1].Header[0].Runs[0].Text);
    }

    [Fact]
    public void RoundTrip_StylesAndMetadata_Preserved()
    {
        var doc = new Document
        {
            Metadata = new DocumentMetadata { Title = "My Doc", Author = "Someone", Lang = "fr" },
        };
        doc.Styles["Highlight"] = new Style
        {
            Name = "Highlight", StyleType = "character", Bold = true, Colour = "#00FF00", QuickStyle = false,
        };
        doc.Pages.Add(new Page
        {
            Number = 1,
            Blocks = new()
            {
                new Block
                {
                    Runs = new() { new Run { Text = "styled", CharStyle = "Highlight" } },
                },
            },
        });

        var reloaded = RoundTrip(doc);

        Assert.Equal("My Doc", reloaded.Metadata.Title);
        Assert.Equal("Someone", reloaded.Metadata.Author);
        Assert.Equal("fr", reloaded.Metadata.Lang);
        Assert.True(reloaded.Styles.ContainsKey("Highlight"));
        Assert.Equal("character", reloaded.Styles["Highlight"].StyleType);
        Assert.False(reloaded.Styles["Highlight"].QuickStyle);
        Assert.Equal("Highlight", reloaded.Pages[0].Blocks[0].Runs[0].CharStyle);
    }

    [Fact]
    public void RoundTrip_EmptyHeaderFooterAndParagraph_DoesNotThrow()
    {
        // Phase 17 regression test: ProseMirror's Node.toJSON() omits the "content" key
        // entirely for any node with zero children (prosemirror-model.mjs: `if (this.content.size)
        // obj.content = ...`), so an empty Header/Footer (the common case -- most pages don't
        // have one) or an empty paragraph produces JSON with no "content" key at all, not an
        // empty array. Caught via a real crash in EditorPerfHarness's 150,000-block test (which,
        // unlike every earlier Phase 13-15 test document, didn't set Header/Footer) -- this test
        // reproduces the same shape at unit-test scale so it can't regress silently again.
        var doc = new Document
        {
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    // Header/Footer deliberately left as their default empty List<Block>.
                    Blocks = new()
                    {
                        new Block { BlockKind = BlockType.Paragraph, Runs = new() }, // empty paragraph
                        new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Real text" } } },
                    },
                },
            },
        };

        var reloaded = RoundTrip(doc);

        Assert.Empty(reloaded.Pages[0].Header);
        Assert.Empty(reloaded.Pages[0].Footer);
        Assert.Equal(2, reloaded.Pages[0].Blocks.Count);
        Assert.Empty(reloaded.Pages[0].Blocks[0].Runs);
        Assert.Equal("Real text", reloaded.Pages[0].Blocks[1].Runs[0].Text);
    }

    private static Document RoundTrip(Document doc)
    {
        var json = ProseMirrorDocMapper.ToJson(doc);
        return ProseMirrorDocMapper.FromJson(json);
    }
}
