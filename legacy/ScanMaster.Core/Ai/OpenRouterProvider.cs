namespace ScanMaster.Core.Ai;

/// <summary>OpenRouter — meta-provider that proxies many LLMs (including vision
/// models) behind a single OpenAI-compatible API.</summary>
public sealed class OpenRouterProvider : OpenAiCompatibleProvider
{
    public override string Key         => AiProviderKeys.OpenRouter;
    public override string DisplayName => "OpenRouter";

    protected override string DefaultChatUrl   => "https://openrouter.ai/api/v1/chat/completions";
    protected override string DefaultModelsUrl => "https://openrouter.ai/api/v1/models";

    protected override string DefaultChatPath   => "/api/v1/chat/completions";
    protected override string DefaultModelsPath => "/api/v1/models";
}
