// WPF RichTextBox subclass that renders a ScanMaster Page DOM as a FlowDocument.
//
// Accessibility rationale
// -----------------------
// WPF RichTextBox implements ITextProvider (UIA Text Pattern 2.0), so NVDA and JAWS
// can navigate character-by-character, read selections, and track the caret.
// Heading levels are exposed via a custom AutomationPeer in ScanMaster.Accessibility.
//
// WYSIWYG
// -------
// Named styles (Heading 1, Quote, Code, etc.) are applied as Paragraph.Style from
// DocumentStyles.xaml ResourceDictionary.  WPF renders the styles visually, so
// what the user sees matches the document structure — no RTF bridge required.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using ScanMaster.Accessibility;
using ScanMaster.Core.Dom;
using Dom = ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor;

public class ScanMasterRichTextBox : RichTextBox, IHeadingLevelHost
{
    // Tag attached to Paragraph so AutomationPeer can read heading level
    internal static readonly DependencyProperty HeadingLevelProperty =
        DependencyProperty.RegisterAttached(
            "HeadingLevel",
            typeof(int),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(0));

    // Tag for style name (for round-trip extraction)
    internal static readonly DependencyProperty StyleNameProperty =
        DependencyProperty.RegisterAttached(
            "StyleName",
            typeof(string),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(string.Empty));

    // Tag for character/linked style name applied to an inline Run.
    internal static readonly DependencyProperty CharStyleNameProperty =
        DependencyProperty.RegisterAttached(
            "CharStyleName",
            typeof(string),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(string.Empty));

    // Tag for the footnote/endnote id a superscript marker run references.
    internal static readonly DependencyProperty NoteRefProperty =
        DependencyProperty.RegisterAttached(
            "NoteRef",
            typeof(string),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(string.Empty));

    // Image-block metadata stored on the image Paragraph as SERIALIZABLE primitives.
    // We must not stash the Dom.Block itself (in Tag or otherwise): WPF's undo /
    // clipboard machinery serialises document content with XamlWriter, which throws on
    // a generic type like List<Run>. These primitives let ExtractBlock rebuild the
    // image block while surviving serialization. Width/Height use -1 to mean "unset".
    internal static readonly DependencyProperty IsImageBlockProperty =
        DependencyProperty.RegisterAttached("IsImageBlock", typeof(bool),
            typeof(ScanMasterRichTextBox), new PropertyMetadata(false));
    internal static readonly DependencyProperty ImagePathProperty =
        DependencyProperty.RegisterAttached("ImagePath", typeof(string),
            typeof(ScanMasterRichTextBox), new PropertyMetadata((string?)null));
    internal static readonly DependencyProperty ImageAltProperty =
        DependencyProperty.RegisterAttached("ImageAlt", typeof(string),
            typeof(ScanMasterRichTextBox), new PropertyMetadata((string?)null));
    internal static readonly DependencyProperty ImageWidthProperty =
        DependencyProperty.RegisterAttached("ImageWidth", typeof(int),
            typeof(ScanMasterRichTextBox), new PropertyMetadata(-1));
    internal static readonly DependencyProperty ImageHeightProperty =
        DependencyProperty.RegisterAttached("ImageHeight", typeof(int),
            typeof(ScanMasterRichTextBox), new PropertyMetadata(-1));

    private ResourceDictionary? _docStyles;

    // DOM styles for the active document, used to resolve character/linked styles.
    private Dictionary<string, Dom.Style>? _domStyles;

    // Note id → note text, so marker runs can carry an accessible name/tooltip.
    private Dictionary<string, Dom.Note>? _domNotes;

    // Image key (Block.ImagePath) → raw image bytes, so image blocks can render.
    private Dictionary<string, byte[]>? _domImages;

    // IHeadingLevelHost — called by ScanMasterRichTextBoxAutomationPeer
    public int GetParagraphHeadingLevel()
        => CaretPosition?.Paragraph is { } p
            ? (int)p.GetValue(HeadingLevelProperty)
            : 0;

    // Supply our custom peer to WPF's automation infrastructure
    protected override AutomationPeer OnCreateAutomationPeer()
        => new ScanMasterRichTextBoxAutomationPeer(this);

    // Tracks the last-announced heading/style so we only speak on paragraph change.
    private int    _lastHeadingLevel = -1;
    private string _lastStyleName    = string.Empty;
    private string _lastCharStyle    = string.Empty;

    public ScanMasterRichTextBox()
    {
        AutomationProperties.SetName(this, "Document Editor");
        IsUndoEnabled = true;
        UndoLimit     = -1;
        AcceptsReturn = true;
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto;

        // Keep the caret visible even when IsReadOnly is true — browse mode
        // (Phase 5) toggles the editor to read-only so bare letter keys don't
        // type, but a screen-reader user still needs to see (and NVDA needs to
        // report) the caret position while navigating with arrow keys.
        // WPF's default hides the caret in read-only mode, which would leave
        // browse-mode users with no visible cursor.
        IsReadOnlyCaretVisible = true;

        // Announce heading / style changes to NVDA as the caret moves.
        SelectionChanged += OnSelectionChanged;

        // Strip invisible screen-reader labels (heading/style prefixes, image alt
        // text) from copied text so they never leak into the clipboard.
        DataObject.AddCopyingHandler(this, OnDataObjectCopying);
    }

    /// <summary>Rebuilds the copied plain text from the selection, skipping the
    /// invisible screen-reader label runs so the hidden "Heading level N." / style /
    /// alt-text prefixes never reach the clipboard. (RTF copy still includes them;
    /// paste-as-plain-text and most editors use the sanitized text.)</summary>
    private void OnDataObjectCopying(object sender, DataObjectCopyingEventArgs e)
    {
        var sel = Selection;
        if (sel is null || sel.IsEmpty) return;

        var sb = new System.Text.StringBuilder();
        bool sawLabel = false;
        var pos = sel.Start;
        while (pos is not null && pos.CompareTo(sel.End) < 0)
        {
            if (pos.Parent is System.Windows.Documents.Run r && (r.Tag as string) == ImageAltRunTag)
            {
                sawLabel = true;
                pos = pos.GetNextContextPosition(LogicalDirection.Forward);
                continue;
            }
            if (pos.GetPointerContext(LogicalDirection.Forward) == TextPointerContext.Text)
            {
                var end  = pos.GetNextContextPosition(LogicalDirection.Forward) ?? sel.End;
                if (end.CompareTo(sel.End) > 0) end = sel.End;
                sb.Append(new TextRange(pos, end).Text);
                pos = end;
            }
            else if (pos.GetPointerContext(LogicalDirection.Forward) is
                     TextPointerContext.ElementStart or TextPointerContext.ElementEnd)
            {
                // Paragraph boundaries become newlines.
                if (pos.Parent is Paragraph) sb.Append("\r\n");
                pos = pos.GetNextContextPosition(LogicalDirection.Forward);
            }
            else pos = pos.GetNextContextPosition(LogicalDirection.Forward);
        }

        // Only override the clipboard text when a label was actually present.
        if (!sawLabel) return;
        var text = sb.ToString();
        if (e.DataObject is DataObject data)
        {
            data.SetData(DataFormats.UnicodeText, text);
            data.SetData(DataFormats.Text, text);
        }
    }

    // Raised when the caret moves into a paragraph with a different style.
    // Second argument is true for headings (already announced natively via
    // the AutomationPeer's heading-level exposure; consumers should not also
    // raise a UIA notification for those, or headings get double-announced).
    public event Action<string, bool>? StyleAtCaretChanged;

    private void OnSelectionChanged(object sender, RoutedEventArgs e)
    {
        var para = CaretPosition?.Paragraph;
        if (para is null) return;
        var charStyle = CaretPosition?.Parent is System.Windows.Documents.Run cr
            ? cr.GetValue(CharStyleNameProperty) as string ?? string.Empty
            : string.Empty;
        MaybeAnnounceStyle(para, charStyle);
    }

    /// <summary>
    /// Updates the visual style indicator (status bar) and raises
    /// <see cref="StyleAtCaretChanged"/> when the caret enters a paragraph
    /// with a different style/heading. Headings are already announced
    /// natively via the AutomationPeer's heading-level exposure (WPF supports
    /// that directly), so consumers of the event skip raising a UIA
    /// notification for those to avoid double-announcing. Named styles have
    /// no such native UIA exposure — consumers raise a UIA notification for
    /// those (see <see cref="MainWindow"/>'s wiring of this event). The
    /// invisible leading label per paragraph (see <see cref="StyleLabelFor"/>,
    /// <see cref="MakeStyleLabelRun"/>) is a separate mechanism that only
    /// covers Say-All/virtual-buffer reading order, not caret navigation.
    /// </summary>
    private void MaybeAnnounceStyle(Paragraph para, string charStyle)
    {
        var level = (int)para.GetValue(HeadingLevelProperty);
        var style = para.GetValue(StyleNameProperty) as string ?? string.Empty;

        if (level == _lastHeadingLevel && style == _lastStyleName &&
            charStyle == _lastCharStyle) return;
        _lastHeadingLevel = level;
        _lastStyleName    = style;
        _lastCharStyle    = charStyle;

        string announcement;
        if (level > 0)
            announcement = $"Heading level {level}";
        else if (!string.IsNullOrEmpty(style) && style != "Normal")
            announcement = style;
        else
            announcement = "Normal";

        if (!string.IsNullOrEmpty(charStyle))
            announcement += $", {charStyle}";

        StyleAtCaretChanged?.Invoke(announcement, level > 0);
    }

    // PreviewKeyDown tunnels from Window → this control, so it fires before
    // any parent's (TabControl, Window) key handling.
    protected override void OnPreviewKeyDown(System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key == System.Windows.Input.Key.Tab && !IsReadOnly)
        {
            // Insert a tab character at the caret position.
            CaretPosition.InsertTextInRun("\t");
            e.Handled = true; // prevent focus-navigation
            return;
        }

        base.OnPreviewKeyDown(e);
    }

    // -----------------------------------------------------------------
    // Style resources
    // -----------------------------------------------------------------

    public void SetDocumentStyles(ResourceDictionary styles) => _docStyles = styles;

    /// <summary>Reset the paragraph-tracking state so the next caret move
    /// re-announces the style, even if it matches the previous document.</summary>
    public void ResetStyleTracking()
    {
        _lastHeadingLevel = -1;
        _lastStyleName    = string.Empty;
        _lastCharStyle    = string.Empty;
    }

    /// <summary>
    /// Apply a character / linked style to the current selection (or the word at
    /// the caret if there is no selection). Sets both the visual formatting and
    /// the CharStyleName tag so the style round-trips through the DOM.
    /// </summary>
    public void ApplyCharacterStyle(string styleName)
    {
        if (string.IsNullOrEmpty(styleName)) return;
        if (_domStyles?.TryGetValue(styleName, out var cs) != true) return;

        var sel = Selection;
        if (sel is null || sel.IsEmpty) return;

        // Tag the range so extraction records the named style.
        sel.ApplyPropertyValue(CharStyleNameProperty, styleName);

        // Apply the style's visual character properties.
        sel.ApplyPropertyValue(TextElement.FontWeightProperty,
            cs.Bold == true ? FontWeights.Bold : FontWeights.Normal);
        sel.ApplyPropertyValue(TextElement.FontStyleProperty,
            cs.Italic == true ? FontStyles.Italic : FontStyles.Normal);
        if (cs.Underline == true)
            sel.ApplyPropertyValue(Inline.TextDecorationsProperty, TextDecorations.Underline);
        if (cs.FontFace is not null)
            sel.ApplyPropertyValue(TextElement.FontFamilyProperty, new FontFamily(cs.FontFace));
        if (cs.FontSize is not null)
            sel.ApplyPropertyValue(TextElement.FontSizeProperty, cs.FontSize.Value / 2.0);
        if (cs.Colour is not null)
            sel.ApplyPropertyValue(TextElement.ForegroundProperty, ParseBrush(cs.Colour));
    }

    /// <summary>Remove any character style and direct inline formatting from the
    /// current selection (Word's "Clear Formatting" for the character level).</summary>
    public void ClearCharacterStyle()
    {
        var sel = Selection;
        if (sel is null || sel.IsEmpty) return;
        sel.ApplyPropertyValue(CharStyleNameProperty, string.Empty);
    }

    private System.Windows.Style? GetParagraphStyle(string name)
        => _docStyles?.Contains(name) == true
            ? _docStyles[name] as System.Windows.Style
            : null;

    // -----------------------------------------------------------------
    // Load a Page DOM into the editor
    // -----------------------------------------------------------------

    public void LoadPage(Dom.Page page, Dictionary<string, Dom.Style> styles,
        IEnumerable<Dom.Note>? notes = null,
        Dictionary<string, byte[]>? imageData = null)
    {
        // Remember the document's styles so character/linked styles resolve.
        _domStyles = styles;

        // Index notes by id so footnote/endnote markers get an accessible name.
        _domNotes = notes?.ToDictionary(n => n.Id, n => n);

        // Image data, so image blocks (Block.ImagePath) can resolve their bytes.
        _domImages = imageData;

        // Reset paragraph tracking so the first paragraph in the new document
        // is always announced when the caret lands there.
        _lastHeadingLevel = -1;
        _lastStyleName    = string.Empty;

        // Reuse the existing FlowDocument to preserve NVDA's ITextProvider
        // reference. Replacing Document breaks screen-reader caret tracking.
        var fd = Document;
        fd.Blocks.Clear();
        fd.FontFamily = new FontFamily("Times New Roman");
        fd.FontSize   = 12;

        foreach (var block in page.Blocks)
            AddBlock(fd.Blocks, block);

        // Move caret to the first actual text position so NVDA reads from there.
        var firstTextPos = fd.ContentStart.GetInsertionPosition(LogicalDirection.Forward);
        if (firstTextPos is not null)
            CaretPosition = firstTextPos;

        // Re-apply live spell check to the freshly built document.
        ApplyLiveSpellCheck();
    }

    // -----------------------------------------------------------------
    // Live spell check (WPF native; exposes UIA spelling errors that NVDA reads)
    // -----------------------------------------------------------------

    private bool   _liveSpell;
    private string _liveSpellLang = "en-US";

    /// <summary>Turns the editor's built-in (Word-style) spell check on/off and sets
    /// the language. WPF's native checker draws the red squiggle AND exposes a UIA
    /// spelling-error annotation that NVDA announces — a custom adorner would not.</summary>
    public void SetLiveSpellCheck(bool enabled, string bcp47Lang)
    {
        _liveSpell = enabled;
        if (!string.IsNullOrWhiteSpace(bcp47Lang)) _liveSpellLang = bcp47Lang;
        ApplyLiveSpellCheck();
    }

    private void ApplyLiveSpellCheck()
    {
        var enable = _liveSpell;
        if (enable)
        {
            // Perf guard: WPF's native checker drags well below the old 600k cap;
            // 50k chars (~10 pages) is the practical limit before typing lags.
            try
            {
                if (Document.ContentStart.GetOffsetToPosition(Document.ContentEnd) > 50_000)
                    enable = false;
            }
            catch { /* layout not ready — leave as requested */ }
        }

        // Skip no-op re-applies: every assignment to SpellCheck.IsEnabled and
        // Document.Language triggers a layout/check pass, so LoadPage and the
        // post-Preferences fan-out would otherwise stall the UI for nothing.
        if (SpellCheck.IsEnabled != enable)
            SpellCheck.IsEnabled = enable;

        if (enable)
        {
            try
            {
                var xl = System.Windows.Markup.XmlLanguage.GetLanguage(_liveSpellLang);
                if (!Equals(Language, xl))          Language          = xl;
                if (!Equals(Document.Language, xl)) Document.Language = xl;
            }
            catch { /* unknown language tag — leave default */ }
        }
    }

    // -----------------------------------------------------------------
    // Extract the current FlowDocument back into a Page DOM
    // -----------------------------------------------------------------

    public Dom.Page ExtractPage(int pageNumber = 1)
    {
        var blocks = new List<Dom.Block>();
        foreach (var fb in Document.Blocks)
            ExtractBlock(fb, blocks);
        return new Dom.Page { Number = pageNumber, Blocks = blocks };
    }

    // =================================================================
    // FlowDocument construction helpers
    // =================================================================

    private void AddBlock(BlockCollection target, Dom.Block b)
    {
        switch (b.BlockKind)
        {
            case Dom.BlockType.Paragraph:
            case Dom.BlockType.Heading:
            case Dom.BlockType.Quote:
            case Dom.BlockType.Code:
                target.Add(BuildParagraph(b));
                break;

            case Dom.BlockType.List:
                target.Add(BuildList(b));
                break;

            case Dom.BlockType.Table:
                target.Add(BuildTable(b));
                break;

            case Dom.BlockType.Image:
                target.Add(BuildImageBlock(b));
                break;

            case Dom.BlockType.Break:
                target.Add(BuildPageBreak());
                break;
        }
    }

    private Paragraph BuildParagraph(Dom.Block b)
    {
        var para = new Paragraph();

        // Apply named WPF style for WYSIWYG rendering
        var styleName = b.BlockKind == Dom.BlockType.Heading
            ? $"Heading {b.Level}"
            : b.Style;

        var wpfStyle = GetParagraphStyle(styleName) ?? GetParagraphStyle("Normal");
        if (wpfStyle is not null) para.Style = wpfStyle;

        // Store metadata for AutomationPeer, per-style speech profile lookup, and
        // round-trip. For headings we store the synthesised "Heading N" so the name
        // matches what SpeechSettingsDialog offers (sourced from Dom.Styles.Keys);
        // ExtractParagraph maps it back to the DOM-default Style on save.
        para.SetValue(StyleNameProperty,
            b.BlockKind == Dom.BlockType.Heading
                ? $"Heading {b.Level}"
                : (string.IsNullOrEmpty(b.Style) ? "Normal" : b.Style));
        if (b.BlockKind == Dom.BlockType.Heading)
            para.SetValue(HeadingLevelProperty, b.Level);

        // Apply explicit paragraph formatting (overrides style defaults)
        para.TextAlignment = b.Alignment switch
        {
            "right"   => TextAlignment.Right,
            "center"  => TextAlignment.Center,
            "justify" => TextAlignment.Justify,
            _         => TextAlignment.Left,
        };

        if (b.IndentLeft  > 0) para.Margin = new Thickness(TwipsToWpf(b.IndentLeft), para.Margin.Top, TwipsToWpf(b.IndentRight), para.Margin.Bottom);
        if (b.SpaceBefore > 0) para.Margin = new Thickness(para.Margin.Left, TwipsToWpf(b.SpaceBefore), para.Margin.Right, para.Margin.Bottom);
        if (b.SpaceAfter  > 0) para.Margin = new Thickness(para.Margin.Left, para.Margin.Top, para.Margin.Right, TwipsToWpf(b.SpaceAfter));

        // Invisible leading label for named (non-heading) styles — see
        // StyleLabelFor for why headings are excluded here.
        var label = StyleLabelFor(b.BlockKind, b.Style);
        if (label is not null) para.Inlines.Add(MakeStyleLabelRun(label));

        // Add inline runs
        foreach (var run in b.Runs)
            para.Inlines.Add(BuildRun(run));

        return para;
    }

    /// <summary>Screen-reader label text to prepend as an invisible leading run
    /// for a paragraph's named style, or null when no label is needed.
    /// Headings are deliberately excluded — v2.11.5 originally labelled those
    /// too ("Heading level N. "), but v2.11.8 removed it after finding NVDA
    /// double-announced the heading (once from this label's literal text,
    /// once from <see cref="ScanMasterRichTextBoxAutomationPeer.GetHeadingLevelCore"/>'s
    /// UIA heading-level exposure, which headings alone have). That v2.11.8
    /// fix over-corrected, though: named styles (Quote, Code, Title, etc.)
    /// have NO UIA exposure in WPF's RichTextBox at all (unlike headings), so
    /// removing their label silently killed style announcement for anything
    /// that isn't a heading. Restored here for non-heading styles only —
    /// "Normal"/no style needs no label, matching Word's behaviour of
    /// reading body text bare.</summary>
    internal static string? StyleLabelFor(Dom.BlockType kind, string? styleName)
    {
        if (kind == Dom.BlockType.Heading) return null;
        if (string.IsNullOrEmpty(styleName) || styleName == "Normal") return null;
        return styleName + ". ";
    }

    /// <summary>Builds an invisible (transparent, ~zero-width) run carrying a
    /// screen-reader-only label — used for image alt text (<see cref="BuildImageBlock"/>)
    /// and named-style announcement (<see cref="StyleLabelFor"/>). Tagged so
    /// <see cref="ExtractParagraph"/> never round-trips it as document text.</summary>
    internal static System.Windows.Documents.Run MakeStyleLabelRun(string text)
        => new(text)
        {
            Foreground = System.Windows.Media.Brushes.Transparent,
            FontSize   = 1,
            Tag        = ImageAltRunTag,
        };

    private System.Windows.Documents.Run BuildRun(Dom.Run r)
    {
        var wpfRun = new System.Windows.Documents.Run(r.Text);

        // Resolve the applied character / linked style (if any). Its properties
        // form the baseline; the run's own direct formatting overrides them.
        Dom.Style? cs = null;
        if (!string.IsNullOrEmpty(r.CharStyle) &&
            _domStyles?.TryGetValue(r.CharStyle, out var found) == true)
        {
            cs = found;
            wpfRun.SetValue(CharStyleNameProperty, r.CharStyle);
        }

        // Bold / italic: direct formatting OR the character style.
        if (r.Bold   || cs?.Bold   == true) wpfRun.FontWeight = FontWeights.Bold;
        if (r.Italic || cs?.Italic == true) wpfRun.FontStyle  = FontStyles.Italic;
        if (r.Superscript) wpfRun.BaselineAlignment = BaselineAlignment.Superscript;
        if (r.Subscript)   wpfRun.BaselineAlignment = BaselineAlignment.Subscript;

        var decorations = new TextDecorationCollection();
        if (r.Underline || cs?.Underline == true) decorations.Add(TextDecorations.Underline[0]);
        if (r.Strikethrough) decorations.Add(TextDecorations.Strikethrough[0]);
        if (decorations.Count > 0) wpfRun.TextDecorations = decorations;

        // Font face / size: direct value wins, else the character style's.
        var face = r.FontFace ?? cs?.FontFace;
        if (face is not null) wpfRun.FontFamily = new FontFamily(face);
        var size = r.FontSize ?? cs?.FontSize;
        if (size is not null) wpfRun.FontSize = size.Value / 2.0; // half-points → WPF points

        var colour = r.Colour ?? cs?.Colour;
        if (colour    is not null) wpfRun.Foreground = ParseBrush(colour);
        if (r.Highlight is not null) wpfRun.Background = ParseBrush(r.Highlight);

        // Footnote / endnote marker: superscript, tagged with its note id, and
        // given an accessible name + tooltip carrying the note text so screen
        // readers can announce it and survive round-trip / export.
        if (!string.IsNullOrEmpty(r.NoteRef))
        {
            wpfRun.SetValue(NoteRefProperty, r.NoteRef);
            wpfRun.BaselineAlignment = BaselineAlignment.Superscript;
            if (_domNotes?.TryGetValue(r.NoteRef, out var note) == true)
            {
                var kind  = note.Kind == "endnote" ? "Endnote" : "Footnote";
                var label = $"{kind} {r.Text}: {note.Text}";
                AutomationProperties.SetName(wpfRun, label);
                wpfRun.ToolTip = note.Text;
            }
        }

        return wpfRun;
    }

    private List BuildList(Dom.Block b)
    {
        var list = new List
        {
            MarkerStyle = b.IsOrdered
                ? TextMarkerStyle.Decimal
                : TextMarkerStyle.Disc,
        };

        var para = BuildParagraph(b);
        var item = new ListItem(para);
        list.ListItems.Add(item);
        return list;
    }

    private Table BuildTable(Dom.Block b)
    {
        var table = new Table();
        if (b.TableRows is null) return table;

        int cols = b.TableRows.Count > 0 ? b.TableRows[0].Count : 0;
        for (int c = 0; c < cols; c++)
            table.Columns.Add(new TableColumn());

        var rowGroup = new TableRowGroup();
        table.RowGroups.Add(rowGroup);

        foreach (var rowData in b.TableRows)
        {
            var tableRow = new TableRow();
            rowGroup.Rows.Add(tableRow);
            foreach (var cellBlocks in rowData)
            {
                var cell = new TableCell();
                tableRow.Cells.Add(cell);
                foreach (var cb in cellBlocks)
                    AddBlock(cell.Blocks, cb);
            }
        }
        return table;
    }

    private System.Windows.Documents.Block BuildImageBlock(Dom.Block b)
        => CreateImageBlock(b, ResolveImageSource(b.ImagePath));

    /// <summary>
    /// Builds an accessible image block the way Microsoft Word does: the picture is an
    /// <see cref="InlineUIContainer"/> (an inline embedded object — Word's "in line with
    /// text") whose child <see cref="System.Windows.Controls.Image"/> carries the alt
    /// text as its UIA Name and the default <c>ControlType.Image</c>.  A screen reader
    /// reaches it through the RichTextBox text provider's GetChildren and announces it as
    /// a graphic with that name — no visible caption.  When the source gives no alt text
    /// we still name it "image" so an unlabelled picture is never silent.  The paragraph
    /// is tagged with the source DOM block so it round-trips verbatim on extraction/save.
    /// </summary>
    public static Paragraph CreateImageBlock(Dom.Block b, ImageSource? source)
    {
        var img = new AccessibleImage
        {
            Stretch   = Stretch.Uniform,
            MaxWidth  = Math.Min(b.ImageWidth  ?? 400, 800),
            MaxHeight = Math.Min(b.ImageHeight ?? 300, 800),
            Focusable = false,
        };
        if (source is not null) img.Source = source;

        var alt = string.IsNullOrWhiteSpace(b.ImageAlt) ? "image" : b.ImageAlt!.Trim();
        AutomationProperties.SetName(img, alt);

        // Store the image block's metadata as serializable attached properties (NOT the
        // Dom.Block itself — see the attached-property declarations) so the block can be
        // rebuilt on extraction without breaking WPF's XamlWriter-based undo/clipboard.
        var para = new Paragraph();
        para.SetValue(IsImageBlockProperty, true);
        para.SetValue(ImagePathProperty, b.ImagePath);
        para.SetValue(ImageAltProperty,  b.ImageAlt);
        para.SetValue(ImageWidthProperty,  b.ImageWidth  ?? -1);
        para.SetValue(ImageHeightProperty, b.ImageHeight ?? -1);
        para.Inlines.Add(new InlineUIContainer(img));

        // Screen-reader description. WPF's RichTextBox UIA text provider does not
        // resolve an inline embedded object's accessible name back to the screen
        // reader (range navigation returns the document and cached reads fail), so
        // NVDA only ever hears the role ("graphic") for the image element. To give
        // the Word-style experience — the image announced WITH its description — we
        // place the alt text as a real, in-flow run that NVDA reads in order, but
        // render it invisibly (transparent) so there is no visible caption. The run
        // is tagged so extraction ignores it (the description already lives on the
        // DOM block's ImageAlt).
        para.Inlines.Add(MakeStyleLabelRun(alt));
        return para;
    }

    /// <summary>Marks the invisible alt-text run inside an image paragraph so that
    /// <see cref="ExtractBlock"/> never round-trips it as document text.</summary>
    internal const string ImageAltRunTag = "__imageAlt__";

    /// <summary>Resolves an image block's source: first from the document's embedded
    /// image data (keyed by <see cref="Dom.Block.ImagePath"/>), then from a file path
    /// on disk as a fallback. Returns null if it cannot be loaded.</summary>
    private ImageSource? ResolveImageSource(string? imagePath)
    {
        if (string.IsNullOrEmpty(imagePath)) return null;
        try
        {
            if (_domImages?.TryGetValue(imagePath, out var bytes) == true && bytes.Length > 0)
                return DecodeImage(bytes);

            if (System.IO.File.Exists(imagePath))
                return DecodeImage(System.IO.File.ReadAllBytes(imagePath));
        }
        catch
        {
            // Unreadable/corrupt image — fall through to a blank placeholder.
        }
        return null;
    }

    private static System.Windows.Media.Imaging.BitmapImage DecodeImage(byte[] bytes)
    {
        var bmp = new System.Windows.Media.Imaging.BitmapImage();
        bmp.BeginInit();
        bmp.CacheOption  = System.Windows.Media.Imaging.BitmapCacheOption.OnLoad;
        bmp.StreamSource = new System.IO.MemoryStream(bytes);
        bmp.EndInit();
        bmp.Freeze();   // cross-thread safe + immutable
        return bmp;
    }

    private static Paragraph BuildPageBreak()
    {
        var para = new Paragraph();
        para.BreakPageBefore = true;
        return para;
    }

    // =================================================================
    // FlowDocument → DOM extraction
    // =================================================================

    private static void ExtractBlock(System.Windows.Documents.Block fb, List<Dom.Block> target)
    {
        switch (fb)
        {
            case Paragraph ip when (bool)ip.GetValue(IsImageBlockProperty):
                // Image block built by CreateImageBlock — rebuilt from its serializable
                // attached properties (the Dom.Block is not stored on the element).
                var iw = (int)ip.GetValue(ImageWidthProperty);
                var ih = (int)ip.GetValue(ImageHeightProperty);
                target.Add(new Dom.Block
                {
                    BlockKind   = Dom.BlockType.Image,
                    ImagePath   = ip.GetValue(ImagePathProperty) as string,
                    ImageAlt    = ip.GetValue(ImageAltProperty) as string,
                    ImageWidth  = iw < 0 ? null : iw,
                    ImageHeight = ih < 0 ? null : ih,
                });
                break;
            case Paragraph p:
                target.Add(ExtractParagraph(p));
                break;
            case List l:
                foreach (var item in l.ListItems)
                    foreach (var lb in item.Blocks)
                        if (lb is Paragraph lp) target.Add(ExtractParagraph(lp));
                break;
            case Table t:
                target.Add(ExtractTable(t));
                break;
            case System.Windows.Documents.BlockUIContainer bc when bc.Tag is Dom.Block ib:
                // Image block built by BuildImageBlock — preserve it verbatim.
                target.Add(ib);
                break;
        }
    }

    private static Dom.Block ExtractParagraph(Paragraph p)
    {
        var styleName   = p.GetValue(StyleNameProperty) as string ?? "Normal";
        var headingLevel = (int)p.GetValue(HeadingLevelProperty);

        var runs = new List<Dom.Run>();
        foreach (var inline in p.Inlines)
        {
            // Skip screen-reader-only labels (invisible heading/style prefixes).
            if (inline is System.Windows.Documents.Run r && (r.Tag as string) != ImageAltRunTag)
                runs.Add(ExtractRun(r));
        }

        return new Dom.Block
        {
            BlockKind = headingLevel > 0 ? Dom.BlockType.Heading : Dom.BlockType.Paragraph,
            // For heading paragraphs the StyleNameProperty carries the synthesised
            // "Heading N" (used for per-style speech profile lookup) — keep it out
            // of the DOM, where the heading nature lives in BlockKind+Level.
            Style     = headingLevel > 0 ? "Normal" : styleName,
            Level     = headingLevel > 0 ? headingLevel : 1,
            Alignment = p.TextAlignment switch
            {
                TextAlignment.Right   => "right",
                TextAlignment.Center  => "center",
                TextAlignment.Justify => "justify",
                _                     => "left",
            },
            Runs = runs,
        };
    }

    private static Dom.Run ExtractRun(System.Windows.Documents.Run r)
    {
        var charStyle = r.GetValue(CharStyleNameProperty) as string;
        var noteRef   = r.GetValue(NoteRefProperty) as string;
        return new Dom.Run
        {
            Text          = r.Text,
            CharStyle     = string.IsNullOrEmpty(charStyle) ? null : charStyle,
            NoteRef       = string.IsNullOrEmpty(noteRef) ? null : noteRef,
            Bold          = r.FontWeight == FontWeights.Bold,
            Italic        = r.FontStyle  == FontStyles.Italic,
            Underline     = r.TextDecorations?.Contains(TextDecorations.Underline[0]) ?? false,
            Strikethrough = r.TextDecorations?.Contains(TextDecorations.Strikethrough[0]) ?? false,
            Superscript   = r.BaselineAlignment == BaselineAlignment.Superscript,
            Subscript     = r.BaselineAlignment == BaselineAlignment.Subscript,
            FontFace      = r.FontFamily?.ToString(),
            FontSize      = r.FontSize > 0 ? (int)(r.FontSize * 2) : null,
            Colour        = BrushToHex(r.Foreground),
            Highlight     = BrushToHex(r.Background),
        };
    }

    private static Dom.Block ExtractTable(Table t)
    {
        var rows = new List<List<List<Dom.Block>>>();
        foreach (var rg in t.RowGroups)
        {
            foreach (var row in rg.Rows)
            {
                var rowData = new List<List<Dom.Block>>();
                foreach (var cell in row.Cells)
                {
                    var cellBlocks = new List<Dom.Block>();
                    foreach (var fb in cell.Blocks)
                        ExtractBlock(fb, cellBlocks);
                    rowData.Add(cellBlocks);
                }
                rows.Add(rowData);
            }
        }
        return new Dom.Block { BlockKind = Dom.BlockType.Table, TableRows = rows };
    }

    // =================================================================
    // Utility
    // =================================================================

    private static double TwipsToWpf(int twips) => twips / 15.0; // 1440 twips/inch; WPF DIP ≈ 96/inch → 1440/96=15

    private static SolidColorBrush ParseBrush(string hex)
    {
        try { return new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex)); }
        catch { return Brushes.Black; }
    }

    private static string? BrushToHex(Brush? brush)
    {
        if (brush is SolidColorBrush scb)
        {
            var c = scb.Color;
            return $"#{c.R:X2}{c.G:X2}{c.B:X2}";
        }
        return null;
    }
}

/// <summary>
/// An <see cref="System.Windows.Controls.Image"/> that always reports itself as enabled to UI
/// Automation. Embedded UIElements inside an editable RichTextBox have their UIA <c>IsEnabled</c>
/// coerced to <c>false</c>, which makes NVDA announce the graphic as "unavailable" and drop its
/// accessible name. Forcing the peer's <c>IsEnabledCore</c> to true makes NVDA read it as a normal
/// graphic. This type is public (top-level) because WPF's undo/clipboard machinery serialises
/// document content with <see cref="System.Windows.Markup.XamlWriter"/>, which refuses non-public
/// types — a private nested class crashes on page navigation (TextContainer clear → undo unit).
/// </summary>
public sealed class AccessibleImage : System.Windows.Controls.Image
{
    protected override System.Windows.Automation.Peers.AutomationPeer OnCreateAutomationPeer()
        => new AlwaysEnabledImagePeer(this);

    private sealed class AlwaysEnabledImagePeer : System.Windows.Automation.Peers.ImageAutomationPeer
    {
        public AlwaysEnabledImagePeer(System.Windows.Controls.Image owner) : base(owner) { }
        protected override bool IsEnabledCore() => true;
    }
}
