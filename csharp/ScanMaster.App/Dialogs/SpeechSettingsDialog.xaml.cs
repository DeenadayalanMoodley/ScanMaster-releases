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

    private string  _selectedVoice = string.Empty;
    private int?    _currentProfileId;

    // All SAPI voices; populated once in BuildVoiceTree
    private List<string> _allVoiceNames = new();

    private static readonly string[] ElementNames =
    {
        "Normal", "Heading 1", "Heading 2", "Heading 3",
        "Heading 4", "Heading 5", "Heading 6",
        "Quote", "Code", "Header", "Footer", "Caption",
    };

    public SpeechSettingsDialog(PreferencesDb db, SpeechManager speech)
    {
        _db     = db;
        _speech = speech;
        InitializeComponent();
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
            LoadProfiles();
        }
        catch (Exception ex) { ShowError($"LoadProfiles: {ex}", "Speech Dialog Error"); return; }

        try
        {
            _selectedVoice = _db.GetSetting("prefs.voice") ?? string.Empty;
            SelectVoiceInTree(_selectedVoice);

            int savedRate = _db.GetSettingInt("prefs.speech_sapi_rate", 0);
            int savedVol  = _db.GetSettingInt("prefs.speech_volume", 100);
            RateSlider.Value    = Math.Clamp(savedRate, -10, 10);
            VolumeSlider.Value  = Math.Clamp(savedVol,   0, 100);
            RateValLabel.Text   = savedRate.ToString();
            VolumeValLabel.Text = savedVol.ToString();
        }
        catch (Exception ex) { ShowError($"Restore settings: {ex}", "Speech Dialog Error"); }
    }

    // ── Voice tree ────────────────────────────────────────────────────────────

    private void BuildVoiceTree()
    {
        VoiceTree.Items.Clear();
        _allVoiceNames.Clear();

        try
        {
            using var synth   = new SpeechSynthesizer();
            var byLang        = new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);

            foreach (var v in synth.GetInstalledVoices())
            {
                if (!v.Enabled) continue;
                var info    = v.VoiceInfo;
                var langKey = info.Culture.Name;
                if (!byLang.ContainsKey(langKey)) byLang[langKey] = new();
                byLang[langKey].Add(info.Name);
                _allVoiceNames.Add(info.Name);
            }

            var engineItem = new TreeViewItem
            {
                Header     = "SAPI5",
                FontWeight = FontWeights.SemiBold,
                IsExpanded = true,
            };

            foreach (var langKey in byLang.Keys.OrderBy(k => k))
            {
                var langItem = new TreeViewItem
                {
                    Header     = BCP47Display(langKey),
                    FontWeight = FontWeights.SemiBold,
                    IsExpanded = true,
                };
                foreach (var name in byLang[langKey])
                {
                    var voiceItem = new TreeViewItem { Header = name, Tag = name };
                    langItem.Items.Add(voiceItem);
                }
                engineItem.Items.Add(langItem);
            }

            if (!byLang.Any())
                engineItem.Items.Add(new TreeViewItem { Header = "(no SAPI5 voices installed)" });

            VoiceTree.Items.Add(engineItem);
        }
        catch (Exception ex)
        {
            VoiceTree.Items.Add(new TreeViewItem
            {
                Header = $"Error loading voices: {ex.Message}",
            });
        }

        // Populate element voice combo (needs _allVoiceNames)
        RefreshElemVoiceCombo();
    }

    private void SelectVoiceInTree(string name)
    {
        if (string.IsNullOrEmpty(name)) return;
        SelectInItem(VoiceTree.Items, name);
    }

    private bool SelectInItem(ItemCollection items, string name)
    {
        foreach (TreeViewItem item in items)
        {
            if (item.Tag is string tag && tag == name)
            {
                item.IsSelected = true;
                return true;
            }
            if (SelectInItem(item.Items, name)) return true;
        }
        return false;
    }

    private void VoiceTree_SelectedItemChanged(object sender,
        RoutedPropertyChangedEventArgs<object> e)
    {
        if (e.NewValue is not TreeViewItem item) return;
        if (item.Tag is not string voiceName)   return;
        _selectedVoice             = voiceName;
        SelectedVoiceLabel.Text    = voiceName;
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

    // ── Voice tab test ────────────────────────────────────────────────────────

    private CancellationTokenSource? _testCts;

    private async void Test_Click(object sender, RoutedEventArgs e)
    {
        // Cancel any previous test still running.
        _testCts?.Cancel();
        _testCts = new CancellationTokenSource();
        var ct    = _testCts.Token;
        var voice = _selectedVoice;
        var rate  = (int)RateSlider.Value;
        var vol   = (int)VolumeSlider.Value;

        var btn = (System.Windows.Controls.Button)sender;
        btn.IsEnabled = false;
        try
        {
            // Use a PRIVATE synthesizer created and consumed entirely on a
            // background thread.  SelectVoice() for neural/OneCore voices can
            // take several seconds on first use; doing it here avoids blocking
            // the UI thread.  This synthesizer is completely independent of the
            // shared SpeechManager used for reading — it is disposed when done.
            await Task.Run(() =>
            {
                ct.ThrowIfCancellationRequested();
                using var synth = new SpeechSynthesizer();
                if (!string.IsNullOrEmpty(voice))
                    try { synth.SelectVoice(voice); } catch { }
                synth.Rate   = Math.Clamp(rate, -10, 10);
                synth.Volume = Math.Clamp(vol, 0, 100);
                // Speak() is synchronous — waits for the sentence to finish, then
                // the Task.Run thread exits and the synthesizer is disposed.
                if (!ct.IsCancellationRequested)
                    synth.Speak("Testing speech output. Hello from ScanMaster.");
            }, ct);
        }
        catch (OperationCanceledException) { /* user cancelled — fine */ }
        catch (Exception ex)
        {
            // Only show error if the window is still open.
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
        foreach (var name in ElementNames)
            ElemCombo.Items.Add(name);
        ElemCombo.SelectedIndex = 0;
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
                (int)ElemRateSlider.Value, (int)ElemVolSlider.Value, (int)ElemPitchSlider.Value);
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
            _selectedVoice = p.Voice;
            SelectVoiceInTree(p.Voice);
            SelectedVoiceLabel.Text = p.Voice;
        }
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
        var profile = new SpeechProfile(0, name, "sapi5", _selectedVoice,
            (int)RateSlider.Value, (int)VolumeSlider.Value, true);
        try
        {
            _db.UpsertSpeechProfile(profile);
            var profiles = _db.GetSpeechProfiles();
            var saved    = profiles.FirstOrDefault(p => p.Name == name);
            if (saved is not null) _currentProfileId = saved.Id;
            LoadProfiles();
            ProfileCombo.SelectedItem = ProfileCombo.Items
                .Cast<SpeechProfile>().FirstOrDefault(p => p.Name == name);
        }
        catch (Exception ex) { ShowError(ex.Message, "Save Profile"); }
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
        if (!string.IsNullOrEmpty(_selectedVoice))
        {
            _db.SetSetting("prefs.voice", _selectedVoice);
            _speech.SetVoice(_selectedVoice);
        }
        int rate = (int)RateSlider.Value;
        int vol  = (int)VolumeSlider.Value;
        _db.SetSetting("prefs.speech_sapi_rate", rate);
        _db.SetSetting("prefs.speech_volume",    vol);
        _speech.SetSapiRate(rate);
        _speech.SetVolume(vol);
        _db.SetSetting("prefs.speech_engine", "sapi5");
        _speech.UseEngine("sapi5");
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
}
