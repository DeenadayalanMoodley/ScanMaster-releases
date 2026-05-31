using System;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class StubExporter : IExporter
{
    private readonly string _format;
    private readonly string _dependency;

    public StubExporter(string format, string dependency)
    {
        _format     = format;
        _dependency = dependency;
    }

    public void Export(Document doc, string path, ExportOptions? options = null)
        => throw new NotImplementedException(
            $"{_format} export requires: {_dependency}.");
}
