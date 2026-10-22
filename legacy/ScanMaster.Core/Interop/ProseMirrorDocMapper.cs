// Phase 13 of the WebView2/ProseMirror editor migration (plan "cozy-sniffing-zephyr.md").
// Pure data transformation between ScanMaster.Core.Dom.Document and the JSON shape a
// ProseMirror `doc.toJSON()` / `Node.fromJSON()` round-trip expects. No UI, no WebView2,
// no JS involved here — that's Phase 14's C#<->JS bridge, which will serialize the
// JsonObject this class produces and send it across ExecuteScriptAsync.
//
// Deliberately NOT a reuse of Export/HtmlExporter.cs or Import/HtmlImporter.cs: Phase 11
// Gate D found those already drop BlockType.Image entirely and can't re-read their own
// <table> output, so this is new code with its own lossless contract, verified by
// ScanMaster.Tests' round-trip tests, not by comparison against the HTML path.
//
// Node/mark names for table_cell, named_style, ssml, and note_ref are chosen to exactly
// match ScanMaster.WebViewSpike/web/phase12-schema-test.html's already-verified schema
// (Phase 12.1: 8/8 automated round-trip checks passed) — Phase 14's real JS schema
// should reuse those same names rather than re-deriving them.
//
// header/body/footer node names match ScanMaster.WebViewSpike/web/phase12-headerfooter-test.html's
// Design B (the real-NVDA-chosen design, see README's Phase 12.3 result): one schema,
// header/body/footer as sibling top-level node types carrying banner/main/contentinfo
// landmark roles at render time (that mapping is Phase 14's concern, not this one's).
//
// Known, deliberate gap: Document.TableOfContents is NOT round-tripped by this mapper.
// It is derived data (regenerable from heading blocks) for every current importer with a
// native TOC (EPUB nav, CHM .hhc); carrying it through the editor's live document model
// would require keeping it in sync with heading edits, which no importer's TOC currently
// needs. Revisit only if an importer starts producing a TOC that ISN'T reconstructable
// from headings.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json.Nodes;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Interop;

public static class ProseMirrorDocMapper
{
    // -----------------------------------------------------------------
    // Document -> JSON
    // -----------------------------------------------------------------

    public static JsonObject ToJson(Document document)
    {
        ArgumentNullException.ThrowIfNull(document);

        return new JsonObject
        {
            ["metadata"] = MetadataToJson(document.Metadata),
            ["pageLayout"] = PageLayoutToJson(document.PageLayout),
            ["styles"] = StylesToJson(document.Styles),
            ["notes"] = NotesToJson(document.Notes),
            ["doc"] = new JsonObject
            {
                ["type"] = "doc",
                ["content"] = new JsonArray(document.Pages.Select(p => (JsonNode)PageToJson(p)).ToArray()),
            },
        };
    }

    private static JsonObject MetadataToJson(DocumentMetadata m) => new()
    {
        ["title"] = m.Title,
        ["author"] = m.Author,
        ["subject"] = m.Subject,
        ["keywords"] = m.Keywords,
        ["description"] = m.Description,
        ["lang"] = m.Lang,
        ["createdAt"] = m.CreatedAt.ToString("O"),
        ["modifiedAt"] = m.ModifiedAt.ToString("O"),
    };

    private static JsonObject PageLayoutToJson(PageLayout l) => new()
    {
        ["paperSize"] = l.PaperSize,
        ["width"] = l.Width,
        ["height"] = l.Height,
        ["marginTop"] = l.MarginTop,
        ["marginBottom"] = l.MarginBottom,
        ["marginLeft"] = l.MarginLeft,
        ["marginRight"] = l.MarginRight,
        ["landscape"] = l.Landscape,
        ["columns"] = l.Columns,
        ["columnGap"] = l.ColumnGap,
        ["gutter"] = l.Gutter,
        ["facingPages"] = l.FacingPages,
    };

    private static JsonObject StylesToJson(Dictionary<string, Style> styles)
    {
        var obj = new JsonObject();
        foreach (var (name, s) in styles)
        {
            obj[name] = new JsonObject
            {
                ["name"] = s.Name,
                ["basedOn"] = s.BasedOn,
                ["styleType"] = s.StyleType,
                ["linkedStyle"] = s.LinkedStyle,
                ["hidden"] = s.Hidden,
                ["quickStyle"] = s.QuickStyle,
                ["bold"] = s.Bold,
                ["italic"] = s.Italic,
                ["underline"] = s.Underline,
                ["fontFace"] = s.FontFace,
                ["fontSize"] = s.FontSize,
                ["colour"] = s.Colour,
                ["alignment"] = s.Alignment,
                ["spaceBefore"] = s.SpaceBefore,
                ["spaceAfter"] = s.SpaceAfter,
                ["lineSpacing"] = s.LineSpacing,
                ["indentLeft"] = s.IndentLeft,
                ["indentRight"] = s.IndentRight,
                ["indentFirst"] = s.IndentFirst,
            };
        }
        return obj;
    }

    private static JsonArray NotesToJson(List<Note> notes) =>
        new(notes.Select(n => (JsonNode)new JsonObject
        {
            ["id"] = n.Id,
            ["kind"] = n.Kind,
            ["content"] = RunsToJson(n.Runs),
        }).ToArray());

    private static JsonObject PageToJson(Page p) => new()
    {
        ["type"] = "page",
        ["attrs"] = new JsonObject
        {
            ["number"] = p.Number,
            ["numberFormat"] = p.NumberFormat,
            ["numberStart"] = p.NumberStart,
            ["layout"] = p.Layout is null ? null : PageLayoutToJson(p.Layout),
            ["imagePath"] = p.ImagePath,
            ["imageAlt"] = p.ImageAlt,
            ["lang"] = p.Lang,
            ["dir"] = p.Direction,
        },
        ["content"] = new JsonArray(
            new JsonObject { ["type"] = "header", ["content"] = BlocksToJson(p.Header) },
            new JsonObject { ["type"] = "body", ["content"] = BlocksToJson(p.Blocks) },
            new JsonObject { ["type"] = "footer", ["content"] = BlocksToJson(p.Footer) }),
    };

    // Phase 16 fix: consecutive List blocks (matching IsOrdered) are grouped into one
    // bullet_list/ordered_list wrapper node holding multiple list_item children, instead of
    // each becoming a standalone list_item directly in the block sequence -- the editor-api.js
    // schema no longer allows a bare list_item outside such a wrapper (see that file's own
    // comment: without a real <ul>/<ol> ancestor, Chromium/NVDA never exposed a List landmark,
    // caught via a UIA structural check before Phase 16's real NVDA sweep even started).
    // Grouping is computed live from adjacency here, matching the "no persisted ListId/group
    // field" design already established for the RichEditBlockIndex UIA work (Phase 8) -- Level
    // (nesting depth) is intentionally NOT used to group/split runs in this pass; nested
    // sub-lists would need real nested wrapper nodes, a further enhancement not attempted here.
    private static JsonArray BlocksToJson(List<Block> blocks)
    {
        var result = new JsonArray();
        var i = 0;
        while (i < blocks.Count)
        {
            var b = blocks[i];
            if (b.BlockKind == BlockType.List)
            {
                var ordered = b.IsOrdered;
                var items = new JsonArray();
                while (i < blocks.Count && blocks[i].BlockKind == BlockType.List && blocks[i].IsOrdered == ordered)
                {
                    items.Add(BlockToJson(blocks[i]));
                    i++;
                }
                var wrapper = new JsonObject
                {
                    ["type"] = ordered ? "ordered_list" : "bullet_list",
                    ["content"] = items,
                };
                if (ordered) wrapper["attrs"] = new JsonObject { ["start"] = blocks[i - items.Count].ListStart };
                result.Add(wrapper);
            }
            else
            {
                result.Add(BlockToJson(b));
                i++;
            }
        }
        return result;
    }

    private static JsonObject BlockToJson(Block b)
    {
        var node = new JsonObject { ["type"] = BlockTypeToNodeName(b.BlockKind) };
        var attrs = CommonBlockAttrs(b);

        switch (b.BlockKind)
        {
            case BlockType.Heading:
                attrs["level"] = b.Level;
                node["content"] = RunsToJson(b.Runs);
                break;

            case BlockType.List:
                attrs["level"] = b.Level;
                attrs["ordered"] = b.IsOrdered;
                attrs["listStyle"] = b.ListStyle;
                attrs["listStart"] = b.ListStart;
                node["content"] = RunsToJson(b.Runs);
                break;

            case BlockType.Image:
                attrs["path"] = b.ImagePath;
                attrs["alt"] = b.ImageAlt;
                attrs["width"] = b.ImageWidth;
                attrs["height"] = b.ImageHeight;
                break;

            case BlockType.Table:
                node["content"] = TableRowsToJson(b.TableRows ?? new());
                break;

            case BlockType.Break:
                attrs["breakType"] = b.BreakType;
                break;

            case BlockType.Paragraph:
            case BlockType.Code:
            case BlockType.Quote:
            default:
                node["content"] = RunsToJson(b.Runs);
                break;
        }

        node["attrs"] = attrs;
        return node;
    }

    private static JsonObject CommonBlockAttrs(Block b) => new()
    {
        ["style"] = b.Style,
        ["alignment"] = b.Alignment,
        ["indentLeft"] = b.IndentLeft,
        ["indentRight"] = b.IndentRight,
        ["indentFirst"] = b.IndentFirst,
        ["spaceBefore"] = b.SpaceBefore,
        ["spaceAfter"] = b.SpaceAfter,
        ["lineSpacing"] = b.LineSpacing,
        ["lang"] = b.Lang,
        ["dir"] = b.Direction,
    };

    private static string BlockTypeToNodeName(BlockType t) => t switch
    {
        BlockType.Paragraph => "paragraph",
        BlockType.Heading => "heading",
        BlockType.List => "list_item",
        BlockType.Code => "code_block",
        BlockType.Quote => "blockquote",
        BlockType.Image => "image",
        BlockType.Table => "table",
        BlockType.Break => "page_break",
        _ => throw new ArgumentOutOfRangeException(nameof(t), t, "Unknown BlockType"),
    };

    private static BlockType NodeNameToBlockType(string name) => name switch
    {
        "paragraph" => BlockType.Paragraph,
        "heading" => BlockType.Heading,
        "list_item" => BlockType.List,
        "code_block" => BlockType.Code,
        "blockquote" => BlockType.Quote,
        "image" => BlockType.Image,
        "table" => BlockType.Table,
        "page_break" => BlockType.Break,
        _ => throw new ArgumentOutOfRangeException(nameof(name), name, "Unknown ProseMirror node type"),
    };

    private static JsonArray TableRowsToJson(List<List<List<Block>>> rows) =>
        new(rows.Select(row => (JsonNode)new JsonObject
        {
            ["type"] = "table_row",
            ["content"] = new JsonArray(row.Select(cell => (JsonNode)new JsonObject
            {
                ["type"] = "table_cell",
                ["content"] = BlocksToJson(cell),
            }).ToArray()),
        }).ToArray());

    private static JsonArray RunsToJson(List<Run> runs) =>
        new(runs.Where(r => r.Text.Length > 0)
                .Select(r => (JsonNode)new JsonObject
                {
                    ["type"] = "text",
                    ["text"] = r.Text,
                    ["marks"] = RunMarksToJson(r),
                }).ToArray());

    private static JsonArray RunMarksToJson(Run r)
    {
        var marks = new JsonArray();
        void Add(string type, JsonObject? attrs = null)
        {
            var m = new JsonObject { ["type"] = type };
            if (attrs is not null) m["attrs"] = attrs;
            marks.Add(m);
        }

        if (r.Bold) Add("bold");
        if (r.Italic) Add("italic");
        if (r.Underline) Add("underline");
        if (r.Strikethrough) Add("strike");
        if (r.Superscript) Add("superscript");
        if (r.Subscript) Add("subscript");
        if (r.FontFace is not null || r.FontSize is not null)
            Add("font", new JsonObject { ["face"] = r.FontFace, ["size"] = r.FontSize });
        if (r.Colour is not null)
            Add("color", new JsonObject { ["value"] = r.Colour });
        if (r.Highlight is not null)
            Add("highlight", new JsonObject { ["value"] = r.Highlight });
        if (r.CharStyle is not null)
            Add("named_style", new JsonObject { ["name"] = r.CharStyle });
        if (r.NoteRef is not null)
            Add("note_ref", new JsonObject { ["noteId"] = r.NoteRef });
        if (r.Lang is not null || r.Direction is not null)
            Add("locale", new JsonObject { ["lang"] = r.Lang, ["dir"] = r.Direction });
        if (r.SsmlTag is not null)
            Add("ssml", new JsonObject
            {
                ["tag"] = r.SsmlTag,
                ["attrsJson"] = System.Text.Json.JsonSerializer.Serialize(r.SsmlAttrs ?? new Dictionary<string, string>()),
            });

        return marks;
    }

    // -----------------------------------------------------------------
    // JSON -> Document
    // -----------------------------------------------------------------

    public static Document FromJson(JsonObject json)
    {
        ArgumentNullException.ThrowIfNull(json);

        var document = new Document
        {
            Metadata = MetadataFromJson(json["metadata"]!.AsObject()),
            PageLayout = PageLayoutFromJson(json["pageLayout"]!.AsObject()),
            Styles = StylesFromJson(json["styles"]!.AsObject()),
            Notes = NotesFromJson(json["notes"]!.AsArray()),
        };

        var docNode = json["doc"]!.AsObject();
        foreach (var pageNode in ContentArray(docNode))
            document.Pages.Add(PageFromJson(pageNode!.AsObject()));

        return document;
    }

    private static DocumentMetadata MetadataFromJson(JsonObject m) => new()
    {
        Title = (string?)m["title"] ?? string.Empty,
        Author = (string?)m["author"] ?? string.Empty,
        Subject = (string?)m["subject"] ?? string.Empty,
        Keywords = (string?)m["keywords"] ?? string.Empty,
        Description = (string?)m["description"] ?? string.Empty,
        Lang = (string?)m["lang"] ?? "en",
        CreatedAt = DateTime.Parse((string)m["createdAt"]!, null, System.Globalization.DateTimeStyles.RoundtripKind),
        ModifiedAt = DateTime.Parse((string)m["modifiedAt"]!, null, System.Globalization.DateTimeStyles.RoundtripKind),
    };

    private static PageLayout PageLayoutFromJson(JsonObject l) => new()
    {
        PaperSize = (string?)l["paperSize"] ?? "A4",
        Width = (int?)l["width"] ?? 11906,
        Height = (int?)l["height"] ?? 16838,
        MarginTop = (int?)l["marginTop"] ?? 1440,
        MarginBottom = (int?)l["marginBottom"] ?? 1440,
        MarginLeft = (int?)l["marginLeft"] ?? 1800,
        MarginRight = (int?)l["marginRight"] ?? 1800,
        Landscape = (bool?)l["landscape"] ?? false,
        Columns = (int?)l["columns"] ?? 1,
        ColumnGap = (int?)l["columnGap"] ?? 720,
        Gutter = (int?)l["gutter"] ?? 0,
        FacingPages = (bool?)l["facingPages"] ?? false,
    };

    private static Dictionary<string, Style> StylesFromJson(JsonObject styles)
    {
        var result = new Dictionary<string, Style>();
        foreach (var (name, node) in styles)
        {
            var s = node!.AsObject();
            result[name] = new Style
            {
                Name = (string?)s["name"] ?? name,
                BasedOn = (string?)s["basedOn"],
                StyleType = (string?)s["styleType"] ?? "paragraph",
                LinkedStyle = (string?)s["linkedStyle"],
                Hidden = (bool?)s["hidden"] ?? false,
                QuickStyle = (bool?)s["quickStyle"] ?? true,
                Bold = (bool?)s["bold"],
                Italic = (bool?)s["italic"],
                Underline = (bool?)s["underline"],
                FontFace = (string?)s["fontFace"],
                FontSize = (int?)s["fontSize"],
                Colour = (string?)s["colour"],
                Alignment = (string?)s["alignment"],
                SpaceBefore = (int?)s["spaceBefore"],
                SpaceAfter = (int?)s["spaceAfter"],
                LineSpacing = (int?)s["lineSpacing"],
                IndentLeft = (int?)s["indentLeft"],
                IndentRight = (int?)s["indentRight"],
                IndentFirst = (int?)s["indentFirst"],
            };
        }
        return result;
    }

    private static List<Note> NotesFromJson(JsonArray notes) =>
        notes.Select(n =>
        {
            var o = n!.AsObject();
            return new Note
            {
                Id = (string?)o["id"] ?? string.Empty,
                Kind = (string?)o["kind"] ?? "footnote",
                Runs = RunsFromJson(ContentArray(o)),
            };
        }).ToList();

    // Phase 17 fix: ProseMirror's Node.toJSON() (prosemirror-model.mjs: `if (this.content.size)
    // obj.content = ...`) OMITS the "content" key entirely for any node with zero children --
    // not scale-specific, this is the ordinary shape for an empty header/footer, an empty
    // paragraph, etc. Every site below that reads "content" back out must treat a missing key
    // as an empty array, not assume it's always present -- caught via a Phase 17 perf-harness
    // crash on a document with no Header/Footer content (NullReferenceException on
    // header["content"]!.AsArray()), not by the Phase 13-15 test suites, whose sample documents
    // always happened to populate Header/Footer, masking the gap.
    private static JsonArray ContentArray(JsonObject node) => node["content"] as JsonArray ?? new JsonArray();

    private static Page PageFromJson(JsonObject p)
    {
        var attrs = p["attrs"]!.AsObject();
        var content = ContentArray(p);
        var header = content.First(n => (string)n!["type"]! == "header")!.AsObject();
        var body = content.First(n => (string)n!["type"]! == "body")!.AsObject();
        var footer = content.First(n => (string)n!["type"]! == "footer")!.AsObject();

        return new Page
        {
            Number = (int?)attrs["number"] ?? 1,
            NumberFormat = (string?)attrs["numberFormat"] ?? "arabic",
            NumberStart = (int?)attrs["numberStart"],
            Layout = attrs["layout"] is JsonObject lo ? PageLayoutFromJson(lo) : null,
            ImagePath = (string?)attrs["imagePath"],
            ImageAlt = (string?)attrs["imageAlt"],
            Lang = (string?)attrs["lang"],
            Direction = (string?)attrs["dir"],
            Header = BlocksFromJson(ContentArray(header)),
            Blocks = BlocksFromJson(ContentArray(body)),
            Footer = BlocksFromJson(ContentArray(footer)),
        };
    }

    // Inverse of BlocksToJson's list grouping: bullet_list/ordered_list wrapper nodes are
    // unwrapped back into a flat run of List blocks (each list_item child becomes its own
    // Block, matching the flat Dom.Block shape -- the wrapper itself carries no Dom-level
    // identity, same as the RichEditBlockIndex UIA design's live-only grouping).
    private static List<Block> BlocksFromJson(JsonArray blocks)
    {
        var result = new List<Block>();
        foreach (var node in blocks)
        {
            var obj = node!.AsObject();
            var typeName = (string)obj["type"]!;
            if (typeName is "bullet_list" or "ordered_list")
            {
                foreach (var itemNode in ContentArray(obj))
                    result.Add(BlockFromJson(itemNode!.AsObject()));
            }
            else
            {
                result.Add(BlockFromJson(obj));
            }
        }
        return result;
    }

    private static Block BlockFromJson(JsonObject node)
    {
        var typeName = (string)node["type"]!;
        var kind = NodeNameToBlockType(typeName);
        var attrs = node["attrs"]!.AsObject();

        var block = new Block
        {
            BlockKind = kind,
            Style = (string?)attrs["style"] ?? "Normal",
            Alignment = (string?)attrs["alignment"] ?? "left",
            IndentLeft = (int?)attrs["indentLeft"] ?? 0,
            IndentRight = (int?)attrs["indentRight"] ?? 0,
            IndentFirst = (int?)attrs["indentFirst"] ?? 0,
            SpaceBefore = (int?)attrs["spaceBefore"] ?? 0,
            SpaceAfter = (int?)attrs["spaceAfter"] ?? 0,
            LineSpacing = (int?)attrs["lineSpacing"] ?? 0,
            Lang = (string?)attrs["lang"],
            Direction = (string?)attrs["dir"],
            Level = kind is BlockType.Heading or BlockType.List ? (int?)attrs["level"] ?? 1 : 1,
        };

        switch (kind)
        {
            case BlockType.List:
                block = block with
                {
                    IsOrdered = (bool?)attrs["ordered"] ?? false,
                    ListStyle = (string?)attrs["listStyle"] ?? "bullet",
                    ListStart = (int?)attrs["listStart"] ?? 1,
                    Runs = RunsFromJson(ContentArray(node)),
                };
                break;

            case BlockType.Image:
                block = block with
                {
                    ImagePath = (string?)attrs["path"],
                    ImageAlt = (string?)attrs["alt"],
                    ImageWidth = (int?)attrs["width"],
                    ImageHeight = (int?)attrs["height"],
                };
                break;

            case BlockType.Table:
                block = block with { TableRows = TableRowsFromJson(ContentArray(node)) };
                break;

            case BlockType.Break:
                block = block with { BreakType = (string?)attrs["breakType"] ?? "page" };
                break;

            default:
                block = block with { Runs = RunsFromJson(ContentArray(node)) };
                break;
        }

        return block;
    }

    private static List<List<List<Block>>> TableRowsFromJson(JsonArray rows) =>
        rows.Select(row => ContentArray(row!.AsObject())
                .Select(cell => BlocksFromJson(ContentArray(cell!.AsObject())))
                .ToList())
            .ToList();

    private static List<Run> RunsFromJson(JsonArray inline) =>
        inline.Select(n => RunFromJson(n!.AsObject())).ToList();

    private static Run RunFromJson(JsonObject textNode)
    {
        var run = new Run { Text = (string?)textNode["text"] ?? string.Empty };
        var marks = textNode["marks"]?.AsArray() ?? new JsonArray();

        foreach (var markNode in marks)
        {
            var mark = markNode!.AsObject();
            var type = (string)mark["type"]!;
            var attrs = mark["attrs"]?.AsObject();

            run = type switch
            {
                "bold" => run with { Bold = true },
                "italic" => run with { Italic = true },
                "underline" => run with { Underline = true },
                "strike" => run with { Strikethrough = true },
                "superscript" => run with { Superscript = true },
                "subscript" => run with { Subscript = true },
                "font" => run with { FontFace = (string?)attrs!["face"], FontSize = (int?)attrs["size"] },
                "color" => run with { Colour = (string?)attrs!["value"] },
                "highlight" => run with { Highlight = (string?)attrs!["value"] },
                "named_style" => run with { CharStyle = (string?)attrs!["name"] },
                "note_ref" => run with { NoteRef = (string?)attrs!["noteId"] },
                "locale" => run with { Lang = (string?)attrs!["lang"], Direction = (string?)attrs["dir"] },
                "ssml" => run with
                {
                    SsmlTag = (string?)attrs!["tag"],
                    SsmlAttrs = System.Text.Json.JsonSerializer.Deserialize<Dictionary<string, string>>((string)attrs["attrsJson"]!),
                },
                _ => throw new ArgumentOutOfRangeException(nameof(type), type, "Unknown ProseMirror mark type"),
            };
        }

        return run;
    }
}
