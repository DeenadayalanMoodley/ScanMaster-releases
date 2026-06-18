// Provider abstraction for chat-completion LLMs. Implementations live next to
// this file (OpenAiProvider, AnthropicProvider, GeminiProvider, MistralProvider,
// OpenRouterProvider, OllamaProvider).
//
// The shared static HttpClient (120s timeout) is owned by AiProviderRegistry so
// every provider gets one connection pool.

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ai;

public interface IAiProvider
{
    /// <summary>Stable lower-case identifier (e.g. "openai") — used as the
    /// settings key suffix and the value of prefs.ai_provider.</summary>
    string Key { get; }

    /// <summary>Human-readable name shown in Preferences ▸ AI.</summary>
    string DisplayName { get; }

    /// <summary>True when the provider needs an API key field in the UI.</summary>
    bool RequiresApiKey { get; }

    /// <summary>True when the provider needs an explicit Base URL / host field
    /// (e.g. Ollama). When false, an internal default endpoint is used.</summary>
    bool RequiresBaseUrl { get; }

    /// <summary>True when at least one of the provider's models can accept
    /// image inputs (used by the Describe-images flow).</summary>
    bool SupportsVision { get; }

    /// <summary>Fetches the list of model names available to the supplied
    /// credentials. Throws on auth / network failure so the UI can surface it.</summary>
    Task<IReadOnlyList<string>> ListModelsAsync(AiProviderConfig cfg, CancellationToken ct = default);

    /// <summary>Sends a chat-completion request and returns the assistant's text.</summary>
    Task<string> CompleteAsync(AiCompletionRequest req, AiProviderConfig cfg, CancellationToken ct = default);

    /// <summary>Sends a multi-modal request with one or more JPEG/PNG images
    /// (raw bytes, base64-encoded internally). Default implementation throws
    /// NotSupportedException — only providers with SupportsVision = true
    /// override it.</summary>
    Task<string> CompleteWithImagesAsync(AiCompletionRequest req,
        IReadOnlyList<byte[]> images, AiProviderConfig cfg, CancellationToken ct = default)
        => throw new NotSupportedException($"{DisplayName} does not support vision input.");
}
