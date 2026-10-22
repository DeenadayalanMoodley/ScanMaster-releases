// Real Page Setup dialog — replaces the v2.15.11 stand-in that opened
// System.Windows.Controls.PrintDialog. Edits the active document's
// PageLayout (paper size + orientation + margins) and persists global
// defaults to prefs so new documents inherit the user's last choice.

using System;
using System.Globalization;
using System.Linq;
using System.Windows;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class PageSetupDialog : Window
{
    /// <summary>Common paper sizes in twips (1/20 pt = 1/1440 in).</summary>
    private static readonly (string Name, int WidthTwips, int HeightTwips)[] PaperSizes =
    {
        ("A4",     11906, 16838),
        ("Letter", 12240, 15840),
        ("Legal",  12240, 20160),
        ("A5",      8391, 11906),
        ("Custom",     0,     0),
    };

    private readonly PreferencesDb _prefs;
    private bool _suppress;

    public PageLayout Result { get; private set; }

    public PageSetupDialog(PageLayout current, PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "page_setup");
        _prefs = prefs;
        Result = current;

        PaperCombo.ItemsSource = PaperSizes.Select(p => p.Name).ToList();
        var match = PaperSizes.FirstOrDefault(p =>
            p.WidthTwips == current.Width && p.HeightTwips == current.Height);
        PaperCombo.SelectedItem = match.Name ?? "Custom";

        (current.Landscape ? LandscapeRadio : PortraitRadio).IsChecked = true;
        FacingPagesCheck.IsChecked = current.FacingPages;

        WriteMargins(current);

        Loaded += (_, _) => Dispatcher.BeginInvoke(
            new Action(() => PaperCombo.Focus()),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    private void PaperCombo_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        // Visual-only: user just picked a paper size. No need to recompute
        // margins. Result is rebuilt on OK.
    }

    private void UnitsCombo_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        if (_suppress) return;
        // Guard: ComboBoxItem IsSelected="True" in XAML fires this handler
        // during InitializeComponent() before the margin TextBoxes exist —
        // NREs and crashes Page Setup. Skip until the visual tree is ready;
        // the ctor calls WriteMargins explicitly once everything is wired.
        if (TopBox is null || BottomBox is null || LeftBox is null || RightBox is null)
            return;
        // Re-render the current margin boxes in the newly chosen unit so the
        // user sees consistent numbers instead of stale cm values labelled "in".
        WriteMargins(BuildLayoutFromUi(swallowParseErrors: true));
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Result = BuildLayoutFromUi(swallowParseErrors: false);
        }
        catch (FormatException)
        {
            MessageBox.Show(this, "Margin values must be numbers.", "Page Setup",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }
        PersistDefaults(Result);
        DialogResult = true;
    }

    // ── UI ↔ model translation ────────────────────────────────────────────────

    private void WriteMargins(PageLayout layout)
    {
        _suppress = true;
        try
        {
            double f = UnitFactor();
            TopBox.Text    = (layout.MarginTop    / 1440.0 * f).ToString("0.##", CultureInfo.InvariantCulture);
            BottomBox.Text = (layout.MarginBottom / 1440.0 * f).ToString("0.##", CultureInfo.InvariantCulture);
            LeftBox.Text   = (layout.MarginLeft   / 1440.0 * f).ToString("0.##", CultureInfo.InvariantCulture);
            RightBox.Text  = (layout.MarginRight  / 1440.0 * f).ToString("0.##", CultureInfo.InvariantCulture);
            if (GutterBox is not null)
                GutterBox.Text = (layout.Gutter   / 1440.0 * f).ToString("0.##", CultureInfo.InvariantCulture);
        }
        finally { _suppress = false; }
    }

    private PageLayout BuildLayoutFromUi(bool swallowParseErrors)
    {
        double f = UnitFactor();
        int top    = ParseMargin(TopBox.Text,    f, swallowParseErrors);
        int bot    = ParseMargin(BottomBox.Text, f, swallowParseErrors);
        int left   = ParseMargin(LeftBox.Text,   f, swallowParseErrors);
        int right  = ParseMargin(RightBox.Text,  f, swallowParseErrors);

        var paperName = PaperCombo.SelectedItem as string ?? "A4";
        var paper = PaperSizes.FirstOrDefault(p => p.Name == paperName);
        int w = paper.WidthTwips  > 0 ? paper.WidthTwips  : Result.Width;
        int h = paper.HeightTwips > 0 ? paper.HeightTwips : Result.Height;

        int gutter = GutterBox is null ? Result.Gutter
                                       : ParseMargin(GutterBox.Text, f, swallowParseErrors);
        bool facing = FacingPagesCheck?.IsChecked == true;

        return Result with
        {
            PaperSize    = paperName,
            Width        = w,
            Height       = h,
            MarginTop    = top,
            MarginBottom = bot,
            MarginLeft   = left,
            MarginRight  = right,
            Landscape    = LandscapeRadio.IsChecked == true,
            Gutter       = gutter,
            FacingPages  = facing,
        };
    }

    private double UnitFactor()
        // 1 inch = 1 unit. cm uses ×2.54 because the textbox value is in cm.
        => (UnitsCombo.SelectedIndex == 1) ? 1.0 : 2.54;

    private static int ParseMargin(string text, double factor, bool swallow)
    {
        if (double.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture, out var v) ||
            double.TryParse(text, NumberStyles.Float, CultureInfo.CurrentCulture,    out v))
            return (int)Math.Round(v / factor * 1440.0);
        if (swallow) return 0;
        throw new FormatException();
    }

    private void PersistDefaults(PageLayout l)
    {
        _prefs.SetSetting("prefs.page_setup_paper",     l.PaperSize);
        _prefs.SetSetting("prefs.page_setup_width",     l.Width.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_height",    l.Height.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_margin_t",  l.MarginTop.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_margin_b",  l.MarginBottom.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_margin_l",  l.MarginLeft.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_margin_r",  l.MarginRight.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_landscape", l.Landscape ? "1" : "0");
        _prefs.SetSetting("prefs.page_setup_gutter",    l.Gutter.ToString(CultureInfo.InvariantCulture));
        _prefs.SetSetting("prefs.page_setup_facing",    l.FacingPages ? "1" : "0");
    }

    /// <summary>Reads the persisted defaults — for new-document initialisation
    /// and for callers that want the global setting without opening the dialog.</summary>
    public static PageLayout LoadDefaults(PreferencesDb prefs)
    {
        var paper = prefs.GetSetting("prefs.page_setup_paper") ?? "A4";
        int w = int.TryParse(prefs.GetSetting("prefs.page_setup_width"),  NumberStyles.Integer, CultureInfo.InvariantCulture, out var iw) ? iw : 11906;
        int h = int.TryParse(prefs.GetSetting("prefs.page_setup_height"), NumberStyles.Integer, CultureInfo.InvariantCulture, out var ih) ? ih : 16838;
        return new PageLayout
        {
            PaperSize    = paper,
            Width        = w,
            Height       = h,
            MarginTop    = prefs.GetSettingInt("prefs.page_setup_margin_t", 1440),
            MarginBottom = prefs.GetSettingInt("prefs.page_setup_margin_b", 1440),
            MarginLeft   = prefs.GetSettingInt("prefs.page_setup_margin_l", 1800),
            MarginRight  = prefs.GetSettingInt("prefs.page_setup_margin_r", 1800),
            Landscape    = prefs.GetSettingInt("prefs.page_setup_landscape", 0) != 0,
            Gutter       = prefs.GetSettingInt("prefs.page_setup_gutter",    0),
            FacingPages  = prefs.GetSettingInt("prefs.page_setup_facing",    0) != 0,
        };
    }
}
