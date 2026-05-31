namespace ScanMaster.Core.Export;

public interface IExporter
{
    void Export(Dom.Document doc, string path, ExportOptions? options = null);
}

public class ExportOptions
{
    public bool IncludeImages { get; init; } = true;
    public int  Dpi           { get; init; } = 150;
}
