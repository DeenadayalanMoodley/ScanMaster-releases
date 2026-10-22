// SapiTagDialog — builds a SAPI 5 XML tag around selected (or typed) text.
//
// Each tag type has different parameter controls:
//   Voice    — ComboBox of installed SAPI voices
//   Rate     — Slider  -10..+10  (relative speed)
//   Volume   — Slider    0..100
//   Pitch    — Slider  -10..+10
//   Silence  — NumericBox 0..10000 ms  (self-closing, no text)
//   Emphasis — no parameters
//   Spell    — no parameters

using System;
using System.Linq;
using System.Speech.Synthesis;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using ScanMaster.Core.Logging;

namespace ScanMaster.App.Dialogs;

public enum SapiTagType { Voice, Rate, Volume, Pitch, Silence, Emphasis, Spell, RateAbs, PitchAbs, VolumeRel }

public partial class SapiTagDialog : Window
{
    private readonly SapiTagType _tagType;

    // Parameter controls — only the relevant one is non-null
    private ComboBox?  _voiceCombo;
    private Slider?    _slider;
    private TextBox?   _silenceBox;   // ms for <silence>

    /// <summary>The complete SAPI XML string to insert.</summary>
    public string Result { get; private set; } = string.Empty;

    public SapiTagDialog(SapiTagType tagType, string selectedText = "")
    {
        _tagType = tagType;
        InitializeComponent();
        HelpDialog.BindF1(this, "sapi_tags");
        Title = $"Insert SAPI {TagLabel(tagType)} Tag";

        // Silence has no text content — hide/disable that section.
        if (tagType == SapiTagType.Silence)
        {
            ContentBox.IsEnabled = false;
            ContentBox.Text = "";
        }
        else
        {
            ContentBox.Text = selectedText;
        }

        BuildParamControls(tagType);
        Loaded += (_, _) => FocusFirst();
        UpdatePreview();
    }

    // ── Parameter control builder ─────────────────────────────────────────────

    private void BuildParamControls(SapiTagType type)
    {
        switch (type)
        {
            case SapiTagType.Voice:
                ParamGroup.Header = "Voice";
                var voiceLabel = new Label { Content = "_Voice:", Margin = new Thickness(0, 0, 0, 2) };
                _voiceCombo = new ComboBox
                {
                    Margin = new Thickness(0, 0, 0, 0),
                };
                _voiceCombo.SetValue(AutomationProperties.NameProperty, "Voice selection");
                // Populate from SAPI
                try
                {
                    using var synth = new SpeechSynthesizer();
                    foreach (var v in synth.GetInstalledVoices().Where(v => v.Enabled))
                        _voiceCombo.Items.Add(v.VoiceInfo.Name);
                    if (_voiceCombo.Items.Count > 0)
                        _voiceCombo.SelectedIndex = 0;
                }
                catch (Exception ex)
                {
                    AppLogger.Warn("SapiTag", ex, "Could not enumerate voices");
                }
                _voiceCombo.SelectionChanged += (_, _) => UpdatePreview();
                voiceLabel.Target = _voiceCombo;
                ParamPanel.Children.Add(voiceLabel);
                ParamPanel.Children.Add(_voiceCombo);
                break;

            case SapiTagType.Rate:
                ParamGroup.Header = "Rate (relative speed)";
                BuildSlider(-10, 10, 0, "Speed: {0}", tick: 1);
                break;

            case SapiTagType.Volume:
                ParamGroup.Header = "Volume level (0–100)";
                BuildSlider(0, 100, 100, "Level: {0}", tick: 10);
                break;

            case SapiTagType.Pitch:
                ParamGroup.Header = "Pitch (relative)";
                BuildSlider(-10, 10, 0, "Pitch: {0}", tick: 1);
                break;

            case SapiTagType.Silence:
                ParamGroup.Header = "Silence duration";
                var msLabel = new Label { Content = "Duration (_ms):", Margin = new Thickness(0, 0, 0, 2) };
                _silenceBox = new TextBox
                {
                    Text = "500",
                    Width = 100,
                    HorizontalAlignment = HorizontalAlignment.Left,
                };
                _silenceBox.SetValue(AutomationProperties.NameProperty, "Duration in milliseconds");
                _silenceBox.TextChanged += (_, _) => UpdatePreview();
                msLabel.Target = _silenceBox;
                ParamPanel.Children.Add(msLabel);
                ParamPanel.Children.Add(_silenceBox);
                break;

            case SapiTagType.Emphasis:
                ParamGroup.Header = "Emphasis";
                ParamPanel.Children.Add(new TextBlock
                {
                    Text = "Wraps the selected text with emphasis.",
                    TextWrapping = TextWrapping.Wrap,
                    Margin = new Thickness(0, 2, 0, 0),
                });
                break;

            case SapiTagType.Spell:
                ParamGroup.Header = "Spell Out";
                ParamPanel.Children.Add(new TextBlock
                {
                    Text = "Forces the speech engine to spell out each character.",
                    TextWrapping = TextWrapping.Wrap,
                    Margin = new Thickness(0, 2, 0, 0),
                });
                break;

            case SapiTagType.RateAbs:
                ParamGroup.Header = "Rate (absolute speed)";
                BuildSlider(-10, 10, 0, "Absolute speed: {0}", tick: 1);
                break;

            case SapiTagType.PitchAbs:
                ParamGroup.Header = "Pitch (absolute)";
                BuildSlider(-10, 10, 0, "Absolute pitch: {0}", tick: 1);
                break;

            case SapiTagType.VolumeRel:
                ParamGroup.Header = "Volume (relative, -100..+100)";
                BuildSlider(-100, 100, 0, "Relative level: {0}", tick: 10);
                break;
        }
    }

    private void BuildSlider(double min, double max, double def, string fmt, double tick)
    {
        var valueLabel = new TextBlock
        {
            Text = string.Format(fmt, (int)def),
            Margin = new Thickness(0, 0, 0, 4),
        };
        _slider = new Slider
        {
            Minimum = min, Maximum = max, Value = def,
            TickFrequency = tick, IsSnapToTickEnabled = true,
            SmallChange = tick, LargeChange = tick * 2,
            AutoToolTipPlacement = System.Windows.Controls.Primitives.AutoToolTipPlacement.BottomRight,
        };
        _slider.SetValue(AutomationProperties.NameProperty, ParamGroup.Header?.ToString() ?? "Value");
        _slider.ValueChanged += (_, _) =>
        {
            valueLabel.Text = string.Format(fmt, (int)_slider.Value);
            UpdatePreview();
        };
        ParamPanel.Children.Add(valueLabel);
        ParamPanel.Children.Add(_slider);
    }

    // ── SAPI XML builder ──────────────────────────────────────────────────────

    private string BuildXml()
    {
        var text = ContentBox.Text;

        switch (_tagType)
        {
            case SapiTagType.Voice:
                var voiceName = _voiceCombo?.SelectedItem as string ?? "";
                return string.IsNullOrEmpty(voiceName)
                    ? text
                    : $"<voice required=\"Name={voiceName}\">{text}</voice>";

            case SapiTagType.Rate:
                var speed = _slider is not null ? (int)_slider.Value : 0;
                return $"<rate speed=\"{speed}\">{text}</rate>";

            case SapiTagType.Volume:
                var vol = _slider is not null ? (int)_slider.Value : 100;
                return $"<volume level=\"{vol}\">{text}</volume>";

            case SapiTagType.Pitch:
                var pitch = _slider is not null ? (int)_slider.Value : 0;
                return $"<pitch middle=\"{pitch}\">{text}</pitch>";

            case SapiTagType.Silence:
                var ms = _silenceBox?.Text ?? "500";
                if (!int.TryParse(ms, out var msVal) || msVal < 0) msVal = 500;
                return $"<silence msec=\"{msVal}\"/>";

            case SapiTagType.Emphasis:
                return $"<emph>{text}</emph>";

            case SapiTagType.Spell:
                return $"<spell>{text}</spell>";

            case SapiTagType.RateAbs:
                var aspeed = _slider is not null ? (int)_slider.Value : 0;
                return $"<rate absspeed=\"{aspeed}\">{text}</rate>";

            case SapiTagType.PitchAbs:
                var apitch = _slider is not null ? (int)_slider.Value : 0;
                return $"<pitch absmiddle=\"{apitch}\">{text}</pitch>";

            case SapiTagType.VolumeRel:
                var rvol = _slider is not null ? (int)_slider.Value : 0;
                return $"<volume relativeLevel=\"{rvol}\">{text}</volume>";

            default:
                return text;
        }
    }

    // ── UI helpers ────────────────────────────────────────────────────────────

    private void UpdatePreview()
    {
        if (PreviewBox is null) return;
        PreviewBox.Text = BuildXml();
    }

    private void Content_Changed(object sender, TextChangedEventArgs e)
        => UpdatePreview();

    private void FocusFirst()
    {
        if (_voiceCombo is not null)       _voiceCombo.Focus();
        else if (_slider is not null)      _slider.Focus();
        else if (_silenceBox is not null)  _silenceBox.Focus();
        else                               ContentBox.Focus();
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        Result = BuildXml();
        DialogResult = true;
    }

    private static string TagLabel(SapiTagType t) => t switch
    {
        SapiTagType.Voice    => "Voice",
        SapiTagType.Rate     => "Rate",
        SapiTagType.Volume   => "Volume",
        SapiTagType.Pitch    => "Pitch",
        SapiTagType.Silence  => "Silence",
        SapiTagType.Emphasis => "Emphasis",
        SapiTagType.Spell    => "Spell Out",
        SapiTagType.RateAbs  => "Rate (Absolute)",
        SapiTagType.PitchAbs => "Pitch (Absolute)",
        SapiTagType.VolumeRel => "Volume (Relative)",
        _                    => t.ToString(),
    };
}
