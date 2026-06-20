using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using ScanMaster.Core.Dom;
using DomStyle = ScanMaster.Core.Dom.Style;

namespace ScanMaster.App.Dialogs;

public partial class StylesDialog : Window
{
    private readonly Dictionary<string, DomStyle> _styles;
    private string? _selectedName;
    private bool _suppressEvents;

    /// <summary>The edited style dictionary. Caller should replace the document styles with this.</summary>
    public Dictionary<string, DomStyle> ResultStyles => _styles;

    /// <summary>True if user clicked OK or Apply.</summary>
    public bool Applied { get; private set; }

    public StylesDialog(Dictionary<string, DomStyle> styles, string? selectStyle = null)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "styles");

        // Deep copy so edits don't affect original until Apply/OK
        _styles = new Dictionary<string, DomStyle>(StringComparer.OrdinalIgnoreCase);
        foreach (var kv in styles)
            _styles[kv.Key] = kv.Value;

        // Populate font combo with system fonts
        foreach (var family in Fonts.SystemFontFamilies.OrderBy(f => f.Source))
            FontCombo.Items.Add(family.Source);

        RefreshList();
        if (selectStyle is not null && _styles.ContainsKey(selectStyle))
            StyleList.SelectedItem = _styles.Keys.First(k =>
                string.Equals(k, selectStyle, StringComparison.OrdinalIgnoreCase));
        else if (StyleList.Items.Count > 0)
            StyleList.SelectedIndex = 0;
    }

    private void RefreshList()
    {
        _suppressEvents = true;
        StyleList.Items.Clear();
        BasedOnCombo.Items.Clear();
        BasedOnCombo.Items.Add("(none)");

        foreach (var name in _styles.Keys.OrderBy(n => n))
        {
            StyleList.Items.Add(name);
            BasedOnCombo.Items.Add(name);
        }

        if (_selectedName is not null)
            StyleList.SelectedItem = _selectedName;
        _suppressEvents = false;
    }

    private void StyleList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressEvents) return;
        _selectedName = StyleList.SelectedItem as string;
        LoadStyle(_selectedName);
    }

    private void LoadStyle(string? name)
    {
        _suppressEvents = true;
        EditorPanel.IsEnabled = name is not null;
        if (name is null || !_styles.TryGetValue(name, out var style))
        {
            _suppressEvents = false;
            return;
        }

        StyleNameBox.Text   = style.Name;
        FontCombo.Text      = style.FontFace ?? "";
        SizeBox.Text        = style.FontSize is not null ? (style.FontSize.Value / 20.0).ToString("F1") : "";
        ColourBox.Text      = style.Colour ?? "";
        BoldCheck.IsChecked      = style.Bold;
        ItalicCheck.IsChecked    = style.Italic;
        UnderlineCheck.IsChecked = style.Underline;
        SpaceBeforeBox.Text = style.SpaceBefore?.ToString() ?? "";
        SpaceAfterBox.Text  = style.SpaceAfter?.ToString() ?? "";

        // Based on
        BasedOnCombo.SelectedItem = style.BasedOn ?? "(none)";

        // Alignment
        SelectTag(AlignCombo, style.Alignment ?? "");

        // Can't delete builtin styles
        DeleteBtn.IsEnabled = !BuiltinStyles.All.Any(
            s => s.Name.Equals(name, StringComparison.OrdinalIgnoreCase));

        UpdatePreview(style);
        _suppressEvents = false;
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
        if (combo.Items.Count > 0)
            combo.SelectedIndex = 0;
    }

    private void UpdatePreview(DomStyle style)
    {
        PreviewText.FontFamily = new FontFamily(style.FontFace ?? "Times New Roman");
        PreviewText.FontSize   = style.FontSize is not null ? style.FontSize.Value / 20.0 * (96.0 / 72.0) : 12;
        PreviewText.FontWeight = style.Bold == true ? FontWeights.Bold : FontWeights.Normal;
        PreviewText.FontStyle  = style.Italic == true ? FontStyles.Italic : FontStyles.Normal;

        if (style.Colour is not null)
        {
            try { PreviewText.Foreground = new BrushConverter().ConvertFromString(style.Colour) as Brush ?? Brushes.Black; }
            catch { PreviewText.Foreground = Brushes.Black; }
        }
        else
        {
            PreviewText.Foreground = Brushes.Black;
        }
    }

    private DomStyle ReadCurrentStyle()
    {
        int? fontSize = null;
        if (double.TryParse(SizeBox.Text, out var pts) && pts > 0)
            fontSize = (int)(pts * 20);

        var basedOn = BasedOnCombo.SelectedItem as string;
        if (basedOn == "(none)") basedOn = null;

        var align = (AlignCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString();
        if (string.IsNullOrEmpty(align)) align = null;

        // Preserve classification fields (type/linked/hidden/quick) that this
        // dialog doesn't expose, so editing a character/linked style keeps it so.
        DomStyle? existing = _selectedName is not null && _styles.TryGetValue(_selectedName, out var ex) ? ex : null;

        return new DomStyle
        {
            Name        = StyleNameBox.Text.Trim(),
            BasedOn     = basedOn,
            StyleType   = existing?.StyleType   ?? "paragraph",
            LinkedStyle = existing?.LinkedStyle,
            Hidden      = existing?.Hidden      ?? false,
            QuickStyle  = existing?.QuickStyle  ?? true,
            FontFace    = string.IsNullOrWhiteSpace(FontCombo.Text) ? null : FontCombo.Text,
            FontSize    = fontSize,
            Colour      = string.IsNullOrWhiteSpace(ColourBox.Text) ? null : ColourBox.Text.Trim(),
            Bold        = BoldCheck.IsChecked == true ? true : null,
            Italic      = ItalicCheck.IsChecked == true ? true : null,
            Underline   = UnderlineCheck.IsChecked == true ? true : null,
            Alignment   = align,
            SpaceBefore = int.TryParse(SpaceBeforeBox.Text, out var sb) ? sb : null,
            SpaceAfter  = int.TryParse(SpaceAfterBox.Text, out var sa) ? sa : null,
        };
    }

    private bool SaveCurrent()
    {
        if (_selectedName is null) return true;
        var style = ReadCurrentStyle();
        if (string.IsNullOrWhiteSpace(style.Name))
        {
            MessageBox.Show("Style name cannot be empty.", "Styles",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return false;
        }

        // If renamed, remove old key
        if (!style.Name.Equals(_selectedName, StringComparison.OrdinalIgnoreCase))
            _styles.Remove(_selectedName);

        _styles[style.Name] = style;
        _selectedName = style.Name;
        return true;
    }

    private void New_Click(object sender, RoutedEventArgs e)
    {
        var name = "New Style";
        int n = 1;
        while (_styles.ContainsKey(name))
            name = $"New Style {++n}";

        _styles[name] = new DomStyle { Name = name, BasedOn = "Normal" };
        _selectedName = name;
        RefreshList();
        StyleList.SelectedItem = name;
    }

    private void Delete_Click(object sender, RoutedEventArgs e)
    {
        if (_selectedName is null) return;
        if (BuiltinStyles.All.Any(s => s.Name.Equals(_selectedName, StringComparison.OrdinalIgnoreCase)))
        {
            MessageBox.Show("Built-in styles cannot be deleted.", "Styles",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }

        if (MessageBox.Show($"Delete style '{_selectedName}'?", "Confirm Delete",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;

        _styles.Remove(_selectedName);
        _selectedName = null;
        RefreshList();
        if (StyleList.Items.Count > 0) StyleList.SelectedIndex = 0;
    }

    private void Apply_Click(object sender, RoutedEventArgs e)
    {
        if (SaveCurrent())
        {
            Applied = true;
            RefreshList();
        }
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        if (SaveCurrent())
        {
            Applied = true;
            DialogResult = true;
        }
    }
}
