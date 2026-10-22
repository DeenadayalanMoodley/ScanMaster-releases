using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class TableDialog : Window
{
    public int Rows { get; private set; } = 3;
    public int Cols { get; private set; } = 3;

    public TableDialog() { InitializeComponent(); HelpDialog.BindF1(this, "tables"); }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Rows = int.TryParse(RowsBox.Text, out var r) && r > 0 ? r : 3;
        Cols = int.TryParse(ColsBox.Text, out var c) && c > 0 ? c : 3;
        DialogResult = true;
    }
}
