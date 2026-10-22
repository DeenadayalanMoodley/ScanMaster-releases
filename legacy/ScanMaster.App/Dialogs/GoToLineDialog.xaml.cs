using System.Windows;
using System.Windows.Input;

namespace ScanMaster.App.Dialogs;

public partial class GoToLineDialog : Window
{
    public int LineNumber { get; private set; }

    public GoToLineDialog()
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "page_navigation");
    }

    private void LineBox_PreviewTextInput(object sender, TextCompositionEventArgs e)
        => e.Handled = !int.TryParse(e.Text, out _);

    private void LineBox_GotFocus(object sender, RoutedEventArgs e)
        => LineBox.SelectAll();

    private void Go_Click(object sender, RoutedEventArgs e)
    {
        if (int.TryParse(LineBox.Text, out var n) && n >= 1)
        {
            LineNumber  = n;
            DialogResult = true;
        }
        else
        {
            LineBox.Focus();
            LineBox.SelectAll();
        }
    }
}
