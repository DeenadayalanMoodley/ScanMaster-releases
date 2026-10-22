namespace ScanMaster.Core.Ai;

public sealed class MistralProvider : OpenAiCompatibleProvider
{
    public override string Key         => AiProviderKeys.Mistral;
    public override string DisplayName => "Mistral AI";

    // Pixtral models support vision; smaller LLM-only models reject image input
    // and the provider will surface the API error if the user picks one.
    public override bool SupportsVision => true;

    protected override string DefaultChatUrl   => "https://api.mistral.ai/v1/chat/completions";
    protected override string DefaultModelsUrl => "https://api.mistral.ai/v1/models";
}
