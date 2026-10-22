// Tensorlake Document AI — https://tensorlake.ai
//
//   POST /documents/parse  (multipart: file)
//     headers: Authorization: Bearer <key>
//     → { document_id }   (or a direct synchronous result on small inputs)
//
//   GET /documents/{id}   (Authorization: Bearer)
//     → { status, output: { markdown } }   when status == "done"
//
// Reference (verify against current docs before production):
//   https://docs.tensorlake.ai/

using System;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class TensorlakeOcrEngine : IOcrEngine
{
    private readonly PreferencesDb _db;
    public TensorlakeOcrEngine(PreferencesDb db) { _db = db; }

    public string Name      => "Tensorlake";
    public bool   Available => !string.IsNullOrWhiteSpace(_db.GetSetting("prefs.ocr_tensorlake_apikey"));

    private const string SubmitUrl = "https://api.tensorlake.ai/documents/parse";

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        var apiKey = _db.GetSetting("prefs.ocr_tensorlake_apikey")
            ?? throw new InvalidOperationException("Tensorlake API key not configured.");

        // ── Submit ───────────────────────────────────────────────────────────
        using var form = CloudOcrJob.BuildImageMultipart(imageBytes);

        using var submitReq = new HttpRequestMessage(HttpMethod.Post, SubmitUrl) { Content = form };
        submitReq.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey);

        using var submitResp = await CloudOcr.Client.SendAsync(submitReq, ct).ConfigureAwait(false);
        var submitBody = await submitResp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!submitResp.IsSuccessStatusCode)
            throw new HttpRequestException($"Tensorlake submit HTTP {(int)submitResp.StatusCode}: {CloudOcr.Snippet(submitBody)}");

        // Some endpoints return the document immediately; others return a job id.
        using (var probe = JsonDocument.Parse(submitBody))
        {
            // Synchronous result?
            if (probe.RootElement.TryGetProperty("output", out var outEl)
                && outEl.TryGetProperty("markdown", out var md))
                return new OcrResult(md.GetString() ?? "", Array.Empty<OcrWord>());

            if (probe.RootElement.TryGetProperty("markdown", out var md2))
                return new OcrResult(md2.GetString() ?? "", Array.Empty<OcrWord>());

            // Otherwise pick up the job id and poll.
            var id = probe.RootElement.TryGetProperty("document_id", out var dId)
                ? dId.GetString()
                : probe.RootElement.TryGetProperty("id", out var idEl) ? idEl.GetString() : null;
            if (string.IsNullOrEmpty(id))
                throw new InvalidOperationException($"Tensorlake submit returned no document id: {CloudOcr.Snippet(submitBody)}");

            var checkUrl = $"https://api.tensorlake.ai/documents/{Uri.EscapeDataString(id)}";

            using var finalDoc = await CloudOcrJob.PollUntilAsync(
                checkUrl,
                req => req.Headers.Authorization = new AuthenticationHeaderValue("Bearer", apiKey),
                isDone: doc =>
                {
                    if (!doc.RootElement.TryGetProperty("status", out var s)) return false;
                    var v = (s.GetString() ?? "").ToLowerInvariant();
                    return v is "done" or "completed" or "complete" or "succeeded" or "success";
                },
                ct).ConfigureAwait(false);

            if (finalDoc.RootElement.TryGetProperty("output", out var fOut)
                && fOut.TryGetProperty("markdown", out var fmd))
                return new OcrResult(fmd.GetString() ?? "", Array.Empty<OcrWord>());
            if (finalDoc.RootElement.TryGetProperty("markdown", out var fmd2))
                return new OcrResult(fmd2.GetString() ?? "", Array.Empty<OcrWord>());
            return new OcrResult("", Array.Empty<OcrWord>());
        }
    }
}
