using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Speech.Synthesis;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public partial class SpeechSettingsDialog : Window
{
    private readonly PreferencesDb _db;
    private readonly SpeechManager _speech;

    private string  _selectedVoice  = string.Empty;
    private string  _selectedEngine = "sapi5";
    private int?    _currentProfileId;
    // Null = system default. See AudioOutputManager's own doc comment for
    // why every engine (SAPI5 included) now supports real per-device
    // output selection.
    private string? _selectedOutputDeviceId;

    // All voice names across all engines; populated by BuildVoiceTree
    private List<string> _allVoiceNames = new();

    // Fallback element list, used only when no document styles are supplied.
    private static readonly string[] ElementNames =
    {
        "Normal", "Heading 1", "Heading 2", "Heading 3",
        "Heading 4", "Heading 5", "Heading 6",
        "Quote", "Code", "Header", "Footer", "Caption",
    };

    // Preferred ordering for known built-in styles; any remaining styles follow alphabetically.
    private static readonly string[] PreferredOrder =
    {
        "Normal", "Heading 1", "Heading 2", "Heading 3",
        "Heading 4", "Heading 5", "Heading 6",
        "Quote", "Code", "Header", "Footer", "Caption",
    };

    // Names of the active document's styles, so each can get its own speech profile.
    private readonly IReadOnlyCollection<string>? _styleNames;

    public SpeechSettingsDialog(PreferencesDb db, SpeechManager speech,
        IEnumerable<string>? styleNames = null)
    {
        _db     = db;
        _speech = speech;
        _styleNames = styleNames?.ToList();
        InitializeComponent();
        HelpDialog.BindF1(this, "speech_settings");
        Loaded += OnLoaded;
    }

    // ── Init ──────────────────────────────────────────────────────────────────

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        try
        {
            BuildVoiceTree();
            Dispatcher.BeginInvoke(new Action(() => VoiceTree.Focus()),
                System.Windows.Threading.DispatcherPriority.Input);
        }
        catch (Exception ex) { ShowError($"BuildVoiceTree: {ex}", "Speech Dialog Error"); return; }

        try
        {
            PopulateElemCombo();
            ScopeCombo.SelectedIndex = 0;   // safe now — PronList exists
            RefreshPronList();
        }
        catch (Exception ex) { ShowError($"PopulateElemCombo: {ex}", "Speech Dialog Error"); return; }

        try
        {
            PopulateOutputDeviceCombo();
        }
        catch (Exception ex) { ShowError($"PopulateOutputDeviceCombo: {ex}", "Speech Dialog Error"); return; }

        try
        {
            PopulateEffectPresetCombos();
        }
        catch (Exception ex) { ShowError($"PopulateEffectPresetCombos: {ex}", "Speech Dialog Error"); return; }

        try
        {
            LoadProfiles();
        }
        catch (Exception ex) { ShowError($"LoadProfiles: {ex}", "Speech Dialog Error"); return; }

        try
        {
            _selectedEngine = _db.GetSetting("prefs.speech_engine") ?? "sapi5";
            _selectedVoice  = _db.GetSetting("prefs.voice")          ?? string.Empty;
            SelectVoiceInTree(_selectedVoice, _selectedEngine);

            // Prefer explicit SAPI-scale setting; fall back to prefs.speech_rate,
            // which since v2.15.11 stores the SAPI value directly (MainWindow's
            // MigrateSpeechRatePrefIfNeeded converts any legacy WPM value on
            // first launch). Only run the WPM→SAPI conversion when the value
            // is outside the SAPI range, otherwise fresh installs (rate = 0)
            // got mapped through WpmToSapiRate(0) → clamped to −10, which is
            // where the "voice defaults to −10" bug came from.
            var sapiRateRaw = _db.GetSetting("prefs.speech_sapi_rate");
            int savedRate;
            if (int.TryParse(sapiRateRaw, out var sr))
            {
                savedRate = Math.Clamp(sr, -10, 10);
            }
            else
            {
                var raw = _db.GetSettingInt("prefs.speech_rate", 0);
                savedRate = (raw >= -10 && raw <= 10)
                    ? raw                      // already on SAPI scale (post-migration)
                    : WpmToSapiRate(raw);      // legacy WPM (only pre-v2.15.11 DBs)
            }
            int savedVol  = _db.GetSettingInt("prefs.speech_volume", 100);
            RateSlider.Value    = Math.Clamp(savedRate, -10, 10);
            VolumeSlider.Value  = Math.Clamp(savedVol,   0, 100);
            RateValLabel.Text   = savedRate.ToString();
            VolumeValLabel.Text = savedVol.ToString();

            int savedGran = _db.GetSettingInt("prefs.speech_chunk_granularity", 4);
            SelectComboByTag(ChunkGranCombo, savedGran.ToString());
        }
        catch (Exception ex) { ShowError($"Restore settings: {ex}", "Speech Dialog Error"); }
    }

    // ── Voice tree ────────────────────────────────────────────────────────────

    // Each selectable voice item uses Tag = "engineKey:voiceName" so that
    // selection changes can recover both pieces without walking the tree.

    private void BuildVoiceTree()
    {
        VoiceTree.Items.Clear();
        _allVoiceNames.Clear();

        // 1. SAPI5 — group by language
        try
        {
            using var synth = new SpeechSynthesizer();
            var byLang      = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
            foreach (var v in synth.GetInstalledVoices())
            {
                if (!v.Enabled) continue;
                var info = v.VoiceInfo;
                if (!byLang.ContainsKey(info.Culture.Name)) byLang[info.Culture.Name] = new();
                byLang[info.Culture.Name].Add(info.Name);
                _allVoiceNames.Add(info.Name);
            }
            var engNode = MakeEngineNode("SAPI5");
            foreach (var lang in byLang.Keys.OrderBy(k => k))
            {
                var langNode = MakeLangNode(BCP47Display(lang));
                foreach (var n in byLang[lang])
                    langNode.Items.Add(new TreeViewItem { Header = n, Tag = $"sapi5:{n}" });
                engNode.Items.Add(langNode);
            }
            if (!byLang.Any())
                engNode.Items.Add(new TreeViewItem { Header = "(no SAPI5 voices installed)" });
            VoiceTree.Items.Add(engNode);
        }
        catch (Exception ex)
        {
            VoiceTree.Items.Add(new TreeViewItem { Header = $"SAPI5 error: {ex.Message}" });
        }

        // 2. WinRT, Supertonic, Kokoro, Piper — sourced from SpeechManager
        AddManagerEnginesToTree("WinRT",      "winrt");
        AddManagerEnginesToTree("Supertonic", "supertonic");
        AddManagerEnginesToTree("Kokoro",     "kokoro");
        AddManagerEnginesToTree("Piper",      "piper");

        // Populate element voice combo (needs _allVoiceNames)
        RefreshElemVoiceCombo();
    }

    private void AddManagerEnginesToTree(string header, string engineKey)
    {
        try
        {
            var voices = _speech.GetVoices()
                .Where(v => v.Engine.Equals(engineKey, StringComparison.OrdinalIgnoreCase))
                .ToList();
            if (voices.Count == 0) return;

            var engNode = MakeEngineNode(header);
            foreach (var g in voices.GroupBy(v => v.Language).OrderBy(g => g.Key))
            {
                var langNode = MakeLangNode(BCP47Display(g.Key));
                foreach (var v in g)
                {
                    langNode.Items.Add(new TreeViewItem { Header = v.Name, Tag = $"{engineKey}:{v.Name}" });
                    if (!_allVoiceNames.Contains(v.Name)) _allVoiceNames.Add(v.Name);
                }
                engNode.Items.Add(langNode);
            }
            VoiceTree.Items.Add(engNode);
        }
        catch { /* engine unavailable — skip silently */ }
    }

    private static TreeViewItem MakeEngineNode(string header)
        => new() { Header = header, FontWeight = FontWeights.SemiBold, IsExpanded = true };

    private static TreeViewItem MakeLangNode(string header)
        => new() { Header = header, FontWeight = FontWeights.SemiBold, IsExpanded = true };

    private void SelectVoiceInTree(string name, string engine = "sapi5")
    {
        if (string.IsNullOrEmpty(name)) return;
        // Try exact engine:name match first, then any engine as fallback
        if (!SelectInItem(VoiceTree.Items, $"{engine}:{name}"))
            SelectInItem(VoiceTree.Items, name);
    }

    private bool SelectInItem(ItemCollection items, string match)
    {
        foreach (TreeViewItem item in items)
        {
            if (item.Tag is string tag && (tag == match || tag.EndsWith($":{match}")))
            {
                item.IsSelected = true;
                return true;
            }
            if (SelectInItem(item.Items, match)) return true;
        }
        return false;
    }

    private void VoiceTree_SelectedItemChanged(object sender,
        RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is not TreeViewItem item) return;
        if (item.Tag is not string tag)          return;

        // Tag format: "engineKey:voiceName"
        var colon = tag.IndexOf(':');
        if (colon > 0)
        {
            _selectedEngine = tag[..colon];
            _selectedVoice  = tag[(colon + 1)..];
        }
        else
        {
            // Legacy plain-name tag — assume SAPI5
            _selectedVoice  = tag;
            _selectedEngine = "sapi5";
        }
        SelectedVoiceLabel.Text = _selectedVoice;
    }

    // ── Sliders ───────────────────────────────────────────────────────────────

    private void RateSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (RateValLabel is not null)
            RateValLabel.Text = ((int)e.NewValue).ToString();
    }

    private void VolumeSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (VolumeValLabel is not null)
            VolumeValLabel.Text = ((int)e.NewValue).ToString();
    }

    // ── Output device / pan ──────────────────────────────────────────────────

    private sealed record OutputDeviceItem(string? Id, string DisplayName)
    {
        public override string ToString() => DisplayName;
    }

    private void PopulateOutputDeviceCombo()
    {
        OutputDeviceCombo.Items.Clear();
        OutputDeviceCombo.Items.Add(new OutputDeviceItem(null, "System Default"));
        try
        {
            foreach (var d in _speech.EnumerateOutputDevices())
                OutputDeviceCombo.Items.Add(new OutputDeviceItem(d.Id, d.Name));
        }
        catch { /* enumeration failure just leaves System Default as the only option */ }
        OutputDeviceCombo.SelectedIndex = 0;
    }

    /// <summary>Selects the saved device in the combo, falling back to
    /// System Default if it's no longer present (unplugged, disabled) --
    /// matches AudioOutputManager's own runtime fallback behavior, so the
    /// dialog's displayed selection never lies about what's actually in
    /// effect.</summary>
    private void SelectOutputDeviceInCombo(string? deviceId)
    {
        var match = OutputDeviceCombo.Items.Cast<OutputDeviceItem>()
            .FirstOrDefault(d => d.Id == deviceId);
        OutputDeviceCombo.SelectedItem = match ?? OutputDeviceCombo.Items.Cast<OutputDeviceItem>().First();
    }

    private void OutputDeviceCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (OutputDeviceCombo.SelectedItem is OutputDeviceItem item)
            _selectedOutputDeviceId = item.Id;
    }

    /// <summary>PanSlider is a 0-100% user-facing scale (0% = full left,
    /// 50% = center, 100% = full right, per the user's explicit request).
    /// AudioOutputManager/NAudio's PanningSampleProvider use the native
    /// -1..0..+1 range internally -- these two helpers are the ONLY place
    /// that conversion happens, so the engine-facing API stays in NAudio's
    /// own idiomatic range while the UI stays a plain percentage.</summary>
    private static float PanPercentToInternal(double percent) => (float)((percent - 50.0) / 50.0);
    private static double PanInternalToPercent(float pan) => (Math.Clamp(pan, -1f, 1f) + 1f) * 50.0;

    private void PanSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (PanValLabel is null) return;
        int pct = (int)Math.Round(e.NewValue);
        PanValLabel.Text = $"{pct}%";
    }

    // ── Voice effects ─────────────────────────────────────────────────────────
    // Both the default-voice (Voice tab) and per-style (Document Elements
    // tab) effect rows are just "enabled?" + "which named preset?" -- the
    // actual parameters live in PreferencesDb.effect_presets, edited via
    // Preferences > Effect Presets, and are resolved fresh at apply time
    // (EffectPresetResolver) so editing a preset there updates every
    // profile/style that references it by name.

    private (CheckBox check, ComboBox combo) GetEffectRow(EffectType t) => t switch
    {
        EffectType.Reverb      => (ReverbEnabledCheck, ReverbPresetCombo),
        EffectType.Echo        => (EchoEnabledCheck, EchoPresetCombo),
        EffectType.Compression => (CompressionEnabledCheck, CompressionPresetCombo),
        EffectType.Chorus      => (ChorusEnabledCheck, ChorusPresetCombo),
        EffectType.Distortion  => (DistortionEnabledCheck, DistortionPresetCombo),
        EffectType.Flanger     => (FlangerEnabledCheck, FlangerPresetCombo),
        EffectType.Gargle      => (GargleEnabledCheck, GarglePresetCombo),
        EffectType.Equalizer   => (EqualizerEnabledCheck, EqualizerPresetCombo),
        _ => throw new ArgumentOutOfRangeException(nameof(t)),
    };

    private (CheckBox check, ComboBox combo) GetElemEffectRow(EffectType t) => t switch
    {
        EffectType.Reverb      => (ElemReverbEnabledCheck, ElemReverbPresetCombo),
        EffectType.Echo        => (ElemEchoEnabledCheck, ElemEchoPresetCombo),
        EffectType.Compression => (ElemCompressionEnabledCheck, ElemCompressionPresetCombo),
        EffectType.Chorus      => (ElemChorusEnabledCheck, ElemChorusPresetCombo),
        EffectType.Distortion  => (ElemDistortionEnabledCheck, ElemDistortionPresetCombo),
        EffectType.Flanger     => (ElemFlangerEnabledCheck, ElemFlangerPresetCombo),
        EffectType.Gargle      => (ElemGargleEnabledCheck, ElemGarglePresetCombo),
        EffectType.Equalizer   => (ElemEqualizerEnabledCheck, ElemEqualizerPresetCombo),
        _ => throw new ArgumentOutOfRangeException(nameof(t)),
    };

    /// <summary>Populates all 16 preset combos (8 effects × default-voice
    /// and per-style rows) from PreferencesDb. Called once at dialog load;
    /// re-run implicitly whenever the dialog is reopened, so presets
    /// added/renamed/deleted via Preferences > Effect Presets show up the
    /// next time Speech Settings is opened.</summary>
    private void PopulateEffectPresetCombos()
    {
        foreach (var t in EffectTypeNames.All)
        {
            PopulateOnePresetCombo(GetEffectRow(t).combo, t);
            PopulateOnePresetCombo(GetElemEffectRow(t).combo, t);
        }
    }

    private void PopulateOnePresetCombo(ComboBox combo, EffectType t)
    {
        combo.Items.Clear();
        combo.Items.Add("(none)");
        try
        {
            foreach (var preset in _db.GetEffectPresets(EffectTypeNames.DisplayName(t)))
                combo.Items.Add(preset.Name);
        }
        catch { /* leave just "(none)" */ }
        combo.SelectedIndex = 0;
    }

    /// <summary>Null when nothing is enabled -- matches the old "no effects
    /// configured" sentinel so ApplyProfile/EffectPresetResolver can tell
    /// "explicitly nothing" apart from "not yet set" the same way as before.</summary>
    private static string? EffectSelectionJsonOrNull(EffectSelection sel) => sel.IsNoOp ? null : sel.ToJson();

    private EffectSelection BuildEffectSelectionFromControls()
    {
        var sel = EffectSelection.None;
        foreach (var t in EffectTypeNames.All)
        {
            var (check, combo) = GetEffectRow(t);
            string? preset = combo.SelectedIndex > 0 ? combo.SelectedItem as string : null;
            sel = sel.With(t, new EffectSlot(check.IsChecked == true, preset));
        }
        return sel;
    }

    private void ApplyEffectSelectionToControls(EffectSelection? selection)
    {
        selection ??= EffectSelection.None;
        foreach (var t in EffectTypeNames.All)
        {
            var (check, combo) = GetEffectRow(t);
            var slot = selection.Get(t);
            check.IsChecked = slot.Enabled;
            int idx = slot.PresetName is not null ? combo.Items.IndexOf(slot.PresetName) : -1;
            combo.SelectedIndex = idx >= 0 ? idx : 0;
        }
    }

    // ── Voice tab test ────────────────────────────────────────────────────────

    private CancellationTokenSource? _testCts;

    private async void Test_Click(object sender, RoutedEventArgs e)
    {
        _testCts?.Cancel();
        _speech.Stop();
        _testCts = new CancellationTokenSource();
        var ct     = _testCts.Token;
        var voice  = _selectedVoice;
        var engine = _selectedEngine;
        var rate   = (int)RateSlider.Value;
        var vol    = (int)VolumeSlider.Value;

        var btn = (System.Windows.Controls.Button)sender;
        btn.IsEnabled = false;
        try
        {
            // Route the test through the SAME shared SpeechManager /
            // AudioOutputManager pipeline real reading uses. Previously the
            // SAPI5 branch here used a private, un-redirected
            // SpeechSynthesizer.Speak() call -- Output Device/Pan/Effects are
            // only ever applied to the shared engine's AudioOutputManager, so
            // they had literally no audible effect on Test Voice, which is
            // the first (and most natural) place a user would check whether
            // a setting actually did anything. The engine stays on whatever
            // was selected here for the OK handler either way.
            _speech.UseEngine(engine);
            if (!string.IsNullOrEmpty(voice)) _speech.SetVoice(voice);
            _speech.SetSapiRate(rate);
            _speech.SetVolume(vol);
            _speech.SetOutputDevice(_selectedOutputDeviceId);
            _speech.SetPan(PanPercentToInternal(PanSlider.Value));
            _speech.SetEffects(EffectPresetResolver.Resolve(_db, BuildEffectSelectionFromControls()));
            await _speech.SpeakAsync("Testing speech output. Hello from ScanMaster.", ct);
        }
        catch (OperationCanceledException) { /* user cancelled — fine */ }
        catch (Exception ex)
        {
            if (IsLoaded)
                MessageBox.Show(ex.Message, "Test failed",
                    MessageBoxButton.OK, MessageBoxImage.Warning);
        }
        finally
        {
            if (IsLoaded) btn.IsEnabled = true;
        }
    }

    protected override void OnClosed(EventArgs e)
    {
        _testCts?.Cancel();
        _speech.Stop();
        base.OnClosed(e);
    }

    // ── Pronunciation tab ─────────────────────────────────────────────────────

    private string CurrentScope =>
        (ScopeCombo.SelectedItem as ComboBoxItem)?.Content as string ?? "global";

    private void RefreshPronList()
    {
        PronList.Items.Clear();
        PronEditBtn.IsEnabled   = false;
        PronDeleteBtn.IsEnabled = false;
        try
        {
            foreach (var entry in _db.GetPronunciationEntries(CurrentScope))
                PronList.Items.Add(entry);
        }
        catch { }
    }

    private void ScopeCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (PronList is null) return;
        RefreshPronList();
    }

    private void PronList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        bool sel = PronList.SelectedItem is not null;
        PronEditBtn.IsEnabled   = sel;
        PronDeleteBtn.IsEnabled = sel;
    }

    private void PronAdd_Click(object sender, RoutedEventArgs e)
    {
        var word = PromptText("Word:", "Add Pronunciation");
        if (string.IsNullOrWhiteSpace(word)) return;
        var phoneme = PromptText($"IPA phoneme for \"{word}\":", "Add Pronunciation");
        if (string.IsNullOrWhiteSpace(phoneme)) return;
        try { _db.UpsertPronunciation(CurrentScope, word.Trim(), phoneme.Trim()); }
        catch (Exception ex) { ShowError(ex.Message, "Add Pronunciation"); }
        RefreshPronList();
    }

    private void PronEdit_Click(object sender, RoutedEventArgs e)
    {
        if (PronList.SelectedItem is not PronunciationEntry entry) return;
        var newPhoneme = PromptText($"IPA phoneme for \"{entry.Word}\":",
                                   "Edit Pronunciation", entry.Phoneme);
        if (string.IsNullOrWhiteSpace(newPhoneme) || newPhoneme == entry.Phoneme) return;
        try { _db.UpsertPronunciation(CurrentScope, entry.Word, newPhoneme.Trim()); }
        catch (Exception ex) { ShowError(ex.Message, "Edit Pronunciation"); }
        RefreshPronList();
    }

    private void PronDelete_Click(object sender, RoutedEventArgs e)
    {
        if (PronList.SelectedItem is not PronunciationEntry entry) return;
        if (MessageBox.Show($"Delete pronunciation for \"{entry.Word}\"?",
            "Delete Pronunciation", MessageBoxButton.YesNo, MessageBoxImage.Question)
            != MessageBoxResult.Yes) return;
        try { _db.DeletePronunciation(entry.Id); }
        catch { }
        RefreshPronList();
    }

    // ── Document Elements tab ─────────────────────────────────────────────────

    private void PopulateElemCombo()
    {
        ElemCombo.Items.Clear();
        foreach (var name in ElementNamesForCombo())
            ElemCombo.Items.Add(name);
        if (ElemCombo.Items.Count > 0) ElemCombo.SelectedIndex = 0;
    }

    // The styles a speech profile can target: the active document's styles when
    // available (preferred order first, then any remaining ones alphabetically),
    // otherwise the static fallback list.
    private IEnumerable<string> ElementNamesForCombo()
    {
        if (_styleNames is null || _styleNames.Count == 0)
            return ElementNames;

        var remaining = new List<string>(_styleNames);
        var ordered   = new List<string>();
        foreach (var pref in PreferredOrder)
        {
            var match = remaining.FirstOrDefault(s => string.Equals(s, pref, StringComparison.OrdinalIgnoreCase));
            if (match is not null) { ordered.Add(match); remaining.Remove(match); }
        }
        ordered.AddRange(remaining.OrderBy(s => s, StringComparer.OrdinalIgnoreCase));
        return ordered;
    }

    private void RefreshElemVoiceCombo()
    {
        ElemVoiceCombo.Items.Clear();
        ElemVoiceCombo.Items.Add("(use profile default)");
        foreach (var v in _allVoiceNames)
            ElemVoiceCombo.Items.Add(v);
        ElemVoiceCombo.SelectedIndex = 0;
    }

    private void RefreshElemList()
    {
        ElemList.Items.Clear();
        if (_currentProfileId is null) return;
        try
        {
            foreach (var s in _db.GetElementSpeechStyles(_currentProfileId.Value))
                ElemList.Items.Add(s);
        }
        catch { }
    }

    private void LoadElemControlsFor(string element)
    {
        if (_currentProfileId is null) { ResetElemControls(); return; }
        try
        {
            var s = _db.GetElementSpeechStyle(_currentProfileId.Value, element);
            if (s is null) { ResetElemControls(); return; }

            int vi = Math.Max(0, ElemVoiceCombo.Items.IndexOf(s.VoiceId));
            ElemVoiceCombo.SelectedIndex = vi;
            ElemRateSlider.Value  = s.Rate;
            ElemVolSlider.Value   = s.Volume;
            ElemPitchSlider.Value = s.Pitch;
            ElemRateValLabel.Text  = s.Rate.ToString();
            ElemVolValLabel.Text   = s.Volume.ToString();
            ElemPitchValLabel.Text = s.Pitch.ToString();
            ElemPanSlider.Value = PanInternalToPercent(s.Pan);
            ApplyElemEffectSelectionToControls(EffectSelection.FromJson(s.EffectsJson));
        }
        catch { ResetElemControls(); }
    }

    private void ResetElemControls()
    {
        ElemVoiceCombo.SelectedIndex = 0;
        ElemRateSlider.Value  = 0;
        ElemVolSlider.Value   = 100;
        ElemPitchSlider.Value = 0;
        ElemRateValLabel.Text  = "0";
        ElemVolValLabel.Text   = "100";
        ElemPitchValLabel.Text = "0";
        ElemPanSlider.Value = 50;
        ApplyElemEffectSelectionToControls(null);
    }

    private void ElemPanSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (ElemPanValLabel is null) return;
        ElemPanValLabel.Text = $"{(int)Math.Round(e.NewValue)}%";
    }

    // ── Voice effects (per-style/per-voice override) ────────────────────────────
    // See GetEffectRow/BuildEffectSelectionFromControls above -- same
    // preset-name-only pattern, against the "Elem" row controls.

    private EffectSelection BuildElemEffectSelectionFromControls()
    {
        var sel = EffectSelection.None;
        foreach (var t in EffectTypeNames.All)
        {
            var (check, combo) = GetElemEffectRow(t);
            string? preset = combo.SelectedIndex > 0 ? combo.SelectedItem as string : null;
            sel = sel.With(t, new EffectSlot(check.IsChecked == true, preset));
        }
        return sel;
    }

    private void ApplyElemEffectSelectionToControls(EffectSelection? selection)
    {
        selection ??= EffectSelection.None;
        foreach (var t in EffectTypeNames.All)
        {
            var (check, combo) = GetElemEffectRow(t);
            var slot = selection.Get(t);
            check.IsChecked = slot.Enabled;
            int idx = slot.PresetName is not null ? combo.Items.IndexOf(slot.PresetName) : -1;
            combo.SelectedIndex = idx >= 0 ? idx : 0;
        }
    }

    private void ElemCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (ElemCombo.SelectedItem is string elem)
            LoadElemControlsFor(elem);
    }

    private void ElemRateSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (ElemRateValLabel is not null) ElemRateValLabel.Text = ((int)e.NewValue).ToString();
    }

    private void ElemVolSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (ElemVolValLabel is not null) ElemVolValLabel.Text = ((int)e.NewValue).ToString();
    }

    private void ElemPitchSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
    {
        if (ElemPitchValLabel is not null) ElemPitchValLabel.Text = ((int)e.NewValue).ToString();
    }

    private void ElemList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (ElemList.SelectedItem is not ElementSpeechStyle s) return;
        int ci = ElemCombo.Items.IndexOf(s.Element);
        if (ci >= 0) ElemCombo.SelectedIndex = ci;
        LoadElemControlsFor(s.Element);
    }

    private void ElemSave_Click(object sender, RoutedEventArgs e)
    {
        if (_currentProfileId is null)
        {
            // Auto-save profile first
            SaveCurrentProfile();
            if (_currentProfileId is null) return;
        }
        if (ElemCombo.SelectedItem is not string element) return;

        string voiceId = ElemVoiceCombo.SelectedIndex <= 0
            ? string.Empty
            : ElemVoiceCombo.SelectedItem as string ?? string.Empty;

        try
        {
            _db.UpsertElementSpeechStyle(_currentProfileId.Value, element, voiceId,
                (int)ElemRateSlider.Value, (int)ElemVolSlider.Value, (int)ElemPitchSlider.Value,
                PanPercentToInternal(ElemPanSlider.Value), EffectSelectionJsonOrNull(BuildElemEffectSelectionFromControls()));
        }
        catch (Exception ex) { ShowError(ex.Message, "Save Element Style"); return; }
        RefreshElemList();
    }

    private void ElemReset_Click(object sender, RoutedEventArgs e)
        => ResetElemControls();

    private void ElemDelete_Click(object sender, RoutedEventArgs e)
    {
        if (_currentProfileId is null || ElemCombo.SelectedItem is not string element) return;
        if (MessageBox.Show($"Delete element style for \"{element}\"?",
            "Delete Element Style", MessageBoxButton.YesNo, MessageBoxImage.Question)
            != MessageBoxResult.Yes) return;
        try { _db.DeleteElementSpeechStyle(_currentProfileId.Value, element); }
        catch (Exception ex) { ShowError(ex.Message, "Delete Element Style"); return; }
        ResetElemControls();
        RefreshElemList();
    }

    // ── Profile management ────────────────────────────────────────────────────

    private void LoadProfiles()
    {
        ProfileCombo.Items.Clear();
        try
        {
            var profiles = _db.GetSpeechProfiles();
            foreach (var p in profiles)
                ProfileCombo.Items.Add(p);
            ProfileCombo.DisplayMemberPath = "Name";

            var active = _db.GetActiveSpeechProfile();
            if (active is not null)
            {
                ProfileCombo.SelectedItem = ProfileCombo.Items
                    .Cast<SpeechProfile>().FirstOrDefault(p => p.Id == active.Id);
                ProfileNameBox.Text = active.Name;
                ApplyProfile(active);
            }
        }
        catch { }
    }

    private void ApplyProfile(SpeechProfile p)
    {
        _currentProfileId   = p.Id;
        RateSlider.Value    = Math.Clamp(p.Rate,   -10, 10);
        VolumeSlider.Value  = Math.Clamp(p.Volume,   0, 100);
        RateValLabel.Text   = p.Rate.ToString();
        VolumeValLabel.Text = p.Volume.ToString();
        if (!string.IsNullOrEmpty(p.Voice))
        {
            _selectedEngine = string.IsNullOrEmpty(p.Engine) ? "sapi5" : p.Engine;
            _selectedVoice  = p.Voice;
            SelectVoiceInTree(p.Voice, _selectedEngine);
            SelectedVoiceLabel.Text = p.Voice;
        }
        _selectedOutputDeviceId = p.OutputDeviceId;
        SelectOutputDeviceInCombo(p.OutputDeviceId);
        PanSlider.Value = PanInternalToPercent(p.Pan);
        ApplyEffectSelectionToControls(EffectSelection.FromJson(p.EffectsJson));
        RefreshElemList();
        if (ElemCombo.SelectedItem is string elem) LoadElemControlsFor(elem);
    }

    private void ProfileCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (ProfileCombo.SelectedItem is not SpeechProfile p) return;
        ProfileNameBox.Text = p.Name;
        ApplyProfile(p);
    }

    private void SaveCurrentProfile()
    {
        var name = ProfileNameBox.Text.Trim();
        if (string.IsNullOrEmpty(name))
        {
            MessageBox.Show("Enter a profile name.", "Save Profile",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }
        var profile = new SpeechProfile(0, name, _selectedEngine, _selectedVoice,
            (int)RateSlider.Value, (int)VolumeSlider.Value, true,
            _selectedOutputDeviceId, PanPercentToInternal(PanSlider.Value),
            EffectSelectionJsonOrNull(BuildEffectSelectionFromControls()));
        try
        {
            _db.UpsertSpeechProfile(profile);
            // Mirror to legacy prefs.* keys so MainWindow's startup loader
            // (and any other code that still consults them) sees the same
            // settings even if the user closes the dialog without clicking
            // OK. Source-of-truth is the profile; this is just a cache.
            SyncLegacyPrefsToActiveProfile(profile);
            var profiles = _db.GetSpeechProfiles();
            var saved    = profiles.FirstOrDefault(p => p.Name == name);
            if (saved is not null) _currentProfileId = saved.Id;
            LoadProfiles();
            ProfileCombo.SelectedItem = ProfileCombo.Items
                .Cast<SpeechProfile>().FirstOrDefault(p => p.Name == name);
        }
        catch (Exception ex) { ShowError(ex.Message, "Save Profile"); }
    }

    /// <summary>Writes the legacy prefs.* speech keys from a saved profile so
    /// older code paths that still read them stay aligned with what
    /// MainWindow's startup loader will pull from the profile table. Called
    /// from both <see cref="SaveCurrentProfile"/> and
    /// <see cref="PersistActiveProfileFromUi"/> so neither path can leave the
    /// two sources of truth out of step.</summary>
    private void SyncLegacyPrefsToActiveProfile(SpeechProfile p)
    {
        _db.SetSetting("prefs.speech_engine",     p.Engine);
        if (!string.IsNullOrEmpty(p.Voice))
            _db.SetSetting("prefs.voice",         p.Voice);
        _db.SetSetting("prefs.speech_sapi_rate",  p.Rate);
        _db.SetSetting("prefs.speech_rate",       p.Rate);   // post-migration: SAPI scale, not WPM
        _db.SetSetting("prefs.speech_volume",     p.Volume);
    }

    private void PersistActiveProfileFromUi()
    {
        if (ProfileCombo.SelectedItem is not SpeechProfile selected) return;

        var updated = new SpeechProfile(
            selected.Id,
            selected.Name,
            _selectedEngine,
            _selectedVoice,
            (int)RateSlider.Value,
            (int)VolumeSlider.Value,
            true,
            _selectedOutputDeviceId,
            PanPercentToInternal(PanSlider.Value),
            EffectSelectionJsonOrNull(BuildEffectSelectionFromControls()));

        _db.UpsertSpeechProfile(updated);
        SyncLegacyPrefsToActiveProfile(updated);
        _currentProfileId = selected.Id;
    }

    private void SaveProfile_Click(object sender, RoutedEventArgs e)
        => SaveCurrentProfile();

    private void DeleteProfile_Click(object sender, RoutedEventArgs e)
    {
        if (ProfileCombo.SelectedItem is not SpeechProfile p) return;
        if (p.Name == "Default")
        {
            MessageBox.Show("The Default profile cannot be deleted.", "Delete Profile",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (MessageBox.Show($"Delete profile \"{p.Name}\"?",
            "Delete Profile", MessageBoxButton.YesNo, MessageBoxImage.Question)
            != MessageBoxResult.Yes) return;
        try { _db.DeleteSpeechProfile(p.Id); }
        catch (Exception ex) { ShowError(ex.Message, "Delete Profile"); return; }
        _currentProfileId = null;
        LoadProfiles();
    }

    // ── OK ────────────────────────────────────────────────────────────────────

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        // Stop any ongoing speech first to avoid deadlocks.
        _speech.Stop();

        try { PersistActiveProfileFromUi(); }
        catch (Exception ex) { ShowError(ex.Message, "Save Speech Profile"); return; }

        // Switch engine BEFORE setting voice — SetVoice applies to _active,
        // so we need the correct engine active first.
        _db.SetSetting("prefs.speech_engine", _selectedEngine);
        _speech.UseEngine(_selectedEngine);

        if (!string.IsNullOrEmpty(_selectedVoice))
        {
            _db.SetSetting("prefs.voice", _selectedVoice);
            _speech.SetVoice(_selectedVoice);
        }

        int rate = (int)RateSlider.Value;
        int vol  = (int)VolumeSlider.Value;
        _db.SetSetting("prefs.speech_sapi_rate", rate);
        _db.SetSetting("prefs.speech_rate", SapiRateToWpm(rate));
        _db.SetSetting("prefs.speech_volume",    vol);
        _speech.SetSapiRate(rate);
        _speech.SetVolume(vol);
        _speech.SetOutputDevice(_selectedOutputDeviceId);
        _speech.SetPan(PanPercentToInternal(PanSlider.Value));
        _speech.SetEffects(EffectPresetResolver.Resolve(_db, BuildEffectSelectionFromControls()));

        if (ChunkGranCombo.SelectedItem is ComboBoxItem granItem
            && int.TryParse(granItem.Tag?.ToString(), out int gran))
        {
            _db.SetSetting("prefs.speech_chunk_granularity", gran);
            _speech.ChunkGranularity = (ScanMaster.Core.Speech.SpeechChunkGranularity)gran;
        }

        DialogResult = true;
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    private static string BCP47Display(string bcp47)
    {
        try { return new CultureInfo(bcp47).DisplayName; }
        catch { return bcp47; }
    }

    private string PromptText(string prompt, string title, string defaultValue = "")
    {
        var dlg = new InputDialog(prompt, title, defaultValue) { Owner = this };
        return dlg.ShowDialog() == true ? dlg.Value : string.Empty;
    }

    private void ShowError(string msg, string title)
        => MessageBox.Show(msg, title, MessageBoxButton.OK, MessageBoxImage.Error);

    private static void SelectComboByTag(System.Windows.Controls.ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
            if (item.Tag?.ToString() == tag) { combo.SelectedItem = item; return; }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }

    private static int SapiRateToWpm(int sapiRate)
        => (int)((Math.Clamp(sapiRate, -10, 10) + 10) / 20.0 * 350 + 50);

    private static int WpmToSapiRate(int wpm)
    {
        int clamped = Math.Clamp(wpm, 50, 400);
        return Math.Clamp((int)Math.Round((clamped - 50) / 350.0 * 20.0 - 10.0), -10, 10);
    }
}
