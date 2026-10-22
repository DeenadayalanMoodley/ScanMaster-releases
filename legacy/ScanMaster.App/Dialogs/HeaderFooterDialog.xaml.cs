using System;
using System.Windows;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class HeaderFooterDialog : Window
{
    public string HeaderText { get; private set; } = string.Empty;
    public string FooterText { get; private set; } = string.Empty;

    public HeaderFooterDialog(Page currentPage)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "headers_footers");
        // Load current header/footer plain text
        HeaderBox.Text = BlocksToText(currentPage.Header);
        FooterBox.Text = BlocksToText(currentPage.Footer);
    }

    private static string BlocksToText(System.Collections.Generic.List<Block> blocks)
    {
        var sb = new System.Text.StringBuilder();
        foreach (var b in blocks)
        {
            foreach (var r in b.Runs) sb.Append(r.Text);
            sb.AppendLine();
        }
        return sb.ToString().TrimEnd();
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        HeaderText   = HeaderBox.Text;
        FooterText   = FooterBox.Text;
        DialogResult = true;
    }

    private void InsertPageNum_Header(object sender, RoutedEventArgs e)
        => HeaderBox.SelectedText = "{page}";
    private void InsertDate_Header(object sender, RoutedEventArgs e)
        => HeaderBox.SelectedText = DateTime.Now.ToString("d");
    private void InsertPageNum_Footer(object sender, RoutedEventArgs e)
        => FooterBox.SelectedText = "{page}";
    private void InsertDate_Footer(object sender, RoutedEventArgs e)
        => FooterBox.SelectedText = DateTime.Now.ToString("d");
}
