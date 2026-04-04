"""ArcScan main window frame.

Responsibilities:
- Compose the editor, menu bar, toolbars, and status bar.
- Own all menu/toolbar event handlers.
- Keep document state (current path, dirty flag).
- Persist view preferences (toolbar/status bar visibility) via wx.Config.
- Update the frame title to reflect current document and dirty state.
- Update the status bar on caret movement, zoom change, and document edits.

Layout strategy:
    wx.Frame
    ├─ wx.StatusBar          (SetStatusBar — positioned by frame)
    └─ wx.Panel (main_panel)
       └─ wx.BoxSizer (vertical)
          ├─ wx.ToolBar  Standard toolbar
          ├─ wx.ToolBar  Formatting toolbar
          └─ ArcScanEditor (fills remaining space)

Both toolbars are children of main_panel so they can be shown/hidden
via the sizer without disturbing the frame's built-in toolbar slot.
"""

import os
import wx
import wx.adv

from arcscan.app       import APP_NAME, CONFIG_PATH
from arcscan           import ids as ID
from arcscan.editor    import ArcScanEditor
from arcscan.statusbar import ArcScanStatusBar
from arcscan.menubar   import build_menubar
from arcscan.toolbar   import build_standard_toolbar, build_formatting_toolbar
from arcscan.styles    import StyleRegistry
from arcscan.dialogs   import (
    ParagraphDialog,
    StylesDialog,
    TableDialog,
    HyperlinkDialog,
    SymbolDialog,
    NoteDialog,
    WordCountDialog,
    SpellCheckDialog,
    PreferencesDialog,
)

# Wildcard string for the open/save file dialogs.
FILE_WILDCARD = (
    "Rich Text Format (*.rtf)|*.rtf|"
    "Plain Text (*.txt)|*.txt|"
    "All files (*.*)|*.*"
)

# wx.Config keys (relative to CONFIG_PATH set in __init__).
KEY_TOOLBAR_STANDARD   = "View/StandardToolbar"
KEY_TOOLBAR_FORMATTING = "View/FormattingToolbar"
KEY_STATUSBAR          = "View/StatusBar"
KEY_WIN_X              = "Window/X"
KEY_WIN_Y              = "Window/Y"
KEY_WIN_W              = "Window/Width"
KEY_WIN_H              = "Window/Height"
KEY_WIN_MAXIMISED      = "Window/Maximised"

INITIAL_WIDTH  = 960
INITIAL_HEIGHT = 700


class MainFrame(wx.Frame):
    """Top-level application window for ArcScan."""

    def __init__(self) -> None:
        super().__init__(None, title=APP_NAME,
                         size=wx.Size(INITIAL_WIDTH, INITIAL_HEIGHT))

        self._doc_path: str | None = None
        # Find & Replace modeless dialog state.
        self._find_data: wx.FindReplaceData | None = None
        self._find_dlg:  wx.FindReplaceDialog | None = None
        # True while Alt is held alone; cleared when any other key is pressed.
        self._alt_pending: bool = False
        # Guards against the spurious EVT_TEXT that RICHEDIT50W fires when
        # the control is first shown.  Set to True by _finish_startup() after
        # the first event-loop iteration, once DiscardEdits() has been called.
        self._doc_ready: bool = False

        # wx.FileHistory for File > Recent Files.
        self._file_history = wx.FileHistory(maxFiles=10)

        # wx.Config — single instance shared across the app.
        self._config = wx.Config(APP_NAME)
        self._config.SetPath(CONFIG_PATH)
        self._file_history.Load(self._config)

        # Named styles registry — created before _build_ui so the toolbar
        # style choice can be populated during construction.
        self._style_registry = StyleRegistry(self._config)

        self._build_ui()
        self._restore_view_prefs()
        self._restore_window_geometry()

        self.Bind(wx.EVT_CLOSE,      self._on_close)
        self.Bind(wx.EVT_CHAR_HOOK,  self._on_char_hook)

        # Defer clearing RICHEDIT's initial modification state until the
        # first event-loop iteration so any startup EVT_TEXT is discarded.
        wx.CallAfter(self._finish_startup)

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        # Status bar — SetStatusBar positions it at the bottom automatically.
        self._statusbar = ArcScanStatusBar(self)
        self.SetStatusBar(self._statusbar)

        # Main panel — fills the client area above the status bar.
        self._main_panel = wx.Panel(self)

        # Both toolbars are children of the panel so they participate in
        # the panel's sizer layout (hide/show works correctly).
        self._tb_standard   = build_standard_toolbar(self._main_panel, self)
        self._tb_formatting = build_formatting_toolbar(self._main_panel, self)

        # Editor — also a child of the panel.
        self._editor = ArcScanEditor(self._main_panel)

        # Vertical sizer: standard toolbar, formatting toolbar, editor.
        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(self._tb_standard,   0, wx.EXPAND)
        sizer.Add(self._tb_formatting, 0, wx.EXPAND)
        sizer.Add(self._editor,        1, wx.EXPAND)
        self._main_panel.SetSizer(sizer)

        # Menu bar — built after toolbars so View check-items can be synced.
        mb = build_menubar(self, self._file_history)
        self.SetMenuBar(mb)

        # Wire up editor events.
        self._editor.Bind(wx.EVT_TEXT,    self._on_text_changed)
        self._editor.Bind(wx.EVT_LEFT_UP, self._on_caret_moved)
        self._editor.Bind(wx.EVT_KEY_UP,  self._on_caret_moved)
        # Alt key-up is used to activate the menu bar (lone Alt only).
        self._editor.Bind(wx.EVT_KEY_UP,  self._on_editor_key_up)

        self._update_title()
        self._update_zoom_status()
        self._update_style_choice()

        # EVT_UPDATE_UI keeps the toolbar toggle buttons (Bold/Italic/Underline)
        # in sync with the caret formatting.  For the Format *menu* items we
        # cannot rely on EVT_UPDATE_UI because RICHEDIT50W intercepts those
        # stock IDs on Windows before our handler runs.  EVT_MENU_OPEN is used
        # instead to set the check state directly just before the menu draws.
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,      id=wx.ID_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,    id=wx.ID_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline, id=wx.ID_UNDERLINE)
        # Custom IDs used by the Format menu (not stock IDs, so not intercepted
        # by the TextCtrl).  EVT_UPDATE_UI for these is belt-and-braces;
        # EVT_MENU_OPEN also sets check state directly for reliability.
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_bold,      id=ID.ID_FORMAT_BOLD)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_italic,    id=ID.ID_FORMAT_ITALIC)
        self.Bind(wx.EVT_UPDATE_UI, self._on_update_ui_underline, id=ID.ID_FORMAT_UNDERLINE)
        self.Bind(wx.EVT_MENU_OPEN, self._on_menu_open)

        # Find & Replace dialog events (modeless; fired on the parent frame).
        self.Bind(wx.EVT_FIND,             self._on_find)
        self.Bind(wx.EVT_FIND_NEXT,        self._on_find)
        self.Bind(wx.EVT_FIND_REPLACE,     self._on_find_replace)
        self.Bind(wx.EVT_FIND_REPLACE_ALL, self._on_find_replace_all)
        self.Bind(wx.EVT_FIND_CLOSE,       self._on_find_close)

    # ------------------------------------------------------------------
    # Persistence
    # ------------------------------------------------------------------

    def _restore_view_prefs(self) -> None:
        cfg = self._config
        show_std = cfg.ReadBool(KEY_TOOLBAR_STANDARD,   True)
        show_fmt = cfg.ReadBool(KEY_TOOLBAR_FORMATTING, True)
        show_sb  = cfg.ReadBool(KEY_STATUSBAR,          True)

        self._tb_standard.Show(show_std)
        self._tb_formatting.Show(show_fmt)
        self._statusbar.Show(show_sb)
        self._main_panel.Layout()

        self._sync_view_menu_checkitems()

    def _save_view_prefs(self) -> None:
        cfg = self._config
        cfg.WriteBool(KEY_TOOLBAR_STANDARD,   self._tb_standard.IsShown())
        cfg.WriteBool(KEY_TOOLBAR_FORMATTING, self._tb_formatting.IsShown())
        cfg.WriteBool(KEY_STATUSBAR,          self._statusbar.IsShown())
        cfg.Flush()

    def _restore_window_geometry(self) -> None:
        cfg = self._config
        if cfg.HasEntry(KEY_WIN_X):
            x = cfg.ReadInt(KEY_WIN_X, 50)
            y = cfg.ReadInt(KEY_WIN_Y, 50)
            w = cfg.ReadInt(KEY_WIN_W, INITIAL_WIDTH)
            h = cfg.ReadInt(KEY_WIN_H, INITIAL_HEIGHT)
            self.SetPosition(wx.Point(x, y))
            self.SetSize(wx.Size(w, h))
        if cfg.ReadBool(KEY_WIN_MAXIMISED, False):
            self.Maximize()

    def _save_window_geometry(self) -> None:
        cfg = self._config
        if not self.IsMaximized():
            pos  = self.GetPosition()
            size = self.GetSize()
            cfg.WriteInt(KEY_WIN_X, pos.x)
            cfg.WriteInt(KEY_WIN_Y, pos.y)
            cfg.WriteInt(KEY_WIN_W, size.width)
            cfg.WriteInt(KEY_WIN_H, size.height)
        cfg.WriteBool(KEY_WIN_MAXIMISED, self.IsMaximized())
        cfg.Flush()

    # ------------------------------------------------------------------
    # Title and status bar
    # ------------------------------------------------------------------

    def _update_title(self) -> None:
        name  = os.path.basename(self._doc_path) if self._doc_path else "Untitled"
        dirty = " *" if self._editor.IsModified() else ""
        self.SetTitle(f"{APP_NAME} \u2014 {name}{dirty}")

    def _update_status_position(self) -> None:
        """Compute line/col from raw text and update the status bar field."""
        try:
            caret = self._editor.GetInsertionPoint()  # 0-based insertion point
            text  = self._editor.GetValue()
            caret = max(0, min(caret, len(text)))
            text_to_caret = text[:caret]
            line    = text_to_caret.count("\n") + 1
            last_nl = text_to_caret.rfind("\n")
            # Column is 1-based: chars after last newline, or pos+1 on first line.
            col = (caret - last_nl) if last_nl >= 0 else (caret + 1)
            self._statusbar.set_position(line, col)
        except Exception:
            pass

    def _update_word_count(self) -> None:
        text  = self._editor.GetValue()
        words = len(text.split()) if text.strip() else 0
        self._statusbar.set_word_count(words)

    def _update_zoom_status(self) -> None:
        pct = round(self._editor.get_zoom() * 100)
        self._statusbar.set_zoom(pct)

    def _update_style_choice(self) -> None:
        """Sync the Styles drop-down on the formatting toolbar with StyleRegistry."""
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
        """Keep View menu check-items in sync with actual widget visibility."""
        mb = self.GetMenuBar()
        if mb is None:
            return
        mb.Check(ID.ID_VIEW_TOOLBAR_STANDARD,   self._tb_standard.IsShown())
        mb.Check(ID.ID_VIEW_TOOLBAR_FORMATTING, self._tb_formatting.IsShown())
        mb.Check(ID.ID_VIEW_STATUSBAR,          self._statusbar.IsShown())

    # ------------------------------------------------------------------
    # Document state helpers
    # ------------------------------------------------------------------

    def _prompt_save_if_dirty(self) -> bool:
        """Prompt to save if modified. Returns False if user cancelled.

        If the editor has been modified but its content is now empty, the
        user typed and then deleted everything — treat that as no changes
        worth saving and allow the operation to proceed silently.
        """
        if not self._editor.IsModified():
            return True
        if not self._editor.GetValue().strip():
            # Content is empty — nothing to save, reset flag and continue.
            self._editor.DiscardEdits()
            return True
        name   = os.path.basename(self._doc_path) if self._doc_path else "Untitled"
        result = wx.MessageBox(
            f'Do you want to save changes to "{name}"?',
            APP_NAME,
            wx.YES_NO | wx.CANCEL | wx.ICON_QUESTION,
            self,
        )
        if result == wx.YES:
            return self._do_save()
        if result == wx.CANCEL:
            return False
        return True  # NO — discard changes

    def _do_save(self) -> bool:
        """Save to current path, or fall back to Save As. Returns success."""
        if self._doc_path:
            ok = self._editor.save_file(self._doc_path)
            if ok:
                self._file_history.AddFileToHistory(self._doc_path)
                self._file_history.Save(self._config)
                self._update_title()
                self._statusbar.set_status(os.path.basename(self._doc_path))
            return ok
        return self._do_save_as()

    def _do_save_as(self) -> bool:
        """Show Save As dialog and save. Returns success."""
        default = os.path.basename(self._doc_path) if self._doc_path else "Untitled.rtf"
        dlg = wx.FileDialog(
            self,
            message="Save As",
            defaultFile=default,
            wildcard=FILE_WILDCARD,
            style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT,
        )
        if dlg.ShowModal() == wx.ID_OK:
            path = dlg.GetPath()
            idx  = dlg.GetFilterIndex()
            dlg.Destroy()
            # Enforce correct extension based on the selected filter:
            #   index 0 → .rtf,  index 1 → .txt
            ext_map = {0: ".rtf", 1: ".txt"}
            if idx in ext_map:
                base, ext = os.path.splitext(path)
                if ext.lower() != ext_map[idx]:
                    path = base + ext_map[idx]
            ok = self._editor.save_file(path)
            if ok:
                self._doc_path = path
                self._file_history.AddFileToHistory(path)
                self._file_history.Save(self._config)
                self._update_title()
                self._statusbar.set_status(os.path.basename(path))
            return ok
        dlg.Destroy()
        return False

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_char_hook(self, event: wx.KeyEvent) -> None:
        """Keyboard pre-filter for menu-bar accessibility.

        Responsibilities
        ----------------
        1. Alt alone  → start tracking; activate menu bar on Alt *release*
           (handled in _on_editor_key_up) so that Alt+key combos such as
           Alt+F4 are not accidentally intercepted.
        2. Alt+F4     → close the application (WM_SYSKEYDOWN is consumed by
           the child editor before Windows can post WM_SYSCOMMAND SC_CLOSE).
        3. F10 alone  → activate menu bar immediately (standard Windows).
        4. Any other key while Alt is tracked → cancel pending activation.
        """
        key      = event.GetKeyCode()
        no_ctrl  = not event.ControlDown()
        no_shift = not event.ShiftDown()

        # Alt+F4 — close (system shortcut; must be forwarded explicitly
        # because the editor consumes WM_SYSKEYDOWN).
        if key == wx.WXK_F4 and event.AltDown() and no_ctrl and no_shift:
            self._alt_pending = False
            self.Close()
            return

        # Any key pressed while Alt is held cancels lone-Alt tracking.
        if event.AltDown() and key not in (wx.WXK_ALT, wx.WXK_SHIFT, wx.WXK_CONTROL):
            self._alt_pending = False
            event.Skip()
            return

        # F10 alone — activate menu bar immediately on key-down.
        if key == wx.WXK_F10 and no_ctrl and no_shift and not event.AltDown():
            import ctypes
            ctypes.windll.user32.PostMessageW(
                self.GetHandle(), 0x0112, 0xF100, 0  # WM_SYSCOMMAND SC_KEYMENU
            )
            return

        # Alt pressed alone — begin tracking; menu fires on release.
        if key == wx.WXK_ALT and no_ctrl and no_shift:
            self._alt_pending = True
            event.Skip()  # Let native handling proceed for other Alt uses.
            return

        event.Skip()

    def _on_editor_key_up(self, event: wx.KeyEvent) -> None:
        """Activate the menu bar when Alt is released without another key."""
        if event.GetKeyCode() == wx.WXK_ALT and self._alt_pending:
            self._alt_pending = False
            import ctypes
            ctypes.windll.user32.PostMessageW(
                self.GetHandle(), 0x0112, 0xF100, 0  # WM_SYSCOMMAND SC_KEYMENU
            )
            return  # Consumed — do not call Skip().
        self._alt_pending = False
        event.Skip()

    def _on_close(self, event: wx.CloseEvent) -> None:
        if event.CanVeto() and not self._prompt_save_if_dirty():
            event.Veto()
            return
        # Destroy the modeless Find dialog before tearing down the frame.
        if self._find_dlg is not None:
            self._find_dlg.Destroy()
            self._find_dlg = None
        self._save_view_prefs()
        self._save_window_geometry()
        self._file_history.Save(self._config)
        self.Destroy()

    def _finish_startup(self) -> None:
        """Called on the first event-loop iteration after the frame is shown.

        RICHEDIT50W sets its internal modification flag during its own Win32
        initialisation, which fires EVT_TEXT before the user touches the
        document.  Calling DiscardEdits() here resets that flag, then we set
        _doc_ready = True so that subsequent EVT_TEXT events are treated as
        real user changes.
        """
        self._editor.DiscardEdits()
        self._doc_ready = True
        self._update_title()   # Ensure title shows no '*' on startup.

    def _on_text_changed(self, event: wx.Event) -> None:
        # Ignore EVT_TEXT fired before startup is fully complete (e.g.
        # RICHEDIT50W's internal initialisation event on first Show()).
        if not self._doc_ready:
            event.Skip()
            return
        self._update_title()
        self._update_word_count()
        event.Skip()

    def _on_caret_moved(self, event: wx.Event) -> None:
        self._update_status_position()
        event.Skip()

    def _on_update_ui_bold(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._editor.is_bold())
        except Exception:
            event.Check(False)

    def _on_update_ui_italic(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._editor.is_italic())
        except Exception:
            event.Check(False)

    def _on_update_ui_underline(self, event: wx.UpdateUIEvent) -> None:
        try:
            event.Check(self._editor.is_underline())
        except Exception:
            event.Check(False)

    def _on_menu_open(self, event: wx.MenuEvent) -> None:
        """Sync Bold/Italic/Underline check state just before any menu popup draws.

        EVT_UPDATE_UI is unreliable for wx.ID_BOLD/ITALIC/UNDERLINE on Windows
        because RICHEDIT50W intercepts those stock IDs before our handler runs.
        Calling Check() directly in EVT_MENU_OPEN is the guaranteed alternative.
        """
        try:
            self._mi_bold.Check(self._editor.is_bold())
            self._mi_italic.Check(self._editor.is_italic())
            self._mi_underline.Check(self._editor.is_underline())
        except Exception:
            pass
        event.Skip()

    # ==================================================================
    # Menu / toolbar event handlers
    # All are public so menubar.py / toolbar.py can bind them.
    # ==================================================================

    # --- File ---------------------------------------------------------

    def on_file_new(self, _event: wx.Event) -> None:
        if not self._prompt_save_if_dirty():
            return
        self._editor.new_document()
        self._doc_path = None
        self._update_title()
        self._statusbar.set_status("Ready")
        self._update_word_count()

    def on_file_open(self, _event: wx.Event) -> None:
        if not self._prompt_save_if_dirty():
            return
        dlg = wx.FileDialog(
            self,
            message="Open Document",
            wildcard=FILE_WILDCARD,
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        )
        if dlg.ShowModal() == wx.ID_OK:
            path = dlg.GetPath()
            dlg.Destroy()
            if self._editor.load_file(path):
                self._doc_path = path
                self._file_history.AddFileToHistory(path)
                self._file_history.Save(self._config)
                self._update_title()
                self._statusbar.set_status(os.path.basename(path))
                self._update_word_count()
            else:
                wx.MessageBox(f"Could not open:\n{path}",
                              APP_NAME, wx.OK | wx.ICON_ERROR, self)
        else:
            dlg.Destroy()

    def on_file_save(self, _event: wx.Event) -> None:
        self._do_save()

    def on_file_save_as(self, _event: wx.Event) -> None:
        self._do_save_as()

    def on_file_history(self, event: wx.CommandEvent) -> None:
        idx  = event.GetId() - wx.ID_FILE1
        path = self._file_history.GetHistoryFile(idx)
        if not os.path.exists(path):
            wx.MessageBox(f"File not found:\n{path}",
                          APP_NAME, wx.OK | wx.ICON_ERROR, self)
            self._file_history.RemoveFileFromHistory(idx)
            return
        if not self._prompt_save_if_dirty():
            return
        if self._editor.load_file(path):
            self._doc_path = path
            self._update_title()
            self._statusbar.set_status(os.path.basename(path))
            self._update_word_count()

    def on_file_page_setup(self, _event: wx.Event) -> None:
        wx.MessageBox("Page Setup \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_file_print_preview(self, _event: wx.Event) -> None:
        wx.MessageBox("Print Preview \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_file_print(self, _event: wx.Event) -> None:
        wx.MessageBox("Print \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_file_exit(self, _event: wx.Event) -> None:
        self.Close()

    # --- Edit ---------------------------------------------------------

    def on_edit_undo(self, _event: wx.Event) -> None:
        if self._editor.CanUndo():
            self._editor.Undo()

    def on_edit_redo(self, _event: wx.Event) -> None:
        if self._editor.CanRedo():
            self._editor.Redo()

    def on_edit_cut(self, _event: wx.Event) -> None:
        self._editor.Cut()

    def on_edit_copy(self, _event: wx.Event) -> None:
        self._editor.Copy()

    def on_edit_paste(self, _event: wx.Event) -> None:
        self._editor.Paste()

    def on_edit_paste_special(self, _event: wx.Event) -> None:
        wx.MessageBox("Paste Special \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_edit_select_all(self, _event: wx.Event) -> None:
        self._editor.SelectAll()

    def on_edit_find(self, _event: wx.Event) -> None:
        self._show_find_replace(replace_mode=False)

    def on_edit_find_replace(self, _event: wx.Event) -> None:
        self._show_find_replace(replace_mode=True)

    # --- View ---------------------------------------------------------

    def on_view_toolbar_standard(self, _event: wx.Event) -> None:
        self._tb_standard.Show(not self._tb_standard.IsShown())
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_toolbar_formatting(self, _event: wx.Event) -> None:
        self._tb_formatting.Show(not self._tb_formatting.IsShown())
        self._main_panel.Layout()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_statusbar(self, _event: wx.Event) -> None:
        self._statusbar.Show(not self._statusbar.IsShown())
        self.SendSizeEvent()
        self._sync_view_menu_checkitems()
        self._save_view_prefs()

    def on_view_mode(self, event: wx.CommandEvent) -> None:
        names = {
            ID.ID_VIEW_DRAFT:   "Draft",
            ID.ID_VIEW_PRINT:   "Print",
            ID.ID_VIEW_WEB:     "Web",
            ID.ID_VIEW_OUTLINE: "Outline",
        }
        name = names.get(event.GetId(), "Unknown")
        wx.MessageBox(f"{name} View \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_zoom_in(self, _event: wx.Event) -> None:
        self._editor.zoom_in()
        self._update_zoom_status()

    def on_zoom_out(self, _event: wx.Event) -> None:
        self._editor.zoom_out()
        self._update_zoom_status()

    def on_zoom_reset(self, _event: wx.Event) -> None:
        self._editor.zoom_reset()
        self._update_zoom_status()

    # --- Insert -------------------------------------------------------

    def on_insert_table(self, _event: wx.Event) -> None:
        """Open TableDialog, then insert a native RICHEDIT50W table.

        On Windows, streams correctly-formed RTF table markup via EM_STREAMIN
        so RICHEDIT50W creates a real table structure.  Screen readers
        (NVDA, JAWS, Narrator) navigate between cells with Tab / Shift+Tab
        and announce row N, column N via the UIA TableItem pattern.

        On non-Windows, falls back to a Unicode box-drawing text table.
        """
        dlg = TableDialog(self)
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        rows   = dlg.get_rows()
        cols   = dlg.get_cols()
        header = dlg.has_header()
        dlg.Destroy()

        if not self._editor.insert_table(rows, cols, header):
            wx.MessageBox(
                "Table insertion failed.",
                APP_NAME, wx.OK | wx.ICON_ERROR, self,
            )

    def on_insert_tab_stop(self, _event: wx.Event) -> None:
        self._editor.WriteText("\t")

    def on_insert_para(self, _event: wx.Event) -> None:
        self._editor.Newline()

    def on_insert_page_break(self, _event: wx.Event) -> None:
        wx.MessageBox("Page Break \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_insert_image(self, _event: wx.Event) -> None:
        """Open a file dialog; embed the chosen image inline via \\pict RTF."""
        wildcard = (
            "Image files (*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tiff)|*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.tiff|"
            "All files (*.*)|*.*"
        )
        dlg = wx.FileDialog(
            self,
            message="Insert Image",
            wildcard=wildcard,
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        )
        if dlg.ShowModal() == wx.ID_OK:
            path = dlg.GetPath()
            dlg.Destroy()
            ok = self._editor.insert_image(path)
            if not ok:
                wx.MessageBox(
                    f"Could not insert image:\n{path}\n\n"
                    "Check that the file is a supported image format "
                    "(BMP, PNG, JPEG, GIF, TIFF).",
                    APP_NAME, wx.OK | wx.ICON_ERROR, self,
                )
        else:
            dlg.Destroy()

    def on_insert_symbol(self, _event: wx.Event) -> None:
        """Open SymbolDialog; insert the chosen character at the caret."""
        dlg = SymbolDialog(self)
        if dlg.ShowModal() == wx.ID_OK:
            ch = dlg.get_character()
            if ch:
                self._editor.WriteText(ch)
        dlg.Destroy()

    def on_insert_hyperlink(self, _event: wx.Event) -> None:
        """Open HyperlinkDialog; insert the link as RTF \\field markup."""
        start, end = self._editor.GetSelection()
        selected_text = self._editor.GetStringSelection()
        dlg = HyperlinkDialog(self, display_text=selected_text)
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        display = dlg.get_display_text() or dlg.get_url()
        url     = dlg.get_url()
        dlg.Destroy()
        if not url:
            return
        # RTF hyperlink via \field / \fldinst / \fldrslt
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
        if not self._editor._stream_rtf_at_selection(rtf_frag.encode("ascii", errors="replace")):
            self._editor.WriteText(f"{display} <{url}>")

    def on_insert_footnote(self, _event: wx.Event) -> None:
        """Open NoteDialog; insert [Footnote: <text>] inline at the caret."""
        dlg = NoteDialog(self, note_type="Footnote")
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_note_text()
            if text:
                self._editor.WriteText(f"[Footnote: {text}]")
        dlg.Destroy()

    def on_insert_endnote(self, _event: wx.Event) -> None:
        """Open NoteDialog; insert [Endnote: <text>] inline at the caret."""
        dlg = NoteDialog(self, note_type="Endnote")
        if dlg.ShowModal() == wx.ID_OK:
            text = dlg.get_note_text()
            if text:
                self._editor.WriteText(f"[Endnote: {text}]")
        dlg.Destroy()

    def on_insert_datetime(self, _event: wx.Event) -> None:
        import datetime
        now = datetime.datetime.now().strftime("%d %B %Y  %H:%M")
        self._editor.WriteText(now)

    # --- Format -------------------------------------------------------

    def on_format_bold(self, _event: wx.Event) -> None:
        self._editor.apply_bold()

    def on_format_italic(self, _event: wx.Event) -> None:
        self._editor.apply_italic()

    def on_format_underline(self, _event: wx.Event) -> None:
        self._editor.apply_underline()

    def on_format_strikethrough(self, _event: wx.Event) -> None:
        self._editor.apply_strikethrough()

    def on_format_font(self, _event: wx.Event) -> None:
        """Open the system Font dialog; apply the chosen font to the selection."""
        fd = wx.FontData()
        fd.EnableEffects(True)
        attr = self._editor.get_char_attr()
        if attr.HasFont():
            font = attr.GetFont()
            if font.IsOk():
                fd.SetInitialFont(font)
        dlg = wx.FontDialog(self, fd)
        if dlg.ShowModal() == wx.ID_OK:
            self._editor.apply_font(dlg.GetFontData().GetChosenFont())
        dlg.Destroy()

    def on_format_paragraph(self, _event: wx.Event) -> None:
        """Open ParagraphDialog; apply alignment, indent, and spacing on OK."""
        attr = self._editor.get_char_attr()
        dlg  = ParagraphDialog(self, attr)
        if dlg.ShowModal() == wx.ID_OK:
            self._editor.apply_alignment(dlg.get_alignment())
            left, right, first = dlg.get_indent()
            self._editor.apply_indent(left, right, first)
            before, after, line = dlg.get_spacing()
            self._editor.apply_paragraph_spacing(before, after, line)
        dlg.Destroy()

    def on_format_bullets(self, _event: wx.Event) -> None:
        """Toggle bullets on the current paragraph via EM_SETPARAFORMAT."""
        if self._editor.has_bullets():
            self._editor.remove_bullets()
        else:
            self._editor.apply_bullets()

    def on_format_borders(self, _event: wx.Event) -> None:
        wx.MessageBox("Borders and Shading \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_format_styles(self, _event: wx.Event) -> None:
        """Open StylesDialog; apply the selected style on OK."""
        dlg = StylesDialog(self, self._style_registry)
        if dlg.ShowModal() == wx.ID_OK:
            name = dlg.get_selected_style()
            if name:
                self._style_registry.apply_style(self._editor, name)
            self._update_style_choice()
        dlg.Destroy()

    # --- Find & Replace helpers (modeless wx.FindReplaceDialog) ------

    def _show_find_replace(self, replace_mode: bool = False) -> None:
        """Open (or raise) the modeless Find / Find & Replace dialog."""
        if self._find_dlg is not None:
            # Dialog already open — just bring it to the front.
            self._find_dlg.Raise()
            return
        if self._find_data is None:
            self._find_data = wx.FindReplaceData(wx.FR_DOWN)
        style = wx.FR_REPLACEDIALOG if replace_mode else 0
        title = "Find \u0026 Replace" if replace_mode else "Find"
        self._find_dlg = wx.FindReplaceDialog(
            self, self._find_data, title, style
        )
        self._find_dlg.Show()

    def _on_find(self, event: wx.FindDialogEvent) -> None:
        """Handle EVT_FIND and EVT_FIND_NEXT from the modeless dialog."""
        find_str = event.GetFindString()
        flags    = event.GetFlags()
        found    = self._editor.find_text(find_str, flags)
        if not found:
            wx.MessageBox(
                f'\u201c{find_str}\u201d not found.',
                "Find",
                wx.OK | wx.ICON_INFORMATION,
                self,
            )

    def _on_find_replace(self, event: wx.FindDialogEvent) -> None:
        """Handle EVT_FIND_REPLACE: replace current match then find next."""
        find_str    = event.GetFindString()
        replace_str = event.GetReplaceString()
        flags       = event.GetFlags()
        # Check whether the current selection already IS the match.
        sel = self._editor.GetStringSelection()
        case_sensitive = bool(flags & wx.FR_MATCHCASE)
        is_match = (sel == find_str) if case_sensitive else (
            sel.casefold() == find_str.casefold()
        )
        if is_match:
            self._editor.replace_selection(replace_str)
        # Advance to the next occurrence.
        found = self._editor.find_text(find_str, flags)
        if not found and not is_match:
            wx.MessageBox(
                f'\u201c{find_str}\u201d not found.',
                "Find \u0026 Replace",
                wx.OK | wx.ICON_INFORMATION,
                self,
            )

    def _on_find_replace_all(self, event: wx.FindDialogEvent) -> None:
        """Handle EVT_FIND_REPLACE_ALL: replace all matches."""
        find_str    = event.GetFindString()
        replace_str = event.GetReplaceString()
        flags       = event.GetFlags()
        count = self._editor.replace_all(find_str, replace_str, flags)
        wx.MessageBox(
            f"{count} replacement{'s' if count != 1 else ''} made.",
            "Replace All",
            wx.OK | wx.ICON_INFORMATION,
            self,
        )

    def _on_find_close(self, _event: wx.FindDialogEvent) -> None:
        """Clean up when the Find dialog is dismissed."""
        if self._find_dlg is not None:
            self._find_dlg.Destroy()
            self._find_dlg = None

    # --- Formatting toolbar controls ----------------------------------

    def on_tb_font_name(self, event: wx.CommandEvent) -> None:
        """Apply the selected font face name to the current selection."""
        name = event.GetString().strip()
        if not name:
            self._editor.SetFocus()
            return
        start, end = self._editor.GetSelection()
        if start == end:
            self._editor.SetFocus()
            return
        attr = wx.TextAttr()
        font = (
            attr.GetFont()
            if self._editor.GetStyle(start, attr) and attr.GetFont().IsOk()
            else self._editor.GetFont()
        )
        font.SetFaceName(name)
        self._editor.apply_font(font)
        self._editor.SetFocus()

    def on_tb_font_size(self, event: wx.CommandEvent) -> None:
        """Apply the entered font size to the current selection."""
        try:
            size = int(event.GetString().strip())
        except (ValueError, TypeError):
            return
        if not (1 <= size <= 999):
            return
        start, end = self._editor.GetSelection()
        if start == end:
            self._editor.SetFocus()
            return
        attr = wx.TextAttr()
        font = (
            attr.GetFont()
            if self._editor.GetStyle(start, attr) and attr.GetFont().IsOk()
            else self._editor.GetFont()
        )
        font.SetPointSize(size)
        self._editor.apply_font(font)
        self._editor.SetFocus()

    def on_tb_heading(self, event: wx.CommandEvent) -> None:
        level = event.GetSelection()   # 0 = Normal, 1-6 = Heading N
        self._editor.apply_heading(level)
        self._editor.SetFocus()

    def on_tb_style(self, event: wx.CommandEvent) -> None:
        name = event.GetString()
        if name:
            self._style_registry.apply_style(self._editor, name)
        self._editor.SetFocus()

    # --- Tools --------------------------------------------------------

    def on_tools_spell_check(self, _event: wx.Event) -> None:
        """Open the spell-check dialog (requires pyenchant)."""
        try:
            import enchant  # noqa: F401
        except ImportError:
            wx.MessageBox(
                "Spell checking requires pyenchant.\n"
                "Run:  pip install pyenchant\n\n"
                "You may also need to install Aspell or Hunspell dictionaries "
                "for your language.",
                APP_NAME,
                wx.OK | wx.ICON_INFORMATION,
                self,
            )
            return
        dlg = SpellCheckDialog(self, self._editor)
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_dict_lookup(self, _event: wx.Event) -> None:
        wx.MessageBox("Dictionary Lookup \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_tools_word_count(self, _event: wx.Event) -> None:
        """Open the Word Count dialog."""
        dlg = WordCountDialog(self, self._editor.GetValue())
        dlg.ShowModal()
        dlg.Destroy()

    def on_tools_preferences(self, _event: wx.Event) -> None:
        """Open the Preferences dialog; save settings on OK."""
        dlg = PreferencesDialog(self, self._config)
        if dlg.ShowModal() == wx.ID_OK:
            dlg.save_prefs()
        dlg.Destroy()

    # --- Help ---------------------------------------------------------

    def on_help_manual(self, _event: wx.Event) -> None:
        wx.MessageBox("User Manual \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_help_quick_start(self, _event: wx.Event) -> None:
        wx.MessageBox("Quick Start Guide \u2014 coming in a future release.",
                      APP_NAME, wx.OK | wx.ICON_INFORMATION, self)

    def on_help_keystrokes(self, _event: wx.Event) -> None:
        shortcuts = (
            "Ctrl+N          New document\n"
            "Ctrl+O          Open document\n"
            "Ctrl+S          Save\n"
            "Ctrl+Shift+S    Save As\n"
            "Ctrl+P          Print\n"
            "Ctrl+Z          Undo\n"
            "Ctrl+Y          Redo\n"
            "Ctrl+X          Cut\n"
            "Ctrl+C          Copy\n"
            "Ctrl+V          Paste\n"
            "Ctrl+A          Select All\n"
            "Ctrl+F          Find\n"
            "Ctrl+H          Find & Replace\n"
            "Ctrl+B          Bold\n"
            "Ctrl+I          Italic\n"
            "Ctrl+U          Underline\n"
            "Ctrl+Shift+K    Strikethrough\n"
            "Ctrl+K          Insert Hyperlink\n"
            "Ctrl++          Zoom In\n"
            "Ctrl+-          Zoom Out\n"
            "Ctrl+0          Reset Zoom\n"
            "F7              Spell Check\n"
            "Ctrl+Shift+D    Dictionary Lookup\n"
            "Ctrl+Shift+W    Word Count\n"
            "Ctrl+,          Preferences\n"
            "F1              User Manual\n"
            "Alt+F4          Exit\n"
        )
        wx.MessageBox(shortcuts, "Keystroke Reference", wx.OK, self)

    def on_help_about(self, _event: wx.Event) -> None:
        info = wx.adv.AboutDialogInfo()
        info.SetName(APP_NAME)
        info.SetVersion("1.0.0")
        info.SetDescription(
            "An accessible rich-text word processor\n"
            "built with Python and wxPython."
        )
        info.SetCopyright("\u00a9 2026 DeenadayalanMoodley")
        info.SetWebSite("https://github.com/DeenadayalanMoodley/ArcScan")
        info.SetLicence(
            "Released under the licence included with this distribution."
        )
        wx.adv.AboutBox(info, self)
