//! Programmatic exercise of the Qt-backed Editor API.
//!
//! Creates a real Qt window (Qt needs one, even to construct the
//! QTextEdit), drives every Editor method through a scripted set of
//! assertions, and prints a green/red summary. Run headlessly:
//!
//!     cargo run -p scanmaster-qt-host --example editor_exerciser
//!
//! Exits with code 0 on all-pass, 1 if any assertion fails.

use std::cell::RefCell;
use std::ffi::c_void;
use std::process::ExitCode;

use scanmaster_qt_host::{Editor, QtHost};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
    PostQuitMessage, RegisterClassW, TranslateMessage, CW_USEDEFAULT, HCURSOR, HICON, MSG,
    PM_REMOVE, WINDOW_EX_STYLE, WM_QUIT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

struct Report {
    passed: usize,
    failed: usize,
}

impl Report {
    fn new() -> Self { Self { passed: 0, failed: 0 } }

    fn check(&mut self, name: &str, ok: bool, detail: impl FnOnce() -> String) {
        if ok {
            self.passed += 1;
            println!("  \x1b[32m[ok]\x1b[0m {name}");
        } else {
            self.failed += 1;
            println!("  \x1b[31m[fail]\x1b[0m {name}: {}", detail());
        }
    }
}

fn pump(host: &QtHost, ticks: usize) {
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..ticks {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).into() {
                if msg.message == WM_QUIT { break; }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            host.pump_events();
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

fn main() -> ExitCode {
    let host = match QtHost::load_default() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("Failed to load shim: {e}");
            return ExitCode::from(2);
        }
    };

    unsafe {
        let hinstance = GetModuleHandleW(None).expect("hinstance");
        let class = w!("SmqhExerciserHost");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class,
            hCursor: HCURSOR::default(),
            hIcon: HICON::default(),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let host_hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), class, w!("Qt Editor Exerciser"),
            WS_OVERLAPPEDWINDOW,   // don't include WS_VISIBLE - headless
            CW_USEDEFAULT, CW_USEDEFAULT, 800, 600,
            None, None, Some(hinstance.into()), None,
        ).expect("host window");

        let editor = host.create_editor(host_hwnd.0 as *mut c_void, 0, 0, 800, 600)
            .expect("create editor");
        pump(&host, 5);

        let mut report = Report::new();
        println!("=== Qt editor exerciser ===");

        // --- text roundtrip ---
        editor.set_plain_text("hello world").ok();
        pump(&host, 2);
        let got = editor.plain_text();
        report.check("plain_text roundtrip", got == "hello world",
            || format!("expected \"hello world\", got {got:?}"));

        // --- document length ---
        let dlen = editor.document_length();
        report.check("document_length", dlen == 11,
            || format!("expected 11, got {dlen}"));

        // --- selection ---
        editor.set_selection(0, 5);
        pump(&host, 1);
        let (s, e) = editor.selection();
        report.check("set_selection/selection roundtrip", s == 0 && e == 5,
            || format!("expected (0,5), got ({s},{e})"));

        // --- text_range ---
        let range = editor.text_range(0, 5);
        report.check("text_range(0,5)", range == "hello",
            || format!("expected \"hello\", got {range:?}"));

        // --- replace_range ---
        editor.replace_range(6, 11, "there");
        pump(&host, 1);
        let after = editor.plain_text();
        report.check("replace_range", after == "hello there",
            || format!("expected \"hello there\", got {after:?}"));

        // --- insert_at_caret ---
        editor.set_selection(11, 11);
        editor.insert_at_caret("!");
        pump(&host, 1);
        let bang = editor.plain_text();
        report.check("insert_at_caret", bang == "hello there!",
            || format!("expected \"hello there!\", got {bang:?}"));

        // --- undo ---
        // QTextDocument merges nearby edits into one undo step; we
        // only care that undo takes us to SOME earlier state, not
        // the specific label of that state.
        report.check("can_undo before undo", editor.can_undo(), || "false".into());
        let before_undo = editor.plain_text();
        editor.undo();
        pump(&host, 1);
        let undone = editor.plain_text();
        report.check("undo changes text",
            undone != before_undo,
            || format!("undo left text as {undone:?}"));

        // --- redo ---
        editor.redo();
        pump(&host, 1);
        report.check("redo restores post-undo text", editor.plain_text() == before_undo,
            || format!("got {:?}", editor.plain_text()));

        // --- bold ---
        editor.set_selection(0, 5);
        editor.set_bold(true);
        pump(&host, 1);
        let (b, _, _) = editor.bilu_formatting();
        report.check("bilu after set_bold(true)", b == Some(true),
            || format!("expected Some(true), got {b:?}"));

        editor.set_bold(false);
        pump(&host, 1);
        let (b, _, _) = editor.bilu_formatting();
        report.check("bilu after set_bold(false)", b == Some(false),
            || format!("expected Some(false), got {b:?}"));

        // --- italic/underline ---
        editor.set_italic(true);
        editor.set_underline(true);
        pump(&host, 1);
        let (_, i, u) = editor.bilu_formatting();
        report.check("italic + underline both set", i == Some(true) && u == Some(true),
            || format!("i={i:?} u={u:?}"));

        // --- super/sub/strike ---
        editor.set_superscript(true);
        pump(&host, 1);
        let (sup, _, _) = editor.super_sub_strike();
        report.check("superscript on", sup == Some(true),
            || format!("expected Some(true), got {sup:?}"));

        editor.set_subscript(true);
        pump(&host, 1);
        let (_, sub, _) = editor.super_sub_strike();
        report.check("subscript on (supersedes super)", sub == Some(true),
            || format!("got {sub:?}"));

        editor.set_strikethrough(true);
        pump(&host, 1);
        let (_, _, strike) = editor.super_sub_strike();
        report.check("strikethrough on", strike == Some(true),
            || format!("got {strike:?}"));

        // --- font family / size ---
        editor.set_plain_text("Font test").ok();
        pump(&host, 1);
        editor.set_selection(0, 9);
        editor.set_font_family("Arial");
        editor.set_font_size(14.0);
        pump(&host, 1);
        editor.set_selection(0, 0); // move caret into the styled run
        let fam = editor.font_family();
        report.check("set_font_family + font_family", fam == "Arial",
            || format!("expected \"Arial\", got {fam:?}"));
        let sz = editor.font_size();
        report.check("set_font_size + font_size", (sz - 14.0).abs() < 0.01,
            || format!("expected 14.0, got {sz}"));

        // --- alignment ---
        editor.set_alignment("center");
        pump(&host, 1);
        let a = editor.alignment();
        report.check("alignment center", a == "center",
            || format!("expected \"center\", got {a:?}"));

        editor.set_alignment("right");
        pump(&host, 1);
        let a = editor.alignment();
        report.check("alignment right", a == "right",
            || format!("expected \"right\", got {a:?}"));

        editor.set_alignment("left");
        pump(&host, 1);

        // --- color ---
        editor.set_plain_text("colored text").ok();
        pump(&host, 1);
        editor.set_selection(0, 7);
        editor.set_foreground_color(0xFF0000);
        editor.set_highlight_color(Some(0x00FF00));
        pump(&host, 1);
        editor.set_selection(1, 1);
        let fg = editor.foreground_color();
        report.check("foreground color RGB roundtrip", fg == 0xFF0000,
            || format!("expected 0xFF0000, got 0x{fg:06X}"));
        let hl = editor.highlight_color();
        report.check("highlight color RGB roundtrip", hl == Some(0x00FF00),
            || format!("expected Some(0x00FF00), got {hl:?}"));
        editor.set_highlight_color(None);
        pump(&host, 1);
        report.check("highlight cleared", editor.highlight_color().is_none(),
            || format!("still {:?}", editor.highlight_color()));

        // --- heading ---
        editor.set_plain_text("heading line").ok();
        pump(&host, 1);
        editor.set_selection(0, 0);
        editor.set_heading_level(2);
        pump(&host, 2);
        // Round-trip the text; heading level lives in the block
        // format, not the plain text, so we can only confirm no
        // regression here. NVDA-visible confirmation was via NVDA+F
        // in spike_gate1's manual test.
        report.check("set_heading_level did not corrupt text",
            editor.plain_text() == "heading line",
            || format!("got {:?}", editor.plain_text()));

        // --- paragraph_style_ranges walker ---
        editor.set_html(
            "<h1>H one</h1><h2>H two</h2><p>body</p>"
        ).ok();
        pump(&host, 2);
        let ranges = editor.paragraph_style_ranges();
        let styles: Vec<&str> = ranges.iter().map(|(_, _, s)| s.as_str()).collect();
        report.check("paragraph_style_ranges finds 3 blocks",
            ranges.len() == 3,
            || format!("expected 3, got {}: {:?}", ranges.len(), ranges));
        report.check("paragraph_style_ranges reports Heading 1 first",
            styles.first() == Some(&"Heading 1"),
            || format!("styles: {styles:?}"));
        report.check("paragraph_style_ranges reports Heading 2 second",
            styles.get(1) == Some(&"Heading 2"),
            || format!("styles: {styles:?}"));
        report.check("paragraph_style_ranges reports Normal for body",
            styles.get(2) == Some(&"Normal"),
            || format!("styles: {styles:?}"));

        // --- select_all + clipboard ---
        editor.select_all();
        pump(&host, 1);
        let (s, e) = editor.selection();
        report.check("select_all covers entire document", s == 0 && e == editor.document_length(),
            || format!("({s},{e}) vs len {}", editor.document_length()));

        // --- read_only round-trip ---
        editor.set_read_only(true);
        pump(&host, 1);
        report.check("is_read_only true after set_read_only(true)",
            editor.is_read_only(),
            || "false".into());
        editor.set_read_only(false);
        pump(&host, 1);
        report.check("is_read_only false after set_read_only(false)",
            !editor.is_read_only(),
            || "true".into());

        // --- selected_text ---
        editor.set_plain_text("greetings friend").ok();
        pump(&host, 1);
        editor.set_selection(0, 9);
        let sel_text = editor.selected_text();
        report.check("selected_text returns the selected slice",
            sel_text == "greetings",
            || format!("got {sel_text:?}"));

        // --- set_paragraph_style_name surfaces via paragraph_style_ranges ---
        editor.set_plain_text("styled line").ok();
        pump(&host, 1);
        editor.set_selection(0, 0);
        editor.set_paragraph_style_name("Caption");
        pump(&host, 2);
        let ranges = editor.paragraph_style_ranges();
        let first_style = ranges.first().map(|(_, _, s)| s.as_str());
        report.check("named style round-trips through paragraph_style_ranges",
            first_style == Some("Caption"),
            || format!("expected \"Caption\", got {first_style:?}"));

        // --- set_list_type / indent / spacing / zoom / background do
        //     not crash. No getters, so this is just a smoke test that
        //     the FFI wiring is intact.
        editor.set_plain_text("list item").ok();
        pump(&host, 1);
        editor.set_selection(0, 0);
        editor.set_list_type(1); // bullet
        pump(&host, 1);
        editor.set_list_type(0); // none
        pump(&host, 1);
        editor.set_left_indent_twips(720);
        editor.set_space_before_twips(120);
        editor.set_space_after_twips(120);
        editor.set_zoom_percent(150);
        editor.set_background_color(Some(0xFFFFE0));
        editor.set_background_color(None);
        pump(&host, 1);
        report.check("list/indent/spacing/zoom/background smoke",
            editor.plain_text() == "list item",
            || format!("text corrupted: {:?}", editor.plain_text()));
        // Reset zoom - the shim's set_zoom_percent uses Qt's
        // zoomIn/zoomOut which mutate the widget's default font size;
        // subsequent tests that read font_size would otherwise see the
        // zoom delta applied on top.
        editor.set_zoom_percent(100);
        pump(&host, 1);

        // --- image round-trip ---
        editor.set_plain_text("before after").ok();
        pump(&host, 1);
        editor.set_selection(6, 6);
        // 1x1 24bpp red BMP - handled natively by QImage, no CRC to
        // trip on and no dev-dep on a PNG encoder.
        let bmp: &[u8] = &[
            0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0xFF, 0x00,
        ];
        editor.insert_image_at_caret(bmp, Some("test alt"), None, None);
        pump(&host, 2);
        // The image was inserted at position 6.
        let found = editor.image_at(6);
        report.check("image_at finds inserted image",
            found.is_some(),
            || "no image at position 6".into());
        if let Some((bytes, alt)) = &found {
            // Shim re-serialises as PNG - just verify the signature.
            let is_png = bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n";
            report.check("image_at returns non-empty bytes (PNG-serialised)",
                is_png,
                || format!("got {} bytes, first 8: {:02X?}", bytes.len(), &bytes[..bytes.len().min(8)]));
            report.check("image_at reads alt text",
                alt.as_deref() == Some("test alt"),
                || format!("got {alt:?}"));
        }
        // image_at at a non-image position returns None.
        report.check("image_at on plain text returns None",
            editor.image_at(0).is_none(),
            || "unexpected image at position 0".into());
        // Update alt text and read back.
        let updated = editor.set_image_alt_text_at(6, "new alt");
        pump(&host, 1);
        report.check("set_image_alt_text_at hits the image",
            updated,
            || "set returned false".into());
        if let Some((_, alt)) = editor.image_at(6) {
            report.check("set_image_alt_text_at updates alt",
                alt.as_deref() == Some("new alt"),
                || format!("got {alt:?}"));
        }
        report.check("set_image_alt_text_at on plain text returns false",
            !editor.set_image_alt_text_at(0, "x"),
            || "unexpectedly succeeded on plain text".into());

        // Describe All Images: several images, alt text set through the
        // element positions (last first), then read back and saved.
        // Loaded the way a real document is: HTML with one placeholder per image.
        let page = "<html><body><p>one</p><p>\u{FFFC}</p><p>two</p><p>\u{FFFC}</p><p>three</p><p>\u{FFFC}</p></body></html>";
        let imgs: Vec<scanmaster_qt_host::LoadImage<'_>> = (0..3)
            .map(|_| scanmaster_qt_host::LoadImage { bytes: bmp, alt: None, width: 0, height: 0 })
            .collect();
        editor.load_html_document(page, &imgs).ok();
        pump(&host, 2);
        let first_bytes = editor.image_at(4).map(|i| i.0);
        for _ in 0..30 { pump(&host, 1); }
        editor.set_selection(10, 10);
        for _ in 0..30 { pump(&host, 1); }
        {
            // Drawing the images makes Qt decode them.
            editor.print_begin(100, 100, 600, 800);
            let mut buf = vec![0u8; 600 * 800 * 4];
            editor.print_render(0, 0, 800, 600, 800, &mut buf);
            editor.print_end();
        }
        let later_bytes = editor.image_at(4).map(|i| i.0);
        println!("  image bytes first {} later {} same {}", first_bytes.as_ref().map_or(0, |b| b.len()), later_bytes.as_ref().map_or(0, |b| b.len()), first_bytes == later_bytes);
        let positions: Vec<i32> = editor.elements().into_iter().filter(|e| e.1 == 3).map(|e| e.0).collect();
        report.check("elements finds the three images", positions.len() == 3, || format!("got {positions:?}"));
        for (n, p) in positions.iter().enumerate().rev() {
            let ok = editor.set_image_alt_text_at(*p, &format!("described {n}"));
            report.check("describe-all: set alt returns true", ok, || format!("position {p}"));
        }
        pump(&host, 1);
        for p in &positions {
            println!("  positions {positions:?}: image_at({p}) alt = {:?}", editor.image_at(*p).map(|i| i.1));
        }
        println!("  plain {:?}; elements {:?}; image_at(3) {:?}; image_at(8) {:?}", editor.plain_text(), editor.elements(), editor.image_at(3).map(|i| i.1), editor.image_at(8).map(|i| i.1));
        let html = editor.structured_html();
        for n in 0..3 {
            report.check("describe-all: alt text is in the saved html",
                html.contains(&format!("alt=\"described {n}\"")),
                || format!("html: {html}"));
        }

        // --- clipboard: copy/cut/paste round-trip ---
        editor.set_plain_text("clipboard sample").ok();
        pump(&host, 1);
        editor.set_selection(0, 9);
        editor.copy();
        pump(&host, 1);
        editor.set_selection(16, 16);
        editor.insert_at_caret(" ");
        editor.paste();
        pump(&host, 2);
        let after_paste = editor.plain_text();
        report.check("copy + paste appends the copied text",
            after_paste.contains("clipboard sample clipboard"),
            || format!("got {after_paste:?}"));

        editor.set_plain_text("cut me here").ok();
        pump(&host, 1);
        editor.set_selection(0, 3);
        editor.cut();
        pump(&host, 2);
        let after_cut = editor.plain_text();
        report.check("cut removes the selected range",
            after_cut == " me here",
            || format!("got {after_cut:?}"));

        // --- can_redo after undo ---
        editor.set_plain_text("").ok();
        pump(&host, 1);
        editor.insert_at_caret("hello");
        pump(&host, 1);
        editor.undo();
        pump(&host, 1);
        report.check("can_redo true after undo",
            editor.can_redo(),
            || "false".into());

        // --- out-of-range selection is clamped, not crashing ---
        editor.set_plain_text("short").ok();
        pump(&host, 1);
        editor.set_selection(-100, 9999);
        pump(&host, 1);
        let (s, e) = editor.selection();
        report.check("out-of-range selection clamped to document",
            s >= 0 && e <= editor.document_length() && s <= e,
            || format!("got ({s},{e}) vs len {}", editor.document_length()));

        // --- page-break character in plain text ---
        // This is the substrate the EditorBackend trait defaults
        // `page_boundary_offsets` and `insert_page_break_at_caret`
        // rely on: form-feed (U+000C) written via insert_at_caret is
        // preserved through plain_text and readable via text_range.
        editor.set_plain_text("A").ok();
        pump(&host, 1);
        editor.set_selection(1, 1);
        editor.insert_at_caret("\u{000C}");
        pump(&host, 1);
        editor.insert_at_caret("B");
        pump(&host, 1);
        let pt = editor.plain_text();
        report.check("form-feed round-trips through plain_text",
            pt.contains('\u{000C}'),
            || format!("got {pt:?}"));
        let ff_count = pt.chars().filter(|&c| c == '\u{000C}').count();
        report.check("form-feed count is 1",
            ff_count == 1,
            || format!("got {ff_count}"));

        // --- whole-document sweep ---
        editor.set_plain_text("theme test").ok();
        pump(&host, 1);
        editor.set_whole_document_font_and_color("Verdana", Some(16.0), Some(0x000080));
        pump(&host, 1);
        // Read from a real selection - `currentCharFormat` at caret 0
        // reflects the widget/block default, not the char format at
        // position 0, so we need a non-empty selection over styled text
        // to read back what the sweep wrote.
        editor.set_selection(1, 2);
        let (fam, sz) = (editor.font_family(), editor.font_size());
        report.check("whole-document sweep sets font family",
            fam == "Verdana",
            || format!("got {fam:?}"));
        report.check("whole-document sweep sets font size",
            (sz - 16.0).abs() < 0.01,
            || format!("got {sz}"));
        let fg = editor.foreground_color();
        report.check("whole-document sweep sets foreground color",
            fg == 0x000080,
            || format!("expected 0x000080, got 0x{fg:06X}"));

        // --- cleanup ---
        // --- printing from the document ---
        {
            let mut text = String::new();
            for i in 0..60 { text.push_str(&format!("Line number {i} of the first document page with some words to fill it up.\n")); }
            text.push_str("\u{c}\nSecond document page starts here.\n");
            editor.set_plain_text(&text).ok();
            pump(&host, 2);
            let pages = editor.print_begin(100, 100, 600, 800);
            report.check("print_begin gives several pages", pages >= 3, || format!("pages={pages}"));
            let first_dom = editor.print_page_dom(0);
            let last_dom = editor.print_page_dom(pages - 1);
            report.check("print_page_dom: first page 0, last page 1", first_dom == 0 && last_dom == 1, || format!("first={first_dom} last={last_dom}"));
            let mut buf = vec![0u8; 600 * 800 * 4];
            let ok = editor.print_render(0, 0, 800, 600, 800, &mut buf);
            let dark = buf.chunks(4).filter(|p| p[0] < 160 && p[1] < 160 && p[2] < 160).count();
            let white = buf.chunks(4).filter(|p| p[0] == 255 && p[1] == 255 && p[2] == 255).count();
            report.check("print_render draws black text on white", ok && dark > 500 && white > 600 * 800 / 2, || format!("ok={ok} dark={dark} white={white}"));
            let pages_after = editor.print_begin(300, 300, 1800, 2400);
            report.check("more pixels per page = same pages (layout scales with dpi)", (pages_after - pages).abs() <= 1, || format!("{pages} vs {pages_after}"));
            editor.print_end();
        }
        // --- hyperlinks ---
        let r = editor.set_plain_text("See ");
        pump(&host, 2);
        editor.set_selection(4, 4);
        editor.insert_link("https://example.com/x?a=1&b=2", "the site");
        pump(&host, 1);
        editor.insert_at_caret(" now");
        pump(&host, 1);
        let lr = editor.link_ranges();
        report.check("insert_link makes one link range", lr == vec![(4, 12, "https://example.com/x?a=1&b=2".to_string())],
            || format!("got {lr:?}"));
        report.check("link_at inside / outside", editor.link_at(6) == "https://example.com/x?a=1&b=2" && editor.link_at(2).is_empty() && editor.link_at(13).is_empty(),
            || format!("in={:?} before={:?} after={:?}", editor.link_at(6), editor.link_at(2), editor.link_at(13)));
        let html = editor.structured_html();
        report.check("structured html carries the href", html.contains("<a href=\"https://example.com/x?a=1&amp;b=2\">the site</a>") && !html.contains("<u>"),
            || format!("{html}"));
        editor.set_selection(4, 12);
        editor.set_link(None);
        pump(&host, 1);
        report.check("set_link(None) removes the link", editor.link_ranges().is_empty(), || format!("{:?}", editor.link_ranges()));
        editor.set_selection(0, 3);
        editor.set_link(Some("mailto:a@b.c"));
        pump(&host, 1);
        let lr = editor.link_ranges();
        report.check("set_link(Some) on a selection", lr == vec![(0, 3, "mailto:a@b.c".to_string())], || format!("{lr:?}"));
        let reload = editor.structured_html();
        editor.load_html_document(&reload.replace("<a href=\"mailto:a@b.c\">", "<a name=\"smqhlnk:3:mailto%3Aa%40b%2Ec\">"), &[]).ok();
        pump(&host, 2);
        let lr = editor.link_ranges();
        report.check("host html link anchor loads as a link", lr.len() == 1 && lr[0].2 == "mailto:a@b.c" && lr[0].1 - lr[0].0 == 3, || format!("{lr:?} html={reload}"));

        {
            editor.set_plain_text("Image: ").ok();
            editor.set_selection(7, 7);
            let bmp: &[u8] = &[
                0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00,
                0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00,
            ];
            editor.insert_image_at_caret(bmp, Some("red"), Some(96), Some(96));
            pump(&host, 2);
            editor.print_begin(300, 300, 1800, 2400);
            let mut buf = vec![0u8; 1800 * 400 * 4];
            editor.print_render(0, 0, 400, 1800, 400, &mut buf);
            let red = buf.chunks(4).filter(|p| p[2] > 200 && p[1] < 60 && p[0] < 60).count();
            // 96 px at 96 dpi is one inch: about 300 x 300 at 300 dpi.
            report.check("a 96 px image is one inch on paper", red > 250 * 250 && red < 350 * 350, || format!("red pixels={red}"));
            editor.print_end();
            // A picture bigger than the page is scaled down to fit it.
            editor.set_plain_text("").ok();
            editor.set_selection(0, 0);
            let bmp2: &[u8] = &[
                0x42, 0x4D, 0x3A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x28, 0x00,
                0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x18, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00,
            ];
            editor.insert_image_at_caret(bmp2, Some("big"), Some(2000), Some(1000));
            pump(&host, 2);
            editor.print_begin(100, 100, 600, 800);
            let mut buf = vec![0u8; 600 * 800 * 4];
            editor.print_render(0, 0, 800, 600, 800, &mut buf);
            let mut max_x = 0usize;
            let mut red = 0usize;
            for (i, px) in buf.chunks(4).enumerate() {
                if px[2] > 200 && px[1] < 60 && px[0] < 60 { red += 1; max_x = max_x.max(i % 600); }
            }
            report.check("an oversized picture is scaled to the page width", red > 600 * 250 && max_x >= 590, || format!("red={red} max_x={max_x}"));
            editor.print_end();
        }
        {
            editor.set_plain_text("Scaled text rendering should be grey, not coloured. Scaled text rendering should be grey.
Second line of the sample.").ok();
            editor.print_begin(600, 600, 3600, 4800);
            let mut buf = vec![0u8; 450 * 600 * 4];
            editor.print_render(0, 0, 4800, 450, 600, &mut buf);
            let coloured = buf.chunks(4).filter(|p| (p[0].max(p[1]).max(p[2]) as i32 - p[0].min(p[1]).min(p[2]) as i32) > 40).count();
            report.check("a shrunk (preview) page has grey, not coloured, text edges", coloured == 0, || format!("coloured pixels: {coloured}"));
            editor.print_end();
        }
        // --- table rows and columns ---
        {
            // Where cell (row, column) starts.
            let at = |row: i32, column: i32| {
                (0..editor.document_length()).find(|p| {
                    let cell = editor.table_cell_at(*p);
                    let mut f = cell.split('\t');
                    f.next() == Some(row.to_string().as_str()) && f.next() == Some(column.to_string().as_str())
                })
            };
            // (rows, columns, header rows) of the table.
            let size = || {
                let Some(p) = at(0, 0) else { return (0, 0, 0) };
                let cell = editor.table_cell_at(p);
                let f: Vec<i32> = cell.split('\t').skip(2).take(3).filter_map(|v| v.parse().ok()).collect();
                (f[0], f[1], f[2])
            };
            let text = |row: i32, column: i32| at(row, column).map(|p| editor.table_cell_at(p).split('\t').nth(6).unwrap_or("").to_string());
            let caret_cell = || {
                let cell = editor.table_cell_at(editor.selection().0);
                let mut f = cell.split('\t').filter_map(|v| v.parse::<i32>().ok());
                (f.next(), f.next())
            };
            // The table alone (loading plain HTML pads the text around it).
            let table_of = |html: &str| html.split("<table").nth(1).and_then(|t| t.split("</table>").next()).map(str::to_string);
            let load = || {
                editor.load_html_document("<p>before</p><table border=\"1\"><thead><tr><td><b>Name</b></td><td><b>Age</b></td></tr></thead><tbody><tr><td align=\"right\"><i>Ann</i></td><td>31</td></tr><tr><td>Bob</td><td>42</td></tr></tbody></table><p>after</p>", &[]).ok();
                pump(&host, 3);
            };
            let put = |row: i32, column: i32| {
                let p = at(row, column).unwrap_or(0);
                editor.set_selection(p, p);
            };

            load();
            report.check("table loads as 3x2 with a header row", size() == (3, 2, 1), || format!("{:?}", size()));
            editor.set_selection(0, 0);
            report.check("insert outside a table does nothing", editor.table_command(1) == 0 && size() == (3, 2, 1), || format!("{:?}", size()));

            let original = editor.structured_html();
            for (place, row, column, want_size, want_caret, name) in [
                (1, 1, 1, (4, 2, 1), (1, 1), "row above"),
                (2, 1, 1, (4, 2, 1), (2, 1), "row below"),
                (2, 2, 0, (4, 2, 1), (3, 0), "row below the last"),
                (1, 0, 0, (4, 2, 2), (0, 0), "row above the header"),
                (2, 0, 1, (4, 2, 1), (1, 1), "row below the header"),
                (3, 1, 0, (3, 3, 1), (1, 0), "column left of the first"),
                (3, 1, 1, (3, 3, 1), (1, 1), "column left"),
                (4, 2, 1, (3, 3, 1), (2, 2), "column right of the last"),
            ] {
                load();
                put(row, column);
                let n = editor.table_command(place);
                pump(&host, 2);
                report.check(&format!("{name}: size and cursor"), n == 1 && size() == want_size && caret_cell() == (Some(want_caret.0), Some(want_caret.1)),
                    || format!("n={n} size={:?} caret={:?}", size(), caret_cell()));
                report.check(&format!("{name}: new cell is empty"), text(want_caret.0, want_caret.1).as_deref() == Some(""), || format!("{:?}", text(want_caret.0, want_caret.1)));
                editor.undo();
                pump(&host, 2);
                report.check(&format!("{name}: one undo puts it back"), size() == (3, 2, 1) && editor.structured_html() == original,
                    || format!("size={:?}
{}", size(), editor.structured_html()));
                report.check(&format!("{name}: undo leaves the cursor where it was"), caret_cell() == (Some(row), Some(column)),
                    || format!("caret={:?} at {:?} of {}", caret_cell(), editor.selection(), editor.document_length()));
                editor.redo();
                pump(&host, 2);
                report.check(&format!("{name}: redo"), size() == want_size && caret_cell() == (Some(want_caret.0), Some(want_caret.1)),
                    || format!("size={:?} caret={:?}", size(), caret_cell()));
            }

            // Undo, redo and undo again: the cursor follows each time, with
            // two inserts and some typing in the history.
            load();
            put(1, 1);
            editor.table_command(2);
            editor.table_command(4);
            editor.insert_at_caret("z");
            pump(&host, 2);
            editor.undo();
            editor.undo();
            pump(&host, 2);
            report.check("undo past typing to the first insert's cell", size() == (4, 2, 1) && caret_cell() == (Some(2), Some(1)), || format!("size={:?} caret={:?}", size(), caret_cell()));
            editor.undo();
            pump(&host, 2);
            report.check("undo the first insert too", size() == (3, 2, 1) && caret_cell() == (Some(1), Some(1)), || format!("size={:?} caret={:?}", size(), caret_cell()));
            editor.redo();
            editor.redo();
            pump(&host, 2);
            report.check("redo both inserts", size() == (4, 3, 1) && caret_cell() == (Some(2), Some(2)), || format!("size={:?} caret={:?}", size(), caret_cell()));
            editor.undo();
            pump(&host, 2);
            report.check("undo again after redo", size() == (4, 2, 1) && caret_cell() == (Some(2), Some(1)), || format!("size={:?} caret={:?}", size(), caret_cell()));

            // Formatting: a new row typed into looks like its neighbour, and
            // a new header row stays a header row in what is saved.
            load();
            put(1, 0);
            editor.table_command(2);
            editor.insert_at_caret("Cat");
            pump(&host, 2);
            let html = editor.structured_html();
            report.check("typing in a new row takes the neighbour's italic and alignment",
                html.contains("<i>Cat</i>") || html.contains("<em>Cat</em>"), || html.clone());
            report.check("saved table keeps one header row and four rows",
                html.matches("<tr>").count() == 4 && html.split("</thead>").next().is_some_and(|h| h.matches("<tr>").count() == 1), || html.clone());

            load();
            put(0, 0);
            editor.table_command(1);
            editor.insert_at_caret("Title");
            pump(&host, 2);
            let html = editor.structured_html();
            report.check("row above the header is saved in the header, bold",
                html.split("</thead>").next().is_some_and(|h| h.matches("<tr>").count() == 2 && (h.contains("<b>Title</b>") || h.contains("<strong>Title</strong>"))), || html.clone());
            // Saved, loaded and saved again: the same table.
            // (The app's own loader writes the border attribute a bare <table> lacks; Qt reads a bare one as borderless.)
            editor.load_html_document(&html.replace("<table>", "<table border=\"1\">"), &[]).ok();
            pump(&host, 3);
            report.check("saved table reopens the same", size() == (4, 2, 2) && table_of(&editor.structured_html()) == table_of(&html),|| format!("size={:?}
{}", size(), editor.structured_html()));

            // Two rows selected: two go in.
            load();
            let (from, to) = (at(1, 0).unwrap_or(0), at(2, 1).unwrap_or(0));
            editor.set_selection(from, to);
            let n = editor.table_command(2);
            pump(&host, 2);
            report.check("two rows selected inserts two below", n == 2 && size() == (5, 2, 1) && text(3, 0).as_deref() == Some("") && text(1, 0).as_deref() == Some("Ann"), || format!("n={n} size={:?}", size()));
            editor.undo();
            pump(&host, 2);
            report.check("two rows undo in one step", size() == (3, 2, 1), || format!("{:?}", size()));

            // Cells: Name|Age / Ann|31 / Bob|42.
            let row_text = |row: i32| (0..size().1).map(|c| text(row, c).unwrap_or_default()).collect::<Vec<_>>().join("|");
            let all = || (0..size().0).map(row_text).collect::<Vec<_>>().join(" / ");
            load();
            let original = editor.structured_html();
            put(1, 0);
            let n = editor.table_command(5);
            pump(&host, 2);
            report.check("cell shifting right adds a column and moves only its row",
                n == 1 && size() == (3, 3, 1) && all() == "Name|Age| / |Ann|31 / Bob|42|" && caret_cell() == (Some(1), Some(0)),
                || format!("n={n} {:?} {} caret={:?}", size(), all(), caret_cell()));
            let html = editor.structured_html();
            report.check("formatting moves with the cell",
                (html.contains("<i>Ann</i>") || html.contains("<em>Ann</em>")) && html.contains("text-align:right"), || html.clone());
            editor.undo();
            pump(&host, 2);
            report.check("one undo takes the cell back, cursor in place", editor.structured_html() == original && caret_cell() == (Some(1), Some(0)),
                || format!("caret={:?}\n{}", caret_cell(), editor.structured_html()));
            editor.redo();
            pump(&host, 2);
            report.check("cell redo", all() == "Name|Age| / |Ann|31 / Bob|42|", || all());
            // The row now has an empty first cell and no spare one at the end
            // of row 2; the third row ends empty, so nothing is added there.
            put(2, 1);
            let n = editor.table_command(5);
            pump(&host, 2);
            report.check("an empty last cell is used up instead of adding a column",
                n == 1 && size() == (3, 3, 1) && row_text(2) == "Bob||42", || format!("{:?} {}", size(), all()));

            load();
            put(1, 1);
            let n = editor.table_command(6);
            pump(&host, 2);
            report.check("cell shifting down adds a row and moves only its column",
                n == 1 && size() == (4, 2, 1) && all() == "Name|Age / Ann| / Bob|31 / |42" && caret_cell() == (Some(1), Some(1)),
                || format!("n={n} {:?} {} caret={:?}", size(), all(), caret_cell()));
            editor.undo();
            pump(&host, 2);
            report.check("shift down undoes in one step", editor.structured_html() == original, || editor.structured_html());

            load();
            put(0, 0);
            let n = editor.table_command(6);
            report.check("a header cell is not shifted down", n == -3 && editor.structured_html() == original, || format!("n={n}"));
            editor.set_selection(0, 0);
            report.check("cell insert outside a table does nothing", editor.table_command(5) == 0 && editor.structured_html() == original, || String::new());

            load();
            let (from, to) = (at(1, 0).unwrap_or(0), at(2, 0).unwrap_or(0));
            editor.set_selection(from, to);
            let n = editor.table_command(5);
            pump(&host, 2);
            report.check("two cells selected: both rows shift", n == 2 && all() == "Name|Age| / |Ann|31 / |Bob|42", || format!("n={n} {}", all()));

            // Selecting. Cells: Name|Age / Ann|31 / Bob|42.
            let selected = || {
                let (from, to) = editor.selection();
                editor.text_range(from, to).split_whitespace().collect::<Vec<_>>().join(" ")
            };
            for (what, row, column, cells, want, name) in [
                (7, 1, 0, 1, "Ann", "select cell"),
                (8, 1, 1, 2, "Ann 31", "select row"),
                (9, 1, 1, 3, "Age 31 Bob 42", "select column"),
                (10, 2, 1, 6, "Name Age Ann 31 Bob 42", "select table"),
            ] {
                load();
                put(row, column);
                let n = editor.table_command(what);
                pump(&host, 2);
                report.check(name, n == cells && selected().starts_with(want.split(' ').next().unwrap_or("")) && selected().ends_with(want.rsplit(' ').next().unwrap_or("")),
                    || format!("n={n} selected={:?}", selected()));
            }
            // A selected column, then a command: it acts on that column.
            load();
            put(1, 0);
            editor.table_command(9);
            let n = editor.table_command(14);
            pump(&host, 2);
            report.check("delete the selected column", n == 1 && size() == (3, 1, 1) && all() == "Age / 31 / 42", || format!("n={n} {}", all()));
            load();
            let original = editor.structured_html();
            editor.set_selection(0, 0);
            report.check("select and delete outside a table do nothing",
                editor.table_command(8) == 0 && editor.table_command(13) == 0 && editor.table_command(15) == 0 && editor.structured_html() == original, || String::new());

            for (what, row, column, result, want, want_size, want_caret, name) in [
                (13, 1, 1, 1, "Name|Age / Bob|42", (2, 2, 1), (1, 1), "delete row"),
                (13, 2, 0, 1, "Name|Age / Ann|31", (2, 2, 1), (1, 0), "delete last row"),
                (13, 0, 0, 1, "Ann|31 / Bob|42", (2, 2, 0), (0, 0), "delete header row"),
                (14, 1, 0, 1, "Age / 31 / 42", (3, 1, 1), (1, 0), "delete column"),
                (14, 2, 1, 1, "Name / Ann / Bob", (3, 1, 1), (2, 0), "delete last column"),
                (11, 1, 0, 1, "Name|Age / 31| / Bob|42", (3, 2, 1), (1, 0), "delete cell, shift left"),
                (12, 1, 1, 1, "Name|Age / Ann|42 / Bob|", (3, 2, 1), (1, 1), "delete cell, shift up"),
            ] {
                load();
                put(row, column);
                let n = editor.table_command(what);
                pump(&host, 2);
                report.check(name, n == result && size() == want_size && all() == want && caret_cell() == (Some(want_caret.0), Some(want_caret.1)),
                    || format!("n={n} {:?} {} caret={:?}", size(), all(), caret_cell()));
                editor.undo();
                pump(&host, 2);
                report.check(&format!("{name}: one undo, cursor in place"), editor.structured_html() == original && caret_cell() == (Some(row), Some(column)),
                    || format!("caret={:?}\n{}", caret_cell(), editor.structured_html()));
                editor.redo();
                pump(&host, 2);
                report.check(&format!("{name}: redo"), size() == want_size && all() == want, || format!("{:?} {}", size(), all()));
            }

            load();
            put(0, 1);
            report.check("a header cell is not deleted by moving cells up", editor.table_command(12) == -3 && editor.structured_html() == original, || String::new());

            load();
            put(1, 1);
            let n = editor.table_command(15);
            pump(&host, 2);
            let gone = editor.plain_text();
            report.check("delete table", n == -5 && at(0, 0).is_none() && gone.contains("before") && gone.contains("after") && !gone.contains("Ann"), || format!("n={n} {gone:?}"));
            editor.undo();
            pump(&host, 2);
            report.check("delete table: one undo brings it back, cursor in place", editor.structured_html() == original && caret_cell() == (Some(1), Some(1)),
                || format!("caret={:?}\n{}", caret_cell(), editor.structured_html()));
            editor.redo();
            pump(&host, 2);
            report.check("delete table: redo", at(0, 0).is_none(), || editor.plain_text());

            load();
            let (from, to) = (at(0, 0).unwrap_or(0), at(2, 0).unwrap_or(0));
            editor.set_selection(from, to);
            let n = editor.table_command(13);
            report.check("deleting every row deletes the table", n == -5 && at(0, 0).is_none(), || format!("n={n}"));

            // What the Delete key does on a selected row (Qt's own).
            load();
            put(1, 0);
            editor.table_command(8);
            editor.delete_action(0);
            pump(&host, 2);
            println!("  [probe] Delete on a selected row: {:?} {}", size(), all());
            editor.undo();
            pump(&host, 2);
            println!("  [probe] after undo: {:?} {} caret={:?} selection={:?}", size(), all(), caret_cell(), editor.selection());
            load();
            put(0, 0);
            editor.table_command(8);
            editor.delete_action(0);
            pump(&host, 2);
            println!("  [probe] Delete on the selected header row: {:?} {}", size(), all());

            load();
            put(1, 0);
            editor.set_read_only(true);
            let n = editor.table_command(1);
            editor.set_read_only(false);
            report.check("read-only refuses", n == -1 && size() == (3, 2, 1), || format!("n={n}"));

            // --- merge, split, alignment, header, conversions, sort, move, sum ---
            let tbl = |html: String| table_of(&html).unwrap_or_default().replace('\n', "");
            let range = |r1: i32, c1: i32, r2: i32, c2: i32| {
                editor.set_selection(at(r1, c1).unwrap_or(0), at(r2, c2).unwrap_or(0));
            };
            let step = |what: i32, a: i32, b: i32| {
                let n = editor.table_action(what, a, b);
                pump(&host, 2);
                n
            };
            let undo_redo = |name: &str, report: &mut Report, changed: &str, original: &str| {
                editor.undo();
                pump(&host, 2);
                let back = editor.structured_html();
                report.check(&format!("{name}: one undo"), back == original, || format!("{}", tbl(back.clone())));
                editor.redo();
                pump(&host, 2);
                report.check(&format!("{name}: redo"), editor.structured_html() == changed, || format!("{}", tbl(editor.structured_html())));
            };

            // Merging.
            load();
            let original = editor.structured_html();
            range(1, 0, 1, 1);
            let n = step(16, 0, 0);
            let merged = editor.structured_html();
            report.check("merge a row's cells", n == 2 && tbl(merged.clone()).contains("<td colspan=\"2\"><p style=\"text-align:right\"><i>Ann</i></p><p>31</p></td></tr><tr><td><p>Bob"), || tbl(merged.clone()));
            report.check("merge: the cursor is in the merged cell", caret_cell() == (Some(1), Some(0)), || format!("{:?}", caret_cell()));
            undo_redo("merge", &mut report, &merged, &original);
            load();
            range(1, 0, 2, 1);
            let n = step(16, 0, 0);
            report.check("merge a block of four", n == 4 && tbl(editor.structured_html()).contains("colspan=\"2\" rowspan=\"2\"><p style=\"text-align:right\"><i>Ann</i></p><p>31</p><p>Bob</p><p>42</p></td></tr><tr></tr>"), || tbl(editor.structured_html()));
            put(1, 0);
            let n = step(17, 0, 0);
            let html = tbl(editor.structured_html());
            report.check("split a merged cell back into its cells", n == 4 && !html.contains("colspan") && !html.contains("rowspan") && size() == (3, 2, 1), || html.clone());
            report.check("split: the text stays in the first cell", text(1, 0).as_deref() == Some("Ann 31 Bob 42"), || format!("{:?}", text(1, 0)));
            load();
            put(1, 0);
            report.check("merge needs more than one cell selected", editor.table_action(16, 0, 0) == -8, || String::new());
            range(0, 0, 1, 1);
            report.check("merge across the header and the body is refused", editor.table_action(16, 0, 0) == -3 && editor.structured_html() == original, || String::new());

            // Splitting.
            load();
            put(1, 0);
            let before_split = editor.structured_html();
            let n = step(17, 2, 1);
            let html = tbl(editor.structured_html());
            report.check("split a cell in two columns", n == 2 && size() == (3, 3, 1) && html.contains("<td colspan=\"2\"><p><b>Name</b></p></td>") && html.contains("<td colspan=\"2\"><p>Bob</p></td>"), || html.clone());
            let after_split = editor.structured_html();
            undo_redo("split", &mut report, &after_split, &before_split);
            load();
            put(1, 1);
            let n = step(17, 1, 3);
            let html = tbl(editor.structured_html());
            report.check("split a cell in three rows", n == 3 && size() == (5, 2, 1) && html.contains("<td rowspan=\"3\"><p style=\"text-align:right\"><i>Ann</i></p></td>"), || html.clone());
            load();
            put(0, 0);
            step(17, 3, 1);
            report.check("splitting a header cell widens the header row only", size() == (3, 4, 1) && tbl(editor.structured_html()).contains("<td colspan=\"3\"><p style=\"text-align:right\"><i>Ann</i></p></td>"), || tbl(editor.structured_html()));
            load();
            put(1, 0);
            report.check("a plain cell has nothing to split", editor.table_action(17, 0, 0) == -11 && editor.structured_html() == original, || String::new());

            // Alignment.
            load();
            put(1, 1);
            let n = step(26, 0, 0);
            let aligned = editor.structured_html();
            report.check("align bottom right", n == 1 && tbl(aligned.clone()).contains("<td valign=\"bottom\"><p style=\"text-align:right\">31</p></td>"), || tbl(aligned.clone()));
            undo_redo("align", &mut report, &aligned, &original);
            load();
            put(1, 1);
            step(22, 0, 0);
            report.check("align middle centre", tbl(editor.structured_html()).contains("<td valign=\"middle\"><p style=\"text-align:center\">31</p></td>"), || tbl(editor.structured_html()));
            step(18, 0, 0);
            report.check("align top left puts it back", tbl(editor.structured_html()).contains("<td><p>31</p></td>") || tbl(editor.structured_html()).contains("<td><p style=\"text-align:left\">31</p></td>"), || tbl(editor.structured_html()));
            load();
            range(1, 0, 2, 1);
            let n = step(24, 0, 0);
            let html = tbl(editor.structured_html());
            report.check("align a selection of cells", n == 4 && html.matches("valign=\"bottom\"").count() == 4, || html.clone());
            load();
            put(1, 0);
            editor.set_read_only(true);
            let n = editor.table_action(26, 0, 0);
            editor.set_read_only(false);
            report.check("alignment: read-only refuses", n == -1, || format!("n={n}"));

            // Header row.
            load();
            put(2, 0);
            let n = step(27, 0, 0);
            report.check("header row off", n == -6 && size() == (3, 2, 0), || format!("n={n} {:?}", size()));
            let n = step(27, 0, 0);
            report.check("header row on makes the first row the header", n == 1 && size() == (3, 2, 1), || format!("n={n} {:?}", size()));
            range(0, 0, 1, 0);
            step(27, 0, 0);
            step(27, 0, 0);
            report.check("selected rows at the top become the header", size().2 == 2, || format!("{:?}", size()));

            // Table to text.
            for (sep, name, want) in [
                (0, "tabs", "before\r\nName\tAge\r\nAnn\t31\r\nBob\t42\r\nafter"),
                (1, "paragraphs", "before\r\nName\r\nAge\r\nAnn\r\n31\r\nBob\r\n42\r\nafter"),
                (2, "commas", "before\r\nName,Age\r\nAnn,31\r\nBob,42\r\nafter"),
                (3, "semicolons", "before\r\nName;Age\r\nAnn;31\r\nBob;42\r\nafter"),
            ] {
                load();
                put(1, 1);
                let n = step(28, sep, 0);
                report.check(&format!("table to text with {name}"), n == 6 && editor.plain_text() == want && at(0, 0).is_none(), || format!("n={n} {:?}", editor.plain_text()));
                editor.undo();
                pump(&host, 2);
                report.check(&format!("table to text with {name}: one undo"), editor.structured_html() == original && caret_cell() == (Some(1), Some(1)), || format!("{:?} {:?}", caret_cell(), tbl(editor.structured_html())));
            }
            load();
            put(1, 1);
            editor.set_read_only(true);
            let n = editor.table_action(28, 0, 0);
            editor.set_read_only(false);
            report.check("table to text: read-only refuses", n == -1 && size() == (3, 2, 1), || format!("n={n}"));

            // Text to table.
            editor.load_html_document("<p>keep</p><p>a,b,c</p><p>d,e</p><p>tail</p>", &[]).ok();
            pump(&host, 3);
            let plain = editor.plain_text();
            editor.set_selection(7, 13);
            let n = step(29, 2, 0);
            report.check("text to table at commas", n == 6 && size() == (2, 3, 0) && row_text(0) == "a|b|c" && row_text(1) == "d|e|"
                && editor.plain_text() == "keep\r\na\r\nb\r\nc\r\nd\r\ne\r\n\r\ntail", || format!("n={n} {:?} {} {:?}", size(), all(), editor.plain_text()));
            editor.undo();
            pump(&host, 2);
            report.check("text to table: one undo", editor.plain_text() == plain && at(0, 0).is_none(), || format!("{:?}", editor.plain_text()));
            editor.load_html_document("<p>keep</p><p>a</p><p>b</p><p>c</p><p>d</p><p>tail</p>", &[]).ok();
            pump(&host, 3);
            editor.set_selection(7, 17);
            let n = step(29, 1, 2);
            report.check("paragraphs to a table of two columns", n == 4 && size() == (2, 2, 0) && row_text(0) == "b|c" && row_text(1) == "d|tail", || format!("n={n} {:?} {}", size(), all()));
            editor.load_html_document("<p>keep</p><p>tail</p>", &[]).ok();
            pump(&host, 3);
            editor.set_selection(2, 2);
            report.check("text to table needs a selection", editor.table_action(29, 0, 0) == -9, || String::new());
            load();
            editor.set_selection(at(1, 0).unwrap_or(0), at(1, 1).unwrap_or(0));
            report.check("text to table is refused inside a table", editor.table_action(29, 0, 0) == -10, || String::new());

            // Sorting.
            load();
            put(0, 1);
            let n = step(30, -1, 1);
            report.check("sort descending leaves the header", n == 2 && all() == "Name|Age / Bob|42 / Ann|31", || format!("n={n} {}", all()));
            editor.undo();
            pump(&host, 2);
            report.check("sort: one undo", editor.structured_html() == original, || tbl(editor.structured_html()));
            load();
            put(1, 0);
            let n = step(30, 0, 0);
            report.check("sort ascending by text", n == 2 && all() == "Name|Age / Ann|31 / Bob|42", || all());
            editor.load_html_document("<table border=\"1\"><thead><tr><td>Item</td><td>Cost</td></tr></thead><tbody><tr><td>a</td><td>$1,200</td></tr><tr><td>b</td><td>95</td></tr><tr><td>c</td><td>n/a</td></tr><tr><td>d</td><td>(4)</td></tr></tbody></table>", &[]).ok();
            pump(&host, 3);
            put(1, 1);
            let n = step(30, 1, 2);
            report.check("sort by number: money, brackets and non-numbers", n == 4 && all() == "Item|Cost / d|(4) / b|95 / a|$1,200 / c|n/a", || all());
            let n = step(30, 1, 3);
            report.check("sort by number, descending: non-numbers still last", n == 4 && all() == "Item|Cost / a|$1,200 / b|95 / d|(4) / c|n/a", || all());
            load();
            range(1, 0, 1, 1);
            step(16, 0, 0);
            put(2, 0);
            report.check("sort is refused with merged cells", editor.table_action(30, 0, 0) == -2, || String::new());

            // Moving rows.
            load();
            put(1, 0);
            let before_move = editor.structured_html();
            let n = step(32, 0, 0);
            let moved = editor.structured_html();
            report.check("move a row down", n == 1 && all() == "Name|Age / Bob|42 / Ann|31" && caret_cell() == (Some(2), Some(0)), || format!("n={n} {} {:?}", all(), caret_cell()));
            report.check("move a row down: the cell's look goes with it", tbl(moved.clone()).contains("<td><p style=\"text-align:right\"><i>Ann</i></p></td><td><p>31</p></td></tr></tbody>"), || tbl(moved.clone()));
            report.check("move down at the bottom", editor.table_action(32, 0, 0) == -14, || String::new());
            undo_redo("move row", &mut report, &moved, &before_move);
            load();
            put(2, 1);
            let n = step(31, 0, 0);
            report.check("move a row up", n == 1 && all() == "Name|Age / Bob|42 / Ann|31" && caret_cell() == (Some(1), Some(1)), || format!("n={n} {} {:?}", all(), caret_cell()));
            report.check("a body row does not move into the header", editor.table_action(31, 0, 0) == -3, || String::new());
            load();
            put(0, 0);
            report.check("a header row does not move into the body", editor.table_action(32, 0, 0) == -3, || String::new());
            range(1, 0, 1, 1);
            let n = step(32, 0, 0);
            report.check("move a selected row", n == 1 && all() == "Name|Age / Bob|42 / Ann|31", || format!("n={n} {}", all()));

            // Sums.
            editor.load_html_document("<table border=\"1\"><tr><td>Item</td><td>Cost</td><td>Tax</td></tr><tr><td>a</td><td>$1,200.50</td><td>2.5</td></tr><tr><td>b</td><td>95</td><td>1</td></tr><tr><td>Total</td><td></td><td>x</td></tr></table>", &[]).ok();
            pump(&host, 3);
            put(3, 1);
            let n = step(33, 0, 0);
            report.check("sum of the cells above", n == 2 && text(3, 1).as_deref() == Some("1295.50"), || format!("n={n} {:?}", text(3, 1)));
            editor.undo();
            pump(&host, 2);
            report.check("sum: one undo", text(3, 1).as_deref() == Some("") && caret_cell() == (Some(3), Some(1)), || format!("{:?} {:?}", text(3, 1), caret_cell()));
            put(1, 2);
            let n = step(34, 0, 0);
            report.check("sum of the cells to the left", n == 1 && text(1, 2).as_deref() == Some("1200.50"), || format!("n={n} {:?}", text(1, 2)));
            put(0, 0);
            report.check("nothing to sum", editor.table_action(33, 0, 0) == -7, || String::new());

            // --- paste rows, columns and cells; cut rows and columns; the readout ---
            let field = |row: i32, column: i32, n: usize| at(row, column).map(|p| editor.table_cell_at(p).split('\t').nth(n).unwrap_or("").to_string());
            let copy_row = |row: i32| {
                put(row, 0);
                editor.table_command(8);
                editor.copy();
                pump(&host, 1);
            };

            load();
            let original = editor.structured_html();
            put(1, 0);
            report.check("nothing copied from a table: nothing to paste", { editor.copy(); editor.table_action(35, 0, 0) } == -15, || String::new());
            copy_row(1);
            report.check("a copied row is held as cells", editor.table_command(42) == 1, || format!("{}", editor.table_command(42)));
            put(2, 0);
            let n = step(35, 0, 0);
            let pasted = editor.structured_html();
            report.check("paste row above: four rows, the copy before Bob", n == 1 && size() == (4, 2, 1)
                && text(2, 0).as_deref() == Some("Ann") && text(2, 1).as_deref() == Some("31") && text(3, 0).as_deref() == Some("Bob"),
                || format!("n={n} {:?} {}", size(), tbl(pasted.clone())));
            report.check("paste row above: its look comes with it", tbl(pasted.clone()).matches("text-align:right\"><i>Ann").count() == 2, || tbl(pasted.clone()));
            report.check("paste row above: the cursor is in its first cell", caret_cell() == (Some(2), Some(0)), || format!("{:?}", caret_cell()));
            undo_redo("paste row above", &mut report, &pasted, &original);
            report.check("paste row above: undo leaves the cursor where it was", { editor.undo(); pump(&host, 2); caret_cell() } == (Some(2), Some(0)), || format!("{:?}", caret_cell()));
            editor.redo();
            pump(&host, 2);

            load();
            copy_row(1);
            put(2, 1);
            let n = step(36, 0, 0);
            report.check("paste row below: after Bob", n == 1 && size() == (4, 2, 1) && text(3, 0).as_deref() == Some("Ann") && text(2, 0).as_deref() == Some("Bob"), || format!("n={n} {:?}", size()));
            load();
            copy_row(1);
            put(0, 0);
            let n = step(35, 0, 0);
            report.check("paste row above the header is refused", n == -3 && size() == (3, 2, 1), || format!("n={n}"));
            let n = step(36, 0, 0);
            report.check("paste row below the header is a body row", n == 1 && size() == (4, 2, 1) && text(1, 0).as_deref() == Some("Ann"), || format!("n={n} {:?}", size()));

            // Columns.
            load();
            put(1, 1);
            editor.table_command(9);
            editor.copy();
            put(1, 0);
            let n = step(37, 0, 0);
            report.check("paste column left", n == 1 && size() == (3, 3, 1) && text(0, 0).as_deref() == Some("Age") && text(1, 0).as_deref() == Some("31") && text(2, 0).as_deref() == Some("42") && text(1, 1).as_deref() == Some("Ann"),
                || format!("n={n} {:?} {}", size(), tbl(editor.structured_html())));
            report.check("paste column left: the cursor is in its first cell", caret_cell() == (Some(0), Some(0)), || format!("{:?}", caret_cell()));
            editor.undo();
            pump(&host, 2);
            report.check("paste column left: one undo", editor.structured_html() == original, || tbl(editor.structured_html()));
            put(1, 1);
            let n = step(38, 0, 0);
            report.check("paste column right of the last", n == 1 && size() == (3, 3, 1) && text(1, 2).as_deref() == Some("31"), || format!("n={n} {:?}", size()));

            // Cells overwrite.
            load();
            put(1, 0);
            editor.table_command(7);
            editor.copy();
            put(2, 1);
            report.check("one copied cell is held as cells, not rows", editor.table_command(42) == 2, || format!("{}", editor.table_command(42)));
            let n = step(39, 0, 0);
            report.check("paste cell over a cell", n == 1 && size() == (3, 2, 1) && text(2, 1).as_deref() == Some("Ann") && text(2, 0).as_deref() == Some("Bob"), || format!("n={n} {}", tbl(editor.structured_html())));
            let changed = editor.structured_html();
            undo_redo("paste cells", &mut report, &changed, &original);
            load();
            range(1, 0, 2, 1);
            editor.copy();
            put(2, 0);
            let n = step(39, 0, 0);
            report.check("paste cells past the last row adds a row", n == 4 && size() == (4, 2, 1) && text(2, 0).as_deref() == Some("Ann") && text(3, 1).as_deref() == Some("42"), || format!("n={n} {:?} {}", size(), tbl(editor.structured_html())));
            load();
            range(1, 0, 2, 1);
            editor.copy();
            put(1, 1);
            let n = step(39, 0, 0);
            report.check("paste cells past the last column leaves the rest out", n == 2 && size() == (3, 2, 1) && text(1, 1).as_deref() == Some("Ann") && text(2, 1).as_deref() == Some("Bob"), || format!("n={n} {:?}", size()));

            // Merged cells and alignment travel.
            load();
            range(1, 0, 1, 1);
            step(16, 0, 0);
            put(1, 0);
            editor.table_command(8);
            editor.copy();
            put(2, 0);
            let n = step(36, 0, 0);
            report.check("a merged row pastes merged", n == 1 && tbl(editor.structured_html()).matches("colspan=\"2\"").count() == 2, || format!("n={n} {}", tbl(editor.structured_html())));
            load();
            put(2, 1);
            step(22, 0, 0);
            copy_row(2);
            put(1, 0);
            step(36, 0, 0);
            report.check("alignment comes with a copied row", field(2, 1, 9).as_deref() == Some("1") && field(2, 1, 10).as_deref() == Some("1"), || format!("{:?} {:?}", field(2, 1, 9), field(2, 1, 10)));

            // Cut rows and columns.
            load();
            put(1, 0);
            let n = step(40, 0, 0);
            report.check("cut row removes it", n == 1 && size() == (2, 2, 1) && text(1, 0).as_deref() == Some("Bob"), || format!("n={n} {:?}", size()));
            let cut = editor.structured_html();
            undo_redo("cut row", &mut report, &cut, &original);
            editor.redo();
            pump(&host, 2);
            put(1, 0);
            let n = step(36, 0, 0);
            report.check("a cut row pastes back", n == 1 && size() == (3, 2, 1) && text(1, 0).as_deref() == Some("Bob") && text(2, 0).as_deref() == Some("Ann"), || format!("n={n} {:?} {}", size(), tbl(editor.structured_html())));
            load();
            put(1, 1);
            let n = step(41, 0, 0);
            report.check("cut column removes it", n == 1 && size() == (3, 1, 1) && text(0, 0).as_deref() == Some("Name"), || format!("n={n} {:?}", size()));
            put(1, 0);
            let n = step(38, 0, 0);
            report.check("a cut column pastes back", n == 1 && size() == (3, 2, 1) && text(1, 1).as_deref() == Some("31"), || format!("n={n} {:?}", size()));
            load();
            editor.set_selection(0, 0);
            report.check("paste outside a table does nothing", editor.table_command(35) == 0 && editor.table_command(40) == 0, || String::new());

            // A row pasted outside a table is not a header row.
            load();
            copy_row(1);
            editor.set_selection(0, 0);
            editor.paste();
            pump(&host, 3);
            let html = editor.structured_html();
            report.check("a row pasted outside a table has no header row", html.matches("<table").count() == 2 && html.matches("<thead>").count() == 1, || html.replace('\n', ""));
            load();
            copy_row(0);
            editor.set_selection(0, 0);
            editor.paste();
            pump(&host, 3);
            let html = editor.structured_html();
            report.check("a copied header row keeps being one", html.matches("<thead>").count() == 2, || html.replace('\n', ""));

            // The readout's fields.
            load();
            range(1, 0, 1, 1);
            step(16, 0, 0);
            report.check("readout: a merged cell says how far it reaches", field(1, 0, 7).as_deref() == Some("2") && field(1, 0, 8).as_deref() == Some("1"), || format!("{:?} {:?}", field(1, 0, 7), field(1, 0, 8)));
            report.check("readout: alignment of a right-aligned cell", field(1, 0, 9).as_deref() == Some("2") && field(1, 0, 10).as_deref() == Some("0"), || format!("{:?} {:?}", field(1, 0, 9), field(1, 0, 10)));
            load();
            report.check("readout: the row header is the first cell of the row", field(1, 1, 11).as_deref() == Some("Ann") && field(1, 0, 11).as_deref() == Some(""), || format!("{:?} {:?}", field(1, 1, 11), field(1, 0, 11)));
            report.check("readout: the column header", field(2, 1, 5).as_deref() == Some("Age"), || format!("{:?}", field(2, 1, 5)));

            // --- go to a cell, the ends of a line, split table, formulas, fill, sort on several columns ---
            load();
            put(1, 0);
            let n = editor.table_action(43, 2, 1);
            report.check("go to row 3, column 2", n == 1 && caret_cell() == (Some(2), Some(1)), || format!("n={n} {:?}", caret_cell()));
            report.check("go to a cell outside the table", editor.table_action(43, 5, 0) == -17 && caret_cell() == (Some(2), Some(1)), || format!("{:?}", caret_cell()));
            editor.table_action(44, 0, 0);
            report.check("first cell in the row", caret_cell() == (Some(2), Some(0)), || format!("{:?}", caret_cell()));
            editor.table_action(45, 0, 0);
            report.check("last cell in the row", caret_cell() == (Some(2), Some(1)), || format!("{:?}", caret_cell()));
            editor.table_action(46, 0, 0);
            report.check("first cell in the column", caret_cell() == (Some(0), Some(1)), || format!("{:?}", caret_cell()));
            editor.table_action(47, 0, 0);
            report.check("last cell in the column", caret_cell() == (Some(2), Some(1)), || format!("{:?}", caret_cell()));
            editor.set_selection(0, 0);
            report.check("go to outside a table does nothing", editor.table_action(43, 1, 1) == 0, || String::new());

            // Split table.
            load();
            let original = editor.structured_html();
            put(2, 0);
            let n = step(48, 0, 0);
            let split = editor.structured_html();
            report.check("split table: Bob's row starts a new table", n == 1 && split.matches("<table").count() == 2 && split.contains("</table>\n<p></p>\n<table>") || split.matches("<table").count() == 2, || split.replace('\n', ""));
            report.check("split table: the first keeps its header and Ann", size() == (2, 2, 1) && text(1, 0).as_deref() == Some("Ann"), || format!("{:?}", size()));
            let plain = |h: &str| h.replace('\n', "");
            report.check("split table: the second has Bob only", plain(&split).contains("<td><p>Bob</p></td><td><p>42</p></td></tr></tbody></table>") || plain(&split).contains("<td><p>Bob</p></td><td><p>42</p></td></tr></table>"), || plain(&split));
            report.check("split table: the cursor is in the paragraph between", editor.table_cell_at(editor.selection().0).is_empty(), || format!("{:?}", editor.selection()));
            undo_redo("split table", &mut report, &split, &original);
            load();
            put(0, 0);
            report.check("split table in the first row is refused", editor.table_action(48, 0, 0) == -3, || String::new());
            load();
            put(1, 0);
            let n = step(48, 0, 0);
            report.check("split table below the header", n == 2 && size() == (1, 2, 1), || format!("n={n} {:?}", size()));

            // Table properties: title, description, first column as headers.
            load();
            put(1, 0);
            let before_props = editor.structured_html();
            let n = editor.set_table_properties("Ages & names", "Who is how old", true, -1, -1, -1);
            let html = editor.structured_html();
            report.check("properties: set", n == 1 && html.contains("<table title=\"Who is how old\">") && html.contains("<caption>Ages &amp; names</caption>"), || html.replace('\n', ""));
            report.check("properties: the first column's body cells are row headers", html.replace('\n', "").contains("<th scope=\"row\"><p style=\"text-align:right\"><i>Ann</i></p></th>") && !html.contains("<th scope=\"row\"><p><b>Name"), || html.replace('\n', ""));
            report.check("properties: read back in the cell info", field(1, 1, 12).as_deref() == Some("Ages & names") && field(1, 1, 13).as_deref() == Some("Who is how old") && field(1, 1, 14).as_deref() == Some("1"), || format!("{:?}", editor.table_cell_at(editor.selection().0)));
            let with_props = editor.structured_html();
            undo_redo("table properties", &mut report, &with_props, &before_props);
            let n = editor.set_table_properties("", "", false, 0, -1, -1);
            let html = editor.structured_html();
            report.check("properties: cleared, header rows set", n == 1 && !html.contains("<caption>") && !html.contains("title=") && !html.contains("<thead>"), || html.replace('\n', ""));
            report.check("properties: too many header rows", editor.set_table_properties("", "", false, 99, -1, -1) == -3, || String::new());
            put(0, 0);
            editor.set_selection(editor.document_length(), editor.document_length());
            report.check("properties: outside a table does nothing", editor.set_table_properties("x", "y", false, -1, -1, -1) == 0, || String::new());
            // Loaded from the app's HTML: the comment carries them in.
            editor.load_html_document("<html><body><p>Before</p><table border=\"1\"><tr><td>A</td><td>B</td></tr><tr><td>C</td><td>D</td></tr></table><p>Mid</p><table><tr><td>E</td></tr></table><!--smqh-tables:Sales%20%26%20costs|By%20month|1,||0--></body></html>", &[]).unwrap();
            pump(&host, 3);
            let html = editor.structured_html();
            report.check("properties: loaded from the document", html.contains("<table title=\"By month\">") && html.contains("<caption>Sales &amp; costs</caption>") && html.replace('\n', "").contains("<th scope=\"row\"><p>C</p></th>") && html.matches("<caption>").count() == 1, || html.replace('\n', ""));

            // Look: column widths, alignment, borders, shading.
            load();
            put(1, 1);
            let original = editor.structured_html();
            let n = step(61, 2880, 0);
            let html = editor.structured_html();
            report.check("width: the column is 144 points wide", n == 1 && html.contains("<colgroup><col/><col style=\"width:144pt\"/></colgroup>") && field(1, 1, 15).as_deref() == Some("2880") && field(1, 0, 15).as_deref() == Some("0"), || format!("n={n} {} {:?}", html.replace('\n', ""), field(1, 1, 15)));
            undo_redo("width", &mut report, &html, &original);
            let n = step(62, 0, 0);
            let html = editor.structured_html();
            report.check("distribute: the two columns the same width", n == 2 && html.matches("<col style=\"width:").count() == 2 && field(1, 0, 15) == field(1, 1, 15) && field(1, 0, 15).as_deref() != Some("0"), || format!("n={n} {}", html.replace('\n', "")));
            let n = step(63, 0, 0);
            report.check("autofit: no widths left", n == 2 && !editor.structured_html().contains("<colgroup>"), || editor.structured_html().replace('\n', ""));
            let before = editor.structured_html();
            let n = step(64, 1, 0);
            let html = editor.structured_html();
            report.check("align: centred", n == 1 && html.contains("margin-left:auto;margin-right:auto") && field(1, 0, 16).as_deref() == Some("1"), || html.replace('\n', ""));
            undo_redo("align", &mut report, &html, &before);
            let n = step(64, 2, 0);
            report.check("align: right", n == 1 && editor.structured_html().contains("style=\"margin-left:auto\"") && field(1, 0, 16).as_deref() == Some("2"), || editor.structured_html().replace('\n', ""));
            step(64, 0, 0);
            report.check("align: left again says nothing", !editor.structured_html().contains("margin-left"), || editor.structured_html().replace('\n', ""));
            let before = editor.structured_html();
            let n = step(65, 0, 0);
            let html = editor.structured_html();
            report.check("borders: off", n == 1 && html.contains("<table border=\"0\"") && field(1, 0, 17).as_deref() == Some("0"), || html.replace('\n', ""));
            undo_redo("borders", &mut report, &html, &before);
            step(65, 1, 0);
            report.check("borders: on again", !editor.structured_html().contains("border=\"0\"") && field(1, 0, 17).as_deref() == Some("1"), || editor.structured_html().replace('\n', ""));
            let before = editor.structured_html();
            let n = step(66, 0xFFFFCC, 0);
            let html = editor.structured_html();
            report.check("shading: one cell yellow", n == 1 && html.matches("background-color:#FFFFCC").count() == 1 && field(1, 1, 18).as_deref() == Some("FFFFCC") && field(1, 0, 18).as_deref() == Some(""), || html.replace('\n', ""));
            undo_redo("shading", &mut report, &html, &before);
            range(1, 0, 2, 1);
            let n = step(66, 0xCCE5FF, 0);
            report.check("shading: a block of cells", n == 4 && editor.structured_html().matches("background-color:#CCE5FF").count() == 4, || format!("n={n} {}", editor.structured_html().replace('\n', "")));
            let n = step(66, -1, 0);
            report.check("shading: taken off", n == 4 && !editor.structured_html().contains("background-color"), || editor.structured_html().replace('\n', ""));
            // Loaded: the comment carries the widths, alignment and borders; bgcolor the shading.
            editor.load_html_document("<html><body><table border=\"1\"><tr><td bgcolor=\"#CCE5FF\">A</td><td>B</td></tr></table><!--smqh-tables:||0|2880;0|1|1--></body></html>", &[]).unwrap();
            pump(&host, 3);
            let html = editor.structured_html();
            report.check("look: loaded from the document", html.contains("<table border=\"0\" style=\"margin-left:auto;margin-right:auto\">") && html.contains("<colgroup><col style=\"width:144pt\"/><col/></colgroup>") && html.contains("background-color:#CCE5FF"), || html.replace('\n', ""));

            // Formulas.
            let numbers = || {
                editor.load_html_document("<table><thead><tr><td>N</td><td>M</td></tr></thead><tbody><tr><td>10</td><td>1</td></tr><tr><td>20</td><td>2</td></tr><tr><td>30</td><td>4</td></tr><tr><td></td><td></td></tr></tbody></table>", &[]).ok();
                pump(&host, 3);
            };
            for (what, expect, name) in [(33, "60", "sum"), (50, "20", "average"), (52, "3", "count"), (54, "10", "minimum"), (56, "30", "maximum")] {
                numbers();
                put(4, 0);
                let n = step(what, 0, 0);
                report.check(&format!("formula: {name} of the cells above"), n == 3 && text(4, 0).as_deref() == Some(expect), || format!("n={n} {:?}", text(4, 0)));
            }
            numbers();
            put(4, 1);
            step(50, 0, 0);
            report.check("formula: average with a fraction", text(4, 1).as_deref() == Some("2.333333"), || format!("{:?}", text(4, 1)));
            numbers();
            put(2, 1);
            report.check("formula: average to the left", { step(51, 0, 0) } == 1 && text(2, 1).as_deref() == Some("20"), || format!("{:?}", text(2, 1)));
            numbers();
            put(4, 0);
            report.check("formula: no numbers is refused", { put(0, 0); step(50, 0, 0) } == -7, || String::new());

            // Fill down and right.
            load();
            range(1, 0, 2, 0);
            let n = step(58, 0, 0);
            report.check("fill down", n == 1 && text(2, 0).as_deref() == Some("Ann"), || format!("n={n} {:?}", text(2, 0)));
            load();
            put(2, 1);
            let n = step(58, 0, 0);
            report.check("fill down in one cell copies the cell above", n == 1 && text(2, 1).as_deref() == Some("31"), || format!("n={n} {:?}", text(2, 1)));
            load();
            range(1, 0, 1, 1);
            let n = step(59, 0, 0);
            report.check("fill right", n == 1 && text(1, 1).as_deref() == Some("Ann"), || format!("n={n} {:?}", text(1, 1)));
            load();
            put(0, 0);
            report.check("fill right in the first column is refused", step(59, 0, 0) == -16, || String::new());
            load();
            put(1, 0);
            let changed_before = editor.structured_html();
            range(1, 0, 2, 0);
            step(58, 0, 0);
            editor.undo();
            pump(&host, 2);
            report.check("fill down: one undo", editor.structured_html() == changed_before, || tbl(editor.structured_html()));

            // Sort on several columns and on selected rows.
            let people = || {
                editor.load_html_document("<table><thead><tr><td>Name</td><td>N</td></tr></thead><tbody><tr><td>B</td><td>1</td></tr><tr><td>A</td><td>2</td></tr><tr><td>A</td><td>10</td></tr><tr><td>A</td><td>1</td></tr></tbody></table>", &[]).ok();
                pump(&host, 3);
            };
            people();
            put(1, 0);
            // Keys: column 1 ascending as text, then column 2 ascending as numbers.
            let n = step(30, 0 | (2 << 8), 8);
            let order: Vec<String> = (1..5).map(|r| format!("{}{}", text(r, 0).unwrap_or_default(), text(r, 1).unwrap_or_default())).collect();
            report.check("sort on two columns", n == 4 && order == ["A1", "A2", "A10", "B1"], || format!("n={n} {order:?}"));
            people();
            put(1, 0);
            step(30, 0 | (2 << 8), 4 | 8);
            let order: Vec<String> = (1..5).map(|r| format!("{}{}", text(r, 0).unwrap_or_default(), text(r, 1).unwrap_or_default())).collect();
            report.check("sort on two columns, the second descending", order == ["A10", "A2", "A1", "B1"], || format!("{order:?}"));
            people();
            range(2, 0, 4, 1);
            let n = step(30, 1, 2 | 64);
            let order: Vec<String> = (1..5).map(|r| format!("{}{}", text(r, 0).unwrap_or_default(), text(r, 1).unwrap_or_default())).collect();
            report.check("sort of the selected rows only", n == 3 && order == ["B1", "A1", "A2", "A10"], || format!("n={n} {order:?}"));

            // A table nested in a cell: the editor shows it as the cell's text, in order.
            editor.load_html_document("<table><tr><td>a<table><tr><td>x</td><td>y</td></tr></table>b</td><td>c</td></tr></table>", &[]).ok();
            pump(&host, 3);
            let nested = editor.structured_html().replace('\n', "");
            report.check("a nested table is shown as its text inside the cell", nested.contains("<td><p>a</p><p>x</p><p>y</p><p>b</p></td><td><p>c</p></td>") && nested.matches("<table").count() == 1, || nested.clone());
            // Everything outside a table.
            editor.set_selection(0, 0);
            for what in [16, 17, 18, 26, 27, 28, 30, 31, 32, 33, 34] {
                report.check(&format!("command {what} outside a table does nothing"), editor.table_action(what, 0, 0) == 0, || String::new());
            }
        }
        STATE.with(|st| { *st.borrow_mut() = None; });
        drop(editor);
        let _ = DestroyWindow(host_hwnd);
        PostQuitMessage(0);
        pump(&host, 3);

        println!();
        println!("=== Results: {}/{} passed ===",
            report.passed, report.passed + report.failed);

        if report.failed == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}
