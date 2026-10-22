using System.Windows;
using System.Windows.Documents;

namespace ScanMaster.App.Dialogs;

public partial class BulletsNumberingDialog : Window
{
    /// <summary>null = remove list; false = unordered; true = ordered</summary>
    public bool?   IsOrdered   { get; private set; }
    public TextMarkerStyle MarkerStyle { get; private set; } = TextMarkerStyle.Disc;

    public BulletsNumberingDialog() { InitializeComponent(); HelpDialog.BindF1(this, "lists"); }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        if (RbNone.IsChecked == true)
        {
            IsOrdered = null;
        }
        else if (RbBullet.IsChecked == true)
        {
            IsOrdered   = false;
            MarkerStyle = RbCircle.IsChecked == true ? TextMarkerStyle.Circle
                        : RbSquare.IsChecked == true ? TextMarkerStyle.Box
                        : TextMarkerStyle.Disc;
        }
        else
        {
            IsOrdered   = true;
            MarkerStyle = RbLcLetter.IsChecked == true ? TextMarkerStyle.LowerLatin
                        : RbUcLetter.IsChecked == true ? TextMarkerStyle.UpperLatin
                        : TextMarkerStyle.Decimal;
        }
        DialogResult = true;
    }
}
