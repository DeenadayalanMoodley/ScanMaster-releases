// Datalab Marker API — https://www.datalab.to
//
//   POST /api/v1/marker  (multipart: file, force_ocr, paginate, extract_images)
//     headers: X-Api-Key: <key>
//     → 200: { success, request_id, request_check_url }
//
//   GET <request_check_url>  (X-Api-Key)
//     → { status: "complete"|"processing", success, markdown, ... }
//
// Reference (verify against current docs before relying on production):
//   https://documentation.datalab.to/

using System;
using System.IO;
using System.Net.Http;
using System.Text.Json;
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

    private const string SubmitUrl = "https://www.datalab.to/api/v1/marker";

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        var apiKey = _db.GetSetting("prefs.ocr_datalab_apikey")
            ?? throw new InvalidOperationException("Datalab API key not configured.");

        // ── Submit ───────────────────────────────────────────────────────────
        using var form = CloudOcrJob.BuildImageMultipart(imageBytes);
        form.Add(new StringContent("false"), "force_ocr");
        form.Add(new StringContent("false"), "paginate");
        form.Add(new StringContent("false"), "extract_images");
        if (!string.IsNullOrWhiteSpace(language))
            form.Add(new StringContent(language), "langs");

        using var submitReq = new HttpRequestMessage(HttpMethod.Post, SubmitUrl) { Content = form };
        submitReq.Headers.Add("X-Api-Key", apiKey);

        using var submitResp = await CloudOcr.Client.SendAsync(submitReq, ct).ConfigureAwait(false);
        var submitBody = await submitResp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!submitResp.IsSuccessStatusCode)
            throw new HttpRequestException($"Datalab submit HTTP {(int)submitResp.StatusCode}: {CloudOcr.Snippet(submitBody)}");

        string? checkUrl;
        using (var submitDoc = JsonDocument.Parse(submitBody))
        {
            checkUrl = submitDoc.RootElement.TryGetProperty("request_check_url", out var u)
                ? u.GetString() : null;
        }
        if (string.IsNullOrEmpty(checkUrl))
            throw new InvalidOperationException($"Datalab submit returned no request_check_url: {CloudOcr.Snippet(submitBody)}");

        // ── Poll ─────────────────────────────────────────────────────────────
        using var finalDoc = await CloudOcrJob.PollUntilAsync(
            checkUrl,
            req => req.Headers.Add("X-Api-Key", apiKey),
            isDone: doc => doc.RootElement.TryGetProperty("status", out var s)
                            && (s.GetString() ?? "").Equals("complete", StringComparison.OrdinalIgnoreCase),
            ct).ConfigureAwait(false);

        var markdown = finalDoc.RootElement.TryGetProperty("markdown", out var md)
            ? md.GetString() ?? "" : "";
        return new OcrResult(markdown, Array.Empty<OcrWord>());
    }
}
