// Optional AI step that runs after OCR. Three independent flags:
//   • FixErrors      — clean up letter swaps, joined/split words, hyphenation.
//   • PreserveLayout — keep headings/lists/tables/indentation intact.
//   • DescribeImages — generate accessible alt-text for embedded images
//                      (or, with no OCR text, the whole captured frame).
//
// When PreserveLayout is on, the AI returns structured JSON that maps directly
// to the DOM Block model (headings, lists, tables, quotes, code, paragraphs).
//
// Returns the input unchanged on any exception (graceful degrade): the OCR
// pipeline must never throw because the AI step failed.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Dom;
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
    IReadOnlyList<string>? ImageAlts,
    IReadOnlyList<Block>? StructuredBlocks = null);

public sealed class OcrProofreader
{
    private readonly PreferencesDb _db;

    public OcrProofreader(PreferencesDb db) { _db = db; }

    public async Task<ProofreadResult> ProofreadAsync(OcrPagePayload page, ProofreadOptions opt,
        CancellationToken ct = default)
    {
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
        IReadOnlyList<Block>? structuredBlocks = null;

        // ── Text proofread (and optional layout preservation) ────────────────
        try
        {
            if (opt.FixErrors || opt.PreserveLayout)
            {
                var inputText = page.Markdown ?? page.Text;
                if (!string.IsNullOrWhiteSpace(inputText))
                {
                    if (opt.PreserveLayout)
                    {
                        structuredBlocks = await ProofreadStructuredAsync(
                            inputText, opt, provider, cfg, ct);
                    }
                    else
                    {
                        outText = await ProofreadPlainAsync(
                            inputText, opt, provider, cfg, ct);
                    }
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

        return new ProofreadResult(outText, outMarkdown, alts, structuredBlocks);
    }

    // ── Plain proofread (fix OCR errors, return corrected text) ──────────

    private async Task<string> ProofreadPlainAsync(string inputText, ProofreadOptions opt,
        IAiProvider provider, AiProviderConfig cfg, CancellationToken ct)
    {
        var systemPrompt = _db.GetSetting("prefs.ai_proofread_prompt")
                           ?? DefaultProofreadPrompt;
        var maxTokens = Math.Min(8192, Math.Max(1024, inputText.Length * 2));
        var req = new AiCompletionRequest(
            SystemPrompt: systemPrompt,
            UserPrompt:   $"[OCR output — language: {opt.Language}]\n" +
                          "Correct any OCR errors and return the fixed text only.\n\n" +
                          inputText,
            Temperature:  0.1,
            MaxTokens:    maxTokens);
        var reply = await provider.CompleteAsync(req, cfg, ct).ConfigureAwait(false);
        return StripCodeFenceWrapper(reply);
    }

    // ── Structured proofread (JSON → DOM blocks) ────────────────────────

    private async Task<IReadOnlyList<Block>> ProofreadStructuredAsync(string inputText,
        ProofreadOptions opt, IAiProvider provider, AiProviderConfig cfg, CancellationToken ct)
    {
        var systemPrompt = _db.GetSetting("prefs.ai_layout_prompt")
                           ?? DefaultStructuredPrompt;
        var maxTokens = Math.Min(16384, Math.Max(2048, inputText.Length * 3));
        var req = new AiCompletionRequest(
            SystemPrompt: systemPrompt,
            UserPrompt:   $"[OCR output — language: {opt.Language}]\n" +
                          "Fix OCR errors and return the structured JSON.\n\n" +
                          inputText,
            Temperature:  0.1,
            MaxTokens:    maxTokens);
        var reply = await provider.CompleteAsync(req, cfg, ct).ConfigureAwait(false);
        var json = ExtractJson(reply);
        return ParseStructuredBlocksFull(json);
    }

    // ── JSON parsing → DOM blocks ───────────────────────────────────────

    internal static IReadOnlyList<Block> ParseStructuredBlocks(string json)
    {
        using var doc = JsonDocument.Parse(json);
        var root = doc.RootElement;

        JsonElement blocksEl;
        if (root.ValueKind == JsonValueKind.Array)
            blocksEl = root;
        else if (root.TryGetProperty("blocks", out var b) && b.ValueKind == JsonValueKind.Array)
            blocksEl = b;
        else
            return Array.Empty<Block>();

        var result = new List<Block>();
        foreach (var el in blocksEl.EnumerateArray())
            result.Add(ParseBlock(el));
        return result;
    }

    private static Block ParseBlock(JsonElement el)
    {
        var type = el.TryGetProperty("type", out var t)
            ? t.GetString()?.ToLowerInvariant() ?? "paragraph"
            : "paragraph";

        return type switch
        {
            "heading"   => ParseHeading(el),
            "list"      => ParseList(el),
            "table"     => ParseTable(el),
            "quote" or "blockquote" => ParseQuote(el),
            "code"      => ParseCode(el),
            _           => ParseParagraph(el),
        };
    }

    private static Block ParseHeading(JsonElement el)
    {
        int level = el.TryGetProperty("level", out var lv) ? lv.GetInt32() : 1;
        level = Math.Clamp(level, 1, 6);
        return new Block
        {
            BlockKind = BlockType.Heading,
            Style     = $"Heading {level}",
            Level     = level,
            Runs      = ParseRuns(el),
        };
    }

    private static Block ParseParagraph(JsonElement el)
    {
        var alignment = el.TryGetProperty("alignment", out var a)
            ? a.GetString() ?? "left" : "left";
        return new Block
        {
            BlockKind = BlockType.Paragraph,
            Alignment = alignment,
            Runs      = ParseRuns(el),
        };
    }

    private static Block ParseList(JsonElement el)
    {
        bool ordered = el.TryGetProperty("ordered", out var o) && o.GetBoolean();
        int level = el.TryGetProperty("level", out var lv) ? lv.GetInt32() : 1;

        if (el.TryGetProperty("items", out var items) && items.ValueKind == JsonValueKind.Array)
        {
            // A list block with items — expand each item into its own List block
            // so ScanMaster's DOM (one block per list item) gets the right structure.
            // We return the first item here; the caller collects the rest via ParseListItems.
            var runs = new List<Run>();
            var first = items.EnumerateArray().FirstOrDefault();
            if (first.ValueKind == JsonValueKind.String)
                runs.Add(new Run { Text = first.GetString() ?? "" });
            else if (first.ValueKind == JsonValueKind.Object)
                runs.AddRange(ParseRuns(first));

            return new Block
            {
                BlockKind = BlockType.List,
                IsOrdered = ordered,
                ListStyle = ordered ? "arabic" : "bullet",
                Level     = level,
                Runs      = runs,
            };
        }

        return new Block
        {
            BlockKind = BlockType.List,
            IsOrdered = ordered,
            ListStyle = ordered ? "arabic" : "bullet",
            Level     = level,
            Runs      = ParseRuns(el),
        };
    }

    private static Block ParseQuote(JsonElement el) => new Block
    {
        BlockKind = BlockType.Quote,
        Runs      = ParseRuns(el),
    };

    private static Block ParseCode(JsonElement el)
    {
        var text = el.TryGetProperty("text", out var t) ? t.GetString() ?? "" : "";
        if (string.IsNullOrEmpty(text) && el.TryGetProperty("content", out var c))
            text = c.GetString() ?? "";
        return new Block
        {
            BlockKind = BlockType.Code,
            Runs      = new List<Run> { new Run { Text = text } },
        };
    }

    private static Block ParseTable(JsonElement el)
    {
        var tableRows = new List<List<List<Block>>>();

        if (el.TryGetProperty("headers", out var headers) && headers.ValueKind == JsonValueKind.Array)
        {
            var headerRow = new List<List<Block>>();
            foreach (var cell in headers.EnumerateArray())
            {
                var cellText = cell.ValueKind == JsonValueKind.String
                    ? cell.GetString() ?? "" : "";
                headerRow.Add(new List<Block>
                {
                    new Block
                    {
                        BlockKind = BlockType.Paragraph,
                        Runs = new List<Run> { new Run { Text = cellText, Bold = true } },
                    }
                });
            }
            if (headerRow.Count > 0)
                tableRows.Add(headerRow);
        }

        if (el.TryGetProperty("rows", out var rows) && rows.ValueKind == JsonValueKind.Array)
        {
            foreach (var row in rows.EnumerateArray())
            {
                if (row.ValueKind != JsonValueKind.Array) continue;
                var domRow = new List<List<Block>>();
                foreach (var cell in row.EnumerateArray())
                {
                    var cellText = cell.ValueKind == JsonValueKind.String
                        ? cell.GetString() ?? "" : "";
                    domRow.Add(new List<Block>
                    {
                        new Block
                        {
                            BlockKind = BlockType.Paragraph,
                            Runs = new List<Run> { new Run { Text = cellText } },
                        }
                    });
                }
                tableRows.Add(domRow);
            }
        }

        return new Block
        {
            BlockKind = BlockType.Table,
            TableRows = tableRows,
        };
    }

    // ── Run parsing (inline formatting) ─────────────────────────────────

    private static List<Run> ParseRuns(JsonElement el)
    {
        // Option 1: "runs" array with inline formatting
        if (el.TryGetProperty("runs", out var runsEl) && runsEl.ValueKind == JsonValueKind.Array)
        {
            var runs = new List<Run>();
            foreach (var r in runsEl.EnumerateArray())
            {
                var text = r.TryGetProperty("text", out var t) ? t.GetString() ?? "" : "";
                if (string.IsNullOrEmpty(text)) continue;
                runs.Add(new Run
                {
                    Text          = text,
                    Bold          = r.TryGetProperty("bold", out var b) && b.GetBoolean(),
                    Italic        = r.TryGetProperty("italic", out var i) && i.GetBoolean(),
                    Underline     = r.TryGetProperty("underline", out var u) && u.GetBoolean(),
                    Strikethrough = r.TryGetProperty("strikethrough", out var s) && s.GetBoolean(),
                    Superscript   = r.TryGetProperty("superscript", out var sup) && sup.GetBoolean(),
                    Subscript     = r.TryGetProperty("subscript", out var sub) && sub.GetBoolean(),
                });
            }
            if (runs.Count > 0) return runs;
        }

        // Option 2: simple "text" or "content" string
        var plainText = el.TryGetProperty("text", out var txt) ? txt.GetString() ?? ""
                      : el.TryGetProperty("content", out var cnt) ? cnt.GetString() ?? ""
                      : "";
        return new List<Run> { new Run { Text = plainText } };
    }

    // ── Expand list items into separate blocks ──────────────────────────

    internal static IReadOnlyList<Block> ExpandListItems(JsonElement el)
    {
        var blocks = new List<Block>();
        bool ordered = el.TryGetProperty("ordered", out var o) && o.GetBoolean();
        int level = el.TryGetProperty("level", out var lv) ? lv.GetInt32() : 1;

        if (el.TryGetProperty("items", out var items) && items.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in items.EnumerateArray())
            {
                var runs = new List<Run>();
                if (item.ValueKind == JsonValueKind.String)
                    runs.Add(new Run { Text = item.GetString() ?? "" });
                else if (item.ValueKind == JsonValueKind.Object)
                    runs.AddRange(ParseRuns(item));

                blocks.Add(new Block
                {
                    BlockKind = BlockType.List,
                    IsOrdered = ordered,
                    ListStyle = ordered ? "arabic" : "bullet",
                    Level     = level,
                    Runs      = runs,
                });
            }
        }
        return blocks;
    }

    // Updated ParseStructuredBlocks to handle list expansion
    internal static IReadOnlyList<Block> ParseStructuredBlocksFull(string json)
    {
        using var doc = JsonDocument.Parse(json);
        var root = doc.RootElement;

        JsonElement blocksEl;
        if (root.ValueKind == JsonValueKind.Array)
            blocksEl = root;
        else if (root.TryGetProperty("blocks", out var b) && b.ValueKind == JsonValueKind.Array)
            blocksEl = b;
        else
            return Array.Empty<Block>();

        var result = new List<Block>();
        foreach (var el in blocksEl.EnumerateArray())
        {
            var type = el.TryGetProperty("type", out var t)
                ? t.GetString()?.ToLowerInvariant() ?? "paragraph"
                : "paragraph";

            if (type == "list" && el.TryGetProperty("items", out _))
                result.AddRange(ExpandListItems(el));
            else
                result.Add(ParseBlock(el));
        }
        return result;
    }

    // ── JSON extraction helpers ─────────────────────────────────────────

    private static string ExtractJson(string reply)
    {
        reply = reply.Trim();

        // Strip ```json ... ``` fences
        if (reply.StartsWith("```"))
        {
            var firstNewline = reply.IndexOf('\n');
            if (firstNewline >= 0)
            {
                reply = reply[(firstNewline + 1)..];
                if (reply.EndsWith("```"))
                    reply = reply[..^3];
                reply = reply.Trim();
            }
        }

        // Find the JSON object or array
        int start = reply.IndexOfAny(new[] { '{', '[' });
        int endBrace = reply.LastIndexOf('}');
        int endBracket = reply.LastIndexOf(']');
        int end = Math.Max(endBrace, endBracket);

        if (start >= 0 && end > start)
            return reply[start..(end + 1)];

        return reply;
    }

    // ── Prompts ─────────────────────────────────────────────────────────

    private const string DefaultProofreadPrompt =
        "You are an OCR error corrector. Your ONLY job is to fix scanning/OCR artefacts " +
        "in the text below. Fix: letter swaps (rn→m, l→1, O→0), joined or split words, " +
        "broken hyphenation across line breaks, stray punctuation from misrecognition, " +
        "and garbled characters.\n\n" +
        "CRITICAL RULES:\n" +
        "- Output ONLY the corrected text. Nothing else.\n" +
        "- Do NOT summarise, analyse, comment on, or describe the content.\n" +
        "- Do NOT add any preamble, headers, notes, or explanation.\n" +
        "- Do NOT paraphrase or rewrite — keep the author's exact wording.\n" +
        "- Do NOT translate or change the language.\n" +
        "- If the text looks correct, return it unchanged.\n" +
        "- Your response must contain ONLY the corrected version of the input text.";

    private const string DefaultStructuredPrompt =
        "You are an OCR error corrector that preserves document structure. " +
        "Fix OCR artefacts (letter swaps, joined/split words, broken hyphenation, " +
        "garbled characters) while preserving the document's exact layout and formatting.\n\n" +
        "Return a JSON object with a \"blocks\" array. Each block has a \"type\" and content.\n\n" +
        "Block types and their fields:\n" +
        "- {\"type\":\"heading\", \"level\":1-6, \"text\":\"...\"}\n" +
        "- {\"type\":\"paragraph\", \"text\":\"...\"}\n" +
        "  Or with inline formatting: {\"type\":\"paragraph\", \"runs\":[{\"text\":\"normal \"}, " +
        "{\"text\":\"bold part\", \"bold\":true}, {\"text\":\" and \"},  {\"text\":\"italic\", \"italic\":true}]}\n" +
        "- {\"type\":\"list\", \"ordered\":false, \"items\":[\"item 1\", \"item 2\"]}\n" +
        "- {\"type\":\"table\", \"headers\":[\"Col A\",\"Col B\"], \"rows\":[[\"r1c1\",\"r1c2\"],[\"r2c1\",\"r2c2\"]]}\n" +
        "- {\"type\":\"quote\", \"text\":\"...\"}\n" +
        "- {\"type\":\"code\", \"text\":\"...\"}\n\n" +
        "Run formatting flags (all optional, default false): bold, italic, underline, strikethrough, " +
        "superscript, subscript.\n\n" +
        "CRITICAL RULES:\n" +
        "- Return ONLY valid JSON. No preamble, no explanation, no markdown fences.\n" +
        "- Fix OCR errors but do NOT rewrite, summarise, or rephrase the author's words.\n" +
        "- Reproduce the document's actual structure — do NOT invent headings, lists, or " +
        "formatting that aren't present in the original.\n" +
        "- Every piece of text from the input must appear in the output.\n" +
        "- Use \"runs\" with formatting flags only where the original text clearly has " +
        "bold, italic, or other emphasis. Plain text should use the simple \"text\" field.";

    private const string DefaultImageAltPrompt =
        "Write a concise, neutral alt-text description for this figure, suitable for a " +
        "blind screen-reader user. One or two sentences. No commentary, no preamble, " +
        "no 'image of' or 'this picture shows' — just the description.";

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
