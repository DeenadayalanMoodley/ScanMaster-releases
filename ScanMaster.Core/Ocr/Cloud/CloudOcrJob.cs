// Shared multipart-upload + polling helpers used by the three job-style cloud
// OCR providers (Datalab Marker, Doctly.ai, Tensorlake). Each provider has its
// own endpoint shape, but the upload → poll → fetch-result flow is uniform.

using System;
using System.IO;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ocr.Cloud;

internal static class CloudOcrJob
{
    /// <summary>Default total wait budget for a job to finish.</summary>
    public static readonly TimeSpan DefaultTimeout  = TimeSpan.FromMinutes(5);

    /// <summary>Default poll interval between status checks.</summary>
    public static readonly TimeSpan DefaultInterval = TimeSpan.FromSeconds(2);

    /// <summary>Builds a multipart form with the image bytes under <paramref name="fieldName"/>
    /// and a sensible filename + MIME type. Caller adds extra form fields after.</summary>
    public static MultipartFormDataContent BuildImageMultipart(byte[] imageBytes,
        string fieldName = "file", string fileName = "scan.jpg")
    {
        var form = new MultipartFormDataContent();
        var content = new ByteArrayContent(imageBytes);
        content.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue(SniffMime(imageBytes));
        form.Add(content, fieldName, fileName);
        return form;
    }

    /// <summary>Polls <paramref name="url"/> until <paramref name="checkDone"/> returns
    /// a non-null result (the parsed payload to return) or the timeout elapses.
    /// Each tick fetches the JSON response with <paramref name="applyHeaders"/> applied;
    /// the parsed JsonDocument is handed to <paramref name="checkDone"/>.</summary>
    public static async Task<JsonDocument> PollUntilAsync(
        string url,
        Action<HttpRequestMessage> applyHeaders,
        Func<JsonDocument, bool> isDone,
        CancellationToken ct,
        TimeSpan? timeout = null,
        TimeSpan? interval = null)
    {
        var deadline = DateTime.UtcNow + (timeout ?? DefaultTimeout);
        var step     = interval ?? DefaultInterval;

        while (DateTime.UtcNow < deadline)
        {
            ct.ThrowIfCancellationRequested();
            using var req = new HttpRequestMessage(HttpMethod.Get, url);
            applyHeaders(req);
            using var resp = await CloudOcr.Client.SendAsync(req, ct).ConfigureAwait(false);
            var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
            if (!resp.IsSuccessStatusCode)
                throw new HttpRequestException($"Poll HTTP {(int)resp.StatusCode}: {CloudOcr.Snippet(body)}");
            var doc = JsonDocument.Parse(body);
            if (isDone(doc)) return doc;
            doc.Dispose();
            await Task.Delay(step, ct).ConfigureAwait(false);
        }
        throw new TimeoutException("Cloud OCR job did not complete within the allotted time.");
    }

    private static string SniffMime(byte[] img)
    {
        if (img.Length >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF) return "image/jpeg";
        if (img.Length >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47)
            return "image/png";
        if (img.Length >= 4 && img[0] == 0x25 && img[1] == 0x50 && img[2] == 0x44 && img[3] == 0x46)
            return "application/pdf";
        return "application/octet-stream";
    }
}
