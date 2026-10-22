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
    private PreferencesDb? _prefs;
    private System.Windows.Forms.NumericUpDown? _pagesPerFileSpinner;

    // Priority picker items — display label + the enum value + a screen-reader
    // friendly hint. The Tag string is what we persist under prefs.audio_priority.
    private static readonly (string Label, AudioExportPriority Value, string Hint)[] PriorityChoices =
    {
        ("Very low",        AudioExportPriority.VeryLow,  "Slowest export, lowest CPU and memory. Best when you need the machine to stay responsive."),
        ("Low",             AudioExportPriority.Low,      "Throttled CPU and memory. Slightly slower export; foreground apps stay smooth."),
        ("Normal (default)",AudioExportPriority.Normal,   "Renders multiple blocks in parallel using about half the CPU cores; may compete with other apps."),
        ("High",            AudioExportPriority.High,     "Renders blocks in parallel using all CPU cores. Foreground apps may slow down during synthesis."),
        ("Very high",       AudioExportPriority.VeryHigh, "Fastest export — full parallel rendering plus elevated process priority. The whole machine may become unresponsive until it finishes."),
    };

    public AudioOptionsPanel()
    {
        InitializeComponent();

        // Native WinForms NumericUpDown, same hosting pattern as the native
        // ListViews elsewhere in the app (Controls/NativeListView.cs) —
        // WPF has no built-in spinbox control.
        _pagesPerFileSpinner = new System.Windows.Forms.NumericUpDown
        {
            Minimum         = 1,
            Maximum         = 500,
            Value           = 20,
            Dock            = System.Windows.Forms.DockStyle.Fill,
            AccessibleName  = "Pages per file",
        };
        PagesPerFileHost.Child = _pagesPerFileSpinner;

        // Defensive: in some load orders the radios fire Checked during XAML
        // construction before Initialize() runs — recompute enablement once
        // the visual tree is fully wired so LevelCombo's state is correct.
        Loaded += (_, __) => UpdateEnablement();
    }

    /// <summary>Moves keyboard focus to the Format combo — the natural
    /// starting point of the dialog. Called by AudioExportDialog and
    /// BatchAudioDialog from their Loaded handlers.</summary>
    public void FocusFirst()
    {
        FormatCombo.Focus();
        System.Windows.Input.Keyboard.Focus(FormatCombo);
    }

    public void Initialize(SpeechManager speech, PreferencesDb prefs)
    {
        _prefs = prefs;
        // Formats
        FormatCombo.ItemsSource = Enum.GetValues<AudioFormat>().Cast<AudioFormat>().ToList();
        FormatCombo.SelectedItem = AudioFormat.Mp3;

        // Bitrates — covers the full range users typically expect:
        // 32 kbps for voice-only AM-radio quality at the low end, up to
        // 384 kbps for archival podcast quality.
        BitrateCombo.ItemsSource = new[]
        {
            "32k", "64k", "96k", "128k", "160k", "192k", "224k", "256k", "320k", "384k"
        };
        BitrateCombo.SelectedItem = "128k";

        // Seed Rate field from the user's current SAPI rate so the export
        // matches what they hear at the editor caret by default.
        RateBox.Text = Math.Clamp(prefs.GetSettingInt("prefs.speech_rate", 0), -10, 10).ToString();
        VolumeBox.Text = Math.Clamp(prefs.GetSettingInt("prefs.speech_volume", 100), 0, 100).ToString();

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

        // Priority picker: populate from the static table so display text and
        // hint stay in sync. Persisted as the enum NAME (e.g. "Low") under
        // prefs.audio_priority — falls back to Normal for unknown or absent values.
        PriorityCombo.Items.Clear();
        foreach (var (label, value, _) in PriorityChoices)
            PriorityCombo.Items.Add(new ComboBoxItem { Content = label, Tag = value });
        var saved = prefs.GetSetting("prefs.audio_priority");
        var initial = AudioExportPriority.Normal;
        if (saved is not null && Enum.TryParse<AudioExportPriority>(saved, out var parsed))
            initial = parsed;
        for (int i = 0; i < PriorityCombo.Items.Count; i++)
        {
            if (PriorityCombo.Items[i] is ComboBoxItem cbi && (AudioExportPriority)cbi.Tag == initial)
            {
                PriorityCombo.SelectedIndex = i;
                break;
            }
        }
        if (PriorityCombo.SelectedIndex < 0) PriorityCombo.SelectedIndex = 2; // Normal
        UpdatePriorityHint();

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
        SplitPages.IsChecked    == true ? AudioSplitMode.SeparateFilesByPageCount :
                                          AudioSplitMode.SingleFileWithChapters;

    public AudioExportPriority SelectedPriority =>
        (PriorityCombo.SelectedItem as ComboBoxItem)?.Tag is AudioExportPriority p
            ? p : AudioExportPriority.Normal;

    /// <summary>Builds the options object (without output path — the caller fills it in).</summary>
    public AudioExportOptions BuildOptions()
    {
        int level  = LevelCombo.SelectedItem is int l ? l : 1;
        // Rate is SAPI scale (-10..+10) end-to-end as of v2.15.11. Old WPM
        // values typed by a user (e.g. 200) get clamped to 10 — close enough
        // to the previous maximum to be obviously wrong if it sneaks in.
        int rate   = int.TryParse(RateBox.Text, out var r) ? Math.Clamp(r, -10, 10) : 0;
        int volume = int.TryParse(VolumeBox.Text, out var v) ? Math.Clamp(v, 0, 100) : 100;

        int pagesPerFile = (int)(_pagesPerFileSpinner?.Value ?? 20);

        return new AudioExportOptions
        {
            Format             = SelectedFormat,
            SplitMode          = SplitMode,
            HeadingLevel       = level,
            PagesPerFile       = pagesPerFile,
            UsePerStyleProfile = UsePerStyle,
            Engine             = NormalizeEngine(EngineCombo.SelectedItem as string ?? "SAPI5"),
            Voice              = VoiceCombo.SelectedItem as string,
            Rate               = rate,
            Volume             = volume,
            Bitrate            = BitrateCombo.SelectedItem as string ?? "128k",
            Priority           = SelectedPriority,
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

    private void PriorityCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        UpdatePriorityHint();
        // Persist immediately so the user's choice is remembered even if they
        // cancel the dialog without clicking OK.
        if (_prefs is not null)
            _prefs.SetSetting("prefs.audio_priority", SelectedPriority.ToString());
    }

    private void UpdatePriorityHint()
    {
        if (PriorityHint is null) return;
        var current = SelectedPriority;
        foreach (var (_, value, hint) in PriorityChoices)
        {
            if (value == current) { PriorityHint.Text = hint; return; }
        }
        PriorityHint.Text = string.Empty;
    }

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

        // LevelRow / PagesRow visibility computed here rather than via XAML
        // binding — with four split-mode radios, "visible unless X" can't
        // express "visible only for these two of four modes."
        if (LevelRow != null)
            LevelRow.Visibility = SplitSeparate.IsChecked == true || SplitChapters.IsChecked == true
                ? Visibility.Visible : Visibility.Collapsed;
        if (PagesRow != null)
            PagesRow.Visibility = SplitPages.IsChecked == true ? Visibility.Visible : Visibility.Collapsed;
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
        "kokoro"     => "kokoro",
        "piper"      => "piper",
        _            => "sapi5",
    };
}
