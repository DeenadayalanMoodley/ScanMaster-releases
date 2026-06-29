// HuggingFace Inference (router) — OpenAI-compatible chat completions at
//   https://router.huggingface.co/v1/chat/completions
// Auth header: "Authorization: Bearer hf_…".
// The model field is a HuggingFace repo path, e.g.
//   Qwen/Qwen2-VL-7B-Instruct          (vision/OCR)
//   deepseek-ai/DeepSeek-OCR           (OCR)
//   stepfun-ai/GOT-OCR2_0              (OCR)
//   meta-llama/Llama-3.3-70B-Instruct  (chat)
//
// Model discovery uses the HuggingFace search API instead of /v1/models
// (which the router does not expose) and filters to vision-capable
// (image-text-to-text) models that have the Inference API enabled.

using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public sealed class HuggingFaceProvider : OpenAiCompatibleProvider
{
    public override string Key             => AiProviderKeys.HuggingFace;
    public override string DisplayName     => "HuggingFace Inference";

    protected override string DefaultChatUrl   => "https://router.huggingface.co/v1/chat/completions";
    protected override string DefaultModelsUrl => "https://huggingface.co/api/models";

    public override async Task<IReadOnlyList<string>> ListModelsAsync(
        AiProviderConfig cfg, CancellationToken ct = default)
    {
        // Vision-capable models with hosted Inference enabled, sorted by popularity.
        // Limited to 50 to keep the dropdown manageable — users can also type any
        // repo path directly into the editable combo if it's not in the list.
        const string url = "https://huggingface.co/api/models"
                         + "?pipeline_tag=image-text-to-text"
                         + "&inference_provider=hf-inference"
                         + "&sort=downloads&direction=-1&limit=50";

        using var req = new HttpRequestMessage(HttpMethod.Get, url);
        ApplyAuthHeader(req, cfg);

        using var resp = await AiHttp.Client.SendAsync(req, ct).ConfigureAwait(false);
        var body = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
        if (!resp.IsSuccessStatusCode)
            throw new HttpRequestException(
                $"HuggingFace models list HTTP {(int)resp.StatusCode}: {AiHttp.Snippet(body)}");

        using var doc = JsonDocument.Parse(body);
        if (doc.RootElement.ValueKind != JsonValueKind.Array) return System.Array.Empty<string>();

        var list = new List<string>();
        foreach (var item in doc.RootElement.EnumerateArray())
            if (item.TryGetProperty("id", out var id))
                list.Add(id.GetString() ?? "");
        return list.Where(s => !string.IsNullOrWhiteSpace(s)).Distinct().OrderBy(s => s).ToList();
    }
}
