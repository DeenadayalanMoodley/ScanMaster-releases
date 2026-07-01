// AI Assistant — sends text to the configured AI provider for the quick actions
// (Summarise / Simplify / Formalise / Fix Grammar / Expand / Translate) or a
// free-form custom prompt. Provider, model, and key are picked up from the
// Preferences ▸ AI tab via the IAiProvider abstraction so all six providers
// (OpenAI, Anthropic, Gemini, Mistral, OpenRouter, Ollama) work uniformly.

using System;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class AiAssistantDialog : Window
{
    private readonly string _selectedText;
    private readonly PreferencesDb _prefs;
    private CancellationTokenSource? _cts;

    /// <summary>The AI response text, ready to insert or replace.</summary>
    public string? ResultText { get; private set; }

    /// <summary>True = replace selection; false = insert at cursor.</summary>
    public bool ReplaceMode { get; private set; }

    public AiAssistantDialog(string selectedText, PreferencesDb prefs)
    {
        _selectedText = selectedText;
        _prefs        = prefs;
        InitializeComponent();
        HelpDialog.BindF1(this, "ai_assistant");
        Loaded += (_, _) =>
        {
            UpdateProviderInfo();
            PromptBox.Focus();
        };
    }

    private void UpdateProviderInfo()
    {
        var providerKey = _prefs.GetSetting("prefs.ai_provider") ?? AiProviderKeys.OpenAi;
        var provider    = AiProviderRegistry.Get(providerKey);
        var model       = _prefs.GetSetting("prefs.ai_model") ?? "(no model selected)";
        if (provider is null)
            ProviderInfo.Text = "Provider not configured. Open Preferences ▸ AI to set one up.";
        else
            ProviderInfo.Text = $"Provider: {provider.DisplayName}    Model: {model}";
    }

    private void QuickAction_Click(object sender, RoutedEventArgs e)
    {
        if (sender is System.Windows.Controls.Button btn && btn.Tag is string prompt)
        {
            PromptBox.Text = prompt;
            _ = SendRequestAsync(prompt);
        }
    }

    private void Clear_Click(object sender, RoutedEventArgs e)
    {
        PromptBox.Clear();
        PromptBox.Focus();
        StatusText.Text = "Prompt cleared.";
    }

    private void Send_Click(object sender, RoutedEventArgs e)
    {
        var prompt = PromptBox.Text.Trim();
        if (string.IsNullOrEmpty(prompt))
        {
            MessageBox.Show("Enter a prompt.", "AI Assistant",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        _ = SendRequestAsync(prompt);
    }

    private async Task SendRequestAsync(string userPrompt)
    {
        if (!_prefs.GetSettingBool("prefs.ai_enabled", false))
        {
            StatusText.Text = "AI is disabled. Enable it in Preferences ▸ AI.";
            return;
        }

        var providerKey = _prefs.GetSetting("prefs.ai_provider") ?? AiProviderKeys.OpenAi;
        var provider    = AiProviderRegistry.Get(providerKey);
        if (provider is null)
        {
            StatusText.Text = $"Provider '{providerKey}' not recognised. Open Preferences ▸ AI.";
            return;
        }

        var cfg = new AiProviderConfig(
            ApiKey: _prefs.GetSetting($"prefs.ai_api_key_{providerKey}"),
            BaseUrl: providerKey == AiProviderKeys.Ollama
                ? (_prefs.GetSetting("prefs.ai_ollama_host") ?? "http://localhost:11434")
                : null,
            Model: _prefs.GetSetting("prefs.ai_model") ?? "");

        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(cfg.ApiKey))
        {
            StatusText.Text = $"{provider.DisplayName} API key not configured.";
            return;
        }
        if (string.IsNullOrWhiteSpace(cfg.Model))
        {
            StatusText.Text = "No model selected. Open Preferences ▸ AI and click Refresh models.";
            return;
        }

        _cts?.Cancel();
        _cts = new CancellationTokenSource();

        ResponseBox.Text = "";
        StatusText.Text  = $"Sending request to {provider.DisplayName}…";
        ReplaceBtn.IsEnabled = false;
        InsertBtn.IsEnabled  = false;

        try
        {
            // When document text is selected, the AI Assistant transforms it
            // (Summarise/Simplify/etc.). When nothing is selected, the prompt
            // is sent as a stand-alone question — useful for free-form queries
            // like "Outline the structure of a lab report". Previously the
            // dialog refused with a silent "No text selected" status, which
            // looked like a broken Send button to users.
            string systemPrompt;
            string fullUserPrompt;
            if (!string.IsNullOrEmpty(_selectedText))
            {
                systemPrompt   = "You are a helpful writing assistant. Respond only with the processed text, no explanations.";
                fullUserPrompt = $"{userPrompt}\n\n{_selectedText}";
            }
            else
            {
                systemPrompt   = "You are a helpful assistant. Answer the user's question clearly and concisely.";
                fullUserPrompt = userPrompt;
            }

            var req = new AiCompletionRequest(
                SystemPrompt: systemPrompt,
                UserPrompt:   fullUserPrompt,
                Temperature:  0.3,
                MaxTokens:    2048);
            var reply = await provider.CompleteAsync(req, cfg, _cts.Token).ConfigureAwait(true);

            ResponseBox.Text     = reply;
            ResultText           = reply;
            // Replace only makes sense when there's a selection to replace.
            ReplaceBtn.IsEnabled = !string.IsNullOrEmpty(_selectedText);
            InsertBtn.IsEnabled  = true;
            StatusText.Text      = $"Response received from {provider.DisplayName}.";
        }
        catch (TaskCanceledException)
        {
            StatusText.Text = "Request cancelled.";
        }
        catch (Exception ex)
        {
            AppLogger.Warn("AI", "Request failed: {0}", ex.Message);
            StatusText.Text = $"Request failed: {ex.Message}";
        }
    }

    private void Replace_Click(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(ResultText))
        {
            ReplaceMode = true;
            DialogResult = true;
        }
    }

    private void Insert_Click(object sender, RoutedEventArgs e)
    {
        if (!string.IsNullOrEmpty(ResultText))
        {
            ReplaceMode = false;
            DialogResult = true;
        }
    }
}
