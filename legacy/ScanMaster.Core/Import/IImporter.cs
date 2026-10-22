using System;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Import;

public interface IImporter
{
    /// <summary>Import a file at <paramref name="path"/> into a <see cref="Dom.Document"/>.</summary>
    Dom.Document Import(string path, ImportOptions? options = null,
        Action<int, int>? progress = null);
}

public class ImportOptions
{
    public string OcrEngine           { get; init; } = "windows"; // windows | tesseract | paddle | mistral-ocr | mathpix | datalab | doctly | tensorlake
    public string OcrLang             { get; init; } = "en";
    public string PdfMethod           { get; init; } = "auto";    // text | ocr | auto
    public int    Dpi                 { get; init; } = 300;
    public int    LinesPerPage        { get; init; } = 50;
    public Preferences.PreferencesDb? PreferencesDb { get; init; }  // Optional: needed for cloud OCR engines
}
