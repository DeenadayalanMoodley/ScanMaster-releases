using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class SortLinesDialog : Window
{
    public bool Ascending     { get; private set; }
    public bool CaseSensitive { get; private set; }

    public SortLinesDialog() => InitializeComponent();

    private void Sort_Click(object sender, RoutedEventArgs e)
    {
        Ascending     = AscRadio.IsChecked == true;
        CaseSensitive = CaseCheck.IsChecked == true;
        DialogResult  = true;
    }
}
