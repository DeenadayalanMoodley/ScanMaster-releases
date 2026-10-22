// Phase 14 of the WebView2/ProseMirror editor migration (plan "cozy-sniffing-zephyr.md").
// C# half of the C#<->JS bridge: wraps a WebView2 control hosting editor-host.html
// (which loads editor-api.js) and exposes the ~55 members MainWindow.xaml.cs actually
// calls on ScanMasterRichEditBox (re-verified against current source, see the Phase 14
// status note in the plan) as async methods. This class does not touch MainWindow -- it
// exists standalone through Phase 17, exercised only by EditorApiHarness.cs, per the
// plan's explicit "bridge bugs and call-site conversion bugs aren't debugged
// simultaneously" rule. MainWindow wiring is Phase 18.
//
// Every method round-trips through ExecuteScriptAsync, which returns the JS expression's
// value already JSON-encoded -- InvokeJsonAsync<T> deserializes that string directly,
// InvokeVoidAsync just awaits completion. Complex arguments (documents, byte[] images) are
// serialized to a JSON literal and spliced into the script text, which is safe here because
// System.Text.Json's output is always valid JS-expression syntax (strings/numbers/objects),
// never containing raw user-controlled script.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using System.Windows.Controls;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.Wpf;
using ScanMaster.Core;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Interop;

namespace ScanMaster.App.Editor.ProseMirror;

public sealed record EditorSelectionFormatting(
    bool Bold, bool Italic, bool Underline, bool Strikethrough, bool Superscript, bool Subscript,
    string? FontFace, int? FontSize, string? Colour, string? Highlight, string Alignment, string StyleName);

public sealed class ScanMasterProseMirrorEditor : UserControl
{
    private readonly WebView2 _webView = new();
    private bool _ready;
    private TaskCompletionSource<bool>? _readyTcs;

    public event EventHandler? SelectionChanged;
    public event EventHandler? Changed;

    public ScanMasterProseMirrorEditor()
    {
        Content = _webView;
    }

    /// <summary>Must be awaited before any other method is called. Mirrors
    /// HelpDialog's WebView2 bring-up: user-data folder under
    /// AppPaths.UserDataDirectory (writable even in an installed,
    /// non-elevated run), a dedicated "webview2-editor" subfolder so this
    /// control's profile doesn't collide with the help viewer's.</summary>
    public async Task InitializeAsync()
    {
        var userDataFolder = Path.Combine(AppPaths.UserDataDirectory, "webview2-editor");
        var env = await CoreWebView2Environment.CreateAsync(userDataFolder: userDataFolder);
        await _webView.EnsureCoreWebView2Async(env);

        // Real bug found via user testing (Phase 18 Tier 1): this profile's user-data folder
        // is PERSISTENT across app launches, and WebView2/Chromium caches ES module responses
        // served through SetVirtualHostNameToFolderMapping on disk the same as any other HTTP
        // response, keyed by URL only -- there's no cache-busting query string or ETag
        // invalidation tied to editor-api.js's actual file content. A JS fix (adding the
        // missing undo/redo/bold keymap) landed and was confirmed present in the deployed
        // file on disk, yet kept behaving as if it had never shipped -- every relaunch during
        // that testing session reused the SAME profile, so Chromium kept serving the STALE
        // pre-fix editor-api.js from its disk cache instead of re-reading the changed file.
        // Clearing cache on every InitializeAsync() call guarantees the freshest on-disk
        // editor-api.js/editor-host.html/vendored .mjs files are what actually runs, at the
        // cost of a (negligible, all-local-files) cache miss on every startup.
        await _webView.CoreWebView2.Profile.ClearBrowsingDataAsync(CoreWebView2BrowsingDataKinds.DiskCache);

        var webRoot = Path.Combine(AppContext.BaseDirectory, "Editor", "ProseMirror", "web");
        _webView.CoreWebView2.SetVirtualHostNameToFolderMapping(
            "scanmaster-editor.local", webRoot, CoreWebView2HostResourceAccessKind.Allow);

        _webView.CoreWebView2.WebMessageReceived += OnWebMessageReceived;

        // editor-host.html's module script posts a "ready" message as its last statement
        // once editor-api.js has finished loading and mount() has run. A WebMessageReceived
        // signal is used rather than polling ExecuteScriptAsync right after navigation --
        // polling immediately post-navigation proved unreliable during Phase 14 development
        // (the process terminated silently instead of the poll ever observing readiness).
        _readyTcs = new TaskCompletionSource<bool>();
        var navFailedTcs = new TaskCompletionSource<bool>();
        _webView.CoreWebView2.NavigationCompleted += (_, args) =>
        {
            if (!args.IsSuccess) navFailedTcs.TrySetException(new InvalidOperationException($"editor-host.html navigation failed: {args.WebErrorStatus}"));
        };
        _webView.CoreWebView2.Navigate("https://scanmaster-editor.local/editor-host.html");

        var completed = await Task.WhenAny(_readyTcs.Task, navFailedTcs.Task, Task.Delay(TimeSpan.FromSeconds(10)));
        if (completed == navFailedTcs.Task) await navFailedTcs.Task;
        if (!_ready) throw new InvalidOperationException("editor-api.js did not signal ready within 10s.");
    }

    private void OnWebMessageReceived(object? sender, CoreWebView2WebMessageReceivedEventArgs e)
    {
        JsonNode? msg;
        try { msg = JsonNode.Parse(e.WebMessageAsJson); }
        catch { return; }
        var kind = (string?)msg?["kind"];
        switch (kind)
        {
            case "ready": _ready = true; _readyTcs?.TrySetResult(true); break;
            case "selectionChanged": SelectionChanged?.Invoke(this, EventArgs.Empty); break;
            case "changed": Changed?.Invoke(this, EventArgs.Empty); break;
        }
    }

    // -----------------------------------------------------------------
    // JS call helpers
    // -----------------------------------------------------------------

    private async Task<string> RawAsync(string expression) => await _webView.ExecuteScriptAsync(expression);

    private async Task<T> InvokeJsonAsync<T>(string call)
    {
        var json = await RawAsync(call);
        return JsonSerializer.Deserialize<T>(json)!;
    }

    private async Task InvokeVoidAsync(string call) => await RawAsync(call);

    private static string Arg(object? value) => JsonSerializer.Serialize(value);

    // -----------------------------------------------------------------
    // Document load / extract (Phase 13 mapper)
    // -----------------------------------------------------------------

    public async Task LoadDocumentAsync(Document document)
    {
        var json = ProseMirrorDocMapper.ToJson(document)["doc"]!.ToJsonString();
        await InvokeVoidAsync($"window.editorApi.loadDocument({json})");
    }

    /// <summary>Phase 17 diagnostic only: same as LoadDocumentAsync but returns how long the
    /// C#-side ProseMirrorDocMapper.ToJson + ToJsonString call took, separately from the
    /// ExecuteScriptAsync call, so a slow LoadDocumentAsync can be attributed to C# serialization
    /// vs. the WebView2 IPC transfer + JS-side Node.fromJSON/render. Not part of the production
    /// API surface.</summary>
    internal async Task<(long SerializeMs, long ExecuteMs)> DebugLoadDocumentTimedAsync(Document document)
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        var json = ProseMirrorDocMapper.ToJson(document)["doc"]!.ToJsonString();
        var serializeMs = sw.ElapsedMilliseconds;
        sw.Restart();
        await InvokeVoidAsync($"window.editorApi.loadDocument({json})");
        return (serializeMs, sw.ElapsedMilliseconds);
    }

    /// <summary>Extracts the live editor content back into a Document. Metadata, page
    /// layout, styles, and notes -- side data the ProseMirror doc tree itself doesn't
    /// carry -- are taken from <paramref name="metadataSource"/> (typically the Document
    /// last passed to LoadDocumentAsync) and combined with the freshly-edited page content.
    /// Reuses ProseMirrorDocMapper.ToJson's own serialization for that side data rather than
    /// a hand-rolled one, so the property casing always matches what FromJson expects.</summary>
    public async Task<Document> ExtractDocumentAsync(Document metadataSource)
    {
        var docJson = await RawAsync("JSON.stringify(window.editorApi.extractDocument())");
        // ExecuteScriptAsync double-encodes: the outer JSON.stringify()'d string comes back
        // as a JSON string literal, so unwrap once before parsing as the doc tree.
        var inner = JsonSerializer.Deserialize<string>(docJson)!;
        var wrapper = ProseMirrorDocMapper.ToJson(metadataSource);
        wrapper["doc"] = JsonNode.Parse(inner);
        return ProseMirrorDocMapper.FromJson(wrapper);
    }

    /// <summary>Phase 17 diagnostic only: returns the raw, still-double-encoded JSON.stringify()
    /// result from extractDocument() (i.e. docJson, before the double-decode ExtractDocumentAsync
    /// performs), so callers can inspect length/shape without going through the mapper. Not part
    /// of the ~55-member production API surface -- exists purely to diagnose a Phase 17 finding.</summary>
    internal Task<string> DebugGetRawExtractedJsonAsync() => RawAsync("JSON.stringify(window.editorApi.extractDocument())");

    /// <summary>Phase 17 diagnostic only: same as ExtractDocumentAsync but splits ExecuteScriptAsync
    /// (JS-side extractDocument() + JSON.stringify() + IPC transfer) from C#-side JsonNode.Parse +
    /// ProseMirrorDocMapper.FromJson, so a slow ExtractDocumentAsync can be attributed correctly.</summary>
    internal async Task<(long ExecuteMs, long ParseMs, Document Document)> DebugExtractDocumentTimedAsync(Document metadataSource)
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        var docJson = await RawAsync("JSON.stringify(window.editorApi.extractDocument())");
        var executeMs = sw.ElapsedMilliseconds;
        sw.Restart();
        var inner = JsonSerializer.Deserialize<string>(docJson)!;
        var wrapper = ProseMirrorDocMapper.ToJson(metadataSource);
        wrapper["doc"] = JsonNode.Parse(inner);
        var document = ProseMirrorDocMapper.FromJson(wrapper);
        return (executeMs, sw.ElapsedMilliseconds, document);
    }

    // -----------------------------------------------------------------
    // Selection / focus
    // -----------------------------------------------------------------

    public Task FocusNativeAsync() => InvokeVoidAsync("window.editorApi.focusNative()");
    public Task<bool> HasNativeFocusAsync() => InvokeJsonAsync<bool>("window.editorApi.hasNativeFocus()");
    public async Task<(int Start, int End)> GetSelectionAsync()
    {
        var json = await RawAsync("window.editorApi.getSelection()");
        var n = JsonNode.Parse(json)!;
        return ((int)n["start"]!, (int)n["end"]!);
    }
    public Task SelectAsync(int start, int end) => InvokeVoidAsync($"window.editorApi.select({start}, {end})");
    public Task SelectAllAsync() => InvokeVoidAsync("window.editorApi.selectAll()");
    public Task<string> GetSelectedTextAsync() => InvokeJsonAsync<string>("window.editorApi.getSelectedText()");

    public async Task<(int Start, int End, string Text)?> GetWordAtAsync(int position)
    {
        var json = await RawAsync($"window.editorApi.getWordAt({position})");
        if (json == "null") return null;
        var w = JsonNode.Parse(json)!;
        return ((int)w["start"]!, (int)w["end"]!, (string)w["text"]!);
    }

    // -----------------------------------------------------------------
    // Text ops
    // -----------------------------------------------------------------

    public Task<string> GetTextRangeAsync(int start, int end) => InvokeJsonAsync<string>($"window.editorApi.getTextRange({start}, {end})");
    public Task<int> GetDocumentLengthAsync() => InvokeJsonAsync<int>("window.editorApi.getDocumentLength()");
    public Task InsertTextAtCaretAsync(string text) => InvokeVoidAsync($"window.editorApi.insertTextAtCaret({Arg(text)})");
    public Task ReplaceRangeAsync(int start, int end, string text) => InvokeVoidAsync($"window.editorApi.replaceRange({start}, {end}, {Arg(text)})");

    // -----------------------------------------------------------------
    // Character formatting
    // -----------------------------------------------------------------

    public Task SetSelectionBoldAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionBold({Arg(v)})");
    public Task SetSelectionItalicAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionItalic({Arg(v)})");
    public Task SetSelectionUnderlineAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionUnderline({Arg(v)})");
    public Task SetSelectionStrikethroughAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionStrikethrough({Arg(v)})");
    public Task<bool> GetSelectionStrikethroughAsync() => InvokeJsonAsync<bool>("window.editorApi.getSelectionStrikethrough()");
    public Task SetSelectionSuperscriptAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionSuperscript({Arg(v)})");
    public Task SetSelectionSubscriptAsync(bool v) => InvokeVoidAsync($"window.editorApi.setSelectionSubscript({Arg(v)})");
    public Task SetSelectionForegroundColorAsync(int rgb) => InvokeVoidAsync($"window.editorApi.setSelectionForegroundColor({rgb})");
    public Task SetSelectionHighlightColorAsync(int? rgb) => InvokeVoidAsync($"window.editorApi.setSelectionHighlightColor({Arg(rgb)})");
    public Task SetSelectionFontFamilyAsync(string fontName) => InvokeVoidAsync($"window.editorApi.setSelectionFontFamily({Arg(fontName)})");
    public Task SetSelectionFontSizeAsync(double points) => InvokeVoidAsync($"window.editorApi.setSelectionFontSize({points})");
    public Task SetSelectionLanguageAsync(int lcid) => InvokeVoidAsync($"window.editorApi.setSelectionLanguage({lcid})");
    public Task<int> GetSelectionLanguageAsync() => InvokeJsonAsync<int>("window.editorApi.getSelectionLanguage()");

    public async Task<EditorSelectionFormatting> GetSelectionFormattingAsync()
    {
        var json = await RawAsync("JSON.stringify(window.editorApi.getSelectionFormatting())");
        var inner = JsonSerializer.Deserialize<string>(json)!;
        var f = JsonNode.Parse(inner)!;
        return new EditorSelectionFormatting(
            (bool)f["bold"]!, (bool)f["italic"]!, (bool)f["underline"]!, (bool)f["strikethrough"]!,
            (bool)f["superscript"]!, (bool)f["subscript"]!,
            (string?)f["fontFace"], (int?)f["fontSize"], (string?)f["colour"], (string?)f["highlight"],
            (string)f["alignment"]!, (string)f["styleName"]!);
    }

    // -----------------------------------------------------------------
    // Paragraph formatting
    // -----------------------------------------------------------------

    public Task SetSelectionAlignmentAsync(string alignment) => InvokeVoidAsync($"window.editorApi.setSelectionAlignment({Arg(alignment)})");
    public Task SetSelectionLeftIndentAsync(int twips) => InvokeVoidAsync($"window.editorApi.setSelectionLeftIndent({twips})");
    public Task SetSelectionSpaceBeforeAsync(int twips) => InvokeVoidAsync($"window.editorApi.setSelectionSpaceBefore({twips})");
    public Task SetSelectionSpaceAfterAsync(int twips) => InvokeVoidAsync($"window.editorApi.setSelectionSpaceAfter({twips})");
    public Task SetSelectionHeadingLevelAsync(int level) => InvokeVoidAsync($"window.editorApi.setSelectionHeadingLevel({level})");
    public Task SetSelectionParagraphStyleNameAsync(string name) => InvokeVoidAsync($"window.editorApi.setSelectionParagraphStyleName({Arg(name)})");
    public Task<string> GetStyleNameAtCaretAsync() => InvokeJsonAsync<string>("window.editorApi.getStyleNameAtCaret()");

    public async Task<IReadOnlyList<(int Start, int End, string StyleName)>> GetParagraphStyleRangesAsync()
    {
        var json = await RawAsync("JSON.stringify(window.editorApi.getParagraphStyleRanges())");
        var inner = JsonSerializer.Deserialize<string>(json)!;
        var arr = JsonNode.Parse(inner)!.AsArray();
        var result = new List<(int, int, string)>();
        foreach (var item in arr)
        {
            var a = item!.AsArray();
            result.Add(((int)a[0]!, (int)a[1]!, (string)a[2]!));
        }
        return result;
    }

    // -----------------------------------------------------------------
    // Document-level formatting / view
    // -----------------------------------------------------------------

    public Task SetWholeDocumentFontAndColorAsync(string? fontFace, double? points, int? foreRgb) =>
        InvokeVoidAsync($"window.editorApi.setWholeDocumentFontAndColor({Arg(fontFace)}, {Arg(points)}, {Arg(foreRgb)})");
    public Task SetZoomAsync(int numerator, int denominator) => InvokeVoidAsync($"window.editorApi.setZoom({numerator}, {denominator})");
    public Task SetBackgroundColorAsync(int? rgb) => InvokeVoidAsync($"window.editorApi.setBackgroundColor({Arg(rgb)})");

    // -----------------------------------------------------------------
    // Edit commands
    // -----------------------------------------------------------------

    public Task UndoAsync() => InvokeVoidAsync("window.editorApi.undo()");
    public Task RedoAsync() => InvokeVoidAsync("window.editorApi.redo()");
    public Task CutAsync() => InvokeVoidAsync("window.editorApi.cut()");
    public Task CopyAsync() => InvokeVoidAsync("window.editorApi.copy()");
    public Task PasteAsync() => InvokeVoidAsync("window.editorApi.paste()");

    // -----------------------------------------------------------------
    // Images
    // -----------------------------------------------------------------

    public Task InsertImageAtCaretAsync(byte[] imageBytes, string mimeType, string? altText, int? width, int? height) =>
        InvokeVoidAsync($"window.editorApi.insertImageAtCaret({Arg(Convert.ToBase64String(imageBytes))}, {Arg(mimeType)}, {Arg(altText)}, {Arg(width)}, {Arg(height)})");

    public async Task<(int Index, string? AltText, byte[] Bytes)?> GetImageAtCaretAsync() =>
        await ParseImageResultAsync(await RawAsync("JSON.stringify(window.editorApi.getImageAtCaret())"));

    public async Task<(int Index, string? AltText, byte[] Bytes)?> GetImageAtAsync(int position) =>
        await ParseImageResultAsync(await RawAsync($"JSON.stringify(window.editorApi.getImageAt({position}))"));

    private static Task<(int Index, string? AltText, byte[] Bytes)?> ParseImageResultAsync(string outerJson)
    {
        var inner = JsonSerializer.Deserialize<string>(outerJson);
        if (inner is null || inner == "null") return Task.FromResult<(int, string?, byte[])?>(null);
        var node = JsonNode.Parse(inner)!;
        var dataUri = (string)node["dataUri"]!;
        var comma = dataUri.IndexOf(',');
        var bytes = Convert.FromBase64String(dataUri[(comma + 1)..]);
        return Task.FromResult<(int, string?, byte[])?>(((int)node["index"]!, (string?)node["altText"], bytes));
    }

    public Task SetImageAltTextAtAsync(int index, string altText) => InvokeVoidAsync($"window.editorApi.setImageAltTextAt({index}, {Arg(altText)})");

    // -----------------------------------------------------------------
    // Notes / tables / breaks
    // -----------------------------------------------------------------

    public Task InsertNoteRefAtCaretAsync(string noteId, string displayNumber) =>
        InvokeVoidAsync($"window.editorApi.insertNoteRefAtCaret({Arg(noteId)}, {Arg(displayNumber)})");

    public Task InsertTableAtCaretAsync(int rows, int cols, IReadOnlyList<IReadOnlyList<string>>? cellText = null) =>
        InvokeVoidAsync($"window.editorApi.insertTableAtCaret({rows}, {cols}, {Arg(cellText)})");

    public Task InsertPageBreakAtCaretAsync() => InvokeVoidAsync("window.editorApi.insertPageBreakAtCaret()");

    // -----------------------------------------------------------------
    // Spell check
    // -----------------------------------------------------------------

    public Task SetLiveSpellCheckAsync(bool enabled) => InvokeVoidAsync($"window.editorApi.setLiveSpellCheck({Arg(enabled)})");
    public Task<bool> IsLiveSpellCheckEnabledAsync() => InvokeJsonAsync<bool>("window.editorApi.isLiveSpellCheckEnabled()");

    // -----------------------------------------------------------------
    // Find / replace
    // -----------------------------------------------------------------

    public async Task<(int Start, int End)?> FindNextAsync(string pattern, bool matchCase, bool wholeWord, bool useRegex, int fromPosition, bool forward)
    {
        var json = await RawAsync($"JSON.stringify(window.editorApi.findNext({Arg(pattern)}, {Arg(matchCase)}, {Arg(wholeWord)}, {Arg(useRegex)}, {fromPosition}, {Arg(forward)}))");
        var inner = JsonSerializer.Deserialize<string>(json);
        if (inner is null || inner == "null") return null;
        var n = JsonNode.Parse(inner)!;
        return ((int)n["start"]!, (int)n["end"]!);
    }

    public Task<int> ReplaceAllAsync(string pattern, string replacement, bool matchCase, bool wholeWord, bool useRegex) =>
        InvokeJsonAsync<int>($"window.editorApi.replaceAll({Arg(pattern)}, {Arg(replacement)}, {Arg(matchCase)}, {Arg(wholeWord)}, {Arg(useRegex)})");

    public Task<bool> ReplaceSelectionIfMatchesAsync(string pattern, string replacement, bool matchCase, bool wholeWord, bool useRegex) =>
        InvokeJsonAsync<bool>($"window.editorApi.replaceSelectionIfMatches({Arg(pattern)}, {Arg(replacement)}, {Arg(matchCase)}, {Arg(wholeWord)}, {Arg(useRegex)})");

    // -----------------------------------------------------------------
    // Autocorrect / dirty tracking
    // -----------------------------------------------------------------

    public Task SetAutocorrectRulesAsync(IReadOnlyDictionary<string, string> rules) => InvokeVoidAsync($"window.editorApi.setAutocorrectRules({Arg(rules)})");
    public Task<bool> IsDirtyAsync() => InvokeJsonAsync<bool>("window.editorApi.isDirty()");
    public Task ClearDirtyAsync() => InvokeVoidAsync("window.editorApi.clearDirty()");
}
