using System.Windows;
using ScanMaster.Core.Audio;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

/// <summary>Collects audio-export options for the current document.
/// The caller reads <see cref="Result"/> and chooses the output location.</summary>
public partial class AudioExportDialog : Window
{
    public AudioExportOptions? Result { get; private set; }

    public AudioExportDialog(SpeechManager speech, PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "audio_export");
        Options.Initialize(speech, prefs);
        // Land keyboard focus on Format combo so the user can immediately
        // pick a format without tabbing. Dispatched at Input priority so
        // the focus survives WPF's window-activation pass (the same
        // v2.15.5 pattern used by Help/Dictionary/Update dialogs).
        Loaded += (_, __) => Dispatcher.BeginInvoke(
            new System.Action(() => Options.FocusFirst()),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        var error = Options.Validate();
        if (error is not null)
        {
            MessageBox.Show(this, error, "Audio Export",
                MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }
        Result = Options.BuildOptions();
        DialogResult = true;
    }
}
