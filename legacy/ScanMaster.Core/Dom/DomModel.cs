// ScanMaster document object model.
// Mirrors the hierarchy in scan_master/dom.py:
//   Document > Page > Block > Run
// All records are immutable; builders use with-expressions or init setters.

using System;
using System.Collections.Generic;

namespace ScanMaster.Core.Dom;

// ---------------------------------------------------------------------------
// Namespaces
// ---------------------------------------------------------------------------
public static class Ns
{
    public const string Doc  = "https://scanmaster.app/ns/doc/2";
    public const string Ssml = "http://www.w3.org/2001/10/synthesis";
}

// ---------------------------------------------------------------------------
// Run — inline text span with character formatting + optional SSML annotation
// ---------------------------------------------------------------------------
public record Run
{
    public string Text          { get; init; } = string.Empty;

    // Name of an applied character / linked style (see Document.Styles).
    // Direct character formatting below overrides the style's properties.
    public string? CharStyle    { get; init; }

    // Character formatting
    public bool   Bold          { get; init; }
    public bool   Italic        { get; init; }
    public bool   Underline     { get; init; }
    public bool   Strikethrough { get; init; }
    public bool   Superscript   { get; init; }
    public bool   Subscript     { get; init; }
    public string? FontFace     { get; init; }
    public int?   FontSize      { get; init; }   // half-points
    public string? Colour       { get; init; }   // "#RRGGBB"
    public string? Highlight    { get; init; }   // "#RRGGBB"

    // Footnote / endnote reference. When set, this run is the in-text marker
    // (rendered superscript) that points at the Note with this Id in
    // Document.Notes. The run's Text is the visible marker (e.g. "1").
    public string? NoteRef   { get; init; }

    // Locale / bidi
    public string? Lang      { get; init; }      // BCP-47
    public string? Direction { get; init; }      // "ltr" | "rtl" | "auto"

    // SAPI 5 / SSML annotation — applied during speech synthesis only; invisible in the editor.
    // Supported SsmlTag values (SAPI 5 XML spec):
    //   "voice"    → <voice required="Name=...;Gender=...">  attrs: required
    //   "rate"     → <rate speed="N">                        attrs: speed (-10..+10) or absspeed
    //   "volume"   → <volume level="N">                      attrs: level (0..100)
    //   "pitch"    → <pitch middle="N">                      attrs: middle or absmiddle (-10..+10)
    //   "emph"     → <emph>                                  attrs: (none)
    //   "spell"    → <spell>                                 attrs: (none)
    //   "silence"  → <silence msec="N"/>  (self-closing)     attrs: msec
    //   "pron"     → <pron sym="...">                        attrs: sym (ARPAbet phonemes)
    //   "bookmark" → <bookmark mark="..."/>  (self-closing)  attrs: mark
    //   "lang"     → <lang langid="NNN">                     attrs: langid (hex locale, e.g. "409")
    //   "partofsp" → <partofsp part="...">                   attrs: part (noun/verb/modifier/...)
    //   "context"  → <context id="...">                      attrs: id (date_mdy/date_dmy/date_ymd)
    public string?              SsmlTag   { get; init; }
    public Dictionary<string, string>? SsmlAttrs { get; init; }
}

// ---------------------------------------------------------------------------
// BlockType
// ---------------------------------------------------------------------------
public enum BlockType
{
    Paragraph,
    Heading,
    List,
    Code,
    Quote,
    Image,
    Table,
    Break,
}

// ---------------------------------------------------------------------------
// Block — paragraph-level element
// ---------------------------------------------------------------------------
public record Block
{
    public BlockType BlockKind  { get; init; } = BlockType.Paragraph;
    public string    Style      { get; init; } = "Normal";
    public int       Level      { get; init; } = 1;     // heading 1-6; list nesting 1-9
    public string    Alignment  { get; init; } = "left"; // left|center|right|justify

    // Indentation / spacing (twips)
    public int IndentLeft   { get; init; }
    public int IndentRight  { get; init; }
    public int IndentFirst  { get; init; }
    public int SpaceBefore  { get; init; }
    public int SpaceAfter   { get; init; }
    public int LineSpacing  { get; init; }  // 0 = auto

    // List metadata
    public bool   IsOrdered    { get; init; }
    public string ListStyle    { get; init; } = "bullet"; // bullet|arabic|lcletter|ucletter|lcroman|ucroman
    public int    ListStart    { get; init; } = 1;

    // Locale / bidi
    public string? Lang      { get; init; }
    public string? Direction { get; init; }

    // Image fields (BlockKind == Image)
    public string? ImagePath   { get; init; }
    public string? ImageAlt    { get; init; }
    public int?    ImageWidth  { get; init; }
    public int?    ImageHeight { get; init; }

    // Table: rows[row][col] = list of blocks (nested content)
    public List<List<List<Block>>>? TableRows { get; init; }

    // Break type (BlockKind == Break)
    public string BreakType { get; init; } = "page"; // page|section|column

    // Inline content
    public List<Run> Runs { get; init; } = new();
}

// ---------------------------------------------------------------------------
// Note — a footnote or endnote. The in-text marker is a Run whose NoteRef
// equals this Note's Id; the note body is held here as inline runs so it is
// a real, navigable, exportable object (not literal "[Footnote: ...]" text).
// ---------------------------------------------------------------------------
public record Note
{
    public string    Id   { get; init; } = string.Empty;
    public string    Kind { get; init; } = "footnote"; // "footnote" | "endnote"
    public List<Run> Runs { get; init; } = new();

    /// <summary>Concatenated plain text of the note's runs.</summary>
    public string Text => string.Concat(Runs.ConvertAll(r => r.Text));
}

// ---------------------------------------------------------------------------
// PageLayout
// ---------------------------------------------------------------------------
public record PageLayout
{
    public string PaperSize   { get; init; } = "A4";    // A4|Letter|Legal|Custom
    public int    Width       { get; init; } = 11906;   // twips
    public int    Height      { get; init; } = 16838;   // twips
    public int    MarginTop   { get; init; } = 1440;
    public int    MarginBottom{ get; init; } = 1440;
    public int    MarginLeft  { get; init; } = 1800;
    public int    MarginRight { get; init; } = 1800;
    public bool   Landscape   { get; init; }
    public int    Columns     { get; init; } = 1;
    public int    ColumnGap   { get; init; } = 720;

    /// <summary>Extra inside-margin space reserved for the binding edge.
    /// Twips, matching the other margin fields.</summary>
    public int    Gutter      { get; init; }

    /// <summary>When true, treat left/right margins as inside/outside for
    /// alternating pages (mirror margins for two-page facing layouts).</summary>
    public bool   FacingPages { get; init; }

    public static readonly PageLayout A4 = new();
}

// ---------------------------------------------------------------------------
// Page
// ---------------------------------------------------------------------------
public record Page
{
    public int          Number       { get; init; } = 1;
    public string       NumberFormat { get; init; } = "arabic";
    public int?         NumberStart  { get; init; }
    public PageLayout?  Layout       { get; init; }
    public string?      ImagePath    { get; init; }
    public string?      ImageAlt     { get; init; }   // Page-level alt-text (AI-generated)
    public string?      Lang         { get; init; }
    public string?      Direction    { get; init; }

    public List<Block> Header { get; init; } = new();
    public List<Block> Footer { get; init; } = new();
    public List<Block> Blocks { get; init; } = new();
}

// ---------------------------------------------------------------------------
// Style — named paragraph / character style
// ---------------------------------------------------------------------------
public record Style
{
    public string  Name        { get; init; } = "Normal";
    public string? BasedOn     { get; init; }

    // Style classification (Word parity).
    //   "paragraph" → applies to whole paragraphs (Block.Style)
    //   "character" → applies to a run/selection (Run.CharStyle)
    //   "linked"    → behaves as paragraph when whole paragraph selected, else character
    public string  StyleType   { get; init; } = "paragraph";
    // For linked styles: the name of the paired character/paragraph style.
    public string? LinkedStyle { get; init; }
    // Hidden styles are excluded from pickers; QuickStyle = show in gallery/recommended.
    public bool    Hidden      { get; init; }
    public bool    QuickStyle  { get; init; } = true;

    public bool?   Bold        { get; init; }
    public bool?   Italic      { get; init; }
    public bool?   Underline   { get; init; }
    public string? FontFace    { get; init; }
    public int?    FontSize    { get; init; }   // half-points
    public string? Colour      { get; init; }
    public string? Alignment   { get; init; }
    public int?    SpaceBefore { get; init; }
    public int?    SpaceAfter  { get; init; }
    public int?    LineSpacing { get; init; }
    public int?    IndentLeft  { get; init; }
    public int?    IndentRight { get; init; }
    public int?    IndentFirst { get; init; }
}

// ---------------------------------------------------------------------------
// DocumentMetadata
// ---------------------------------------------------------------------------
public record DocumentMetadata
{
    public string    Title       { get; init; } = string.Empty;
    public string    Author      { get; init; } = string.Empty;
    public string    Subject     { get; init; } = string.Empty;
    public string    Keywords    { get; init; } = string.Empty;
    public string    Description { get; init; } = string.Empty;
    public string    Lang        { get; init; } = "en";
    public DateTime  CreatedAt   { get; init; } = DateTime.UtcNow;
    public DateTime  ModifiedAt  { get; init; } = DateTime.UtcNow;
}

// ---------------------------------------------------------------------------
// TocEntry — one node in an explicit table of contents
// Populated by importers that have native TOC data (EPUB nav, CHM .hhc).
// Documents without explicit TOC leave this null; the Navigation panel falls
// back to scanning heading blocks instead.
// ---------------------------------------------------------------------------
public record TocEntry(
    string                   Title,
    int                      Level,
    int                      PageIndex,
    /// <summary>
    /// Anchor text / heading text used for intra-page scroll after page navigation.
    /// For EPUB this is the #fragment from the nav href; for CHM the .hhc anchor.
    /// </summary>
    string?                  HeadingText = null,
    IReadOnlyList<TocEntry>? Children    = null
);

// ---------------------------------------------------------------------------
// Document — root of the in-memory model
// ---------------------------------------------------------------------------
public record Document
{
    public DocumentMetadata          Metadata         { get; init; } = new();
    public PageLayout                PageLayout       { get; init; } = PageLayout.A4;
    public Dictionary<string, Style> Styles           { get; init; } = BuiltinStyles.CreateDefault();
    public List<Page>                Pages            { get; init; } = new();
    public Dictionary<string, byte[]> ImageData       { get; init; } = new();

    /// <summary>Footnotes and endnotes, referenced from runs via Run.NoteRef.</summary>
    public List<Note>                Notes            { get; init; } = new();

    /// <summary>
    /// Explicit table of contents supplied by the importer (EPUB, CHM).
    /// Null for formats that don't have a native TOC; the Navigation panel
    /// builds one from heading blocks in that case.
    /// </summary>
    public IReadOnlyList<TocEntry>?  TableOfContents  { get; init; }
}
