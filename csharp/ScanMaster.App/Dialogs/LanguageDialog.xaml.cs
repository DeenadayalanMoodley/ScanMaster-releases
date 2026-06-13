using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace ScanMaster.App.Dialogs;

public partial class LanguageDialog : Window
{
    private readonly List<CultureInfo> _allCultures;

    /// <summary>The selected BCP-47 language tag, or null if "do not check".</summary>
    public string? SelectedLanguage { get; private set; }

    /// <summary>Whether "do not check spelling" is ticked.</summary>
    public bool SkipProofing { get; private set; }

    public LanguageDialog(string? currentLang = null)
    {
        InitializeComponent();

        _allCultures = CultureInfo.GetCultures(CultureTypes.AllCultures)
            .Where(c => !string.IsNullOrEmpty(c.Name))
            .OrderBy(c => c.DisplayName)
            .ToList();

        PopulateList(null);

        // Pre-select current language
        if (currentLang is not null)
        {
            for (int i = 0; i < LanguageList.Items.Count; i++)
            {
                if (LanguageList.Items[i] is LanguageItem li && li.Tag == currentLang)
                {
                    LanguageList.SelectedIndex = i;
                    LanguageList.ScrollIntoView(LanguageList.SelectedItem);
                    break;
                }
            }
        }

        Loaded += (_, _) => FilterBox.Focus();
    }

    private record LanguageItem(string Display, string Tag)
    {
        public override string ToString() => Display;
    }

    private void PopulateList(string? filter)
    {
        LanguageList.Items.Clear();
        foreach (var c in _allCultures)
        {
            var display = $"{c.DisplayName} [{c.Name}]";
            if (filter is not null &&
                !display.Contains(filter, StringComparison.OrdinalIgnoreCase))
                continue;
            LanguageList.Items.Add(new LanguageItem(display, c.Name));
        }
    }

    private void FilterBox_TextChanged(object sender, TextChangedEventArgs e)
    {
        var text = FilterBox.Text.Trim();
        PopulateList(string.IsNullOrEmpty(text) ? null : text);
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        SkipProofing = DoNotCheck.IsChecked == true;
        if (LanguageList.SelectedItem is LanguageItem li)
            SelectedLanguage = li.Tag;
        DialogResult = true;
    }
}
