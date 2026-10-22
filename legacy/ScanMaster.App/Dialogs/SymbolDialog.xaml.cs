using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace ScanMaster.App.Dialogs;

public partial class SymbolDialog : Window
{
    public string SelectedChar { get; private set; } = string.Empty;
    private string _fontName = "Segoe UI Symbol";

    public SymbolDialog()
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "text_editing");
        Loaded += OnLoaded;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        // Populate font combo with a curated list of symbol-rich fonts
        foreach (var name in new[]
        {
            "Segoe UI Symbol", "Wingdings", "Wingdings 2", "Wingdings 3",
            "Symbol", "Webdings", "Arial Unicode MS", "Segoe MDL2 Assets",
            "Times New Roman", "Arial",
        })
            FontCombo.Items.Add(name);

        FontCombo.SelectedIndex = 0;
    }

    private void FontCombo_Changed(object sender, SelectionChangedEventArgs e)
    {
        _fontName = FontCombo.SelectedItem as string ?? "Segoe UI Symbol";
        BuildGrid();
    }

    private void BuildGrid()
    {
        SymbolList.Items.Clear();

        // Show Latin, General Punctuation, Mathematical, Arrows, Dingbats, and emoji blocks
        var ranges = new (int start, int end)[]
        {
            (0x0020, 0x00FF),   // Basic Latin + Latin-1 Supplement
            (0x2000, 0x206F),   // General Punctuation
            (0x2190, 0x21FF),   // Arrows
            (0x2200, 0x22FF),   // Mathematical Operators
            (0x2300, 0x23FF),   // Miscellaneous Technical
            (0x2600, 0x26FF),   // Miscellaneous Symbols
            (0x2700, 0x27BF),   // Dingbats
            (0x1F300, 0x1F5FF), // Emoji Symbols (Miscellaneous Symbols and Pictographs)
        };

        var font = new FontFamily(_fontName);

        foreach (var (start, end) in ranges)
        {
            for (int cp = start; cp <= end; cp++)
            {
                if (!IsPrintable(cp)) continue;
                var ch = char.ConvertFromUtf32(cp);

                var item = new ListBoxItem
                {
                    Content             = ch,
                    FontFamily          = font,
                    FontSize            = 16,
                    Width               = 32,
                    Height              = 32,
                    Padding             = new Thickness(0),
                    Margin              = new Thickness(1),
                    HorizontalContentAlignment = HorizontalAlignment.Center,
                    VerticalContentAlignment   = VerticalAlignment.Center,
                    ToolTip             = $"U+{cp:X4} {GetCharName(cp)}",
                    Tag                 = ch,
                };
                var name = GetCharName(cp);
                System.Windows.Automation.AutomationProperties.SetName(item,
                    string.IsNullOrEmpty(name) ? $"U+{cp:X4}" : $"U+{cp:X4} {name}");
                SymbolList.Items.Add(item);
            }
        }
    }

    private void SymbolList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (SymbolList.SelectedItem is ListBoxItem { Tag: string ch })
        {
            SelectedChar = ch;
            CharInfo.Text = $"U+{char.ConvertToUtf32(ch, 0):X4}  {ch}";
        }
    }

    private void SymbolList_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (!string.IsNullOrEmpty(SelectedChar)) DialogResult = true;
    }

    private void Insert_Click(object sender, RoutedEventArgs e)
    {
        if (string.IsNullOrEmpty(SelectedChar))
        {
            MessageBox.Show("Select a symbol first.", "Symbol");
            return;
        }
        DialogResult = true;
    }

    private static bool IsPrintable(int cp)
    {
        if (cp < 0x20) return false;
        var cat = char.GetUnicodeCategory(char.ConvertFromUtf32(cp), 0);
        return cat != System.Globalization.UnicodeCategory.Control
            && cat != System.Globalization.UnicodeCategory.Format
            && cat != System.Globalization.UnicodeCategory.Surrogate;
    }

    private static string GetCharName(int cp)
    {
        // Provide names for common ranges
        if (cp is >= 0x0041 and <= 0x005A) return "LATIN CAPITAL LETTER " + (char)cp;
        if (cp is >= 0x0061 and <= 0x007A) return "LATIN SMALL LETTER " + char.ToUpper((char)cp);
        if (cp is >= 0x0030 and <= 0x0039) return "DIGIT " + (char)cp;
        return string.Empty;
    }
}
