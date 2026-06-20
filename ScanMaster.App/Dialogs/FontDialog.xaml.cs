using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;

namespace ScanMaster.App.Dialogs;

public partial class FontDialog : Window
{
    public string?  FontFace      { get; private set; }
    public int?     FontSizeHp    { get; private set; }  // half-points
    public bool?    Bold          { get; private set; }
    public bool?    Italic        { get; private set; }
    public bool?    Underline     { get; private set; }
    public bool?    Strikethrough { get; private set; }
    public bool?    Superscript   { get; private set; }
    public bool?    Subscript     { get; private set; }
    public string?  Colour        { get; private set; }
    public string?  Highlight     { get; private set; }

    public FontDialog(System.Windows.Documents.Run? currentRun = null)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "formatting");

        // Populate font list from system fonts
        foreach (var ff in Fonts.SystemFontFamilies)
            FontList.Items.Add(ff.Source);
        FontList.Items.SortDescriptions.Add(
            new System.ComponentModel.SortDescription());

        if (currentRun is not null) PopulateFrom(currentRun);
        UpdatePreview();
    }

    private void PopulateFrom(System.Windows.Documents.Run r)
    {
        if (r.FontFamily is not null)
        {
            FontList.SelectedItem = r.FontFamily.Source;
            FontList.ScrollIntoView(FontList.SelectedItem);
        }
        if (r.FontSize > 0)
            SizeBox.Text = (r.FontSize).ToString("0");

        BoldCheck.IsChecked      = r.FontWeight == FontWeights.Bold;
        ItalicCheck.IsChecked    = r.FontStyle  == FontStyles.Italic;
        UnderlineCheck.IsChecked = r.TextDecorations?.Contains(TextDecorations.Underline[0]) ?? false;
        StrikeCheck.IsChecked    = r.TextDecorations?.Contains(TextDecorations.Strikethrough[0]) ?? false;
        SuperCheck.IsChecked     = r.BaselineAlignment == BaselineAlignment.Superscript;
        SubCheck.IsChecked       = r.BaselineAlignment == BaselineAlignment.Subscript;
    }

    private void FontList_SelectionChanged(object sender, SelectionChangedEventArgs e)
        => UpdatePreview();

    private void UpdatePreview()
    {
        if (FontList.SelectedItem is string face)
        {
            Preview.FontFamily = new FontFamily(face);
            Preview.Text = $"{face} — AaBbCcDd 123";
        }
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        FontFace = FontList.SelectedItem as string;
        if (double.TryParse(SizeBox.Text, out var pt) && pt > 0)
            FontSizeHp = (int)(pt * 2);

        Bold          = BoldCheck.IsChecked;
        Italic        = ItalicCheck.IsChecked;
        Underline     = UnderlineCheck.IsChecked;
        Strikethrough = StrikeCheck.IsChecked;
        Superscript   = SuperCheck.IsChecked;
        Subscript     = SubCheck.IsChecked;

        Colour    = (ColourBox.SelectedItem as ComboBoxItem)?.Tag as string;
        Highlight = (HighlightBox.SelectedItem as ComboBoxItem)?.Tag as string;
        if (string.IsNullOrEmpty(Colour))    Colour    = null;
        if (string.IsNullOrEmpty(Highlight)) Highlight = null;

        DialogResult = true;
    }
}
