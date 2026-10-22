// Shared base for providers that speak the OpenAI /v1/chat/completions wire
// format: OpenAI itself, Mistral, and OpenRouter. Each subclass sets default
// endpoints and (optionally) header overrides; the JSON body shape is identical.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public abstract class OpenAiCompatibleProvider : IAiProvider
{
    public abstract string Key { get; }
    public abstract string DisplayName { get; }
    public bool RequiresApiKey  => true;
    public bool RequiresBaseUrl => false;
    public virtual bool SupportsVision => true;

    /// <summary>Default chat URL when AiProviderConfig.BaseUrl is null/empty.</summary>
    protected abstract string DefaultChatUrl { get; }

    /// <summary>Default model-list URL when AiProviderConfig.BaseUrl is null/empty.</summary>
    protected abstract string DefaultModelsUrl { get; }

    public virtual async Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default)
    {
        var url = ResolveModelsUrl(cfg);
        using var req = new HttpRequestMessage(HttpMethod.Get, url);
        ApplyAuthHeader(req, cfg);

        using var resp = await AiHttp.Client.SendAsync(req, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"{DisplayName} models list HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var list = new List<string>();
        if (doc.RootElement.TryGetProperty("data", out var data) && data.ValueKind == JsonValueKind.Array)
            foreach (var item in data.EnumerateArray())
                if (item.TryGetProperty("id", out var id))
                    list.Add(id.GetString() ?? "");
        return list.Where(s => !string.IsNullOrWhiteSpace(s)).Distinct().OrderBy(s => s).ToList();
    }

    public async Task<string> CompleteAsync(AiCompletionRequest req, AiProviderConfig cfg, CancellationToken ct = default)
    {
        var body = new
        {
            model       = cfg.Model,
            messages    = new[]
            {
                new { role = "system", content = req.SystemPrompt },
                new { role = "user",   content = req.UserPrompt },
            },
            temperature = req.Temperature,
            max_tokens  = req.MaxTokens,
        };
        return await PostChatAsync(JsonSerializer.Serialize(body), cfg, ct).ConfigureAwait(false);
    }

    public async Task<string> CompleteWithImagesAsync(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg, CancellationToken ct = default)
    {
        // OpenAI-shape multi-modal: user content is an array of {type:"text"|"image_url"}.
        var content = new List<object> { new { type = "text", text = req.UserPrompt } };
        foreach (var img in images)
        {
            var b64  = Convert.ToBase64String(img);
            var mime = Sniff(img);
            content.Add(new
            {
                type      = "image_url",
                image_url = new { url = $"data:{mime};base64,{b64}" },
            });
        }
        var body = new
        {
            model       = cfg.Model,
            messages    = new object[]
            {
                new { role = "system", content = req.SystemPrompt },
                new { role = "user",   content = content.ToArray() },
            },
            temperature = req.Temperature,
            max_tokens  = req.MaxTokens,
        };
        return await PostChatAsync(JsonSerializer.Serialize(body), cfg, ct).ConfigureAwait(false);
    }

    private async Task<string> PostChatAsync(string json, AiProviderConfig cfg, CancellationToken ct)
    {
        var url = ResolveChatUrl(cfg);
        using var msg = new HttpRequestMessage(HttpMethod.Post, url)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json"),
        };
        ApplyAuthHeader(msg, cfg);

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"{DisplayName} chat HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        // Defensive parse: OpenRouter occasionally proxies models that emit an
        // OpenAI-shape wrapper with a null / missing content field (streaming
        // reasoning traces, refusals). Fall back to any string field we can
        // find rather than silently returning "" — a blank Response box with
        // "Response received" gave zero diagnostic to users.
        var root = doc.RootElement;
        if (root.TryGetProperty("choices", out var choices) &&
            choices.ValueKind == JsonValueKind.Array &&
            choices.GetArrayLength() > 0)
        {
            var choice = choices[0];
            if (choice.TryGetProperty("message", out var m) &&
                m.TryGetProperty("content", out var c) &&
                c.ValueKind == JsonValueKind.String)
            {
                var s = c.GetString();
                if (!string.IsNullOrEmpty(s)) return s;
            }
            // Some routes place the reply at choices[0].text (older completions API).
            if (choice.TryGetProperty("text", out var t) &&
                t.ValueKind == JsonValueKind.String)
            {
                var s = t.GetString();
                if (!string.IsNullOrEmpty(s)) return s;
            }
        }
        // Anthropic-shape (OpenRouter proxies Anthropic models with this envelope).
        if (root.TryGetProperty("content", out var contentArr) &&
            contentArr.ValueKind == JsonValueKind.Array)
        {
            foreach (var part in contentArr.EnumerateArray())
                if (part.TryGetProperty("text", out var pt) && pt.ValueKind == JsonValueKind.String)
                    return pt.GetString() ?? string.Empty;
        }
        // Surface the unparsed body so the user sees WHY they got an empty reply.
        throw new InvalidOperationException(
            $"{DisplayName} returned an unrecognised response shape: {AiHttp.Snippet(body)}");
    }

    protected virtual void ApplyAuthHeader(HttpRequestMessage msg, AiProviderConfig cfg)
    {
        // Trim before use: users routinely paste keys from password managers
        // that append a newline, which turns the Authorization value into
        // "Bearer sk-…\n" and gets the request rejected with 401 by every
        // provider. This is the second-most-common "AI stopped working" cause
        // after the key being for the wrong provider entirely.
        var key = cfg.ApiKey?.Trim();
        if (!string.IsNullOrEmpty(key))
            msg.Headers.Authorization = new AuthenticationHeaderValue("Bearer", key);
    }

    protected virtual string ResolveChatUrl(AiProviderConfig cfg)
        => string.IsNullOrWhiteSpace(cfg.BaseUrl) ? DefaultChatUrl : Combine(cfg.BaseUrl!, DefaultChatPath);

    protected virtual string ResolveModelsUrl(AiProviderConfig cfg)
        => string.IsNullOrWhiteSpace(cfg.BaseUrl) ? DefaultModelsUrl : Combine(cfg.BaseUrl!, DefaultModelsPath);

    protected virtual string DefaultChatPath   => "/v1/chat/completions";
    protected virtual string DefaultModelsPath => "/v1/models";

    private static string Combine(string baseUrl, string path)
        => baseUrl.TrimEnd('/') + "/" + path.TrimStart('/');

    private static string Sniff(byte[] img)
    {
        if (img.Length >= 3 && img[0] == 0xFF && img[1] == 0xD8 && img[2] == 0xFF) return "image/jpeg";
        if (img.Length >= 8 && img[0] == 0x89 && img[1] == 0x50 && img[2] == 0x4E && img[3] == 0x47)
            return "image/png";
        return "image/jpeg";
    }
}

/// <summary>Shared HttpClient with a 120s timeout and a UA. Owned here so the
/// connection pool is reused across providers.</summary>
internal static class AiHttp
{
    public static readonly HttpClient Client = Build();

    private static HttpClient Build()
    {
        var c = new HttpClient { Timeout = TimeSpan.FromSeconds(120) };
        c.DefaultRequestHeaders.UserAgent.ParseAdd("ScanMaster/2.12 (+https://github.com/DeenadayalanMoodley/ScanMaster-releases)");
        return c;
    }

    public static string Snippet(string body, int max = 240)
        => body.Length <= max ? body : body[..max] + "…";
}
