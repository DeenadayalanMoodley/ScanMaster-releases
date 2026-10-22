using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Import;
using DomRun = ScanMaster.Core.Dom.Run;

namespace ScanMaster.Tests;

public class ImporterTests
{
    // -----------------------------------------------------------------
    // Plain text
    // -----------------------------------------------------------------

    [Fact]
    public void PlainText_SinglePage()
    {
        var tmp = Path.GetTempFileName() + ".txt";
        File.WriteAllText(tmp, "Hello world\nSecond line");
        try
        {
            var doc = new PlainTextImporter().Import(tmp, new ImportOptions { LinesPerPage = 100 });
            Assert.Single(doc.Pages);
            Assert.Equal(2, doc.Pages[0].Blocks.Count);
            Assert.Equal("Hello world", doc.Pages[0].Blocks[0].Runs[0].Text);
        }
        finally { File.Delete(tmp); }
    }

    [Fact]
    public void PlainText_MultiPage()
    {
        var lines = string.Join("\n", Enumerable.Range(1, 10).Select(i => $"Line {i}"));
        var tmp   = Path.GetTempFileName() + ".txt";
        File.WriteAllText(tmp, lines);
        try
        {
            var doc = new PlainTextImporter().Import(tmp, new ImportOptions { LinesPerPage = 3 });
            Assert.Equal(4, doc.Pages.Count); // 10 lines / 3 = ceil(10/3) = 4 pages
        }
        finally { File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // HTML importer
    // -----------------------------------------------------------------

    [Fact]
    public void Html_HeadingsAndParagraphs()
    {
        const string html = "<html><body>" +
            "<h1>Title</h1>" +
            "<h2>Section</h2>" +
            "<p>Body <b>bold</b> and <em>italic</em>.</p>" +
            "</body></html>";

        var doc = HtmlImporter.ImportHtml(html, "test");
        var blocks = doc.Pages[0].Blocks;

        var h1 = blocks.First(b => b.BlockKind == BlockType.Heading && b.Level == 1);
        Assert.Equal("Title", h1.Runs[0].Text);

        var h2 = blocks.First(b => b.BlockKind == BlockType.Heading && b.Level == 2);
        Assert.Equal("Section", h2.Runs[0].Text);

        var para = blocks.First(b => b.BlockKind == BlockType.Paragraph);
        Assert.Contains(para.Runs, r => r.Text == "Body " );
        Assert.Contains(para.Runs, r => r.Bold && r.Text == "bold");
        Assert.Contains(para.Runs, r => r.Italic && r.Text == "italic");
    }

    [Fact]
    public void Html_BlockquoteAndCode()
    {
        const string html = "<html><body>" +
            "<blockquote>A quote</blockquote>" +
            "<pre>code()</pre>" +
            "</body></html>";

        var doc    = HtmlImporter.ImportHtml(html);
        var blocks = doc.Pages[0].Blocks;

        Assert.Contains(blocks, b => b.BlockKind == BlockType.Quote);
        Assert.Contains(blocks, b => b.BlockKind == BlockType.Code);
    }

    [Fact]
    public void Html_Lists()
    {
        const string html = "<html><body>" +
            "<ul><li>Item 1</li><li>Item 2</li></ul>" +
            "<ol><li>First</li><li>Second</li></ol>" +
            "</body></html>";

        var doc    = HtmlImporter.ImportHtml(html);
        var blocks = doc.Pages[0].Blocks;

        var unordered = blocks.Where(b => b.BlockKind == BlockType.List && !b.IsOrdered).ToList();
        var ordered   = blocks.Where(b => b.BlockKind == BlockType.List &&  b.IsOrdered).ToList();
        Assert.Equal(2, unordered.Count);
        Assert.Equal(2, ordered.Count);
    }

    // -----------------------------------------------------------------
    // Markdown importer
    // -----------------------------------------------------------------

    [Fact]
    public void Markdown_HeadingsAndBold()
    {
        var tmp = Path.GetTempFileName() + ".md";
        File.WriteAllText(tmp,
            "# Heading One\n\n## Heading Two\n\nParagraph with **bold** text.\n");
        try
        {
            var doc    = new MarkdownImporter().Import(tmp);
            var blocks = doc.Pages[0].Blocks;

            Assert.Contains(blocks, b => b.BlockKind == BlockType.Heading && b.Level == 1);
            Assert.Contains(blocks, b => b.BlockKind == BlockType.Heading && b.Level == 2);
            Assert.Contains(blocks, b => b.BlockKind == BlockType.Paragraph);
        }
        finally { File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // Export: HTML round-trip
    // -----------------------------------------------------------------

    [Fact]
    public void HtmlExport_ProducesValidHtml()
    {
        var doc = new Document
        {
            Metadata = new DocumentMetadata { Title = "Test" },
            Pages    = new()
            {
                new Page
                {
                    Number = 1,
                    Blocks = new()
                    {
                        new Block
                        {
                            BlockKind = BlockType.Heading, Level = 1, Style = "Heading 1",
                            Runs = new() { new DomRun { Text = "My Heading" } },
                        },
                        new Block
                        {
                            BlockKind = BlockType.Paragraph, Style = "Normal",
                            Runs = new() { new DomRun { Text = "Hello ", Bold = false },
                                           new DomRun { Text = "world", Bold = true } },
                        },
                    },
                },
            },
        };

        var tmp = Path.GetTempFileName() + ".html";
        try
        {
            new ScanMaster.Core.Export.HtmlExporter().Export(doc, tmp);
            var html = File.ReadAllText(tmp);
            Assert.Contains("<h1>", html);
            Assert.Contains("My Heading", html);
            Assert.Contains("<strong>world</strong>", html);
        }
        finally { File.Delete(tmp); }
    }
}
