// Wraps any vision-capable AI provider (Ollama, OpenRouter, OpenAI, Anthropic,
// Gemini, Ollama Cloud, …) as an OCR engine. Calls CompleteWithImagesAsync
// with a fixed OCR system prompt. The provider/model/key come from the AI
// preferences (prefs.ai_provider, prefs.ai_model, prefs.ai_api_key_<key>),
// so configuring AI features also configures this engine.
//
// Strengths: handles handwriting, low-quality scans, and natural-language
// context. Weaknesses: loses precise layout, slow, no per-word bounding
// boxes (returns OcrWord.Empty so layout-aware consumers fall back to
// whole-page text only).

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ocr.Cloud;

public sealed class LlmVisionOcrEngine : IOcrEngine
{
    private const string DefaultPrompt =
        "Transcribe all visible text from this image as plain text. " +
        "Preserve line breaks and paragraph structure. " +
        "Do not add commentary, explanations, or markdown formatting. " +
        "If the image contains no text, return an empty string.";

    private readonly PreferencesDb _db;

    public LlmVisionOcrEngine(PreferencesDb db) { _db = db; }

    public string Name => "AI Vision (uses AI provider)";

    public bool Available
    {
        get
        {
            var provider = ResolveProvider();
            if (provider is null || !provider.SupportsVision) return false;
            if (provider.RequiresApiKey)
            {
                var key = _db.GetSetting($"prefs.ai_api_key_{provider.Key}");
                if (string.IsNullOrWhiteSpace(key)) return false;
            }
            return true;
        }
    }

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        var provider = ResolveProvider()
            ?? throw new InvalidOperationException("No AI provider configured. Set one on the AI tab.");
        if (!provider.SupportsVision)
            throw new InvalidOperationException($"{provider.DisplayName} does not support vision input.");

        var apiKey = _db.GetSetting($"prefs.ai_api_key_{provider.Key}");
        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(apiKey))
            throw new InvalidOperationException($"API key for {provider.DisplayName} is not set.");

        var model = _db.GetSetting("prefs.ai_model");
        if (string.IsNullOrWhiteSpace(model))
            throw new InvalidOperationException("No AI model selected. Set one on the AI tab.");

        var baseUrl = provider.RequiresBaseUrl
            ? _db.GetSetting("prefs.ai_ollama_host")
            : null;

        var cfg = new AiProviderConfig(apiKey, baseUrl, model);
        var prompt = _db.GetSetting("prefs.ocr_llm_vision_prompt");
        if (string.IsNullOrWhiteSpace(prompt)) prompt = DefaultPrompt;

        var req = new AiCompletionRequest(
            SystemPrompt: prompt,
            UserPrompt:   "Transcribe the text in the attached image.",
            Temperature:  0.0,
            MaxTokens:    4096);

        var text = await provider.CompleteWithImagesAsync(req, new[] { imageBytes }, cfg, ct)
                                 .ConfigureAwait(false);
        return new OcrResult(text?.Trim() ?? string.Empty, Array.Empty<OcrWord>());
    }

    private IAiProvider? ResolveProvider()
    {
        var key = _db.GetSetting("prefs.ai_provider") ?? AiProviderKeys.OpenAi;
        return AiProviderRegistry.Get(key);
    }
}
