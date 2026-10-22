using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class SplashScreen : Window
{
    public SplashScreen() => InitializeComponent();

    public void SetStatus(string message, int percent = -1)
    {
        StatusText.Text = message;
        if (percent >= 0) Progress.Value = percent;
    }
}
