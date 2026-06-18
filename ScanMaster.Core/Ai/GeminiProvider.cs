// Google Gemini API (generativelanguage.googleapis.com).
//   • Auth via ?key= query parameter.
//   • Chat endpoint includes the model: /v1beta/models/{model}:generateContent
//   • Body shape: { contents: [{ role, parts: [{ text }, { inlineData: {...} }] }], systemInstruction, generationConfig }
//   • Response: candidates[0].content.parts[].text

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public sealed class GeminiProvider : IAiProvider
{
    public string Key             => AiProviderKeys.Gemini;
    public string DisplayName     => "Google Gemini";
    public bool   RequiresApiKey  => true;
    public bool   RequiresBaseUrl => false;
    public bool   SupportsVision  => true;

    private const string Base = "https://generativelanguage.googleapis.com/v1beta";

    public async Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default)
    {
        var url = $"{Base}/models?key={Uri.EscapeDataString(cfg.ApiKey ?? "")}";
        using var resp = await AiHttp.Client.GetAsync(url, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Gemini models HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var list = new List<string>();
        if (doc.RootElement.TryGetProperty("models", out var arr) && arr.ValueKind == JsonValueKind.Array)
            foreach (var item in arr.EnumerateArray())
            {
                if (!item.TryGetProperty("name", out var nameProp)) continue;
                var name = nameProp.GetString() ?? "";
                // "models/gemini-1.5-pro" → "gemini-1.5-pro"
                var slash = name.LastIndexOf('/');
                if (slash >= 0) name = name[(slash + 1)..];
                // Only keep models that support generateContent.
                if (item.TryGetProperty("supportedGenerationMethods", out var methods)
                    && methods.ValueKind == JsonValueKind.Array
                    && !methods.EnumerateArray().Any(m => m.GetString() == "generateContent"))
                    continue;
                if (!string.IsNullOrWhiteSpace(name)) list.Add(name);
            }
        return list.Distinct().OrderBy(s => s).ToList();
    }

    public Task<string> CompleteAsync(AiCompletionRequest req, AiProviderConfig cfg, CancellationToken ct = default)
        => PostAsync(BuildBody(req, images: null), cfg, ct);

    public Task<string> CompleteWithImagesAsync(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg, CancellationToken ct = default)
        => PostAsync(BuildBody(req, images), cfg, ct);

    private static string BuildBody(AiCompletionRequest req, IReadOnlyList<byte[]>? images)
    {
        var parts = new List<object> { new { text = req.UserPrompt } };
        if (images is not null)
            foreach (var img in images)
                parts.Add(new
                {
                    inlineData = new
                    {
                        mimeType = Sniff(img),
                        data     = Convert.ToBase64String(img),
                    },
                });

        var body = new
        {
            contents          = new[] { new { role = "user", parts = parts.ToArray() } },
            systemInstruction = new { parts = new[] { new { text = req.SystemPrompt } } },
            generationConfig  = new { temperature = req.Temperature, maxOutputTokens = req.MaxTokens },
        };
        return JsonSerializer.Serialize(body);
    }

    private async Task<string> PostAsync(string json, AiProviderConfig cfg, CancellationToken ct)
    {
        var url = $"{Base}/models/{Uri.EscapeDataString(cfg.Model)}:generateContent?key={Uri.EscapeDataString(cfg.ApiKey ?? "")}";
        using var msg = new HttpRequestMessage(HttpMethod.Post, url)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json"),
        };

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Gemini HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var sb = new StringBuilder();
        if (doc.RootElement.TryGetProperty("candidates", out var cands) && cands.ValueKind == JsonValueKind.Array)
        {
            foreach (var cand in cands.EnumerateArray())
            {
                if (!cand.TryGetProperty("content", out var content)) continue;
                if (!content.TryGetProperty("parts", out var partsArr)) continue;
                foreach (var part in partsArr.EnumerateArray())
                    if (part.TryGetProperty("text", out var t))
                        sb.Append(t.GetString());
            }
        }
        return sb.ToString();
    }

    private static string Sniff(byte[] img)
    {
        if (img.Length >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF) return "image/jpeg";
        if (img.Length >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47)
            return "image/png";
        return "image/jpeg";
    }
}
