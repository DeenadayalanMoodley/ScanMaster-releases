using System;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.App.Dialogs;

namespace ScanMaster.App;

public partial class App : Application
{
    private Dialogs.SplashScreen? _splash;

    private void App_OnStartup(object sender, StartupEventArgs e) => OnStartup(e);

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
                MessageBox.Show($"Startup error:\n{ex.Message}", "ScanMaster",
                    MessageBoxButton.OK, MessageBoxImage.Error);
                Shutdown(1);
            }
        });
    }
}
