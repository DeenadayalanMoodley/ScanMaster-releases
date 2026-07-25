// Preferences > Effect Presets — full CRUD editor for the named presets
// (Reverb "Church", Echo "Slapback", ...) that Speech Settings' per-effect
// combo boxes reference by name. Split into its own partial-class file so
// PreferencesDialog.xaml.cs doesn't grow past its already-large size.
//
// Generic by design: rather than writing 8 separate save/load functions
// (one per effect type's own parameter record), every slider/checkbox this
// page creates is tagged with the exact property name of the target
// record (ReverbParams.Mix, EchoParams.DelayMs, ...), and params_json is
// built/read as a plain Dictionary<string, object> whose keys line up
// 1:1 with those record property names -- System.Text.Json's default
// (case-sensitive, exact-match) record deserialization then does the
// real type-specific work in EffectPresetResolver without this page
// needing to know the 8 record shapes itself.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public partial class PreferencesDialog
{
    private sealed class EffectParamControl
    {
        public required string ParamName;
        public Slider? Slider;
        public TextBlock? ValLabel;
        public CheckBox? Check;
        public string Suffix = "";
        public double DefaultValue;
        public bool DefaultBool;
    }

    private sealed class EffectPanel
    {
        public required EffectType Type;
        public required StackPanel Panel;
        public readonly List<EffectParamControl> Params = new();
    }

    private readonly Dictionary<EffectType, EffectPanel> _effectPanels = new();
    private ComboBox   _fxTypeCombo   = null!;
    private ListBox    _fxPresetList  = null!;
    private TextBox    _fxNameBox     = null!;
    private StackPanel _fxParamHost   = null!;
    private Button     _fxDeleteBtn   = null!;

    private StackPanel BuildEffectPresetsPage()
    {
        var p = Page();
        p.Children.Add(H("Effect Presets"));
        p.Children.Add(new TextBlock
        {
            Text = "Named parameter sets for Speech Settings' per-voice effects (Reverb, Echo, "
                 + "Compression, Chorus, Distortion, Flanger, Gargle, Equalizer). Pick a preset by "
                 + "name in Speech Settings or Document Elements; edit its actual parameters here.",
            TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 0, 0, 10),
        });

        p.Children.Add(L("Effect _type:"));
        _fxTypeCombo = Combo("Effect type", 200,
            EffectTypeNames.All.Select(t => (EffectTypeNames.DisplayName(t), EffectTypeNames.DisplayName(t))).ToArray());
        _fxTypeCombo.SelectionChanged += (_, _) => FxTypeChanged();
        p.Children.Add(_fxTypeCombo);

        var listRow = Row();
        listRow.Children.Add(new StackPanel
        {
            Width = 180, Margin = new Thickness(0, 0, 12, 0),
            Children =
            {
                L("_Presets:"),
                (_fxPresetList = new ListBox { Height = 140 }
                    .Also(lb => AutomationProperties.SetName(lb, "Effect presets"))),
            },
        });
        listRow.Children.Add(new StackPanel
        {
            Width = 340,
            Children =
            {
                L("Preset _name:"),
                (_fxNameBox = TB("", "Preset name", 260)),
                (_fxParamHost = new StackPanel { Margin = new Thickness(0, 6, 0, 0) }),
            },
        });
        p.Children.Add(listRow);

        foreach (var t in EffectTypeNames.All)
        {
            var panel = BuildPanelFor(t);
            _effectPanels[t] = panel;
            panel.Panel.Visibility = Visibility.Collapsed;
            _fxParamHost.Children.Add(panel.Panel);
        }

        var btnRow = Row();
        btnRow.Children.Add(new Button { Content = "_New Preset", Padding = new Thickness(8, 2, 8, 2), Margin = new Thickness(0, 0, 6, 0) }
            .Also(b => { AutomationProperties.SetName(b, "New preset"); b.Click += (_, _) => FxNewPreset(); }));
        btnRow.Children.Add(new Button { Content = "_Save Preset", Padding = new Thickness(8, 2, 8, 2), Margin = new Thickness(0, 0, 6, 0) }
            .Also(b => { AutomationProperties.SetName(b, "Save preset"); b.Click += (_, _) => FxSavePreset(); }));
        btnRow.Children.Add(_fxDeleteBtn = new Button { Content = "_Delete Preset", Padding = new Thickness(8, 2, 8, 2) }
            .Also(b => { AutomationProperties.SetName(b, "Delete preset"); b.Click += (_, _) => FxDeletePreset(); }));
        p.Children.Add(btnRow);

        _fxPresetList.SelectionChanged += (_, _) => FxPresetSelected();

        // Combo() already left SelectedIndex at 0 during construction above,
        // so re-assigning the same index here would NOT raise
        // SelectionChanged (WPF Selector no-ops on an unchanged index) --
        // call FxTypeChanged() directly instead of relying on that event to
        // do the initial "show the first effect type's panel" work.
        FxTypeChanged();

        return p;
    }

    // ── Per-effect-type parameter panels ────────────────────────────────────

    private EffectPanel BuildPanelFor(EffectType t)
    {
        var ep = new EffectPanel { Type = t, Panel = new StackPanel() };
        switch (t)
        {
            case EffectType.Reverb:
                AddSlider(ep, "Mix", "Mix:", 0, 100, 30, 1, "%", scale: 100);
                AddSlider(ep, "RoomSize", "Room size:", 0, 100, 50, 1, "%", scale: 100);
                break;
            case EffectType.Echo:
                AddSlider(ep, "DelayMs", "Delay:", 10, 1000, 250, 10, "ms");
                AddSlider(ep, "Feedback", "Feedback:", 0, 95, 35, 1, "%", scale: 100);
                AddSlider(ep, "Mix", "Mix:", 0, 100, 30, 1, "%", scale: 100);
                break;
            case EffectType.Compression:
                AddSlider(ep, "ThresholdDb", "Threshold:", -60, 0, -18, 1, "dB");
                AddSlider(ep, "Ratio", "Ratio:", 1, 20, 3, 1, ":1");
                break;
            case EffectType.Chorus:
                AddSlider(ep, "Mix", "Mix:", 0, 100, 30, 1, "%", scale: 100);
                AddSlider(ep, "DepthMs", "Depth:", 0, 15, 4, 0.5, "ms");
                AddSlider(ep, "RateHz", "Rate:", 0.05, 10, 1.0, 0.05, "Hz");
                AddSlider(ep, "Feedback", "Feedback:", 0, 90, 15, 1, "%", scale: 100);
                break;
            case EffectType.Distortion:
                AddSlider(ep, "GainDb", "Gain:", 0, 30, 6, 1, "dB");
                AddSlider(ep, "Edge", "Edge:", 0, 100, 30, 1, "");
                break;
            case EffectType.Flanger:
                AddSlider(ep, "Mix", "Mix:", 0, 100, 40, 1, "%", scale: 100);
                AddSlider(ep, "DepthMs", "Depth:", 0, 10, 2.5, 0.5, "ms");
                AddSlider(ep, "RateHz", "Rate:", 0.02, 10, 0.3, 0.02, "Hz");
                AddSlider(ep, "Feedback", "Feedback:", 0, 95, 40, 1, "%", scale: 100);
                break;
            case EffectType.Gargle:
                AddSlider(ep, "RateHz", "Rate:", 1, 100, 20, 1, "Hz");
                AddCheck(ep, "SquareWave", "S_quare wave (unchecked = triangle)", true);
                break;
            case EffectType.Equalizer:
                AddSlider(ep, "BassDb", "Bass:", -24, 24, 0, 1, "dB");
                AddSlider(ep, "MidDb", "Mid:", -24, 24, 0, 1, "dB");
                AddSlider(ep, "TrebleDb", "Treble:", -24, 24, 0, 1, "dB");
                break;
        }
        return ep;
    }

    /// <summary>Adds one slider row. <paramref name="scale"/> converts the
    /// UI's 0-100 percent display into the record's own native 0-1 range
    /// (e.g. EchoParams.Feedback is stored 0..0.95, not 0..95) -- null
    /// means the slider's raw value IS the stored value (dB, Hz, ms, ratio).</summary>
    private void AddSlider(EffectPanel ep, string paramName, string label,
        double min, double max, double def, double tick, string suffix, double? scale = null)
    {
        var grid = new Grid { Margin = new Thickness(0, 2, 0, 2) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(90) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(56) });

        var lbl = new Label { Content = label, Padding = new Thickness(0), VerticalAlignment = VerticalAlignment.Center };
        Grid.SetColumn(lbl, 0);

        var slider = new Slider
        {
            Minimum = min, Maximum = max, Value = def,
            TickFrequency = tick, IsSnapToTickEnabled = true,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(slider, $"{EffectTypeNames.DisplayName(ep.Type)} {label.TrimEnd(':')}");
        Grid.SetColumn(slider, 1);

        var valLabel = new TextBlock { VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(6, 0, 0, 0) };
        Grid.SetColumn(valLabel, 2);

        // DefaultValue is stored in the RECORD's own units (post-scale),
        // matching what actually gets written to params_json.
        var ctrl = new EffectParamControl
        {
            ParamName = paramName, Slider = slider, ValLabel = valLabel,
            Suffix = suffix, DefaultValue = scale is not null ? def / 100.0 : def,
        };

        void UpdateLabel() => valLabel.Text = $"{FormatSliderDisplay(slider.Value, tick)}{suffix}";
        slider.ValueChanged += (_, _) => UpdateLabel();
        UpdateLabel();

        grid.Children.Add(lbl);
        grid.Children.Add(slider);
        grid.Children.Add(valLabel);
        ep.Panel.Children.Add(grid);
        ep.Params.Add(ctrl);

        // Store the scale factor on the control via a closure-friendly field
        // by wrapping Slider access through Get/SetRecordValue below instead
        // of a dedicated property -- see RecordValueOf/ApplyRecordValue.
        _sliderScale[slider] = scale;
    }

    private void AddCheck(EffectPanel ep, string paramName, string label, bool def)
    {
        var check = new CheckBox { Content = label, Margin = new Thickness(0, 4, 0, 4), IsChecked = def };
        AutomationProperties.SetName(check, $"{EffectTypeNames.DisplayName(ep.Type)} {paramName}");
        ep.Panel.Children.Add(check);
        ep.Params.Add(new EffectParamControl { ParamName = paramName, Check = check, DefaultBool = def });
    }

    private readonly Dictionary<Slider, double?> _sliderScale = new();

    private static string FormatSliderDisplay(double value, double tick)
        => tick >= 1 ? ((int)Math.Round(value)).ToString() : value.ToString("0.0#");

    /// <summary>The value actually written to params_json (and read from
    /// it) for one control -- the slider's raw UI value divided by 100 when
    /// a percent-display scale was requested, or the raw value/checkbox
    /// state otherwise.</summary>
    private object RecordValueOf(EffectParamControl c)
    {
        if (c.Slider is not null)
        {
            var scale = _sliderScale.TryGetValue(c.Slider, out var s) ? s : null;
            return scale is { } sc ? c.Slider.Value / 100.0 : c.Slider.Value;
        }
        return c.Check!.IsChecked == true;
    }

    private void ApplyRecordValue(EffectParamControl c, JsonElement el)
    {
        if (c.Slider is not null && el.ValueKind == JsonValueKind.Number)
        {
            var scale = _sliderScale.TryGetValue(c.Slider, out var s) ? s : null;
            double raw = el.GetDouble();
            c.Slider.Value = scale is { } sc ? raw * 100.0 : raw;
        }
        else if (c.Check is not null && (el.ValueKind is JsonValueKind.True or JsonValueKind.False))
        {
            c.Check.IsChecked = el.GetBoolean();
        }
    }

    private void ResetToDefaults(EffectPanel ep)
    {
        foreach (var c in ep.Params)
        {
            if (c.Slider is not null)
            {
                var scale = _sliderScale.TryGetValue(c.Slider, out var s) ? s : null;
                c.Slider.Value = scale is { } sc ? c.DefaultValue * 100.0 : c.DefaultValue;
            }
            else if (c.Check is not null) c.Check.IsChecked = c.DefaultBool;
        }
    }

    // ── Wiring ───────────────────────────────────────────────────────────────

    private EffectType CurrentFxType =>
        EffectTypeNames.All.First(t => EffectTypeNames.DisplayName(t) == (_fxTypeCombo.SelectedItem as ComboBoxItem)?.Tag as string);

    private void FxTypeChanged()
    {
        foreach (var kv in _effectPanels) kv.Value.Panel.Visibility = Visibility.Collapsed;
        if (_fxTypeCombo.SelectedItem is not ComboBoxItem) return;
        _effectPanels[CurrentFxType].Panel.Visibility = Visibility.Visible;
        FxRefreshList();
    }

    private void FxRefreshList()
    {
        _fxPresetList.Items.Clear();
        try
        {
            foreach (var preset in _db.GetEffectPresets(EffectTypeNames.DisplayName(CurrentFxType)))
                _fxPresetList.Items.Add(preset.Name);
        }
        catch { }
        if (_fxPresetList.Items.Count > 0) _fxPresetList.SelectedIndex = 0;
        else { _fxNameBox.Text = ""; ResetToDefaults(_effectPanels[CurrentFxType]); }
    }

    private void FxPresetSelected()
    {
        if (_fxPresetList.SelectedItem is not string name) return;
        _fxNameBox.Text = name;
        var ep = _effectPanels[CurrentFxType];
        var preset = _db.GetEffectPreset(EffectTypeNames.DisplayName(CurrentFxType), name);
        if (preset is null) { ResetToDefaults(ep); return; }

        Dictionary<string, JsonElement>? dict = null;
        try { dict = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(preset.ParamsJson); }
        catch { }
        foreach (var c in ep.Params)
        {
            if (dict is not null && dict.TryGetValue(c.ParamName, out var el)) ApplyRecordValue(c, el);
            else if (c.Slider is not null)
            {
                var scale = _sliderScale.TryGetValue(c.Slider, out var s) ? s : null;
                c.Slider.Value = scale is { } sc ? c.DefaultValue * 100.0 : c.DefaultValue;
            }
            else if (c.Check is not null) c.Check.IsChecked = c.DefaultBool;
        }
    }

    private void FxNewPreset()
    {
        _fxPresetList.SelectedItem = null;
        _fxNameBox.Text = "";
        ResetToDefaults(_effectPanels[CurrentFxType]);
        _fxNameBox.Focus();
    }

    private void FxSavePreset()
    {
        var name = _fxNameBox.Text.Trim();
        if (string.IsNullOrEmpty(name))
        {
            MessageBox.Show(this, "Enter a preset name.", "Save Preset",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }
        var ep = _effectPanels[CurrentFxType];
        var dict = new Dictionary<string, object>();
        foreach (var c in ep.Params) dict[c.ParamName] = RecordValueOf(c);
        var json = JsonSerializer.Serialize(dict);
        try { _db.UpsertEffectPreset(EffectTypeNames.DisplayName(CurrentFxType), name, json); }
        catch (Exception ex)
        {
            MessageBox.Show(this, ex.Message, "Save Preset", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }
        FxRefreshList();
        _fxPresetList.SelectedItem = name;
    }

    private void FxDeletePreset()
    {
        if (_fxPresetList.SelectedItem is not string name) return;
        if (MessageBox.Show(this, $"Delete preset \"{name}\"?", "Delete Preset",
            MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
        try { _db.DeleteEffectPreset(EffectTypeNames.DisplayName(CurrentFxType), name); }
        catch (Exception ex)
        {
            MessageBox.Show(this, ex.Message, "Delete Preset", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }
        FxRefreshList();
    }
}
