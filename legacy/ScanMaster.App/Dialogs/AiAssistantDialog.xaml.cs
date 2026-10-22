// AI Assistant — sends text to the configured AI provider for the quick actions
// (Summarise / Simplify / Formalise / Fix Grammar / Expand / Translate) or a
// free-form custom prompt. Provider, model, and key are picked up from the
// Preferences ▸ AI tab via the IAiProvider abstraction so all six providers
// (OpenAI, Anthropic, Gemini, Mistral, OpenRouter, Ollama) work uniformly.

using System;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class AiAssistantDialog : Window
{
    private readonly string _selectedText;
    private readonly bool _hadSelection;
    private readonly PreferencesDb _prefs;
    private readonly Brush _defaultStatusBrush;
    private CancellationTokenSource? _cts;

    /// <summary>The AI response text, ready to insert or replace.</summary>
    public string? ResultText { get; private set; }

    /// <summary>True = replace selection; false = insert at cursor.</summary>
    public bool ReplaceMode { get; private set; }

    public AiAssistantDialog(string selectedText, PreferencesDb prefs)
    {
        _selectedText = selectedText;
        _hadSelection = !string.IsNullOrEmpty(selectedText);
        _prefs        = prefs;
        InitializeComponent();
        _defaultStatusBrush = StatusText.Foreground;
        HelpDialog.BindF1(this, "ai_assistant");
        Loaded += (_, _) =>
        {
            UpdateProviderInfo();
            if (_hadSelection)
            {
                PromptBox.Text = _selectedText;
                PromptBox.SelectAll();
            }
            PromptBox.Focus();
        };
    }

    private void Window_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && Keyboard.Modifiers == ModifierKeys.Control)
        {
            e.Handled = true;
            Send_Click(sender, e);
        }
        else if (e.Key == Key.Escape)
        {
            e.Handled = true;
            Close();
        }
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
            var existing = PromptBox.Text;
            var combined = string.IsNullOrEmpty(existing) ? prompt : $"{prompt}\n\n{existing}";
            PromptBox.Text = combined;
            _ = SendRequestAsync(combined);
        }
    }

    /// <summary>Converts any mix of "\r\n", "\r", and "\n" line endings to
    /// Windows "\r\n" and collapses consecutive breaks to a single "\r\n"
    /// so the WPF TextBox never contains a blank line. Users report that
    /// blank lines make NVDA re-announce the previous non-empty line as
    /// context, which sounds like the line is being read twice.</summary>
    private static string NormaliseForTextBox(string? text)
    {
        if (string.IsNullOrEmpty(text)) return string.Empty;
        var s = text.Replace("\r\n", "\n").Replace('\r', '\n');
        while (s.Contains("\n\n")) s = s.Replace("\n\n", "\n");
        return s.Replace("\n", "\r\n");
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
        ReplaceBtn.IsEnabled = false;
        InsertBtn.IsEnabled  = false;

        BusyBar.Visibility     = Visibility.Visible;
        SendBtn.IsEnabled      = false;
        StatusText.Foreground  = _defaultStatusBrush;
        StatusText.Text        = $"Waiting for {provider.DisplayName} ({cfg.Model})…";

        try
        {
            // The prompt box is now the single source of truth for what gets
            // sent — it's pre-filled with any editor selection on open, and
            // Quick Action buttons prepend their instruction into it, so
            // userPrompt already contains everything the user wants sent.
            const string systemPrompt =
                "You are a helpful writing/research assistant. If the user's " +
                "message contains a block of text to transform, apply their " +
                "instruction to it; otherwise answer their question directly.";

            var req = new AiCompletionRequest(
                SystemPrompt: systemPrompt,
                UserPrompt:   userPrompt,
                Temperature:  0.3,
                MaxTokens:    2048);
            var reply = await provider.CompleteAsync(req, cfg, _cts.Token).ConfigureAwait(true);

            // Normalise line endings before display. LLMs return Unix-style
            // "\n" (and often "\n\n" between paragraphs), which WPF's TextBox
            // treats as two separate line breaks — that shows up in NVDA as
            // a blank line the previous content is re-read as context. Force
            // Windows-style "\r\n" AND collapse runs to a single "\r\n" so
            // there is never a blank line to double-read.
            ResponseBox.Text     = NormaliseForTextBox(reply);
            ResultText           = reply;
            // Replace only makes sense when the editor originally had a
            // selection to replace.
            ReplaceBtn.IsEnabled = _hadSelection;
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
            StatusText.Foreground = Brushes.Firebrick;
            StatusText.Text       = $"Request failed: {ex.Message}";
        }
        finally
        {
            BusyBar.Visibility = Visibility.Collapsed;
            SendBtn.IsEnabled  = true;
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
