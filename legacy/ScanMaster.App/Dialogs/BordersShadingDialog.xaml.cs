using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace ScanMaster.App.Dialogs;

public partial class BordersShadingDialog : Window
{
    public string BorderStyle  { get; private set; } = "none";
    public double BorderWidth  { get; private set; } = 0.5;
    public string BorderColour { get; private set; } = "#000000";
    public bool   HasTop       { get; private set; } = true;
    public bool   HasBottom    { get; private set; } = true;
    public bool   HasLeft      { get; private set; } = true;
    public bool   HasRight     { get; private set; } = true;
    public string ShadingFill  { get; private set; } = "";

    public BordersShadingDialog()
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "formatting");
    }

    /// <summary>Initialise from the current paragraph's formatting.</summary>
    public void SetFromParagraph(
        Thickness borderThickness, Brush? borderBrush, Brush? background)
    {
        // Border style
        bool hasBorder = borderThickness.Top > 0 || borderThickness.Bottom > 0
                      || borderThickness.Left > 0 || borderThickness.Right > 0;
        if (hasBorder)
            SelectTag(BorderStyleCombo, "box");

        // Width — pick closest match
        double w = borderThickness.Top > 0 ? borderThickness.Top : 0.5;
        SelectTag(BorderWidthCombo, w.ToString("F1"));

        // Colour
        if (borderBrush is SolidColorBrush scb)
            SelectTag(BorderColourCombo, scb.Color.ToString());

        // Sides
        TopBorder.IsChecked    = borderThickness.Top > 0;
        BottomBorder.IsChecked = borderThickness.Bottom > 0;
        LeftBorder.IsChecked   = borderThickness.Left > 0;
        RightBorder.IsChecked  = borderThickness.Right > 0;

        // Shading
        if (background is SolidColorBrush bg && bg.Color != Colors.Transparent)
            SelectTag(ShadingColourCombo, bg.Color.ToString());
    }

    private static void SelectTag(ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
        {
            if (item.Tag?.ToString() == tag)
            {
                item.IsSelected = true;
                return;
            }
        }
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        BorderStyle  = (BorderStyleCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "none";
        BorderColour = (BorderColourCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "#000000";
        ShadingFill  = (ShadingColourCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "";

        if (double.TryParse((BorderWidthCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString(), out var w))
            BorderWidth = w;

        HasTop    = TopBorder.IsChecked == true;
        HasBottom = BottomBorder.IsChecked == true;
        HasLeft   = LeftBorder.IsChecked == true;
        HasRight  = RightBorder.IsChecked == true;

        DialogResult = true;
    }
}
