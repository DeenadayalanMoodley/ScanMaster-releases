using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Views;

/// <summary>
/// Word-style Styles task pane: a data-driven, screen-reader-friendly list of
/// the document's styles. Selecting a row and pressing Enter (or double-click)
/// applies the style; New / Modify / Delete route to the Styles dialog via the
/// hosting window.
/// </summary>
public partial class StylesPane : UserControl
{
    private Document? _dom;

    public StylesPane() => InitializeComponent();

    /// <summary>Raised when the user asks to apply the named style.</summary>
    public event Action<string>? ApplyStyleRequested;

    /// <summary>Raised to create (name == null) or modify (name set) a style.</summary>
    public event Action<string?>? EditStyleRequested;

    /// <summary>Raised to delete the named style.</summary>
    public event Action<string>? DeleteStyleRequested;

    /// <summary>The list element — used by MainWindow F6 pane cycling.</summary>
    public ListBox StyleListControl => StyleList;

    public void Refresh(Document? dom)
    {
        _dom = dom;

        // FilterCombo's initial IsSelected="True" raises SelectionChanged while
        // the XAML is still loading — before StyleList/PreviewCheck are created.
        // Skip until the pane is fully built; the host calls Refresh again with a
        // document once it is.
        if (StyleList is null || FilterCombo is null || PreviewCheck is null) return;

        var selected = (StyleList.SelectedItem as ListBoxItem)?.Tag as string;
        StyleList.Items.Clear();
        if (dom is null) return;

        var filter = (FilterCombo.SelectedItem as ComboBoxItem)?.Content as string ?? "Recommended";
        var inUse  = filter == "In use" ? CollectUsedStyles(dom) : null;

        foreach (var s in dom.Styles.Values.OrderBy(s => s.Name, StringComparer.OrdinalIgnoreCase))
        {
            if (s.Hidden && filter != "All") continue;
            if (filter == "Recommended" && !s.QuickStyle) continue;
            if (filter == "In use" && inUse?.Contains(s.Name) != true) continue;

            var typeLabel = s.StyleType switch
            {
                "character" => "character style",
                "linked"    => "linked style",
                _           => "paragraph style",
            };
            var item = new ListBoxItem
            {
                Content = s.Name,
                Tag     = s.Name,
            };
            AutomationProperties.SetName(item, $"{s.Name}, {typeLabel}");

            if (PreviewCheck.IsChecked == true)
            {
                if (s.Bold == true)   item.FontWeight = FontWeights.Bold;
                if (s.Italic == true) item.FontStyle  = FontStyles.Italic;
                if (s.FontFace is not null) item.FontFamily = new FontFamily(s.FontFace);
            }

            StyleList.Items.Add(item);
            if (s.Name == selected) StyleList.SelectedItem = item;
        }
    }

    /// <summary>Highlight the given style in the list without applying it.</summary>
    public void HighlightStyle(string name)
    {
        foreach (var obj in StyleList.Items)
            if (obj is ListBoxItem li && li.Tag as string == name)
            {
                StyleList.SelectedItem = li;
                return;
            }
    }

    private static HashSet<string> CollectUsedStyles(Document dom)
    {
        var used = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var page in dom.Pages)
            foreach (var block in page.Blocks)
            {
                if (!string.IsNullOrEmpty(block.Style)) used.Add(block.Style);
                foreach (var run in block.Runs)
                    if (!string.IsNullOrEmpty(run.CharStyle)) used.Add(run.CharStyle!);
            }
        return used;
    }

    private string? SelectedStyleName => (StyleList.SelectedItem as ListBoxItem)?.Tag as string;

    private void ApplySelected()
    {
        if (SelectedStyleName is { } name) ApplyStyleRequested?.Invoke(name);
    }

    private void FilterCombo_SelectionChanged(object sender, SelectionChangedEventArgs e) => Refresh(_dom);

    private void PreviewCheck_Click(object sender, RoutedEventArgs e) => Refresh(_dom);

    private void StyleList_MouseDoubleClick(object sender, MouseButtonEventArgs e) => ApplySelected();

    private void StyleList_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter) { ApplySelected(); e.Handled = true; }
    }

    private void NewBtn_Click(object sender, RoutedEventArgs e)    => EditStyleRequested?.Invoke(null);
    private void ModifyBtn_Click(object sender, RoutedEventArgs e) => EditStyleRequested?.Invoke(SelectedStyleName);
    private void DeleteBtn_Click(object sender, RoutedEventArgs e)
    {
        if (SelectedStyleName is { } name) DeleteStyleRequested?.Invoke(name);
    }
}
