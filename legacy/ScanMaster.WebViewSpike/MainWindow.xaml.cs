using System;
using System.IO;
using System.Text.Json;
using System.Windows;
using Microsoft.Web.WebView2.Core;

namespace ScanMaster.WebViewSpike;

public partial class MainWindow : Window
{
    // A fake origin (not a real network host) that WebView2 serves the local
    // web\ folder under, via SetVirtualHostNameToFolderMapping. This is the
    // documented way to load real ES modules (import maps, bare specifiers)
    // in WebView2 without hitting the file:// origin's module-loading
    // restrictions, and it's also what a real ScanMaster/WebView2 editor
    // integration would use in production (fully offline, no CDN, no local
    // HTTP server process).
    private const string VirtualHost = "spike.local";

    public MainWindow()
    {
        InitializeComponent();
        Loaded += async (_, _) => await InitializeAsync();
    }

    private async System.Threading.Tasks.Task InitializeAsync()
    {
        var webFolder = Path.Combine(AppContext.BaseDirectory, "web");
        var userDataFolder = Path.Combine(Path.GetTempPath(), "ScanMasterWebViewSpike");

        var env = await CoreWebView2Environment.CreateAsync(userDataFolder: userDataFolder);
        await Browser.EnsureCoreWebView2Async(env);
        Browser.CoreWebView2.SetVirtualHostNameToFolderMapping(
            VirtualHost, webFolder, CoreWebView2HostResourceAccessKind.Allow);

        NavigateToCurrentEditor();
    }

    private void EditorRadio_Checked(object sender, RoutedEventArgs e)
    {
        // IsChecked="True" in XAML fires this Checked event DURING
        // InitializeComponent, before the WebView2 field below it in the
        // markup has even been assigned yet -- Browser itself (not just
        // Browser.CoreWebView2) can be null here.
        if (Browser?.CoreWebView2 is null) return;
        NavigateToCurrentEditor();
    }

    private void NavigateToCurrentEditor()
    {
        var page = "prosemirror-test.html";
        if (LexicalRadio.IsChecked == true) page = "lexical-test.html";
        else if (ProseMirrorRadio.IsChecked == true) page = "prosemirror-test.html";
        else if (Phase12SchemaRadio.IsChecked == true) page = "phase12-schema-test.html";
        else if (Phase12SayAllRadio.IsChecked == true) page = "phase12-sayall-test.html";
        else if (Phase12HeaderFooterRadio.IsChecked == true) page = "phase12-headerfooter-test.html";
        else if (Phase12UiaProbeRadio.IsChecked == true) page = "phase12-uia-probe.html";

        Browser.CoreWebView2.Navigate($"https://{VirtualHost}/{page}");
        StatusText.Text = $"Loaded {page}.";
    }

    private async void RunPerfButton_Click(object sender, RoutedEventArgs e)
    {
        if (Browser.CoreWebView2 is null) return;
        StatusText.Text = "Running Gate C performance test (150,000 blocks) -- this may take several seconds...";
        string json = await Browser.CoreWebView2.ExecuteScriptAsync("window.runLoadTiming(150000)");
        if (double.TryParse(json, out var ms))
            StatusText.Text = $"Gate C: loaded 150,000 blocks in {ms:N0} ms (RichEdit baseline: ~2,700 ms).";
        else
            StatusText.Text = $"Gate C result (raw): {json}";
    }

    private async void DumpHtmlButton_Click(object sender, RoutedEventArgs e)
    {
        if (Browser.CoreWebView2 is null) return;
        string json = await Browser.CoreWebView2.ExecuteScriptAsync("window.getHtmlOutput()");
        string html = JsonSerializer.Deserialize<string>(json) ?? "(null)";

        var outPath = Path.Combine(Path.GetTempPath(), "scanmaster-webview-spike-html-dump.html");
        File.WriteAllText(outPath, html);
        StatusText.Text = $"Exported HTML written to {outPath} ({html.Length:N0} chars).";
    }
}
