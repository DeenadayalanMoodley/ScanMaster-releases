using System.IO;
using System.Text;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class PlainTextExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        var sb = new StringBuilder();
        foreach (var page in doc.Pages)
        {
            foreach (var block in page.Blocks)
            {
                foreach (var run in block.Runs)
                    sb.Append(run.Text);
                sb.AppendLine();
            }
            sb.AppendLine("\f"); // form-feed page separator
        }
        File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
    }
}
