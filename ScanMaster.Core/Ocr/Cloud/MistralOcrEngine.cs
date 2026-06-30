// Mistral OCR API — model "mistral-ocr-latest".
//   POST https://api.mistral.ai/v1/ocr
//   Body: { model, document: { type: "image_url", image_url: "data:image/...;base64,<b64>" } }
//   Response: { pages: [ { markdown, ... } ] }

using System;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class MistralOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;

    public MistralOcrEngine(PreferencesDb db) { _db = db; }

    public string Name      => "Mistral OCR";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_mistral_apikey"));

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        // Trim defends against pasted credentials with trailing whitespace —
        // PasswordBox doesn't trim and Mistral returns 401 (or worse, empty
        // result) for keys with stray characters.
        var apiKey = (_db.GetSetting("prefs.ocr_mistral_apikey") ?? "").Trim();
        if (string.IsNullOrEmpty(apiKey))
            throw new InvalidOperationException("Mistral OCR API key not configured. Preferences → Cloud OCR.");

        var b64  = Convert.ToBase64String(imageBytes);
        var mime = Sniff(imageBytes);
        var body = JsonSerializer.Serialize(new
        {
            model    = "mistral-ocr-latest",
            document = new
            {
                type      = "image_url",
                image_url = $"data:{mime};base64,{b64}",
            },
            include_image_base64 = false,
        });

        using var msg = new HttpRequestMessage(HttpMethod.Post, "https://api.mistral.ai/v1/ocr")
        {
            Content = new StringContent(body, Encoding.UTF8, "application/json"),
        };
        msg.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey);

        using var resp = await CloudOcr.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var raw = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Mistral OCR HTTP {(int)resp.StatusCode}: {CloudOcr.Snippet(raw)}");

        using var doc = JsonDocument.Parse(raw);
        var root = doc.RootElement;

        // Mistral can return HTTP 200 with an error message field; surface it
        // instead of silently turning into an empty page (see MathpixOcrEngine
        // for the same class of bug — "203 blank pages" with no diagnostic).
        if (root.TryGetProperty("message", out var errMsg) && errMsg.ValueKind == JsonValueKind.String &&
            (!root.TryGetProperty("pages", out _) || root.GetProperty("pages").GetArrayLength() == 0))
        {
            throw new HttpRequestException($"Mistral OCR error: {errMsg.GetString()}");
        }

        if (!root.TryGetProperty("pages", out var pages))
            throw new HttpRequestException(
                $"Mistral OCR returned no 'pages' field. Raw response: {CloudOcr.Snippet(raw)}");

        var sb = new StringBuilder();
        foreach (var page in pages.EnumerateArray())
            if (page.TryGetProperty("markdown", out var md))
                sb.AppendLine(md.GetString());

        var text = sb.ToString().TrimEnd();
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

internal static class CloudOcr
{
    public static readonly HttpClient Client = Build();

    private static HttpClient Build()
    {
        var c = new HttpClient { Timeout = TimeSpan.FromSeconds(180) };
        c.DefaultRequestHeaders.UserAgent.ParseAdd("ScanMaster/2.12 (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)");
        return c;
    }

    public static string Snippet(string body, int max = 240)
        => body.Length <= max ? body : body[..max] + "…";
}
