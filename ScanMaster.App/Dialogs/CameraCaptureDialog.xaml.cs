// Camera Capture — uses Windows MediaCapture (WinRT) to capture images from webcams.
// Falls back to a file picker if no camera is available or on error.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Media.Imaging;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class CameraCaptureDialog : Window
{
    private Windows.Media.Capture.MediaCapture? _capture;
    private Windows.Media.Capture.LowLagPhotoCapture? _photoCapture;
    private byte[]? _capturedImageBytes;
    private bool _previewing;
    private readonly PreferencesDb? _prefs;
    private readonly OcrProofreader? _proofreader;

    /// <summary>The captured image bytes (JPEG), or null if cancelled.</summary>
    public byte[]? CapturedImage => _capturedImageBytes;

    /// <summary>OCR text (post-proofread when enabled). Null when OCR was off.</summary>
    public string? OcrText { get; private set; }

    /// <summary>OCR Markdown (cloud engines + layout-preserve). Null otherwise.</summary>
    public string? OcrMarkdown { get; private set; }

    /// <summary>AI-generated alt-text for the captured frame (Describe-images on).</summary>
    public string? WholeImageAlt { get; private set; }

    public CameraCaptureDialog(PreferencesDb? prefs = null, OcrProofreader? proofreader = null)
    {
        _prefs       = prefs;
        _proofreader = proofreader;
        InitializeComponent();
        Loaded += async (_, _) =>
        {
            ApplyAiDefaults();
            await EnumerateCamerasAsync();
        };
    }

    private void ApplyAiDefaults()
    {
        if (_prefs is null) return;
        bool aiOn = _prefs.GetSettingBool("prefs.ai_enabled", false);
        AiProofreadCheck.IsChecked = aiOn && _prefs.GetSettingBool("prefs.ai_proofread_ocr_default", false);
        AiLayoutCheck.IsChecked    = aiOn && _prefs.GetSettingBool("prefs.ai_preserve_layout_default", false);
        AiDescribeCheck.IsChecked  = aiOn && _prefs.GetSettingBool("prefs.ai_describe_images_default", false);
        AiProofreadCheck.IsEnabled = aiOn;
        AiLayoutCheck.IsEnabled    = aiOn;
        AiDescribeCheck.IsEnabled  = aiOn;
        OcrCheck.IsChecked = AiProofreadCheck.IsChecked == true || AiDescribeCheck.IsChecked == true;
    }

    private async Task EnumerateCamerasAsync()
    {
        try
        {
            var devices = await Windows.Devices.Enumeration.DeviceInformation
                .FindAllAsync(Windows.Devices.Enumeration.DeviceClass.VideoCapture);

            CameraCombo.Items.Clear();
            foreach (var d in devices)
                CameraCombo.Items.Add(new CameraItem(d.Id, d.Name));

            if (CameraCombo.Items.Count > 0)
            {
                CameraCombo.SelectedIndex = 0;
                StatusText.Text = $"Found {devices.Count} camera(s). Select one and click Capture.";
            }
            else
            {
                StatusText.Text = "No cameras found. Connect a camera and click Refresh.";
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Camera", "Enumerate failed: {0}", ex.Message);
            StatusText.Text = $"Cannot enumerate cameras: {ex.Message}";
        }
    }

    private record CameraItem(string Id, string Name)
    {
        public override string ToString() => Name;
    }

    private void Refresh_Click(object sender, RoutedEventArgs e)
        => _ = EnumerateCamerasAsync();

    private async void Camera_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        await StopPreviewAsync();

        if (CameraCombo.SelectedItem is not CameraItem cam) return;

        try
        {
            _capture = new Windows.Media.Capture.MediaCapture();
            var settings = new Windows.Media.Capture.MediaCaptureInitializationSettings
            {
                VideoDeviceId = cam.Id,
                StreamingCaptureMode = Windows.Media.Capture.StreamingCaptureMode.Video,
                PhotoCaptureSource = Windows.Media.Capture.PhotoCaptureSource.Auto,
            };
            await _capture.InitializeAsync(settings);

            // Start a periodic frame grab for "preview" in the WPF Image control
            _previewing = true;
            CaptureBtn.IsEnabled = true;
            PlaceholderText.Visibility = Visibility.Collapsed;
            StatusText.Text = "Camera ready. Click Capture to take a photo.";

            _ = PreviewLoopAsync();
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Camera", "Init failed: {0}", ex.Message);
            StatusText.Text = $"Camera init failed: {ex.Message}";
            CaptureBtn.IsEnabled = false;
        }
    }

    private async Task PreviewLoopAsync()
    {
        while (_previewing && _capture is not null)
        {
            try
            {
                var frame = new Windows.Graphics.Imaging.SoftwareBitmap(
                    Windows.Graphics.Imaging.BitmapPixelFormat.Bgra8, 1, 1);

                using var stream = new Windows.Storage.Streams.InMemoryRandomAccessStream();
                await _capture.CapturePhotoToStreamAsync(
                    Windows.Media.MediaProperties.ImageEncodingProperties.CreateJpeg(), stream);

                stream.Seek(0);
                var bytes = new byte[stream.Size];
                using (var reader = new Windows.Storage.Streams.DataReader(stream))
                {
                    await reader.LoadAsync((uint)stream.Size);
                    reader.ReadBytes(bytes);
                }

                await Dispatcher.InvokeAsync(() =>
                {
                    var bmp = new BitmapImage();
                    bmp.BeginInit();
                    bmp.StreamSource = new MemoryStream(bytes);
                    bmp.CacheOption = BitmapCacheOption.OnLoad;
                    bmp.EndInit();
                    bmp.Freeze();
                    PreviewImage.Source = bmp;
                });

                // ~5fps preview
                await Task.Delay(200);
            }
            catch { break; }
        }
    }

    private async void Capture_Click(object sender, RoutedEventArgs e)
    {
        if (_capture is null) return;

        try
        {
            CaptureBtn.IsEnabled = false;
            StatusText.Text = "Capturing...";

            using var stream = new Windows.Storage.Streams.InMemoryRandomAccessStream();
            await _capture.CapturePhotoToStreamAsync(
                Windows.Media.MediaProperties.ImageEncodingProperties.CreateJpeg(), stream);

            stream.Seek(0);
            _capturedImageBytes = new byte[stream.Size];
            using (var reader = new Windows.Storage.Streams.DataReader(stream))
            {
                await reader.LoadAsync((uint)stream.Size);
                reader.ReadBytes(_capturedImageBytes);
            }

            // Show captured image
            _previewing = false;
            var bmp = new BitmapImage();
            bmp.BeginInit();
            bmp.StreamSource = new MemoryStream(_capturedImageBytes);
            bmp.CacheOption = BitmapCacheOption.OnLoad;
            bmp.EndInit();
            bmp.Freeze();
            PreviewImage.Source = bmp;

            InsertBtn.IsEnabled = true;
            CaptureBtn.IsEnabled = true;
            CaptureBtn.Content = "_Retake";
            StatusText.Text = $"Captured {_capturedImageBytes.Length / 1024} KB. Click Insert to add to document.";
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Camera", "Capture failed: {0}", ex.Message);
            StatusText.Text = $"Capture failed: {ex.Message}";
            CaptureBtn.IsEnabled = true;
        }
    }

    private async void Insert_Click(object sender, RoutedEventArgs e)
    {
        if (_capturedImageBytes is null) return;

        bool wantOcr      = OcrCheck.IsChecked == true;
        bool wantProof    = AiProofreadCheck.IsChecked == true;
        bool wantLayout   = AiLayoutCheck.IsChecked    == true;
        bool wantDescribe = AiDescribeCheck.IsChecked  == true;

        if (!wantOcr && !wantProof && !wantLayout && !wantDescribe)
        {
            DialogResult = true;
            return;
        }

        InsertBtn.IsEnabled = false;
        CaptureBtn.IsEnabled = false;

        // ── OCR step ─────────────────────────────────────────────────────────
        try
        {
            if (wantOcr && _prefs is not null)
            {
                StatusText.Text = "Running OCR…";
                var enginePref = _prefs.GetSetting("prefs.scan_ocr_engine")
                              ?? _prefs.GetSetting("prefs.ocr_engine")
                              ?? "windows";
                var lang = _prefs.GetSetting("prefs.scan_ocr_lang")
                        ?? _prefs.GetSetting("prefs.ocr_lang")
                        ?? "en";
                var engine = OcrDispatcher.GetEngine(enginePref, _prefs);
                var result = await engine.RecognizeAsync(_capturedImageBytes, lang);
                OcrText = result.Text;
                if (engine.Name is "Mistral OCR" or "Datalab (Marker)" or "Doctly.ai" or "Tensorlake")
                    OcrMarkdown = result.Text;
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Camera", "OCR failed: {0}", ex.Message);
            StatusText.Text = $"OCR failed: {ex.Message}";
            InsertBtn.IsEnabled = true; CaptureBtn.IsEnabled = true;
            return;
        }

        // ── AI proofread / describe step ────────────────────────────────────
        try
        {
            if (_proofreader is not null && (wantProof || wantLayout || wantDescribe))
            {
                StatusText.Text = wantDescribe ? "Calling AI (proofread + describe)…" : "Calling AI proofread…";
                var payload = new OcrPagePayload(
                    Text:     OcrText ?? string.Empty,
                    Markdown: OcrMarkdown,
                    PageImage: _capturedImageBytes);
                var opt = new ProofreadOptions(
                    FixErrors:      wantProof,
                    PreserveLayout: wantLayout,
                    DescribeImages: wantDescribe,
                    Language:       _prefs?.GetSetting("prefs.scan_ocr_lang") ?? "en");
                var r = await _proofreader.ProofreadAsync(payload, opt);
                if (wantProof)   OcrText     = r.Text;
                if (wantLayout)  OcrMarkdown = r.Markdown ?? OcrMarkdown;
                if (wantDescribe && r.ImageAlts is { Count: > 0 })
                    WholeImageAlt = r.ImageAlts[0];
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Camera", "AI step failed: {0}", ex.Message);
        }

        DialogResult = true;
    }

    private async Task StopPreviewAsync()
    {
        _previewing = false;
        if (_capture is not null)
        {
            try { _capture.Dispose(); } catch { }
            _capture = null;
        }
        await Task.CompletedTask;
    }

    private async void Window_Closing(object sender, System.ComponentModel.CancelEventArgs e)
    {
        await StopPreviewAsync();
    }
}
