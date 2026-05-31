using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class InputDialog : Window
{
    public string Value { get; private set; } = string.Empty;

    public InputDialog(string message, string title, string defaultValue = "")
    {
        InitializeComponent();
        Title              = title;
        MessageLabel.Text  = message;
        InputBox.Text      = defaultValue;
    }

    private void InputBox_GotFocus(object sender, RoutedEventArgs e) => InputBox.SelectAll();

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Value        = InputBox.Text;
        DialogResult = true;
    }
}
