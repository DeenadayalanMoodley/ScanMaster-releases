//! Rust port of `ScanMaster.Core/Interop/ProseMirrorDocMapper.cs`: pure data
//! transformation between `Document` and the JSON shape a ProseMirror
//! `doc.toJSON()`/`Node.fromJSON()` round-trip expects. No UI/WebView2/JS
//! here - Phase 14's Rust host class (not yet built) will send the
//! `serde_json::Value` this module produces across the WebView2 bridge.
//!
//! Node/mark names and structure mirror the C# mapper exactly (same
//! `table_cell`/`named_style`/`ssml`/`note_ref` names, same header/body/
//! footer landmark design, same bullet_list/ordered_list live grouping) -
//! see the C# file's own header comment for the Phase 12/13 provenance of
//! those choices; not repeated here to avoid the two comments drifting.
//!
//! Known, deliberate gap carried over unchanged: `Document::table_of_contents`
//! is NOT round-tripped by this mapper (derived data, regenerable from
//! heading blocks - see the C# file's comment for the full reasoning).

use std::collections::HashMap;

use serde_json::{Map, Value};

use crate::dom::*;

#[derive(Debug)]
pub enum MapperError {
    MissingField(&'static str),
    WrongType(&'static str),
    UnknownBlockType(String),
    UnknownNodeType(String),
    UnknownMarkType(String),
    Json(serde_json::Error),
}

impl std::fmt::Display for MapperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MapperError::MissingField(f_) => write!(f, "missing required field: {f_}"),
            MapperError::WrongType(f_) => write!(f, "field has wrong JSON type: {f_}"),
            MapperError::UnknownBlockType(t) => write!(f, "unknown BlockType: {t}"),
            MapperError::UnknownNodeType(t) => write!(f, "unknown ProseMirror node type: {t}"),
            MapperError::UnknownMarkType(t) => write!(f, "unknown ProseMirror mark type: {t}"),
            MapperError::Json(e) => write!(f, "json error: {e}"),
        }
    }
}
impl std::error::Error for MapperError {}
impl From<serde_json::Error> for MapperError {
    fn from(e: serde_json::Error) -> Self {
        MapperError::Json(e)
    }
}

type Result<T> = std::result::Result<T, MapperError>;

// ---------------------------------------------------------------------------
// Document -> JSON
// ---------------------------------------------------------------------------

pub fn to_json(document: &Document) -> Value {
    Value::Object(
        [
            ("metadata".to_string(), metadata_to_json(&document.metadata)),
            ("pageLayout".to_string(), page_layout_to_json(&document.page_layout)),
            ("styles".to_string(), styles_to_json(&document.styles)),
            ("notes".to_string(), notes_to_json(&document.notes)),
            (
                "doc".to_string(),
                obj([
                    ("type", Value::String("doc".to_string())),
                    (
                        "content",
                        Value::Array(document.pages.iter().map(page_to_json).collect()),
                    ),
                ]),
            ),
        ]
        .into_iter()
        .collect(),
    )
}

fn obj<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn metadata_to_json(m: &DocumentMetadata) -> Value {
    obj([
        ("title", Value::String(m.title.clone())),
        ("author", Value::String(m.author.clone())),
        ("subject", Value::String(m.subject.clone())),
        ("keywords", Value::String(m.keywords.clone())),
        ("description", Value::String(m.description.clone())),
        ("lang", Value::String(m.lang.clone())),
        ("createdAt", Value::String(m.created_at.clone())),
        ("modifiedAt", Value::String(m.modified_at.clone())),
    ])
}

fn page_layout_to_json(l: &PageLayout) -> Value {
    obj([
        ("paperSize", Value::String(l.paper_size.clone())),
        ("width", l.width.into()),
        ("height", l.height.into()),
        ("marginTop", l.margin_top.into()),
        ("marginBottom", l.margin_bottom.into()),
        ("marginLeft", l.margin_left.into()),
        ("marginRight", l.margin_right.into()),
        ("landscape", l.landscape.into()),
        ("columns", l.columns.into()),
        ("columnGap", l.column_gap.into()),
        ("gutter", l.gutter.into()),
        ("facingPages", l.facing_pages.into()),
    ])
}

fn styles_to_json(styles: &HashMap<String, Style>) -> Value {
    let mut map = Map::new();
    for (name, s) in styles {
        map.insert(
            name.clone(),
            obj([
                ("name", Value::String(s.name.clone())),
                ("basedOn", opt_string_to_json(&s.based_on)),
                ("styleType", Value::String(s.style_type.clone())),
                ("linkedStyle", opt_string_to_json(&s.linked_style)),
                ("hidden", s.hidden.into()),
                ("quickStyle", s.quick_style.into()),
                ("bold", opt_bool_to_json(s.bold)),
                ("italic", opt_bool_to_json(s.italic)),
                ("underline", opt_bool_to_json(s.underline)),
                ("fontFace", opt_string_to_json(&s.font_face)),
                ("fontSize", opt_i32_to_json(s.font_size)),
                ("colour", opt_string_to_json(&s.colour)),
                ("alignment", opt_string_to_json(&s.alignment)),
                ("spaceBefore", opt_i32_to_json(s.space_before)),
                ("spaceAfter", opt_i32_to_json(s.space_after)),
                ("lineSpacing", opt_i32_to_json(s.line_spacing)),
                ("indentLeft", opt_i32_to_json(s.indent_left)),
                ("indentRight", opt_i32_to_json(s.indent_right)),
                ("indentFirst", opt_i32_to_json(s.indent_first)),
            ]),
        );
    }
    Value::Object(map)
}

fn notes_to_json(notes: &[Note]) -> Value {
    Value::Array(
        notes
            .iter()
            .map(|n| {
                obj([
                    ("id", Value::String(n.id.clone())),
                    ("kind", Value::String(n.kind.clone())),
                    ("content", runs_to_json(&n.runs)),
                ])
            })
            .collect(),
    )
}

fn page_to_json(p: &Page) -> Value {
    let mut attrs_map = Map::new();
    attrs_map.insert("number".to_string(), p.number.into());
    attrs_map.insert("numberFormat".to_string(), Value::String(p.number_format.clone()));
    attrs_map.insert("numberStart".to_string(), opt_i32_to_json(p.number_start));
    attrs_map.insert(
        "layout".to_string(),
        p.layout.as_ref().map(page_layout_to_json).unwrap_or(Value::Null),
    );
    attrs_map.insert("imagePath".to_string(), opt_string_to_json(&p.image_path));
    attrs_map.insert("imageAlt".to_string(), opt_string_to_json(&p.image_alt));
    attrs_map.insert("lang".to_string(), opt_string_to_json(&p.lang));
    attrs_map.insert("dir".to_string(), opt_string_to_json(&p.direction));

    obj([
        ("type", Value::String("page".to_string())),
        ("attrs", Value::Object(attrs_map)),
        (
            "content",
            Value::Array(vec![
                obj([("type", Value::String("header".to_string())), ("content", blocks_to_json(&p.header))]),
                obj([("type", Value::String("body".to_string())), ("content", blocks_to_json(&p.blocks))]),
                obj([("type", Value::String("footer".to_string())), ("content", blocks_to_json(&p.footer))]),
            ]),
        ),
    ])
}

/// Consecutive `List` blocks with matching `is_ordered` are grouped into one
/// `bullet_list`/`ordered_list` wrapper node holding multiple `list_item`
/// children - see the C# mapper's own comment on `BlocksToJson` for the
/// Phase 16 NVDA finding that motivated this (a bare `list_item` with no
/// `<ul>`/`<ol>` ancestor got no List landmark). Grouping is computed live
/// from adjacency, matching the "no persisted ListId/group field" design.
fn blocks_to_json(blocks: &[Block]) -> Value {
    let mut result = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        if b.block_kind == BlockType::List {
            let ordered = b.is_ordered;
            let list_start = b.list_start;
            let mut items = Vec::new();
            while i < blocks.len() && blocks[i].block_kind == BlockType::List && blocks[i].is_ordered == ordered {
                items.push(block_to_json(&blocks[i]));
                i += 1;
            }
            let mut wrapper = Map::new();
            wrapper.insert(
                "type".to_string(),
                Value::String(if ordered { "ordered_list" } else { "bullet_list" }.to_string()),
            );
            wrapper.insert("content".to_string(), Value::Array(items));
            if ordered {
                wrapper.insert("attrs".to_string(), obj([("start", list_start.into())]));
            }
            result.push(Value::Object(wrapper));
        } else {
            result.push(block_to_json(b));
            i += 1;
        }
    }
    Value::Array(result)
}

fn block_to_json(b: &Block) -> Value {
    let mut attrs = common_block_attrs(b);
    let mut node = Map::new();
    node.insert("type".to_string(), Value::String(block_type_to_node_name(b.block_kind).to_string()));

    match b.block_kind {
        BlockType::Heading => {
            attrs.insert("level".to_string(), b.level.into());
            node.insert("content".to_string(), runs_to_json(&b.runs));
        }
        BlockType::List => {
            attrs.insert("level".to_string(), b.level.into());
            attrs.insert("ordered".to_string(), b.is_ordered.into());
            attrs.insert("listStyle".to_string(), Value::String(b.list_style.clone()));
            attrs.insert("listStart".to_string(), b.list_start.into());
            node.insert("content".to_string(), runs_to_json(&b.runs));
        }
        BlockType::Image => {
            attrs.insert("path".to_string(), opt_string_to_json(&b.image_path));
            attrs.insert("alt".to_string(), opt_string_to_json(&b.image_alt));
            attrs.insert("width".to_string(), opt_i32_to_json(b.image_width));
            attrs.insert("height".to_string(), opt_i32_to_json(b.image_height));
        }
        BlockType::Table => {
            node.insert(
                "content".to_string(),
                table_rows_to_json(b.table_rows.as_deref().unwrap_or(&[])),
            );
        }
        BlockType::Break => {
            attrs.insert("breakType".to_string(), Value::String(b.break_type.clone()));
        }
        BlockType::Paragraph | BlockType::Code | BlockType::Quote => {
            node.insert("content".to_string(), runs_to_json(&b.runs));
        }
    }

    node.insert("attrs".to_string(), Value::Object(attrs));
    Value::Object(node)
}

fn common_block_attrs(b: &Block) -> Map<String, Value> {
    [
        ("style".to_string(), Value::String(b.style.clone())),
        ("alignment".to_string(), Value::String(b.alignment.clone())),
        ("indentLeft".to_string(), b.indent_left.into()),
        ("indentRight".to_string(), b.indent_right.into()),
        ("indentFirst".to_string(), b.indent_first.into()),
        ("spaceBefore".to_string(), b.space_before.into()),
        ("spaceAfter".to_string(), b.space_after.into()),
        ("lineSpacing".to_string(), b.line_spacing.into()),
        ("lang".to_string(), opt_string_to_json(&b.lang)),
        ("dir".to_string(), opt_string_to_json(&b.direction)),
    ]
    .into_iter()
    .collect()
}

fn block_type_to_node_name(t: BlockType) -> &'static str {
    match t {
        BlockType::Paragraph => "paragraph",
        BlockType::Heading => "heading",
        BlockType::List => "list_item",
        BlockType::Code => "code_block",
        BlockType::Quote => "blockquote",
        BlockType::Image => "image",
        BlockType::Table => "table",
        BlockType::Break => "page_break",
    }
}

fn node_name_to_block_type(name: &str) -> Result<BlockType> {
    Ok(match name {
        "paragraph" => BlockType::Paragraph,
        "heading" => BlockType::Heading,
        "list_item" => BlockType::List,
        "code_block" => BlockType::Code,
        "blockquote" => BlockType::Quote,
        "image" => BlockType::Image,
        "table" => BlockType::Table,
        "page_break" => BlockType::Break,
        other => return Err(MapperError::UnknownNodeType(other.to_string())),
    })
}

fn table_rows_to_json(rows: &[Vec<Vec<Block>>]) -> Value {
    Value::Array(
        rows.iter()
            .map(|row| {
                obj([
                    ("type", Value::String("table_row".to_string())),
                    (
                        "content",
                        Value::Array(
                            row.iter()
                                .map(|cell| {
                                    obj([
                                        ("type", Value::String("table_cell".to_string())),
                                        ("content", blocks_to_json(cell)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect(),
    )
}

fn runs_to_json(runs: &[Run]) -> Value {
    Value::Array(
        runs.iter()
            .filter(|r| !r.text.is_empty())
            .map(|r| {
                obj([
                    ("type", Value::String("text".to_string())),
                    ("text", Value::String(r.text.clone())),
                    ("marks", run_marks_to_json(r)),
                ])
            })
            .collect(),
    )
}

fn run_marks_to_json(r: &Run) -> Value {
    let mut marks = Vec::new();
    let mut add = |mark_type: &str, attrs: Option<Value>| {
        let mut m = Map::new();
        m.insert("type".to_string(), Value::String(mark_type.to_string()));
        if let Some(a) = attrs {
            m.insert("attrs".to_string(), a);
        }
        marks.push(Value::Object(m));
    };

    if r.bold {
        add("bold", None);
    }
    if r.italic {
        add("italic", None);
    }
    if r.underline {
        add("underline", None);
    }
    if r.strikethrough {
        add("strike", None);
    }
    if r.superscript {
        add("superscript", None);
    }
    if r.subscript {
        add("subscript", None);
    }
    if r.font_face.is_some() || r.font_size.is_some() {
        add(
            "font",
            Some(obj([("face", opt_string_to_json(&r.font_face)), ("size", opt_i32_to_json(r.font_size))])),
        );
    }
    if let Some(v) = &r.colour {
        add("color", Some(obj([("value", Value::String(v.clone()))])));
    }
    if let Some(v) = &r.highlight {
        add("highlight", Some(obj([("value", Value::String(v.clone()))])));
    }
    if let Some(v) = &r.char_style {
        add("named_style", Some(obj([("name", Value::String(v.clone()))])));
    }
    if let Some(v) = &r.note_ref {
        add("note_ref", Some(obj([("noteId", Value::String(v.clone()))])));
    }
    if r.lang.is_some() || r.direction.is_some() {
        add("locale", Some(obj([("lang", opt_string_to_json(&r.lang)), ("dir", opt_string_to_json(&r.direction))])));
    }
    if let Some(tag) = &r.ssml_tag {
        let empty = HashMap::new();
        let attrs_json = serde_json::to_string(r.ssml_attrs.as_ref().unwrap_or(&empty))
            .unwrap_or_else(|_| "{}".to_string());
        add(
            "ssml",
            Some(obj([("tag", Value::String(tag.clone())), ("attrsJson", Value::String(attrs_json))])),
        );
    }

    Value::Array(marks)
}

fn opt_string_to_json(v: &Option<String>) -> Value {
    v.clone().map(Value::String).unwrap_or(Value::Null)
}
fn opt_i32_to_json(v: Option<i32>) -> Value {
    v.map(Value::from).unwrap_or(Value::Null)
}
fn opt_bool_to_json(v: Option<bool>) -> Value {
    v.map(Value::from).unwrap_or(Value::Null)
}

// ---------------------------------------------------------------------------
// JSON -> Document
// ---------------------------------------------------------------------------

pub fn from_json(json: &Value) -> Result<Document> {
    let root = as_obj(json)?;

    let mut document = Document {
        metadata: metadata_from_json(as_obj(field(root, "metadata")?)?)?,
        page_layout: page_layout_from_json(as_obj(field(root, "pageLayout")?)?),
        styles: styles_from_json(as_obj(field(root, "styles")?)?)?,
        notes: notes_from_json(as_arr(field(root, "notes")?)?)?,
        ..Default::default()
    };

    let doc_node = as_obj(field(root, "doc")?)?;
    for page_node in content_array(doc_node) {
        document.pages.push(page_from_json(as_obj(page_node)?)?);
    }

    Ok(document)
}

fn field<'a>(obj: &'a Map<String, Value>, key: &'static str) -> Result<&'a Value> {
    obj.get(key).ok_or(MapperError::MissingField(key))
}
fn as_obj(v: &Value) -> Result<&Map<String, Value>> {
    v.as_object().ok_or(MapperError::WrongType("expected JSON object"))
}
fn as_arr(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().ok_or(MapperError::WrongType("expected JSON array"))
}
fn get_str(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(str::to_string)
}
fn get_str_or(obj: &Map<String, Value>, key: &str, fallback: &str) -> String {
    get_str(obj, key).unwrap_or_else(|| fallback.to_string())
}
fn get_i32(obj: &Map<String, Value>, key: &str) -> Option<i32> {
    obj.get(key).and_then(Value::as_i64).map(|v| v as i32)
}
fn get_i32_or(obj: &Map<String, Value>, key: &str, fallback: i32) -> i32 {
    get_i32(obj, key).unwrap_or(fallback)
}
fn get_bool(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    obj.get(key).and_then(Value::as_bool)
}
fn get_bool_or(obj: &Map<String, Value>, key: &str, fallback: bool) -> bool {
    get_bool(obj, key).unwrap_or(fallback)
}

fn metadata_from_json(m: &Map<String, Value>) -> Result<DocumentMetadata> {
    Ok(DocumentMetadata {
        title: get_str_or(m, "title", ""),
        author: get_str_or(m, "author", ""),
        subject: get_str_or(m, "subject", ""),
        keywords: get_str_or(m, "keywords", ""),
        description: get_str_or(m, "description", ""),
        lang: get_str_or(m, "lang", "en"),
        created_at: get_str(m, "createdAt").ok_or(MapperError::MissingField("createdAt"))?,
        modified_at: get_str(m, "modifiedAt").ok_or(MapperError::MissingField("modifiedAt"))?,
    })
}

fn page_layout_from_json(l: &Map<String, Value>) -> PageLayout {
    PageLayout {
        paper_size: get_str_or(l, "paperSize", "A4"),
        width: get_i32_or(l, "width", 11906),
        height: get_i32_or(l, "height", 16838),
        margin_top: get_i32_or(l, "marginTop", 1440),
        margin_bottom: get_i32_or(l, "marginBottom", 1440),
        margin_left: get_i32_or(l, "marginLeft", 1800),
        margin_right: get_i32_or(l, "marginRight", 1800),
        landscape: get_bool_or(l, "landscape", false),
        columns: get_i32_or(l, "columns", 1),
        column_gap: get_i32_or(l, "columnGap", 720),
        gutter: get_i32_or(l, "gutter", 0),
        facing_pages: get_bool_or(l, "facingPages", false),
    }
}

fn styles_from_json(styles: &Map<String, Value>) -> Result<HashMap<String, Style>> {
    let mut result = HashMap::new();
    for (name, node) in styles {
        let s = as_obj(node)?;
        result.insert(
            name.clone(),
            Style {
                name: get_str_or(s, "name", name),
                based_on: get_str(s, "basedOn"),
                style_type: get_str_or(s, "styleType", "paragraph"),
                linked_style: get_str(s, "linkedStyle"),
                hidden: get_bool_or(s, "hidden", false),
                quick_style: get_bool_or(s, "quickStyle", true),
                bold: get_bool(s, "bold"),
                italic: get_bool(s, "italic"),
                underline: get_bool(s, "underline"),
                font_face: get_str(s, "fontFace"),
                font_size: get_i32(s, "fontSize"),
                colour: get_str(s, "colour"),
                alignment: get_str(s, "alignment"),
                space_before: get_i32(s, "spaceBefore"),
                space_after: get_i32(s, "spaceAfter"),
                line_spacing: get_i32(s, "lineSpacing"),
                indent_left: get_i32(s, "indentLeft"),
                indent_right: get_i32(s, "indentRight"),
                indent_first: get_i32(s, "indentFirst"),
            },
        );
    }
    Ok(result)
}

fn notes_from_json(notes: &[Value]) -> Result<Vec<Note>> {
    notes
        .iter()
        .map(|n| {
            let o = as_obj(n)?;
            Ok(Note {
                id: get_str_or(o, "id", ""),
                kind: get_str_or(o, "kind", "footnote"),
                runs: runs_from_json(content_array(o))?,
            })
        })
        .collect()
}

/// ProseMirror's `Node.toJSON()` omits the `"content"` key entirely for any
/// node with zero children (not scale-specific - the ordinary shape for an
/// empty header/footer/paragraph). Mirrors the C# mapper's own
/// `ContentArray` helper and its Phase 17 fix comment: every call site here
/// must treat a missing key as an empty array, not assume it's present.
fn content_array(node: &Map<String, Value>) -> &[Value] {
    node.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn page_from_json(p: &Map<String, Value>) -> Result<Page> {
    let attrs = as_obj(field(p, "attrs")?)?;
    let content = content_array(p);
    let find = |type_name: &str| -> Result<&Map<String, Value>> {
        content
            .iter()
            .find_map(|n| {
                let o = n.as_object()?;
                (o.get("type")?.as_str()? == type_name).then_some(o)
            })
            .ok_or(MapperError::MissingField("page region (header/body/footer)"))
    };
    let header = find("header")?;
    let body = find("body")?;
    let footer = find("footer")?;

    Ok(Page {
        number: get_i32_or(attrs, "number", 1),
        number_format: get_str_or(attrs, "numberFormat", "arabic"),
        number_start: get_i32(attrs, "numberStart"),
        layout: match attrs.get("layout") {
            Some(Value::Object(lo)) => Some(page_layout_from_json(lo)),
            _ => None,
        },
        image_path: get_str(attrs, "imagePath"),
        image_alt: get_str(attrs, "imageAlt"),
        lang: get_str(attrs, "lang"),
        direction: get_str(attrs, "dir"),
        header: blocks_from_json(content_array(header))?,
        blocks: blocks_from_json(content_array(body))?,
        footer: blocks_from_json(content_array(footer))?,
    })
}

/// Inverse of `blocks_to_json`'s list grouping: `bullet_list`/`ordered_list`
/// wrapper nodes are unwrapped back into a flat run of `List` blocks.
fn blocks_from_json(blocks: &[Value]) -> Result<Vec<Block>> {
    let mut result = Vec::new();
    for node in blocks {
        let obj = as_obj(node)?;
        let type_name = get_str(obj, "type").ok_or(MapperError::MissingField("type"))?;
        if type_name == "bullet_list" || type_name == "ordered_list" {
            for item_node in content_array(obj) {
                result.push(block_from_json(as_obj(item_node)?)?);
            }
        } else {
            result.push(block_from_json(obj)?);
        }
    }
    Ok(result)
}

fn block_from_json(node: &Map<String, Value>) -> Result<Block> {
    let type_name = get_str(node, "type").ok_or(MapperError::MissingField("type"))?;
    let kind = node_name_to_block_type(&type_name)?;
    let attrs = as_obj(field(node, "attrs")?)?;

    let mut block = Block {
        block_kind: kind,
        style: get_str_or(attrs, "style", "Normal"),
        alignment: get_str_or(attrs, "alignment", "left"),
        indent_left: get_i32_or(attrs, "indentLeft", 0),
        indent_right: get_i32_or(attrs, "indentRight", 0),
        indent_first: get_i32_or(attrs, "indentFirst", 0),
        space_before: get_i32_or(attrs, "spaceBefore", 0),
        space_after: get_i32_or(attrs, "spaceAfter", 0),
        line_spacing: get_i32_or(attrs, "lineSpacing", 0),
        lang: get_str(attrs, "lang"),
        direction: get_str(attrs, "dir"),
        level: if matches!(kind, BlockType::Heading | BlockType::List) {
            get_i32_or(attrs, "level", 1)
        } else {
            1
        },
        ..Default::default()
    };

    match kind {
        BlockType::List => {
            block.is_ordered = get_bool_or(attrs, "ordered", false);
            block.list_style = get_str_or(attrs, "listStyle", "bullet");
            block.list_start = get_i32_or(attrs, "listStart", 1);
            block.runs = runs_from_json(content_array(node))?;
        }
        BlockType::Image => {
            block.image_path = get_str(attrs, "path");
            block.image_alt = get_str(attrs, "alt");
            block.image_width = get_i32(attrs, "width");
            block.image_height = get_i32(attrs, "height");
        }
        BlockType::Table => {
            block.table_rows = Some(table_rows_from_json(content_array(node))?);
        }
        BlockType::Break => {
            block.break_type = get_str_or(attrs, "breakType", "page");
        }
        _ => {
            block.runs = runs_from_json(content_array(node))?;
        }
    }

    Ok(block)
}

fn table_rows_from_json(rows: &[Value]) -> Result<Vec<Vec<Vec<Block>>>> {
    rows.iter()
        .map(|row| {
            let row_obj = as_obj(row)?;
            content_array(row_obj)
                .iter()
                .map(|cell| {
                    let cell_obj = as_obj(cell)?;
                    blocks_from_json(content_array(cell_obj))
                })
                .collect()
        })
        .collect()
}

fn runs_from_json(inline: &[Value]) -> Result<Vec<Run>> {
    inline.iter().map(|n| run_from_json(as_obj(n)?)).collect()
}

fn run_from_json(text_node: &Map<String, Value>) -> Result<Run> {
    let mut run = Run {
        text: get_str_or(text_node, "text", ""),
        ..Default::default()
    };
    let marks = text_node.get("marks").and_then(Value::as_array).cloned().unwrap_or_default();

    for mark_node in &marks {
        let mark = as_obj(mark_node)?;
        let mark_type = get_str(mark, "type").ok_or(MapperError::MissingField("type"))?;
        let attrs = mark.get("attrs").and_then(Value::as_object);

        match mark_type.as_str() {
            "bold" => run.bold = true,
            "italic" => run.italic = true,
            "underline" => run.underline = true,
            "strike" => run.strikethrough = true,
            "superscript" => run.superscript = true,
            "subscript" => run.subscript = true,
            "font" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.font_face = get_str(a, "face");
                run.font_size = get_i32(a, "size");
            }
            "color" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.colour = get_str(a, "value");
            }
            "highlight" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.highlight = get_str(a, "value");
            }
            "named_style" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.char_style = get_str(a, "name");
            }
            "note_ref" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.note_ref = get_str(a, "noteId");
            }
            "locale" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.lang = get_str(a, "lang");
                run.direction = get_str(a, "dir");
            }
            "ssml" => {
                let a = attrs.ok_or(MapperError::MissingField("attrs"))?;
                run.ssml_tag = get_str(a, "tag");
                let attrs_json = get_str(a, "attrsJson").unwrap_or_else(|| "{}".to_string());
                run.ssml_attrs = Some(serde_json::from_str(&attrs_json)?);
            }
            other => return Err(MapperError::UnknownMarkType(other.to_string())),
        }
    }

    Ok(run)
}
