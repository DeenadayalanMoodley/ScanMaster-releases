using System.IO;
using System.Linq;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Wordprocessing;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Export;
using DomDocument = ScanMaster.Core.Dom.Document;
using DomRun = ScanMaster.Core.Dom.Run;

namespace ScanMaster.Tests;

public class DocxFootnoteExportTests
{
    [Fact]
    public void Export_NoteReference_ProducesOoxmlFootnoteAndEndnote()
    {
        var doc = new DomDocument
        {
            Notes = new()
            {
                new Note { Id = "f1", Kind = "footnote", Runs = new() { new DomRun { Text = "A real footnote." } } },
                new Note { Id = "e1", Kind = "endnote",  Runs = new() { new DomRun { Text = "A real endnote." } } },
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
                                new DomRun { Text = "Body" },
                                new DomRun { Text = "1", Superscript = true, NoteRef = "f1" },
                                new DomRun { Text = " more" },
                                new DomRun { Text = "i", Superscript = true, NoteRef = "e1" },
                            },
                        },
                    },
                },
            },
        };

        var path = Path.Combine(Path.GetTempPath(), $"sm_fn_{System.Guid.NewGuid():N}.docx");
        try
        {
            new DocxExporter().Export(doc, path);

            using var pkg = WordprocessingDocument.Open(path, false);
            var main = pkg.MainDocumentPart!;

            // Footnote reference in the body + content in the footnotes part.
            Assert.NotNull(main.FootnotesPart);
            Assert.Contains(main.Document.Body!.Descendants<FootnoteReference>(), _ => true);
            Assert.Contains("A real footnote.",
                main.FootnotesPart!.Footnotes!.InnerText);

            // Endnote reference in the body + content in the endnotes part.
            Assert.NotNull(main.EndnotesPart);
            Assert.Contains(main.Document.Body!.Descendants<EndnoteReference>(), _ => true);
            Assert.Contains("A real endnote.",
                main.EndnotesPart!.Endnotes!.InnerText);
        }
        finally
        {
            if (File.Exists(path)) File.Delete(path);
        }
    }
}
