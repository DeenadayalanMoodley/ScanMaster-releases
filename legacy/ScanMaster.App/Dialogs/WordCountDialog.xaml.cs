using System.Linq;
using System.Windows;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class WordCountDialog : Window
{
    public WordCountDialog(Document doc)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "text_editing");

        int pages  = doc.Pages.Count;
        int words  = 0, charsNoSp = 0, charsSp = 0, paras = 0;

        foreach (var page in doc.Pages)
        foreach (var block in page.Blocks)
        {
            if (block.BlockKind is BlockType.Paragraph or BlockType.Heading
                                 or BlockType.Quote     or BlockType.Code)
                paras++;

            foreach (var run in block.Runs)
            {
                var t = run.Text;
                charsSp   += t.Length;
                charsNoSp += t.Count(c => c != ' ' && c != '\t');
                words     += t.Split(new[] { ' ', '\t', '\n', '\r' },
                    System.StringSplitOptions.RemoveEmptyEntries).Length;
            }
        }

        PagesVal.Text   = pages.ToString();
        WordsVal.Text   = words.ToString();
        CharsVal.Text   = charsNoSp.ToString();
        CharsSpVal.Text = charsSp.ToString();
        ParasVal.Text   = paras.ToString();
    }
}
