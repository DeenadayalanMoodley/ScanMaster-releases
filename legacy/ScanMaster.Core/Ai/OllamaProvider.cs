// Ollama local server (http://localhost:11434 by default).
//   • No auth.
//   • Chat: POST /api/chat { model, messages, stream:false, options:{temperature, num_predict} }
//   • Models list: GET /api/tags → { models: [{ name: "llama3:latest", ... }] }
//   • Vision: include "images": ["<base64>"] in the user message (e.g. llava).

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public sealed class OllamaProvider : IAiProvider
{
    public string Key             => AiProviderKeys.Ollama;
    public string DisplayName     => "Ollama (local)";
    public bool   RequiresApiKey  => false;
    public bool   RequiresBaseUrl => true;
    public bool   SupportsVision  => true;

    private static string ResolveBase(AiProviderConfig cfg)
        => string.IsNullOrWhiteSpace(cfg.BaseUrl) ? "http://localhost:11434" : cfg.BaseUrl!.TrimEnd('/');

    public async Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default)
    {
        var url = ResolveBase(cfg) + "/api/tags";
        using var resp = await AiHttp.Client.GetAsync(url, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Ollama models HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var list = new List<string>();
        if (doc.RootElement.TryGetProperty("models", out var arr) && arr.ValueKind == JsonValueKind.Array)
            foreach (var item in arr.EnumerateArray())
                if (item.TryGetProperty("name", out var n))
                    list.Add(n.GetString() ?? "");
        return list.Where(s => !string.IsNullOrWhiteSpace(s)).Distinct().OrderBy(s => s).ToList();
    }

    public Task<string> CompleteAsync(AiCompletionRequest req, AiProviderConfig cfg, CancellationToken ct = default)
        => PostChatAsync(BuildBody(req, cfg, images: null), cfg, ct);

    public Task<string> CompleteWithImagesAsync(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg, CancellationToken ct = default)
        => PostChatAsync(BuildBody(req, cfg, images), cfg, ct);

    private static string BuildBody(AiCompletionRequest req, AiProviderConfig cfg,
        IReadOnlyList<byte[]>? images)
    {
        var userMsg = images is null
            ? new
                {
                    role    = "user",
                    content = req.UserPrompt,
                    images  = (string[]?)null,
                }
            : new
                {
                    role    = "user",
                    content = req.UserPrompt,
                    images  = images.Select(b => Convert.ToBase64String(b)).ToArray(),
                };

        var body = new
        {
            model    = cfg.Model,
            stream   = false,
            messages = new object[]
            {
                new { role = "system", content = req.SystemPrompt },
                userMsg,
            },
            options = new
            {
                temperature = req.Temperature,
                num_predict = req.MaxTokens,
            },
        };
        return JsonSerializer.Serialize(body);
    }

    private async Task<string> PostChatAsync(string json, AiProviderConfig cfg, CancellationToken ct)
    {
        var url = ResolveBase(cfg) + "/api/chat";
        using var msg = new HttpRequestMessage(HttpMethod.Post, url)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json"),
        };

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Ollama HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        // Non-stream response: { message: { content: "..." } }
        if (doc.RootElement.TryGetProperty("message", out var m)
            && m.TryGetProperty("content", out var c))
            return c.GetString() ?? string.Empty;
        return string.Empty;
    }
}
