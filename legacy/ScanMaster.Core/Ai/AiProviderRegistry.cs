// Single source of truth for available LLM providers. The UI lists All; the
// proofread service and AI assistant resolve by Get(key).

using System.Collections.Generic;
using System.Linq;

namespace ScanMaster.Core.Ai;

public static class AiProviderRegistry
{
    public static IReadOnlyList<IAiProvider> All { get; } = new IAiProvider[]
    {
        new OpenAiProvider(),
        new AnthropicProvider(),
        new GeminiProvider(),
        new MistralProvider(),
        new OpenRouterProvider(),
        new OllamaProvider(),
        new OllamaCloudProvider(),
        new HuggingFaceProvider(),
    };

    public static IAiProvider? Get(string key)
        => All.FirstOrDefault(p => p.Key.Equals(key, System.StringComparison.OrdinalIgnoreCase));

    public static IEnumerable<IAiProvider> VisionCapable => All.Where(p => p.SupportsVision);
}
