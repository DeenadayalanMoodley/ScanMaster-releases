using System.Windows;
using System.Windows.Documents;

namespace ScanMaster.App.Dialogs;

public partial class ParagraphDialog : Window
{
    public string  Alignment   { get; private set; } = "left";
    public int     IndentLeft  { get; private set; }
    public int     IndentRight { get; private set; }
    public int     IndentFirst { get; private set; }
    public int     SpaceBefore { get; private set; }
    public int     SpaceAfter  { get; private set; }
    public int     LineSpacing { get; private set; }

    public ParagraphDialog(Paragraph? current = null)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "formatting");
        if (current is null) return;

        switch (current.TextAlignment)
        {
            case TextAlignment.Center:  RbCenter.IsChecked  = true; break;
            case TextAlignment.Right:   RbRight.IsChecked   = true; break;
            case TextAlignment.Justify: RbJustify.IsChecked = true; break;
            default:                    RbLeft.IsChecked    = true; break;
        }

        SpinLeft.Text   = ((int)(current.Margin.Left   * 15)).ToString();
        SpinRight.Text  = ((int)(current.Margin.Right  * 15)).ToString();
        SpinBefore.Text = ((int)(current.Margin.Top    * 15)).ToString();
        SpinAfter.Text  = ((int)(current.Margin.Bottom * 15)).ToString();
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Alignment = RbCenter.IsChecked  == true ? "center"
                  : RbRight.IsChecked   == true ? "right"
                  : RbJustify.IsChecked == true ? "justify"
                  : "left";

        IndentLeft  = ParseInt(SpinLeft.Text);
        IndentRight = ParseInt(SpinRight.Text);
        IndentFirst = ParseInt(SpinFirst.Text);
        SpaceBefore = ParseInt(SpinBefore.Text);
        SpaceAfter  = ParseInt(SpinAfter.Text);
        LineSpacing = ParseInt(SpinLine.Text);

        DialogResult = true;
    }

    private static int ParseInt(string s) => int.TryParse(s, out var n) ? n : 0;
}
