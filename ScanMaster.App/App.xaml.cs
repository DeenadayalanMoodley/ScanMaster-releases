using System;
using System.IO;
using System.Threading.Tasks;
using System.Windows;
using Sdcb.PaddleOCR.Models.Online;
using ScanMaster.App.Dialogs;
using ScanMaster.Core;
using ScanMaster.Core.Logging;

namespace ScanMaster.App;

public partial class App : Application
{
    private Dialogs.SplashScreen? _splash;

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

        // Point Sdcb.PaddleOCR model downloads to tools\paddleocr\models\ (in the tools folder)
        Directory.CreateDirectory(AppPaths.PaddleModelCacheDirectory);
        Settings.GlobalModelDirectory = AppPaths.PaddleModelCacheDirectory;

        // Start logger first — rotates scanmaster.log → scanmaster.old
        // Use UserDataDirectory so installed mode (Program Files) can still write.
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
