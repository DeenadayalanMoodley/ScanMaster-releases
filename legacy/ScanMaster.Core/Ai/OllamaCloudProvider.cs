// Ollama Cloud — the hosted Ollama service at https://ollama.com.
// API surface mirrors local Ollama (/api/chat, /api/tags, same JSON bodies)
// but requires an "Authorization: Bearer <api_key>" header. Hosted endpoint
// runs the larger turbo models (gpt-oss, qwen3-coder, deepseek-v3.1, etc.)
// that don't fit on a typical workstation.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public sealed class OllamaCloudProvider : IAiProvider
{
    private const string DefaultBaseUrl = "https://ollama.com";

    public string Key             => AiProviderKeys.OllamaCloud;
    public string DisplayName     => "Ollama Cloud";
    public bool   RequiresApiKey  => true;
    public bool   RequiresBaseUrl => false;
    public bool   SupportsVision  => true;

    private static string ResolveBase(AiProviderConfig cfg)
        => string.IsNullOrWhiteSpace(cfg.BaseUrl) ? DefaultBaseUrl : cfg.BaseUrl!.TrimEnd('/');

    public async Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default)
    {
        var url = ResolveBase(cfg) + "/api/tags";
        using var msg = new HttpRequestMessage(HttpMethod.Get, url);
        AddAuth(msg, cfg);
        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Ollama Cloud models HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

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
        AddAuth(msg, cfg);

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Ollama Cloud HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var root = doc.RootElement;
        // Native /api/chat shape.
        if (root.TryGetProperty("message", out var m)
            && m.TryGetProperty("content", out var c)
            && c.ValueKind == JsonValueKind.String)
        {
            var s = c.GetString();
            if (!string.IsNullOrEmpty(s)) return s;
        }
        // Fallback: some turbo models on Ollama Cloud return the OpenAI-shape
        // envelope even when hit at /api/chat. Handle it so we don't leave the
        // user staring at a blank Response box.
        if (root.TryGetProperty("choices", out var choices)
            && choices.ValueKind == JsonValueKind.Array
            && choices.GetArrayLength() > 0
            && choices[0].TryGetProperty("message", out var cm)
            && cm.TryGetProperty("content", out var cc)
            && cc.ValueKind == JsonValueKind.String)
        {
            var s = cc.GetString();
            if (!string.IsNullOrEmpty(s)) return s;
        }
        throw new InvalidOperationException(
            $"Ollama Cloud returned an unrecognised response shape: {AiHttp.Snippet(body)}");
    }

    private static void AddAuth(HttpRequestMessage msg, AiProviderConfig cfg)
    {
        // Trim to defeat trailing newlines that password managers append —
        // Ollama Cloud rejects "Bearer <key>\n" with 401 and an opaque body
        // that users won't otherwise see.
        var key = cfg.ApiKey?.Trim();
        if (!string.IsNullOrWhiteSpace(key))
            msg.Headers.Authorization = new AuthenticationHeaderValue("Bearer", key);
    }
}
