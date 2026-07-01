// AI-backed thesaurus fallback. WordNet ships with excellent coverage for common
// English but returns nothing for rare / technical / multi-word / proper-noun
// queries — in those cases we fall back to whichever LLM the user has already
// configured in Preferences ▸ AI. Reuses the existing IAiProvider plumbing so
// no new credentials are required.
//
// Design inspired by Quill's core/ai/thesaurus.py (GPL — pattern only, no code).

using System;
using System.Collections.Generic;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ai;

public sealed record ThesaurusResult(
    IReadOnlyList<string> Synonyms,
    IReadOnlyList<string> Antonyms);

public static class AiThesaurus
{
    private const string SystemPrompt =
        "You are a concise thesaurus. Reply ONLY with a JSON object of the form " +
        "{\"synonyms\":[\"word\",...],\"antonyms\":[\"word\",...]} — no prose, " +
        "no code fences, no explanation. Return at most 15 synonyms and 10 " +
        "antonyms. If a category has no entries, use an empty array. Preserve " +
        "the part of speech implied by the input word.";

    /// <summary>Look up synonyms/antonyms for a word using the configured AI
    /// provider. Returns null if AI is disabled, unconfigured, or fails —
    /// callers should treat null as "no fallback available" rather than an
    /// error.</summary>
    public static async Task<ThesaurusResult?> LookupAsync(
        string word, PreferencesDb prefs, CancellationToken ct = default)
    {
        if (string.IsNullOrWhiteSpace(word)) return null;
        if (!prefs.GetSettingBool("prefs.ai_enabled", false)) return null;

        var providerKey = prefs.GetSetting("prefs.ai_provider");
        if (string.IsNullOrEmpty(providerKey)) return null;
        var provider = AiProviderRegistry.Get(providerKey);
        if (provider is null) return null;

        var model = prefs.GetSetting("prefs.ai_model");
        if (string.IsNullOrWhiteSpace(model)) return null;

        var apiKey = prefs.GetSetting($"prefs.ai_api_key_{providerKey}");
        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(apiKey)) return null;

        var baseUrl = providerKey == AiProviderKeys.Ollama
            ? (prefs.GetSetting("prefs.ai_ollama_host") ?? "http://localhost:11434")
            : null;

        var cfg = new AiProviderConfig(ApiKey: apiKey, BaseUrl: baseUrl, Model: model);
        var req = new AiCompletionRequest(
            SystemPrompt: SystemPrompt,
            UserPrompt:   $"Thesaurus lookup for: {word}",
            Temperature:  0.2,
            MaxTokens:    512);

        string reply;
        try { reply = await provider.CompleteAsync(req, cfg, ct).ConfigureAwait(false); }
        catch { return null; }

        return Parse(reply);
    }

    /// <summary>Extract the JSON object from an LLM reply. LLMs sometimes wrap
    /// the payload in markdown code fences or a leading prose sentence despite
    /// the system prompt, so we search for the first '{' … matching '}'.</summary>
    internal static ThesaurusResult? Parse(string? reply)
    {
        if (string.IsNullOrWhiteSpace(reply)) return null;
        var start = reply.IndexOf('{');
        var end   = reply.LastIndexOf('}');
        if (start < 0 || end <= start) return null;
        var json = reply.Substring(start, end - start + 1);

        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            var syn = ReadStringArray(root, "synonyms");
            var ant = ReadStringArray(root, "antonyms");
            if (syn.Count == 0 && ant.Count == 0) return null;
            return new ThesaurusResult(syn, ant);
        }
        catch
        {
            return null;
        }
    }

    private static IReadOnlyList<string> ReadStringArray(JsonElement obj, string name)
    {
        var list = new List<string>();
        if (obj.ValueKind != JsonValueKind.Object) return list;
        if (!obj.TryGetProperty(name, out var arr) || arr.ValueKind != JsonValueKind.Array)
            return list;
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var item in arr.EnumerateArray())
        {
            if (item.ValueKind != JsonValueKind.String) continue;
            var s = item.GetString()?.Trim();
            if (!string.IsNullOrEmpty(s) && seen.Add(s)) list.Add(s);
        }
        return list;
    }
}
