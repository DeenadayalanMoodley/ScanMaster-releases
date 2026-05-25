"""Scan Master main window frame.

Responsibilities:
- Compose the notebook (multi-tab documents), toolbars, page sidebar, and status bar.
- Own all menu/toolbar event handlers.
- Route all document operations through _get_active_view() / _get_active_editor().
- Persist view preferences and window geometry via SQLite.
- Update the frame title to reflect the active document and dirty state.
- Update the status bar on caret movement, zoom change, and page navigation.

Layout strategy::

    wx.Frame
    ├─ wx.StatusBar          (SetStatusBar — positioned by frame)
    └─ wx.Panel (main_panel)
       └─ wx.BoxSizer (vertical)
          ├─ wx.ToolBar  Standard toolbar
          ├─ wx.ToolBar  Formatting toolbar
          └─ wx.SplitterWindow
             ├─ PageSidebar (left, hideable)
             └─ wx.aui.AuiNotebook (right, fills remaining)
                └─ DocumentView  (one per open document)
"""

import os
import threading
import wx
import wx.adv
import wx.aui
import wx.html

from scan_master.app              import APP_NAME
from scan_master                  import ids as ID
from scan_master.db               import get_db
from scan_master.keyboard_manager import KeyboardManager
from scan_master.document         import ScanMasterDocument
from scan_master.document_view    import DocumentView
from scan_master.page_sidebar     import PageSidebar
from scan_master.statusbar        import ScanMasterStatusBar
from scan_master.menubar          import build_menubar
from scan_master.toolbar          import build_standard_toolbar, build_formatting_toolbar
from scan_master.styles           import StyleRegistry
from scan_master.dialogs          import (
    ParagraphDialog,
    StylesDialog,
    TableDialog,
    HyperlinkDialog,
    SymbolDialog,
    NoteDialog,
    WordCountDialog,
    SpellCheckDialog,
    PreferencesDialog,
    HeaderFooterDialog,
    BulletsNumberingDialog,
    SpeechSettingsDialog,
    ScanDialog,
    CameraDialog,
    AutocorrectDialog,
    DictionaryLookupDialog,
    GrammarResultsDialog,
    AIAssistantDialog,
    PdfImportDialog,
    OcrRunnerDialog,
)
from scan_master.printing         import ScanMasterPrintout
from scan_master.speech_engine    import SAPIEngine
from scan_master.autocorrect      import AutocorrectManager

IMPORT_WILDCARD = (
    "All Supported (*.smdx;*.smf;*.rtf;*.txt;*.docx;*.odt;*.html;*.htm;*.pdf;*.epub;*.md;*.zip)|"
    "*.smdx;*.smf;*.rtf;*.txt;*.docx;*.odt;*.html;*.htm;*.pdf;*.epub;*.md;*.zip|"
    "Scan Master XML Document (*.smdx)|*.smdx|"
    "Legacy Scan Master Document (*.smf)|*.smf|"
    "Rich Text Format (*.rtf)|*.rtf|"
    "Plain Text (*.txt)|*.txt|"
    "Word Document (*.docx;*.doc)|*.docx;*.doc|"
    "OpenDocument Text (*.odt)|*.odt|"
    "HTML (*.html;*.htm)|*.html;*.htm|"
    "PDF (*.pdf)|*.pdf|"
    "EPUB eBook (*.epub)|*.epub|"
    "Markdown (*.md)|*.md|"
    "ZIP Archive (*.zip)|*.zip|"
    "All files (*.*)|*.*"
)

EXPORT_WILDCARD = (
    "Scan Master XML Document (*.smdx)|*.smdx|"
    "Legacy Scan Master Document (*.smf)|*.smf|"
    "EPUB eBook (*.epub)|*.epub|"
    "Rich Text Format (*.rtf)|*.rtf|"
    "Plain Text (*.txt)|*.txt|"
    "Markdown (*.md)|*.md|"
    "Word Document (*.docx)|*.docx|"
    "OpenDocument Text (*.odt)|*.odt|"
    "HTML (*.html)|*.html|"
    "PDF (*.pdf)|*.pdf|"
    "All files (*.*)|*.*"
)

# Keep old name as alias so any remaining references still resolve.
FILE_WILDCARD = IMPORT_WILDCARD

# Navigation key codes that trigger "speech follows focus" when reading is active.
_NAV_KEYS: frozenset = frozenset({
    wx.WXK_LEFT, wx.WXK_RIGHT, wx.WXK_UP, wx.WXK_DOWN,
    wx.WXK_PAGEUP, wx.WXK_PAGEDOWN, wx.WXK_HOME, wx.WXK_END,
    wx.WXK_NUMPAD_LEFT, wx.WXK_NUMPAD_RIGHT,
    wx.WXK_NUMPAD_UP,   wx.WXK_NUMPAD_DOWN,
    wx.WXK_NUMPAD_PAGEUP, wx.WXK_NUMPAD_PAGEDOWN,
    wx.WXK_NUMPAD_HOME,  wx.WXK_NUMPAD_END,
})

INITIAL_WIDTH  = 1024
INITIAL_HEIGHT = 720


class MainFrame(wx.Frame):
    """Top-level application window for Scan Master."""

    def __init__(self) -> None:
        super().__init__(None, title=APP_NAME,
                         size=wx.Size(INITIAL_WIDTH, INITIAL_HEIGHT))

        self._find_data: wx.FindReplaceData | None = None
        self._find_dlg:  wx.FindReplaceDialog | None = None
        self._alt_pending: bool = False
        self._untitled_counter: int = 0
        self._page_marker:    tuple | None = None   # (page_index, char_pos)
        self._selected_pages: list[int]  = []      # 0-based page indices; empty = none

        # Page setup data persists across print/preview calls within a session.
        self._page_setup_data = wx.PageSetupDialogData()
        self._page_setup_data.SetMarginTopLeft(wx.Point(25, 25))
        self._page_setup_data.SetMarginBottomRight(wx.Point(25, 25))

        self._db = get_db()

        # Speech engine — initialised eagerly; graceful no-op if SAPI absent.
        self._speech = SAPIEngine.get_instance()
        self._speech.initialize(self._db)
        # Wire word-boundary callback so the cursor follows speech.
        self._speech.on_word_boundary = self._on_speech_word_boundary

        # Autocorrect engine.
        self._autocorrect = AutocorrectManager(self._db)

        self._file_history = wx.FileHistory(maxFiles=20)
        for path in reversed(self._db.get_recent_files()):
            self._file_history.AddFileToHistory(path)

        self._style_registry = StyleRegistry()
        self._keyboard_manager = KeyboardManager()

        self._build_ui()
        self._restore_view_prefs()
        self._restore_window_geometry()

        self._keyboard_manager.wire(self)

        self.Bind(wx.EVT_CLOSE,     self._on_close)
        self.Bind(wx.EVT_CHAR_HOOK, self._on_char_hook)

        wx.CallAfter(self._finish_startup)

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        self._statusbar = ScanMasterStatusBar(self)
        self.SetStatusBar(self._statusbar)

        self._main_panel = wx.Panel(self)

        self._tb_standard   = build_standard_toolbar(self._main_panel, self)
        self._tb_formatting = build_formatting_toolbar(self._main_panel, self)

        # Sidebar + notebook splitter
        self._splitter = wx.SplitterWindow(
            self._main_panel,
            style=wx.SP_LIVE_UPDATE | wx.SP_NOBORDER,
        )
        self._splitter.SetMinimumPaneSize(80)

        self._sidebar = PageSidebar(self._splitter)

        self._notebook = wx.aui.AuiNotebook(
            self._splitter,
            style=(wx.aui.AUI_NB_DEFAULT_STYLE
                   | wx.aui.AUI_NB_CLOSE_ON_ALL_TABS
                   | wx.aui.AUI_NB_TAB_MOVE),
        )

        self._splitter.SplitVertically(self._sidebar, self._notebook, 145)

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(self._tb_standard,   0, wx.EXPAND)
        sizer.Add(self._tb_formatting, 0, wx.EXPAND)
        sizer.Add(self._splitter,      1, wx.EXPAND)
        self._main_panel.SetSizer(sizer)

        mb = build_menubar(self, self._file_history)
        self.SetMenuBar(mb)

        # Create initial blank tab
        self._new_tab()

        # Notebook events
        self._notebook.Bind(wx.aui.EVT_AUINOTEBOOK_PAGE_CHANGED,
                            self._on_tab_changed)
        self._notebook.Bind(wx.aui.EVT_AUINOTEBOOK_PAGE_CLOSE,
                            self._on_tab_closing)

        # Toolbar / menu update-UI
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,               id=wx.ID_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,             id=wx.ID_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline,          id=wx.ID_UNDERLINE)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,               id=ID.ID_FORMAT_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,             id=ID.ID_FORMAT_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline,          id=ID.ID_FORMAT_UNDERLINE)
        self.Bind(wx.EVT_UPDATE_UI, self.on_update_ui_superscript,         id=ID.ID_FORMAT_SUPERSCRIPT)
        self.Bind(wx.EVT_UPDATE_UI, self.on_update_ui_subscript,           id=ID.ID_FORMAT_SUBSCRIPT)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_select_marked,      id=ID.ID_EDIT_SELECT_MARKED)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_select_prev_page,   id=ID.ID_EDIT_SELECT_PREV_PAGE)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_select_next_page,   id=ID.ID_EDIT_SELECT_NEXT_PAGE)
        self.Bind(wx.EVT_MENU_OPEN, self._on_menu_open)

        # Find & Replace (modeless dialog fires events on the parent frame)
        self.Bind(wx.EVT_FIND,             self._on_find)
        self.Bind(wx.EVT_FIND_NEXT,        self._on_find)
        self.Bind(wx.EVT_FIND_REPLACE,     self._on_find_replace)
        self.Bind(wx.EVT_FIND_REPLACE_ALL, self._on_find_replace_all)
        self.Bind(wx.EVT_FIND_CLOSE,       self._on_find_close)

        self._update_title()
        self._update_zoom_status()
        self._update_style_choice()

    # ------------------------------------------------------------------
    # Tab management
    # ------------------------------------------------------------------

    def _next_untitled_title(self) -> str:
        self._untitled_counter += 1
        return f"Untitled {self._untitled_counter}"

    def _new_tab(self, document: ScanMasterDocument | None = None) -> DocumentView:
        """Create a new DocumentView tab and return it."""
        if document is None:
            document = ScanMasterDocument(title=self._next_untitled_title())
        view = DocumentView(self._notebook, document)
        title = document.title or "Untitled"
        self._notebook.AddPage(view, title, select=True)
        # Apply user's preferred default zoom (Preferences > General).
        editor = view.get_editor()
        try:
            zoom_pct = self._db.get_setting_int("prefs.default_zoom", 100)
            editor.set_zoom(zoom_pct / 100.0)
        except Exception:
            pass
        # Bind per-editor events so the frame status bar stays in sync.
        editor.Bind(wx.EVT_TEXT,    self._on_text_changed)
        editor.Bind(wx.EVT_LEFT_UP, self._on_caret_moved)
        editor.Bind(wx.EVT_KEY_UP,  self._on_caret_moved)
        editor.Bind(wx.EVT_KEY_UP,  self._on_editor_key_up)
        # Wire sidebar
        self._sidebar.set_document_view(view)
        self._sidebar.refresh(document)
        doc = view.get_document()
        self._statusbar.set_page(doc.current_page_index + 1, doc.page_count)
        editor.SetFocus()
        return view

    def _close_tab(self) -> None:
        """Close the active tab after prompting for unsaved changes."""
        idx = self._notebook.GetSelection()
        if idx == wx.NOT_FOUND:
            return
        view = self._notebook.GetPage(idx)
        if not isinstance(view, DocumentView):
            self._notebook.DeletePage(idx)
            return
        view.save_current_page()
        doc = view.get_document()
        if doc.is_dirty() or view.get_editor().IsModified():
            name = doc.title or "Untitled"
            result = wx.MessageBox(
                f'Save changes to "{name}"?',
                APP_NAME,
                wx.YES_NO | wx.CANCEL | wx.ICON_QUESTION,
                self,
            )
            if result == wx.CANCEL:
                return
            if result == wx.YES:
                if not self._do_save_view(view):
                    return
        self._notebook.DeletePage(idx)
        if self._notebook.GetPageCount() == 0:
            self._new_tab()
        self._update_title()

    def _get_active_view(self) -> DocumentView | None:
        idx = self._notebook.GetSelection()
        if idx == wx.NOT_FOUND:
            return None
        page = self._notebook.GetPage(idx)
        return page if isinstance(page, DocumentView) else None

    def _get_active_editor(self):
        view = self._get_active_view()
        return view.get_editor() if view else None

    def _update_tab_title(self, view: DocumentView) -> None:
        idx = self._notebook.GetPageIndex(view)
        if idx == wx.NOT_FOUND:
            return
        doc   = view.get_document()
        title = doc.title or "Untitled"
        dirty = " *" if doc.is_dirty() or view.get_editor().IsModified() else ""
        self._notebook.SetPageText(idx, f"{title}{dirty}")

    def _open_file_in_tab(self, path: str) -> None:
        ext = os.path.splitext(path)[1].lower()

        if ext == ".pdf":
            self._open_pdf_with_dialog(path)
            return

        # Formats handled by the unified importer (background thread).
        # .docx / .odt / .html / .htm use proper libraries (python-docx,
        # odfpy, html.parser) rather than Pandoc for correct rendering.
        # Pandoc is only used as a last-resort fallback inside importer.py.
        if ext in (
            ".docx", ".odt", ".html", ".htm",
            ".epub", ".md", ".chm", ".zip", ".doc",
        ):
            self._statusbar.set_status(f"Opening {os.path.basename(path)}…")
            threading.Thread(
                target=self._importer_open_worker,
                args=(path,),
                daemon=True,
            ).start()
            return

        doc = None
        if ext == ".smdx":
            d = ScanMasterDocument()
            if d.load_from_smdx(path):
                doc = d
        elif ext == ".smf":
            d = ScanMasterDocument()
            if d.load_from_smf(path):
                doc = d
        elif ext == ".rtf":
            doc = ScanMasterDocument.from_rtf_file(path)
        elif ext == ".txt":
            doc = ScanMasterDocument.from_txt_file(path)

        if doc is not None:
            self._finish_file_open(path, doc)
        else:
            # Fallback: raw load via RICHEDIT
            # Check for pristine tab before creating a new one.
            pristine_idx: int | None = None
            if self._active_tab_is_pristine():
                av = self._get_active_view()
                if av is not None:
                    pristine_idx = self._notebook.GetPageIndex(av)

            d = ScanMasterDocument(title=os.path.splitext(os.path.basename(path))[0])
            view = self._new_tab(d)
            editor = view.get_editor()
            if editor.load_file(path):
                d.path  = path
                d.title = os.path.splitext(os.path.basename(path))[0]
                self._update_tab_title(view)
                self._db.add_recent_file(path)
                self._file_history.AddFileToHistory(path)
                self._update_title()
                self._statusbar.set_status(os.path.basename(path))
                # Close the empty placeholder tab that was replaced.
                if pristine_idx is not None and pristine_idx >= 0:
                    try:
                        self._notebook.DeletePage(pristine_idx)
                    except Exception:
                        pass
            else:
                self._notebook.DeletePage(self._notebook.GetPageIndex(view))
                if self._notebook.GetPageCount() == 0:
                    self._new_tab()
                wx.MessageBox(
                    f"Could not open:\n{path}",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )

    def _open_pdf_with_dialog(self, path: str) -> None:
        """Show PdfImportDialog then load the PDF on a background thread."""
        try:
            total, with_text = ScanMasterDocument.pdf_check_text(path)
        except Exception:
            total, with_text = 0, 0
        if total == 0:
            wx.MessageBox(
                f"Could not read PDF:\n{path}",
                APP_NAME, wx.OK | wx.ICON_ERROR, self,
            )
            return
        dlg = PdfImportDialog(self, total, with_text)
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        method      = dlg.get_method()
        ocr_lang    = dlg.get_ocr_lang()
        dpi         = dlg.get_dpi()
        destination = dlg.get_destination()   # "new" or "append"
        dlg.Destroy()
        self._statusbar.set_status(f"Opening {os.path.basename(path)}…")
        threading.Thread(
            target=self._pdf_open_worker,
            args=(path, method, ocr_lang, dpi, destination),
            daemon=True,
        ).start()

    def _pdf_open_worker(
        self, path: str, method: str, ocr_lang: str, dpi: int,
        destination: str = "new",
    ) -> None:
        """Stream PDF pages into the document one at a time.

        For each page the sequence is:
          1. Render page image (background thread)
          2. OCR / extract text (background thread — slow for Tesseract)
          3. Add the completed page to the document (UI thread, awaited)

        This lets the user read page 1 while pages 2-N are still processing.
        """
        # ── dependency check ──────────────────────────────────────────────
        try:
            import fitz  # type: ignore[import]
        except ImportError:
            wx.CallAfter(
                wx.MessageBox,
                "PyMuPDF (fitz) is required for PDF import but is not installed.",
                APP_NAME, wx.OK | wx.ICON_ERROR,
            )
            return

        try:
            from scan_master.ocr_utils import ocr_image
            from scan_master.document import _plain_text_to_rtf
        except Exception as exc:
            wx.CallAfter(wx.MessageBox, f"Import error: {exc}",
                         APP_NAME, wx.OK | wx.ICON_ERROR)
            return

        # ── open PDF ──────────────────────────────────────────────────────
        try:
            doc_pdf = fitz.open(path)
            total   = len(doc_pdf)
        except Exception as exc:
            wx.CallAfter(wx.MessageBox, f"Cannot open PDF:\n{exc}",
                         APP_NAME, wx.OK | wx.ICON_ERROR)
            wx.CallAfter(self._statusbar.set_status, "")
            return

        basename = os.path.basename(path)
        title    = os.path.splitext(basename)[0]
        scale    = dpi / 72.0

        # ── Phase 1: create document / tab on the UI thread ───────────────
        doc_ready = threading.Event()
        state: dict = {"doc": None, "view": None, "err": None}

        def _create_tab() -> None:
            try:
                if destination == "append":
                    view = self._get_active_view()
                    if view is not None:
                        state["view"] = view
                        state["doc"]  = view.get_document()
                        return
                # New document — start with NO pages (clear the auto-blank page)
                new_doc = ScanMasterDocument(title=title)
                new_doc.pages.clear()
                new_doc.current_page_index = 0
                view = self._new_tab(new_doc)
                state["view"] = view
                state["doc"]  = new_doc
                self._db.add_recent_file(path)
                self._file_history.AddFileToHistory(path)
            except Exception as exc:
                state["err"] = str(exc)
            finally:
                doc_ready.set()

        wx.CallAfter(_create_tab)
        if not doc_ready.wait(timeout=15.0):
            doc_pdf.close()
            wx.CallAfter(self._statusbar.set_status, "")
            return

        if state["err"] or state["doc"] is None:
            doc_pdf.close()
            wx.CallAfter(self._statusbar.set_status, "")
            if state["err"]:
                wx.CallAfter(wx.MessageBox,
                             f"Could not create document:\n{state['err']}",
                             APP_NAME, wx.OK | wx.ICON_ERROR)
            return

        target_doc  = state["doc"]
        target_view = state["view"]

        # ── Phase 2: stream pages ─────────────────────────────────────────
        for page_num, pdf_page in enumerate(doc_pdf):

            # Status update (non-blocking)
            label = (
                f"Page {page_num + 1}/{total}: recognising…"
                if method in ("tesseract", "paddle", "auto")
                else f"Page {page_num + 1}/{total}: importing…"
            )
            wx.CallAfter(self._statusbar.set_status, label)

            # 1. Render image on background thread
            img = None
            try:
                pix = pdf_page.get_pixmap(matrix=fitz.Matrix(scale, scale))
                from PIL import Image  # type: ignore[import]
                img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)
            except Exception:
                pass

            # 2. Extract / recognise text on background thread
            text = ""
            try:
                extracted  = pdf_page.get_text("text")
                page_has_text = len(extracted.strip()) >= 50
                if method == "text":
                    text = extracted
                elif method == "tesseract":
                    text = ocr_image(img, "tesseract", ocr_lang) if img else extracted
                elif method == "paddle":
                    text = ocr_image(img, "paddle", ocr_lang) if img else extracted
                else:  # "auto"
                    if page_has_text:
                        text = extracted
                    elif img:
                        text = ocr_image(img, "tesseract", ocr_lang)
            except Exception:
                pass

            rtf = _plain_text_to_rtf(text)

            # 3. Add completed page to document on UI thread; await confirmation
            page_done = threading.Event()

            def _add_page(pn=page_num, i=img, r=rtf) -> None:
                try:
                    # Capture index before adding so we know where the new page lands
                    first_new_idx = len(target_doc.pages)
                    target_doc.add_page(image=i, rtf=r)
                    # Refresh sidebar on first page and every 10th thereafter
                    if pn == 0 or (pn + 1) % 10 == 0 or pn + 1 == total:
                        self._sidebar.refresh(target_doc)
                        self._update_tab_title(target_view)
                    # Load the first new page into the editor immediately.
                    # For "append" mode first_new_idx is the first imported page,
                    # not necessarily page 0 of the document.
                    if pn == 0:
                        target_doc.current_page_index = first_new_idx
                        target_view.update_page_content()
                except Exception:
                    pass
                finally:
                    page_done.set()

            wx.CallAfter(_add_page)
            page_done.wait(timeout=10.0)

        doc_pdf.close()

        # ── Phase 3: final refresh and summary ────────────────────────────
        pages_with_text = sum(
            1 for p in target_doc.pages
            if p.rtf_content and len(p.rtf_content.strip()) > len("{\\rtf1") + 10
        )

        def _finalize() -> None:
            self._sidebar.refresh(target_doc)
            self._update_tab_title(target_view)
            self._update_title()
            self._statusbar.set_status(basename)
            self._show_import_summary(basename, total, pages_with_text)

        wx.CallAfter(_finalize)

    def _pandoc_open_worker(self, path: str) -> None:
        try:
            doc = ScanMasterDocument.from_pandoc(path)
        except Exception:
            doc = None
        wx.CallAfter(self._finish_file_open, path, doc, "new")

    def _importer_open_worker(self, path: str) -> None:
        """Background thread: import a document via the unified importer.

        Handles: .epub, .md, .chm, .zip, .doc
        Reports page-by-page progress to the status bar via wx.CallAfter.
        On completion, delivers the finished ScanMasterDocument to the UI thread
        via _finish_file_open.
        """
        try:
            from scan_master.importer import import_file

            def _progress(cur: int, total: int) -> None:
                wx.CallAfter(
                    self._statusbar.set_status,
                    f"Importing page {cur} of {total}…",
                )

            doc = import_file(path, progress_callback=_progress)
        except Exception as exc:
            wx.CallAfter(
                wx.MessageBox,
                f"Import failed:\n{exc}",
                APP_NAME, wx.OK | wx.ICON_ERROR,
            )
            wx.CallAfter(self._statusbar.set_status, "")
            return

        wx.CallAfter(self._finish_file_open, path, doc, "new")

    def _finish_file_open(self, path: str, doc, destination: str = "new") -> None:
        """Called on the UI thread once a document has been loaded.

        *destination* is ``"new"`` (default) to open in a new tab, or
        ``"append"`` to append the imported pages to the active document.
        Wrapped in a top-level try/except so wx.CallAfter errors are visible.
        """
        try:
            self._finish_file_open_inner(path, doc, destination)
        except Exception as exc:
            wx.MessageBox(
                f"Error finishing file open:\n{exc}",
                APP_NAME, wx.OK | wx.ICON_ERROR, self,
            )
            self._statusbar.set_status("")

    def _finish_file_open_inner(self, path: str, doc, destination: str) -> None:
        if doc is None:
            wx.MessageBox(
                f"Could not open:\n{path}",
                APP_NAME, wx.OK | wx.ICON_ERROR, self,
            )
            self._statusbar.set_status("")
            return

        n_pages      = len(doc.pages) if doc.pages else 0
        pages_w_text = sum(
            1 for p in (doc.pages or [])
            if p.rtf_content and len(p.rtf_content.strip()) > len("{\\rtf1") + 10
        )
        basename = os.path.basename(path)

        if destination == "append":
            view = self._get_active_view()
            if view is not None:
                active_doc = view.get_document()
                first_new  = len(active_doc.pages)
                for page in doc.pages:
                    page.is_dirty = True
                    active_doc.pages.append(page)
                self._sidebar.refresh(active_doc)
                view.go_to_page(first_new)
                self._update_tab_title(view)
                self._statusbar.set_status(
                    f"Appended {n_pages} page(s) from {basename}"
                )
                self._db.add_recent_file(path)
                self._file_history.AddFileToHistory(path)
                self._show_import_summary(basename, n_pages, pages_w_text)
                return
            # No active document — fall through to open as new tab

        # If the active tab is a pristine untitled document, remember its index
        # so we can close it after loading the new document (replacing it).
        pristine_idx: int | None = None
        if destination == "new" and self._active_tab_is_pristine():
            active_view = self._get_active_view()
            if active_view is not None:
                pristine_idx = self._notebook.GetPageIndex(active_view)

        view = self._new_tab(doc)
        self._update_tab_title(view)
        self._db.add_recent_file(path)
        self._file_history.AddFileToHistory(path)
        self._update_title()
        self._statusbar.set_status(basename)
        self._show_import_summary(basename, n_pages, pages_w_text)

        # Close the empty placeholder tab that the opened file replaced.
        if pristine_idx is not None and pristine_idx >= 0:
            try:
                self._notebook.DeletePage(pristine_idx)
            except Exception:
                pass

    def _show_import_summary(
        self, filename: str, n_pages: int, pages_with_text: int,
    ) -> None:
        """Show a brief message box summarising a completed PDF/document import."""
        if pages_with_text == 0 and n_pages > 0:
            wx.MessageBox(
                f'Imported {n_pages} page(s) from "{filename}".\n\n'
                "No recognisable text was found on any page.\n"
                "If this is a scanned document, re-import it and choose\n"
                '"Tesseract OCR" or "PaddleOCR" as the import method\n'
                "to extract text via optical character recognition.",
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )
        else:
            wx.MessageBox(
                f'Imported {n_pages} page(s) from "{filename}" '
                f'({pages_with_text} page(s) with text).',
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )

    # ------------------------------------------------------------------
    # Persistence
    # ------------------------------------------------------------------

    def _restore_view_prefs(self) -> None:
        db = self._db
        show_std     = db.get_setting_bool("view.standardtoolbar",   True)
        show_fmt     = db.get_setting_bool("view.formattingtoolbar",  True)
        show_sb      = db.get_setting_bool("view.statusbar",          True)
        show_sidebar = db.get_setting_bool("view.pagesidebar",        True)

        self._tb_standard.Show(show_std)
        self._tb_formatting.Show(show_fmt)
        self._statusbar.Show(show_sb)
        if not show_sidebar and self._splitter.IsSplit():
            self._splitter.Unsplit(self._sidebar)
            self._sidebar.Show(False)
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()

    def _save_view_prefs(self) -> None:
        db = self._db
        db.set_setting("view.standardtoolbar",  int(self._tb_standard.IsShown()))
        db.set_setting("view.formattingtoolbar", int(self._tb_formatting.IsShown()))
        db.set_setting("view.statusbar",         int(self._statusbar.IsShown()))
        db.set_setting("view.pagesidebar",       int(self._sidebar.IsShown()))

    def _restore_window_geometry(self) -> None:
        db = self._db
        x = db.get_setting("window.x")
        if x is not None:
            try:
                xi = int(x)
                yi = int(db.get_setting("window.y",      "50"))
                wi = int(db.get_setting("window.width",  str(INITIAL_WIDTH)))
                hi = int(db.get_setting("window.height", str(INITIAL_HEIGHT)))
                self.SetPosition(wx.Point(xi, yi))
                self.SetSize(wx.Size(wi, hi))
            except (ValueError, TypeError):
                pass
        if db.get_setting_bool("window.maximised", False):
            self.Maximize()

    def _save_window_geometry(self) -> None:
        db = self._db
        if not self.IsMaximized():
            pos  = self.GetPosition()
            size = self.GetSize()
            db.set_setting("window.x",      pos.x)
            db.set_setting("window.y",      pos.y)
            db.set_setting("window.width",  size.width)
            db.set_setting("window.height", size.height)
        db.set_setting("window.maximised", int(self.IsMaximized()))

    # ------------------------------------------------------------------
    # Title and status bar helpers
    # ------------------------------------------------------------------

    def _update_title(self) -> None:
        view = self._get_active_view()
        if view is None:
            self.SetTitle(APP_NAME)
            return
        doc   = view.get_document()
        name  = os.path.basename(doc.path) if doc.path else (doc.title or "Untitled")
        dirty = " *" if doc.is_dirty() or view.get_editor().IsModified() else ""
        self.SetTitle(f"{APP_NAME} — {name}{dirty}")

    def _update_status_position(self) -> None:
        editor = self._get_active_editor()
        if editor is None:
            return
        try:
            caret = editor.GetInsertionPoint()
            text  = editor.GetValue()
            caret = max(0, min(caret, len(text)))
            text_to_caret = text[:caret]
            line    = text_to_caret.count("\n") + 1
            last_nl = text_to_caret.rfind("\n")
            col     = (caret - last_nl) if last_nl >= 0 else (caret + 1)
            self._statusbar.set_position(line, col)
        except Exception:
            pass

    def _update_word_count(self) -> None:
        editor = self._get_active_editor()
        if editor is None:
            return
        text  = editor.GetValue()
        words = len(text.split()) if text.strip() else 0
        self._statusbar.set_word_count(words)

    def _update_zoom_status(self) -> None:
        editor = self._get_active_editor()
        pct    = round(editor.get_zoom() * 100) if editor else 100
        self._statusbar.set_zoom(pct)

    def _get_active_doc_title(self) -> str:
        view = self._get_active_view()
        if view is None:
            return APP_NAME
        doc = view.get_document()
        return os.path.basename(doc.path) if doc.path else (doc.title or "Untitled")

    def _update_style_choice(self) -> None:
        ctrl = wx.Window.FindWindowById(ID.ID_TB_STYLE_CHOICE, self)
        if ctrl is None:
            return
        current = ctrl.GetStringSelection()
        ctrl.Clear()
        for name in self._style_registry.get_names():
            ctrl.Append(name)
        idx = ctrl.FindString(current)
        ctrl.SetSelection(idx if idx != wx.NOT_FOUND else 0)

    def _sync_view_menu_checkitems(self) -> None:
        from scan_master.document_view import VIEW_CONTINUOUS
        mb = self.GetMenuBar()
        if mb is None:
            return
        mb.Check(ID.ID_VIEW_TOOLBAR_STANDARD,   self._tb_standard.IsShown())
        mb.Check(ID.ID_VIEW_TOOLBAR_FORMATTING, self._tb_formatting.IsShown())
        mb.Check(ID.ID_VIEW_STATUSBAR,          self._statusbar.IsShown())
        mb.Check(ID.ID_VIEW_SIDEBAR,            self._sidebar.IsShown())
        view = self._get_active_view()
        is_continuous = (view is not None and view.get_view_mode() == VIEW_CONTINUOUS)
        mb.Check(ID.ID_VIEW_CONTINUOUS, is_continuous)

    def _after_page_change(self, view: DocumentView) -> None:
        """Common update after any page navigation."""
        doc = view.get_document()
        self._sidebar.set_current_page(doc.current_page_index)
        self._statusbar.set_page(doc.current_page_index + 1, doc.page_count)
        self._update_status_position()
        view.get_editor().SetFocus()
        # Speech follows focus: restart reading on the new page.
        if self._speech.is_reading():
            wx.CallAfter(self._restart_speech_from_cursor)

    # ------------------------------------------------------------------
    # Save helpers
    # ------------------------------------------------------------------

    def _do_save(self) -> bool:
        view = self._get_active_view()
        if view is None:
            return True
        return self._do_save_view(view)

    def _do_save_view(self, view: DocumentView) -> bool:
        view.save_current_page()
        doc = view.get_document()
        if not doc.path:
            return self._do_save_as()
        ext = os.path.splitext(doc.path)[1].lower()
        ok  = self._export_document(doc, view, doc.path, ext)
        if ok:
            for page in doc.pages:
                page.is_dirty = False
            view.get_editor().DiscardEdits()
            self._update_tab_title(view)
            self._update_title()
            self._db.add_recent_file(doc.path)
            self._file_history.AddFileToHistory(doc.path)
            self._statusbar.set_status(os.path.basename(doc.path))
        return ok

    def _do_save_as(self) -> bool:
        view = self._get_active_view()
        if view is None:
            return True
        view.save_current_page()
        doc     = view.get_document()
        default = (doc.title or "Untitled") + ".smdx"
        dlg = wx.FileDialog(
            self,
            message="Save As",
            defaultFile=default,
            wildcard=EXPORT_WILDCARD,
            style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT,
        )
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return False
        path = dlg.GetPath()
        idx  = dlg.GetFilterIndex()
        dlg.Destroy()
        # Filter index → canonical extension (mirrors EXPORT_WILDCARD order)
        _ext_map = {
            0: ".smdx", 1: ".smf",  2: ".epub", 3: ".rtf",
            4: ".txt",  5: ".md",   6: ".docx", 7: ".odt",
            8: ".html", 9: ".pdf",
        }
        if idx in _ext_map:
            base, cur_ext = os.path.splitext(path)
            if cur_ext.lower() != _ext_map[idx]:
                path = base + _ext_map[idx]
        ext = os.path.splitext(path)[1].lower()
        ok  = self._export_document(doc, view, path, ext)
        if ok:
            if ext in (".smdx", ".smf"):
                doc.path  = path
                doc.title = os.path.splitext(os.path.basename(path))[0]
            for page in doc.pages:
                page.is_dirty = False
            view.get_editor().DiscardEdits()
            self._update_tab_title(view)
            self._update_title()
            self._db.add_recent_file(path)
            self._file_history.AddFileToHistory(path)
            self._statusbar.set_status(os.path.basename(path))
        return ok

    def _export_document(self, doc, view, path: str, ext: str) -> bool:
        """Export *doc* to *path* in the format implied by *ext*.

        Tries the unified exporter first for formats it handles natively
        (.epub, .md, .html, .rtf, .txt).  Falls back to the Pandoc bridge for
        .docx, .odt, and .pdf; falls back to the RICHEDIT save-file API for
        any other extension.
        """
        # ── Native Scan Master formats ─────────────────────────────────────────
        if ext == ".smdx":
            return doc.save_to_smdx(path)
        if ext == ".smf":
            return doc.save_to_smf(path)

        # ── Unified exporter (covers .epub, .md, .html, .rtf, .txt) ───────
        _exporter_fmts = {".epub", ".md", ".html", ".htm", ".rtf", ".txt"}
        if ext in _exporter_fmts:
            try:
                from scan_master.exporter import export_document
                export_document(doc, path, fmt=ext.lstrip("."))
                return True
            except Exception as exc:
                wx.MessageBox(
                    f"Export to {ext.upper()} failed:\n{exc}",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )
                return False

        # ── Pandoc-based export (.docx, .odt, .pdf) ───────────────────────
        _pandoc_fmts = {".docx": "docx", ".odt": "odt", ".pdf": "pdf"}
        fmt = _pandoc_fmts.get(ext)
        if fmt:
            ok = doc.export_via_pandoc(path, fmt)
            if not ok:
                wx.MessageBox(
                    f"Export to {ext.upper()} failed.\n\n"
                    "Ensure Pandoc is installed (tools\\pandoc.exe or system PATH).",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )
            return ok

        # ── Fallback: RICHEDIT save ────────────────────────────────────────
        return view.get_editor().save_file(path)

    def _prompt_save_if_dirty(self) -> bool:
        """Prompt to save the active document if dirty. Returns False if cancelled."""
        view = self._get_active_view()
        if view is None:
            return True
        view.save_current_page()
        doc    = view.get_document()
        editor = view.get_editor()
        if not doc.is_dirty() and not editor.IsModified():
            return True
        if not editor.GetValue().strip() and not doc.is_dirty():
            editor.DiscardEdits()
            return True
        name   = doc.title or "Untitled"
        result = wx.MessageBox(
            f'Save changes to "{name}"?',
            APP_NAME,
            wx.YES_NO | wx.CANCEL | wx.ICON_QUESTION,
            self,
        )
        if result == wx.YES:
            return self._do_save()
        if result == wx.CANCEL:
            return False
        return True

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_char_hook(self, event: wx.KeyEvent) -> None:
        key     = event.GetKeyCode()
        no_ctrl = not event.ControlDown()
        no_shift = not event.ShiftDown()
        no_alt  = not event.AltDown()

        if key == wx.WXK_F4 and event.AltDown() and no_ctrl and no_shift:
            self._alt_pending = False
            self.Close()
            return

        if key == wx.WXK_F10 and no_ctrl and no_shift and no_alt:
            import ctypes
            ctypes.windll.user32.PostMessageW(
                self.GetHandle(), 0x0112, 0xF100, 0
            )
            return

        if key == wx.WXK_F1 and no_ctrl and no_shift and no_alt:
            self._alt_pending = False
            self.on_help_manual()
            return

        # Tab/Shift+Tab in the editor = tab-stop insertion, not focus navigation.
        # F6/Shift+F6 handles panel navigation instead.
        if key == wx.WXK_TAB and no_ctrl and no_alt:
            editor = self._get_active_editor()
            if editor is not None and editor.HasFocus():
                self._alt_pending = False
                if event.ShiftDown():
                    # Shift+Tab: remove the tab character immediately before the cursor
                    pos = editor.GetInsertionPoint()
                    if pos > 0:
                        editor.SetSelection(pos - 1, pos)
                        if editor.GetStringSelection() == "\t":
                            editor.DeleteSelection()
                        else:
                            editor.SetSelection(pos, pos)
                else:
                    editor.WriteText("\t")
                return

        if key == wx.WXK_F6 and no_ctrl and no_alt:
            self._alt_pending = False
            self._cycle_panel_focus(-1 if event.ShiftDown() else 1)
            return

        if event.AltDown() and key not in (wx.WXK_ALT, wx.WXK_SHIFT, wx.WXK_CONTROL):
            self._alt_pending = False
            event.Skip()
            return

        if key == wx.WXK_ALT and no_ctrl and no_shift:
            self._alt_pending = True
            event.Skip()
            return

        feature = self._keyboard_manager.feature_for_event(event)
        if feature in ("nav.next_panel", "nav.prev_panel",
                       "doc.next_tab",   "doc.prev_tab"):
            if feature == "nav.next_panel":
                self._cycle_panel_focus(1)
            elif feature == "nav.prev_panel":
                self._cycle_panel_focus(-1)
            elif feature == "doc.next_tab":
                self.on_doc_next_tab()
            elif feature == "doc.prev_tab":
                self.on_doc_prev_tab()
            return

        if feature is not None:
            handler = getattr(self, "on_" + feature.replace(".", "_"), None)
            if handler is not None:
                handler()
                return

        event.Skip()

    # ------------------------------------------------------------------
    # Panel focus cycling (F6 / Shift+F6)
    # ------------------------------------------------------------------

    def _get_panel_cycle(self) -> list:
        panels = []
        editor = self._get_active_editor()
        if editor:
            panels.append(editor)
        if self._statusbar.IsShown():
            panels.append(self._statusbar)
        if self._tb_standard.IsShown():
            panels.append(self._tb_standard)
        if self._tb_formatting.IsShown():
            panels.append(self._tb_formatting)
        if self._sidebar.IsShown():
            panels.append(self._sidebar)
        return panels

    def _cycle_panel_focus(self, direction: int) -> None:
        panels = self._get_panel_cycle()
        if not panels:
            return
        focused     = wx.Window.FindFocus()
        current_idx = 0
        for i, panel in enumerate(panels):
            if panel == focused or (focused and panel.IsDescendant(focused)):
                current_idx = i
                break
        new_idx = (current_idx + direction) % len(panels)
        panels[new_idx].SetFocus()

    def _on_editor_key_up(self, event: wx.KeyEvent) -> None:
        key = event.GetKeyCode()
        if key == wx.WXK_ALT and self._alt_pending:
            self._alt_pending = False
            import ctypes
            ctypes.windll.user32.PostMessageW(
                self.GetHandle(), 0x0112, 0xF100, 0
            )
            return
        self._alt_pending = False
        # Autocorrect on word-boundary keys.
        editor = self._get_active_editor()
        if editor is not None:
            self._autocorrect.check_and_apply(editor, key)
        event.Skip()

    def _on_close(self, event: wx.CloseEvent) -> None:
        if event.CanVeto():
            for i in range(self._notebook.GetPageCount()):
                page = self._notebook.GetPage(i)
                if not isinstance(page, DocumentView):
                    continue
                page.save_current_page()
                doc = page.get_document()
                if doc.is_dirty() or page.get_editor().IsModified():
                    self._notebook.SetSelection(i)
                    if not self._prompt_save_if_dirty():
                        event.Veto()
                        return
        if self._find_dlg is not None:
            self._find_dlg.Destroy()
            self._find_dlg = None
        self._save_view_prefs()
        self._save_window_geometry()
        self.Destroy()

    def _finish_startup(self) -> None:
        editor = self._get_active_editor()
        if editor:
            editor.DiscardEdits()
        self._update_title()

    def _on_tab_changed(self, event: wx.aui.AuiNotebookEvent) -> None:
        view = self._get_active_view()
        if view:
            doc = view.get_document()
            self._sidebar.set_document_view(view)
            self._sidebar.refresh(doc)
            self._statusbar.set_page(doc.current_page_index + 1, doc.page_count)
        self._update_title()
        self._update_status_position()
        self._update_word_count()
        self._update_zoom_status()
        event.Skip()
        # Speech follows focus: restart reading in the newly active document.
        if self._speech.is_reading():
            wx.CallAfter(self._restart_speech_from_cursor)

    def _on_tab_closing(self, event: wx.aui.AuiNotebookEvent) -> None:
        idx  = event.GetSelection()
        page = self._notebook.GetPage(idx)
        if not isinstance(page, DocumentView):
            event.Skip()
            return
        page.save_current_page()
        doc = page.get_document()
        if doc.is_dirty() or page.get_editor().IsModified():
            name   = doc.title or "Untitled"
            result = wx.MessageBox(
                f'Save changes to "{name}"?',
                APP_NAME,
                wx.YES_NO | wx.CANCEL | wx.ICON_QUESTION,
                self,
            )
            if result == wx.CANCEL:
                event.Veto()
                return
            if result == wx.YES:
                if not self._do_save_view(page):
                    event.Veto()
                    return
        event.Skip()
        wx.CallAfter(self._ensure_at_least_one_tab)

    def _ensure_at_least_one_tab(self) -> None:
        if self._notebook.GetPageCount() == 0:
            self._new_tab()

    def _active_tab_is_pristine(self) -> bool:
        """Return True if the active tab is an untouched, unsaved, untitled document.

        Used to decide whether opening a file should replace the current tab
        rather than opening a new one alongside it.
        """
        view = self._get_active_view()
        if view is None:
            return False
        doc = view.get_document()
        return (
            not doc.is_dirty()
            and (doc.path is None or doc.path == "")
            and doc.page_count == 1
        )

    def _on_text_changed(self, event: wx.Event) -> None:
        editor = self._get_active_editor()
        if editor is None or not editor.IsModified():
            event.Skip()
            return
        view = self._get_active_view()
        # Do not mark dirty while the view is programmatically loading a page.
        # load_rtf() fires EN_CHANGE before DiscardEdits() is called; without
        # this guard every file open would immediately appear as unsaved.
        if view is not None and getattr(view, "_loading", False):
            event.Skip()
            return
        if view:
            page = view.get_document().current_page
            if page:
                page.is_dirty = True
            self._update_tab_title(view)
        self._update_title()
        self._update_word_count()
        event.Skip()

    def _on_caret_moved(self, event: wx.Event) -> None:
        if event.GetEventObject() is self._get_active_editor():
            self._update_status_position()

        # Speech follows focus: restart reading from the new cursor position
        # when the user navigates with the mouse or navigation keys.
        if self._speech.is_reading():
            is_mouse = isinstance(event, wx.MouseEvent)
            is_nav   = (
                isinstance(event, wx.KeyEvent)
                and event.GetKeyCode() in _NAV_KEYS
            )
            if is_mouse or is_nav:
                wx.CallAfter(self._restart_speech_from_cursor)

        event.Skip()

    def _on_update_ui_bold(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._get_active_editor().is_bold())
        except Exception:
            event.Check(False)

    def _on_update_ui_italic(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._get_active_editor().is_italic())
        except Exception:
            event.Check(False)

    def _on_update_ui_underline(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._get_active_editor().is_underline())
        except Exception:
            event.Check(False)

    def _on_menu_open(self, event: wx.MenuEvent) -> None:
        try:
            editor = self._get_active_editor()
            if editor:
                self._mi_bold.Check(editor.is_bold())
                self._mi_italic.Check(editor.is_italic())
                self._mi_underline.Check(editor.is_underline())
                self._mi_super.Check(editor.is_superscript())
                self._mi_sub.Check(editor.is_subscript())
        except Exception:
            pass
        event.Skip()

    # ==================================================================
    # Public menu / toolbar event handlers
    # ==================================================================

    # --- File ---------------------------------------------------------

    def on_file_new(self, _event=None) -> None:
        self._new_tab()

    def on_file_open(self, _event=None) -> None:
        dlg = wx.FileDialog(
            self,
            message="Open Document",
            wildcard=FILE_WILDCARD,
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        )
        if dlg.ShowModal() == wx.ID_OK:
            path = dlg.GetPath()
            dlg.Destroy()
            self._open_file_in_tab(path)
        else:
            dlg.Destroy()

    def on_file_close_tab(self, _event=None) -> None:
        self._close_tab()

    def on_file_save(self, _event=None) -> None:
        self._do_save()

    def on_file_save_as(self, _event=None) -> None:
        self._do_save_as()

    def on_file_history(self, event: wx.CommandEvent) -> None:
        idx  = event.GetId() - wx.ID_FILE1
        path = self._file_history.GetHistoryFile(idx)
        if not os.path.exists(path):
            wx.MessageBox(f"File not found:\n{path}",
                          APP_NAME, wx.OK | wx.ICON_ERROR, self)
            self._file_history.RemoveFileFromHistory(idx)
            return
        self._open_file_in_tab(path)

    def on_file_page_setup(self, _event=None) -> None:
        dlg = wx.PageSetupDialog(self, self._page_setup_data)
        if dlg.ShowModal() == wx.ID_OK:
            self._page_setup_data = dlg.GetPageSetupDialogData()
        dlg.Destroy()

    def on_file_print_preview(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        title = self._get_active_doc_title()
        printout_prev  = ScanMasterPrintout(e.GetHandle(), title, self._page_setup_data)
        printout_print = ScanMasterPrintout(e.GetHandle(), title, self._page_setup_data)
        preview = wx.PrintPreview(printout_prev, printout_print)
        if not preview.IsOk():
            wx.MessageBox(
                "Print preview failed.\n"
                "Ensure a printer is installed and try again.",
                APP_NAME, wx.OK | wx.ICON_ERROR, self,
            )
            return
        frame = wx.PreviewFrame(preview, self, f"Print Preview — {title}",
                                size=wx.Size(800, 700))
        frame.Initialize()
        frame.Show()

    def on_file_print(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        title    = self._get_active_doc_title()
        printout = ScanMasterPrintout(e.GetHandle(), title, self._page_setup_data)
        printer  = wx.Printer(wx.PrintDialogData(self._page_setup_data.GetPrintData()))
        printer.Print(self, printout)

    def on_file_exit(self, _event=None) -> None:
        self.Close()

    # --- Edit ---------------------------------------------------------

    def on_edit_undo(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and e.CanUndo():
            e.Undo()

    def on_edit_redo(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and e.CanRedo():
            e.Redo()

    def on_edit_cut(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.Cut()

    def on_edit_copy(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.Copy()

    def on_edit_paste(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.Paste()

    def on_edit_paste_plain(self, _event=None) -> None:
        """Paste clipboard text without any formatting."""
        editor = self._get_active_editor()
        if editor:
            editor.paste_plain_text()

    def on_edit_paste_special(self, _event=None) -> None:
        """Open Paste Special dialog and paste in the chosen format."""
        editor = self._get_active_editor()
        if not editor:
            return
        from scan_master.dialogs import PasteSpecialDialog
        dlg = PasteSpecialDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            fmt_key = dlg.get_selected_format()
            if fmt_key == "text":
                editor.paste_format(wx.DataFormat(wx.DF_UNICODETEXT))
            elif fmt_key == "rtf":
                editor.paste_format(wx.DataFormat("Rich Text Format"))
            elif fmt_key == "bitmap":
                editor.paste_format(wx.DataFormat(wx.DF_BITMAP))
        dlg.Destroy()

    def on_edit_select_all(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.SelectAll()

    # ------------------------------------------------------------------
    # Edit > Selection — page-scope handlers
    # ------------------------------------------------------------------

    def on_edit_select_current_page(self, _event=None) -> None:
        """Set active page selection to the current page."""
        view = self._get_active_view()
        if not view:
            return
        idx = view.get_document().current_page_index
        self._selected_pages = [idx]
        self._statusbar.set_status(f"Page selection: page {idx + 1}.")

    def on_edit_select_prev_page(self, _event=None) -> None:
        """Set active page selection to the previous page."""
        view = self._get_active_view()
        if not view:
            return
        idx = view.get_document().current_page_index - 1
        if idx < 0:
            self._statusbar.set_status("Already on the first page — no previous page.")
            return
        self._selected_pages = [idx]
        self._statusbar.set_status(f"Page selection: page {idx + 1}.")

    def on_edit_select_next_page(self, _event=None) -> None:
        """Set active page selection to the next page."""
        view = self._get_active_view()
        if not view:
            return
        doc = view.get_document()
        idx = doc.current_page_index + 1
        if idx >= len(doc.pages):
            self._statusbar.set_status("Already on the last page — no next page.")
            return
        self._selected_pages = [idx]
        self._statusbar.set_status(f"Page selection: page {idx + 1}.")

    def on_edit_select_page_range(self, _event=None) -> None:
        """Open PageRangeDialog and set active page selection from the result."""
        view = self._get_active_view()
        if not view:
            return
        doc = view.get_document()
        n   = len(doc.pages)
        if n == 0:
            return
        from scan_master.dialogs import PageRangeDialog
        dlg = PageRangeDialog(self, page_count=n,
                              current_page=doc.current_page_index + 1)
        if dlg.ShowModal() == wx.ID_OK:
            lo, hi = dlg.get_range()
            self._selected_pages = list(range(lo, hi + 1))
            count = len(self._selected_pages)
            self._statusbar.set_status(
                f"Page selection: pages {lo + 1}–{hi + 1} ({count} page(s)).")
        dlg.Destroy()

    def on_edit_select_all_pages(self, _event=None) -> None:
        """Set active page selection to every page in the document."""
        view = self._get_active_view()
        if not view:
            return
        n = len(view.get_document().pages)
        self._selected_pages = list(range(n))
        self._statusbar.set_status(f"Page selection: all {n} page(s).")

    def on_edit_select_marked(self, _event=None) -> None:
        """Set active page selection from the page marker to the current page."""
        view = self._get_active_view()
        if not view:
            return
        if self._page_marker is None:
            self._statusbar.set_status(
                "No page marker set. Use Pages > Set Page Marker (Ctrl+M) first.")
            return
        doc         = view.get_document()
        n           = len(doc.pages)
        marker_page = self._page_marker[0]
        current     = doc.current_page_index
        lo = max(0, min(marker_page, current))
        hi = min(n - 1, max(marker_page, current))
        self._selected_pages = list(range(lo, hi + 1))
        count = len(self._selected_pages)
        self._statusbar.set_status(
            f"Page selection: pages {lo + 1}–{hi + 1} ({count} page(s)).")

    # ------------------------------------------------------------------
    # EVT_UPDATE_UI for Selection submenu items
    # ------------------------------------------------------------------

    def _on_update_ui_select_marked(self, event: wx.UpdateUIEvent) -> None:
        """Gray out Marked Selection when no page marker has been set."""
        event.Enable(self._page_marker is not None)

    def _on_update_ui_select_prev_page(self, event: wx.UpdateUIEvent) -> None:
        """Gray out Previous Page when already on the first page."""
        view = self._get_active_view()
        if view is None:
            event.Enable(False)
            return
        event.Enable(view.get_document().current_page_index > 0)

    def _on_update_ui_select_next_page(self, event: wx.UpdateUIEvent) -> None:
        """Gray out Next Page when already on the last page."""
        view = self._get_active_view()
        if view is None:
            event.Enable(False)
            return
        doc = view.get_document()
        event.Enable(doc.current_page_index < len(doc.pages) - 1)

    def on_edit_find(self, _event=None) -> None:
        self._show_find_replace(replace_mode=False)

    def on_edit_find_replace(self, _event=None) -> None:
        self._show_find_replace(replace_mode=True)

    def on_edit_go_to_page(self, _event=None) -> None:
        self.on_pages_goto()

    # --- View ---------------------------------------------------------

    def on_view_toolbar_standard(self, _event=None) -> None:
        self._tb_standard.Show(not self._tb_standard.IsShown())
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_toolbar_formatting(self, _event=None) -> None:
        self._tb_formatting.Show(not self._tb_formatting.IsShown())
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_statusbar(self, _event=None) -> None:
        self._statusbar.Show(not self._statusbar.IsShown())
        self.SendSizeEvent()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_sidebar(self, _event=None) -> None:
        shown = self._sidebar.IsShown()
        if shown:
            if self._splitter.IsSplit():
                self._splitter.Unsplit(self._sidebar)
            self._sidebar.Show(False)
        else:
            self._sidebar.Show(True)
            if not self._splitter.IsSplit():
                self._splitter.SplitVertically(self._sidebar, self._notebook, 145)
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_mode_text(self, _event=None) -> None:
        view = self._get_active_view()
        if view:
            view.set_view_mode("text")

    def on_view_mode_image(self, _event=None) -> None:
        view = self._get_active_view()
        if view:
            view.set_view_mode("image")

    def on_view_mode_both(self, _event=None) -> None:
        view = self._get_active_view()
        if view:
            view.set_view_mode("both")

    def on_view_mode(self, event: wx.CommandEvent) -> None:
        pass  # replaced by on_view_mode_text/image/both

    def on_view_continuous(self, _event=None) -> None:
        """Toggle continuous (all-pages-in-one) document view."""
        from scan_master.document_view import VIEW_CONTINUOUS, VIEW_TEXT
        view = self._get_active_view()
        if not view:
            return
        if view.get_view_mode() == VIEW_CONTINUOUS:
            view.set_view_mode(VIEW_TEXT)
        else:
            view.set_view_mode(VIEW_CONTINUOUS)
        self._sync_view_menu_checkitems()

    # ------------------------------------------------------------------
    # View — Document Templates
    # ------------------------------------------------------------------

    def _apply_template(self, template_name: str) -> None:
        """Apply an accessibility template to the active document view.

        Templates are XSLT stylesheets stored in the scan_master/templates/
        directory.  For now, this records the template preference in the
        document DOM and announces it via the status bar.  A future phase
        will use the XSLT to render the HTML preview pane.
        """
        view = self._get_active_view()
        if view is not None:
            doc = view.get_document()
            if doc is not None and doc.dom is not None:
                doc.dom.template = template_name
                doc.is_dirty = True   # type: ignore[attr-defined]
        labels = {
            "default":      "Default",
            "screen_reader": "Screen Reader",
            "low_vision":    "Low Vision",
            "dyslexia":      "Dyslexia Friendly",
            "high_contrast": "High Contrast",
        }
        self._statusbar.set_status(
            f"Template applied: {labels.get(template_name, template_name)}")

    def on_view_template_default(self, _event=None) -> None:
        self._apply_template("default")

    def on_view_template_screenreader(self, _event=None) -> None:
        self._apply_template("screen_reader")

    def on_view_template_lowvision(self, _event=None) -> None:
        self._apply_template("low_vision")

    def on_view_template_dyslexia(self, _event=None) -> None:
        self._apply_template("dyslexia")

    def on_view_template_highcontrast(self, _event=None) -> None:
        self._apply_template("high_contrast")

    def on_view_template_manage(self, _event=None) -> None:
        """Open the Manage Templates dialog."""
        view = self._get_active_view()
        doc  = view.get_document() if view is not None else None
        from scan_master.dialogs import TemplateDialog
        dlg = TemplateDialog(self, document=doc)
        dlg.ShowModal()
        dlg.Destroy()

    def on_zoom_in(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.zoom_in()
            self._update_zoom_status()

    def on_zoom_out(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.zoom_out()
            self._update_zoom_status()

    def on_zoom_reset(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.zoom_reset()
            self._update_zoom_status()

    # --- Pages --------------------------------------------------------

    def on_pages_next(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        if doc.current_page_index + 1 < doc.page_count:
            view.go_to_page(doc.current_page_index + 1)
            self._after_page_change(view)

    def on_pages_previous(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        if doc.current_page_index > 0:
            view.go_to_page(doc.current_page_index - 1)
            self._after_page_change(view)

    def on_pages_first(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.go_to_page(0)
        self._after_page_change(view)

    def on_pages_last(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        view.go_to_page(doc.page_count - 1)
        self._after_page_change(view)

    def on_pages_set_marker(self, _event=None) -> None:
        """Set the page marker at the current page and cursor position."""
        view = self._get_active_view()
        if not view:
            return
        doc    = view.get_document()
        editor = view.get_editor()
        self._page_marker = (doc.current_page_index, editor.GetInsertionPoint())
        page_num = doc.current_page_index + 1
        self._statusbar.set_status(f"Page marker set at page {page_num}.")

    def on_pages_goto(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        dlg = wx.NumberEntryDialog(
            self,
            f"Enter page number (1–{doc.page_count}):",
            "Page number:",
            "Go to Page",
            doc.current_page_index + 1,
            1,
            doc.page_count,
        )
        if dlg.ShowModal() == wx.ID_OK:
            idx = int(dlg.GetValue()) - 1
            view.go_to_page(idx)
            self._after_page_change(view)
        dlg.Destroy()

    def on_pages_insert_after(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        idx = doc.current_page_index + 1
        doc.insert_page(idx)
        doc.current_page_index = idx
        view.update_page_content()
        self._sidebar.refresh(doc)
        self._after_page_change(view)

    def on_pages_insert_before(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        idx = doc.current_page_index
        doc.insert_page(idx)
        view.update_page_content()
        self._sidebar.refresh(doc)
        self._after_page_change(view)

    def on_pages_copy(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        idx = doc.current_page_index
        doc.copy_page(idx)
        doc.current_page_index = idx + 1
        view.update_page_content()
        self._sidebar.refresh(doc)
        self._after_page_change(view)

    def on_pages_delete(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        doc.delete_page(doc.current_page_index)
        view.update_page_content()
        self._sidebar.refresh(doc)
        self._after_page_change(view)

    def on_pages_move_up(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        idx = doc.current_page_index
        if idx > 0:
            doc.move_page(idx, idx - 1)
            doc.current_page_index = idx - 1
            view.update_page_content()
            self._sidebar.refresh(doc)
            self._after_page_change(view)

    def on_pages_move_down(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        view.save_current_page()
        doc = view.get_document()
        idx = doc.current_page_index
        if idx + 1 < doc.page_count:
            doc.move_page(idx, idx + 1)
            doc.current_page_index = idx + 1
            view.update_page_content()
            self._sidebar.refresh(doc)
            self._after_page_change(view)

    def on_pages_reorder(self, _event=None) -> None:
        """Open the Page Reorder dialog and apply the new page order."""
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        if not doc or not doc.pages:
            return
        from scan_master.dialogs import PageReorderDialog
        dlg = PageReorderDialog(self, doc)
        if dlg.ShowModal() == wx.ID_OK:
            new_order = dlg.get_new_order()
            # Apply reorder to document pages
            orig_pages = list(doc.pages)
            doc.pages  = [orig_pages[i] for i in new_order]
            # Apply reorder to DOM pages if present
            if doc.dom is not None:
                orig_dom = list(doc.dom.pages)
                doc.dom.pages = [orig_dom[i] for i in new_order]
            # Reset to first page and refresh
            doc.current_page_index = 0
            view.go_to_page(0)
            self._refresh_page_sidebar()
            self._statusbar.set_status(
                f"Pages reordered — document now has {len(doc.pages)} page(s)."
            )
        dlg.Destroy()

    # --- Speech -------------------------------------------------------

    def _speech_not_available(self) -> bool:
        """Show an error and return True if SAPI is not initialised."""
        if self._speech.is_available():
            return False
        wx.MessageBox(
            "Windows SAPI is not available on this system.\n\n"
            "Ensure Microsoft Speech API 5 is installed\n"
            "(included with Windows Vista and later).",
            APP_NAME, wx.OK | wx.ICON_WARNING, self,
        )
        return True

    def on_speech_read_all(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        if self._speech_not_available():
            return
        view = self._get_active_view()
        doc  = view.get_document() if view is not None else None
        if doc is not None:
            self._speech.set_document_context(doc, self._db)
        self._speech.speak_all(e, document=doc)

    def on_speech_read_cursor(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        if self._speech_not_available():
            return
        self._speech.speak_from_cursor(e)

    def on_speech_stop(self, _event=None) -> None:
        self._speech.stop()

    def on_speech_pause(self, _event=None) -> None:
        self._speech.pause()

    def on_speech_read_char(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_character(e)

    def on_speech_read_word(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_word(e)

    def on_speech_read_line(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_line(e)

    def on_speech_read_sentence(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_sentence(e)

    def on_speech_read_paragraph(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_paragraph(e)

    def on_speech_read_page(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            view = self._get_active_view()
            doc  = view.get_document() if view is not None else None
            if doc is not None:
                self._speech.set_document_context(doc, self._db)
            self._speech.speak_page(e, document=doc)

    # --- Speech follow-focus helpers ------------------------------------

    def _on_speech_word_boundary(self, event) -> None:
        """Move the insertion point to track the spoken word in real time."""
        view = self._get_active_view()
        if view is None:
            return
        editor = view.get_editor()
        if editor:
            wx.CallAfter(editor.SetInsertionPoint, event.offset)

    def _restart_speech_from_cursor(self) -> None:
        """Stop any active reading and resume from the current insertion point."""
        editor = self._get_active_editor()
        if editor is None:
            return
        self._speech.stop()
        wx.CallAfter(self._speech.speak_from_cursor, editor)

    # --- Speech settings ------------------------------------------------

    def on_speech_settings(self, _event=None) -> None:
        if not self._speech.is_available():
            if not self._speech.initialize(self._db):
                self._speech_not_available()
                return
        dlg = SpeechSettingsDialog(self, self._speech, self._db)
        if dlg.ShowModal() == wx.ID_OK:
            dlg.apply_to_engine()
            self._speech.reload_pronunciation(self._db)
            # Reload element styles so DOM SSML uses the new profile settings
            self._speech.load_element_styles_from_active_profile(self._db)
        dlg.Destroy()

    # --- Speech bidirectional navigation --------------------------------

    def on_speech_prev_word(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_prev_word(e)

    def on_speech_next_word(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_next_word(e)

    def on_speech_prev_line(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_prev_line(e)

    def on_speech_next_line(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_next_line(e)

    def on_speech_prev_sentence(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_prev_sentence(e)

    def on_speech_next_sentence(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_next_sentence(e)

    def on_speech_prev_paragraph(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_prev_paragraph(e)

    def on_speech_next_paragraph(self, _event=None) -> None:
        e = self._get_active_editor()
        if e and self._speech.is_available():
            self._speech.speak_next_paragraph(e)

    # --- Speech Rate / Volume / Pitch --------------------------------

    def _speech_engine_guard(self) -> bool:
        """Return True if speech engine is available, offer to init if not."""
        if self._speech.is_available():
            return True
        return self._speech.initialize(self._db)

    def on_speech_rate_increase(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.increase_rate()
        self._statusbar.set_status(f"Speech rate: {new:+d}")

    def on_speech_rate_decrease(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.decrease_rate()
        self._statusbar.set_status(f"Speech rate: {new:+d}")

    def on_speech_rate_reset(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        self._speech.reset_rate()
        self._statusbar.set_status("Speech rate reset to default (0)")

    def on_speech_rate_set(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        dlg = wx.NumberEntryDialog(
            self, "Enter a value from −10 (slowest) to +10 (fastest):",
            "Rate:", "Set Absolute Speech Rate",
            self._speech.get_rate(), -10, 10,
        )
        if dlg.ShowModal() == wx.ID_OK:
            self._speech.set_rate(dlg.GetValue())
            self._statusbar.set_status(f"Speech rate: {dlg.GetValue():+d}")
        dlg.Destroy()

    def on_speech_vol_increase(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.increase_volume()
        self._statusbar.set_status(f"Speech volume: {new}%")

    def on_speech_vol_decrease(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.decrease_volume()
        self._statusbar.set_status(f"Speech volume: {new}%")

    def on_speech_vol_reset(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        self._speech.reset_volume()
        self._statusbar.set_status("Speech volume reset to 100%")

    def on_speech_vol_set(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        dlg = wx.NumberEntryDialog(
            self, "Enter a value from 0 (silent) to 100 (full volume):",
            "Volume %:", "Set Absolute Speech Volume",
            self._speech.get_volume(), 0, 100,
        )
        if dlg.ShowModal() == wx.ID_OK:
            self._speech.set_volume(dlg.GetValue())
            self._statusbar.set_status(f"Speech volume: {dlg.GetValue()}%")
        dlg.Destroy()

    def on_speech_pitch_increase(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.increase_pitch()
        self._statusbar.set_status(f"Speech pitch: {new:+d} semitones")

    def on_speech_pitch_decrease(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        new = self._speech.decrease_pitch()
        self._statusbar.set_status(f"Speech pitch: {new:+d} semitones")

    def on_speech_pitch_reset(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        self._speech.reset_pitch()
        self._statusbar.set_status("Speech pitch reset to default (0 semitones)")

    def on_speech_pitch_set(self, _event=None) -> None:
        if not self._speech_engine_guard():
            return
        dlg = wx.NumberEntryDialog(
            self, "Enter a semitone offset (−10 to +10).\n"
                  "Requires an SSML-capable voice engine.",
            "Semitones:", "Set Absolute Speech Pitch",
            self._speech.get_pitch(), -10, 10,
        )
        if dlg.ShowModal() == wx.ID_OK:
            self._speech.set_pitch(dlg.GetValue())
            self._statusbar.set_status(f"Speech pitch: {dlg.GetValue():+d} semitones")
        dlg.Destroy()

    # --- SSML Tag Insertion -------------------------------------------

    def _ssml_tag_helper(self, tag_type: str) -> None:
        """Open SsmlTagDialog for *tag_type* and wrap selection or insert."""
        editor = self._get_active_editor()
        if not editor:
            return
        selected = editor.GetStringSelection()
        from scan_master.dialogs import SsmlTagDialog
        dlg = SsmlTagDialog(self, tag_type, selected)
        if dlg.ShowModal() == wx.ID_OK:
            open_tag, close_tag = dlg.get_tag_pair()
            start, end = editor.GetSelection()
            if start != end:
                # Wrap selected text
                new_text = open_tag + selected + close_tag
                editor.Replace(start, end, new_text)
            else:
                # Insert at cursor (self-closing or open/close pair)
                editor.WriteText(open_tag + close_tag if close_tag else open_tag)
        dlg.Destroy()

    def on_ssml_prosody(self, _event=None) -> None:
        self._ssml_tag_helper("prosody")

    def on_ssml_voice(self, _event=None) -> None:
        self._ssml_tag_helper("voice")

    def on_ssml_emphasis(self, _event=None) -> None:
        self._ssml_tag_helper("emphasis")

    def on_ssml_break(self, _event=None) -> None:
        self._ssml_tag_helper("break")

    def on_ssml_phoneme(self, _event=None) -> None:
        self._ssml_tag_helper("phoneme")

    def on_ssml_say_as(self, _event=None) -> None:
        self._ssml_tag_helper("say-as")

    def on_ssml_lang(self, _event=None) -> None:
        self._ssml_tag_helper("lang")

    def on_ssml_mark(self, _event=None) -> None:
        self._ssml_tag_helper("mark")

    # --- Scan handlers ------------------------------------------------

    # ------------------------------------------------------------------
    # Scan helpers
    # ------------------------------------------------------------------

    def _open_scan_dialog(
        self,
        op_type: str = "Scan and Recognize",
        insert_pos: str = "After current page",
    ) -> None:
        """Open the ScanDialog, pre-selecting operation type and insertion position."""
        view = self._get_active_view()
        doc  = view.get_document() if view else None
        idx  = doc.current_page_index if doc else 0

        def _on_bg_done(pages: list[dict], new_document: bool) -> None:
            if pages:
                self._insert_scanned_pages(pages, new_document, insert_pos)

        dlg = ScanDialog(
            self, self._db,
            result_callback=_on_bg_done,
            document=doc,
            current_page_idx=idx,
        )
        # Pre-select the requested operation type
        for rb, m in zip(dlg._rb_op, dlg._OP_TYPES):
            if m == op_type:
                rb.SetValue(True)
                dlg._on_op_type_changed(None)
                break
        # Pre-select insertion position
        for rb, m in zip(dlg._rb_insert, dlg._INSERT_POS):
            if m == insert_pos:
                rb.SetValue(True)
                break

        if dlg.wants_background():
            dlg.Show()
        else:
            if dlg.ShowModal() == wx.ID_OK:
                pages   = dlg.get_pages()
                new_doc = dlg.new_document_requested()
                dlg.Destroy()
                if pages:
                    self._insert_scanned_pages(pages, new_doc, insert_pos)
            else:
                # "Recognize Only" was selected — open OcrRunnerDialog instead
                if any(
                    rb.GetValue() and m == "Recognize Only"
                    for rb, m in zip(dlg._rb_op, dlg._OP_TYPES)
                ):
                    dlg.Destroy()
                    self.on_recognize_only()
                else:
                    dlg.Destroy()

    def on_scan_document(self, _event=None) -> None:
        self._open_scan_dialog()

    def on_scan_only(self, _event=None) -> None:
        self._open_scan_dialog(op_type="Scan Only")

    def on_scan_and_recognize(self, _event=None) -> None:
        self._open_scan_dialog(op_type="Scan and Recognize")

    def on_recognize_only(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            wx.MessageBox("No document is open.", APP_NAME,
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        doc = view.get_document()
        dlg = OcrRunnerDialog(
            self, doc,
            current_idx=doc.current_page_index,
            on_complete=view.update_page_content,
            page_marker=self._page_marker,
        )
        dlg.Show()

    def on_scan_before(self, _event=None) -> None:
        self._open_scan_dialog(insert_pos="Before current page")

    def on_scan_after(self, _event=None) -> None:
        self._open_scan_dialog(insert_pos="After current page")

    def on_scan_at_begin(self, _event=None) -> None:
        self._open_scan_dialog(insert_pos="At beginning")

    def on_scan_at_end(self, _event=None) -> None:
        self._open_scan_dialog(insert_pos="At end")

    def on_scan_ocr_lang_mgr(self, _event=None) -> None:
        dlg = PreferencesDialog(self, self._db)
        dlg.select_tab("OCR")
        if dlg.ShowModal() == wx.ID_OK:
            dlg.save_prefs()
        dlg.Destroy()

    def on_scan_camera(self, _event=None) -> None:
        dlg = CameraDialog(self, self._db)
        if dlg.ShowModal() == wx.ID_OK:
            page = dlg.get_page()
            dlg.Destroy()
            if page is not None:
                self._insert_scanned_pages([page], new_document=False)
        else:
            dlg.Destroy()

    def _insert_scanned_pages(
        self,
        pages: list[dict],
        new_document: bool,
        insert_pos: str = "After current page",
    ) -> None:
        """Insert scanned page dicts into the current or a new document tab.

        Parameters
        ----------
        pages:
            List of ``{"image": PIL.Image|None, "text": str}`` dicts.
        new_document:
            When True, always open a new tab.
        insert_pos:
            One of ``"After current page"``, ``"Before current page"``,
            ``"At beginning"``, ``"At end"``.
        """
        from scan_master.document import BLANK_RTF

        def _plain_to_rtf(text: str) -> str:
            if not text:
                return BLANK_RTF
            escaped = (
                text.replace("\\", "\\\\")
                    .replace("{", "\\{")
                    .replace("}", "\\}")
                    .replace("\r\n", "\\par\r\n")
                    .replace("\n", "\\par\r\n")
                    .replace("\r", "\\par\r\n")
            )
            return (
                r"{\rtf1\ansi\deff0"
                r"{\fonttbl{\f0\froman Times New Roman;}}"
                r"\pard\plain " + escaped + "}"
            )

        if new_document or self._get_active_view() is None:
            doc = ScanMasterDocument(title=self._next_untitled_title())
            first = pages[0]
            doc.pages[0].image       = first["image"]
            doc.pages[0].rtf_content = _plain_to_rtf(first.get("text", ""))
            doc.pages[0].is_dirty    = True
            for p in pages[1:]:
                doc.add_page(image=p["image"], rtf=_plain_to_rtf(p.get("text", "")))
            view = self._new_tab(doc)
        else:
            view = self._get_active_view()
            view.save_current_page()
            doc = view.get_document()

            # Determine insertion index based on position
            cur = doc.current_page_index
            if insert_pos == "Before current page":
                start = cur
            elif insert_pos == "At beginning":
                start = 0
            elif insert_pos == "At end":
                start = doc.page_count  # append
            else:  # "After current page" (default)
                start = cur + 1

            for i, p in enumerate(pages):
                doc.insert_page(
                    start + i,
                    image=p["image"],
                    rtf=_plain_to_rtf(p.get("text", "")),
                )
            self._sidebar.refresh(doc)
            nav_to = min(start, doc.page_count - 1)
            view.go_to_page(nav_to)

        self._statusbar.set_page(
            doc.current_page_index + 1, doc.page_count
        )

    # --- Insert -------------------------------------------------------

    def on_insert_table(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = TableDialog(self)
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        rows   = dlg.get_rows()
        cols   = dlg.get_cols()
        header = dlg.has_header()
        dlg.Destroy()
        if not e.insert_table(rows, cols, header):
            wx.MessageBox("Table insertion failed.",
                          APP_NAME, wx.OK | wx.ICON_ERROR, self)

    def on_insert_tab_stop(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.WriteText("\t")

    def on_insert_para(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.Newline()

    def on_insert_page_break(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.insert_page_break()

    def on_insert_image(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        wildcard = (
            "Image files (*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tiff)"
            "|*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tiff|"
            "All files (*.*)|*.*"
        )
        dlg = wx.FileDialog(
            self, "Insert Image",
            wildcard=wildcard,
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        )
        if dlg.ShowModal() == wx.ID_OK:
            path = dlg.GetPath()
            dlg.Destroy()
            if not e.insert_image(path):
                wx.MessageBox(
                    f"Could not insert image:\n{path}",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )
        else:
            dlg.Destroy()

    def on_insert_symbol(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = SymbolDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            ch = dlg.get_character()
            if ch:
                e.WriteText(ch)
        dlg.Destroy()

    def on_insert_hyperlink(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        selected_text = e.GetStringSelection()
        dlg = HyperlinkDialog(self, display_text=selected_text)
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        display = dlg.get_display_text() or dlg.get_url()
        url     = dlg.get_url()
        dlg.Destroy()
        if not url:
            return
        safe_url     = url.replace("\\", "\\\\").replace("}", "\\}")
        safe_display = display.replace("\\", "\\\\").replace("}", "\\}")
        rtf_frag = (
            r"{\rtf1\ansi"
            r"{\field"
            r"{\*\fldinst{\fldtype}"
            rf" HYPERLINK \"{safe_url}\"" + "}"
            rf"{{\fldrslt {{\cs1\ul\cf1 {safe_display}}}}}"
            "}}"
        )
        if not e._stream_rtf_at_selection(rtf_frag.encode("ascii", errors="replace")):
            e.WriteText(f"{display} <{url}>")

    def on_insert_footnote(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = NoteDialog(self, note_type="Footnote")
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_note_text()
            if text:
                if not e.insert_footnote_rtf(text):
                    e.WriteText(f" [{text}]")
        dlg.Destroy()

    def on_insert_endnote(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = NoteDialog(self, note_type="Endnote")
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_note_text()
            if text:
                if not e.insert_endnote_rtf(text):
                    e.WriteText(f" [{text}]")
        dlg.Destroy()

    def on_insert_header_footer(self, _event=None) -> None:
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        dlg = HeaderFooterDialog(self, doc.header_text, doc.footer_text)
        if dlg.ShowModal() == wx.ID_OK:
            doc.header_text = dlg.get_header_text()
            doc.footer_text = dlg.get_footer_text()
            if doc.header_text or doc.footer_text:
                doc.pages[0].is_dirty = True
            self._update_tab_title(view)
            self._update_title()
        dlg.Destroy()

    def on_insert_datetime(self, _event=None) -> None:
        """Open Date and Time dialog and insert the chosen format."""
        editor = self._get_active_editor()
        if editor is None:
            return
        from scan_master.dialogs import DateTimeDialog
        dlg = DateTimeDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_formatted_string()
            if text:
                editor.WriteText(text)
        dlg.Destroy()

    # --- Format -------------------------------------------------------

    def on_format_bold(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_bold()

    def on_format_italic(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_italic()

    def on_format_underline(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_underline()

    def on_format_strikethrough(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_strikethrough()

    def on_format_superscript(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_superscript()

    def on_format_subscript(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_subscript()

    def on_update_ui_superscript(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._get_active_editor().is_superscript())
        except Exception:
            event.Check(False)

    def on_update_ui_subscript(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._get_active_editor().is_subscript())
        except Exception:
            event.Check(False)

    def on_format_colour(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        data = wx.ColourData()
        data.SetChooseFull(True)
        dlg = wx.ColourDialog(self, data)
        if dlg.ShowModal() == wx.ID_OK:
            colour = dlg.GetColourData().GetColour()
            if colour.IsOk():
                e.apply_text_colour(colour)
        dlg.Destroy()

    def on_format_highlight(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        data = wx.ColourData()
        data.SetChooseFull(True)
        dlg = wx.ColourDialog(self, data)
        if dlg.ShowModal() == wx.ID_OK:
            colour = dlg.GetColourData().GetColour()
            if colour.IsOk():
                e.apply_highlight_colour(colour)
        dlg.Destroy()

    def on_format_font(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        fd = wx.FontData()
        fd.EnableEffects(True)
        attr = e.get_char_attr()
        if attr.HasFont():
            font = attr.GetFont()
            if font.IsOk():
                fd.SetInitialFont(font)
        dlg = wx.FontDialog(self, fd)
        if dlg.ShowModal() == wx.ID_OK:
            e.apply_font(dlg.GetFontData().GetChosenFont())
        dlg.Destroy()

    def on_format_paragraph(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        attr = e.get_char_attr()
        dlg  = ParagraphDialog(self, attr)
        if dlg.ShowModal() == wx.ID_OK:
            e.apply_alignment(dlg.get_alignment())
            left, right, first = dlg.get_indent()
            e.apply_indent(left, right, first)
            before, after, line = dlg.get_spacing()
            e.apply_paragraph_spacing(before, after, line)
        dlg.Destroy()

    def on_format_bullets(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        current = e.get_numbering_style()
        dlg = BulletsNumberingDialog(self, current_style=current)
        if dlg.ShowModal() == wx.ID_OK:
            style = dlg.get_style()
            if style == 0:
                e.remove_numbering()
            elif style == 1:
                e.apply_bullets()
            else:
                e.apply_numbering(style)
        dlg.Destroy()

    def on_format_borders(self, _event=None) -> None:
        """Open the Borders and Shading dialog."""
        editor = self._get_active_editor()
        from scan_master.dialogs import BordersShadingDialog
        dlg = BordersShadingDialog(self, editor=editor)
        dlg.ShowModal()
        dlg.Destroy()

    def on_format_styles(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = StylesDialog(self, self._style_registry)
        if dlg.ShowModal() == wx.ID_OK:
            name = dlg.get_selected_style()
            if name:
                self._style_registry.apply_style(e, name)
            self._update_style_choice()
        dlg.Destroy()

    # --- Find & Replace -----------------------------------------------

    def _show_find_replace(self, replace_mode: bool = False) -> None:
        if self._find_dlg is not None:
            self._find_dlg.Raise()
            return
        if self._find_data is None:
            self._find_data = wx.FindReplaceData(wx.FR_DOWN)
        style = wx.FR_REPLACEDIALOG if replace_mode else 0
        title = "Find & Replace" if replace_mode else "Find"
        self._find_dlg = wx.FindReplaceDialog(
            self, self._find_data, title, style
        )
        self._find_dlg.Show()

    def _on_find(self, event: wx.FindDialogEvent) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        find_str = event.GetFindString()
        flags    = event.GetFlags()
        if not e.find_text(find_str, flags):
            wx.MessageBox(f'“{find_str}” not found.',
                          "Find", wx.OK | wx.ICON_INFORMATION, self)

    def _on_find_replace(self, event: wx.FindDialogEvent) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        find_str    = event.GetFindString()
        replace_str = event.GetReplaceString()
        flags       = event.GetFlags()
        sel         = e.GetStringSelection()
        case_sensitive = bool(flags & wx.FR_MATCHCASE)
        is_match = (sel == find_str) if case_sensitive else (
            sel.casefold() == find_str.casefold()
        )
        if is_match:
            e.replace_selection(replace_str)
        found = e.find_text(find_str, flags)
        if not found and not is_match:
            wx.MessageBox(f'“{find_str}” not found.',
                          "Find & Replace", wx.OK | wx.ICON_INFORMATION, self)

    def _on_find_replace_all(self, event: wx.FindDialogEvent) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        count = e.replace_all(event.GetFindString(),
                               event.GetReplaceString(),
                               event.GetFlags())
        wx.MessageBox(f"{count} replacement{'s' if count != 1 else ''} made.",
                      "Replace All", wx.OK | wx.ICON_INFORMATION, self)

    def _on_find_close(self, _event: wx.FindDialogEvent) -> None:
        if self._find_dlg is not None:
            self._find_dlg.Destroy()
            self._find_dlg = None

    # --- Formatting toolbar controls ----------------------------------

    def on_tb_font_name(self, event: wx.CommandEvent) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        name = event.GetString().strip()
        if not name:
            e.SetFocus()
            return
        start, end = e.GetSelection()
        if start == end:
            e.SetFocus()
            return
        attr = wx.TextAttr()
        font = (
            attr.GetFont()
            if e.GetStyle(start, attr) and attr.GetFont().IsOk()
            else e.GetFont()
        )
        font.SetFaceName(name)
        e.apply_font(font)
        e.SetFocus()

    def on_tb_font_size(self, event: wx.CommandEvent) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        try:
            size = int(event.GetString().strip())
        except (ValueError, TypeError):
            return
        if not (1 <= size <= 999):
            return
        start, end = e.GetSelection()
        if start == end:
            e.SetFocus()
            return
        attr = wx.TextAttr()
        font = (
            attr.GetFont()
            if e.GetStyle(start, attr) and attr.GetFont().IsOk()
            else e.GetFont()
        )
        font.SetPointSize(size)
        e.apply_font(font)
        e.SetFocus()

    def on_tb_heading(self, event: wx.CommandEvent) -> None:
        e = self._get_active_editor()
        if e:
            e.apply_heading(event.GetSelection())
            e.SetFocus()

    def on_tb_style(self, event: wx.CommandEvent) -> None:
        e = self._get_active_editor()
        if e:
            name = event.GetString()
            if name:
                self._style_registry.apply_style(e, name)
            e.SetFocus()

    # --- Documents (tab switching) ------------------------------------

    def on_doc_next_tab(self, _event=None) -> None:
        n = self._notebook.GetPageCount()
        if n < 2:
            return
        idx = (self._notebook.GetSelection() + 1) % n
        self._notebook.SetSelection(idx)

    def on_doc_prev_tab(self, _event=None) -> None:
        n = self._notebook.GetPageCount()
        if n < 2:
            return
        idx = (self._notebook.GetSelection() - 1) % n
        self._notebook.SetSelection(idx)

    # --- Tools --------------------------------------------------------

    def on_tools_spell_check(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        try:
            import enchant  # noqa: F401
        except ImportError:
            wx.MessageBox(
                "Spell checking requires pyenchant.\n"
                "Run:  pip install pyenchant",
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )
            return
        view = self._get_active_view()
        doc  = view.get_document() if view else None
        dlg  = SpellCheckDialog(self, e, document=doc)
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_grammar_check(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        text = e.GetValue()
        if not text.strip():
            wx.MessageBox("Document is empty.", APP_NAME,
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        try:
            import language_tool_python  # type: ignore[import]
        except ImportError:
            wx.MessageBox(
                "Grammar checking requires language_tool_python.\n\n"
                "Run:  pip install language_tool_python\n\n"
                "Note: LanguageTool requires Java 8+.",
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )
            return
        wait = wx.BusyInfo("Running grammar check…", self)
        try:
            tool    = language_tool_python.LanguageTool("en-US")
            matches = tool.check(text)
            match_dicts = [
                {
                    "message":      m.message,
                    "context":      {"text": m.context},
                    "replacements": [{"value": r} for r in m.replacements[:3]],
                }
                for m in matches
            ]
        except Exception as exc:
            del wait
            wx.MessageBox(f"Grammar check failed: {exc}", APP_NAME,
                          wx.OK | wx.ICON_ERROR, self)
            return
        del wait
        dlg = GrammarResultsDialog(self, match_dicts)
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_dict_lookup(self, _event=None) -> None:
        e = self._get_active_editor()
        word = ""
        if e is not None:
            start, end = e.GetSelection()
            if start != end:
                word = e.GetValue()[start:end].strip()
        dlg = DictionaryLookupDialog(self, word)
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_word_count(self, _event=None) -> None:
        e = self._get_active_editor()
        if e is None:
            return
        dlg = WordCountDialog(self, e.GetValue())
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_autocorrect(self, _event=None) -> None:
        dlg = AutocorrectDialog(self, self._db)
        dlg.ShowModal()
        dlg.Destroy()
        self._autocorrect.reload_rules()

    def on_tools_ai_assistant(self, _event=None) -> None:
        e    = self._get_active_editor()
        sel  = ""
        if e is not None:
            start, end = e.GetSelection()
            if start != end:
                sel = e.GetValue()[start:end]
        dlg = AIAssistantDialog(self, self._db, initial_text=sel)
        if dlg.ShowModal() == wx.ID_OK:
            response = dlg.get_response()
            if response and e is not None:
                e.WriteText(response)
        dlg.Destroy()

    def on_tools_keyboard_manager(self, _event=None) -> None:
        from scan_master.dialogs import KeyboardManagerDialog
        dlg = KeyboardManagerDialog(self, self._keyboard_manager)
        dlg.ShowModal()
        dlg.Destroy()
        self._keyboard_manager.reload()

    def on_tools_preferences(self, _event=None) -> None:
        dlg = PreferencesDialog(self, self._db)
        if dlg.ShowModal() == wx.ID_OK:
            dlg.save_prefs()
        dlg.Destroy()

    # --- Help ---------------------------------------------------------

    def _help_dir(self) -> str | None:
        """Return the absolute path to the ``help/`` directory, or None."""
        import sys
        if getattr(sys, "frozen", False):
            base = os.path.join(sys._MEIPASS, "help")
        else:
            base = os.path.join(
                os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                "help",
            )
        return base if os.path.isdir(base) else None

    def _get_help_controller(self) -> "wx.html.HtmlHelpController | None":
        """Return the lazily-created HtmlHelpController, or None on failure.

        The controller is created once and reused so the help window stays open
        between invocations and remembers its position.
        """
        if not hasattr(self, "_help_ctrl") or self._help_ctrl is None:
            help_dir = self._help_dir()
            if help_dir is None:
                return None
            hhp = os.path.join(help_dir, "scan_master.hhp")
            if not os.path.exists(hhp):
                return None
            try:
                ctrl = wx.html.HtmlHelpController(
                    style=wx.html.HF_DEFAULT_STYLE,
                    parentWindow=self,
                )
                ctrl.AddBook(hhp, show_wait_msg=False)
                self._help_ctrl = ctrl
            except Exception:
                self._help_ctrl = None
        return self._help_ctrl  # type: ignore[return-value]

    def on_help_manual(self, _event=None) -> None:
        ctrl = self._get_help_controller()
        if ctrl is not None:
            ctrl.DisplayContents()
        else:
            wx.MessageBox(
                "Help files not found.\n\nExpected a 'help' folder next to the application.",
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )

    def on_help_quick_start(self, _event=None) -> None:
        ctrl = self._get_help_controller()
        if ctrl is not None:
            ctrl.Display("getting_started.html")
        else:
            self.on_help_manual()

    def on_help_keystrokes(self, _event=None) -> None:
        shortcuts = (
            "Ctrl+N          New document (new tab)\n"
            "Ctrl+O          Open document\n"
            "Ctrl+W          Close tab\n"
            "Ctrl+S          Save\n"
            "Ctrl+Shift+S    Save As\n"
            "Ctrl+Tab        Next tab\n"
            "Ctrl+Shift+Tab  Previous tab\n"
            "Ctrl+P          Print\n"
            "Ctrl+Z          Undo\n"
            "Ctrl+Y          Redo\n"
            "Ctrl+X          Cut\n"
            "Ctrl+C          Copy\n"
            "Ctrl+V          Paste\n"
            "Ctrl+A          Select All\n"
            "Ctrl+F          Find\n"
            "Ctrl+H          Find & Replace\n"
            "Ctrl+G          Go to Page\n"
            "Ctrl+B          Bold\n"
            "Ctrl+I          Italic\n"
            "Ctrl+U          Underline\n"
            "Ctrl+Shift+K    Strikethrough\n"
            "Ctrl+K          Insert Hyperlink\n"
            "Ctrl+PgDn       Next page\n"
            "Ctrl+PgUp       Previous page\n"
            "Ctrl+Shift+Up   Move page up\n"
            "Ctrl+Shift+Down Move page down\n"
            "Ctrl+F5         Read all (speech)\n"
            "F5              Read from cursor\n"
            "F6              Next panel\n"
            "Shift+F6        Previous panel\n"
            "Ctrl++          Zoom In\n"
            "Ctrl+-          Zoom Out\n"
            "Ctrl+0          Reset Zoom\n"
            "F7              Spell Check\n"
            "Ctrl+Shift+D    Dictionary Lookup\n"
            "Ctrl+Shift+W    Word Count\n"
            "Ctrl+,          Preferences\n"
            "Ctrl+Alt+K      Keyboard Manager\n"
            "F1              User Manual\n"
            "Alt+F4          Exit\n"
        )
        wx.MessageBox(shortcuts, "Keystroke Reference", wx.OK, self)

    # ------------------------------------------------------------------
    # Edit > Go to Line
    # ------------------------------------------------------------------

    def on_edit_go_to_line(self, _event=None) -> None:
        """Open Go to Line dialog and navigate to the chosen line."""
        editor = self._get_active_editor()
        if not editor:
            return
        text  = editor.GetValue()
        total = text.count('\n') + 1
        caret = editor.GetInsertionPoint()
        current = text[:caret].count('\n') + 1
        from scan_master.dialogs import GoToLineDialog
        dlg = GoToLineDialog(self, current, total)
        if dlg.ShowModal() == wx.ID_OK:
            editor.go_to_line(dlg.get_line())
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Insert > Section / Column Break
    # ------------------------------------------------------------------

    def on_insert_section_break(self, _event=None) -> None:
        editor = self._get_active_editor()
        if editor:
            editor.insert_section_break()

    def on_insert_column_break(self, _event=None) -> None:
        editor = self._get_active_editor()
        if editor:
            editor.insert_column_break()

    # ------------------------------------------------------------------
    # Insert > Equation
    # ------------------------------------------------------------------

    def on_insert_equation(self, _event=None) -> None:
        """Open the Equation dialog and insert symbols or LaTeX text."""
        editor = self._get_active_editor()
        if not editor:
            return
        from scan_master.dialogs import EquationDialog
        dlg = EquationDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_text_to_insert()
            if text:
                editor.WriteText(text)
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Insert > Object (OLE)
    # ------------------------------------------------------------------

    def on_insert_object(self, _event=None) -> None:
        """Insert an OLE object (Phase 1: placeholder)."""
        wx.MessageBox(
            "OLE object insertion will be available in a future update.\n"
            "Use Insert > Equation for mathematical content, or\n"
            "Insert > Image for pictures.",
            "Insert Object",
            wx.OK | wx.ICON_INFORMATION,
            self,
        )

    # ------------------------------------------------------------------
    # Format > Tabs
    # ------------------------------------------------------------------

    def on_format_tabs(self, _event=None) -> None:
        """Open the Tabs dialog to manage tab stops."""
        editor = self._get_active_editor()
        if not editor:
            return
        from scan_master.dialogs import TabsDialog
        dlg = TabsDialog(self, editor)
        dlg.ShowModal()
        dlg.Destroy()

    def on_format_language(self, _event=None) -> None:
        """Set the language of the selected paragraphs in the DOM."""
        view = self._get_active_view()
        if view is None:
            return
        doc = view.get_document()
        if doc is None:
            return

        # Build language list from BCP47 common languages + any installed ones
        langs: list[tuple[str, str]] = [
            ("en-US", "English (United States)"),
            ("en-GB", "English (United Kingdom)"),
            ("en-AU", "English (Australia)"),
            ("en-ZA", "English (South Africa)"),
            ("af-ZA", "Afrikaans"),
            ("ar-SA", "Arabic"),
            ("bg-BG", "Bulgarian"),
            ("cs-CZ", "Czech"),
            ("da-DK", "Danish"),
            ("de-DE", "German (Germany)"),
            ("el-GR", "Greek"),
            ("es-ES", "Spanish (Spain)"),
            ("es-MX", "Spanish (Mexico)"),
            ("fi-FI", "Finnish"),
            ("fr-FR", "French (France)"),
            ("fr-CA", "French (Canada)"),
            ("he-IL", "Hebrew"),
            ("hi-IN", "Hindi"),
            ("hr-HR", "Croatian"),
            ("hu-HU", "Hungarian"),
            ("id-ID", "Indonesian"),
            ("it-IT", "Italian"),
            ("ja-JP", "Japanese"),
            ("ko-KR", "Korean"),
            ("nb-NO", "Norwegian"),
            ("nl-NL", "Dutch"),
            ("pl-PL", "Polish"),
            ("pt-BR", "Portuguese (Brazil)"),
            ("pt-PT", "Portuguese (Portugal)"),
            ("ro-RO", "Romanian"),
            ("ru-RU", "Russian"),
            ("sk-SK", "Slovak"),
            ("sl-SI", "Slovenian"),
            ("sv-SE", "Swedish"),
            ("th-TH", "Thai"),
            ("tr-TR", "Turkish"),
            ("uk-UA", "Ukrainian"),
            ("vi-VN", "Vietnamese"),
            ("zh-CN", "Chinese (Simplified)"),
            ("zh-TW", "Chinese (Traditional)"),
        ]
        # Try to enrich from DB installed languages
        try:
            db_langs = self._db.get_installed_languages()
            existing_tags = {bcp47 for bcp47, _ in langs}
            for row in db_langs:
                tag  = row.get("bcp47_tag", "")
                name = row.get("display_name", tag)
                if tag and tag not in existing_tags:
                    langs.append((tag, name))
                    existing_tags.add(tag)
        except Exception:
            pass

        choices = [f"{name} ({tag})" for tag, name in langs]
        # Pre-select based on current document/page language
        current_lang = ""
        try:
            dom = getattr(doc, "dom", None)
            if dom:
                idx  = getattr(doc, "current_page_index", 0)
                pages = getattr(dom, "pages", [])
                if 0 <= idx < len(pages):
                    current_lang = pages[idx].lang or dom.lang or "en-US"
                else:
                    current_lang = dom.lang or "en-US"
        except Exception:
            current_lang = "en-US"

        default_sel = 0
        for i, (tag, _) in enumerate(langs):
            if tag == current_lang:
                default_sel = i
                break

        dlg = wx.SingleChoiceDialog(
            self,
            "Select the language for the selected paragraphs\n"
            "(affects spell checking and speech synthesis):",
            "Format > Language",
            choices,
        )
        dlg.SetSelection(default_sel)
        if dlg.ShowModal() == wx.ID_OK:
            sel_idx = dlg.GetSelection()
            chosen_tag = langs[sel_idx][0]
            # Apply to DOM blocks on the current page
            try:
                dom = getattr(doc, "dom", None)
                if dom:
                    idx   = getattr(doc, "current_page_index", 0)
                    pages = getattr(dom, "pages", [])
                    if 0 <= idx < len(pages):
                        editor = view.get_editor()
                        sel_start, sel_end = (editor.GetSelection()
                                              if editor else (0, 0))
                        # Tag all blocks if no selection, else tag blocks
                        # that overlap the selection range
                        page = pages[idx]
                        tagged = 0
                        for block in page.blocks:
                            block.lang = chosen_tag
                            tagged += 1
                        if tagged:
                            self._statusbar.set_status(
                                f"Language set to {langs[sel_idx][1]} "
                                f"({chosen_tag}) on {tagged} block(s)."
                            )
            except Exception as exc:
                wx.MessageBox(
                    f"Could not apply language to document blocks:\n{exc}",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Format > Change Case
    # ------------------------------------------------------------------

    def on_format_case_upper(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.change_case("upper")

    def on_format_case_lower(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.change_case("lower")

    def on_format_case_title(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.change_case("title")

    def on_format_case_sentence(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.change_case("sentence")

    def on_format_case_toggle(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.change_case("toggle")

    # ------------------------------------------------------------------
    # Tools > Sort
    # ------------------------------------------------------------------

    def on_tools_sort(self, _event=None) -> None:
        """Open Sort dialog and sort the selected (or all) lines."""
        editor = self._get_active_editor()
        if not editor:
            return
        from scan_master.dialogs import SortDialog
        dlg = SortDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            editor.sort_lines(dlg.get_direction(), dlg.get_type())
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Tools > Clip List
    # ------------------------------------------------------------------

    def on_clips_manage(self, _event=None) -> None:
        """Open the Clip List management dialog."""
        from scan_master.dialogs import ClipListDialog
        dlg = ClipListDialog(self, self._db)
        if dlg.ShowModal() == wx.ID_OK:
            content = dlg.get_insert_content()
            if content:
                editor = self._get_active_editor()
                if editor:
                    editor.WriteText(content)
        dlg.Destroy()

    def on_clips_quick_insert(self, _event=None) -> None:
        """Show a quick-pick list of clips and insert the chosen one."""
        clips = self._db.get_all_clips()
        if not clips:
            self._statusbar.set_status(
                "No clips stored. Use Tools > Clip List… to add clips.")
            return
        names = [c["name"] for c in clips]
        dlg = wx.SingleChoiceDialog(
            self, "Select a clip to insert:", "Insert Clip", names)
        if dlg.ShowModal() == wx.ID_OK:
            content = clips[dlg.GetSelection()]["content"]
            editor  = self._get_active_editor()
            if editor:
                editor.WriteText(content)
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Insert > Bookmarks
    # ------------------------------------------------------------------

    def _doc_path_for_bookmarks(self) -> str:
        """Return a stable key for the current document (path or tab title)."""
        view = self._get_active_view()
        if not view:
            return ""
        doc = view.get_document()
        return doc.path or f"__unsaved__{id(doc)}"

    def on_bookmark_insert(self, _event=None) -> None:
        """Prompt for a bookmark name and store it at the current position."""
        view = self._get_active_view()
        if not view:
            return
        editor  = view.get_editor()
        doc     = view.get_document()
        doc_key = self._doc_path_for_bookmarks()
        dlg = wx.TextEntryDialog(
            self, "Bookmark name:", "Insert Bookmark", "")
        if dlg.ShowModal() == wx.ID_OK:
            name = dlg.GetValue().strip()
            if name:
                self._db.add_bookmark(
                    doc_key,
                    doc.current_page_index,
                    editor.GetInsertionPoint(),
                    name,
                )
                self._statusbar.set_status(f"Bookmark '{name}' set.")
        dlg.Destroy()

    def on_bookmark_next(self, _event=None) -> None:
        """Jump to the next bookmark after the current position."""
        self._navigate_bookmark(forward=True)

    def on_bookmark_prev(self, _event=None) -> None:
        """Jump to the bookmark before the current position."""
        self._navigate_bookmark(forward=False)

    def _navigate_bookmark(self, forward: bool) -> None:
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        bms     = self._db.get_bookmarks(doc_key)
        if not bms:
            self._statusbar.set_status("No bookmarks in this document.")
            return
        doc    = view.get_document()
        editor = view.get_editor()
        cur_page = doc.current_page_index
        cur_pos  = editor.GetInsertionPoint()

        def _key(bm):
            return (bm["page_idx"], bm["char_pos"])

        cur_key = (cur_page, cur_pos)
        if forward:
            candidates = [bm for bm in bms if _key(bm) > cur_key]
            if not candidates:
                candidates = bms   # wrap around
            target = min(candidates, key=_key)
        else:
            candidates = [bm for bm in bms if _key(bm) < cur_key]
            if not candidates:
                candidates = bms
            target = max(candidates, key=_key)

        view.go_to_page(target["page_idx"])
        view.get_editor().SetInsertionPoint(target["char_pos"])
        self._statusbar.set_status(f"Bookmark: {target['name']}")

    def on_bookmark_goto(self, _event=None) -> None:
        """Show a list of bookmarks and jump to the chosen one."""
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        bms     = self._db.get_bookmarks(doc_key)
        if not bms:
            self._statusbar.set_status("No bookmarks in this document.")
            return
        names = [bm["name"] for bm in bms]
        dlg   = wx.SingleChoiceDialog(
            self, "Select a bookmark to go to:", "Go to Bookmark", names)
        if dlg.ShowModal() == wx.ID_OK:
            bm = bms[dlg.GetSelection()]
            view.go_to_page(bm["page_idx"])
            view.get_editor().SetInsertionPoint(bm["char_pos"])
            self._statusbar.set_status(f"Bookmark: {bm['name']}")
        dlg.Destroy()

    def on_bookmark_list(self, _event=None) -> None:
        """Open the bookmark manager dialog."""
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        bms     = self._db.get_bookmarks(doc_key)
        from scan_master.dialogs import BookmarkListDialog
        dlg = BookmarkListDialog(self, bms)
        rc  = dlg.ShowModal()
        if rc == wx.ID_OK:
            nav = dlg.get_navigate_to()
            if nav:
                view.go_to_page(nav[0])
                view.get_editor().SetInsertionPoint(nav[1])
        elif rc == wx.ID_DELETE:
            bid = dlg.get_delete_id()
            if bid is not None:
                self._db.delete_bookmark(bid)
                self._statusbar.set_status("Bookmark deleted.")
        dlg.Destroy()

    def on_bookmark_delete(self, _event=None) -> None:
        """Delete the bookmark at or nearest to the current position."""
        self.on_bookmark_list()

    # ------------------------------------------------------------------
    # Insert > Notes
    # ------------------------------------------------------------------

    def on_note_insert(self, _event=None) -> None:
        """Attach a note at the current cursor position."""
        view = self._get_active_view()
        if not view:
            return
        doc    = view.get_document()
        editor = view.get_editor()
        from scan_master.dialogs import AnnotationDialog
        dlg = AnnotationDialog(self, dialog_title="Insert Note")
        if dlg.ShowModal() == wx.ID_OK:
            title   = dlg.get_title()
            content = dlg.get_content()
            if content:
                doc_key  = self._doc_path_for_bookmarks()
                page_idx = doc.current_page_index
                char_pos = editor.GetInsertionPoint()
                self._db.add_note(doc_key, page_idx, char_pos, title, content)
                # Insert a small marker at the cursor
                editor.WriteText("⚓")
                self._statusbar.set_status("Note inserted.")
        dlg.Destroy()

    def on_note_next(self, _event=None) -> None:
        self._navigate_note(forward=True)

    def on_note_prev(self, _event=None) -> None:
        self._navigate_note(forward=False)

    def _navigate_note(self, forward: bool) -> None:
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        notes   = self._db.get_notes(doc_key)
        if not notes:
            self._statusbar.set_status("No notes in this document.")
            return
        doc    = view.get_document()
        editor = view.get_editor()
        cur_key = (doc.current_page_index, editor.GetInsertionPoint())

        def _key(n):
            return (n["page_idx"], n["char_pos"])

        if forward:
            candidates = [n for n in notes if _key(n) > cur_key] or notes
            target = min(candidates, key=_key)
        else:
            candidates = [n for n in notes if _key(n) < cur_key] or notes
            target = max(candidates, key=_key)

        view.go_to_page(target["page_idx"])
        view.get_editor().SetInsertionPoint(target["char_pos"])
        self._statusbar.set_status(
            f"Note: {target['title'] or '(untitled)'}")

    def on_note_goto(self, _event=None) -> None:
        """Show note titles and jump to the chosen one."""
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        notes   = self._db.get_notes(doc_key)
        if not notes:
            self._statusbar.set_status("No notes in this document.")
            return
        names = [n["title"] or f"(page {n['page_idx']+1})" for n in notes]
        dlg   = wx.SingleChoiceDialog(
            self, "Select a note to go to:", "Go to Note", names)
        if dlg.ShowModal() == wx.ID_OK:
            note = notes[dlg.GetSelection()]
            view.go_to_page(note["page_idx"])
            view.get_editor().SetInsertionPoint(note["char_pos"])
        dlg.Destroy()

    def on_note_modify(self, _event=None) -> None:
        """Open the note nearest the cursor for editing."""
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        notes   = self._db.get_notes(doc_key)
        if not notes:
            self._statusbar.set_status("No notes in this document.")
            return
        # Pick the closest note to the current position
        doc    = view.get_document()
        editor = view.get_editor()
        cur_key = (doc.current_page_index, editor.GetInsertionPoint())
        note = min(notes,
                   key=lambda n: abs(n["page_idx"] - cur_key[0]) * 100000
                               + abs(n["char_pos"] - cur_key[1]))
        from scan_master.dialogs import AnnotationDialog
        dlg = AnnotationDialog(
            self,
            title=note["title"],
            content=note["content"],
            dialog_title="Modify Note",
        )
        if dlg.ShowModal() == wx.ID_OK:
            self._db.update_note(note["id"], dlg.get_title(), dlg.get_content())
            self._statusbar.set_status("Note updated.")
        dlg.Destroy()

    def on_note_list(self, _event=None) -> None:
        """Open the Notes manager dialog."""
        view = self._get_active_view()
        if not view:
            return
        doc_key = self._doc_path_for_bookmarks()
        notes   = self._db.get_notes(doc_key)
        from scan_master.dialogs import AnnotationsListDialog
        dlg = AnnotationsListDialog(self, notes)
        rc  = dlg.ShowModal()
        if rc == wx.ID_OK:
            nav = dlg.get_navigate_to()
            if nav:
                view.go_to_page(nav[0])
                view.get_editor().SetInsertionPoint(nav[1])
        elif rc == wx.ID_EDIT:
            note = dlg.get_modify_note()
            if note:
                from scan_master.dialogs import AnnotationDialog
                edlg = AnnotationDialog(
                    self,
                    title=note["title"],
                    content=note["content"],
                    dialog_title="Modify Note",
                )
                if edlg.ShowModal() == wx.ID_OK:
                    self._db.update_note(
                        note["id"], edlg.get_title(), edlg.get_content())
                edlg.Destroy()
        elif rc == wx.ID_DELETE:
            nid = dlg.get_delete_id()
            if nid is not None:
                self._db.delete_note(nid)
                self._statusbar.set_status("Note deleted.")
        dlg.Destroy()

    def on_note_delete(self, _event=None) -> None:
        """Delete the note nearest the current cursor."""
        self.on_note_list()

    # ------------------------------------------------------------------
    # Review > Comments
    # ------------------------------------------------------------------

    def on_comment_insert(self, _event=None) -> None:
        """Attach a comment to the current selection."""
        view = self._get_active_view()
        if not view:
            return
        editor  = view.get_editor()
        doc     = view.get_document()
        doc_key = self._doc_path_for_bookmarks()
        sel_start, sel_end = editor.GetSelection()
        author = self._db.get_setting("review.author_name", "")
        from scan_master.dialogs import CommentDialog
        dlg = CommentDialog(self, author=author, dialog_title="Insert Comment")
        if dlg.ShowModal() == wx.ID_OK:
            content = dlg.get_content()
            author  = dlg.get_author()
            if content:
                self._db.set_setting("review.author_name", author)
                self._db.add_comment(
                    doc_key,
                    doc.current_page_index,
                    sel_start,
                    sel_end,
                    author,
                    content,
                )
                # Highlight the commented range in yellow
                if sel_start != sel_end:
                    attr = wx.TextAttr()
                    attr.SetBackgroundColour(wx.Colour(255, 255, 150))
                    editor.SetStyle(sel_start, sel_end, attr)
                self._statusbar.set_status("Comment added.")
        dlg.Destroy()

    def on_comment_next(self, _event=None) -> None:
        self._navigate_comment(forward=True)

    def on_comment_prev(self, _event=None) -> None:
        self._navigate_comment(forward=False)

    def _navigate_comment(self, forward: bool) -> None:
        view = self._get_active_view()
        if not view:
            return
        doc_key  = self._doc_path_for_bookmarks()
        comments = self._db.get_comments(doc_key)
        if not comments:
            self._statusbar.set_status("No comments in this document.")
            return
        doc    = view.get_document()
        editor = view.get_editor()
        cur_key = (doc.current_page_index, editor.GetInsertionPoint())

        def _key(c):
            return (c["page_idx"], c["sel_start"])

        if forward:
            candidates = [c for c in comments if _key(c) > cur_key] or comments
            target = min(candidates, key=_key)
        else:
            candidates = [c for c in comments if _key(c) < cur_key] or comments
            target = max(candidates, key=_key)

        view.go_to_page(target["page_idx"])
        view.get_editor().SetInsertionPoint(target["sel_start"])
        self._statusbar.set_status(
            f"Comment by {target['author'] or 'unknown'}: "
            f"{target['content'][:60]}")

    def on_comment_list(self, _event=None) -> None:
        """Open the Comments manager dialog."""
        view = self._get_active_view()
        if not view:
            return
        doc_key  = self._doc_path_for_bookmarks()
        comments = self._db.get_comments(doc_key)
        from scan_master.dialogs import CommentsListDialog
        dlg = CommentsListDialog(self, comments)
        rc  = dlg.ShowModal()
        if rc == wx.ID_OK:
            nav = dlg.get_navigate_to()
            if nav:
                view.go_to_page(nav[0])
                view.get_editor().SetInsertionPoint(nav[1])
        elif rc == wx.ID_DELETE:
            cid = dlg.get_delete_id()
            if cid is not None:
                self._db.delete_comment(cid)
                self._statusbar.set_status("Comment deleted.")
        dlg.Destroy()

    # ------------------------------------------------------------------
    # Help > About
    # ------------------------------------------------------------------

    def on_help_about(self, _event=None) -> None:
        info = wx.adv.AboutDialogInfo()
        info.SetName(APP_NAME)
        info.SetVersion("2.4.0")
        info.SetDescription(
            "An accessible scanning and rich-text word processor\n"
            "built with Python and wxPython."
        )
        info.SetCopyright("© 2026 Deenadayalan Moodley. All rights reserved.")
        info.SetLicence(
            "Released under the licence included with this distribution."
        )
        wx.adv.AboutBox(info, self)

    # ------------------------------------------------------------------
    # Keyboard-manager dispatch aliases
    # The keyboard manager calls getattr(frame, "on_" + feature.replace(".", "_")).
    # Where the feature category prefix differs from the handler prefix,
    # add thin aliases so both the menu bindings and the keyboard manager work.
    # ------------------------------------------------------------------

    # tools.clips_manage → on_tools_clips_manage
    def on_tools_clips_manage(self, _event=None) -> None:
        self.on_clips_manage(_event)

    # tools.clips_quick_insert → on_tools_clips_quick_insert
    def on_tools_clips_quick_insert(self, _event=None) -> None:
        self.on_clips_quick_insert(_event)

    # review.comment_insert → on_review_comment_insert
    def on_review_comment_insert(self, _event=None) -> None:
        self.on_comment_insert(_event)

    # review.comment_next → on_review_comment_next
    def on_review_comment_next(self, _event=None) -> None:
        self.on_comment_next(_event)

    # review.comment_prev → on_review_comment_prev
    def on_review_comment_prev(self, _event=None) -> None:
        self.on_comment_prev(_event)

    # review.comment_list → on_review_comment_list
    def on_review_comment_list(self, _event=None) -> None:
        self.on_comment_list(_event)

    # review.comment_delete → on_review_comment_delete
    def on_review_comment_delete(self, _event=None) -> None:
        # Reuse the list dialog which offers delete
        self.on_comment_list(_event)
