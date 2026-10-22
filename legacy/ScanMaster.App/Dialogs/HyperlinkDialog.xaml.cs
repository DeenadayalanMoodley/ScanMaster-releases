using System.Windows;

namespace ScanMaster.App.Dialogs;

public partial class HyperlinkDialog : Window
{
    public string DisplayText { get; private set; } = string.Empty;
    public string Url         { get; private set; } = string.Empty;

    public HyperlinkDialog(string selectedText = "")
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "text_editing");
        TextBox2.Text = selectedText;
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        DisplayText  = TextBox2.Text.Trim();
        Url          = UrlBox.Text.Trim();
        if (string.IsNullOrEmpty(DisplayText)) DisplayText = Url;
        if (string.IsNullOrEmpty(Url)) { MessageBox.Show("Please enter a URL.", "Hyperlink"); return; }
        DialogResult = true;
    }
}
