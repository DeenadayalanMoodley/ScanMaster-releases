// Mathpix v3/text — exceptional for math + LaTeX, also general OCR.
//   POST https://api.mathpix.com/v3/text
//   Headers: app_id, app_key
//   Body: { src: "data:image/...;base64,...", formats: ["text"], math_inline_delimiters: ["$","$"] }
//   Success response: { text: "...", confidence: 0.97, ... }
//   Failure response: HTTP 200 with { error: "...", error_info: {...} } — Mathpix
//     does NOT use HTTP status codes for most errors; it returns 200 with an
//     "error" field for things like "image_too_large", "no_implementation",
//     auth problems, rate-limits, etc. Earlier versions of this engine silently
//     returned empty text on error → every page in a 200-page book came back
//     blank with no diagnostic. We now throw on both missing-text and any
//     error field so the importer's per-page error capture surfaces the
//     real reason in ocr_debug.log.enc and on the document status.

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
        // Trim to defend against trailing whitespace / newlines pasted into the
        // PasswordBox — Mathpix returns 401 (or worse, 200+error) when the key
        // has stray characters, and the user has no way to see what's going on.
        var appId  = (_db.GetSetting("prefs.ocr_mathpix_appid") ?? "").Trim();
        var appKey = (_db.GetSetting("prefs.ocr_mathpix_appkey") ?? "").Trim();
        if (string.IsNullOrEmpty(appId))
            throw new InvalidOperationException("Mathpix App ID not configured. Preferences → Cloud OCR.");
        if (string.IsNullOrEmpty(appKey))
            throw new InvalidOperationException("Mathpix App Key not configured. Preferences → Cloud OCR.");

        var b64  = Convert.ToBase64String(imageBytes);
        var mime = Sniff(imageBytes);
        var body = JsonSerializer.Serialize(new
        {
            src                     = $"data:{mime};base64,{b64}",
            formats                 = new[] { "text" },
            math_inline_delimiters  = new[] { "$", "$" },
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
        var root = doc.RootElement;

        // Mathpix returns HTTP 200 with an "error" field for most failure
        // modes (image_too_large, rate-limit, auth, no_implementation). Surface
        // it loudly — silently returning empty text caused the "203 blank
        // pages" bug.
        if (root.TryGetProperty("error", out var err) && err.ValueKind == JsonValueKind.String)
        {
            var errMsg = err.GetString() ?? "(no message)";
            var info = root.TryGetProperty("error_info", out var ei) ? " " + ei.GetRawText() : "";
            throw new HttpRequestException($"Mathpix error: {errMsg}{info}");
        }

        if (!root.TryGetProperty("text", out var t) || t.ValueKind == JsonValueKind.Null)
            throw new HttpRequestException(
                $"Mathpix returned no 'text' field. Raw response: {CloudOcr.Snippet(raw)}");

        return new OcrResult(t.GetString() ?? string.Empty, Array.Empty<OcrWord>());
    }

    private static string Sniff(byte[] img)
    {
        if (img.Length >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF) return "image/jpeg";
        if (img.Length >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47)
            return "image/png";
        return "image/jpeg";
    }
}
