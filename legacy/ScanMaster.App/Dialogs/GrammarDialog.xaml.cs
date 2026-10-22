// Grammar Check dialog — uses the LanguageTool API (public or self-hosted).
// Falls back to built-in simple pattern checks if the server is unreachable.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Logging;

namespace ScanMaster.App.Dialogs;

/// <summary>Phase 6 (Tier 2): the editor-touching part of this dialog
/// (live selection-follows-issue while browsing) is ported to the native
/// editor's plain character offsets -- and turns out SIMPLER than the old
/// WPF version, not just swapped. The old code needed a DocumentTextMap to
/// translate a checker-relative offset back to a WPF TextPointer range
/// while skipping invisible image-alt-text runs (which would otherwise
/// shift offsets); the native editor's own GetTextRange/Select already
/// operate in the exact same plain-text coordinate space the grammar
/// checker's offsets are computed in (no invisible runs to account for),
/// so no map/translation layer is needed at all. <paramref name="baseOffset"/>
/// is 0 when checking the whole document, or the selection's start offset
/// when checking just a selection -- added to every issue's own
/// (checker-relative) offset to get the real document position.</summary>
public partial class GrammarDialog : Window
{
    private readonly string _text;
    private readonly string _lang;
    private readonly Editor.RichEdit.ScanMasterRichEditBox? _editor;
    private readonly int _baseOffset;
    private readonly List<GrammarIssue> _issues = new();
    private static readonly HttpClient _http = new() { Timeout = TimeSpan.FromSeconds(30) };

    /// <summary>Returns applied corrections as (offset, length, replacement) tuples.
    /// Offsets are relative to <see cref="_baseOffset"/> (the same convention
    /// the whole dialog uses), NOT necessarily absolute document offsets --
    /// the caller adds baseOffset itself when applying them.</summary>
    public List<(int Offset, int Length, string Replacement)> AppliedFixes { get; } = new();

    public GrammarDialog(string text, string lang = "en-US", string? serverUrl = null,
        Editor.RichEdit.ScanMasterRichEditBox? editor = null, int baseOffset = 0)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "grammar_check");
        _text   = text;
        _lang   = lang;
        _editor = editor;
        _baseOffset = baseOffset;
        if (!string.IsNullOrWhiteSpace(serverUrl)) ServerBox.Text = serverUrl;
        TextPreview.Text = text.Length > 2000 ? text[..2000] + "..." : text;
    }

    private record GrammarIssue(
        string Message, string Context, string Suggestion,
        int Offset, int Length, string Replacement);

    private async void Check_Click(object sender, RoutedEventArgs e)
    {
        IssueList.Items.Clear();
        _issues.Clear();
        StatusText.Text = "Checking grammar...";

        try
        {
            var serverUrl = ServerBox.Text.Trim();
            await CheckWithLanguageToolAsync(serverUrl);
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Grammar", "LanguageTool failed: {0}", ex.Message);
            StatusText.Text = $"LanguageTool unavailable: {ex.Message}\nRunning built-in checks...";
            RunBuiltinChecks();
        }

        foreach (var issue in _issues)
            IssueList.Items.Add(issue);

        StatusText.Text = _issues.Count == 0
            ? "No grammar issues found."
            : $"Found {_issues.Count} issue(s).";
        ApplyAllBtn.IsEnabled = _issues.Count > 0;
    }

    private async Task CheckWithLanguageToolAsync(string serverUrl)
    {
        var content = new FormUrlEncodedContent(new Dictionary<string, string>
        {
            ["text"] = _text,
            ["language"] = _lang,
        });

        var resp = await _http.PostAsync(serverUrl, content);
        resp.EnsureSuccessStatusCode();

        var json = await resp.Content.ReadAsStringAsync();
        using var doc = JsonDocument.Parse(json);
        var matches = doc.RootElement.GetProperty("matches");

        foreach (var match in matches.EnumerateArray())
        {
            var message = match.GetProperty("message").GetString() ?? "";
            var offset  = match.GetProperty("offset").GetInt32();
            var length  = match.GetProperty("length").GetInt32();

            var ctx = match.TryGetProperty("context", out var ctxEl)
                ? ctxEl.GetProperty("text").GetString() ?? ""
                : "";

            var replacement = "";
            if (match.TryGetProperty("replacements", out var repls) && repls.GetArrayLength() > 0)
                replacement = repls[0].GetProperty("value").GetString() ?? "";

            _issues.Add(new GrammarIssue(message, ctx, replacement, offset, length, replacement));
        }
    }

    /// <summary>Simple built-in checks when LanguageTool is not available.</summary>
    private void RunBuiltinChecks()
    {
        // Common patterns that indicate grammar issues
        var patterns = new (string Pattern, string Message, string Fix)[]
        {
            ("  ", "Double space detected", " "),
            (" ,", "Space before comma", ","),
            (" .", "Space before period", "."),
            (" ;", "Space before semicolon", ";"),
            ("( ", "Space after opening parenthesis", "("),
            (" )", "Space before closing parenthesis", ")"),
        };

        foreach (var (pattern, message, fix) in patterns)
        {
            int idx = 0;
            while ((idx = _text.IndexOf(pattern, idx, StringComparison.Ordinal)) >= 0)
            {
                var start = Math.Max(0, idx - 15);
                var end   = Math.Min(_text.Length, idx + pattern.Length + 15);
                var ctx   = _text[start..end].Replace('\n', ' ');

                _issues.Add(new GrammarIssue(message, ctx, fix, idx, pattern.Length, fix));
                idx += pattern.Length;
            }
        }

        // Check for repeated words ("the the", "is is", etc.)
        var words = _text.Split(' ', StringSplitOptions.RemoveEmptyEntries);
        int charPos = 0;
        for (int i = 0; i < words.Length - 1; i++)
        {
            var pos = _text.IndexOf(words[i], charPos, StringComparison.Ordinal);
            if (pos < 0) continue;

            if (words[i].Equals(words[i + 1], StringComparison.OrdinalIgnoreCase) &&
                words[i].Length > 1)
            {
                var start = Math.Max(0, pos - 10);
                var end   = Math.Min(_text.Length, pos + words[i].Length * 2 + 11);
                var ctx   = _text[start..end].Replace('\n', ' ');

                _issues.Add(new GrammarIssue(
                    $"Repeated word: \"{words[i]}\"",
                    ctx, words[i],
                    pos, words[i].Length * 2 + 1, words[i]));
            }
            charPos = pos + words[i].Length;
        }
    }

    private void IssueList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        ApplyBtn.IsEnabled = IssueList.SelectedItem is not null;

        // Move the editor selection to the issue so it's visible and the fix lands there.
        if (IssueList.SelectedItem is GrammarIssue issue && _editor is not null)
        {
            int start = _baseOffset + issue.Offset;
            _editor.Select(start, start + issue.Length);
        }
    }

    private void Apply_Click(object sender, RoutedEventArgs e)
    {
        if (IssueList.SelectedItem is GrammarIssue issue && !string.IsNullOrEmpty(issue.Replacement))
        {
            AppliedFixes.Add((issue.Offset, issue.Length, issue.Replacement));
            _issues.Remove(issue);
            IssueList.Items.Remove(issue);
            StatusText.Text = $"{_issues.Count} issue(s) remaining. {AppliedFixes.Count} fix(es) applied.";
        }
    }

    private void ApplyAll_Click(object sender, RoutedEventArgs e)
    {
        foreach (var issue in _issues.Where(i => !string.IsNullOrEmpty(i.Replacement)))
            AppliedFixes.Add((issue.Offset, issue.Length, issue.Replacement));

        var applied = AppliedFixes.Count;
        _issues.Clear();
        IssueList.Items.Clear();
        StatusText.Text = $"Applied {applied} fix(es).";
        ApplyAllBtn.IsEnabled = false;
        DialogResult = true;
    }
}
