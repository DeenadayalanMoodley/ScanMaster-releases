// Anthropic Messages API. Differences from OpenAI:
//   • Endpoint is /v1/messages, not /v1/chat/completions.
//   • Auth header is x-api-key (not Authorization: Bearer).
//   • Required header: anthropic-version: 2023-06-01.
//   • System prompt is a top-level field, NOT a message with role "system".
//   • Response shape is { content: [{ type: "text", text: "..." }, ...] }.
//   • Vision content blocks use base64-encoded source.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public sealed class AnthropicProvider : IAiProvider
{
    public string Key             => AiProviderKeys.Anthropic;
    public string DisplayName     => "Anthropic Claude";
    public bool   RequiresApiKey  => true;
    public bool   RequiresBaseUrl => false;
    public bool   SupportsVision  => true;

    private const string ChatUrl   = "https://api.anthropic.com/v1/messages";
    private const string ModelsUrl = "https://api.anthropic.com/v1/models";
    private const string ApiVersion = "2023-06-01";

    public async Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default)
    {
        using var msg = new HttpRequestMessage(HttpMethod.Get, ModelsUrl);
        msg.Headers.Add("x-api-key", cfg.ApiKey ?? "");
        msg.Headers.Add("anthropic-version", ApiVersion);

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Anthropic models HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var list = new List<string>();
        if (doc.RootElement.TryGetProperty("data", out var data) && data.ValueKind == JsonValueKind.Array)
            foreach (var item in data.EnumerateArray())
                if (item.TryGetProperty("id", out var id))
                    list.Add(id.GetString() ?? "");
        return list.Where(s => !string.IsNullOrWhiteSpace(s)).Distinct().OrderByDescending(s => s).ToList();
    }

    public Task<string> CompleteAsync(AiCompletionRequest req, AiProviderConfig cfg, CancellationToken ct = default)
        => PostMessagesAsync(BuildTextBody(req, cfg), cfg, ct);

    public Task<string> CompleteWithImagesAsync(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg, CancellationToken ct = default)
        => PostMessagesAsync(BuildVisionBody(req, images, cfg), cfg, ct);

    private static string BuildTextBody(AiCompletionRequest req, AiProviderConfig cfg)
    {
        var body = new
        {
            model       = cfg.Model,
            max_tokens  = req.MaxTokens,
            temperature = req.Temperature,
            system      = req.SystemPrompt,
            messages    = new[] { new { role = "user", content = req.UserPrompt } },
        };
        return JsonSerializer.Serialize(body);
    }

    private static string BuildVisionBody(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg)
    {
        var content = new List<object>();
        foreach (var img in images)
        {
            content.Add(new
            {
                type   = "image",
                source = new
                {
                    type       = "base64",
                    media_type = Sniff(img),
                    data       = Convert.ToBase64String(img),
                },
            });
        }
        content.Add(new { type = "text", text = req.UserPrompt });

        var body = new
        {
            model       = cfg.Model,
            max_tokens  = req.MaxTokens,
            temperature = req.Temperature,
            system      = req.SystemPrompt,
            messages    = new object[] { new { role = "user", content = content.ToArray() } },
        };
        return JsonSerializer.Serialize(body);
    }

    private async Task<string> PostMessagesAsync(string json, AiProviderConfig cfg, CancellationToken ct)
    {
        using var msg = new HttpRequestMessage(HttpMethod.Post, ChatUrl)
        {
            Content = new StringContent(json, Encoding.UTF8, "application/json"),
        };
        msg.Headers.Add("x-api-key", cfg.ApiKey ?? "");
        msg.Headers.Add("anthropic-version", ApiVersion);

        using var resp = await AiHttp.Client.SendAsync(msg, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException($"Anthropic HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        var sb = new StringBuilder();
        foreach (var block in doc.RootElement.GetProperty("content").EnumerateArray())
            if (block.TryGetProperty("type", out var t) && t.GetString() == "text"
                && block.TryGetProperty("text", out var txt))
                sb.Append(txt.GetString());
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
