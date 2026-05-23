"""ArcScan main window frame.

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

from arcscan.app              import APP_NAME
from arcscan                  import ids as ID
from arcscan.db               import get_db
from arcscan.keyboard_manager import KeyboardManager
from arcscan.document         import ArcScanDocument
from arcscan.document_view    import DocumentView
from arcscan.page_sidebar     import PageSidebar
from arcscan.statusbar        import ArcScanStatusBar
from arcscan.menubar          import build_menubar
from arcscan.toolbar          import build_standard_toolbar, build_formatting_toolbar
from arcscan.styles           import StyleRegistry
from arcscan.dialogs          import (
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
from arcscan.printing         import ArcScanPrintout
from arcscan.speech_engine    import SAPIEngine
from arcscan.autocorrect      import AutocorrectManager

IMPORT_WILDCARD = (
    "All Supported (*.axf;*.rtf;*.txt;*.docx;*.odt;*.html;*.htm;*.pdf)|"
    "*.axf;*.rtf;*.txt;*.docx;*.odt;*.html;*.htm;*.pdf|"
    "ArcScan Document (*.axf)|*.axf|"
    "Rich Text Format (*.rtf)|*.rtf|"
    "Plain Text (*.txt)|*.txt|"
    "Word Document (*.docx)|*.docx|"
    "OpenDocument Text (*.odt)|*.odt|"
    "HTML (*.html;*.htm)|*.html;*.htm|"
    "PDF (*.pdf)|*.pdf|"
    "All files (*.*)|*.*"
)

EXPORT_WILDCARD = (
    "ArcScan Document (*.axf)|*.axf|"
    "Rich Text Format (*.rtf)|*.rtf|"
    "Plain Text (*.txt)|*.txt|"
    "Word Document (*.docx)|*.docx|"
    "OpenDocument Text (*.odt)|*.odt|"
    "HTML (*.html)|*.html|"
    "PDF (*.pdf)|*.pdf|"
    "All files (*.*)|*.*"
)

# Keep old name as alias so any remaining references still resolve.
FILE_WILDCARD = IMPORT_WILDCARD

INITIAL_WIDTH  = 1024
INITIAL_HEIGHT = 720


class MainFrame(wx.Frame):
    """Top-level application window for ArcScan."""

    def __init__(self) -> None:
        super().__init__(None, title=APP_NAME,
                         size=wx.Size(INITIAL_WIDTH, INITIAL_HEIGHT))

        self._find_data: wx.FindReplaceData | None = None
        self._find_dlg:  wx.FindReplaceDialog | None = None
        self._alt_pending: bool = False
        self._untitled_counter: int = 0
        self._page_marker: tuple | None = None   # (page_index, char_pos)

        # Page setup data persists across print/preview calls within a session.
        self._page_setup_data = wx.PageSetupDialogData()
        self._page_setup_data.SetMarginTopLeft(wx.Point(25, 25))
        self._page_setup_data.SetMarginBottomRight(wx.Point(25, 25))

        self._db = get_db()

        # Speech engine — initialised eagerly; graceful no-op if SAPI absent.
        self._speech = SAPIEngine.get_instance()
        self._speech.initialize(self._db)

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
        self._statusbar = ArcScanStatusBar(self)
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
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,        id=wx.ID_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,      id=wx.ID_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline,   id=wx.ID_UNDERLINE)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,        id=ID.ID_FORMAT_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,      id=ID.ID_FORMAT_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline,   id=ID.ID_FORMAT_UNDERLINE)
        self.Bind(wx.EVT_UPDATE_UI, self.on_update_ui_superscript,  id=ID.ID_FORMAT_SUPERSCRIPT)
        self.Bind(wx.EVT_UPDATE_UI, self.on_update_ui_subscript,    id=ID.ID_FORMAT_SUBSCRIPT)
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

    def _new_tab(self, document: ArcScanDocument | None = None) -> DocumentView:
        """Create a new DocumentView tab and return it."""
        if document is None:
            document = ArcScanDocument(title=self._next_untitled_title())
        view = DocumentView(self._notebook, document)
        title = document.title or "Untitled"
        self._notebook.AddPage(view, title, select=True)
        # Bind per-editor events so the frame status bar stays in sync.
        editor = view.get_editor()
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

        if ext in (".docx", ".odt", ".html", ".htm"):
            # Pandoc conversion on a background thread to avoid UI freeze.
            self._statusbar.set_status(f"Opening {os.path.basename(path)}…")
            threading.Thread(
                target=self._pandoc_open_worker,
                args=(path,),
                daemon=True,
            ).start()
            return

        doc = None
        if ext == ".axf":
            d = ArcScanDocument()
            if d.load_from_axf(path):
                doc = d
        elif ext == ".rtf":
            doc = ArcScanDocument.from_rtf_file(path)
        elif ext == ".txt":
            doc = ArcScanDocument.from_txt_file(path)

        if doc is not None:
            self._finish_file_open(path, doc)
        else:
            # Fallback: raw load via RICHEDIT
            d = ArcScanDocument(title=os.path.splitext(os.path.basename(path))[0])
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
            total, with_text = ArcScanDocument.pdf_check_text(path)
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
            from arcscan.ocr_utils import ocr_image
            from arcscan.document import _plain_text_to_rtf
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
                new_doc = ArcScanDocument(title=title)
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
                    target_doc.add_page(image=i, rtf=r)
                    # Refresh sidebar on first page and every 10th thereafter
                    if pn == 0 or (pn + 1) % 10 == 0 or pn + 1 == total:
                        self._sidebar.refresh(target_doc)
                        self._update_tab_title(target_view)
                    # Load the first page into the editor immediately
                    if pn == 0:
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
            doc = ArcScanDocument.from_pandoc(path)
        except Exception:
            doc = None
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

        view = self._new_tab(doc)
        self._update_tab_title(view)
        self._db.add_recent_file(path)
        self._file_history.AddFileToHistory(path)
        self._update_title()
        self._statusbar.set_status(basename)
        self._show_import_summary(basename, n_pages, pages_w_text)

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
        from arcscan.document_view import VIEW_CONTINUOUS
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
        default = (doc.title or "Untitled") + ".axf"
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
        # Filter index → canonical extension
        _ext_map = {0: ".axf", 1: ".rtf", 2: ".txt", 3: ".docx",
                    4: ".odt", 5: ".html", 6: ".pdf"}
        if idx in _ext_map:
            base, cur_ext = os.path.splitext(path)
            if cur_ext.lower() != _ext_map[idx]:
                path = base + _ext_map[idx]
        ext = os.path.splitext(path)[1].lower()
        ok  = self._export_document(doc, view, path, ext)
        if ok:
            if ext == ".axf":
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
        """Export *doc* to *path* in the format implied by *ext*."""
        if ext == ".axf":
            return doc.save_to_axf(path)
        if ext == ".rtf":
            return doc.export_rtf(path)
        if ext == ".txt":
            return view.get_editor().save_file(path)
        # Pandoc-based export.
        _pandoc_fmts = {".docx": "docx", ".odt": "odt",
                        ".html": "html", ".pdf": "pdf"}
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
        # Fallback: ask RICHEDIT to save.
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

    def _on_text_changed(self, event: wx.Event) -> None:
        editor = self._get_active_editor()
        if editor is None or not editor.IsModified():
            event.Skip()
            return
        view = self._get_active_view()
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
        printout_prev  = ArcScanPrintout(e.GetHandle(), title, self._page_setup_data)
        printout_print = ArcScanPrintout(e.GetHandle(), title, self._page_setup_data)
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
        printout = ArcScanPrintout(e.GetHandle(), title, self._page_setup_data)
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

    def on_edit_paste_special(self, _event=None) -> None:
        wx.MessageBox("Paste Special — coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_edit_select_all(self, _event=None) -> None:
        e = self._get_active_editor()
        if e:
            e.SelectAll()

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
        from arcscan.document_view import VIEW_CONTINUOUS, VIEW_TEXT
        view = self._get_active_view()
        if not view:
            return
        if view.get_view_mode() == VIEW_CONTINUOUS:
            view.set_view_mode(VIEW_TEXT)
        else:
            view.set_view_mode(VIEW_CONTINUOUS)
        self._sync_view_menu_checkitems()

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
        wx.MessageBox("Page Reorder dialog — coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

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
        self._speech.speak_all(e)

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
            self._speech.speak_page(e)

    def on_speech_settings(self, _event=None) -> None:
        if not self._speech.is_available():
            if not self._speech.initialize(self._db):
                self._speech_not_available()
                return
        dlg = SpeechSettingsDialog(self, self._speech, self._db)
        if dlg.ShowModal() == wx.ID_OK:
            dlg.apply_to_engine()
            self._speech.reload_pronunciation(self._db)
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
        from arcscan.document import BLANK_RTF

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
            doc = ArcScanDocument(title=self._next_untitled_title())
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
        e = self._get_active_editor()
        if e is None:
            return
        import datetime
        now = datetime.datetime.now().strftime("%d %B %Y  %H:%M")
        e.WriteText(now)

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
        wx.MessageBox("Borders and Shading — coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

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
        dlg = SpellCheckDialog(self, e)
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
        from arcscan.dialogs import KeyboardManagerDialog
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

    def _help_url(self, filename: str = "index.html") -> str | None:
        """Return a file:// URL for a help HTML page, or None if not found."""
        import sys
        if getattr(sys, "frozen", False):
            base = os.path.join(sys._MEIPASS, "help")
        else:
            base = os.path.join(
                os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                "help",
            )
        path = os.path.join(base, filename)
        if not os.path.exists(path):
            return None
        return "file:///" + path.replace("\\", "/")

    def on_help_manual(self, _event=None) -> None:
        url = self._help_url("index.html")
        if url:
            wx.LaunchDefaultBrowser(url)
        else:
            wx.MessageBox(
                "Help files not found.\n\nExpected a 'help' folder next to the application.",
                APP_NAME, wx.OK | wx.ICON_INFORMATION, self,
            )

    def on_help_quick_start(self, _event=None) -> None:
        url = self._help_url("getting_started.html") or self._help_url("index.html")
        if url:
            wx.LaunchDefaultBrowser(url)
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

    def on_help_about(self, _event=None) -> None:
        info = wx.adv.AboutDialogInfo()
        info.SetName(APP_NAME)
        info.SetVersion("2.0.0")
        info.SetDescription(
            "An accessible scanning and rich-text word processor\n"
            "built with Python and wxPython."
        )
        info.SetCopyright("© 2026 Deenadayalan Moodley. All rights reserved.")
        info.SetLicence(
            "Released under the licence included with this distribution."
        )
        wx.adv.AboutBox(info, self)
