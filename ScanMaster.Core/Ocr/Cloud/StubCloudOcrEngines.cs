// Cloud OCR engines whose APIs are confirmed to exist but whose per-product
// request shape is intentionally not hard-coded yet. They become Available as
// soon as the user enters credentials, so the dispatcher and Preferences UI
// surface them; the per-engine HTTP body will be filled in once the integration
// docs are pinned.

using System;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class DatalabOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;
    public DatalabOcrEngine(PreferencesDb db) { _db = db; }
    public string Name      => "Datalab (Marker)";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_datalab_apikey"));
    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
        => throw new NotSupportedException(
            "Datalab OCR is not yet wired. Credentials are accepted in Preferences so the engine appears in lists.");
}

public sealed class DoctlyOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;
    public DoctlyOcrEngine(PreferencesDb db) { _db = db; }
    public string Name      => "Doctly.ai";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_doctly_apikey"));
    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
        => throw new NotSupportedException(
            "Doctly OCR is not yet wired. Credentials are accepted in Preferences so the engine appears in lists.");
}

public sealed class TensorlakeOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;
    public TensorlakeOcrEngine(PreferencesDb db) { _db = db; }
    public string Name      => "Tensorlake";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_tensorlake_apikey"));
    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
        => throw new NotSupportedException(
            "Tensorlake OCR is not yet wired. Credentials are accepted in Preferences so the engine appears in lists.");
}
