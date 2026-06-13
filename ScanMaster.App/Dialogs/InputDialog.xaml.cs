using System.Windows;
using System.Windows.Input;

namespace ScanMaster.App.Dialogs;

public partial class InputDialog : Window
{
    public string Value => InputBox.Text;

    public InputDialog(string prompt, string title, string defaultValue = "")
    {
        InitializeComponent();
        Title            = title;
        PromptLabel.Text = prompt;
        InputBox.Text    = defaultValue;
        InputBox.SelectAll();
        Loaded += (_, _) => InputBox.Focus();
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
        => DialogResult = true;

    private void InputBox_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Return) DialogResult = true;
    }
}
