//! RTF import: a reader for the RTF that Word, WordPad, LibreOffice and
//! `crate::rtf::export_rtf` write. Keeps headings, named and character styles,
//! character formatting, paragraph indents and spacing, lists, tables (merged cells,
//! header rows), links, bookmarks, comments, footnotes and endnotes, pictures (PNG
//! and JPEG), headers and footers, page breaks, languages, and the title and author.
//!
//! It never recurses: groups are a stack of states, so a hostile file cannot overflow.
//! Groups it does not know (`{\*\...}`) are skipped, as RTF says a reader should.

use std::collections::HashMap;

use crate::dom::{Block, BlockType, CellProps, DocComment, Document, DocumentMetadata, Note, Page, Run};

/// Character formatting in force; a group keeps its parent's and gives it back.
#[derive(Clone, Default)]
struct Chr {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    sup: bool,
    sub: bool,
    hidden: bool,
    font: Option<i32>,
    size: Option<i32>,
    colour: usize,
    background: usize,
    lang: Option<String>,
    style: Option<i32>,
    link: Option<String>,
}

#[derive(Clone, Default)]
struct Par {
    align: &'static str,
    indent_left: i32,
    indent_right: i32,
    indent_first: i32,
    space_before: i32,
    space_after: i32,
    line: i32,
    style: i32,
    in_table: bool,
    level: i32,
    in_list: bool,
    outline: Option<i32>,
    rtl: bool,
}

/// Where the text of a group goes.
#[derive(Clone, Copy, PartialEq, Default)]
enum Dest {
    #[default]
    Body,
    Skip,
    Fonts,
    Colours,
    Styles,
    Info,
    Picture,
    /// Collected into the group's `capture` text and used when the group ends.
    Capture,
}

/// What ends with a group.
#[derive(Clone, Default, PartialEq)]
enum Closer {
    #[default]
    None,
    Footnote,
    Header(u8),
    Annotation,
    Title,
    Author,
    FieldInstruction,
    BookmarkStart,
    BookmarkEnd,
    CommentStart,
    CommentEnd,
    CommentRef,
    CommentAuthor,
    CommentDate,
    ListMarker,
    ListInfo,
    TableTitle,
    TableDescription,
    Math,
    Language,
    PictureName,
    PictureValue,
    Picture,
    StyleEntry,
}

#[derive(Clone, Default)]
struct State {
    chr: Chr,
    par: Par,
    dest: Dest,
    closer: Closer,
    uc: usize,
}

#[derive(Default, Clone)]
struct StyleDef {
    name: String,
    font: Option<i32>,
    size: Option<i32>,
    bold: bool,
    italic: bool,
    colour: usize,
}

#[derive(Default, Clone)]
struct CellDef {
    right: i32,
    merge_first: bool,
    merged: bool,
    down_first: bool,
    down: bool,
    valign: &'static str,
    shade: usize,
}

#[derive(Default)]
struct Table {
    rows: Vec<Vec<Vec<Block>>>,
    props: Vec<Vec<CellProps>>,
    /// The cells of the row being read, and the blocks of the cell being read.
    cells: Vec<Vec<Block>>,
    cell: Vec<Block>,
    defs: Vec<CellDef>,
    header: bool,
    header_rows: i32,
    align: Option<String>,
    /// Some cell has a border (a table with none is a table with no borders).
    has_borders: bool,
    widths: Vec<i32>,
    /// By column: the (row, cell) a vertical merge started in.
    down_from: HashMap<usize, (usize, usize)>,
}

/// One stream of paragraphs: the body, or a footnote, header or comment.
#[derive(Default)]
struct Flow {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    table: Option<Table>,
    marker: Option<String>,
    list_info: Option<(String, i32, i32)>,
    /// Said before the table they belong to (`\smtabletitle`, `\smtabledesc`).
    table_title: Option<String>,
    table_description: Option<String>,
    table_first_column: bool,
    /// The last thing added was a picture: its own `\par` is not an empty line.
    after_picture: bool,
}

#[derive(Default)]
struct PictureData {
    kind: Option<&'static str>,
    hex: Vec<u8>,
    binary: Vec<u8>,
    width: i32,
    height: i32,
    alt: String,
    name: String,
}

struct Reader {
    stack: Vec<State>,
    state: State,
    flows: Vec<Flow>,
    pages: Vec<Vec<Block>>,
    /// Text bytes not yet decoded (multi-byte code pages need them together).
    bytes: Vec<u8>,
    /// Characters of a `\u` fallback still to pass over.
    skip: usize,
    high_surrogate: Option<u16>,
    code_page: u32,
    default_font: i32,
    default_lang: Option<String>,
    fonts: HashMap<i32, (String, u32)>,
    font_id: i32,
    font_charset: u32,
    font_name: String,
    colours: Vec<Option<String>>,
    rgb: (u8, u8, u8, bool),
    styles: HashMap<i32, StyleDef>,
    char_styles: HashMap<i32, StyleDef>,
    style_id: (i32, bool),
    style_name: String,
    capture: String,
    picture: PictureData,
    field_link: Option<String>,
    bookmark: Option<String>,
    comment: Option<String>,
    comment_ref: String,
    comment_author: String,
    comment_date: String,
    math: Option<String>,
    note_kind: &'static str,
    note_count: usize,
    doc: Document,
}

fn lang_of_lcid(lcid: i32) -> Option<String> {
    if lcid <= 0 || lcid == 0x0400 || lcid == 0x007F {
        return None;
    }
    crate::lang_tags::from_lcid(lcid as u32)
}

fn charset_code_page(charset: u32, default: u32) -> u32 {
    match charset {
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => default,
    }
}

/// Whether the bytes look like an RTF file.
pub fn is_rtf(bytes: &[u8]) -> bool {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace() && !matches!(b, 0xEF | 0xBB | 0xBF)).unwrap_or(0);
    bytes[start..].starts_with(b"{\\rtf")
}

pub fn import_rtf(bytes: &[u8], title: &str) -> Document {
    let mut r = Reader {
        stack: Vec::new(),
        state: State { uc: 1, ..Default::default() },
        flows: vec![Flow::default()],
        pages: Vec::new(),
        bytes: Vec::new(),
        skip: 0,
        high_surrogate: None,
        code_page: 1252,
        default_font: 0,
        default_lang: None,
        fonts: HashMap::new(),
        font_id: 0,
        font_charset: 0,
        font_name: String::new(),
        colours: Vec::new(),
        rgb: (0, 0, 0, false),
        styles: HashMap::new(),
        char_styles: HashMap::new(),
        style_id: (0, false),
        style_name: String::new(),
        capture: String::new(),
        picture: PictureData::default(),
        field_link: None,
        bookmark: None,
        comment: None,
        comment_ref: String::new(),
        comment_author: String::new(),
        comment_date: String::new(),
        math: None,
        note_kind: "footnote",
        note_count: 0,
        doc: Document { metadata: DocumentMetadata { title: title.to_string(), ..Default::default() }, ..Default::default() },
    };
    r.parse(bytes);
    r.finish()
}

impl Reader {
    fn parse(&mut self, b: &[u8]) {
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'{' => {
                    self.flush_bytes();
                    self.skip = 0;
                    self.stack.push(self.state.clone());
                    self.state.closer = Closer::None;
                    // Each group in the style sheet is a style; one with no number is Normal (Word).
                    if self.state.dest == Dest::Styles {
                        self.state.closer = Closer::StyleEntry;
                        self.style_id = (0, false);
                        self.style_name.clear();
                        self.state.chr = Chr::default();
                    }
                    i += 1;
                }
                b'}' => {
                    self.flush_bytes();
                    self.skip = 0;
                    self.close_group();
                    i += 1;
                }
                b'\\' => i = self.control(b, i + 1),
                b'\r' | b'\n' => i += 1,
                c => {
                    if self.skip > 0 {
                        self.skip -= 1;
                    } else {
                        self.byte(c);
                    }
                    i += 1;
                }
            }
        }
        self.flush_bytes();
        // Groups left open by a cut-off file still say what they held.
        while !self.stack.is_empty() {
            self.close_group();
        }
    }

    fn byte(&mut self, c: u8) {
        match self.state.dest {
            Dest::Skip => {}
            Dest::Picture => {
                if c.is_ascii_hexdigit() {
                    self.picture.hex.push(c);
                }
            }
            _ => self.bytes.push(c),
        }
    }

    /// A control word or symbol starting at `b[i]` (after the backslash).
    fn control(&mut self, b: &[u8], mut i: usize) -> usize {
        let Some(&c) = b.get(i) else { return i };
        if !c.is_ascii_alphabetic() {
            i += 1;
            if c == b'\'' {
                let hex = b.get(i..i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                if self.skip > 0 {
                    self.skip -= 1;
                } else if let Some(v) = hex {
                    if self.state.dest != Dest::Skip && self.state.dest != Dest::Picture {
                        self.bytes.push(v);
                    }
                }
                return (i + 2).min(b.len());
            }
            if self.skip > 0 {
                self.skip -= 1;
                return i;
            }
            match c {
                b'\\' | b'{' | b'}' => self.byte(c),
                b'~' => self.text("\u{00A0}"),
                b'_' => self.text("\u{2011}"),
                b'-' | b'|' | b':' => {}
                b'*' => return self.starred(b, i),
                b'\r' | b'\n' => self.paragraph_end(),
                _ => {}
            }
            return i;
        }
        let (word, param, next) = read_word(b, i);
        if word == "bin" {
            let n = param.unwrap_or(0).max(0) as usize;
            let end = next.saturating_add(n).min(b.len());
            if self.state.dest == Dest::Picture {
                self.picture.binary.extend_from_slice(&b[next..end]);
            }
            return end;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return next;
        }
        self.flush_bytes();
        self.word(word, param);
        next
    }

    /// `{\*\word`: a destination a reader may pass over if it does not know it.
    fn starred(&mut self, b: &[u8], i: usize) -> usize {
        let mut j = i;
        while matches!(b.get(j), Some(b'\r' | b'\n' | b' ')) {
            j += 1;
        }
        if b.get(j) != Some(&b'\\') {
            self.state.dest = Dest::Skip;
            return j;
        }
        let (word, param, next) = read_word(b, j + 1);
        if self.state.dest == Dest::Skip {
            return next;
        }
        const KNOWN: &[&str] = &[
            "shppict", "bkmkstart", "bkmkend", "fldinst", "annotation", "atnauthor", "atndate", "atnref", "atrfstart", "atrfend", "picprop", "smlist", "smmath",
            "smlang", "cs", "smtabletitle", "smtabledesc", "smtablefirstcol",
        ];
        if KNOWN.contains(&word) {
            self.word(word, param);
        } else {
            self.state.dest = Dest::Skip;
        }
        next
    }

    fn capture_into(&mut self, closer: Closer) {
        self.capture.clear();
        self.state.dest = Dest::Capture;
        self.state.closer = closer;
    }

    fn word(&mut self, word: &str, param: Option<i32>) {
        if self.state.dest == Dest::Skip {
            return;
        }
        let n = param.unwrap_or(0);
        let on = param != Some(0);
        match self.state.dest {
            Dest::Fonts => match word {
                "f" => self.font_id = n,
                "fcharset" => self.font_charset = n.max(0) as u32,
                _ => {}
            },
            Dest::Colours => match word {
                "red" => self.rgb = (n.clamp(0, 255) as u8, self.rgb.1, self.rgb.2, true),
                "green" => self.rgb = (self.rgb.0, n.clamp(0, 255) as u8, self.rgb.2, true),
                "blue" => self.rgb = (self.rgb.0, self.rgb.1, n.clamp(0, 255) as u8, true),
                _ => {}
            },
            _ => {}
        }
        match word {
            // ---- the document ----
            "ansicpg" => self.code_page = n.max(0) as u32,
            "mac" => self.code_page = 10000,
            "deff" => self.default_font = n,
            "deflang" => self.default_lang = lang_of_lcid(n),
            "fonttbl" => self.state.dest = Dest::Fonts,
            "colortbl" => self.state.dest = Dest::Colours,
            "stylesheet" => self.state.dest = Dest::Styles,
            "info" => self.state.dest = Dest::Info,
            "title" if self.state.dest == Dest::Info => self.capture_into(Closer::Title),
            "author" if self.state.dest == Dest::Info => self.capture_into(Closer::Author),
            "paperw" => self.doc.page_layout.width = n,
            "paperh" => self.doc.page_layout.height = n,
            "margl" => self.doc.page_layout.margin_left = n,
            "margr" => self.doc.page_layout.margin_right = n,
            "margt" => self.doc.page_layout.margin_top = n,
            "margb" => self.doc.page_layout.margin_bottom = n,
            "landscape" => self.doc.page_layout.landscape = true,
            "headery" => self.doc.header_footer.header_distance = n,
            "footery" => self.doc.header_footer.footer_distance = n,
            "titlepg" => self.doc.header_footer.different_first = true,
            "facingp" => self.doc.header_footer.different_even = true,

            // ---- destinations ----
            "header" | "headerr" => self.open_flow(Closer::Header(0)),
            "footer" | "footerr" => self.open_flow(Closer::Header(1)),
            "headerl" => self.open_flow(Closer::Header(2)),
            "footerl" => self.open_flow(Closer::Header(3)),
            "headerf" => self.open_flow(Closer::Header(4)),
            "footerf" => self.open_flow(Closer::Header(5)),
            "footnote" => {
                self.note_count += 1;
                self.note_kind = "footnote";
                let mut run = self.new_run();
                run.superscript = true;
                run.note_ref = Some(format!("n{}", self.note_count));
                run.text = self.note_count.to_string();
                self.flow().runs.push(run);
                self.open_flow(Closer::Footnote);
                self.state.chr = Chr::default();
                self.state.par = Par::default();
            }
            "ftnalt" => self.note_kind = "endnote",
            "annotation" => {
                self.open_flow(Closer::Annotation);
                self.state.chr = Chr::default();
                self.state.par = Par::default();
            }
            "atnauthor" => self.capture_into(Closer::CommentAuthor),
            "atndate" => self.capture_into(Closer::CommentDate),
            "atnref" => self.capture_into(Closer::CommentRef),
            "atrfstart" => self.capture_into(Closer::CommentStart),
            "atrfend" => self.capture_into(Closer::CommentEnd),
            "bkmkstart" => self.capture_into(Closer::BookmarkStart),
            "bkmkend" => self.capture_into(Closer::BookmarkEnd),
            "field" => self.field_link = None,
            "fldinst" => self.capture_into(Closer::FieldInstruction),
            "fldrslt" => {
                if let Some(link) = self.field_link.take() {
                    self.state.chr.link = Some(link);
                }
            }
            "listtext" | "pntext" => self.capture_into(Closer::ListMarker),
            "smlist" => self.capture_into(Closer::ListInfo),
            "smtablefirstcol" => {
                self.flow().table_first_column = true;
                self.state.dest = Dest::Skip;
            }
            "brdrs" | "brdrdb" | "brdrth" | "brdrdot" | "brdrdash" | "brdrdashsm" | "brdrhair" | "brdrdashd" | "brdrdashdd" | "brdrtriple" | "brdrsh" => {
                self.with_table(|t| t.has_borders = true)
            }
            "smtabletitle" => self.capture_into(Closer::TableTitle),
            "smtabledesc" => self.capture_into(Closer::TableDescription),
            "smmath" => self.capture_into(Closer::Math),
            "smlang" => self.capture_into(Closer::Language),
            "pict" => {
                self.picture = PictureData::default();
                self.state.dest = Dest::Picture;
                self.state.closer = Closer::Picture;
            }
            "pngblip" => self.picture.kind = Some("png"),
            "jpegblip" => self.picture.kind = Some("jpg"),
            "picwgoal" => self.picture.width = n / 15,
            "pichgoal" => self.picture.height = n / 15,
            "picprop" => self.state.dest = Dest::Picture,
            "sn" if self.state.dest == Dest::Picture => self.capture_into(Closer::PictureName),
            "sv" if self.state.dest == Dest::Picture => self.capture_into(Closer::PictureValue),
            "shppict" => {}
            "nonshppict" | "objdata" | "objclass" | "themedata" | "datastore" | "listtable" | "listoverridetable" | "revtbl" | "rsidtbl" | "generator" | "xmlnstbl"
            | "pgdsctbl" | "filetbl" | "private" | "nonesttables" | "tc" | "xe" | "txe" | "rxe" => self.state.dest = Dest::Skip,

            // ---- styles ----
            "s" if self.state.dest == Dest::Styles => {
                self.style_id = (n, false);
                self.state.closer = Closer::StyleEntry;
            }
            "cs" if self.state.dest == Dest::Styles => {
                self.style_id = (n, true);
                self.state.closer = Closer::StyleEntry;
            }
            "s" => self.state.par.style = n,
            "cs" => self.state.chr.style = Some(n),
            "outlinelevel" => self.state.par.outline = (0..6).contains(&n).then_some(n),

            // ---- paragraphs ----
            "par" => self.paragraph_end(),
            "sect" => self.paragraph_end_if_text(),
            "page" => self.page_break(),
            "pagebb" => {
                if self.flows.len() == 1 && !self.flows[0].blocks.is_empty() {
                    self.page_break();
                }
            }
            "pard" => self.state.par = Par::default(),
            "ql" => self.state.par.align = "left",
            "qr" => self.state.par.align = "right",
            "qc" => self.state.par.align = "center",
            "qj" => self.state.par.align = "justify",
            "li" | "lin" => self.state.par.indent_left = n,
            "ri" | "rin" => self.state.par.indent_right = n,
            "fi" => self.state.par.indent_first = n,
            "sb" => self.state.par.space_before = n,
            "sa" => self.state.par.space_after = n,
            // Only the "multiple of a line" kind: a fixed height has no place in the document.
            "sl" => self.state.par.line = n,
            "slmult" if n == 0 => self.state.par.line = 0,
            "intbl" => self.state.par.in_table = true,
            "rtlpar" => self.state.par.rtl = true,
            "ltrpar" => self.state.par.rtl = false,
            "ls" => self.state.par.in_list = true,
            "ilvl" => self.state.par.level = n.clamp(0, 8),

            // ---- characters ----
            "plain" => {
                let link = self.state.chr.link.take();
                self.state.chr = Chr { link, ..Default::default() };
            }
            "b" => self.state.chr.bold = on,
            "i" => self.state.chr.italic = on,
            "ul" | "uld" | "uldb" | "ulw" | "ulwave" | "ulth" => self.state.chr.underline = on,
            "ulnone" => self.state.chr.underline = false,
            "strike" | "striked" => self.state.chr.strike = on,
            "super" => {
                self.state.chr.sup = on;
                self.state.chr.sub = false;
            }
            "sub" => {
                self.state.chr.sub = on;
                self.state.chr.sup = false;
            }
            "nosupersub" => {
                self.state.chr.sup = false;
                self.state.chr.sub = false;
            }
            "v" => self.state.chr.hidden = on,
            "deleted" => self.state.chr.hidden = on,
            "f" if self.state.dest != Dest::Fonts => self.state.chr.font = Some(n),
            "fs" => self.state.chr.size = (n > 0).then_some(n),
            "cf" => self.state.chr.colour = n.max(0) as usize,
            "highlight" | "chcbpat" | "cb" => self.state.chr.background = n.max(0) as usize,
            "lang" => self.state.chr.lang = lang_of_lcid(n),

            // ---- tables ----
            "trowd" => {
                let t = self.flow().table.get_or_insert_with(Table::default);
                t.defs.clear();
                t.header = false;
            }
            "trhdr" => self.with_table(|t| t.header = true),
            "trqc" => self.with_table(|t| t.align = Some("center".into())),
            "trqr" => self.with_table(|t| t.align = Some("right".into())),
            "clmgf" => self.with_next_cell(|c| c.merge_first = true),
            "clmrg" => self.with_next_cell(|c| c.merged = true),
            "clvmgf" => self.with_next_cell(|c| c.down_first = true),
            "clvmrg" => self.with_next_cell(|c| c.down = true),
            "clvertalc" => self.with_next_cell(|c| c.valign = "middle"),
            "clvertalb" => self.with_next_cell(|c| c.valign = "bottom"),
            "clcbpat" => self.with_next_cell(|c| c.shade = n.max(0) as usize),
            "cellx" => self.with_table(|t| {
                // The last definition is the one still being filled.
                if t.defs.last().is_none_or(|d| d.right != i32::MIN) {
                    t.defs.push(CellDef::default());
                    t.defs.last_mut().unwrap().right = n;
                } else {
                    t.defs.last_mut().unwrap().right = n;
                }
            }),
            "cell" => self.cell_end(),
            "row" => self.row_end(),
            "nestcell" => self.text("\t"),
            "nestrow" => self.paragraph_end(),

            // ---- special characters ----
            "uc" => self.state.uc = n.max(0) as usize,
            "u" => {
                let unit = n as u32 as u16; // negative numbers are the high half of the range
                self.unit(unit);
                self.skip = self.state.uc;
            }
            "line" => self.text("\n"),
            "tab" => self.text("\t"),
            "emdash" => self.text("\u{2014}"),
            "endash" => self.text("\u{2013}"),
            "emspace" => self.text("\u{2003}"),
            "enspace" => self.text("\u{2002}"),
            "qmspace" => self.text("\u{2005}"),
            "bullet" => self.text("\u{2022}"),
            "lquote" => self.text("\u{2018}"),
            "rquote" => self.text("\u{2019}"),
            "ldblquote" => self.text("\u{201C}"),
            "rdblquote" => self.text("\u{201D}"),
            "zwj" => self.text("\u{200D}"),
            "zwnj" => self.text("\u{200C}"),
            _ => {}
        }
    }

    fn with_table(&mut self, f: impl FnOnce(&mut Table)) {
        if let Some(t) = self.flow().table.as_mut() {
            f(t);
        }
    }

    /// Cell flags come before the `\cellx` that ends the cell's definition.
    fn with_next_cell(&mut self, f: impl FnOnce(&mut CellDef)) {
        self.with_table(|t| {
            if t.defs.last().is_none_or(|d| d.right != i32::MIN) {
                t.defs.push(CellDef { right: i32::MIN, ..Default::default() });
            }
            f(t.defs.last_mut().unwrap());
        });
    }

    fn flow(&mut self) -> &mut Flow {
        self.flows.last_mut().expect("there is always the body")
    }

    fn open_flow(&mut self, closer: Closer) {
        self.state.closer = closer;
        self.state.dest = Dest::Body;
        self.flows.push(Flow::default());
    }

    fn close_flow(&mut self) -> Vec<Block> {
        self.paragraph_end_if_text();
        self.end_table();
        let mut flow = if self.flows.len() > 1 { self.flows.pop().unwrap() } else { Flow::default() };
        while flow.blocks.last().is_some_and(is_empty_paragraph) {
            flow.blocks.pop();
        }
        flow.blocks
    }

    fn close_group(&mut self) {
        let closer = std::mem::take(&mut self.state.closer);
        match closer {
            Closer::None => {}
            Closer::Header(which) => {
                let blocks = self.close_flow();
                let hf = &mut self.doc.header_footer;
                let slot = match which {
                    0 => &mut hf.header,
                    1 => &mut hf.footer,
                    2 => &mut hf.even_header,
                    3 => &mut hf.even_footer,
                    4 => &mut hf.first_header,
                    _ => &mut hf.first_footer,
                };
                *slot = blocks;
            }
            Closer::Footnote => {
                let blocks = self.close_flow();
                let mut runs: Vec<Run> = Vec::new();
                for (i, b) in blocks.into_iter().enumerate() {
                    if i > 0 {
                        runs.push(Run { text: "\n".into(), ..Default::default() });
                    }
                    runs.extend(b.runs);
                }
                // The space after the note's own number.
                if let Some(first) = runs.first_mut() {
                    first.text = first.text.trim_start().to_string();
                }
                runs.retain(|r| !r.text.is_empty());
                self.doc.notes.push(Note { id: format!("n{}", self.note_count), kind: self.note_kind.to_string(), runs });
            }
            Closer::Annotation => {
                let blocks = self.close_flow();
                let text = blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n");
                let n = if self.comment_ref.is_empty() { (self.doc.comments.len() + 1).to_string() } else { std::mem::take(&mut self.comment_ref) };
                self.doc.comments.push(DocComment {
                    id: format!("c{n}"),
                    author: std::mem::take(&mut self.comment_author),
                    date: std::mem::take(&mut self.comment_date),
                    text,
                    resolved: false,
                });
            }
            Closer::Picture => self.picture_end(),
            Closer::StyleEntry => self.style_end(),
            other => {
                let text = std::mem::take(&mut self.capture);
                let text = text.trim();
                match other {
                    Closer::Title if !text.is_empty() => self.doc.metadata.title = text.to_string(),
                    Closer::Author => self.doc.metadata.author = text.to_string(),
                    Closer::FieldInstruction => self.field_link = field_link(text),
                    Closer::BookmarkStart if !text.starts_with('_') && !text.is_empty() => self.bookmark = Some(text.to_string()),
                    Closer::BookmarkEnd if self.bookmark.as_deref() == Some(text) => self.bookmark = None,
                    Closer::CommentStart => self.comment = Some(format!("c{text}")),
                    Closer::CommentEnd => self.comment = None,
                    Closer::CommentRef => self.comment_ref = text.to_string(),
                    Closer::CommentAuthor => self.comment_author = text.to_string(),
                    Closer::CommentDate => self.comment_date = text.parse::<i64>().ok().map(date_of_dttm).unwrap_or_default(),
                    Closer::ListMarker => self.flow().marker = Some(text.to_string()),
                    Closer::TableTitle => self.flow().table_title = Some(text.to_string()).filter(|t| !t.is_empty()),
                    Closer::TableDescription => self.flow().table_description = Some(text.to_string()).filter(|t| !t.is_empty()),
                    Closer::ListInfo => {
                        let mut parts = text.split_whitespace();
                        if let (Some(style), Some(level), Some(start)) = (parts.next(), parts.next(), parts.next()) {
                            self.flow().list_info = Some((style.to_string(), level.parse().unwrap_or(1), start.parse().unwrap_or(1)));
                        }
                    }
                    Closer::Math if text.starts_with("<math") => self.math = Some(text.to_string()),
                    Closer::Language => {
                        // For the group this one is in.
                        if let Some(parent) = self.stack.last_mut() {
                            parent.chr.lang = Some(text.to_string()).filter(|t| !t.is_empty());
                        }
                    }
                    Closer::PictureName => self.picture.name = text.to_string(),
                    Closer::PictureValue => {
                        if self.picture.name == "wzDescription" {
                            self.picture.alt = text.to_string();
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(parent) = self.stack.pop() {
            self.state = parent;
        }
    }

    fn style_end(&mut self) {
        let name = std::mem::take(&mut self.style_name);
        let name = name.trim().trim_end_matches(';').trim().to_string();
        if name.is_empty() || self.state.dest != Dest::Styles {
            return;
        }
        let c = &self.state.chr;
        let def = StyleDef { name, font: c.font, size: c.size, bold: c.bold, italic: c.italic, colour: c.colour };
        if self.style_id.1 {
            self.char_styles.insert(self.style_id.0, def);
        } else {
            self.styles.insert(self.style_id.0, def);
        }
    }

    /// One UTF-16 unit from `\u`.
    fn unit(&mut self, unit: u16) {
        if (0xD800..0xDC00).contains(&unit) {
            self.high_surrogate = Some(unit);
            return;
        }
        let s = match self.high_surrogate.take() {
            Some(high) if (0xDC00..0xE000).contains(&unit) => String::from_utf16_lossy(&[high, unit]),
            _ => String::from_utf16_lossy(&[unit]),
        };
        self.text(&s);
    }

    fn flush_bytes(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let charset = if self.state.dest == Dest::Fonts {
            self.font_charset
        } else {
            let id = self.state.chr.font.unwrap_or(self.default_font);
            self.fonts.get(&id).map_or(0, |f| f.1)
        };
        let page = charset_code_page(charset, self.code_page);
        let (text, _) = crate::text_encoding::for_code_page(page).decode_without_bom_handling(&bytes);
        let text = text.into_owned();
        self.text(&text);
    }

    fn new_run(&self) -> Run {
        let chr = &self.state.chr;
        let style = self.styles.get(&self.state.par.style);
        // What a style does not say, it has from Normal.
        let normal = self.styles.get(&0);
        let style_font = style.and_then(|s| s.font).or_else(|| normal.and_then(|s| s.font)).unwrap_or(self.default_font);
        let font_face = chr.font.filter(|f| *f != style_font).and_then(|f| self.fonts.get(&f)).map(|f| f.0.clone());
        let font_face = font_face.filter(|name| self.fonts.get(&style_font).is_none_or(|s| s.0 != *name));
        let size = chr.size.filter(|s| *s != style.and_then(|d| d.size).or_else(|| normal.and_then(|d| d.size)).unwrap_or(24));
        let colour = (chr.colour != style.map_or(0, |s| s.colour))
            .then(|| self.colour_at(chr.colour))
            .flatten()
            .filter(|c| c != "#000000");
        let linked = chr.link.is_some();
        const BUILT_IN: &[&str] = &["hyperlink", "followedhyperlink", "default paragraph font", "footnote reference", "endnote reference", "annotation reference"];
        let char_style = chr.style.and_then(|n| self.char_styles.get(&n)).map(|s| s.name.clone()).filter(|n| !n.is_empty() && !BUILT_IN.contains(&n.to_lowercase().as_str()));
        Run {
            bold: chr.bold && !style.is_some_and(|s| s.bold),
            italic: chr.italic && !style.is_some_and(|s| s.italic),
            underline: chr.underline && !linked,
            strikethrough: chr.strike,
            superscript: chr.sup,
            subscript: chr.sub,
            font_face,
            font_size: size,
            // A link's blue is how links look, not formatting of its own.
            colour: colour.filter(|c| !(linked && c == "#0563C1")),
            highlight: self.colour_at(chr.background),
            lang: chr.lang.clone(),
            link: chr.link.clone(),
            bookmark: self.bookmark.clone(),
            comment_id: self.comment.clone(),
            char_style,
            ..Default::default()
        }
    }

    fn colour_at(&self, index: usize) -> Option<String> {
        self.colours.get(index).cloned().flatten()
    }

    /// Decoded text, for whatever the current group is.
    fn text(&mut self, s: &str) {
        match self.state.dest {
            Dest::Skip | Dest::Picture | Dest::Info => {}
            Dest::Capture => self.capture.push_str(s),
            Dest::Fonts => {
                for c in s.chars() {
                    if c == ';' {
                        let name = std::mem::take(&mut self.font_name).trim().to_string();
                        self.fonts.insert(self.font_id, (name, self.font_charset));
                        self.font_charset = 0;
                    } else {
                        self.font_name.push(c);
                    }
                }
            }
            Dest::Colours => {
                for c in s.chars() {
                    if c == ';' {
                        let (r, g, b, set) = std::mem::take(&mut self.rgb);
                        self.colours.push(set.then(|| format!("#{r:02X}{g:02X}{b:02X}")));
                    }
                }
            }
            Dest::Styles => self.style_name.push_str(s),
            Dest::Body => {
                if self.state.chr.hidden || s.is_empty() {
                    return;
                }
                let mut run = self.new_run();
                run.math = self.math.take();
                let flow = self.flow();
                flow.after_picture = false;
                if run.math.is_none() {
                    if let Some(last) = flow.runs.last_mut().filter(|l| l.math.is_none() && l.note_ref.is_none()) {
                        let held = std::mem::take(&mut last.text);
                        let same = *last == run;
                        last.text = held;
                        if same {
                            last.text.push_str(s);
                            return;
                        }
                    }
                }
                run.text = s.to_string();
                flow.runs.push(run);
            }
        }
    }

    fn paragraph_end_if_text(&mut self) {
        if !self.flow().runs.is_empty() || self.flow().marker.is_some() {
            self.paragraph_end();
        }
    }

    /// The paragraph that ends here, from the runs gathered and the properties in force.
    fn take_paragraph(&mut self) -> Block {
        let p = self.state.par.clone();
        let style_name = self.styles.get(&p.style).map(|s| s.name.clone()).unwrap_or_default();
        let lower = style_name.to_lowercase();
        let flow = self.flow();
        let mut runs = std::mem::take(&mut flow.runs);
        let marker = flow.marker.take();
        let list_info = flow.list_info.take();
        let mut block = Block {
            block_kind: BlockType::Paragraph,
            alignment: if p.align.is_empty() { "left".into() } else { p.align.into() },
            indent_left: p.indent_left,
            indent_right: p.indent_right,
            indent_first: p.indent_first,
            space_before: p.space_before,
            space_after: p.space_after,
            line_spacing: p.line.max(0),
            direction: p.rtl.then(|| "rtl".to_string()),
            ..Default::default()
        };
        let heading = lower.strip_prefix("heading ").and_then(|n| n.trim().parse::<i32>().ok()).or_else(|| p.outline.map(|l| l + 1));
        if let Some(info) = list_info {
            strip_marker(&mut runs);
            block.block_kind = BlockType::List;
            block.is_ordered = info.0 != "bullet";
            block.list_style = info.0;
            block.level = info.1.clamp(1, 9);
            block.list_start = info.2;
            (block.indent_left, block.indent_first) = (0, 0);
        } else if let Some(level) = heading.filter(|l| (1..=6).contains(l)) {
            block.block_kind = BlockType::Heading;
            block.level = level;
        } else if marker.is_some() || p.in_list {
            let (style, number) = list_style_of(marker.as_deref().unwrap_or(""));
            block.block_kind = BlockType::List;
            block.is_ordered = style != "bullet";
            block.list_style = style.to_string();
            block.level = p.level + 1;
            block.list_start = number;
            (block.indent_left, block.indent_first) = (0, 0);
        } else if matches!(lower.as_str(), "quote" | "intense quote" | "block text") {
            block.block_kind = BlockType::Quote;
            if block.indent_left == 720 && block.indent_right == 720 {
                (block.indent_left, block.indent_right) = (0, 0);
            }
        } else if matches!(lower.as_str(), "code" | "html preformatted") {
            block.block_kind = BlockType::Code;
        } else if !style_name.is_empty() && lower != "normal" {
            block.style = style_name;
        }
        // A language every run shares is the paragraph's.
        if let Some(first) = runs.first().map(|r| r.lang.clone()) {
            if runs.iter().all(|r| r.lang == first) {
                block.lang = first;
                runs.iter_mut().for_each(|r| r.lang = None);
            }
        }
        block.runs = runs;
        block
    }

    fn paragraph_end(&mut self) {
        if self.state.dest != Dest::Body {
            return;
        }
        if self.flow().after_picture && self.flow().runs.is_empty() {
            self.flow().after_picture = false;
            return;
        }
        let in_table = self.state.par.in_table;
        let block = self.take_paragraph();
        if in_table {
            self.flow().table.get_or_insert_with(Table::default).cell.push(block);
        } else {
            self.end_table();
            self.flow().blocks.push(block);
        }
    }

    fn page_break(&mut self) {
        if self.state.dest != Dest::Body {
            return;
        }
        self.paragraph_end_if_text();
        self.end_table();
        if self.flows.len() == 1 {
            let blocks = std::mem::take(&mut self.flows[0].blocks);
            self.pages.push(blocks);
        }
    }

    fn cell_end(&mut self) {
        let has_text = !self.flow().runs.is_empty() || self.flow().marker.is_some();
        let block = (has_text || self.flow().table.as_ref().is_none_or(|t| t.cell.is_empty())).then(|| self.take_paragraph());
        let t = self.flow().table.get_or_insert_with(Table::default);
        t.cell.extend(block);
        let cell = std::mem::take(&mut t.cell);
        t.cells.push(cell);
        self.flow().after_picture = false;
    }

    fn row_end(&mut self) {
        let Some(table) = self.flows.last().and_then(|f| f.table.as_ref()) else { return };
        let shades: Vec<Option<String>> = table.defs.iter().map(|d| self.colour_at_ref(d.shade)).collect();
        let t = self.flow().table.as_mut().unwrap();
        let cells = std::mem::take(&mut t.cells);
        if cells.is_empty() {
            return;
        }
        let defs: Vec<CellDef> = t.defs.iter().filter(|d| d.right != i32::MIN).cloned().collect();
        if t.widths.len() < defs.len() {
            let mut left = 0;
            t.widths = defs.iter().map(|d| {
                let w = d.right - left;
                left = d.right;
                w.max(0)
            }).collect();
        }
        let row_index = t.rows.len();
        let mut row: Vec<Vec<Block>> = Vec::new();
        let mut props: Vec<CellProps> = Vec::new();
        for (column, cell) in cells.into_iter().enumerate() {
            let def = defs.get(column).cloned().unwrap_or_default();
            if def.merged && !row.is_empty() {
                // Part of the cell before it.
                props.last_mut().unwrap().col_span += 1;
                continue;
            }
            if def.down {
                if let Some(&(r, c)) = t.down_from.get(&column) {
                    t.props[r][c].row_span += 1;
                    continue;
                }
            }
            if def.down_first {
                t.down_from.insert(column, (row_index, row.len()));
            } else {
                t.down_from.remove(&column);
            }
            props.push(CellProps { col_span: 1, row_span: 1, valign: def.valign.to_string(), shade: shades.get(column).cloned().flatten().map(|c| c.trim_start_matches('#').to_ascii_uppercase()).unwrap_or_default() });
            row.push(cell);
        }
        if t.header && t.header_rows == row_index as i32 {
            t.header_rows += 1;
        }
        t.rows.push(row);
        t.props.push(props);
    }

    fn colour_at_ref(&self, index: usize) -> Option<String> {
        (index > 0).then(|| self.colour_at(index)).flatten()
    }

    fn end_table(&mut self) {
        let Some(mut t) = self.flow().table.take() else { return };
        // A row the file never closed.
        if !t.cell.is_empty() {
            let cell = std::mem::take(&mut t.cell);
            t.cells.push(cell);
        }
        if !t.cells.is_empty() {
            let cells = std::mem::take(&mut t.cells);
            t.props.push(cells.iter().map(|_| CellProps::default()).collect());
            t.rows.push(cells);
        }
        if t.rows.is_empty() {
            return;
        }
        // 1800 twips a column is what is written for "no set width".
        let widths = (!t.widths.is_empty() && t.widths.iter().any(|w| *w != 1800)).then(|| t.widths.iter().map(|w| if *w == 1800 { 0 } else { *w }).collect::<Vec<i32>>());
        let plain = t.props.iter().flatten().all(CellProps::is_plain);
        let (title, description) = (self.flow().table_title.take(), self.flow().table_description.take());
        let first_column = std::mem::take(&mut self.flow().table_first_column);
        self.flow().blocks.push(Block {
            table_title: title,
            table_description: description,
            table_first_column_header: first_column,
            table_no_borders: !t.has_borders,
            block_kind: BlockType::Table,
            table_rows: Some(t.rows),
            table_header_rows: t.header_rows,
            table_cells: (!plain).then_some(t.props),
            table_col_widths: widths,
            table_align: t.align,
            ..Default::default()
        });
    }

    fn picture_end(&mut self) {
        let picture = std::mem::take(&mut self.picture);
        // A picture's properties are a group of their own inside it.
        let data = if picture.binary.is_empty() { from_hex(&picture.hex) } else { picture.binary };
        let Some(kind) = picture.kind.filter(|_| !data.is_empty()) else {
            if !picture.alt.is_empty() {
                let alt = format!("[Image: {}]", picture.alt);
                if let Some(parent) = self.stack.last() {
                    self.state = parent.clone();
                }
                self.text(&alt);
            }
            return;
        };
        let key = format!("images/rtf{}.{kind}", self.doc.image_data.len() + 1);
        self.doc.image_data.insert(key.clone(), data);
        let block = Block {
            block_kind: BlockType::Image,
            image_path: Some(key),
            image_alt: Some(picture.alt).filter(|a| !a.is_empty()),
            image_width: (picture.width > 0).then_some(picture.width),
            image_height: (picture.height > 0).then_some(picture.height),
            ..Default::default()
        };
        let in_table = self.state.par.in_table;
        if !self.flow().runs.is_empty() {
            let before = self.take_paragraph();
            if in_table {
                self.flow().table.get_or_insert_with(Table::default).cell.push(before);
            } else {
                self.end_table();
                self.flow().blocks.push(before);
            }
        }
        if in_table {
            self.flow().table.get_or_insert_with(Table::default).cell.push(block);
        } else {
            self.end_table();
            self.flow().blocks.push(block);
        }
        self.flow().after_picture = true;
    }

    fn finish(mut self) -> Document {
        self.state = State { uc: 1, ..Default::default() };
        self.paragraph_end_if_text();
        self.end_table();
        let mut last = std::mem::take(&mut self.flows[0].blocks);
        while last.last().is_some_and(is_empty_paragraph) {
            last.pop();
        }
        self.pages.push(last);
        let mut doc = self.doc;
        // The document's language, and no paragraph repeating it.
        let lang = self.default_lang.or_else(|| self.pages.iter().flatten().find_map(|b| b.lang.clone())).unwrap_or_else(|| "en".to_string());
        for b in self.pages.iter_mut().flatten() {
            drop_language(b, &lang);
        }
        for b in doc.header_footer.header.iter_mut().chain(&mut doc.header_footer.footer) {
            drop_language(b, &lang);
        }
        for note in &mut doc.notes {
            for r in &mut note.runs {
                if r.lang.as_deref() == Some(lang.as_str()) {
                    r.lang = None;
                }
            }
        }
        doc.metadata.lang = lang;
        doc.pages = self.pages.into_iter().enumerate().map(|(i, blocks)| Page { number: i as i32 + 1, blocks, ..Default::default() }).collect();
        doc
    }
}

fn drop_language(b: &mut Block, lang: &str) {
    let primary = |t: &str| t.split('-').next().unwrap_or("").to_ascii_lowercase();
    let same = |l: &Option<String>| l.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(lang) || (!lang.contains('-') && primary(l) == lang && l.len() == lang.len()));
    if same(&b.lang) {
        b.lang = None;
    }
    for r in &mut b.runs {
        if same(&r.lang) {
            r.lang = None;
        }
    }
    for cell in b.table_rows.iter_mut().flatten().flatten() {
        cell.iter_mut().for_each(|c| drop_language(c, lang));
    }
}

fn is_empty_paragraph(b: &Block) -> bool {
    b.block_kind == BlockType::Paragraph && b.runs.is_empty()
}

fn read_word(b: &[u8], mut i: usize) -> (&str, Option<i32>, usize) {
    let start = i;
    while b.get(i).is_some_and(u8::is_ascii_alphabetic) {
        i += 1;
    }
    let word = std::str::from_utf8(&b[start..i]).unwrap_or("");
    let digits = i;
    if b.get(i) == Some(&b'-') {
        i += 1;
    }
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let param = std::str::from_utf8(&b[digits..i]).ok().and_then(|s| s.parse::<i64>().ok()).map(|v| v.clamp(i32::MIN as i64 + 1, i32::MAX as i64) as i32);
    if b.get(i) == Some(&b' ') {
        i += 1;
    }
    (word, param, i)
}

fn from_hex(hex: &[u8]) -> Vec<u8> {
    let value = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    hex.chunks_exact(2).map(|p| value(p[0]) << 4 | value(p[1])).collect()
}

/// The address of a `HYPERLINK` field, if it is one the app may follow.
fn field_link(instruction: &str) -> Option<String> {
    let rest = instruction.trim().strip_prefix("HYPERLINK")?.trim();
    let quoted = |s: &str| -> (String, String) {
        let s = s.trim_start();
        match s.strip_prefix('"') {
            Some(q) => match q.split_once('"') {
                Some((v, after)) => (v.to_string(), after.to_string()),
                None => (q.to_string(), String::new()),
            },
            None => {
                let (v, after) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
                (v.to_string(), after.to_string())
            }
        }
    };
    let (mut address, mut anchor) = (String::new(), String::new());
    let mut rest = rest.to_string();
    while !rest.trim().is_empty() {
        let (token, after) = quoted(&rest);
        rest = after;
        match token.as_str() {
            "\\l" => (anchor, rest) = quoted(&rest),
            "\\o" | "\\t" => rest = quoted(&rest).1,
            t if t.starts_with('\\') => {}
            _ if address.is_empty() => address = token,
            _ => {}
        }
    }
    if !anchor.is_empty() {
        address = format!("{address}#{anchor}");
    }
    crate::safe_markup::safe_href(&address)
}

/// RTF's packed date and time as "YYYY-MM-DDThh:mm:ss".
fn date_of_dttm(v: i64) -> String {
    let v = v as u32;
    if v == 0 {
        return String::new();
    }
    let (minute, hour, day, month, year) = (v & 63, (v >> 6) & 31, (v >> 11) & 31, (v >> 16) & 15, ((v >> 20) & 511) + 1900);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:00")
}

/// The numbering style and number of a list marker a program wrote as text.
fn list_style_of(marker: &str) -> (&'static str, i32) {
    let core: String = marker.trim().trim_end_matches(['.', ')']).trim_start_matches('(').to_string();
    if core.is_empty() {
        return ("bullet", 1);
    }
    if let Ok(n) = core.parse::<i32>() {
        return ("arabic", n);
    }
    // "o" and other single signs without a full stop are bullets.
    if !marker.trim().ends_with(['.', ')']) || !core.chars().all(|c| c.is_ascii_alphabetic()) {
        return ("bullet", 1);
    }
    let upper = core.chars().all(|c| c.is_ascii_uppercase());
    let lower = core.to_ascii_lowercase();
    if lower.chars().all(|c| matches!(c, 'i' | 'v' | 'x')) {
        let value = |c: char| match c {
            'i' => 1,
            'v' => 5,
            _ => 10,
        };
        let chars: Vec<i32> = lower.chars().map(value).collect();
        let n = chars.iter().enumerate().map(|(i, v)| if chars.get(i + 1).is_some_and(|next| next > v) { -v } else { *v }).sum();
        return (if upper { "ucroman" } else { "lcroman" }, n);
    }
    let n = lower.chars().next().map_or(1, |c| c as i32 - 'a' as i32 + 1);
    (if upper { "ucletter" } else { "lcletter" }, n)
}

/// Takes a list item's written marker ("1." and a tab) off its text.
fn strip_marker(runs: &mut Vec<Run>) {
    while !runs.is_empty() {
        if let Some(at) = runs[0].text.find('\t') {
            runs[0].text.drain(..=at);
            if runs[0].text.is_empty() {
                runs.remove(0);
            }
            return;
        }
        runs.remove(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(b: &Block) -> String {
        b.runs.iter().map(|r| r.text.as_str()).collect()
    }

    #[test]
    fn word_style_rtf_keeps_formatting_links_and_lists() {
        let rtf = br#"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fswiss Calibri;}{\f1\froman Georgia;}}
{\colortbl;\red255\green0\blue0;\red5\green99\blue193;}
{\stylesheet{\ql\f0\fs22 Normal;}{\s1\f0\fs32\b heading 1;}{\*\ts11\tsrowd Normal Table;}}
{\info{\title A Report}{\author Ann}}
\pard\s1\f0\fs32\b Title\par
\pard\s0\f0\fs22 Plain \f1\fs28\cf1 red\f0\fs22\cf0  caf\'e9 \u8364? {\field{\*\fldinst{HYPERLINK "https://example.com/"}}{\fldrslt{\ul\cf2 site}}}.\par
\pard{\listtext\f0 1.\tab}\ls1\ilvl0 First\par
\pard{\listtext\f0 2.\tab}\ls1\ilvl0 Second\par
{\*\unknown hidden words}\pard After\par
}"#;
        let d = import_rtf(rtf, "x");
        let b = &d.pages[0].blocks;
        assert_eq!((d.metadata.title.as_str(), d.metadata.author.as_str()), ("A Report", "Ann"));
        assert_eq!((b[0].block_kind, b[0].level), (BlockType::Heading, 1));
        assert!(!b[0].runs[0].bold && b[0].runs[0].font_size.is_none() && b[0].runs[0].font_face.is_none());
        assert_eq!(text(&b[1]), "Plain red caf\u{e9} \u{20ac} site.");
        let red = b[1].runs.iter().find(|r| r.text == "red").unwrap();
        assert_eq!((red.font_face.as_deref(), red.font_size, red.colour.as_deref()), (Some("Georgia"), Some(28), Some("#FF0000")));
        let link = b[1].runs.iter().find(|r| r.text == "site").unwrap();
        assert_eq!(link.link.as_deref(), Some("https://example.com/"));
        assert!(!link.underline && link.colour.is_none());
        assert_eq!((b[2].block_kind, b[2].is_ordered, text(&b[2]).as_str()), (BlockType::List, true, "First"));
        assert_eq!(text(&b[3]), "Second");
        assert_eq!(text(&b[4]), "After");
    }

    #[test]
    fn dangerous_links_and_broken_input_are_harmless() {
        let d = import_rtf(br#"{\rtf1{\field{\*\fldinst{HYPERLINK "file:///c:/x.exe"}}{\fldrslt run}}\par}"#, "x");
        assert!(d.pages[0].blocks[0].runs[0].link.is_none());
        for bad in [&b"{\\rtf1 {{{{"[..], b"{\\rtf1 \\bin999999 x", b"{\\rtf1 }}}}} text", b"{\\rtf1 \\u-1 \\'", b"{\\rtf1\\row\\cell\\cellx5 a\\cell"] {
            let _ = import_rtf(bad, "x");
        }
        let deep = format!("{{\\rtf1 {}x{}}}", "{".repeat(100_000), "}".repeat(100_000));
        assert_eq!(text(&import_rtf(deep.as_bytes(), "x").pages[0].blocks[0]), "x");
    }

    #[test]
    fn code_pages_decode() {
        let d = import_rtf(b"{\\rtf1\\ansi\\ansicpg1251\\deff0{\\fonttbl{\\f0\\fcharset204 Arial;}}\\f0 \\'cf\\'f0\\'e8\\'e2\\'e5\\'f2\\par}", "x");
        assert_eq!(text(&d.pages[0].blocks[0]), "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}");
    }
}
