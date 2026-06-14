using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Audio;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

/// <summary>Reusable panel of audio-export options shared by the single-document
/// and batch export dialogs.</summary>
public partial class AudioOptionsPanel : UserControl
{
    private List<VoiceInfo> _voices = new();
    private SpeechProfile? _activeProfile;

    public AudioOptionsPanel()
    {
        InitializeComponent();
    }

    public void Initialize(SpeechManager speech, PreferencesDb prefs)
    {
        // Formats
        FormatCombo.ItemsSource = Enum.GetValues<AudioFormat>().Cast<AudioFormat>().ToList();
        FormatCombo.SelectedItem = AudioFormat.Mp3;

        // Bitrates
        BitrateCombo.ItemsSource = new[] { "64k", "96k", "128k", "192k", "256k", "320k" };
        BitrateCombo.SelectedItem = "128k";

        // Heading levels
        LevelCombo.ItemsSource = Enumerable.Range(1, 6).ToList();
        LevelCombo.SelectedItem = 1;

        // Voices grouped by engine
        try { _voices = speech.GetVoices().ToList(); } catch { _voices = new(); }
        var engines = _voices.Select(v => v.Engine)
                             .Distinct(StringComparer.OrdinalIgnoreCase)
                             .Where(e => AudioRendererFactory.IsAvailable(NormalizeEngine(e)))
                             .ToList();
        if (engines.Count == 0) engines.Add("SAPI5");
        EngineCombo.ItemsSource = engines;
        EngineCombo.SelectedIndex = 0;

        // Per-style profile
        _activeProfile = prefs.GetActiveSpeechProfile();
        if (_activeProfile is null)
        {
            PerStyleCheck.IsEnabled = false;
            PerStyleCheck.Content = "Use active per-style speech profile (none configured)";
        }
        else
        {
            PerStyleCheck.Content = $"Use active per-style speech profile (\"{_activeProfile.Name}\")";
        }

        UpdateEnablement();
        UpdateFfmpegWarning();
    }

    // ── Selection state ─────────────────────────────────────────────────────────

    public AudioFormat SelectedFormat =>
        FormatCombo.SelectedItem is AudioFormat f ? f : AudioFormat.Mp3;

    public bool UsePerStyle => PerStyleCheck.IsChecked == true;

    public AudioSplitMode SplitMode =>
        SplitSeparate.IsChecked == true ? AudioSplitMode.SeparateFilesByHeading :
        SplitSingle.IsChecked   == true ? AudioSplitMode.SingleFile :
                                          AudioSplitMode.SingleFileWithChapters;

    /// <summary>Builds the options object (without output path — the caller fills it in).</summary>
    public AudioExportOptions BuildOptions()
    {
        int level  = LevelCombo.SelectedItem is int l ? l : 1;
        int rate   = int.TryParse(RateBox.Text, out var r) ? Math.Clamp(r, 50, 600) : 200;
        int volume = int.TryParse(VolumeBox.Text, out var v) ? Math.Clamp(v, 0, 100) : 100;

        return new AudioExportOptions
        {
            Format             = SelectedFormat,
            SplitMode          = SplitMode,
            HeadingLevel       = level,
            UsePerStyleProfile = UsePerStyle,
            Engine             = NormalizeEngine(EngineCombo.SelectedItem as string ?? "SAPI5"),
            Voice              = VoiceCombo.SelectedItem as string,
            RateWpm            = rate,
            Volume             = volume,
            Bitrate            = BitrateCombo.SelectedItem as string ?? "128k",
        };
    }

    /// <summary>Validates that the selection can actually run. Returns null when OK,
    /// otherwise an error message.</summary>
    public string? Validate()
    {
        if (AudioFormatInfo.NeedsFfmpeg(SelectedFormat) && !FfmpegLocator.IsAvailable)
            return "This format requires ffmpeg, which was not found. Choose WAV, or add "
                 + "ffmpeg.exe to the app's ffmpeg\\ folder or the system PATH.";
        if (UsePerStyle && _activeProfile is null)
            return "No active per-style speech profile is configured.";
        return null;
    }

    // ── Event handlers ──────────────────────────────────────────────────────────

    private void FormatCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        // Bitrate only matters for lossy formats.
        bool lossy = SelectedFormat is AudioFormat.Mp3 or AudioFormat.M4a or AudioFormat.M4b or AudioFormat.Ogg;
        if (BitrateCombo != null) BitrateCombo.IsEnabled = lossy;
        UpdateFfmpegWarning();
    }

    private void Split_Changed(object sender, RoutedEventArgs e) => UpdateEnablement();

    private void PerStyle_Changed(object sender, RoutedEventArgs e) => UpdateEnablement();

    private void EngineCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        var engine = EngineCombo.SelectedItem as string;
        var voices = _voices.Where(v => string.Equals(v.Engine, engine, StringComparison.OrdinalIgnoreCase))
                            .Select(v => v.Name).ToList();
        VoiceCombo.ItemsSource = voices;
        if (voices.Count > 0) VoiceCombo.SelectedIndex = 0;
    }

    private void UpdateEnablement()
    {
        if (SingleVoiceGrid == null) return;
        SingleVoiceGrid.IsEnabled = PerStyleCheck.IsChecked != true;
        // Heading level only applies when there are chapters/splits.
        LevelCombo.IsEnabled = SplitSingle.IsChecked != true;
    }

    private void UpdateFfmpegWarning()
    {
        if (FfmpegWarning == null) return;
        bool needsFfmpeg = AudioFormatInfo.NeedsFfmpeg(SelectedFormat);
        if (needsFfmpeg && !FfmpegLocator.IsAvailable)
        {
            FfmpegWarning.Text = "ffmpeg was not found — only WAV export will work until it is "
                               + "bundled (ffmpeg\\ffmpeg.exe) or installed on PATH.";
            FfmpegWarning.Visibility = Visibility.Visible;
        }
        else
        {
            FfmpegWarning.Visibility = Visibility.Collapsed;
        }
    }

    private static string NormalizeEngine(string engine) => engine?.ToLowerInvariant() switch
    {
        "winrt"      => "winrt",
        "supertonic" => "supertonic",
        _            => "sapi5",
    };
}
