using System.Collections.ObjectModel;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public class StyleSpeechProfile
{
    public string StyleName  { get; set; } = string.Empty;
    public string VoiceName  { get; set; } = string.Empty;
    public int    Rate       { get; set; } = 200;
    public int    Volume     { get; set; } = 100;
}

public class PronEntry
{
    public string Word        { get; set; } = string.Empty;
    public string Replacement { get; set; } = string.Empty;
}

public partial class SpeechSettingsDialog : Window
{
    private readonly PreferencesDb   _db;
    private readonly SpeechManager   _speech;
    private readonly ObservableCollection<StyleSpeechProfile> _profiles = new();
    private readonly ObservableCollection<PronEntry>          _pron     = new();

    public SpeechSettingsDialog(PreferencesDb db, SpeechManager speech)
    {
        _db     = db;
        _speech = speech;
        InitializeComponent();
        Loaded += OnLoaded;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        // Populate voices
        foreach (var v in _speech.GetVoices())
            VoiceCombo.Items.Add(new ComboBoxItem { Content = v.Name, Tag = v.Name });

        var savedEngine = _db.GetSetting("prefs.speech_engine") ?? "sapi5";
        SelectComboByTag(EngineCombo, savedEngine);

        var savedVoice = _db.GetSetting("prefs.voice") ?? string.Empty;
        SelectComboByContent(VoiceCombo, savedVoice);

        RateSlider.Value   = _db.GetSettingInt("prefs.speech_rate",   200);
        VolumeSlider.Value = _db.GetSettingInt("prefs.speech_volume", 100);

        ProfileGrid.ItemsSource = _profiles;
        PronGrid.ItemsSource    = _pron;
    }

    private void RateSlider_Changed(object sender, RoutedPropertyChangedEventArgs<double> e)
        => RateLabel.Text = $"{(int)e.NewValue} wpm";

    private async void Test_Click(object sender, RoutedEventArgs e)
    {
        _speech.SetRate((int)RateSlider.Value);
        _speech.SetVolume((int)VolumeSlider.Value);
        await _speech.SpeakAsync("This is a test of the ScanMaster speech engine.");
    }

    private void AddPron_Click(object sender, RoutedEventArgs e)
        => _pron.Add(new PronEntry());

    private void DelPron_Click(object sender, RoutedEventArgs e)
    {
        if (PronGrid.SelectedItem is PronEntry pe) _pron.Remove(pe);
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        var engine = GetComboTag(EngineCombo) ?? "sapi5";
        _db.SetSetting("prefs.speech_engine", engine);
        _speech.UseEngine(engine);

        var voice = (VoiceCombo.SelectedItem as ComboBoxItem)?.Content as string ?? string.Empty;
        if (!string.IsNullOrEmpty(voice))
        {
            _db.SetSetting("prefs.voice", voice);
            _speech.SetVoice(voice);
        }

        var rate = (int)RateSlider.Value;
        _db.SetSetting("prefs.speech_rate", rate);
        _speech.SetRate(rate);

        var vol = (int)VolumeSlider.Value;
        _db.SetSetting("prefs.speech_volume", vol);
        _speech.SetVolume(vol);

        // Save pronunciation entries
        SavePronunciation();

        DialogResult = true;
    }

    private void SavePronunciation()
    {
        // Store in DB as "pron.<word>" settings (simple key-value approach)
        // A dedicated pronunciation_dict table would be cleaner — use it if available
        foreach (var entry in _pron)
        {
            if (string.IsNullOrWhiteSpace(entry.Word)) continue;
            _db.SetSetting($"pron.{entry.Word.ToLowerInvariant()}", entry.Replacement);
        }
    }

    private static void SelectComboByTag(ComboBox cb, string tag)
    {
        foreach (ComboBoxItem item in cb.Items)
            if (item.Tag as string == tag) { cb.SelectedItem = item; return; }
        if (cb.Items.Count > 0) cb.SelectedIndex = 0;
    }

    private static void SelectComboByContent(ComboBox cb, string content)
    {
        foreach (ComboBoxItem item in cb.Items)
            if (item.Content as string == content) { cb.SelectedItem = item; return; }
        if (cb.Items.Count > 0) cb.SelectedIndex = 0;
    }

    private static string? GetComboTag(ComboBox cb)
        => (cb.SelectedItem as ComboBoxItem)?.Tag as string;
}
