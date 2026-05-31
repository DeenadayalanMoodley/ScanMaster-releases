using System;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.App.Dialogs;

namespace ScanMaster.App;

public partial class App : Application
{
    private Dialogs.SplashScreen? _splash;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);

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
                var main = new MainWindow();
                MainWindow = main;

                _splash.SetStatus("Ready.", 100);
                await Task.Delay(200);

                _splash.Close();
                main.Show();
                main.Activate();
            }
            catch (Exception ex)
            {
                _splash?.Close();
                // Build full exception chain for diagnosis
                var sb = new System.Text.StringBuilder();
                var e2 = ex;
                while (e2 is not null)
                {
                    sb.AppendLine(e2.GetType().Name + ": " + e2.Message);
                    e2 = e2.InnerException;
                    if (e2 is not null) sb.AppendLine("  Caused by:");
                }
                var logPath = System.IO.Path.Combine(AppContext.BaseDirectory, "startup_error.log");
                System.IO.File.WriteAllText(logPath, sb.ToString() + "\n\n" + ex.ToString());
                MessageBox.Show($"Startup error — see startup_error.log for details.\n\n{sb}",
                    "ScanMaster", MessageBoxButton.OK, MessageBoxImage.Error);
                Shutdown(1);
            }
        });
    }
}
