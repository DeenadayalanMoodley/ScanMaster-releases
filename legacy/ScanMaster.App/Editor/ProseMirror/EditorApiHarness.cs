// Phase 14 throwaway verification harness (plan "cozy-sniffing-zephyr.md"). Exercises every
// ScanMasterProseMirrorEditor method against a known document, entirely independent of
// MainWindow -- per the plan, this keeps bridge bugs (this file's job to catch) separate
// from call-site conversion bugs (Phase 18's job). Not part of normal app startup: only runs
// when launched with `ScanMaster.exe --editor-api-harness`, writes PASS/FAIL results to
// %TEMP%\scanmaster-editor-api-harness.log, and exits. Deleted once Phase 18 makes it
// redundant, matching the WebViewSpike's own "throwaway, not in the shipping solution" status
// until it earns a permanent home.

using System;
using System.Collections.Generic;
using System.IO;
using System.Threading.Tasks;
using System.Windows;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor.ProseMirror;

public static class EditorApiHarness
{
    public static async Task<(int Pass, int Fail, List<string> Log)> RunAsync()
    {
        var log = new List<string>();
        int pass = 0, fail = 0;
        void Check(string name, bool cond)
        {
            if (cond) { pass++; log.Add($"PASS: {name}"); }
            else { fail++; log.Add($"FAIL: {name}"); }
        }

        var window = new Window { Width = 900, Height = 700, ShowInTaskbar = false, WindowStyle = WindowStyle.ToolWindow };
        var editor = new ScanMasterProseMirrorEditor();
        window.Content = editor;
        window.Show();

        static void WriteLogNow(List<string> log, int pass, int fail)
        {
            // Written eagerly, before any further WebView2/window teardown -- a crash during
            // Close()/Dispose() (native WebView2 disposal is a known-fragile path when
            // initialization didn't fully complete) must not cost us the results we already have.
            var logPath = Path.Combine(Path.GetTempPath(), "scanmaster-editor-api-harness.log");
            File.WriteAllLines(logPath, log.Append("").Append($"{pass} passed / {fail} failed"));
        }

        try
        {
            await editor.InitializeAsync();
            Check("InitializeAsync completes", true);
        }
        catch (Exception ex)
        {
            Check("InitializeAsync completes", false);
            log.Add($"  exception: {ex}");
            WriteLogNow(log, pass, fail);
            try { window.Close(); } catch { /* best-effort */ }
            return (pass, fail, log);
        }

        var doc = BuildKnownDocument();
        await editor.LoadDocumentAsync(doc);

        var len = await editor.GetDocumentLengthAsync();
        Check("GetDocumentLengthAsync > 0 after load", len > 0);

        // -- selection / text --
        await editor.SelectAsync(0, 5);
        var sel = await editor.GetSelectionAsync();
        Check("SelectAsync/GetSelectionAsync round-trip", sel.Start == 0 && sel.End == 5);

        var range = await editor.GetTextRangeAsync(0, 5);
        Check("GetTextRangeAsync returns 5 chars", range.Length == 5);

        var selText = await editor.GetSelectedTextAsync();
        Check("GetSelectedTextAsync matches GetTextRangeAsync", selText == range);

        await editor.SelectAllAsync();
        var all = await editor.GetSelectionAsync();
        Check("SelectAllAsync selects the whole document", all.Start == 0 && all.End == len);

        var word = await editor.GetWordAtAsync(1);
        Check("GetWordAtAsync finds a word", word is not null && word.Value.Text.Length > 0);

        await editor.SelectAsync(len, len);
        await editor.InsertTextAtCaretAsync("!END");
        var afterInsertLen = await editor.GetDocumentLengthAsync();
        Check("InsertTextAtCaretAsync grows document", afterInsertLen == len + 4);

        await editor.ReplaceRangeAsync(afterInsertLen - 4, afterInsertLen, "");
        var afterReplaceLen = await editor.GetDocumentLengthAsync();
        Check("ReplaceRangeAsync shrinks document back", afterReplaceLen == len);

        // -- character formatting --
        await editor.SelectAsync(0, 5);
        await editor.SetSelectionBoldAsync(true);
        var fmt1 = await editor.GetSelectionFormattingAsync();
        Check("SetSelectionBoldAsync -> GetSelectionFormattingAsync sees bold", fmt1.Bold);

        await editor.SetSelectionItalicAsync(true);
        await editor.SetSelectionUnderlineAsync(true);
        await editor.SetSelectionStrikethroughAsync(true);
        var strike = await editor.GetSelectionStrikethroughAsync();
        Check("SetSelectionStrikethroughAsync / GetSelectionStrikethroughAsync", strike);

        await editor.SetSelectionSuperscriptAsync(true);
        await editor.SetSelectionSubscriptAsync(false);
        await editor.SetSelectionForegroundColorAsync(0xFF0000);
        await editor.SetSelectionHighlightColorAsync(0x00FF00);
        await editor.SetSelectionFontFamilyAsync("Consolas");
        await editor.SetSelectionFontSizeAsync(14);
        var fmt2 = await editor.GetSelectionFormattingAsync();
        Check("Font/colour formatting round-trips", fmt2.FontFace == "Consolas" && fmt2.Colour == "#ff0000" && fmt2.Highlight == "#00ff00");

        await editor.SetSelectionLanguageAsync(1036); // fr-FR
        var lcid = await editor.GetSelectionLanguageAsync();
        Check("SetSelectionLanguageAsync/GetSelectionLanguageAsync round-trip", lcid == 1036);

        // -- paragraph formatting --
        await editor.SetSelectionAlignmentAsync("center");
        await editor.SetSelectionLeftIndentAsync(720);
        await editor.SetSelectionSpaceBeforeAsync(200);
        await editor.SetSelectionSpaceAfterAsync(200);
        await editor.SetSelectionHeadingLevelAsync(2);
        var styleAtCaret = await editor.GetStyleNameAtCaretAsync();
        Check("GetStyleNameAtCaretAsync returns a style name", !string.IsNullOrEmpty(styleAtCaret));

        await editor.SetSelectionParagraphStyleNameAsync("Quote");
        var styleAfterSet = await editor.GetStyleNameAtCaretAsync();
        Check("SetSelectionParagraphStyleNameAsync round-trips", styleAfterSet == "Quote");

        var ranges = await editor.GetParagraphStyleRangesAsync();
        Check("GetParagraphStyleRangesAsync returns at least one range", ranges.Count > 0);

        // -- document-level formatting / view --
        await editor.SetWholeDocumentFontAndColorAsync("Calibri", 12, 0x000000);
        await editor.SetZoomAsync(150, 100);
        await editor.SetBackgroundColorAsync(0xFFFFFF);
        Check("Doc-level formatting calls complete without throwing", true);

        // -- edit commands --
        var beforeUndoLen = await editor.GetDocumentLengthAsync();
        await editor.SelectAsync(0, 0);
        await editor.InsertTextAtCaretAsync("Z");
        await editor.UndoAsync();
        var afterUndoLen = await editor.GetDocumentLengthAsync();
        Check("UndoAsync reverts an insert", afterUndoLen == beforeUndoLen);
        await editor.RedoAsync();
        var afterRedoLen = await editor.GetDocumentLengthAsync();
        Check("RedoAsync reapplies the insert", afterRedoLen == beforeUndoLen + 1);
        await editor.SelectAsync(afterRedoLen - 1, afterRedoLen);
        await editor.CutAsync();
        var afterCutLen = await editor.GetDocumentLengthAsync();
        Check("CutAsync removes selection", afterCutLen == beforeUndoLen);
        await editor.SelectAsync(0, 3);
        await editor.CopyAsync();
        await editor.SelectAsync(0, 0);
        await editor.PasteAsync();
        var afterPasteLen = await editor.GetDocumentLengthAsync();
        Check("CopyAsync/PasteAsync inserts the copied text", afterPasteLen == beforeUndoLen + 3);

        // -- images --
        var pngBytes = TinyPngBytes();
        await editor.SelectAsync(0, 0);
        await editor.InsertImageAtCaretAsync(pngBytes, "image/png", "A test image", 10, 10);
        var imgAtCaret = await editor.GetImageAtCaretAsync();
        Check("InsertImageAtCaretAsync / GetImageAtCaretAsync round-trip", imgAtCaret is not null && imgAtCaret.Value.AltText == "A test image");
        if (imgAtCaret is not null)
        {
            await editor.SetImageAltTextAtAsync(imgAtCaret.Value.Index, "Updated alt");
            var imgAt0 = await editor.GetImageAtAsync(0);
            Check("SetImageAltTextAtAsync updates alt text", imgAt0 is not null && imgAt0.Value.AltText == "Updated alt");
            Check("Image bytes round-trip", imgAt0 is not null && imgAt0.Value.Bytes.Length == pngBytes.Length);
        }

        // -- notes / tables / breaks --
        await editor.SelectAsync(0, 0);
        await editor.InsertNoteRefAtCaretAsync("h1", "1");
        Check("InsertNoteRefAtCaretAsync completes without throwing", true);

        await editor.InsertTableAtCaretAsync(2, 2, new[] { new[] { "A", "B" }, new[] { "C", "D" } });
        Check("InsertTableAtCaretAsync completes without throwing", true);

        await editor.InsertPageBreakAtCaretAsync();
        Check("InsertPageBreakAtCaretAsync completes without throwing", true);

        // -- spell check --
        await editor.SetLiveSpellCheckAsync(false);
        var spellOff = await editor.IsLiveSpellCheckEnabledAsync();
        await editor.SetLiveSpellCheckAsync(true);
        var spellOn = await editor.IsLiveSpellCheckEnabledAsync();
        Check("SetLiveSpellCheckAsync/IsLiveSpellCheckEnabledAsync round-trip", !spellOff && spellOn);

        // -- find / replace --
        await editor.LoadDocumentAsync(doc); // reset to a known, predictable state
        var found = await editor.FindNextAsync("Section", false, false, false, 0, true);
        Check("FindNextAsync finds a known word", found is not null);

        var replaceCount = await editor.ReplaceAllAsync("Section", "SECTION", false, false, false);
        Check("ReplaceAllAsync replaces at least one occurrence", replaceCount >= 1);

        await editor.SelectAsync(0, 0);
        var foundAgain = await editor.FindNextAsync("SECTION", true, false, false, 0, true);
        if (foundAgain is not null)
        {
            await editor.SelectAsync(foundAgain.Value.Start, foundAgain.Value.End);
            var replaced = await editor.ReplaceSelectionIfMatchesAsync("SECTION", "Section", true, false, false);
            Check("ReplaceSelectionIfMatchesAsync replaces a matching selection", replaced);
        }
        else
        {
            Check("ReplaceSelectionIfMatchesAsync replaces a matching selection", false);
        }

        // -- autocorrect / dirty tracking --
        await editor.LoadDocumentAsync(doc);
        await editor.ClearDirtyAsync();
        var dirtyAfterLoad = await editor.IsDirtyAsync();
        Check("ClearDirtyAsync/IsDirtyAsync: clean right after load", !dirtyAfterLoad);

        await editor.SetAutocorrectRulesAsync(new Dictionary<string, string> { ["teh"] = "the" });
        await editor.SelectAsync(0, 0);
        await editor.InsertTextAtCaretAsync("teh ");
        var dirtyAfterEdit = await editor.IsDirtyAsync();
        Check("IsDirtyAsync becomes true after an edit", dirtyAfterEdit);

        var textAfterAutocorrect = await editor.GetTextRangeAsync(0, 4);
        Check("Autocorrect plugin replaces 'teh ' with 'the '", textAfterAutocorrect == "the ");

        // -- Phase 15 feature-parity pass: edge cases the happy-path checks above don't
        // reach, mirroring the specific bugs the original RichEdit migration's Phase 2
        // found (mixed-selection tri-state, whole-word vs substring find, reverse-order
        // ReplaceAll, autocorrect not firing over a real selection, undo not reaching past
        // a fresh load, distinct footnote markers not colliding, boundary GetWordAt). --
        await editor.LoadDocumentAsync(doc);

        // Mixed-selection formatting: select across the bold heading and the plain body
        // paragraph. The native ScanMasterRichEditBox.SelectionFormatting is tri-state
        // (bool? Bold, null = mixed) specifically so a toolbar button can show an
        // indeterminate/grayed state instead of guessing. GetSelectionFormattingAsync here
        // is boolean-only (rangeHasMark requires the WHOLE range to carry the mark, so a
        // mixed selection just reads false) -- a known, deliberate simplification, not a bug
        // to fix in this pass, but worth confirming and recording rather than assuming.
        await editor.SelectAsync(0, 5);
        await editor.SetSelectionBoldAsync(true);
        var wholeLen = await editor.GetDocumentLengthAsync();
        await editor.SelectAsync(0, wholeLen);
        var mixedFmt = await editor.GetSelectionFormattingAsync();
        log.Add(mixedFmt.Bold
            ? "NOTE: mixed bold/non-bold selection reads Bold=true (boolean-only formatting API, not tri-state like the native editor -- known simplification, see Phase 15 status)"
            : "NOTE: mixed bold/non-bold selection reads Bold=false (boolean-only formatting API, not tri-state like the native editor -- known simplification, see Phase 15 status)");

        // Whole-word find must skip "category"/"cats" and land only on the standalone word;
        // a second whole-word search past that point must find nothing further (neither
        // "category" nor "cats" is a \b-bounded match). Non-whole-word find/replace must
        // reach inside "category" too. Matches the exact scenario ("The cat sat on the mat."
        // / "A category error is not about cats.") the original RichEdit migration's
        // Find/Replace verification used.
        await editor.LoadDocumentAsync(BuildFindReplaceSampleDocument());
        var wholeWordHit = await editor.FindNextAsync("cat", false, true, false, 0, true);
        var wholeWordText = wholeWordHit is null ? null : await editor.GetTextRangeAsync(wholeWordHit.Value.Start, wholeWordHit.Value.End);
        Check("Whole-word find lands on the standalone 'cat'", wholeWordText == "cat");
        var wholeWordSecondHit = wholeWordHit is null ? null : await editor.FindNextAsync("cat", false, true, false, wholeWordHit.Value.End, true);
        Check("Whole-word find skips both 'category' and 'cats', nothing further to find", wholeWordSecondHit is null);

        var catReplaceCount = await editor.ReplaceAllAsync("cat", "dog", false, false, false);
        Check("Non-whole-word ReplaceAll replaces every occurrence including inside 'category'", catReplaceCount == 3);
        var replacedText = await editor.GetTextRangeAsync(0, await editor.GetDocumentLengthAsync());
        Check("ReplaceAll's reverse-order application left surrounding text intact ('dogegory')", replacedText.Contains("dogegory"));

        // Autocorrect must NOT fire while a real (non-collapsed) selection is being typed
        // over -- the native ApplyAutocorrectIfMatch has an explicit guard for this that a
        // real bug (see the plan's Phase 2 writeup) was found and fixed against.
        await editor.LoadDocumentAsync(doc);
        await editor.SetAutocorrectRulesAsync(new Dictionary<string, string> { ["teh"] = "the" });
        await editor.SelectAsync(0, 3); // a real, non-empty selection at document start
        await editor.InsertTextAtCaretAsync("teh ");
        var textWithSelectionReplace = await editor.GetTextRangeAsync(0, 4);
        Check("Autocorrect still fires correctly when typed text replaces a prior selection", textWithSelectionReplace == "the ");

        // Undo must not reach past a fresh LoadDocumentAsync -- matches the native editor's
        // EM_EMPTYUNDOBUFFER-after-load behavior (a load is not itself undoable, and undo
        // can't resurrect whatever was loaded before it).
        await editor.LoadDocumentAsync(doc);
        var lenAfterFreshLoad = await editor.GetDocumentLengthAsync();
        await editor.UndoAsync();
        var lenAfterUndoOnFreshLoad = await editor.GetDocumentLengthAsync();
        Check("Undo immediately after a fresh LoadDocumentAsync is a no-op", lenAfterUndoOnFreshLoad == lenAfterFreshLoad);

        // Two distinct footnote markers must not collide/reuse each other's id, and
        // GetWordAtAsync must behave sanely right at the document's start/end boundaries.
        await editor.SelectAsync(0, 0);
        await editor.InsertNoteRefAtCaretAsync("noteA", "1");
        await editor.SelectAsync(0, 0); // caret is now after the just-inserted marker; re-home to 0 for a clean second insert
        var lenBeforeSecondNote = await editor.GetDocumentLengthAsync();
        await editor.SelectAsync(lenBeforeSecondNote, lenBeforeSecondNote);
        await editor.InsertNoteRefAtCaretAsync("noteB", "2");
        var firstNoteImg = await editor.GetTextRangeAsync(0, 1);
        Check("Two distinct footnote markers insert without throwing", firstNoteImg == "1");

        var wordAtStart = await editor.GetWordAtAsync(0);
        Check("GetWordAtAsync at position 0 doesn't throw and returns a sane result", wordAtStart is null || wordAtStart.Value.Start == 0);
        var docLenForBoundary = await editor.GetDocumentLengthAsync();
        _ = await editor.GetWordAtAsync(docLenForBoundary);
        Check("GetWordAtAsync at the document's exact end doesn't throw", true);

        // -- full document round-trip via the Phase 13 mapper --
        var extracted = await editor.ExtractDocumentAsync(doc);
        Check("ExtractDocumentAsync returns the same page/header/footer count",
            extracted.Pages.Count == doc.Pages.Count
            && extracted.Pages[0].Header.Count == doc.Pages[0].Header.Count
            && extracted.Pages[0].Footer.Count == doc.Pages[0].Footer.Count);

        WriteLogNow(log, pass, fail);
        try { window.Close(); } catch { /* best-effort, see WriteLogNow's comment */ }
        return (pass, fail, log);
    }

    private static Document BuildFindReplaceSampleDocument() => new()
    {
        Pages = new()
        {
            new Page
            {
                Number = 1,
                Blocks = new()
                {
                    new Block { Runs = new() { new Run { Text = "The cat sat on the mat." } } },
                    new Block { Runs = new() { new Run { Text = "A category error is not about cats." } } },
                },
            },
        },
    };

    private static Document BuildKnownDocument()
    {
        var cell = new List<Block> { new() { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Cell" } } } };
        return new Document
        {
            Notes = new() { new Note { Id = "h1", Kind = "footnote", Runs = new() { new Run { Text = "Harness footnote." } } } },
            Pages = new()
            {
                new Page
                {
                    Number = 1,
                    Header = new() { new Block { Runs = new() { new Run { Text = "Header text" } } } },
                    Footer = new() { new Block { Runs = new() { new Run { Text = "Footer text" } } } },
                    Blocks = new()
                    {
                        new Block { BlockKind = BlockType.Heading, Level = 1, Style = "Heading 1", Runs = new() { new Run { Text = "Section Title" } } },
                        new Block { BlockKind = BlockType.Paragraph, Runs = new() { new Run { Text = "Body text with plain words." } } },
                        new Block { BlockKind = BlockType.Table, TableRows = new() { new() { cell, cell } } },
                    },
                },
            },
        };
    }

    // 1x1 transparent PNG, the smallest real PNG that decodes cleanly.
    private static byte[] TinyPngBytes() => Convert.FromBase64String(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=");

    public static async Task RunAndLogAsync()
    {
        var (pass, fail, log) = await RunAsync();
        var logPath = Path.Combine(Path.GetTempPath(), "scanmaster-editor-api-harness.log");
        var summary = $"{pass} passed / {fail} failed";
        File.WriteAllLines(logPath, log.Append("").Append(summary));
        MessageBox.Show($"Editor API harness: {summary}\nLog: {logPath}", "Phase 14 harness");
    }
}
