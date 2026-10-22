// Tiny value converter — returns `!value` for a bool input.
// Used by AudioOptionsPanel to drive LevelCombo.IsEnabled directly from
// SplitSingle.IsChecked via XAML binding, sidestepping the event-handler
// timing issues that left the heading combo enabled when the user
// expected it disabled.

using System;
using System.Globalization;
using System.Windows.Data;
using System.Windows.Markup;

namespace ScanMaster.App.Converters;

public sealed class InverseBoolConverter : MarkupExtension, IValueConverter
{
    public static readonly InverseBoolConverter Instance = new();

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
        => value is bool b ? !b : true;

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => value is bool b ? !b : true;

    public override object ProvideValue(IServiceProvider serviceProvider) => Instance;
}

/// <summary>true → Collapsed, false → Visible. Used to hide the
/// heading-level row when "Single file no chapters" is selected.</summary>
public sealed class InverseBoolToVisibilityConverter : MarkupExtension, IValueConverter
{
    public static readonly InverseBoolToVisibilityConverter Instance = new();

    public object Convert(object value, Type targetType, object parameter, CultureInfo culture)
        => (value is bool b && b)
            ? System.Windows.Visibility.Collapsed
            : System.Windows.Visibility.Visible;

    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture)
        => System.Windows.Data.Binding.DoNothing;

    public override object ProvideValue(IServiceProvider serviceProvider) => Instance;
}
