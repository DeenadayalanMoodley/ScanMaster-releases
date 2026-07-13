using System;
using System.IO;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Input;
using Sdcb.PaddleOCR.Models.Online;
using ScanMaster.App.Dialogs;
using ScanMaster.Core;
using ScanMaster.Core.Logging;

namespace ScanMaster.App;

public partial class App : Application
{
    private Dialogs.SplashScreen? _splash;

    /// <summary>Global class handler installed on TextBoxBase (which covers
    /// both TextBox and RichTextBox) that raises a UIA "space" notification
    /// whenever the spacebar is pressed with no modifiers in a writable
    /// editbox. Fixes a long-standing report that NVDA never announces the
    /// spacebar in ScanMaster — WPF's TextBox consumes the character before
    /// PreviewTextInput reaches user handlers, so per-control text-input hooks
    /// were unreliable. Class-handled KeyDown fires for every TextBoxBase
    /// instance, so one registration covers editor + every dialog editbox.</summary>
    private static void TextBoxBase_KeyDown_AnnounceSpace(object sender, KeyEventArgs e)
    {
        if (e.Key != Key.Space) return;
        // Ctrl+Space / Alt+Space etc. are chords, not typing.
        if ((Keyboard.Modifiers & (ModifierKeys.Control | ModifierKeys.Alt | ModifierKeys.Windows)) != 0)
            return;
        if (sender is not System.Windows.Controls.Primitives.TextBoxBase tb) return;
        if (tb.IsReadOnly) return;
        try
        {
            var peer = UIElementAutomationPeer.FromElement(tb)
                    ?? UIElementAutomationPeer.CreatePeerForElement(tb);
            peer?.RaiseNotificationEvent(
                AutomationNotificationKind.Other,
                AutomationNotificationProcessing.MostRecent,
                "space",
                "editor.space");
        }
        catch
        {
            // RaiseNotificationEvent throws on Windows < 10 1809 — swallow.
        }
    }

    /// <summary>Global RadioButton handler — checks the radio when
    /// keyboard focus lands on it. Matches native Windows radio-group
    /// behaviour where arrow keys move both focus *and* selection. Wired
    /// in App.xaml via a Style EventSetter so it applies app-wide
    /// without per-dialog plumbing.</summary>
    private void RadioButton_GotKeyboardFocus(object sender, System.Windows.Input.KeyboardFocusChangedEventArgs e)
    {
        if (sender is System.Windows.Controls.RadioButton rb && rb.IsChecked != true)
            rb.IsChecked = true;
    }

    protected override void OnStartup(StartupEventArgs e)
    {
        // Prevent WPF from shutting down before the main window is shown
        // (the splash + Dispatcher.InvokeAsync path means no window exists yet).
        ShutdownMode = ShutdownMode.OnExplicitShutdown;

        base.OnStartup(e);

        // Global "space typed" UIA notification for every TextBox / RichTextBox
        // in the app. See handler for rationale.
        EventManager.RegisterClassHandler(
            typeof(System.Windows.Controls.Primitives.TextBoxBase),
            UIElement.KeyDownEvent,
            new KeyEventHandler(TextBoxBase_KeyDown_AnnounceSpace));

        // Point Sdcb.PaddleOCR model downloads to tools\paddleocr\models\ (in the tools folder)
        Directory.CreateDirectory(AppPaths.PaddleModelCacheDirectory);
        Settings.GlobalModelDirectory = AppPaths.PaddleModelCacheDirectory;

        // Start logger first — rotates scanmaster.log → scanmaster.old
        // Use UserDataDirectory so installed mode (Program Files) can still write.
        // Bootstrap at Debug verbosity for this brief window before
        // MainWindow's _prefs field exists and the user's saved log level
        // (prefs.log_level) can be read — MainWindow's constructor applies
        // the real preference immediately after (see ApplyLogLevelFromPrefs).
        AppLogger.Initialize(AppPaths.UserDataDirectory);
        AppLogger.MinLevel = ScanMaster.Core.Logging.AppLogger.Level.Debug;

        // Catch any unhandled exceptions and log them before the app dies.
        DispatcherUnhandledException += (_, ex) =>
        {
            AppLogger.Error("App", ex.Exception, "Unhandled dispatcher exception");
            ex.Handled = false; // let WPF still show the default dialog
        };
        AppDomain.CurrentDomain.UnhandledException += (_, ex) =>
        {
            if (ex.ExceptionObject is Exception exception)
                AppLogger.Error("App", exception, "Unhandled AppDomain exception (IsTerminating={0})", ex.IsTerminating);
        };

        AppLogger.Info("App", "ScanMaster version  {0}",
            System.Reflection.Assembly.GetExecutingAssembly().GetName().Version?.ToString() ?? "unknown");
        AppLogger.Info("App", "Base directory: {0}", AppContext.BaseDirectory);
        AppLogger.Info("App", "OS: {0}", Environment.OSVersion);

        // Show splash while loading
        _splash = new Dialogs.SplashScreen();
        _splash.Show();
        _splash.SetStatus("Initialising…", 10);

        // Defer main window creation to after splash is visible
        Dispatcher.InvokeAsync(async () =>
        {
            try
            {
                _splash.SetStatus("Loading preferences…", 30);
                await Task.Delay(80);   // let splash render

                _splash.SetStatus("Loading styles…", 60);
                await Task.Delay(80);

                _splash.SetStatus("Opening main window…", 90);
                AppLogger.Info("App", "Creating main window");
                var main = new MainWindow();
                MainWindow = main;

                _splash.SetStatus("Ready.", 100);
                await Task.Delay(200);

                _splash.Close();
                main.Show();
                main.Activate();

                // Real fix for an NVDA-sweep bug: MainWindow's constructor
                // opens the initial blank document (NewDocument -> AddTab)
                // and tries to focus its editor before this window has ever
                // been Show()n -- WPF's Focus() silently no-ops without a
                // PresentationSource, so that first focus attempt never
                // actually landed anywhere, and focus was observed (via
                // Accessibility Insights) still pointing at the just-closed
                // splash screen window. Re-assert focus here, now that
                // Show()/Activate() have genuinely happened -- once
                // synchronously, and once more deferred a dispatcher cycle
                // as a safety net in case real OS-level focus transfer from
                // the just-closed splash window hasn't fully settled by the
                // time Activate() returns.
                main.FocusActiveEditor();
                main.Dispatcher.BeginInvoke(new Action(main.FocusActiveEditor),
                    System.Windows.Threading.DispatcherPriority.Input);

                ShutdownMode = ShutdownMode.OnMainWindowClose;
                AppLogger.Info("App", "Startup complete");

                // Background update check (once per 24h). Never blocks startup.
                _ = Task.Run(async () =>
                {
                    try
                    {
                        var info = await ScanMaster.Core.Updates.UpdateChecker
                            .CheckAsync(main.PreferencesDb, force: false)
                            .ConfigureAwait(false);
                        if (info is null) return;

                        // Belt-and-braces: the checker already filters out
                        // "release version <= current" but we compare one more
                        // time at the display site so a version-parse quirk
                        // (e.g. a Version comparison that treats "2.15.36" and
                        // "2.15.36.0" differently) can't surface an update
                        // dialog for a release the user is already running.
                        var current = System.Reflection.Assembly.GetEntryAssembly()?.GetName().Version
                                   ?? System.Reflection.Assembly.GetExecutingAssembly().GetName().Version
                                   ?? new Version(0, 0);
                        var release = info.Version;
                        var currentNormalised = new Version(current.Major, current.Minor,
                            Math.Max(current.Build, 0), Math.Max(current.Revision, 0));
                        var releaseNormalised = new Version(release.Major, release.Minor,
                            Math.Max(release.Build, 0), Math.Max(release.Revision, 0));
                        if (releaseNormalised <= currentNormalised)
                        {
                            AppLogger.Info("App",
                                "Update check returned {0} but current is {1} — suppressing dialog.",
                                release, current);
                            return;
                        }

                        await Dispatcher.BeginInvoke(new Action(() =>
                        {
                            var dlg = new Dialogs.UpdateDialog(main.PreferencesDb, info) { Owner = main };
                            dlg.Show();
                        }));
                    }
                    catch (Exception ux)
                    {
                        AppLogger.Warn("App", "Background update check failed: {0}", ux.Message);
                    }
                });
            }
            catch (Exception ex)
            {
                AppLogger.Error("App", ex, "Startup failed");
                _splash?.Close();
                MessageBox.Show(
                    $"Startup error — see scanmaster.log for details.\n\n{ex.Message}",
                    "ScanMaster", MessageBoxButton.OK, MessageBoxImage.Error);
                AppLogger.Shutdown();
                Shutdown(1);
            }
        });
    }

    protected override void OnExit(ExitEventArgs e)
    {
        // Safety net: defensively reset process priority to Normal on shutdown
        // so that if any code path left it stuck at Idle / High (a crashed
        // audio export that skipped its ProcessPriorityScope.Dispose, an
        // abandoned dialog, etc.), the OS won't carry that priority into any
        // post-shutdown child processes (like the auto-updater helper exe).
        ScanMaster.Core.Audio.ProcessPriorityScope.ForceNormal();
        base.OnExit(e);
    }
}
