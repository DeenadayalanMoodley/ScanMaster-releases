// Mathpix v3/text — exceptional for math + LaTeX, also general OCR.
//   POST https://api.mathpix.com/v3/text
//   Headers: app_id, app_key
//   Body: { src: "data:image/...;base64,...", formats: ["text"], math_inline_delimiters: ["$","$"] }
//   Response: { text: "...", confidence: 0.97, ... }

using System;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class MathpixOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;

    public MathpixOcrEngine(PreferencesDb db) { _db = db; }

    public string Name      => "Mathpix";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_mathpix_appid"))
                            && !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_mathpix_appkey"));

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        var appId  = _db.GetSetting("prefs.ocr_mathpix_appid")
            ?? throw new InvalidOperationException("Mathpix App ID not configured.");
        var appKey = _db.GetSetting("prefs.ocr_mathpix_appkey")
            ?? throw new InvalidOperationException("Mathpix App Key not configured.");

        var b64  = Convert.ToBase64String(imageBytes);
        var mime = Sniff(imageBytes);
        var body = JsonSerializer.Serialize(new
        {
            src                    = $"data:{mime};base64,{b64}",
            formats                = new[] { "text" },
            math_inline_delimiters = new[] { "$", "$" },
            math_display_delimiters = new[] { "$$", "$$" },
        });

        using var msg = new HttpRequestMessage(HttpMethod.Post, "https://api.mathpix.com/v3/text")
        {
            Content = new StringContent(body, Encoding.UTF8, "application/json"),
        };
        msg.Headers.Add("app_id",  appId);
        msg.Headers.Add("app_key", appKey);

        using var resp = await CloudOcr.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var raw = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Mathpix HTTP {(int)resp.StatusCode}: {CloudOcr.Snippet(raw)}");

        using var doc = JsonDocument.Parse(raw);
        var text = doc.RootElement.TryGetProperty("text", out var t) ? t.GetString() ?? "" : "";
        return new OcrResult(text, Array.Empty<OcrWord>());
    }

    private static string Sniff(byte[] img)
    {
        if (img.Length >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF) return "image/jpeg";
        if (img.Length >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47)
            return "image/png";
        return "image/jpeg";
    }
}
