// Optional AI step that runs after OCR. Three independent flags:
//   • FixErrors      — clean up letter swaps, joined/split words, hyphenation.
//   • PreserveLayout — keep headings/lists/tables/indentation intact.
//   • DescribeImages — generate accessible alt-text for embedded images
//                      (or, with no OCR text, the whole captured frame).
//
// Returns the input unchanged on any exception (graceful degrade): the OCR
// pipeline must never throw because the AI step failed.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Ai;

public sealed record OcrPagePayload(
    string Text,
    string? Markdown,
    byte[]? PageImage,
    IReadOnlyList<byte[]>? EmbeddedImages = null);

public sealed record ProofreadOptions(
    bool FixErrors,
    bool PreserveLayout,
    bool DescribeImages,
    string Language = "en");

public sealed record ProofreadResult(
    string Text,
    string? Markdown,
    IReadOnlyList<string>? ImageAlts);

public sealed class OcrProofreader
{
    private readonly PreferencesDb _db;

    public OcrProofreader(PreferencesDb db) { _db = db; }

    public async Task<ProofreadResult> ProofreadAsync(OcrPagePayload page, ProofreadOptions opt,
        CancellationToken ct = default)
    {
        // Master switch.
        if (!_db.GetSettingBool("prefs.ai_enabled", false))
            return new ProofreadResult(page.Text, page.Markdown, null);

        if (!opt.FixErrors && !opt.PreserveLayout && !opt.DescribeImages)
            return new ProofreadResult(page.Text, page.Markdown, null);

        var providerKey = _db.GetSetting("prefs.ai_provider") ?? AiProviderKeys.OpenAi;
        var provider    = AiProviderRegistry.Get(providerKey);
        if (provider is null)
            return new ProofreadResult(page.Text, page.Markdown, null);

        var cfg = new AiProviderConfig(
            ApiKey: _db.GetSetting($"prefs.ai_api_key_{providerKey}"),
            BaseUrl: providerKey == AiProviderKeys.Ollama
                ? (_db.GetSetting("prefs.ai_ollama_host") ?? "http://localhost:11434")
                : null,
            Model: _db.GetSetting("prefs.ai_model") ?? "");

        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(cfg.ApiKey))
            return new ProofreadResult(page.Text, page.Markdown, null);
        if (string.IsNullOrWhiteSpace(cfg.Model))
            return new ProofreadResult(page.Text, page.Markdown, null);

        var outText     = page.Text;
        var outMarkdown = page.Markdown;
        List<string>? alts = null;

        // ── Text proofread (and optional layout preservation) ────────────────
        try
        {
            if (opt.FixErrors || opt.PreserveLayout)
            {
                var systemPrompt = BuildSystemPrompt(opt);
                var inputText    = page.Markdown ?? page.Text;
                if (!string.IsNullOrWhiteSpace(inputText))
                {
                    var maxTokens = Math.Min(8192, Math.Max(1024, inputText.Length));
                    var req = new AiCompletionRequest(
                        SystemPrompt: systemPrompt,
                        UserPrompt:   $"Language: {opt.Language}\n\n{inputText}",
                        Temperature:  0.1,
                        MaxTokens:    maxTokens);
                    var reply = await provider.CompleteAsync(req, cfg, ct).ConfigureAwait(false);

                    var cleaned = StripCodeFenceWrapper(reply);
                    if (opt.PreserveLayout && page.Markdown is not null)
                        outMarkdown = cleaned;
                    else
                        outText = cleaned;
                }
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("AI", "Proofread call failed: {0}", ex.Message);
        }

        // ── Image descriptions ───────────────────────────────────────────────
        if (opt.DescribeImages && provider.SupportsVision)
        {
            var imageBatch = page.EmbeddedImages is { Count: > 0 }
                ? page.EmbeddedImages
                : (page.PageImage is not null ? new[] { page.PageImage } : Array.Empty<byte[]>());

            if (imageBatch.Count > 0)
            {
                alts = new List<string>(imageBatch.Count);
                var altPrompt = _db.GetSetting("prefs.ai_image_alt_prompt") ?? DefaultImageAltPrompt;
                foreach (var img in imageBatch)
                {
                    try
                    {
                        var req = new AiCompletionRequest(
                            SystemPrompt: altPrompt,
                            UserPrompt:   "Describe this figure.",
                            Temperature:  0.2,
                            MaxTokens:    256);
                        var alt = await provider.CompleteWithImagesAsync(req, new[] { img }, cfg, ct)
                            .ConfigureAwait(false);
                        alts.Add(alt.Trim());
                    }
                    catch (Exception ex)
                    {
                        AppLogger.Warn("AI", "Vision call failed: {0}", ex.Message);
                        alts.Add("");
                    }
                }
            }
        }

        return new ProofreadResult(outText, outMarkdown, alts);
    }

    private string BuildSystemPrompt(ProofreadOptions opt)
    {
        var fixPart = _db.GetSetting("prefs.ai_proofread_prompt")
                      ?? DefaultProofreadPrompt;
        if (!opt.PreserveLayout) return fixPart;

        var layoutPart = _db.GetSetting("prefs.ai_layout_prompt") ?? DefaultLayoutPrompt;
        return fixPart + "\n\n" + layoutPart;
    }

    private const string DefaultProofreadPrompt =
        "You are an OCR proofreader. Correct obvious OCR errors — letter swaps, " +
        "joined or split words, broken hyphenation across lines, stray punctuation. " +
        "Preserve the author's wording. Do not paraphrase, summarise, translate, or " +
        "add commentary. Reply with the corrected text only.";

    private const string DefaultLayoutPrompt =
        "Preserve the document's structure exactly — headings, lists, indentation, " +
        "tables, columns, blank lines. If the input is Markdown, reply with Markdown " +
        "of the same shape. Do not introduce new headings or list bullets that aren't " +
        "present in the input.";

    private const string DefaultImageAltPrompt =
        "Write a concise, neutral alt-text description for this figure, suitable for a " +
        "blind screen-reader user. One or two sentences. No commentary, no preamble, " +
        "no 'image of' or 'this picture shows' — just the description.";

    /// <summary>Some models wrap their reply in ```markdown / ``` fences. Strip
    /// a single outer fence so the cleaned text imports correctly.</summary>
    private static string StripCodeFenceWrapper(string reply)
    {
        reply = reply.Trim();
        if (!reply.StartsWith("```")) return reply;
        var firstNewline = reply.IndexOf('\n');
        if (firstNewline < 0) return reply;
        var inner = reply[(firstNewline + 1)..];
        if (inner.EndsWith("```"))
            inner = inner[..^3];
        return inner.TrimEnd();
    }
}
