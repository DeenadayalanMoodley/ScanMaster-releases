// Common record types shared by all IAiProvider implementations.

using System.Collections.Generic;

namespace ScanMaster.Core.Ai;

/// <summary>Provider-specific connection settings — the API key (where required),
/// an optional base URL override (Ollama host, OpenAI-compatible re-routing), and
/// the chosen model name.</summary>
public sealed record AiProviderConfig(string? ApiKey, string? BaseUrl, string Model);

/// <summary>A prompt to send to the provider. Image inputs (for vision) are
/// passed separately via <see cref="IAiProvider.CompleteWithImagesAsync"/>.</summary>
public sealed record AiCompletionRequest(
    string SystemPrompt,
    string UserPrompt,
    double Temperature = 0.1,
    int MaxTokens = 4096);

public static class AiProviderKeys
{
    public const string OpenAi     = "openai";
    public const string Anthropic  = "anthropic";
    public const string Gemini     = "gemini";
    public const string Mistral    = "mistral";
    public const string OpenRouter  = "openrouter";
    public const string Ollama      = "ollama";
    public const string OllamaCloud = "ollama_cloud";
    public const string HuggingFace = "huggingface";

    public static IReadOnlyList<string> All { get; } = new[]
    {
        OpenAi, Anthropic, Gemini, Mistral, OpenRouter, Ollama, OllamaCloud, HuggingFace
    };
}
