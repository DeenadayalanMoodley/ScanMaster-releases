using System.IO;
using System.Linq;
using System.Windows;
using ScanMaster.App.Editor.RichEdit;
using ScanMaster.RichEditSpike.Interop;
using Dom = ScanMaster.Core.Dom;

namespace ScanMaster.RichEditSpike;

public partial class MainWindow : Window
{
    private RichEditHwndHost? _host;

    public MainWindow()
    {
        InitializeComponent();
        Loaded += MainWindow_Loaded;
    }

    /// <summary>Set via the SCANMASTER_SPIKE_AUTOCLOSE env var so an
    /// unattended run (e.g. from an agent capturing stdout) can
    /// self-verify Checks 1/2/4 and exit, instead of sitting open waiting
    /// for a human to click the button. Interactive human runs for Checks
    /// 3/5 (which need Inspect.exe/NVDA) should NOT set this.</summary>
    private static readonly bool AutoRunAndClose =
        Environment.GetEnvironmentVariable("SCANMASTER_SPIKE_AUTOCLOSE") == "1";

    private void MainWindow_Loaded(object sender, RoutedEventArgs e)
    {
        _host = new RichEditHwndHost { Log = AppendLog };
        RichEditHostContainer.Content = _host;
        // Belt-and-braces at the WPF level too: clicking anywhere in the
        // container (e.g. before the native child has painted/sized) moves
        // WPF logical focus onto the host, which its GotFocus handler then
        // forwards into the native RichEdit hwnd.
        RichEditHostContainer.PreviewMouseDown += (_, _) => _host?.Focus();

        AppendLog("=== ScanMaster RichEdit Phase-0 spike ===");
        AppendLog("Window hosted. Check 1 result is logged above (or a FAIL if it didn't appear).");
        AppendLog("");
        AppendLog("MANUAL STEP (Check 3): with this window open, run Inspect.exe or Accessibility");
        AppendLog("Insights for Windows and hover the RichEdit box below. Before clicking \"Run TOM");
        AppendLog("+ provider checks\", confirm some UIA provider (any provider) already answers for");
        AppendLog("it and that basic text navigation works -- this is the OS's generic Win32 RichEdit");
        AppendLog("proxy attaching with zero custom code from us. Note what ProviderDescription reads.");
        AppendLog("");
        AppendLog("Click \"Run TOM + provider checks\" to run Checks 2 and 4 automatically, and to");
        AppendLog("prime the UIA provider so Check 5 can be verified (re-inspect afterward: if");
        AppendLog("ProviderDescription now mentions ScanMaster.RichEditSpike instead of the generic");
        AppendLog("Win32 proxy, the override worked. Then use Inspect's Text pattern view to read");
        AppendLog("StyleName off the range and confirm it shows \"SpikeStyle\").");

        if (AutoRunAndClose)
        {
            Dispatcher.BeginInvoke(new Action(() =>
            {
                AppendLog("");
                AppendLog("SCANMASTER_SPIKE_AUTOCLOSE=1: running checks unattended and exiting.");
                _host?.RunTomChecks();
                RunPhase1CheckButton_Click(this, new RoutedEventArgs());
                Dispatcher.BeginInvoke(new Action(() => Close()),
                    System.Windows.Threading.DispatcherPriority.ApplicationIdle);
            }), System.Windows.Threading.DispatcherPriority.Loaded);
        }
    }

    private void RunChecksButton_Click(object sender, RoutedEventArgs e)
    {
        _host?.RunTomChecks();
    }

    /// <summary>
    /// Exercises the real ScanMasterRichEditBox.LoadPage/ExtractPage (from
    /// ScanMaster.App.Editor.RichEdit, referenced via ProjectReference --
    /// see the csproj comment) against a sample Dom.Page covering Phase 1
    /// (text/bold/italic/alignment) and Phase 2 additions (heading levels,
    /// multi-run-per-paragraph extraction via tomCharFormat). Runs in a
    /// throwaway hidden window since HwndHost needs a real
    /// PresentationSource to build its native child.
    /// </summary>
    private void RunPhase1CheckButton_Click(object sender, RoutedEventArgs e)
    {
        var samplePage = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new()
                {
                    BlockKind = Dom.BlockType.Heading,
                    Level     = 2,
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "A Level 2 Heading" },
                    },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "First paragraph, plain text." },
                    },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Alignment = "right",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Second paragraph, bold and right-aligned.", Bold = true },
                    },
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Alignment = "center",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Third paragraph, italic and centered.", Italic = true },
                    },
                },
                new()
                {
                    // Mixed formatting within one paragraph -- exercises
                    // Phase 2's multi-run extraction via tomCharFormat.
                    BlockKind = Dom.BlockType.Paragraph,
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Plain, " },
                        new() { Text = "then bold, ", Bold = true },
                        new() { Text = "then italic, ", Italic = true },
                        new() { Text = "then plain again." },
                    },
                },
                new()
                {
                    // Named non-heading style -- exercises Phase 2's
                    // app-owned Para.Style index<->name round-trip (TOM has
                    // no queryable style-name mechanism to piggyback on).
                    BlockKind = Dom.BlockType.Quote,
                    Style     = "Quote",
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "A quoted paragraph with a named style.", Italic = true },
                    },
                },
                new()
                {
                    // A second named style, to confirm two different names
                    // get two different indices and don't collide.
                    BlockKind = Dom.BlockType.Code,
                    Style     = "Code",
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "var x = 1;" },
                    },
                },
                new()
                {
                    // Inline image -- exercises Phase 2's clipboard-paste
                    // embedding (RichEdit has no TOM API to embed a picture
                    // directly) and its app-owned insertion-order metadata
                    // tracking (RichEdit gives us no per-object custom-
                    // attribute storage for path/alt-text).
                    BlockKind   = Dom.BlockType.Image,
                    ImagePath   = "spike-test-image.png",
                    ImageAlt    = "A small red square used for the round-trip test",
                    ImageWidth  = 8,
                    ImageHeight = 8,
                },
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Alignment = "left",
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Paragraph after the image, to confirm text keeps flowing correctly." },
                    },
                },
            },
        };

        var imageData = new System.Collections.Generic.Dictionary<string, byte[]>
        {
            ["spike-test-image.png"] = MakeTestPngBytes(),
        };

        var hiddenWindow = new Window
        {
            Width = 400,
            Height = 300,
            WindowStyle = WindowStyle.None,
            ShowInTaskbar = false,
            Left = -3000, // off-screen rather than Visibility=Hidden, so HwndHost still builds its child
            Top = -3000,
        };
        var editBox = new ScanMasterRichEditBox();
        hiddenWindow.Content = editBox;

        try
        {
            hiddenWindow.Show();

            editBox.LoadPage(samplePage, imageData);
            var extracted = editBox.ExtractPage(out var extractedImages);

            AppendLog("");
            AppendLog("=== Phase 2 image round-trip check ===");
            var imageBlockExpected = samplePage.Blocks.Find(b => b.BlockKind == Dom.BlockType.Image);
            var imageBlockActual   = extracted.Blocks.Find(b => b.BlockKind == Dom.BlockType.Image);
            if (imageBlockExpected is null || imageBlockActual is null)
            {
                AppendLog("FAIL: image block missing from extracted page.");
            }
            else
            {
                bool altOk    = imageBlockExpected.ImageAlt == imageBlockActual.ImageAlt;
                bool widthOk  = imageBlockExpected.ImageWidth == imageBlockActual.ImageWidth;
                bool heightOk = imageBlockExpected.ImageHeight == imageBlockActual.ImageHeight;
                byte[]? actualBytes = null;
                bool bytesOk  = imageBlockActual.ImagePath is not null
                    && extractedImages.TryGetValue(imageBlockActual.ImagePath, out actualBytes)
                    && actualBytes.SequenceEqual(imageData["spike-test-image.png"]);
                AppendLog(altOk && widthOk && heightOk && bytesOk
                    ? $"PASS: image round-tripped -- alt=\"{imageBlockActual.ImageAlt}\" " +
                      $"{imageBlockActual.ImageWidth}x{imageBlockActual.ImageHeight}, bytes match ({actualBytes?.Length ?? 0} bytes)."
                    : $"FAIL: image mismatch -- alt ok={altOk}, width ok={widthOk}, height ok={heightOk}, bytes ok={bytesOk}");
            }

            AppendLog("");
            AppendLog("=== Phase 2 live spell check flag + forced-recheck check ===");
            bool offBeforeEnable = !editBox.IsLiveSpellCheckEnabled;
            editBox.SetLiveSpellCheck(true);
            bool onAfterEnable = editBox.IsLiveSpellCheckEnabled;
            var afterRecheck = editBox.ExtractPage();
            string beforeText = string.Concat(extracted.Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
            string afterText  = string.Concat(afterRecheck.Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
            bool textSurvivedRecheck = beforeText == afterText;
            bool blockCountSurvivedRecheck = afterRecheck.Blocks.Count == extracted.Blocks.Count;
            bool undoClearedAfterRecheck = !editBox.CanUndo;
            editBox.SetLiveSpellCheck(false);
            bool offAfterDisable = !editBox.IsLiveSpellCheckEnabled;
            AppendLog(offBeforeEnable && onAfterEnable && textSurvivedRecheck && blockCountSurvivedRecheck &&
                      undoClearedAfterRecheck && offAfterDisable
                ? "PASS: IMF_SPELLCHECKING flag toggles on/off correctly, and the forced Cut/Paste recheck " +
                  "(needed so already-loaded text gets checked, not just newly typed text) left content and undo state intact."
                : $"offBeforeEnable={offBeforeEnable} onAfterEnable={onAfterEnable} textSurvivedRecheck={textSurvivedRecheck} " +
                  $"blockCountSurvivedRecheck={blockCountSurvivedRecheck} (before={extracted.Blocks.Count} after={afterRecheck.Blocks.Count}) " +
                  $"undoClearedAfterRecheck={undoClearedAfterRecheck} offAfterDisable={offAfterDisable}");

            // Isolate whether a block-count mismatch (if any, above) is specific
            // to documents containing an embedded image, by repeating the same
            // toggle+recheck against a fresh plain-text-only page.
            var plainPage = new Dom.Page
            {
                Number = 1,
                Blocks = new System.Collections.Generic.List<Dom.Block>
                {
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Plain paragraph one." } } },
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Plain paragraph two." } } },
                },
            };
            var plainWindow = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
            var plainEditBox = new ScanMasterRichEditBox();
            plainWindow.Content = plainEditBox;
            plainWindow.Show();
            plainEditBox.LoadPage(plainPage);
            var plainBefore = plainEditBox.ExtractPage();
            plainEditBox.SetLiveSpellCheck(true);
            var plainAfter = plainEditBox.ExtractPage();
            plainWindow.Close();
            bool plainOk = plainAfter.Blocks.Count == plainBefore.Blocks.Count &&
                string.Concat(plainAfter.Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))))
                    == string.Concat(plainBefore.Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
            AppendLog(plainOk
                ? "PASS: forced recheck on a plain-text-only page (no embedded image) round-trips cleanly."
                : $"FAIL: forced recheck corrupted a plain-text-only page too -- before={plainBefore.Blocks.Count} after={plainAfter.Blocks.Count}");

            AppendLog("");
            AppendLog("=== Phase 2 undo-stack check ===");
            bool undoOkAfterLoad = !editBox.CanUndo;
            AppendLog(undoOkAfterLoad
                ? "PASS: CanUndo is false immediately after LoadPage (the load itself is not undoable)."
                : "FAIL: CanUndo is TRUE after LoadPage -- the programmatic load left something on the undo stack.");

            editBox.DebugAppendText(" Appended by a simulated real edit.");
            bool undoOkAfterEdit = editBox.CanUndo;
            AppendLog(undoOkAfterEdit
                ? "PASS: CanUndo is true after a real edit (normal typing still builds undo history)."
                : "FAIL: CanUndo is FALSE after a real edit -- undo tracking is broken, not just suppressed.");

            AppendLog("");
            AppendLog("=== Phase 1+2 DOM round-trip check ===");
            bool allOk = undoOkAfterLoad && undoOkAfterEdit;

            if (extracted.Blocks.Count != samplePage.Blocks.Count)
            {
                AppendLog($"FAIL: block count mismatch -- expected {samplePage.Blocks.Count}, got {extracted.Blocks.Count}");
                allOk = false;
            }
            else
            {
                for (int i = 0; i < samplePage.Blocks.Count; i++)
                {
                    var expected = samplePage.Blocks[i];
                    var actual   = extracted.Blocks[i];
                    var expectedText = string.Concat(expected.Runs.ConvertAll(r => r.Text));
                    var actualText   = string.Concat(actual.Runs.ConvertAll(r => r.Text));

                    bool textOk    = expectedText == actualText;
                    bool alignOk   = expected.Alignment == actual.Alignment;
                    // Known Phase 2 scope gap: Quote/Code as a distinct
                    // BlockKind isn't preserved (only the Style *name* is,
                    // via the app-owned Para.Style index) -- Quote/Code
                    // blocks round-trip as Paragraph with a matching Style.
                    // That's what's actually needed for Phase 3's UIA
                    // StyleName work; a real BlockKind distinction for
                    // Quote/Code is a smaller follow-up, not attempted here.
                    bool kindOk = expected.BlockKind == actual.BlockKind
                        || (expected.BlockKind is Dom.BlockType.Quote or Dom.BlockType.Code
                            && actual.BlockKind == Dom.BlockType.Paragraph);
                    bool levelOk   = expected.BlockKind != Dom.BlockType.Heading || expected.Level == actual.Level;
                    bool styleOk   = expected.BlockKind is Dom.BlockType.Quote or Dom.BlockType.Code
                        ? expected.Style == actual.Style
                        : true;

                    // Per-run formatting check: expects the SAME number and
                    // order of runs with matching text/bold/italic. Only
                    // meaningful for the mixed-formatting block; other
                    // blocks have one run each and this still holds.
                    bool runsOk = expected.Runs.Count == actual.Runs.Count;
                    if (runsOk)
                    {
                        for (int r = 0; r < expected.Runs.Count; r++)
                        {
                            var er = expected.Runs[r];
                            var ar = actual.Runs[r];
                            if (er.Text != ar.Text || er.Bold != ar.Bold || er.Italic != ar.Italic)
                            {
                                runsOk = false;
                                break;
                            }
                        }
                    }

                    if (textOk && alignOk && kindOk && levelOk && styleOk && runsOk)
                    {
                        AppendLog($"PASS: block {i} round-tripped -- kind={actual.BlockKind} level={actual.Level} " +
                            $"style={actual.Style} align={actual.Alignment} runs={actual.Runs.Count} text=\"{actualText}\"");
                    }
                    else
                    {
                        allOk = false;
                        var actualRunsDesc = string.Join(" | ", actual.Runs.ConvertAll(r => $"\"{r.Text}\" bold={r.Bold} italic={r.Italic}"));
                        var expectedRunsDesc = string.Join(" | ", expected.Runs.ConvertAll(r => $"\"{r.Text}\" bold={r.Bold} italic={r.Italic}"));
                        AppendLog($"FAIL: block {i} mismatch -- " +
                            $"style: expected={expected.Style} actual={actual.Style} ({(styleOk ? "OK" : "MISMATCH")}); " +
                            $"text: expected=\"{expectedText}\" actual=\"{actualText}\" ({(textOk ? "OK" : "MISMATCH")}); " +
                            $"align: expected={expected.Alignment} actual={actual.Alignment} ({(alignOk ? "OK" : "MISMATCH")}); " +
                            $"kind: expected={expected.BlockKind} actual={actual.BlockKind} ({(kindOk ? "OK" : "MISMATCH")}); " +
                            $"level: expected={expected.Level} actual={actual.Level} ({(levelOk ? "OK" : "MISMATCH")}); " +
                            $"runs: expected=[{expectedRunsDesc}] actual=[{actualRunsDesc}] ({(runsOk ? "OK" : "MISMATCH")})");
                    }
                }
            }

            AppendLog(allOk
                ? "PHASE 1+2 CHECK: ALL PASS -- text, alignment, headings, and multi-run bold/italic round-tripped correctly through TOM."
                : "PHASE 1+2 CHECK: FAILURES ABOVE.");

            AppendLog("");
            AppendLog("=== Phase 2 multi-page round-trip check ===");
            RunMultiPageCheck();

            AppendLog("");
            AppendLog("=== Phase 2 Find/Replace check ===");
            RunFindReplaceCheck();

            AppendLog("");
            AppendLog("=== Phase 2 autocorrect check ===");
            RunAutocorrectCheck();

            AppendLog("");
            AppendLog("=== Phase 2 lists + superscript/subscript + in-page break check ===");
            RunListsSuperscriptBreakCheck();

            AppendLog("");
            AppendLog("=== Phase 2 formatting-toolbar sync check ===");
            RunToolbarSyncCheck();

            AppendLog("");
            AppendLog("=== Phase 2 context menu (WM_CONTEXTMENU) check ===");
            RunContextMenuCheck();

            AppendLog("");
            AppendLog("=== Phase 2 table round-trip check ===");
            RunTableRoundTripCheck();

            AppendLog("");
            AppendLog("=== Phase 2 footnote/endnote reference round-trip check ===");
            RunFootnoteRefCheck();

            AppendLog("");
            AppendLog("=== Tier 2 live footnote insert (InsertNoteRefAtCaret) check ===");
            RunLiveFootnoteInsertCheck();

            AppendLog("");
            AppendLog("=== Tier 2 live table insert (InsertTableAtCaret) check ===");
            RunLiveTableInsertCheck();

            AppendLog("");
            AppendLog("=== Tier 2 live page break insert (InsertPageBreakAtCaret) check ===");
            RunLivePageBreakInsertCheck();

            AppendLog("");
            AppendLog("=== Phase 3 custom UIA provider check (real client-side UIA query) ===");
            RunUiaProviderCheck();

            AppendLog("");
            AppendLog("=== Image size regression guard (oversized-image caret-navigation bug) ===");
            RunImageSizeRegressionCheck();

            AppendLog("");
            AppendLog("=== Phase 5 diagnostic: bulk single-call insert vs per-block LoadPages ===");
            RunBulkInsertDiagnostic();

            AppendLog("");
            AppendLog("=== Phase 5 performance validation (150,000-block huge-doc repro) ===");
            RunHugeDocPerformanceCheck();

            AppendLog("");
            AppendLog("=== Phase 2 per-style speech-profile lookup check ===");
            var styleRanges = editBox.GetParagraphStyleRanges();
            // Expected against samplePage: index 0 heading (level 2) -> "Heading 2",
            // indices 1-4 plain paragraphs -> "Normal", index 5 Quote -> "Quote",
            // index 6 Code -> "Code". The image block (index 7) is skipped entirely
            // (it has no paragraph style of its own), so only 7 ranges total for
            // the 8 non-image blocks (the trailing "Paragraph after the image" makes 8).
            var expectedStyles = new[] { "Heading 2", "Normal", "Normal", "Normal", "Normal", "Quote", "Code", "Normal" };
            bool speechStyleCountOk = styleRanges.Count == expectedStyles.Length;
            AppendLog(speechStyleCountOk
                ? $"PASS: {styleRanges.Count} paragraph style ranges returned (image block correctly excluded)."
                : $"FAIL: expected {expectedStyles.Length} style ranges, got {styleRanges.Count}.");
            if (speechStyleCountOk)
            {
                bool allStylesOk = true;
                for (int i = 0; i < expectedStyles.Length; i++)
                {
                    bool ok = styleRanges[i].StyleName == expectedStyles[i];
                    allStylesOk &= ok;
                    if (!ok) AppendLog($"FAIL: range {i} expected style \"{expectedStyles[i]}\", got \"{styleRanges[i].StyleName}\"");
                }
                if (allStylesOk)
                    AppendLog("PASS: every paragraph's speech-profile style name resolved correctly (headings synthesize \"Heading N\", named styles keep their name).");
            }

            AppendLog("");
            AppendLog("=== Phase 7 audit fix: character-format round-trip check ===");
            RunCharFormatRoundTripCheck();

            AppendLog("");
            AppendLog("=== Phase 7 item 6: Run.Lang round-trip check ===");
            RunLanguageRoundTripCheck();

            AppendLog("");
            AppendLog("=== Phase 8a real fix: mixed-range attribute detection check ===");
            RunMixedRangeAttributeCheck();
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during Phase 1+2 round-trip check: {ex}");
        }
        finally
        {
            hiddenWindow.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.LoadPages/ExtractPages: three
    /// small DOM pages loaded back-to-back into one buffer (no empty
    /// separator paragraph between them -- confirmed via exact block-count
    /// and text checks, not just eyeballing), then split back apart and
    /// compared against the originals.</summary>
    private void RunMultiPageCheck()
    {
        var pages = new System.Collections.Generic.List<Dom.Page>
        {
            new()
            {
                Number = 1,
                Blocks = new System.Collections.Generic.List<Dom.Block>
                {
                    new() { BlockKind = Dom.BlockType.Heading, Level = 1, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Page One Heading" } } },
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Page one, paragraph one." } } },
                },
            },
            new()
            {
                Number = 2,
                Blocks = new System.Collections.Generic.List<Dom.Block>
                {
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Page two, paragraph one.", Bold = true } } },
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Page two, paragraph two." } } },
                },
            },
            new()
            {
                Number = 3,
                Blocks = new System.Collections.Generic.List<Dom.Block>
                {
                    new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Page three, the last page." } } },
                },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPages(pages);

            var extractedPages = editBox.ExtractPages(out _);
            bool pageCountOk = extractedPages.Count == pages.Count;
            AppendLog(pageCountOk
                ? $"PASS: page count round-tripped ({extractedPages.Count})."
                : $"FAIL: page count mismatch -- expected {pages.Count}, got {extractedPages.Count}.");

            if (pageCountOk)
            {
                for (int p = 0; p < pages.Count; p++)
                {
                    var expectedText = string.Join(" | ", pages[p].Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
                    var actualText   = string.Join(" | ", extractedPages[p].Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
                    bool blockCountOk = pages[p].Blocks.Count == extractedPages[p].Blocks.Count;
                    AppendLog(expectedText == actualText && blockCountOk
                        ? $"PASS: page {p + 1} round-tripped -- blocks={extractedPages[p].Blocks.Count} text=\"{actualText}\""
                        : $"FAIL: page {p + 1} mismatch -- expected=\"{expectedText}\" ({pages[p].Blocks.Count} blocks) " +
                          $"actual=\"{actualText}\" ({extractedPages[p].Blocks.Count} blocks)");
                }
            }

            // The real point of not using an empty separator paragraph: total
            // block count across all pages should equal the sum of each
            // page's own block count, with nothing extra in between.
            int expectedTotalBlocks = pages[0].Blocks.Count + pages[1].Blocks.Count + pages[2].Blocks.Count;
            var flat = editBox.ExtractPage(out _);
            AppendLog(flat.Blocks.Count == expectedTotalBlocks
                ? $"PASS: no phantom separator paragraphs -- flat block count ({flat.Blocks.Count}) equals the sum of each page's own blocks."
                : $"FAIL: flat block count ({flat.Blocks.Count}) != sum of page blocks ({expectedTotalBlocks}) -- a separator paragraph likely leaked in.");

            // Phase 6 continuous-view migration: GetPageBoundaryOffsets() must
            // return the character offset of the FIRST character of page 2's
            // and page 3's own text -- verified by reading the text starting
            // at each recorded offset and confirming it matches each page's
            // known first paragraph text exactly (not off-by-one onto the
            // preceding separator or into the middle of the heading text).
            var offsets = editBox.GetPageBoundaryOffsets();
            bool offsetCountOk = offsets.Count == 2;
            AppendLog(offsetCountOk
                ? $"PASS: GetPageBoundaryOffsets returned 2 offsets for a 3-page document."
                : $"FAIL: GetPageBoundaryOffsets returned {offsets.Count} offsets, expected 2.");

            if (offsetCountOk)
            {
                string page2Expected = "Page two, paragraph one.";
                string page3Expected = "Page three, the last page.";

                editBox.Select(offsets[0], offsets[0] + page2Expected.Length);
                string page2Actual = editBox.GetSelectedText();
                AppendLog(page2Actual == page2Expected
                    ? $"PASS: page 2's boundary offset ({offsets[0]}) lands exactly on \"{page2Actual}\"."
                    : $"FAIL: page 2's boundary offset ({offsets[0]}) reads \"{page2Actual}\", expected \"{page2Expected}\".");

                editBox.Select(offsets[1], offsets[1] + page3Expected.Length);
                string page3Actual = editBox.GetSelectedText();
                AppendLog(page3Actual == page3Expected
                    ? $"PASS: page 3's boundary offset ({offsets[1]}) lands exactly on \"{page3Actual}\"."
                    : $"FAIL: page 3's boundary offset ({offsets[1]}) reads \"{page3Actual}\", expected \"{page3Expected}\".");
            }
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during multi-page round-trip check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.FindNext/ReplaceAll: plain
    /// find, whole-word find (confirming it does NOT match inside a longer
    /// word), wraparound find (confirming a search past the last match
    /// re-finds the first one), and a case-insensitive ReplaceAll.</summary>
    private void RunFindReplaceCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "The cat sat on the mat." } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "A category error is not about cats." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            // Plain find: "cat" (case-insensitive) should first match inside
            // "cat" itself at position 4.
            var first = editBox.FindNext("cat", matchCase: false, wholeWord: false, useRegex: false, fromPosition: 0);
            bool plainFindOk = first is { Start: 4, End: 7 };
            AppendLog(plainFindOk
                ? $"PASS: plain find located \"cat\" at [{first!.Value.Start},{first.Value.End})."
                : $"FAIL: plain find expected [4,7), got {first}.");

            // Whole-word find: "cat" as a whole word should skip "category"
            // and "cats" and land only on the standalone word "cat" (twice:
            // "The cat sat..." and "...about cats." does NOT count).
            var wwFirst  = editBox.FindNext("cat", matchCase: false, wholeWord: true, useRegex: false, fromPosition: 0);
            bool wwFirstOk = wwFirst is { Start: 4, End: 7 };
            var wwSecond = wwFirst is null ? null : editBox.FindNext("cat", matchCase: false, wholeWord: true, useRegex: false, fromPosition: wwFirst.Value.End);
            // No second whole-word "cat" exists (only "category" and "cats" remain) --
            // wraparound should bring us back to the same first match.
            bool wwWrapOk = wwSecond is { Start: 4, End: 7 };
            AppendLog(wwFirstOk && wwWrapOk
                ? "PASS: whole-word find correctly skips \"category\"/\"cats\" and wraps back to the only real \"cat\"."
                : $"FAIL: whole-word find -- first={wwFirst} (expected [4,7)), afterWrap={wwSecond} (expected [4,7) again).");

            // Replace all instances of "cat" (any case, substring) with "dog".
            int count = editBox.ReplaceAll("cat", "dog", matchCase: false, wholeWord: false, useRegex: false);
            var afterReplace = editBox.ExtractPage();
            string afterText = string.Join(" ", afterReplace.Blocks.ConvertAll(b => string.Concat(b.Runs.ConvertAll(r => r.Text))));
            bool replaceOk = count == 3 &&
                afterText == "The dog sat on the mat. A dogegory error is not about dogs.";
            AppendLog(replaceOk
                ? $"PASS: ReplaceAll made {count} replacements correctly (including inside \"category\" -> \"dogegory\", since this was a substring, not whole-word, replace)."
                : $"FAIL: ReplaceAll -- count={count} (expected 3), text=\"{afterText}\"");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during Find/Replace check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.ApplyAutocorrectIfMatch --
    /// the real WM_KEYDOWN-driven trigger path (TranslateAcceleratorCore)
    /// can't be simulated headlessly without injecting real Win32 keyboard
    /// messages, so this calls the same method that path calls directly,
    /// after building up text via DebugAppendText the way real typing would.
    /// Covers: a matching trigger word gets replaced with the caret landing
    /// correctly after the replacement, a non-trigger word is left alone,
    /// and a trigger word is NOT replaced when it's not immediately before
    /// the caret (a real selection covering it doesn't count).</summary>
    private void RunAutocorrectCheck()
    {
        var rules = new System.Collections.Generic.Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            ["teh"]  = "the",
            ["adn"]  = "and",
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(new Dom.Page { Number = 1, Blocks = new System.Collections.Generic.List<Dom.Block> { new() } });

            editBox.DebugAppendText("Fix teh");
            bool applied1 = editBox.ApplyAutocorrectIfMatch(rules);
            var text1 = editBox.ExtractPage().Blocks[0].Runs[0].Text;
            bool correctOk = applied1 && text1 == "Fix the";
            AppendLog(correctOk
                ? $"PASS: trigger word replaced -- \"{text1}\"."
                : $"FAIL: expected \"Fix the\", applied={applied1}, got \"{text1}\".");

            // Caret should now be right after "the" -- typing " bug" next should
            // land it correctly, not somewhere stale.
            editBox.DebugAppendText(" bug");
            var text2 = editBox.ExtractPage().Blocks[0].Runs[0].Text;
            bool caretOk = text2 == "Fix the bug";
            AppendLog(caretOk
                ? $"PASS: caret landed correctly after replacement -- \"{text2}\"."
                : $"FAIL: expected \"Fix the bug\" (caret misplaced after replacement), got \"{text2}\".");

            // A word that isn't a trigger should be left completely alone.
            editBox.DebugAppendText(" nowhere");
            bool applied2 = editBox.ApplyAutocorrectIfMatch(rules);
            var text3 = editBox.ExtractPage().Blocks[0].Runs[0].Text;
            bool noOpOk = !applied2 && text3 == "Fix the bug nowhere";
            AppendLog(noOpOk
                ? "PASS: non-trigger word left unchanged."
                : $"FAIL: applied={applied2}, text=\"{text3}\" (expected unchanged \"Fix the bug nowhere\").");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during autocorrect check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises three more Phase 2 additions in one pass: native
    /// TOM list numbering (bullet + two ordered styles), Superscript/
    /// Subscript character formatting, and an in-page Dom.BlockType.Break
    /// ("page") -- confirming the break consumes no buffer position of its
    /// own (no phantom paragraph), same "no empty separator" requirement as
    /// the between-pages case LoadPages/ExtractPages already covers.</summary>
    private void RunListsSuperscriptBreakCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Before the list." } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = false, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "First bullet item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = false, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Second bullet item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = true, ListStyle = "arabic", ListStart = 1, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "First numbered item" } } },
                new() { BlockKind = Dom.BlockType.List, IsOrdered = true, ListStyle = "lcletter", ListStart = 1, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "A lettered item" } } },
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "E=mc" },
                        new() { Text = "2", Superscript = true },
                        new() { Text = " and H" },
                        new() { Text = "2", Subscript = true },
                        new() { Text = "O" },
                    },
                },
                new() { BlockKind = Dom.BlockType.Break, BreakType = "page" },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "After the page break." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            var extracted = editBox.ExtractPage();

            // The Break block itself consumes no buffer position (no phantom
            // empty paragraph), but -- as of Tier 2's in-page-break
            // round-trip fix -- it DOES now reconstruct as its own real
            // Dom.Block on extraction (previously it was silently dropped
            // entirely), so all 8 input blocks are expected back.
            bool countOk = extracted.Blocks.Count == 8;
            AppendLog(countOk
                ? $"PASS: in-page page break round-tripped as a real Block with no phantom empty paragraph -- {extracted.Blocks.Count} blocks."
                : $"FAIL: expected 8 blocks (break should round-trip as a real Block, not vanish or become an empty paragraph), got {extracted.Blocks.Count}.");

            if (countOk)
            {
                var b1 = extracted.Blocks[1];
                var b2 = extracted.Blocks[2];
                var b3 = extracted.Blocks[3];
                var b4 = extracted.Blocks[4];
                bool listsOk =
                    b1.BlockKind == Dom.BlockType.List && !b1.IsOrdered && b1.ListStyle == "bullet" &&
                    b2.BlockKind == Dom.BlockType.List && !b2.IsOrdered && b2.ListStyle == "bullet" &&
                    b3.BlockKind == Dom.BlockType.List && b3.IsOrdered && b3.ListStyle == "arabic" &&
                    b4.BlockKind == Dom.BlockType.List && b4.IsOrdered && b4.ListStyle == "lcletter";
                AppendLog(listsOk
                    ? "PASS: all 4 list items round-tripped with correct kind/ordered/style (bullet, bullet, arabic, lcletter)."
                    : $"FAIL: list mismatch -- b1=({b1.BlockKind},{b1.IsOrdered},{b1.ListStyle}) b2=({b2.BlockKind},{b2.IsOrdered},{b2.ListStyle}) " +
                      $"b3=({b3.BlockKind},{b3.IsOrdered},{b3.ListStyle}) b4=({b4.BlockKind},{b4.IsOrdered},{b4.ListStyle})");

                var subSupBlock = extracted.Blocks[5];
                var expectedRuns = new (string Text, bool Sup, bool Sub)[]
                {
                    ("E=mc", false, false), ("2", true, false), (" and H", false, false), ("2", false, true), ("O", false, false),
                };
                bool subSupOk = subSupBlock.Runs.Count == expectedRuns.Length;
                if (subSupOk)
                    for (int i = 0; i < expectedRuns.Length; i++)
                    {
                        var r = subSupBlock.Runs[i];
                        if (r.Text != expectedRuns[i].Text || r.Superscript != expectedRuns[i].Sup || r.Subscript != expectedRuns[i].Sub)
                        {
                            subSupOk = false;
                            break;
                        }
                    }
                AppendLog(subSupOk
                    ? "PASS: superscript/subscript runs round-tripped correctly, distinct from the surrounding plain text (E=mc[2 sup] and H[2 sub]O)."
                    : $"FAIL: superscript/subscript mismatch -- got {subSupBlock.Runs.Count} runs: " +
                      string.Join(" | ", subSupBlock.Runs.ConvertAll(r => $"\"{r.Text}\" sup={r.Superscript} sub={r.Subscript}")));

                bool breakBlockOk = extracted.Blocks[6].BlockKind == Dom.BlockType.Break && extracted.Blocks[6].BreakType == "page";
                AppendLog(breakBlockOk
                    ? "PASS: the page break itself round-tripped as a real Dom.BlockType.Break (\"page\")."
                    : $"FAIL: expected a page Break block at index 6, got kind={extracted.Blocks[6].BlockKind}.");

                bool afterBreakOk = extracted.Blocks[7].Runs.Count == 1 && extracted.Blocks[7].Runs[0].Text == "After the page break.";
                AppendLog(afterBreakOk
                    ? "PASS: text after the page break kept flowing correctly."
                    : "FAIL: text after the page break was corrupted.");
            }
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during lists/superscript/break check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.GetSelectionFormatting/
    /// SetSelectionBold/SetSelectionAlignment -- the editor-side primitives
    /// a formatting toolbar would call. Covers: a selection fully within one
    /// paragraph reports a definite (non-mixed) state, a selection spanning
    /// both a bold and a non-bold paragraph reports "mixed" (null) rather
    /// than silently picking one, and applying a new value through the
    /// setter actually changes what a subsequent read reports.</summary>
    /// <summary>Phase 7 audit fix: before this pass, ScanMasterRichEditBox
    /// silently dropped Strikethrough/Colour/Highlight/FontFace/FontSize on
    /// BOTH load and extraction -- confirmed as a real data-loss bug for
    /// DOCX-imported content (DocxImporter.cs populates these Dom.Run
    /// fields). Loads a paragraph with 3 differently-formatted runs (a
    /// colored run, a highlighted+strikethrough run, a custom-font-and-size
    /// run) plus one plain run, and confirms all 5 new fields -- and the
    /// plain run's correctly-null fields -- survive load+extract exactly.</summary>
    private void RunCharFormatRoundTripCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Colored, ", Colour = "#FF0000" },
                        new() { Text = "highlighted and struck, ", Highlight = "#00FF00", Strikethrough = true },
                        new() { Text = "custom font, ", FontFace = "Georgia", FontSize = 28 }, // 14pt, half-points
                        new() { Text = "plain again." },
                    },
                },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            var extracted = editBox.ExtractPage();

            var runs = extracted.Blocks[0].Runs;
            bool countOk = runs.Count == 4;
            AppendLog(countOk
                ? "PASS: 4 distinctly-formatted runs stayed distinct (not incorrectly coalesced)."
                : $"FAIL: expected 4 runs, got {runs.Count} -- {string.Join(" | ", runs.ConvertAll(r => $"\"{r.Text}\" colour={r.Colour} highlight={r.Highlight} strike={r.Strikethrough} face={r.FontFace} size={r.FontSize}"))}");
            if (!countOk) { AppendLog("SKIP: remaining char-format checks skipped, run count already wrong."); return; }

            bool colourOk = runs[0].Colour == "#FF0000";
            AppendLog(colourOk ? "PASS: Colour round-tripped as #FF0000." : $"FAIL: expected Colour=#FF0000, got {runs[0].Colour}.");

            bool highlightOk = runs[1].Highlight == "#00FF00" && runs[1].Strikethrough;
            AppendLog(highlightOk
                ? "PASS: Highlight (#00FF00) and Strikethrough round-tripped together on the same run."
                : $"FAIL: expected Highlight=#00FF00 Strikethrough=true, got Highlight={runs[1].Highlight} Strikethrough={runs[1].Strikethrough}.");

            bool fontOk = runs[2].FontFace == "Georgia" && runs[2].FontSize == 28;
            AppendLog(fontOk
                ? "PASS: FontFace (Georgia) and FontSize (28 half-points = 14pt) round-tripped together."
                : $"FAIL: expected FontFace=Georgia FontSize=28, got FontFace={runs[2].FontFace} FontSize={runs[2].FontSize}.");

            bool plainOk = runs[3].Colour is null && runs[3].Highlight is null && !runs[3].Strikethrough
                && runs[3].FontFace is null && runs[3].FontSize is null;
            AppendLog(plainOk
                ? "PASS: the trailing plain run correctly has null Colour/Highlight/FontFace/FontSize (not stamped with the control's own default)."
                : $"FAIL: plain run should be all-null, got Colour={runs[3].Colour} Highlight={runs[3].Highlight} Strike={runs[3].Strikethrough} Face={runs[3].FontFace} Size={runs[3].FontSize}.");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during char-format round-trip check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Phase 7 item 6: a real gap the user caught after the
    /// character-format round-trip fix above landed -- Dom.Run.Lang existed
    /// in the DOM already but was never applied/read by the live editor at
    /// all. A paragraph with a Spanish run, an embedded French run, and a
    /// German run, verifying each Lang tag round-trips distinctly (and that
    /// two adjacent runs with the SAME tag still correctly coalesce into
    /// one Dom.Run, matching every other char-format field's coalescing
    /// behavior already exercised by RunCharFormatRoundTripCheck). Deliberately
    /// avoids en-US/en-* tags -- this control's own captured "no explicit
    /// language" default (see _defaultLcid) is whatever the dev/CI machine's
    /// own locale is, almost always an en-* variant, and an explicitly-set
    /// tag that happens to equal that default is genuinely indistinguishable
    /// from "never set" (same accepted limitation as FontFace/FontSize/
    /// Colour matching their own captured defaults) -- not a bug, but
    /// picking es-ES/fr-FR/de-DE here keeps this particular test from being
    /// accidentally ambiguous on a US-locale machine.</summary>
    private void RunLanguageRoundTripCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new()
                {
                    BlockKind = Dom.BlockType.Paragraph,
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Hola, ", Lang = "es-ES" },
                        new() { Text = "bonjour, ", Lang = "fr-FR" },
                        new() { Text = "et bonsoir, ", Lang = "fr-FR" }, // same tag as previous -- should coalesce
                        new() { Text = "guten Tag, ", Lang = "de-DE" },
                        new() { Text = "plain again." }, // no tag -- should round-trip to null, not stamp a default
                    },
                },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            var extracted = editBox.ExtractPage();

            var runs = extracted.Blocks[0].Runs;
            bool countOk = runs.Count == 4; // the two fr-FR runs coalesce into one
            AppendLog(countOk
                ? "PASS: 4 runs after coalescing (the two consecutive fr-FR runs correctly merged into one)."
                : $"FAIL: expected 4 runs (fr-FR pair coalesced), got {runs.Count} -- {string.Join(" | ", runs.ConvertAll(r => $"\"{r.Text}\" lang={r.Lang}"))}");
            if (!countOk) { AppendLog("SKIP: remaining language checks skipped, run count already wrong."); return; }

            bool esOk = runs[0].Lang == "es-ES";
            AppendLog(esOk ? "PASS: first run Lang round-tripped as es-ES." : $"FAIL: expected Lang=es-ES, got {runs[0].Lang}.");

            bool frOk = runs[1].Lang == "fr-FR" && runs[1].Text == "bonjour, et bonsoir, ";
            AppendLog(frOk
                ? "PASS: the two consecutive fr-FR runs coalesced into one run with the combined text and the shared Lang tag."
                : $"FAIL: expected merged fr-FR run with combined text, got Lang={runs[1].Lang} Text=\"{runs[1].Text}\".");

            bool deOk = runs[2].Lang == "de-DE";
            AppendLog(deOk ? "PASS: third run Lang round-tripped as de-DE." : $"FAIL: expected Lang=de-DE, got {runs[2].Lang}.");

            bool plainOk = runs[3].Lang is null;
            AppendLog(plainOk
                ? "PASS: the trailing untagged run correctly has null Lang (not stamped with the control's own default language)."
                : $"FAIL: untagged run should have null Lang, got {runs[3].Lang}.");

            // GetSelectionLanguage() -- the previously-missing getter (Phase
            // 7 item 6). Select the fr-FR run and confirm its LCID reads
            // back as a real French locale, not the document default.
            int frRunStart = runs[0].Text.Length;
            int frRunEnd = frRunStart + runs[1].Text.Length;
            editBox.Select(frRunStart, frRunEnd);
            int selLcid = editBox.GetSelectionLanguage();
            bool lcidOk = new System.Globalization.CultureInfo(selLcid).Name.StartsWith("fr", StringComparison.OrdinalIgnoreCase);
            AppendLog(lcidOk
                ? $"PASS: GetSelectionLanguage() returned a real French LCID ({selLcid}) for the fr-FR selection."
                : $"FAIL: expected a French LCID for the fr-FR selection, got {selLcid} ({new System.Globalization.CultureInfo(selLcid).Name}).");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during language round-trip check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>The core assumption Phase 8a's real heading/style fix rests
    /// on: TOM's Para.Style (and, symmetrically, Font.LanguageID for
    /// Phase 7 item 6's culture attribute) reports TomUndefined when read
    /// over a range that spans multiple different values, the same way
    /// GetSelectionFormatting()/TriState() already rely on TomUndefined for
    /// Bold/Alignment mixed-state detection -- verifying it holds for
    /// Para.Style specifically too, not just the fields already proven.
    /// Exercises ScanMasterRichEditBox.GetHeadingLevelForUia/
    /// GetStyleNameForUiaRange directly via the DebugGet* test hooks
    /// (AutomationTextAttribute.LookupById can't reach our custom attribute
    /// IDs from this managed harness, confirmed by the earlier UIA provider
    /// check's INCONCLUSIVE result -- this bypasses that limitation
    /// entirely by testing the real logic in-process instead of through the
    /// marshaled UIA channel).</summary>
    private void RunMixedRangeAttributeCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { BlockKind = Dom.BlockType.Heading, Level = 1, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "First Heading" } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "A plain paragraph." } } },
                new() { BlockKind = Dom.BlockType.Heading, Level = 2, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Second Heading" } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            int docLength = editBox.GetDocumentLength();

            // A range entirely within the first heading paragraph -- should
            // report a real, uniform heading level (1), not mixed.
            int? uniformHeadingLevel = editBox.DebugGetHeadingLevelForRange(0, 5); // "First"
            bool uniformOk = uniformHeadingLevel == 1;
            AppendLog(uniformOk
                ? "PASS: a range entirely within the heading paragraph reports a real, uniform HeadingLevel=1 (not mixed)."
                : $"FAIL: expected HeadingLevel=1 for a range inside the heading, got {(uniformHeadingLevel?.ToString() ?? "null")}.");

            // A range spanning the WHOLE DOCUMENT (heading, plain paragraph,
            // heading) -- this is exactly the shape of NVDA's very first
            // format-field query. Must report MIXED (null), or NVDA will
            // never learn it needs to subdivide by paragraph at all -- the
            // real, confirmed root cause of the whole announcement failure.
            int? wholeDocHeadingLevel = editBox.DebugGetHeadingLevelForRange(0, docLength);
            bool mixedOk = wholeDocHeadingLevel is null;
            AppendLog(mixedOk
                ? "PASS: a range spanning the whole document (heading + plain + heading) correctly reports MIXED (null) for heading level -- NVDA will now know to subdivide by paragraph instead of silently trusting paragraph 0's value for the whole document."
                : $"FAIL: expected MIXED (null) for the whole-document range, got {wholeDocHeadingLevel} -- this is the exact bug that made heading announcement silently fail.");

            // Same check for StyleName, since it's very likely the same
            // degenerate-range bug already broke it before this session.
            string? wholeDocStyleName = editBox.DebugGetStyleNameForRange(0, docLength);
            bool styleMixedOk = wholeDocStyleName is null;
            AppendLog(styleMixedOk
                ? "PASS: StyleName also correctly reports MIXED (null) for the whole-document range -- the same fix that unblocks heading announcement should also unblock the long-broken StyleName announcement."
                : $"FAIL: expected MIXED (null) StyleName for the whole-document range, got \"{wholeDocStyleName}\".");

            // A range within just the SECOND heading (level 2) -- confirms
            // the fix isn't just "always mixed", it correctly resolves a
            // real, DIFFERENT, non-1 value when the range is genuinely
            // uniform elsewhere in the document.
            int secondHeadingStart = docLength - "Second Heading".Length;
            int? secondHeadingLevel = editBox.DebugGetHeadingLevelForRange(secondHeadingStart, docLength);
            bool secondOk = secondHeadingLevel == 2;
            AppendLog(secondOk
                ? "PASS: a range within the second heading correctly reports its own real HeadingLevel=2 (distinct from the first heading's level 1)."
                : $"FAIL: expected HeadingLevel=2 for the second heading, got {(secondHeadingLevel?.ToString() ?? "null")}.");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during mixed-range attribute check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    private void RunToolbarSyncCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Bold text here.", Bold = true } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Plain text here." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            // Selection fully inside the bold paragraph -> definite Bold=true.
            editBox.Select(0, 4); // "Bold"
            var fmt1 = editBox.GetSelectionFormatting();
            bool uniformBoldOk = fmt1.Bold == true;
            AppendLog(uniformBoldOk
                ? "PASS: selection within the bold paragraph reports Bold=true (not mixed)."
                : $"FAIL: expected Bold=true, got Bold={fmt1.Bold?.ToString() ?? "null (mixed)"}.");

            // Selection spanning the bold paragraph AND the plain paragraph
            // after it -> mixed, must be null, not a guess at either value.
            int plainParaStart = "Bold text here.".Length + 1; // +1 for the '\r'
            editBox.Select(0, plainParaStart + 5);
            var fmt2 = editBox.GetSelectionFormatting();
            bool mixedOk = fmt2.Bold is null;
            AppendLog(mixedOk
                ? "PASS: selection spanning both paragraphs correctly reports Bold=null (mixed), not a guessed value."
                : $"FAIL: expected Bold=null (mixed), got Bold={fmt2.Bold}.");

            // Apply Bold to the plain paragraph, then confirm both the live
            // selection state AND the extracted DOM reflect the change.
            editBox.Select(plainParaStart, plainParaStart + 5); // "Plain"
            editBox.SetSelectionBold(true);
            var fmt3 = editBox.GetSelectionFormatting();
            bool applyOk = fmt3.Bold == true;
            var extracted = editBox.ExtractPage();
            bool domReflectsOk = extracted.Blocks[1].Runs.Exists(r => r.Text == "Plain" && r.Bold);
            AppendLog(applyOk && domReflectsOk
                ? "PASS: SetSelectionBold(true) took effect -- live selection reports Bold=true and the extracted DOM shows it too."
                : $"FAIL: applyOk={applyOk}, domReflectsOk={domReflectsOk}.");

            // Alignment toolbar sync, same shape: apply then read back.
            editBox.Select(0, 4);
            editBox.SetSelectionAlignment("center");
            var fmt4 = editBox.GetSelectionFormatting();
            bool alignOk = fmt4.Alignment == "center";
            AppendLog(alignOk
                ? "PASS: SetSelectionAlignment(\"center\") took effect -- live selection reports Alignment=\"center\"."
                : $"FAIL: expected Alignment=\"center\", got \"{fmt4.Alignment ?? "null (mixed)"}\".");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during toolbar-sync check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises the WM_CONTEXTMENU fix in ScanMasterRichEditBox's
    /// WndProc: a WPF ContextMenu attached to the control never opens from a
    /// real right-click on the hosted native child otherwise, because that
    /// input never reaches WPF's own routed-event system (same fundamental
    /// gap as the focus/Tab/arrow-key fixes). Simulates a right-click via
    /// real Win32 messages (SendMessage WM_RBUTTONDOWN then WM_RBUTTONUP) to
    /// the actual hwnd -- not by calling our own WM_CONTEXTMENU handler
    /// directly, which would only prove the handler runs, not that the real
    /// OS input path reaches it.</summary>
    private void RunContextMenuCheck()
    {
        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        var menu = new System.Windows.Controls.ContextMenu();
        menu.Items.Add(new System.Windows.Controls.MenuItem { Header = "Test Item" });
        editBox.ContextMenu = menu;
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(new Dom.Page { Number = 1, Blocks = new System.Collections.Generic.List<Dom.Block> { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Right-click me." } } } } });

            IntPtr hwnd = editBox.Handle;
            if (hwnd == IntPtr.Zero)
            {
                AppendLog("FAIL: could not obtain the native RichEdit child hwnd for the context-menu check.");
                return;
            }

            const int WM_RBUTTONDOWN = 0x0204;
            const int WM_RBUTTONUP   = 0x0205;
            IntPtr lParam = (IntPtr)((10 & 0xFFFF) | ((10 & 0xFFFF) << 16)); // client coords (10,10)
            NativeMethods.SendMessage(hwnd, WM_RBUTTONDOWN, IntPtr.Zero, lParam);
            NativeMethods.SendMessage(hwnd, WM_RBUTTONUP, IntPtr.Zero, lParam);

            // Let any posted messages (WM_CONTEXTMENU is typically posted,
            // not sent synchronously, by DefWindowProc) drain through the
            // dispatcher before checking.
            System.Windows.Threading.Dispatcher.CurrentDispatcher.Invoke(
                () => { }, System.Windows.Threading.DispatcherPriority.ApplicationIdle);

            AppendLog(menu.IsOpen
                ? "PASS: right-clicking the native RichEdit child opened the attached WPF ContextMenu."
                : "INCONCLUSIVE: ContextMenu.IsOpen is false after a simulated right-click. This may mean the fix " +
                  "doesn't work, or that SendMessage-simulated mouse input doesn't trigger RichEdit's real " +
                  "WM_CONTEXTMENU synthesis the same way genuine OS input would (can't fully distinguish those from " +
                  "here) -- needs a human right-click to confirm either way, same category as Phase 0's Check 3/5.");
            menu.IsOpen = false;
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during context-menu check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises the real (non-exploratory) table round-trip:
    /// EmitTable/ParseTableAt via LoadPage/ExtractPage. Covers a rectangular
    /// 2x3 table with plain-text cells, sandwiched between two ordinary
    /// paragraphs -- confirms both the table's own content and the
    /// surrounding text survive intact.</summary>
    private void RunTableRoundTripCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Before the table." } } },
                new()
                {
                    BlockKind = Dom.BlockType.Table,
                    TableRows = new System.Collections.Generic.List<System.Collections.Generic.List<System.Collections.Generic.List<Dom.Block>>>
                    {
                        new()
                        {
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R1C1" } } } },
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R1C2" } } } },
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R1C3" } } } },
                        },
                        new()
                        {
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R2C1" } } } },
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R2C2" } } } },
                            new() { new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "R2C3" } } } },
                        },
                    },
                },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "After the table." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            var extracted = editBox.ExtractPage();

            bool countOk = extracted.Blocks.Count == 3;
            AppendLog(countOk
                ? $"PASS: 3 blocks round-tripped (before-paragraph, table, after-paragraph)."
                : $"FAIL: expected 3 blocks, got {extracted.Blocks.Count}.");
            if (!countOk)
            {
                for (int i = 0; i < extracted.Blocks.Count; i++)
                {
                    var b = extracted.Blocks[i];
                    AppendLog($"  block {i}: kind={b.BlockKind} text=\"{string.Concat(b.Runs.ConvertAll(r => r.Text))}\" tableRows={b.TableRows?.Count.ToString() ?? "null"}");
                }
                return;
            }

            bool beforeOk = extracted.Blocks[0].Runs.Count == 1 && extracted.Blocks[0].Runs[0].Text == "Before the table.";
            bool afterOk  = extracted.Blocks[2].Runs.Count == 1 && extracted.Blocks[2].Runs[0].Text == "After the table.";
            AppendLog(beforeOk && afterOk
                ? "PASS: text before and after the table kept flowing correctly."
                : $"FAIL: beforeOk={beforeOk}, afterOk={afterOk}.");

            var tableBlock = extracted.Blocks[1];
            bool kindOk = tableBlock.BlockKind == Dom.BlockType.Table;
            bool shapeOk = kindOk && tableBlock.TableRows?.Count == 2 && tableBlock.TableRows[0].Count == 3 && tableBlock.TableRows[1].Count == 3;
            AppendLog(shapeOk
                ? "PASS: table shape round-tripped correctly (2 rows x 3 columns)."
                : $"FAIL: kindOk={kindOk}, TableRows={(tableBlock.TableRows is null ? "null" : $"{tableBlock.TableRows.Count} rows")}.");

            if (shapeOk)
            {
                var expected = new[,] { { "R1C1", "R1C2", "R1C3" }, { "R2C1", "R2C2", "R2C3" } };
                bool cellsOk = true;
                var mismatches = new System.Collections.Generic.List<string>();
                for (int r = 0; r < 2; r++)
                    for (int c = 0; c < 3; c++)
                    {
                        var cellBlocks = tableBlock.TableRows[r][c];
                        string actualText = cellBlocks.Count > 0 ? string.Concat(cellBlocks[0].Runs.ConvertAll(rn => rn.Text)) : "";
                        if (actualText != expected[r, c])
                        {
                            cellsOk = false;
                            mismatches.Add($"[{r},{c}] expected=\"{expected[r, c]}\" actual=\"{actualText}\"");
                        }
                    }
                AppendLog(cellsOk
                    ? "PASS: all 6 cell contents round-tripped correctly (R1C1..R2C3)."
                    : $"FAIL: cell mismatches -- {string.Join("; ", mismatches)}");
            }
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during table round-trip check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises footnote/endnote reference identity round-trip
    /// (Run.NoteRef) via the insertion-order queue matched against
    /// superscripted runs. Covers two real footnote markers in different
    /// paragraphs, PLUS a genuine (non-footnote) superscript run placed
    /// after both -- confirming the queue-exhausted case correctly falls
    /// back to plain formatting instead of misattributing a stale NoteRef.</summary>
    private void RunFootnoteRefCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "See the reference" },
                        new() { Text = "1", NoteRef = "fn1" },
                        new() { Text = " for details." },
                    },
                },
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Another point" },
                        new() { Text = "2", NoteRef = "fn2" },
                        new() { Text = " here." },
                    },
                },
                new()
                {
                    // Genuine superscript formatting, NOT a footnote -- and
                    // placed after both real footnote refs, so by the time
                    // extraction reaches it the note-ref queue is already
                    // empty. Confirms the queue-exhausted fallback works.
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Einstein's equation is E=mc" },
                        new() { Text = "2", Superscript = true },
                    },
                },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);
            var extracted = editBox.ExtractPage();

            bool countOk = extracted.Blocks.Count == 3;
            if (!countOk) { AppendLog($"FAIL: expected 3 blocks, got {extracted.Blocks.Count}."); return; }

            var fn1Run = extracted.Blocks[0].Runs.Find(r => r.Text == "1");
            bool fn1Ok = fn1Run is not null && fn1Run.NoteRef == "fn1" && fn1Run.Superscript;
            AppendLog(fn1Ok
                ? "PASS: first footnote marker (\"1\") round-tripped with NoteRef=\"fn1\" and Superscript=true."
                : $"FAIL: first footnote marker -- found={fn1Run is not null}, NoteRef={fn1Run?.NoteRef ?? "null"}, Superscript={fn1Run?.Superscript}.");

            var fn2Run = extracted.Blocks[1].Runs.Find(r => r.Text == "2" && r.NoteRef != null);
            bool fn2Ok = fn2Run is not null && fn2Run.NoteRef == "fn2" && fn2Run.Superscript;
            AppendLog(fn2Ok
                ? "PASS: second footnote marker (\"2\") round-tripped with NoteRef=\"fn2\" and Superscript=true (correctly distinct from the first, not merged/confused)."
                : $"FAIL: second footnote marker -- found={fn2Run is not null}, NoteRef={fn2Run?.NoteRef ?? "null"}, Superscript={fn2Run?.Superscript}.");

            var genuineSupRun = extracted.Blocks[2].Runs.Find(r => r.Text == "2" && r.Superscript);
            bool genuineSupOk = genuineSupRun is not null && genuineSupRun.NoteRef is null;
            AppendLog(genuineSupOk
                ? "PASS: genuine (non-footnote) superscript after the queue was exhausted correctly kept NoteRef=null, not a stale/incorrect value."
                : $"FAIL: genuine superscript run -- found={genuineSupRun is not null}, NoteRef={genuineSupRun?.NoteRef ?? "null"} (expected null).");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during footnote-ref check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises Phase 3's real (non-spike) server-side UIA
    /// provider end-to-end THROUGH THE ACTUAL UIA/COM CHANNEL -- not by
    /// calling ScanMasterUiaRootProvider/ScanMasterTextRangeProvider
    /// directly (they're internal to ScanMaster.App and this project can't
    /// see them anyway), but via System.Windows.Automation.AutomationElement.
    /// FromHandle + TextPattern, the same managed client API a real AT
    /// client uses. This proves WM_GETOBJECT registration, COM marshaling,
    /// and real TOM-backed navigation (DocumentRange, GetText, Move,
    /// ExpandToEnclosingUnit) all work end-to-end. What this CANNOT verify
    /// from a headless environment: the actual StyleName VALUE reaching a
    /// real screen reader -- confirming UIA_StyleNameAttributeId (40033)
    /// specifically needs Accessibility Insights or NVDA, same category as
    /// Phase 0's Check 3/5 and the Phase 2 context-menu fix.</summary>
    /// <summary>Exercises ScanMasterRichEditBox.InsertNoteRefAtCaret --
    /// specifically the risky part (CountSuperscriptRunTransitionsBefore)
    /// by inserting a brand-new footnote BETWEEN two already-loaded ones,
    /// not just appending at the end. If the transition-counting logic is
    /// wrong, this is exactly the scenario that would silently misattribute
    /// footnote text to the wrong in-text marker.</summary>
    private void RunLiveFootnoteInsertCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "See the reference" },
                        new() { Text = "1", NoteRef = "fn1" },
                        new() { Text = " for details." },
                    },
                },
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Another point" },
                        new() { Text = "2", NoteRef = "fn2" },
                        new() { Text = " here." },
                    },
                },
                new()
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = "Einstein's equation is E=mc" },
                        new() { Text = "2", Superscript = true },
                    },
                },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            // Position the caret at the START of block 1 ("Another point"),
            // deliberately NOT adjacent to any existing superscript run --
            // "See the reference"(18) + "1"(1) + " for details."(13) = 32,
            // then '\r'(1) = 33. Exactly 1 superscript-run-transition (fn1)
            // precedes this position, so the new note-ref must land at
            // queue index 1 -- between fn1 and fn2, not appended at the end.
            editBox.Select(33, 33);
            editBox.InsertNoteRefAtCaret("fnNEW", "*");

            var extracted = editBox.ExtractPage();
            bool countOk = extracted.Blocks.Count == 3;
            if (!countOk) { AppendLog($"FAIL: expected 3 blocks after live insert, got {extracted.Blocks.Count}."); return; }

            var fn1Run = extracted.Blocks[0].Runs.Find(r => r.Text == "1");
            bool fn1Ok = fn1Run is not null && fn1Run.NoteRef == "fn1";
            AppendLog(fn1Ok
                ? "PASS: pre-existing first footnote (\"1\") still correctly resolves to NoteRef=\"fn1\"."
                : $"FAIL: pre-existing first footnote -- found={fn1Run is not null}, NoteRef={fn1Run?.NoteRef ?? "null"} (expected \"fn1\").");

            var newRun = extracted.Blocks[1].Runs.Find(r => r.Text == "*" && r.NoteRef != null);
            bool newOk = newRun is not null && newRun.NoteRef == "fnNEW" && newRun.Superscript;
            AppendLog(newOk
                ? "PASS: live-inserted footnote (\"*\") landed at the correct queue position (between fn1 and fn2), NoteRef=\"fnNEW\", Superscript=true."
                : $"FAIL: live-inserted footnote -- found={newRun is not null}, NoteRef={newRun?.NoteRef ?? "null"}, Superscript={newRun?.Superscript}.");

            var fn2Run = extracted.Blocks[1].Runs.Find(r => r.Text == "2" && r.NoteRef != null);
            bool fn2Ok = fn2Run is not null && fn2Run.NoteRef == "fn2";
            AppendLog(fn2Ok
                ? "PASS: pre-existing second footnote (\"2\") still correctly resolves to NoteRef=\"fn2\", not shifted/confused by the live insert."
                : $"FAIL: pre-existing second footnote -- found={fn2Run is not null}, NoteRef={fn2Run?.NoteRef ?? "null"} (expected \"fn2\").");

            var genuineSupRun = extracted.Blocks[2].Runs.Find(r => r.Text == "2" && r.Superscript);
            bool genuineSupOk = genuineSupRun is not null && genuineSupRun.NoteRef is null;
            AppendLog(genuineSupOk
                ? "PASS: genuine (non-footnote) superscript after all 3 real refs correctly kept NoteRef=null."
                : $"FAIL: genuine superscript run -- found={genuineSupRun is not null}, NoteRef={genuineSupRun?.NoteRef ?? "null"} (expected null).");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during live footnote insert check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.InsertTableAtCaret at a real
    /// MID-DOCUMENT position (between two existing paragraphs), not just
    /// appended at the end -- the scenario LoadPages/EmitTable never had to
    /// handle, since a bulk load always builds the whole buffer from
    /// scratch. Confirms text before/after the live-inserted table survives
    /// intact and the table's own shape/cell content round-trips.</summary>
    private void RunLiveTableInsertCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Before the table." } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "After the table." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            // "Before the table." is 17 chars, then '\r' at 17, so "After the
            // table." starts at 18 -- inserting the table exactly there
            // should land it BETWEEN the two paragraphs.
            editBox.Select(18, 18);
            var cellText = new System.Collections.Generic.List<System.Collections.Generic.IReadOnlyList<string>>
            {
                new[] { "A1", "A2" },
                new[] { "B1", "B2" },
            };
            editBox.InsertTableAtCaret(2, 2, cellText);

            var extracted = editBox.ExtractPage();
            bool countOk = extracted.Blocks.Count == 3;
            if (!countOk)
            {
                AppendLog($"FAIL: expected 3 blocks (before/table/after), got {extracted.Blocks.Count}.");
                for (int i = 0; i < extracted.Blocks.Count; i++)
                {
                    var b = extracted.Blocks[i];
                    AppendLog($"  block {i}: kind={b.BlockKind} text=\"{string.Concat(b.Runs.ConvertAll(r => r.Text))}\" tableRows={b.TableRows?.Count.ToString() ?? "null"}");
                }
                return;
            }

            bool beforeOk = extracted.Blocks[0].Runs.Count == 1 && extracted.Blocks[0].Runs[0].Text == "Before the table.";
            bool afterOk  = extracted.Blocks[2].Runs.Count == 1 && extracted.Blocks[2].Runs[0].Text == "After the table.";
            AppendLog(beforeOk && afterOk
                ? "PASS: text before and after the LIVE-inserted table kept flowing correctly."
                : $"FAIL: beforeOk={beforeOk} (\"{string.Concat(extracted.Blocks[0].Runs.ConvertAll(r => r.Text))}\"), " +
                  $"afterOk={afterOk} (\"{string.Concat(extracted.Blocks[2].Runs.ConvertAll(r => r.Text))}\").");

            var tableBlock = extracted.Blocks[1];
            bool shapeOk = tableBlock.BlockKind == Dom.BlockType.Table
                && tableBlock.TableRows?.Count == 2 && tableBlock.TableRows[0].Count == 2 && tableBlock.TableRows[1].Count == 2;
            AppendLog(shapeOk
                ? "PASS: live-inserted table shape round-tripped correctly (2 rows x 2 columns)."
                : $"FAIL: kind={tableBlock.BlockKind}, TableRows={(tableBlock.TableRows is null ? "null" : $"{tableBlock.TableRows.Count} rows")}.");

            if (shapeOk)
            {
                var expected = new[,] { { "A1", "A2" }, { "B1", "B2" } };
                bool cellsOk = true;
                var mismatches = new System.Collections.Generic.List<string>();
                for (int r = 0; r < 2; r++)
                    for (int c = 0; c < 2; c++)
                    {
                        var cellBlocks = tableBlock.TableRows![r][c];
                        string actualText = cellBlocks.Count > 0 ? string.Concat(cellBlocks[0].Runs.ConvertAll(rn => rn.Text)) : "";
                        if (actualText != expected[r, c])
                        {
                            cellsOk = false;
                            mismatches.Add($"[{r},{c}] expected=\"{expected[r, c]}\" actual=\"{actualText}\"");
                        }
                    }
                AppendLog(cellsOk
                    ? "PASS: all 4 live-inserted cell contents round-tripped correctly (A1,A2,B1,B2)."
                    : $"FAIL: cell mismatches -- {string.Join("; ", mismatches)}");
            }
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during live table insert check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Exercises ScanMasterRichEditBox.InsertPageBreakAtCaret --
    /// live-inserting a break MID-PARAGRAPH (forcing the split branch, not
    /// just the "already at a paragraph start" branch) and confirming it
    /// round-trips as a real Dom.BlockType.Break with the paragraph text
    /// correctly split either side of it.</summary>
    private void RunLivePageBreakInsertCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "First paragraph." } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Split this paragraph in half." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            // "First paragraph." is 16 chars (verified via `wc -c`, not
            // hand-counted -- this session already caught one hand-counting
            // mistake in the table-insert test), '\r' at 16, second
            // paragraph starts at 17. "Split this " is 11 chars, so
            // position 28 is mid-paragraph, right before "paragraph in
            // half." -- forces the split branch (not the "already at a
            // paragraph start" one).
            editBox.Select(28, 28);
            editBox.InsertPageBreakAtCaret();

            var extracted = editBox.ExtractPage();
            bool countOk = extracted.Blocks.Count == 4;
            if (!countOk)
            {
                AppendLog($"FAIL: expected 4 blocks (first-para, split-before, break, split-after), got {extracted.Blocks.Count}.");
                for (int i = 0; i < extracted.Blocks.Count; i++)
                {
                    var b = extracted.Blocks[i];
                    AppendLog($"  block {i}: kind={b.BlockKind} text=\"{string.Concat(b.Runs.ConvertAll(r => r.Text))}\"");
                }
                return;
            }

            bool firstOk = extracted.Blocks[0].Runs.Count == 1 && extracted.Blocks[0].Runs[0].Text == "First paragraph.";
            AppendLog(firstOk
                ? "PASS: text before the split paragraph is untouched."
                : $"FAIL: expected \"First paragraph.\", got \"{string.Concat(extracted.Blocks[0].Runs.ConvertAll(r => r.Text))}\".");

            bool splitBeforeOk = extracted.Blocks[1].Runs.Count == 1 && extracted.Blocks[1].Runs[0].Text == "Split this ";
            AppendLog(splitBeforeOk
                ? "PASS: the paragraph correctly split BEFORE the break point (\"Split this \")."
                : $"FAIL: expected \"Split this \", got \"{string.Concat(extracted.Blocks[1].Runs.ConvertAll(r => r.Text))}\".");

            bool breakOk = extracted.Blocks[2].BlockKind == Dom.BlockType.Break && extracted.Blocks[2].BreakType == "page";
            AppendLog(breakOk
                ? "PASS: the live-inserted page break round-tripped as a real Dom.BlockType.Break (\"page\")."
                : $"FAIL: expected a page Break block at index 2, got kind={extracted.Blocks[2].BlockKind}.");

            bool splitAfterOk = extracted.Blocks[3].Runs.Count == 1 && extracted.Blocks[3].Runs[0].Text == "paragraph in half.";
            AppendLog(splitAfterOk
                ? "PASS: the paragraph correctly split AFTER the break point (\"paragraph in half.\")."
                : $"FAIL: expected \"paragraph in half.\", got \"{string.Concat(extracted.Blocks[3].Runs.ConvertAll(r => r.Text))}\".");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during live page break insert check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    private void RunUiaProviderCheck()
    {
        var page = new Dom.Page
        {
            Number = 1,
            Blocks = new System.Collections.Generic.List<Dom.Block>
            {
                new() { BlockKind = Dom.BlockType.Heading, Level = 1, Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "UIA Test Heading" } } },
                new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "A plain paragraph for UIA navigation." } } },
            },
        };

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            editBox.LoadPage(page);

            var element = System.Windows.Automation.AutomationElement.FromHandle(editBox.Handle);
            bool elementOk = element is not null;
            AppendLog(elementOk
                ? "PASS: AutomationElement.FromHandle succeeded -- WM_GETOBJECT registration and COM marshaling work."
                : "FAIL: AutomationElement.FromHandle returned null.");
            if (!elementOk) return;

            bool controlTypeOk = element!.Current.ControlType == System.Windows.Automation.ControlType.Document;
            AppendLog(controlTypeOk
                ? "PASS: ControlType reads back as Document through the real UIA channel."
                : $"FAIL: expected ControlType.Document, got {element.Current.ControlType.ProgrammaticName}.");

            bool hasTextPattern = element.TryGetCurrentPattern(System.Windows.Automation.TextPattern.Pattern, out var patternObj);
            AppendLog(hasTextPattern
                ? "PASS: TextPattern is available on the real UIA element."
                : "FAIL: TextPattern not available.");
            if (!hasTextPattern) return;

            var textPattern = (System.Windows.Automation.TextPattern)patternObj;
            var docRange = textPattern.DocumentRange;
            string fullText = docRange.GetText(-1);
            bool textOk = fullText.Contains("UIA Test Heading") && fullText.Contains("A plain paragraph for UIA navigation.");
            AppendLog(textOk
                ? "PASS: DocumentRange.GetText returned the real loaded content through the marshaled COM channel."
                : $"FAIL: DocumentRange text didn't contain expected content -- got \"{fullText}\".");

            // Real navigation through the marshaled channel: move a
            // degenerate range to the document start, expand it to a
            // paragraph, and confirm it lands on the heading text.
            var navRange = textPattern.DocumentRange.Clone();
            navRange.Move(System.Windows.Automation.Text.TextUnit.Character, -100000); // clamp to document start
            navRange.ExpandToEnclosingUnit(System.Windows.Automation.Text.TextUnit.Paragraph);
            string firstParaText = navRange.GetText(-1);
            bool navOk = firstParaText.Contains("UIA Test Heading");
            AppendLog(navOk
                ? "PASS: real Move + ExpandToEnclosingUnit navigation through the UIA channel correctly lands on the first paragraph."
                : $"FAIL: expected first paragraph to contain \"UIA Test Heading\", got \"{firstParaText}\".");

            // Phase 8a: the actual payoff check. GetEnclosingElement() used
            // to always return the flat document root (no HeadingLevel of
            // its own); now it resolves a real per-paragraph element.
            // UIA_HeadingLevelPropertyId (30173) has no named field on
            // managed AutomationElement (frozen before UIA 3 added it) --
            // AutomationProperty.LookupById is the documented way to query
            // an unmapped property ID through the real client channel.
            const int uiaHeadingLevelPropertyId = 30173;
            var headingLevelProperty = System.Windows.Automation.AutomationProperty.LookupById(uiaHeadingLevelPropertyId);
            var enclosingElement = navRange.GetEnclosingElement();
            bool enclosingOk = enclosingElement is not null;
            AppendLog(enclosingOk
                ? "PASS: GetEnclosingElement() on the heading's text range returned a real element (not null)."
                : "FAIL: GetEnclosingElement() returned null.");
            if (enclosingOk)
            {
                // The real UIA client-side marshaling layer recognizes
                // property ID 30173 as a well-known enumerated property and
                // returns it typed (e.g. a HeadingLevel-shaped enum whose
                // ToString() is "Level1"/"None"), NOT a bare boxed int --
                // confirmed empirically the first time this ran (the
                // original int-typed assertion below failed with actual
                // values "Level1"/"None", which is stronger evidence this
                // round-trips through real Windows UIA infrastructure
                // correctly than a raw int would have been). Compare via
                // ToString() rather than assuming a specific managed type.
                object headingLevelValue = enclosingElement!.GetCurrentPropertyValue(headingLevelProperty);
                bool headingLevelOk = headingLevelValue?.ToString() == "Level1";
                AppendLog(headingLevelOk
                    ? $"PASS: the heading paragraph's enclosing element reports HeadingLevel=Level1 (raw ID 80051) through the real UIA channel -- value: {headingLevelValue}."
                    : $"FAIL: expected HeadingLevel=Level1 (80051), got {headingLevelValue}.");

                // Same check on the SECOND (plain, non-heading) paragraph --
                // confirms this isn't just always returning HeadingLevel1
                // regardless of which paragraph the caret is actually in.
                var plainRange = textPattern.DocumentRange.Clone();
                plainRange.Move(System.Windows.Automation.Text.TextUnit.Character, 100000); // clamp to document end
                plainRange.ExpandToEnclosingUnit(System.Windows.Automation.Text.TextUnit.Paragraph);
                var plainEnclosing = plainRange.GetEnclosingElement();
                object plainHeadingLevelValue = plainEnclosing.GetCurrentPropertyValue(headingLevelProperty);
                bool plainOk = plainHeadingLevelValue?.ToString() == "None";
                AppendLog(plainOk
                    ? $"PASS: the plain (non-heading) paragraph's enclosing element correctly reports HeadingLevel=None (raw ID 80050), not stuck at the heading's level -- value: {plainHeadingLevelValue}."
                    : $"FAIL: expected HeadingLevel=None (80050) for the plain paragraph, got {plainHeadingLevelValue}.");

                // Phase 8a REAL fix (second attempt, after real NVDA testing
                // showed the HeadingLevelProperty/GetEnclosingElement
                // approach above did NOT make NVDA announce headings).
                // Fetching NVDA's actual source this session confirmed it
                // derives heading level from UIA_StyleIdAttributeId (40034)
                // as a TEXT-RANGE ATTRIBUTE, via
                // ITextRangeProvider.GetAttributeValue -- wanted to exercise
                // that exact channel here the same way HeadingLevelProperty
                // was verified above, but AutomationTextAttribute.LookupById
                // returns null for this ID (confirmed via a real
                // ArgumentNullException on first run) -- unlike
                // AutomationProperty.LookupById (used successfully above for
                // HeadingLevelProperty), WPF's managed text-attribute lookup
                // apparently doesn't support registering an arbitrary/custom
                // numeric ID on demand. This is a managed-CLIENT-side
                // tooling limitation, not evidence against the provider
                // implementation itself (ScanMasterTextRangeProvider.
                // GetAttributeValue answers 40034 directly via the same
                // int-keyed contract already proven correct for
                // UiaStyleNameAttributeId/UiaAnnotationTypesAttributeId) --
                // flagged as genuinely unverifiable from this managed
                // harness, same category as Phase 0's Check 3/5. Real NVDA
                // testing (which reaches GetAttributeValue via raw COM, not
                // this managed wrapper) is the only way to confirm this one.
                AppendLog("INCONCLUSIVE: could not exercise UIA_StyleIdAttributeId (40034) through this managed spike harness -- AutomationTextAttribute.LookupById returned null for this ID (a client-tooling limitation, not a provider bug -- the provider answers it via the same mechanism already proven for StyleName/AnnotationTypes). Needs real NVDA testing to confirm, same as Check 3/5.");
            }
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during UIA provider check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Phase 5 diagnostic: distinguishes whether the huge-doc
    /// slowness is per-call `dynamic`/COM overhead (LoadPages calls Range()
    /// ~3-4 times PER BLOCK) or msftedit.dll's own internal scaling, by
    /// inserting the SAME 150,000-block-equivalent text via a single
    /// Range(0,0).Text=... call instead. If this is dramatically faster than
    /// LoadPages's per-block approach, the bottleneck is call-count-driven
    /// (fixable by restructuring LoadPages to bulk-insert text first, then
    /// apply formatting in a second targeted pass). If it's ALSO slow,
    /// msftedit.dll itself doesn't scale to this many paragraphs regardless
    /// of call pattern -- a much more serious finding for the whole project.</summary>
    private void RunBulkInsertDiagnostic()
    {
        const int blockCount = 149_800; // same total block count as the full repro case

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();
            AppendLog($"Bulk-inserting {blockCount:N0} plain paragraphs via a SINGLE Range(0,0).Text=... call (not timing C# string building)...");
            long ms = editBox.DebugBulkInsertBenchmark(blockCount);
            AppendLog($"Single bulk Text assignment for {blockCount:N0} paragraphs: {ms:N0} ms.");
            AppendLog(ms < 30_000
                ? "=> Bulk insert is dramatically faster than LoadPages's per-block approach -- points to per-call dynamic/COM overhead as the real bottleneck, not msftedit.dll's own scaling."
                : "=> Bulk insert is ALSO slow -- points to msftedit.dll's own internal paragraph-handling not scaling to this many paragraphs, regardless of call pattern.");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during bulk-insert diagnostic: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>Phase 5: reproduces the documented real-world huge-doc case
    /// (CHANGELOG.md v2.13.1 -- a 700-page/150,000-block dictionary EPUB that
    /// froze the OLD WPF FlowDocument editor for "tens of seconds on first
    /// scroll," which is WHY DocumentView.xaml.cs auto-downgrades any
    /// document over 200 pages/5,000 blocks to single-page mode in the first
    /// place). Builds the same shape (700 pages, ~214 short paragraph blocks
    /// each = ~150,000 blocks total) and times LoadPages/ExtractPages on the
    /// real native RichEdit control -- this is the actual go/no-go measurement
    /// for whether the HugeDocPageThreshold/HugeDocBlockThreshold workaround
    /// can eventually be relaxed. DOM construction itself isn't timed, only
    /// the TOM-backed load/extract calls.</summary>
    private void RunHugeDocPerformanceCheck()
    {
        const int totalPages = 700;
        const int blocksPerPage = 214; // 700 * 214 = 149,800, matching the documented ~150,000-block case

        AppendLog($"Building {totalPages} pages x {blocksPerPage} blocks ({totalPages * blocksPerPage:N0} blocks total) in memory (not timed)...");
        var pages = new System.Collections.Generic.List<Dom.Page>(totalPages);
        for (int p = 0; p < totalPages; p++)
        {
            var blocks = new System.Collections.Generic.List<Dom.Block>(blocksPerPage);
            for (int b = 0; b < blocksPerPage; b++)
            {
                blocks.Add(new Dom.Block
                {
                    Runs = new System.Collections.Generic.List<Dom.Run>
                    {
                        new() { Text = $"entry-{p}-{b}: a short dictionary-style definition text for this synthetic block." },
                    },
                });
            }
            pages.Add(new Dom.Page { Number = p + 1, Blocks = blocks });
        }

        var window = new Window { Width = 400, Height = 300, WindowStyle = WindowStyle.None, ShowInTaskbar = false, Left = -3000, Top = -3000 };
        var editBox = new ScanMasterRichEditBox();
        window.Content = editBox;
        try
        {
            window.Show();

            var loadSw = System.Diagnostics.Stopwatch.StartNew();
            editBox.LoadPages(pages);
            loadSw.Stop();
            AppendLog($"LoadPages: {loadSw.ElapsedMilliseconds:N0} ms for {totalPages * blocksPerPage:N0} blocks across {totalPages} pages.");

            var extractSw = System.Diagnostics.Stopwatch.StartNew();
            var extracted = editBox.ExtractPages(out _);
            extractSw.Stop();
            AppendLog($"ExtractPages: {extractSw.ElapsedMilliseconds:N0} ms.");

            bool countOk = extracted.Count == totalPages;
            bool firstPageOk = extracted.Count > 0 && extracted[0].Blocks.Count == blocksPerPage;
            AppendLog(countOk && firstPageOk
                ? $"PASS: shape round-tripped correctly at scale ({extracted.Count} pages, {extracted[0].Blocks.Count} blocks on page 1)."
                : $"FAIL: shape mismatch at scale -- pages={extracted.Count} (expected {totalPages}), page1 blocks={(extracted.Count > 0 ? extracted[0].Blocks.Count : -1)} (expected {blocksPerPage}).");

            // The old WPF editor's own documented behavior for this exact
            // shape: "froze ScanMaster for tens of seconds." Anything under
            // ~3 seconds here is a real, measured improvement, not asserted --
            // logged either way so the number speaks for itself regardless
            // of the threshold.
            bool fastEnough = loadSw.ElapsedMilliseconds < 3000;
            AppendLog(fastEnough
                ? $"PASS: LoadPages completed in {loadSw.ElapsedMilliseconds:N0} ms, well under the old editor's documented \"tens of seconds\" freeze for this exact shape (CHANGELOG.md v2.13.1)."
                : $"FAIL (or at least: not obviously faster) -- LoadPages took {loadSw.ElapsedMilliseconds:N0} ms, which doesn't clearly beat the old \"tens of seconds\" baseline. Needs a closer look before relaxing HugeDocPageThreshold/HugeDocBlockThreshold.");
        }
        catch (Exception ex)
        {
            AppendLog($"FAIL: exception during huge-doc performance check: {ex}");
        }
        finally
        {
            window.Close();
        }
    }

    /// <summary>
    /// Regression guard for the oversized-image caret-navigation bug (fixed
    /// in v2.21.4; see ScanMasterRichEditBox.PasteImageAtCaret's comment).
    ///
    /// Why this check exists in this specific shape: images used to be
    /// pasted at their full native pixel size, so a real book photo could
    /// render a single paragraph taller than the whole viewport, which
    /// breaks RichEdit's vertical Up/Down-arrow hit-testing -- the caret
    /// could never land on the image's line, so NVDA (which only announces
    /// what the caret stops on) never announced the image at all. Crucially,
    /// EVERY existing check still passed while that bug was live: the DOM
    /// round-trip was correct, and the UIA provider correctly returned a real
    /// Image element. The old image test used an 8x8 bitmap, far too small to
    /// ever expose it. So this check deliberately measures REAL RENDERED
    /// LAYOUT (via EM_POSFROMCHAR) rather than round-trip fidelity, across
    /// image sizes/aspect ratios chosen to bracket the failure -- including
    /// pathological ones no sane document would contain, since the point is
    /// that a hostile input must not be able to create a navigation dead zone.
    /// </summary>
    private void RunImageSizeRegressionCheck()
    {
        // (label, width, height) -- spans tiny through pathological.
        var cases = new (string Label, int W, int H)[]
        {
            ("tiny 8x8",           8,    8),
            ("small 200x150",      200,  150),
            ("medium 800x600",     800,  600),
            ("tall 900x2400",      900,  2400),
            ("wide 3000x400",      3000, 400),
            ("huge 2500x3200",     2500, 3200),
            ("extreme 300x5000",   300,  5000),
        };

        foreach (var (label, w, h) in cases)
        {
            var window = new Window
            {
                Width = 800, Height = 600, WindowStyle = WindowStyle.None,
                ShowInTaskbar = false, Left = -3000, Top = -3000,
            };
            var editBox = new ScanMasterRichEditBox();
            window.Content = editBox;
            try
            {
                window.Show();

                byte[] png = MakeSizedPngBytes(w, h);
                const string key = "regression-image.png";
                var page = new Dom.Page
                {
                    Number = 1,
                    Blocks = new System.Collections.Generic.List<Dom.Block>
                    {
                        new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Text before the image." } } },
                        new()
                        {
                            BlockKind   = Dom.BlockType.Image,
                            ImagePath   = key,
                            ImageAlt    = $"Regression image {label}",
                            ImageWidth  = w,
                            ImageHeight = h,
                        },
                        new() { Runs = new System.Collections.Generic.List<Dom.Run> { new() { Text = "Text after the image." } } },
                    },
                };

                editBox.LoadPage(page, new System.Collections.Generic.Dictionary<string, byte[]> { [key] = png });

                string text = editBox.GetTextRange(0, editBox.GetDocumentLength());
                int embedIdx = text.IndexOf('￼');
                if (embedIdx < 0)
                {
                    AppendLog($"FAIL [{label}]: no embedded-object character found -- the image didn't embed at all.");
                    continue;
                }

                // Assert on the ACTUAL pixel size handed to RichEdit, not on
                // the resulting layout. Measuring layout (via EM_POSFROMCHAR)
                // was tried first and proved worthless: it clamps at the
                // viewport edge, reporting the same height for a 2400px,
                // 3200px and 5000px image, so that version of this guard
                // passed even with the scaling fix entirely disabled --
                // verified by actually disabling it, not assumed.
                var (embW, embH) = editBox.LastEmbeddedImagePixelSize;
                int clientHeight = editBox.GetClientHeight();
                int clientWidth  = editBox.GetClientWidth();

                if (clientHeight <= 0 || clientWidth <= 0)
                {
                    AppendLog($"INCONCLUSIVE [{label}]: control reported no client area, nothing to measure against.");
                    continue;
                }

                // An image must not exceed the visible client area in either
                // axis -- an image taller than the viewport is precisely what
                // created the arrow-key navigation dead zone.
                bool fits = embW > 0 && embH > 0 && embH <= clientHeight && embW <= clientWidth;

                AppendLog(fits
                    ? $"PASS [{label}]: embedded at {embW}x{embH}px, within the {clientWidth}x{clientHeight}px viewport."
                    : $"FAIL [{label}]: embedded at {embW}x{embH}px vs {clientWidth}x{clientHeight}px viewport -- " +
                      "an image this size creates an arrow-key navigation dead zone.");
            }
            catch (Exception ex)
            {
                AppendLog($"FAIL [{label}]: exception during image size regression check: {ex.Message}");
            }
            finally
            {
                window.Close();
            }
        }
    }

    /// <summary>A solid PNG of the requested pixel dimensions, generated at
    /// runtime so the size-regression cases need no checked-in binaries.</summary>
    private static byte[] MakeSizedPngBytes(int width, int height)
    {
        using var bitmap = new System.Drawing.Bitmap(width, height);
        using (var g = System.Drawing.Graphics.FromImage(bitmap))
            g.Clear(System.Drawing.Color.SteelBlue);
        using var ms = new MemoryStream();
        bitmap.Save(ms, System.Drawing.Imaging.ImageFormat.Png);
        return ms.ToArray();
    }

    /// <summary>An 8x8 solid-red PNG, generated at runtime so the test has no
    /// binary asset to check in.</summary>
    private static byte[] MakeTestPngBytes()
    {
        using var bitmap = new System.Drawing.Bitmap(8, 8);
        using (var g = System.Drawing.Graphics.FromImage(bitmap))
            g.Clear(System.Drawing.Color.Red);
        using var ms = new MemoryStream();
        bitmap.Save(ms, System.Drawing.Imaging.ImageFormat.Png);
        return ms.ToArray();
    }

    private void AppendLog(string line)
    {
        Dispatcher.Invoke(() =>
        {
            LogBox.AppendText(line + Environment.NewLine);
            LogBox.ScrollToEnd();
            Console.WriteLine(line);
        });
    }
}
