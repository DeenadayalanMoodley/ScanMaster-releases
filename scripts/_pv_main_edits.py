"""Applies the page viewer's edits to main.rs (and the keyboard manager's command list) bytewise.

    python scripts\\_pv_main_edits.py <main.rs> [<keyboard_manager.rs>]

Used while developing the page viewer so the same edits can be applied to a clean copy of the file
(when other work is waiting in the same file). Each anchor must occur exactly once.
"""
import sys


def edit(data: bytes, old: str, new: str) -> bytes:
    o = old.encode("utf-8")
    n = new.encode("utf-8")
    if data.count(o) != 1:
        raise SystemExit(f"anchor found {data.count(o)} times: {old[:70]!r}")
    return data.replace(o, n)


def main_rs(d: bytes) -> bytes:
    d = edit(d, "const ID_VIEW_TWO_PAGES: usize = 1225;\n",
             "const ID_VIEW_TWO_PAGES: usize = 1225;\n"
             "// The page picture's own zoom (View > Picture ...) and its divider.\n"
             "const ID_VIEW_PICTURE_FIT_PAGE: usize = 1226;\n"
             "const ID_VIEW_PICTURE_FIT_WIDTH: usize = 1227;\n"
             "const ID_VIEW_PICTURE_ZOOM_IN: usize = 1228;\n"
             "const ID_VIEW_PICTURE_ZOOM_OUT: usize = 1229;\n"
             "const ID_VIEW_PICTURE_SPLIT: usize = 1230;\n")
    d = edit(d, "    static PAGE_VIEW_MODE: std::cell::Cell<PageViewMode> = const { std::cell::Cell::new(PageViewMode::TextOnly) };\n",
             "    static PAGE_VIEW_MODE: std::cell::Cell<PageViewMode> = const { std::cell::Cell::new(PageViewMode::TextOnly) };\n"
             "    /// The page viewer's share of the width beside the text in Both view (percent), set by its divider.\n"
             "    static PAGE_VIEWER_PCT: std::cell::Cell<i32> = const { std::cell::Cell::new(page_viewer::DEFAULT_WIDTH_PCT) };\n"
             "    /// The user chose a view (View > Text Only, Image Only or Both, or the viewer's Hide picture button):\n"
             "    /// from then on the viewer no longer shows or hides itself when a document with scanned pages is shown.\n"
             "    static PAGE_VIEW_CHOSEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };\n"
             "    /// The viewer was shown by the program (a scanned document), not chosen.\n"
             "    static PAGE_VIEW_AUTO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };\n")
    d = edit(d, "            two_pages: ID_VIEW_TWO_PAGES,\n        },",
             "            two_pages: ID_VIEW_TWO_PAGES,\n"
             "            fit_page: ID_VIEW_PICTURE_FIT_PAGE,\n"
             "            fit_width: ID_VIEW_PICTURE_FIT_WIDTH,\n"
             "            zoom_in: ID_VIEW_PICTURE_ZOOM_IN,\n"
             "            zoom_out: ID_VIEW_PICTURE_ZOOM_OUT,\n"
             "            hide: ID_VIEW_TEXT_ONLY,\n"
             "            split_changed: ID_VIEW_PICTURE_SPLIT,\n"
             "        },")
    d = edit(d, "        PageViewMode::Both => (available * 2 / 5).max(PAGE_IMAGE_PANEL_WIDTH.min(available / 2)).min(available.max(0)),\n",
             "        PageViewMode::Both => page_viewer::width_for(available, PAGE_VIEWER_PCT.with(std::cell::Cell::get)).max(PAGE_IMAGE_PANEL_WIDTH.min(available / 2)).min(available.max(0)),\n")
    d = edit(d, '        append_str(view_menu, ID_VIEW_TWO_PAGES, "T&wo Pages Side by Side");\n',
             '        append_str(view_menu, ID_VIEW_TWO_PAGES, "T&wo Pages Side by Side");\n'
             '        append_str(view_menu, ID_VIEW_PICTURE_FIT_PAGE, "Picture: Fit &Page");\n'
             '        append_str(view_menu, ID_VIEW_PICTURE_FIT_WIDTH, "Picture: Fit Wi&dth");\n'
             '        append_str(view_menu, ID_VIEW_PICTURE_ZOOM_IN, "Picture: Zoom I&n");\n'
             '        append_str(view_menu, ID_VIEW_PICTURE_ZOOM_OUT, "Picture: Zoom Ou&t");\n')
    d = edit(d, '("view.two_pages", ID_VIEW_TWO_PAGES),\n',
             '("view.two_pages", ID_VIEW_TWO_PAGES),\n'
             '    ("view.picture_fit_page", ID_VIEW_PICTURE_FIT_PAGE), ("view.picture_fit_width", ID_VIEW_PICTURE_FIT_WIDTH),\n'
             '    ("view.picture_zoom_in", ID_VIEW_PICTURE_ZOOM_IN), ("view.picture_zoom_out", ID_VIEW_PICTURE_ZOOM_OUT),\n')
    d = edit(d, "        ID_VIEW_TEXT_ONLY => set_page_view_mode(hwnd, PageViewMode::TextOnly),\n"
                "        ID_VIEW_IMAGE_ONLY => set_page_view_mode(hwnd, PageViewMode::ImageOnly),\n"
                "        ID_VIEW_BOTH => set_page_view_mode(hwnd, PageViewMode::Both),\n",
             "        ID_VIEW_TEXT_ONLY => choose_page_view_mode(hwnd, PageViewMode::TextOnly),\n"
             "        ID_VIEW_IMAGE_ONLY => choose_page_view_mode(hwnd, PageViewMode::ImageOnly),\n"
             "        ID_VIEW_BOTH => choose_page_view_mode(hwnd, PageViewMode::Both),\n"
             "        ID_VIEW_PICTURE_FIT_PAGE => picture_zoom(hwnd, PictureZoom::FitPage),\n"
             "        ID_VIEW_PICTURE_FIT_WIDTH => picture_zoom(hwnd, PictureZoom::FitWidth),\n"
             "        ID_VIEW_PICTURE_ZOOM_IN => picture_zoom(hwnd, PictureZoom::In),\n"
             "        ID_VIEW_PICTURE_ZOOM_OUT => picture_zoom(hwnd, PictureZoom::Out),\n"
             "        ID_VIEW_PICTURE_SPLIT => picture_split_changed(hwnd),\n")
    # Startup: the saved choice and divider.
    d = edit(d, '    let saved_mode = match db.get_setting("prefs.page_view_mode").as_deref() {\n'
                '        Some("image") => PageViewMode::ImageOnly,\n'
                '        Some("both") => PageViewMode::Both,\n'
                '        _ => PageViewMode::TextOnly,\n'
                '    };\n'
                '    set_page_view_mode(hwnd, saved_mode);\n',
             '    let saved_mode = match db.get_setting("prefs.page_view_mode").as_deref() {\n'
             '        Some("image") => PageViewMode::ImageOnly,\n'
             '        Some("both") => PageViewMode::Both,\n'
             '        _ => PageViewMode::TextOnly,\n'
             '    };\n'
             '    // A saved Image Only or Both was chosen by the user; a saved Text Only is also what older versions\n'
             '    // wrote at every start, so it is not taken as a choice (a scanned document shows its pictures once).\n'
             '    PAGE_VIEW_CHOSEN.with(|c| c.set(db.get_setting_bool("prefs.page_view_chosen", false) || saved_mode != PageViewMode::TextOnly));\n'
             '    if let Some(pct) = db.get_setting("prefs.page_viewer_width_pct").and_then(|v| v.trim().parse::<i32>().ok()) {\n'
             '        PAGE_VIEWER_PCT.with(|c| c.set(pct.clamp(page_viewer::MIN_WIDTH_PCT, page_viewer::MAX_WIDTH_PCT)));\n'
             '    }\n'
             '    set_page_view_mode_inner(hwnd, saved_mode, false);\n')
    # set_page_view_mode: split into the user's choice and the program's.
    d = edit(d, "fn set_page_view_mode(hwnd: HWND, mode: PageViewMode) {\n    PAGE_VIEW_MODE.with(|c| c.set(mode));\n",
             "fn set_page_view_mode(hwnd: HWND, mode: PageViewMode) {\n    set_page_view_mode_inner(hwnd, mode, true);\n}\n\n"
             "/// The user's own choice (the View menu or the viewer's Hide picture button): kept, and from now on\n"
             "/// the viewer stays as chosen.\n"
             "fn choose_page_view_mode(hwnd: HWND, mode: PageViewMode) {\n"
             "    PAGE_VIEW_CHOSEN.with(|c| c.set(true));\n"
             "    PAGE_VIEW_AUTO.with(|c| c.set(false));\n"
             "    if let Some(db) = preferences_db_for_dialogs() {\n"
             "        let _ = db.set_setting_bool(\"prefs.page_view_chosen\", true);\n"
             "    }\n"
             "    set_page_view_mode_inner(hwnd, mode, true);\n"
             "    announce_for_screen_reader(match mode {\n"
             "        PageViewMode::TextOnly => \"Text only.\",\n"
             "        PageViewMode::ImageOnly => \"Page picture only.\",\n"
             "        PageViewMode::Both => \"Text and page picture side by side.\",\n"
             "    }.to_string());\n"
             "}\n\n"
             "/// Whether the active document has a scanned picture for any of its pages.\n"
             "fn active_document_has_page_images() -> bool {\n"
             "    with_active_tab(|t| t.document.as_ref().is_some_and(|d| d.pages.iter().any(|p| p.image_path.as_ref().is_some_and(|k| d.image_data.contains_key(k))))).unwrap_or(false)\n"
             "}\n\n"
             "/// A document with scanned pages shows its pictures beside the text, unless the user chose otherwise;\n"
             "/// one without any takes the viewer away again if the program was the one that showed it.\n"
             "fn auto_page_view(hwnd: HWND) {\n"
             "    if PAGE_VIEW_CHOSEN.with(std::cell::Cell::get) {\n"
             "        return;\n"
             "    }\n"
             "    let has = active_document_has_page_images();\n"
             "    let mode = PAGE_VIEW_MODE.with(std::cell::Cell::get);\n"
             "    if has && mode == PageViewMode::TextOnly {\n"
             "        PAGE_VIEW_AUTO.with(|c| c.set(true));\n"
             "        set_page_view_mode_inner(hwnd, PageViewMode::Both, false);\n"
             "    } else if !has && mode == PageViewMode::Both && PAGE_VIEW_AUTO.with(std::cell::Cell::get) {\n"
             "        set_page_view_mode_inner(hwnd, PageViewMode::TextOnly, false);\n"
             "    }\n"
             "}\n\n"
             "enum PictureZoom {\n    FitPage,\n    FitWidth,\n    In,\n    Out,\n}\n\n"
             "/// View > Picture: Fit Page / Fit Width / Zoom In / Zoom Out, and the viewer's buttons.\n"
             "fn picture_zoom(hwnd: HWND, what: PictureZoom) {\n"
             "    let _ = hwnd;\n"
             "    let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) else { return };\n"
             "    if PAGE_VIEW_MODE.with(std::cell::Cell::get) == PageViewMode::TextOnly {\n"
             "        announce_for_screen_reader(\"The page picture is hidden. Choose View, Both, to show it.\".to_string());\n"
             "        return;\n"
             "    }\n"
             "    let said = match what {\n"
             "        PictureZoom::FitPage => {\n"
             "            page_viewer::set_zoom(panel, page_viewer::Zoom::FitPage);\n"
             "            \"Picture fits the page.\".to_string()\n"
             "        }\n"
             "        PictureZoom::FitWidth => {\n"
             "            page_viewer::set_zoom(panel, page_viewer::Zoom::FitWidth);\n"
             "            \"Picture fits the width.\".to_string()\n"
             "        }\n"
             "        PictureZoom::In => page_viewer::zoom_step(panel, true),\n"
             "        PictureZoom::Out => page_viewer::zoom_step(panel, false),\n"
             "    };\n"
             "    announce_for_screen_reader(said);\n"
             "}\n\n"
             "/// The width the text and the page viewer share (everything but the outline and styles panes).\n"
             "fn page_viewer_shared_width(hwnd: HWND) -> i32 {\n"
             "    let mut client = RECT::default();\n"
             "    unsafe {\n"
             "        let _ = GetClientRect(hwnd, &mut client);\n"
             "    }\n"
             "    let w = client.right - client.left;\n"
             "    (w - outline_pane_width(hwnd, w) - styles_panel_width(hwnd, w)).max(0)\n"
             "}\n\n"
             "/// The viewer's divider was dragged or moved with the arrow keys.\n"
             "fn picture_split_changed(hwnd: HWND) {\n"
             "    use page_viewer::SplitRequest;\n"
             "    let Some(request) = page_viewer::take_split_request() else { return };\n"
             "    if PAGE_VIEW_MODE.with(std::cell::Cell::get) != PageViewMode::Both {\n"
             "        return;\n"
             "    }\n"
             "    let current = PAGE_VIEWER_PCT.with(std::cell::Cell::get);\n"
             "    let wanted = match request {\n"
             "        SplitRequest::Width(px) => page_viewer::pct_for(page_viewer_shared_width(hwnd), px),\n"
             "        SplitRequest::Step(d) => (current + d).clamp(page_viewer::MIN_WIDTH_PCT, page_viewer::MAX_WIDTH_PCT),\n"
             "        SplitRequest::Reset => page_viewer::DEFAULT_WIDTH_PCT,\n"
             "    };\n"
             "    if wanted == current {\n"
             "        return;\n"
             "    }\n"
             "    PAGE_VIEWER_PCT.with(|c| c.set(wanted));\n"
             "    reflow_layout(hwnd);\n"
             "    if let Some(db) = preferences_db_for_dialogs() {\n"
             "        let _ = db.set_setting(\"prefs.page_viewer_width_pct\", &wanted.to_string());\n"
             "    }\n"
             "    if !matches!(request, SplitRequest::Width(_)) {\n"
             "        announce_for_screen_reader(format!(\"Page picture takes {wanted} percent of the width.\"));\n"
             "    }\n"
             "}\n\n"
             "fn set_page_view_mode_inner(hwnd: HWND, mode: PageViewMode, persist: bool) {\n"
             "    PAGE_VIEW_MODE.with(|c| c.set(mode));\n"
             "    if let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) {\n"
             "        page_viewer::set_splittable(panel, mode == PageViewMode::Both);\n"
             "    }\n")
    d = edit(d, '    let key = match mode { PageViewMode::TextOnly => "text", PageViewMode::ImageOnly => "image", PageViewMode::Both => "both" };\n'
                '    if let Some(db) = preferences_db_for_dialogs() {\n        let _ = db.set_setting("prefs.page_view_mode", key);\n    }\n',
             '    let key = match mode { PageViewMode::TextOnly => "text", PageViewMode::ImageOnly => "image", PageViewMode::Both => "both" };\n'
             '    if persist {\n'
             '        if let Some(db) = preferences_db_for_dialogs() {\n            let _ = db.set_setting("prefs.page_view_mode", key);\n        }\n'
             '    }\n')
    # The auto check, at the start of the viewer's refresh.
    d = edit(d, "fn refresh_page_image_panel() {\n    let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) else { return };\n",
             "fn refresh_page_image_panel() {\n    let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) else { return };\n"
             "    if let Some(main) = MAIN_HWND.with(|c| *c.borrow()) {\n"
             "        auto_page_view(main);\n"
             "    }\n")
    return d


def keyboard_manager_rs(d: bytes) -> bytes:
    return edit(d, '    ("view.two_pages", "", "Two pages side by side", "View"),\n',
                '    ("view.two_pages", "", "Two pages side by side", "View"),\n'
                '    ("view.picture_fit_page", "", "Page picture: fit the page", "View"),\n'
                '    ("view.picture_fit_width", "", "Page picture: fit the width", "View"),\n'
                '    ("view.picture_zoom_in", "", "Page picture: zoom in", "View"),\n'
                '    ("view.picture_zoom_out", "", "Page picture: zoom out", "View"),\n')


if __name__ == "__main__":
    path = sys.argv[1]
    data = open(path, "rb").read()
    crlf = b"\r\n" in data
    if crlf:
        data = data.replace(b"\r\n", b"\n")
    data = main_rs(data)
    if crlf:
        data = data.replace(b"\n", b"\r\n")
    open(path, "wb").write(data)
    if len(sys.argv) > 2:
        p2 = sys.argv[2]
        d2 = open(p2, "rb").read()
        crlf2 = b"\r\n" in d2
        if crlf2:
            d2 = d2.replace(b"\r\n", b"\n")
        d2 = keyboard_manager_rs(d2)
        if crlf2:
            d2 = d2.replace(b"\n", b"\r\n")
        open(p2, "wb").write(d2)
    print("ok")
