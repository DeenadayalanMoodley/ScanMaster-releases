// Stub importers for formats requiring third-party libraries or Pandoc.
// Each throws NotImplementedException with guidance on what NuGet package
// or tool is needed.  Replace with real implementations as packages are added.

using System;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

// -------------------------------------------------------------------------
// Legacy .smf (ZIP with pages/*.rtf)
// -------------------------------------------------------------------------
public class SmfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            ".smf legacy import requires RTF parsing. " +
            "Implement via RICHEDIT50W off-screen parse or a managed RTF library.");
}

// -------------------------------------------------------------------------
// DOCX — requires DocumentFormat.OpenXml
// -------------------------------------------------------------------------
public class DocxImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "DOCX import requires 'DocumentFormat.OpenXml' NuGet package. " +
            "Add it to ScanMaster.Core.csproj and implement DocxImporter.");
}

// -------------------------------------------------------------------------
// EPUB — requires VersOne.Epub
// -------------------------------------------------------------------------
public class EpubImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "EPUB import requires 'VersOne.Epub' NuGet package.");
}

// -------------------------------------------------------------------------
// RTF — requires off-screen RICHEDIT or managed RTF library
// -------------------------------------------------------------------------
public class RtfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "RTF import: instantiate an off-screen RICHEDIT50W, " +
            "load via EM_STREAMIN, then read back via EM_GETCHARFORMAT/EM_GETPARAFORMAT.");
}

// -------------------------------------------------------------------------
// Markdown — requires Markdig
// -------------------------------------------------------------------------
public class MarkdownImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "Markdown import requires 'Markdig' NuGet package. " +
            "Convert MD→HTML with Markdig, then pass to HtmlImporter.");
}

// -------------------------------------------------------------------------
// PDF — requires Pdfium.NET or Pandoc
// -------------------------------------------------------------------------
public class PdfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "PDF import requires 'PdfiumViewer' or 'PdfSharpCore' NuGet package, " +
            "or Pandoc subprocess for text extraction.");
}

// -------------------------------------------------------------------------
// Pandoc-backed importer (ODT, DOC, CHM)
// -------------------------------------------------------------------------
public class PandocImporter : IImporter
{
    private readonly string _format;
    public PandocImporter(string format) => _format = format;

    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            $"{_format.ToUpperInvariant()} import requires Pandoc to be installed. " +
            "Run: pandoc <input> -o <temp.html> then pass to HtmlImporter.");
}

// -------------------------------------------------------------------------
// ZIP — inspect contents and delegate
// -------------------------------------------------------------------------
public class ZipImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
        => throw new NotImplementedException(
            "ZIP import: inspect entries to detect .smdx, .smf, .epub, etc., " +
            "then delegate to the appropriate importer.");
}
