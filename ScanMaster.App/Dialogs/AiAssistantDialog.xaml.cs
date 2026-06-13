// AI Assistant — sends text to an OpenAI-compatible chat completions endpoint.
// Users can configure the endpoint (OpenAI, local LLM, Azure OpenAI, etc.)
// and use quick actions or custom prompts.

using System;
using System.Net.Http;
using System.Text;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.Core.Logging;

namespace ScanMaster.App.Dialogs;

public partial class AiAssistantDialog : Window
{
    private readonly string _selectedText;
    private CancellationTokenSource? _cts;
    private static readonly HttpClient _http = new() { Timeout = TimeSpan.FromSeconds(120) };

    /// <summary>The AI response text, ready to insert or replace.</summary>
    public string? ResultText { get; private set; }

    /// <summary>True = replace selection; false = insert at cursor.</summary>
    public bool ReplaceMode { get; private set; }

    public AiAssistantDialog(string selectedText, string? savedEndpoint = null, string? savedApiKey = null)
    {
        InitializeComponent();
        _selectedText = selectedText;

        if (!string.IsNullOrEmpty(savedEndpoint)) EndpointBox.Text = savedEndpoint;
        if (!string.IsNullOrEmpty(savedApiKey))    ApiKeyBox.Password = savedApiKey;

        Loaded += (_, _) => PromptBox.Focus();
    }

    private void QuickAction_Click(object sender, RoutedEventArgs e)
    {
        if (sender is System.Windows.Controls.Button btn && btn.Tag is string prompt)
        {
            PromptBox.Text = prompt;
            _ = SendRequestAsync(prompt);
        }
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

    private async Task SendRequestAsync(string systemPrompt)
    {
        var endpoint = EndpointBox.Text.Trim();
        var apiKey   = ApiKeyBox.Password.Trim();

        if (string.IsNullOrEmpty(endpoint))
        {
            StatusText.Text = "Please enter an API endpoint URL.";
            return;
        }

        if (string.IsNullOrEmpty(_selectedText))
        {
            StatusText.Text = "No text selected. Select text in the document first.";
            return;
        }

        _cts?.Cancel();
        _cts = new CancellationTokenSource();

        ResponseBox.Text = "";
        StatusText.Text = "Sending request...";
        ReplaceBtn.IsEnabled = false;
        InsertBtn.IsEnabled  = false;

        try
        {
            var requestBody = new
            {
                model = "gpt-3.5-turbo",
                messages = new[]
                {
                    new { role = "system", content = "You are a helpful writing assistant. Respond only with the processed text, no explanations." },
                    new { role = "user", content = $"{systemPrompt}\n\n{_selectedText}" },
                },
                max_tokens = 2048,
                temperature = 0.3,
            };

            var json = JsonSerializer.Serialize(requestBody);
            var content = new StringContent(json, Encoding.UTF8, "application/json");

            using var request = new HttpRequestMessage(HttpMethod.Post, endpoint);
            request.Content = content;
            if (!string.IsNullOrEmpty(apiKey))
                request.Headers.Add("Authorization", $"Bearer {apiKey}");

            var resp = await _http.SendAsync(request, _cts.Token);
            var respJson = await resp.Content.ReadAsStringAsync(_cts.Token);

            if (!resp.IsSuccessStatusCode)
            {
                StatusText.Text = $"API error: HTTP {(int)resp.StatusCode}. {respJson[..Math.Min(200, respJson.Length)]}";
                return;
            }

            using var doc = JsonDocument.Parse(respJson);
            var choices = doc.RootElement.GetProperty("choices");
            var message = choices[0].GetProperty("message").GetProperty("content").GetString() ?? "";

            ResponseBox.Text = message;
            ResultText = message;
            ReplaceBtn.IsEnabled = true;
            InsertBtn.IsEnabled  = true;

            // Token usage
            if (doc.RootElement.TryGetProperty("usage", out var usage))
            {
                var total = usage.GetProperty("total_tokens").GetInt32();
                StatusText.Text = $"Response received. Tokens used: {total}.";
            }
            else
            {
                StatusText.Text = "Response received.";
            }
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
