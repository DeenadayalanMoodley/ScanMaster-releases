namespace ScanMaster.Core.Ai;

public sealed class OpenAiProvider : OpenAiCompatibleProvider
{
    public override string Key         => AiProviderKeys.OpenAi;
    public override string DisplayName => "OpenAI";

    protected override string DefaultChatUrl   => "https://api.openai.com/v1/chat/completions";
    protected override string DefaultModelsUrl => "https://api.openai.com/v1/models";
}
