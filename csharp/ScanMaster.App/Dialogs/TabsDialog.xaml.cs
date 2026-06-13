using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Windows;
using System.Windows.Controls;

namespace ScanMaster.App.Dialogs;

public partial class TabsDialog : Window
{
    public record TabStop(double PositionInches, string Alignment);

    private readonly List<TabStop> _stops = new();

    /// <summary>Final list of tab stops after OK.</summary>
    public IReadOnlyList<TabStop> TabStops => _stops;

    public TabsDialog()
    {
        InitializeComponent();
        Loaded += (_, _) => TabPositionBox.Focus();
    }

    /// <summary>Initialise from existing tab stops (position in inches).</summary>
    public void SetTabStops(IEnumerable<TabStop> existing)
    {
        _stops.Clear();
        _stops.AddRange(existing);
        RefreshList();
    }

    private void RefreshList()
    {
        TabStopList.Items.Clear();
        foreach (var s in _stops.OrderBy(s => s.PositionInches))
            TabStopList.Items.Add($"{s.PositionInches:F2}\"  {s.Alignment}");
    }

    private string SelectedAlignment()
    {
        if (AlignCenter.IsChecked == true) return "Center";
        if (AlignRight.IsChecked == true) return "Right";
        if (AlignDecimal.IsChecked == true) return "Decimal";
        return "Left";
    }

    private void Set_Click(object sender, RoutedEventArgs e)
    {
        if (!double.TryParse(TabPositionBox.Text.Trim(), NumberStyles.Float,
                CultureInfo.InvariantCulture, out var pos) || pos <= 0 || pos > 20)
        {
            MessageBox.Show("Enter a position between 0.1 and 20 inches.",
                "Invalid Position", MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }

        // Replace if same position exists, else add
        _stops.RemoveAll(s => Math.Abs(s.PositionInches - pos) < 0.01);
        _stops.Add(new TabStop(pos, SelectedAlignment()));
        RefreshList();
        TabPositionBox.Clear();
        TabPositionBox.Focus();
    }

    private void Clear_Click(object sender, RoutedEventArgs e)
    {
        if (TabStopList.SelectedIndex >= 0)
        {
            var sorted = _stops.OrderBy(s => s.PositionInches).ToList();
            if (TabStopList.SelectedIndex < sorted.Count)
            {
                _stops.Remove(sorted[TabStopList.SelectedIndex]);
                RefreshList();
            }
        }
    }

    private void ClearAll_Click(object sender, RoutedEventArgs e)
    {
        _stops.Clear();
        RefreshList();
    }

    private void TabStopList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        ClearBtn.IsEnabled = TabStopList.SelectedIndex >= 0;
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
        => DialogResult = true;
}
