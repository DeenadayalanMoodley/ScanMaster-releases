// Phase 17 of the WebView2/ProseMirror editor migration (plan "cozy-sniffing-zephyr.md").
// Re-runs Phase 11's 150,000-block performance measurement against the REAL production
// mapper/schema (ProseMirrorDocMapper.cs + editor-api.js), not the spike's raw HTML path --
// including the "small doc reload right after huge doc" scenario that showed a 27-52x
// slowdown in Phase 11. Automated, no NVDA needed. Launched via
// `ScanMaster.exe --editor-perf-harness`, writes results to
// %TEMP%\scanmaster-editor-perf-harness.log, auto-closes (unlike Phase 16's persistent
// NVDA-sweep harness -- this one has no human-facing component).
//
// Baselines this compares against:
//   - RichEdit (native, ScanMaster.RichEditSpike's RunHugeDocPerformanceCheck): ~2.7s cold load
//   - Phase 11 WebViewSpike (generic schema-basic HTML, ProseMirror): 2,606ms cold load,
//     194.5ms warm reload of 200 blocks right after a 150,000-block load (27x slower than
//     a cold 200-block load's 7.1ms)

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor.ProseMirror;

public static class EditorPerfHarness
{
    public static async Task RunAndLogAsync()
    {
        var log = new List<string>();
        void Log(string s) { log.Add(s); }

        var window = new Window { Width = 900, Height = 700, ShowInTaskbar = false, WindowStyle = WindowStyle.ToolWindow };
        var editor = new ScanMasterProseMirrorEditor();
        window.Content = editor;
        window.Show();

        void WriteLogNow()
        {
            var logPath = Path.Combine(Path.GetTempPath(), "scanmaster-editor-perf-harness.log");
            File.WriteAllLines(logPath, log);
        }

        try
        {
            await editor.InitializeAsync();
        }
        catch (Exception ex)
        {
            Log($"FAILED to initialize: {ex}");
            WriteLogNow();
            try { window.Close(); } catch { /* best-effort */ }
            return;
        }

        var hugeDoc = BuildDictionaryStyleDocument(150_000);
        var smallDoc = BuildDictionaryStyleDocument(200);

        // -- cold load: 150,000 blocks, split C# serialize vs JS execute --
        var (serializeMs, executeMs) = await editor.DebugLoadDocumentTimedAsync(hugeDoc);
        Log($"Cold load, 150,000 blocks: {serializeMs + executeMs} ms total (C# ToJson+ToJsonString: {serializeMs} ms, ExecuteScriptAsync/JS: {executeMs} ms) (RichEdit baseline: ~2,700 ms; Phase 11 spike: 2,606 ms)");
        WriteLogNow();

        // -- extract right back out, same huge doc, split JS/IPC vs C# parse --
        Document extractedHuge;
        try
        {
            var (extractExecuteMs, parseMs, doc) = await editor.DebugExtractDocumentTimedAsync(hugeDoc);
            extractedHuge = doc;
            Log($"Extract, 150,000 blocks: {extractExecuteMs + parseMs} ms total (ExecuteScriptAsync/JS: {extractExecuteMs} ms, C# JsonNode.Parse+FromJson: {parseMs} ms)");
        }
        catch (Exception ex)
        {
            // Deliberately NOT rethrown: App.xaml.cs's outer catch uses File.WriteAllText,
            // which would overwrite (not append to) the results already written here --
            // exactly what happened the first time this ran, silently discarding the "Cold
            // load" timing that had already succeeded. Log and return instead.
            Log($"Extract, 150,000 blocks: FAILED -- {ex.GetType().Name}: {ex.Message}");
            Log($"  stack trace: {ex}");
            WriteLogNow();
            try { window.Close(); } catch { /* best-effort */ }
            return;
        }
        Log($"  shape check: {extractedHuge.Pages[0].Blocks.Count} blocks extracted (expected 150,000)");
        WriteLogNow();

        // -- cold load: realistic single page, 200 blocks --
        var sw = Stopwatch.StartNew();
        await editor.LoadDocumentAsync(smallDoc);
        sw.Stop();
        Log($"Cold load, 200 blocks: {sw.ElapsedMilliseconds} ms (Phase 11 spike: 7.1 ms)");

        // -- reload the huge doc again so the "small doc right after huge doc" scenario --
        // -- is genuinely testing warm-after-huge, not warm-after-small --
        await editor.LoadDocumentAsync(hugeDoc);

        sw.Restart();
        await editor.LoadDocumentAsync(smallDoc);
        sw.Stop();
        Log($"Reload, 200 blocks immediately after a 150,000-block load: {sw.ElapsedMilliseconds} ms (Phase 11 spike: 194.5 ms, 27x slower than its own 7.1 ms cold load)");

        WriteLogNow();
        try { window.Close(); } catch { /* best-effort, see EditorApiHarness's identical pattern */ }
    }

    // Matches ScanMaster.WebViewSpike/web/shared/perf-doc.js's buildHugeDocHtml shape exactly:
    // short, uniform dictionary-entry-style paragraphs, representing the documented
    // 700-page/~150,000-block dictionary EPUB repro case (CHANGELOG.md v2.13.1).
    private static Document BuildDictionaryStyleDocument(int blockCount)
    {
        var blocks = new List<Block>(blockCount);
        for (var i = 1; i <= blockCount; i++)
        {
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Runs = new() { new Run { Text = $"Entry {i}. A short dictionary-style definition paragraph, representative of the documented 700-page/150,000-block repro case." } },
            });
        }
        return new Document
        {
            Pages = new() { new Page { Number = 1, Blocks = blocks } },
        };
    }
}
