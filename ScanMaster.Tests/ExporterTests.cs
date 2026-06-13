using System.IO;
using System.IO.Compression;
using System.Xml.Linq;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Wordprocessing;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Export;
using DomDocument = ScanMaster.Core.Dom.Document;
using DomRun      = ScanMaster.Core.Dom.Run;

namespace ScanMaster.Tests;

public class ExporterTests
{
    private static DomDocument MakeTestDoc() => new()
    {
        Metadata = new DocumentMetadata { Title = "Test", Author = "Tester" },
        Pages = new()
        {
            new Page
            {
                Number = 1,
                Blocks = new()
                {
                    new Block { BlockKind = BlockType.Heading,   Level = 1, Style = "Heading 1",
                                Runs = new() { new DomRun { Text = "My Heading" } } },
                    new Block { BlockKind = BlockType.Paragraph, Style = "Normal",
                                Runs = new() { new DomRun { Text = "Hello ", Bold = false },
                                               new DomRun { Text = "world", Bold = true  } } },
                    new Block { BlockKind = BlockType.Quote, Style = "Quote",
                                Runs = new() { new DomRun { Text = "A quote." } } },
                    new Block { BlockKind = BlockType.Code,  Style = "Code",
                                Runs = new() { new DomRun { Text = "int x = 1;" } } },
                    new Block { BlockKind = BlockType.List,  IsOrdered = false,
                                Runs = new() { new DomRun { Text = "Item one" } } },
                },
            },
        },
    };

    // -----------------------------------------------------------------
    // DOCX exporter
    // -----------------------------------------------------------------

    [Fact]
    public void DocxExporter_ProducesValidDocx()
    {
        var doc = MakeTestDoc();
        var tmp = Path.GetTempFileName() + ".docx";
        try
        {
            new DocxExporter().Export(doc, tmp);

            using var pkg  = WordprocessingDocument.Open(tmp, false);
            var body       = pkg.MainDocumentPart!.Document.Body!;
            var paragraphs = body.Descendants<Paragraph>().ToList();

            Assert.NotEmpty(paragraphs);

            // Heading 1 paragraph should have styleId "Heading1"
            var h1 = paragraphs.FirstOrDefault(p =>
                p.ParagraphProperties?.ParagraphStyleId?.Val?.Value == "Heading1");
            Assert.NotNull(h1);

            // Normal paragraph with bold run
            var boldRun = body.Descendants<DocumentFormat.OpenXml.Wordprocessing.Run>()
                .FirstOrDefault(r => r.RunProperties?.Bold is not null
                                  && r.InnerText == "world");
            Assert.NotNull(boldRun);
        }
        finally { if (File.Exists(tmp)) File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // EPUB exporter
    // -----------------------------------------------------------------

    [Fact]
    public void EpubExporter_ProducesValidEpub()
    {
        var doc = MakeTestDoc();
        var tmp = Path.GetTempFileName() + ".epub";
        try
        {
            new EpubExporter().Export(doc, tmp);

            using var zip = ZipFile.OpenRead(tmp);

            // Must have mimetype, container.xml, content.opf, nav.xhtml, chapter1.xhtml
            Assert.NotNull(zip.GetEntry("mimetype"));
            Assert.NotNull(zip.GetEntry("META-INF/container.xml"));
            Assert.NotNull(zip.GetEntry("OEBPS/content.opf"));
            Assert.NotNull(zip.GetEntry("OEBPS/nav.xhtml"));
            Assert.NotNull(zip.GetEntry("OEBPS/chapter1.xhtml"));

            // chapter1.xhtml should contain the heading
            using var sr = new StreamReader(zip.GetEntry("OEBPS/chapter1.xhtml")!.Open());
            var xhtml = sr.ReadToEnd();
            Assert.Contains("<h1>", xhtml);
            Assert.Contains("My Heading", xhtml);
        }
        finally { if (File.Exists(tmp)) File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // Markdown exporter
    // -----------------------------------------------------------------

    [Fact]
    public void MarkdownExporter_ProducesValidMarkdown()
    {
        var doc = MakeTestDoc();
        var tmp = Path.GetTempFileName() + ".md";
        try
        {
            new MarkdownExporter().Export(doc, tmp);
            var md = File.ReadAllText(tmp);

            Assert.Contains("# My Heading", md);
            Assert.Contains("**world**",    md);
            Assert.Contains("> A quote",    md);
            Assert.Contains("```",          md);
            Assert.Contains("- Item one",   md);
        }
        finally { if (File.Exists(tmp)) File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // Plain text exporter
    // -----------------------------------------------------------------

    [Fact]
    public void PlainTextExporter_ContainsAllText()
    {
        var doc = MakeTestDoc();
        var tmp = Path.GetTempFileName() + ".txt";
        try
        {
            new PlainTextExporter().Export(doc, tmp);
            var txt = File.ReadAllText(tmp);

            Assert.Contains("My Heading", txt);
            Assert.Contains("Hello world",  txt);
        }
        finally { if (File.Exists(tmp)) File.Delete(tmp); }
    }

    // -----------------------------------------------------------------
    // Dispatcher
    // -----------------------------------------------------------------

    [Fact]
    public void ExportDispatcher_RoutesAllFormats()
    {
        var doc = MakeTestDoc();

        foreach (var ext in new[] { ".smdx", ".html", ".txt", ".md", ".docx", ".epub" })
        {
            var tmp = Path.GetTempFileName() + ext;
            try
            {
                ExportDispatcher.ExportFile(doc, tmp);
                Assert.True(new FileInfo(tmp).Length > 0, $"{ext} file should not be empty");
            }
            finally { if (File.Exists(tmp)) File.Delete(tmp); }
        }
    }
}
