using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public partial class PreferencesDialog : Window
{
    private readonly PreferencesDb _db;
    private readonly SpeechManager _speech;

    public PreferencesDialog(PreferencesDb db, SpeechManager speech)
    {
        _db     = db;
        _speech = speech;
        InitializeComponent();
        LoadSettings();
        PopulateVoices();
        RateSlider.ValueChanged += (_, e) => RateLabel.Text = $"{(int)e.NewValue} wpm";
    }

    // -----------------------------------------------------------------
    // Load / Save
    // -----------------------------------------------------------------

    private void LoadSettings()
    {
        ZoomBox.Text     = _db.GetSettingInt("prefs.default_zoom", 100).ToString();
        LinesBox.Text    = _db.GetSettingInt("prefs.lines_per_page", 50).ToString();
        AutosaveCheck.IsChecked = _db.GetSettingBool("prefs.autosave", false);
        SpellCheck.IsChecked    = _db.GetSettingBool("prefs.spell_check", false);

        var engine = _db.GetSetting("prefs.speech_engine") ?? "sapi5";
        SelectComboByTag(EngineCombo, engine);

        var voiceName = _db.GetSetting("prefs.voice") ?? string.Empty;
        // VoiceCombo populated in PopulateVoices

        var rate = _db.GetSettingInt("prefs.speech_rate", 200);
        RateSlider.Value = rate;

        var volume = _db.GetSettingInt("prefs.speech_volume", 100);
        VolumeSlider.Value = volume;

        var ocrEngine = _db.GetSetting("prefs.ocr_engine") ?? "windows";
        SelectComboByTag(OcrEngineCombo, ocrEngine);

        OcrLangBox.Text = _db.GetSetting("prefs.ocr_lang") ?? "en";

        var dpi = _db.GetSettingInt("prefs.scan_dpi", 300).ToString();
        SelectComboByTag(DpiBox, dpi);
    }

    private void SaveSettings()
    {
        if (int.TryParse(ZoomBox.Text, out var zoom) && zoom is >= 25 and <= 400)
            _db.SetSetting("prefs.default_zoom", zoom);

        if (int.TryParse(LinesBox.Text, out var lines) && lines > 0)
            _db.SetSetting("prefs.lines_per_page", lines);

        _db.SetSetting("prefs.autosave",     AutosaveCheck.IsChecked == true);
        _db.SetSetting("prefs.spell_check",  SpellCheck.IsChecked    == true);

        var engine = GetComboTag(EngineCombo) ?? "sapi5";
        _db.SetSetting("prefs.speech_engine", engine);

        if (VoiceCombo.SelectedItem is ComboBoxItem vi && vi.Content is string vn)
        {
            _db.SetSetting("prefs.voice", vn);
            _speech.SetVoice(vn);
        }

        var rate = (int)RateSlider.Value;
        _db.SetSetting("prefs.speech_rate", rate);
        _speech.SetRate(rate);

        var volume = (int)VolumeSlider.Value;
        _db.SetSetting("prefs.speech_volume", volume);
        _speech.SetVolume(volume);

        var ocrEngine = GetComboTag(OcrEngineCombo) ?? "windows";
        _db.SetSetting("prefs.ocr_engine", ocrEngine);

        _db.SetSetting("prefs.ocr_lang", OcrLangBox.Text.Trim());

        var dpiTag = GetComboTag(DpiBox);
        if (int.TryParse(dpiTag, out var dpi))
            _db.SetSetting("prefs.scan_dpi", dpi);
    }

    // -----------------------------------------------------------------
    // Voices
    // -----------------------------------------------------------------

    private void PopulateVoices()
    {
        var savedVoice = _db.GetSetting("prefs.voice") ?? string.Empty;
        VoiceCombo.Items.Clear();

        foreach (var v in _speech.GetVoices())
        {
            var item = new ComboBoxItem
            {
                Content = v.Name,
                ToolTip = $"{v.Language} — {v.Engine}",
            };
            VoiceCombo.Items.Add(item);
            if (v.Name == savedVoice)
                VoiceCombo.SelectedItem = item;
        }
        if (VoiceCombo.SelectedItem is null && VoiceCombo.Items.Count > 0)
            VoiceCombo.SelectedIndex = 0;
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static void SelectComboByTag(ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
            if (item.Tag as string == tag)
            { combo.SelectedItem = item; return; }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }

    private static string? GetComboTag(ComboBox combo)
        => (combo.SelectedItem as ComboBoxItem)?.Tag as string;

    // -----------------------------------------------------------------
    // OK / Cancel
    // -----------------------------------------------------------------

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        SaveSettings();
        DialogResult = true;
    }
}
