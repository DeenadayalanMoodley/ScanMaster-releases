// Doctly.ai document AI — https://doctly.ai
//
//   POST /api/v1/documents/  (multipart: file)
//     headers: Authorization: Bearer <key>
//     → { id, status: "PENDING" | "PROCESSING" | ... }
//
//   GET /api/v1/documents/{id}  (Authorization: Bearer)
//     → { id, status, output: { markdown } }   when status == "COMPLETED"
//
// Reference (verify against current docs before production):
//   https://docs.doctly.ai/

using System;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class DoctlyOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;
    public DoctlyOcrEngine(PreferencesDb db) { _db = db; }

    public string Name      => "Doctly.ai";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_doctly_apikey"));

    private const string SubmitUrl = "https://api.doctly.ai/api/v1/documents/";

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        var apiKey = _db.GetSetting("prefs.ocr_doctly_apikey")
            ?? throw new InvalidOperationException("Doctly API key not configured.");

        // ── Submit ───────────────────────────────────────────────────────────
        using var form = CloudOcrJob.BuildImageMultipart(imageBytes);

        using var submitReq = new HttpRequestMessage(HttpMethod.Post, SubmitUrl) { Content = form };
        submitReq.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey);

        using var submitResp = await CloudOcr.Client.SendAsync(submitReq, ct).ConfigureAwait(false);
        var submitBody = await submitResp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!submitResp.IsSuccessStatusCode)
            throw new HttpRequestException($"Doctly submit HTTP {(int)submitResp.StatusCode}: {CloudOcr.Snippet(submitBody)}");

        string? id;
        using (var submitDoc = JsonDocument.Parse(submitBody))
        {
            id = submitDoc.RootElement.TryGetProperty("id", out var idEl) ? idEl.GetString() : null;
        }
        if (string.IsNullOrEmpty(id))
            throw new InvalidOperationException($"Doctly submit returned no id: {CloudOcr.Snippet(submitBody)}");

        var checkUrl = $"https://api.doctly.ai/api/v1/documents/{Uri.EscapeDataString(id)}";

        // ── Poll ─────────────────────────────────────────────────────────────
        using var finalDoc = await CloudOcrJob.PollUntilAsync(
            checkUrl,
            req => req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey),
            isDone: doc => doc.RootElement.TryGetProperty("status", out var s)
                            && (s.GetString() ?? "").Equals("COMPLETED", StringComparison.OrdinalIgnoreCase),
            ct).ConfigureAwait(false);

        // Result shape can be either { output: { markdown } } or a top-level
        // download_url. Handle both gracefully.
        string markdown = "";
        if (finalDoc.RootElement.TryGetProperty("output", out var outEl)
            && outEl.TryGetProperty("markdown", out var md))
        {
            markdown = md.GetString() ?? "";
        }
        else if (finalDoc.RootElement.TryGetProperty("markdown", out var md2))
        {
            markdown = md2.GetString() ?? "";
        }
        else if (finalDoc.RootElement.TryGetProperty("download_url", out var dl))
        {
            var url = dl.GetString() ?? "";
            if (!string.IsNullOrEmpty(url))
            {
                using var dlReq = new HttpRequestMessage(HttpMethod.Get, url);
                dlReq.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey);
                using var dlResp = await CloudOcr.Client.SendAsync(dlReq, ct).ConfigureAwait(false);
                markdown = await dlResp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
            }
        }
        return new OcrResult(markdown, Array.Empty<OcrWord>());
    }
}
