using System.Windows;
using System.Windows.Input;
using ScanMaster.App.Input;

namespace ScanMaster.App.Dialogs;

public partial class KeyCaptureDialog : Window
{
    public string CapturedChord { get; private set; } = string.Empty;

    public KeyCaptureDialog()
    {
        InitializeComponent();
        Loaded += (_, _) => CaptureBox.Focus();
    }

    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        var chord = KeyboardManager.BuildChord(e);
        if (string.IsNullOrEmpty(chord)) return; // pure modifier — keep waiting

        e.Handled     = true;
        CapturedChord = chord;
        DialogResult  = true;
    }
}
